//! The partials of struck bodies, as they follow from what the materials say.

use std::f64::consts::PI;

use tonemill_core::unit::Decibels;
use tonemill_core::{Chord, PitchClass, math};

use super::materials::{Above, Bar, Bell, Body, Recipe, Ring, Strings, Tube, Tuning};
use super::{DETUNED, ROOM};
use crate::strike::seconds;
use crate::tools::{TIMES, number};

/// The mode of a struck body, apart from its pitch.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Mode {
    /// The pitch as a multiple of that of the note, and how many octaves that is.
    pub(super) ratio: f64,
    pub(super) octaves: f64,
    /// How loud it is at the strike.
    pub(super) level: f64,
    /// The time in which it falls by 60 dB if nothing damps it.
    pub(super) seconds: f64,
    /// The time in seconds in which 63% of it have built up, or 0 if it is there at once.
    pub(super) rise: f64,
    /// The same for a second tone that comes later than its partial.
    pub(super) comes: f64,
    /// The share of its level that the other half of the note has against it, so that it is heard less in the
    /// middle and more as a difference between the sides.
    pub(super) leans: f64,
    /// Which partial it belongs to, as the parts of one begin together.
    pub(super) partial: usize,
    /// The share of it that is played at the most. If it was nearly too high to be heard at the strike, that
    /// is what was played of it there, against the partial of which most was.
    pub(super) most: f64,
}

impl Mode {
    /// One that is there at once.
    pub(super) fn new(ratio: f64, level: f64, seconds: f64, partial: usize) -> Self {
        Self {
            ratio,
            octaves: math::log2(ratio),
            level,
            seconds,
            rise: 0.0,
            comes: 0.0,
            leans: 0.0,
            partial,
            most: 1.0,
        }
    }

    /// What is heard of its level in the middle.
    pub(super) fn middle(&self) -> f64 {
        self.level * (1.0 - self.leans)
    }

    fn move_to(&mut self, ratio: f64) {
        self.ratio = ratio;
        self.octaves = math::log2(ratio);
    }

    /// What share of its energy is left to it by the time in which it builds up, if it rings `longer` than
    /// it does by itself.
    pub(super) fn built_up(&self, longer: f64) -> f64 {
        if self.rise == 0.0 {
            return 1.0;
        }
        // The energy of a fall that a faster one holds back at first.
        let slower = self.rise * TIMES / (self.seconds * longer);
        1.0 / ((1.0 + slower) * (1.0 + 2.0 * slower))
    }
}

/// A partial of the parameters.
#[derive(Debug, Clone, Copy)]
pub(super) struct OneByOne {
    pub(super) ratio: f64,
    /// Turned into a gain by a strike only, as that takes long for all of them in every control step.
    pub(super) level: Decibels,
    pub(super) seconds: f64,
}

/// The partials of an application.
#[derive(Debug)]
pub(super) struct Own<'a> {
    /// Those of the setting, and those of the parameters.
    pub(super) fixed: &'a [Mode],
    pub(super) moving: &'a [OneByOne],
}

/// The chord that partials are tuned to, and the next one with the seconds until it begins.
#[derive(Debug)]
pub(super) struct Harmony<'a> {
    pub(super) present: &'a Chord,
    pub(super) next: Option<(&'a Chord, f64)>,
}

/// The second tones that sway a note.
#[derive(Debug, Clone, Copy)]
pub(super) struct Second {
    /// About how far they lie above their partials, as a multiple of the pitch of the note.
    pub(super) apart: f64,
    /// The time in seconds in which 63% of them have come.
    pub(super) comes: f64,
    /// How much they sway the note between left and right and not in its level, from 0 to 1.
    pub(super) leans: f64,
}

/// The modes of one note.
#[derive(Debug, Clone)]
pub(super) struct Modes {
    all: Box<[Mode]>,
    count: usize,
    /// How many partials they are.
    partials: usize,
}

impl Modes {
    /// Memory for as many as there can be.
    pub(super) fn new() -> Self {
        Self {
            all: vec![Mode::default(); ROOM].into(),
            count: 0,
            partials: 0,
        }
    }

    pub(super) fn get(&self) -> &[Mode] {
        &self.all[..self.count]
    }

    pub(super) fn get_mut(&mut self) -> &mut [Mode] {
        &mut self.all[..self.count]
    }

    /// One part of a partial, or several that beat with each other: the ratio, the level and the
    /// seconds of each. They begin together, so that the partial is there from the strike on. What is
    /// beyond the room for them is left out.
    fn push(&mut self, parts: impl IntoIterator<Item = (f64, f64, f64)>) {
        let room = self.all[self.count..].iter_mut();
        for (mode, (ratio, level, seconds)) in room.zip(parts) {
            *mode = Mode::new(ratio, level, seconds, self.partials);
            self.count += 1;
        }
        self.partials += 1;
    }

    /// Those of a material at a pitch, struck at a place in parts of the length.
    pub(super) fn set(&mut self, recipe: &Recipe, own: &Own<'_>, hertz: f64, place: f64) {
        self.count = 0;
        self.partials = 0;
        match &recipe.body {
            Body::Bar(bar) => self.set_bar(bar, hertz, place),
            Body::Tube(tube) => self.set_tube(tube, hertz, place),
            Body::Bell(bell) => self.set_bell(bell, hertz, place),
            Body::String(string) => self.set_string(string, hertz, place),
            Body::Own => self.set_own(own),
        }
    }

    fn set_own(&mut self, own: &Own<'_>) {
        let fixed = own.fixed.len();
        self.all[..fixed].copy_from_slice(own.fixed);
        self.count = fixed;
        for (partial, place) in own.moving.iter().zip(fixed..) {
            // A silent one keeps its place, so that the others stay on their sides when it comes.
            let level = math::db_to_gain(partial.level.0);
            let mut mode = Mode::new(partial.ratio, level, partial.seconds, place);
            // Two at the same pitch would cancel each other if they did not begin in step.
            let is_twin = |other: &&Mode| {
                other.level > 0.0 && 12.0 * (other.octaves - mode.octaves).abs() < NEAR
            };
            if let Some(twin) = self.get().iter().find(is_twin) {
                mode.partial = twin.partial;
            }
            self.all[self.count] = mode;
            self.count += 1;
        }
    }

    /// Gives each of the first modes a weaker one to beat with. Bells have such pairs already.
    pub(super) fn pair(&mut self, second: Second) {
        /// How far from its partial each of them lies, as a multiple of the usual distance. All are different,
        /// so that they do not sway together.
        const SPREAD: [f64; DETUNED] = [0.7, 0.95, 1.25, 1.5];
        /// Its level against the partial, as far as it sways the note in its level, and as far as it sways it
        /// from side to side, where it cannot leave a hole. More makes notes sway further.
        const MIDDLE: f64 = 0.15;
        const SIDES: f64 = 0.8;

        let Second {
            apart,
            comes,
            leans,
        } = second;
        let sides = SIDES * leans;
        // One goes as the other comes, so nothing in between sways the level more than either end does.
        let weaker = MIDDLE * (1.0 - leans) + sides;

        for (number, spread) in SPREAD.into_iter().enumerate() {
            let place = 2 * number;
            let Some(mode) = self.get().get(place).copied() else {
                return;
            };
            let is_beside = |next: &Mode| 12.0 * (next.octaves - mode.octaves).abs() > SAME;
            let next = self.get().get(place + 1);
            if next.is_some_and(|next| next.partial == mode.partial && is_beside(next)) {
                continue;
            }
            self.all.copy_within(place + 1..self.count, place + 2);
            self.count += 1;
            let mut other = mode;
            other.move_to(mode.ratio + apart * spread);
            other.level *= weaker;
            other.comes = comes;
            other.leans = sides / weaker;
            self.all[place + 1] = other;
            // Every other partial goes to the other side.
            if number % 2 == 1 {
                self.all.swap(place, place + 1);
            }
        }
    }

    /// Moves partials to notes of the harmony that somebody plays at this pitch in semitones. All of them
    /// ring `longer` than they do by themselves.
    ///
    /// Partials of whole multiples settle first, whatever their order is, and the others keep clear of them.
    pub(super) fn agree(&mut self, harmony: &Harmony<'_>, key: f64, longer: f64) {
        /// Above this, partials are too weak and too close to each other to be heard as notes.
        const HIGHEST: f64 = 5.0;

        let semitones = |mode: &Mode| 12.0 * mode.octaves;
        let stays = |mode: &Mode| {
            // Those of a stiff string are harmonics as well, though they are somewhat sharp.
            let is_near = |whole: f64| (semitones(mode) - 12.0 * math::log2(whole)).abs() < NEAR;
            !(1.0..=HIGHEST).contains(&mode.ratio) || is_near(mode.ratio.round())
        };
        // The semitones of those that have their place. The others are far from everything.
        let mut settled = [f64::INFINITY; ROOM];
        for (settled, mode) in settled.iter_mut().zip(self.get()) {
            if mode.level > 0.0 && stays(mode) {
                *settled = semitones(mode);
            }
        }
        let mut from = 0;
        while let Some(first) = self.get().get(from) {
            let modes = self.get()[from..].iter();
            let modes = modes.take_while(|other| other.partial == first.partial);
            let end = from + modes.clone().count();
            // The strongest one says where a pair is.
            let mode = *modes.fold(
                first,
                |one, other| {
                    if other.level > one.level { other } else { one }
                },
            );
            if !stays(&mode) && mode.level > 0.0 {
                settled[from..end].fill(f64::INFINITY);
                let others = &settled[..self.count];
                // By then it has faded by 30 dB, and does not clash any more.
                let rings = 0.5 * mode.seconds * longer;
                let to = harmony.nearest(key, semitones(&mode), rings, others);
                let twin = others.iter().position(|other| (other - to).abs() < NEAR);
                let partial = twin.map_or(mode.partial, |twin| self.all[twin].partial);
                let times = math::semitones_to_ratio(to) / mode.ratio;
                for (mode, settled) in self.all[from..end].iter_mut().zip(&mut settled[from..]) {
                    mode.move_to(mode.ratio * times);
                    mode.partial = partial;
                    *settled = semitones(mode);
                }
            }
            from = end;
        }
    }

    fn set_bar(&mut self, bar: &Bar, hertz: f64, place: f64) {
        for (ratio, mode) in ratios(bar.tunings, hertz).into_iter().zip(1..) {
            let resonator = if mode == 1 { bar.resonator } else { 1.0 };
            let level = resonator * of_bar(mode, place);
            self.push([(ratio, level, bar.ring.seconds(ratio, hertz))]);
        }
    }

    fn set_tube(&mut self, tube: &Tube, hertz: f64, place: f64) {
        // The tube of which this one is a copy, and how much smaller and faster the copy is.
        let model = math::min(hertz, tube.copied_from);
        let faster = hertz / model;
        for mode in 1..=tube.partials {
            // Those of a thin bar go up as the squares of 3, 5, 7 and so on. The ear finds the pitch an
            // octave below the fourth of them, as the next two are nearly 3 and 4 times as high.
            let odd = f64::from(2 * mode + 1);
            let ratio = odd * odd / 40.5;
            let here = ratio * model;
            let radiated = here * here / (here * here + tube.radiates * tube.radiates);
            let level = radiated * of_bar(usize::from(mode), place);
            self.push([(ratio, level, tube.ring.seconds(ratio, model) / faster)]);
        }
    }

    fn set_bell(&mut self, bell: &Bell, hertz: f64, place: f64) {
        for (place_among, partial) in bell.partials.iter().enumerate() {
            let level = partial.level.at(hertz) * of_bell(partial.half_waves, place);
            let ring = |ratio| partial.rings * bell.ring.seconds(ratio, hertz);
            let higher = partial.pitch * (1.0 + partial.apart);
            let one = (partial.pitch, level, ring(partial.pitch));
            let other = (higher, bell.weaker * level, ring(higher));
            // Every other partial goes to the other side.
            self.push(if place_among % 2 == 0 {
                [one, other]
            } else {
                [other, one]
            });
        }
        self.set_above(&bell.above, |ratio| bell.ring.seconds(ratio, hertz), hertz);
    }

    fn set_above(&mut self, above: &Above, ring: impl Fn(f64) -> f64, hertz: f64) {
        /// The least distance between two of them, as a part of their pitch. Small bells have fewer
        /// partials below the end of what can be heard.
        const APART: f64 = 0.035;
        /// The golden section, whose multiples never settle into a pattern.
        const GOLDEN: f64 = 0.618_033_988_749_894_9;
        /// How far each one lies from an even row, in parts of the distance to the next. More makes the
        /// ring rougher, and at 0 it sounds like a comb.
        const UNEVEN: f64 = 0.8;

        let wide = math::ln(above.to / (above.from * hertz));
        let apart = math::max(wide / f64::from(above.partials), APART);
        for place in (0..above.partials).map(f64::from) {
            let aside = UNEVEN * (place * GOLDEN).fract();
            let ratio = above.from * math::exp(apart * (place + aside));
            if ratio * hertz > above.to {
                break;
            }
            let level = above.level * math::powf(above.from / ratio, above.falls);
            self.push([(ratio, level, above.rings * ring(ratio))]);
        }
    }

    fn set_string(&mut self, string: &Strings, hertz: f64, place: f64) {
        let stiffness = string.stiffness;
        for partial in 1..=string.partials {
            let number = f64::from(partial);
            // The first one of a stiff string is somewhat sharp as well.
            let ratio = number * ((1.0 + stiffness * number * number) / (1.0 + stiffness)).sqrt();
            let level = math::sin(PI * place * number).abs() / math::powf(number, string.falls);
            self.push([(ratio, level, string.ring.seconds(ratio, hertz))]);
        }
    }
}

/// Partials that are closer than this, in semitones, beat slowly or not at all, and are heard as one. They
/// have to begin in step, or the note would begin with a hole.
const NEAR: f64 = 0.1;

/// What is closer than this, in semitones, differs only by rounding.
const SAME: f64 = 0.001;

/// Whether two pitches are the same but for octaves and rounding.
fn is_same(one: PitchClass, other: PitchClass) -> bool {
    let apart = (one.semitones() - other.semitones()).abs();
    math::min(apart, 12.0 - apart) < SAME
}

impl Harmony<'_> {
    /// The note of the harmony that is nearest to a partial of a note at `key`, in semitones above that. It
    /// still rings after so many seconds. The `others` of the note say how many semitones above it they are.
    fn nearest(&self, key: f64, partial: f64, rings: f64, others: &[f64]) -> f64 {
        /// Closer than a minor third, two partials sound rough together, and very close ones tremble.
        const CLEAR: f64 = 2.9;
        /// The octaves in which the partials lie.
        const OCTAVES: i32 = 3;

        let next = self.next.filter(|(_, begins)| *begins < rings);
        let pitches = self.present.pitches().iter().filter(|class| {
            next.is_none_or(|(next, _)| next.pitches().iter().any(|other| is_same(**class, *other)))
        });
        let above = pitches.map(|class| (class.semitones() - key).rem_euclid(12.0));
        // An octave of the note suits it always.
        let above = above.chain([0.0]);
        let all = above
            .flat_map(|first| (0..OCTAVES).map(move |octave| first + 12.0 * f64::from(octave)));
        let is_clear = |note: &f64| {
            let mut distances = others.iter().map(|other| (note - other).abs());
            distances.all(|distance| !(NEAR..CLEAR).contains(&distance))
        };
        let distance = |note: &f64| (note - partial).abs();
        all.filter(is_clear)
            .min_by(|one, other| distance(one).total_cmp(&distance(other)))
            .unwrap_or(0.0)
    }
}

impl Ring {
    /// The seconds in which a partial falls by 60 dB, at a multiple of the pitch of the note.
    fn seconds(&self, ratio: f64, hertz: f64) -> f64 {
        /// The cycles in which a mode falls by 60 dB, for each unit of its quality: ln(1,000) / pi.
        const CYCLES: f64 = 2.198_806_796;

        let natural = self.first.at(hertz) / math::powf(math::max(ratio, 1.0), self.falls);
        let here = ratio * hertz;
        let kilohertz = here / 1_000.0;
        let losses = here / (CYCLES * self.quality) + kilohertz * kilohertz / self.radiated;
        seconds(natural, losses)
    }
}

/// The ratios at a pitch, from those of bars with other pitches.
fn ratios<const N: usize>(bars: &[Tuning<N>], hertz: f64) -> [f64; N] {
    let above = bars.iter().position(|bar| bar.hertz > hertz);
    let above = above.unwrap_or(bars.len() - 1).max(1);
    let [low, high] = [&bars[above - 1], &bars[above]];
    let part = math::log2(hertz / low.hertz) / math::log2(high.hertz / low.hertz);
    let part = math::clamp(part, 0.0, 1.0);
    std::array::from_fn(|mode| low.ratios[mode] + (high.ratios[mode] - low.ratios[mode]) * part)
}

/// How far a mode of a bar that is free at both ends moves at a place, against its end.
fn of_bar(mode: usize, place: f64) -> f64 {
    // The solutions of cos x cosh x = 1, of which all but the first lie next to these numbers.
    let angle = if mode == 1 {
        4.730
    } else {
        (number(mode) + 0.5) * PI
    };
    let angle = angle * place;
    0.5 * (math::cos(angle) - math::sin(angle) + math::exp(-angle)).abs()
}

/// How far a mode of a bell moves on the way from the rim to the top, against the rim.
fn of_bell(half_waves: f64, place: f64) -> f64 {
    math::cos(PI * half_waves * place).abs()
}

#[cfg(test)]
mod tests {
    use tonemill_core::{Pitch, PitchClass};

    use super::super::{MOST, MOVING, Material};
    use super::*;

    const HARMONIES: [&[f64]; 7] = [
        &[],
        &[0.0],
        &[0.0, 3.0, 7.0],
        &[0.0, 4.0, 7.0, 11.0],
        &[0.0, 5.0, 7.0, 10.0],
        &[0.0, 3.0, 6.0, 9.0],
        &[1.0, 2.0, 4.5, 8.0, 10.0],
    ];

    const NONE: Own<'_> = Own {
        fixed: &[],
        moving: &[],
    };

    fn chord(tones: &[f64]) -> Chord {
        let class = |tone: &f64| PitchClass::from(Pitch::new(*tone).expect("a pitch"));
        Chord::new(class(&0.0), tones.iter().map(class)).expect("a chord")
    }

    /// Second tones that are there from the start.
    const SECOND: Second = Second {
        apart: 0.01,
        comes: 0.0,
        leans: 0.0,
    };

    /// Partials that move end on a note of the harmony, and no two of a note rub, but for those that were
    /// close to each other and stay.
    #[test]
    fn no_partial_rubs_that_has_moved() {
        let mut modes = Modes::new();
        let mut moved = 0;
        for (harmony, seed) in HARMONIES
            .iter()
            .flat_map(|tones| (0..40).map(move |n| (tones, n)))
        {
            let partials: Vec<_> = (0..8)
                .map(|place| OneByOne {
                    // Anywhere from 0.5 to 7, and every third one a harmonic.
                    ratio: match (place * 7 + seed * 13) % 60 {
                        step if step % 3 == 0 => f64::from(1 + step / 10),
                        step => 0.5 + f64::from(step) * 0.109,
                    },
                    level: Decibels(0.0),
                    seconds: 1.0,
                })
                .collect();
            let own = Own {
                fixed: &[],
                moving: &partials,
            };
            modes.set(Material::Own.recipe(), &own, 440.0, 0.5);
            let before: Vec<_> = modes.get().to_vec();
            let present = chord(harmony);
            let key = 60.0 + 0.4 * f64::from(seed);
            let harmony = Harmony {
                present: &present,
                next: None,
            };
            modes.agree(&harmony, key, 1.0);
            for (place, (mode, old)) in modes.get().iter().zip(&before).enumerate() {
                let above = 12.0 * mode.octaves;
                if (mode.ratio - old.ratio).abs() < 1e-9 {
                    continue;
                }
                moved += 1;
                let is_note = present.pitches().iter().any(|class| {
                    let apart = (key + above - class.semitones()).rem_euclid(12.0);
                    math::min(apart, 12.0 - apart) < 1e-6
                });
                let apart = above.rem_euclid(12.0);
                assert!(is_note || math::min(apart, 12.0 - apart) < 1e-6, "{above}");
                for (number, other) in modes.get().iter().enumerate() {
                    let apart = (above - 12.0 * other.octaves).abs();
                    assert!(
                        number == place || apart < NEAR || apart > 2.8 || above.abs() < 1e-9,
                        "{above}, {other:?}"
                    );
                    if apart < NEAR {
                        assert_eq!(mode.partial, other.partial, "they begin in step");
                    }
                }
            }
        }
        assert!(moved > 500, "{moved}");
    }

    /// The pairs of a bell move as one, and can meet.
    #[test]
    fn bells_keep_their_partials_in_a_chord() {
        let present = chord(&[0.0, 4.0, 7.0]);
        let (mut moved, mut fallen) = (0, 0);
        for key in 36..=96 {
            let key = f64::from(key);
            let mut modes = Modes::new();
            let hertz = 440.0 * math::semitones_to_ratio(key - 69.0);
            modes.set(Material::ChurchBell.recipe(), &NONE, hertz, 0.3);
            let before = modes.get().to_vec();
            let harmony = Harmony {
                present: &present,
                next: None,
            };
            modes.agree(&harmony, key, 1.0);
            for (mode, old) in modes.get().iter().zip(&before) {
                if (mode.ratio - old.ratio).abs() > 1e-9 {
                    moved += 1;
                    fallen += u32::from(old.ratio > 1.5 && mode.ratio < 1.01);
                }
            }
        }
        assert!(moved > 500, "{moved}");
        assert!(20 * fallen < moved, "{fallen} of {moved} fall to the note");
    }

    fn one_by_one<const N: usize>(ratios: [f64; N]) -> [OneByOne; N] {
        ratios.map(|ratio| OneByOne {
            ratio,
            level: Decibels(0.0),
            seconds: 1.0,
        })
    }

    /// Whole multiples stay where they are, also if they are a little sharp, and others that come before
    /// them keep clear of them.
    #[test]
    fn harmonics_settle_first() {
        let present = chord(&[0.0, 3.0, 7.0]);
        let harmony = Harmony {
            present: &present,
            next: None,
        };
        for (key, ratios, wanted) in [
            // The third two octaves up would be nearer, and rub with the fifth harmonic.
            (60.0, [1.0, 4.6, 5.0], [0.0, 24.0, 27.863]),
            (60.0, [1.0, 2.005, 3.03], [0.0, 12.043, 19.0]),
            // An octave of the note is there too if the chord does not have it.
            (62.0, [1.0, 2.4, 4.1], [0.0, 17.0, 24.0]),
        ] {
            let partials = one_by_one(ratios);
            let own = Own {
                fixed: &[],
                moving: &partials,
            };
            let mut modes = Modes::new();
            modes.set(Material::Own.recipe(), &own, 440.0, 0.5);
            modes.agree(&harmony, key, 1.0);
            for (mode, wanted) in modes.get().iter().zip(wanted) {
                let above = 12.0 * mode.octaves;
                assert!((above - wanted).abs() < 0.001, "{ratios:?}: {above}");
            }
        }
    }

    /// However the application gets to the pitches of its chords.
    #[test]
    fn a_note_of_both_chords_is_found() {
        for cents in 0..100 {
            let tones = [0.0, 4.0, 7.0].map(|tone| tone + 0.01 * f64::from(cents));
            let (present, next) = (chord(&tones), chord(&tones.map(|tone| tone + 12.0)));
            let harmony = Harmony {
                present: &present,
                next: Some((&next, 0.0)),
            };
            let to = harmony.nearest(60.0 + tones[0], 3.6, 1.0, &[0.0]);
            assert!((to - 4.0).abs() < 1e-6, "{cents}: {to}");
        }
    }

    #[test]
    fn partials_that_fell_on_one_pitch_get_company() {
        let present = chord(&[]);
        for step in 0..100 {
            let partials = one_by_one([1.0, 1.15 + 0.002 * f64::from(step), 3.0]);
            let own = Own {
                fixed: &[],
                moving: &partials,
            };
            let mut modes = Modes::new();
            modes.set(Material::Own.recipe(), &own, 440.0, 0.5);
            let harmony = Harmony {
                present: &present,
                next: None,
            };
            modes.agree(&harmony, 69.0, 1.0);
            modes.pair(SECOND);
            assert_eq!(modes.get().len(), 6, "{step}");
        }
    }

    #[test]
    fn the_first_partials_get_company_and_bells_have_it() {
        let mut modes = Modes::new();
        modes.set(Material::PluckedString.recipe(), &NONE, 220.0, 0.3);
        let before = modes.get().len();
        modes.pair(SECOND);
        assert_eq!(modes.get().len(), before + 4);
        let partials: Vec<_> = modes.get()[..9].iter().map(|mode| mode.partial).collect();
        assert_eq!(partials, [0, 0, 1, 1, 2, 2, 3, 3, 4]);
        // The stronger ones lie to the left and to the right by turns.
        let stronger = [0, 3, 4, 7].map(|place| &modes.get()[place]);
        for (mode, place) in stronger.into_iter().zip([1, 2, 5, 6]) {
            assert!(mode.level > 5.0 * modes.get()[place].level);
            assert!(mode.ratio < modes.get()[place].ratio);
        }
        // Each sways at a pace of its own.
        let apart = |place: usize| (modes.get()[place].ratio - modes.get()[place + 1].ratio).abs();
        let paces = [0, 2, 4, 6].map(apart);
        assert!(
            paces.windows(2).all(|two| two[1] > 1.1 * two[0]),
            "{paces:?}"
        );

        // There is room for them with as many partials as there can be.
        let fixed: Vec<_> = (0..MOST)
            .map(|place| Mode::new(1.0 + 0.1 * number(place), 1.0, 1.0, place))
            .collect();
        let own = Own {
            fixed: &fixed,
            moving: &one_by_one([20.0; MOVING]),
        };
        modes.set(Material::Own.recipe(), &own, 110.0, 0.5);
        modes.pair(SECOND);
        assert_eq!(modes.get().len(), ROOM);

        modes.set(Material::SmallBell.recipe(), &NONE, 880.0, 0.3);
        let before = modes.get().to_vec();
        modes.pair(SECOND);
        assert_eq!(modes.get(), before);
    }
}

//! The partials of struck bodies, as they follow from what the materials say.

use std::f64::consts::PI;

use tonemill_core::math;

use super::MOST;
use super::materials::{Above, Bar, Bell, Body, Recipe, Ring, Stiffness, Strings, Tube, Tuning};
use crate::strike::seconds;
use crate::tools::number;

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
    /// Which partial it belongs to, as the parts of one begin together.
    pub(super) partial: usize,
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
            all: vec![Mode::default(); MOST].into(),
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
            *mode = Mode {
                ratio,
                octaves: math::log2(ratio),
                level,
                seconds,
                partial: self.partials,
            };
            self.count += 1;
        }
        self.partials += 1;
    }

    /// Those of a material at a pitch, struck at a place in parts of the length.
    pub(super) fn set(&mut self, recipe: &Recipe, own: &[Mode], hertz: f64, place: f64) {
        self.count = 0;
        self.partials = 0;
        match &recipe.body {
            Body::Bar(bar) => self.set_bar(bar, hertz, place),
            Body::Tube(tube) => self.set_tube(tube, hertz, place),
            Body::Bell(bell) => self.set_bell(bell, hertz, place),
            Body::String(string) => self.set_string(string, hertz, place),
            Body::Own => {
                self.all[..own.len()].copy_from_slice(own);
                self.count = own.len();
            }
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

    /// The strings of a note first swing together and lose much to the soundboard. What is left swings
    /// against each other, or along the board, and loses little.
    fn set_string(&mut self, string: &Strings, hertz: f64, place: f64) {
        let stiffness = match string.stiffness {
            Stiffness::Of(stiffness) => stiffness,
            Stiffness::OfPiano => {
                let key = 69.0 + math::ratio_to_semitones(hertz / 440.0);
                math::exp(0.092_6 * key - 13.64) + math::exp(-0.084_7 * key - 5.82)
            }
        };
        for partial in 1..=string.partials {
            let number = f64::from(partial);
            // The first one of a stiff string is somewhat sharp as well.
            let ratio = number * ((1.0 + stiffness * number * number) / (1.0 + stiffness)).sqrt();
            let here = ratio * hertz;
            let radiated = here * here / (here * here + string.radiates * string.radiates);
            let level =
                radiated * math::sin(PI * place * number).abs() / math::powf(number, string.falls);
            let together = (ratio, level, string.ring.seconds(ratio, hertz));
            let Some(after) = string.after.filter(|after| partial <= after.partials) else {
                self.push([together]);
                continue;
            };
            let against = (
                ratio * after.detuned,
                after.level * level,
                after.ring.seconds(ratio, hertz),
            );
            // Every other partial goes to the other side.
            self.push(if partial % 2 == 1 {
                [together, against]
            } else {
                [against, together]
            });
        }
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

//! Tones of different notes that would tremble with each other.

use tonemill_core::{Chord, Pitch, math};

/// Finds the tones of an instrument that are so close to a stronger one of another note that both would be
/// heard as one that trembles.
///
/// If the weaker one gives way, hardly anything is missing: next to a stronger tone so close by, little is
/// heard of it. Tones within a hertz of each other only sway, and may stay.
#[derive(Debug, Clone)]
pub(crate) struct Meetings {
    tones: Vec<Met>,
    /// The places of the tones, the strongest first.
    order: Vec<usize>,
}

/// A tone as those of other notes meet it.
#[derive(Debug, Clone, Copy)]
struct Met {
    hertz: f64,
    strength: f64,
    note: usize,
    place: usize,
    /// It never gives way.
    is_firm: bool,
    stays: bool,
}

/// The least distance in hertz at which two tones tremble, and the largest one.
const APART: [f64; 2] = [1.0, 25.0];

/// Whether two tones are heard as one that trembles. Those farther apart than a third of the band that an ear
/// hears as one place are two tones (B. R. Glasberg and B. C. J. Moore, 1990).
fn tremble(one: f64, other: f64) -> bool {
    let band = 24.7 * (0.004_37 * math::max(one, other) + 1.0);
    let apart = (one - other).abs();
    apart > APART[0] && apart < math::min(APART[1], band / 3.0)
}

/// Whether a tone would tremble with a pitch of a chord, in whatever octave.
pub(crate) fn meets_chord(hertz: f64, chord: &Chord) -> bool {
    let semitones = 69.0 + math::ratio_to_semitones(hertz / 440.0);
    chord.pitches().iter().any(|class| {
        let octaves = ((semitones - class.semitones()) / 12.0).round();
        let nearest = Pitch::new(class.semitones() + 12.0 * octaves);
        nearest.is_some_and(|pitch| tremble(hertz, pitch.hertz()))
    })
}

impl Meetings {
    /// Room for so many tones.
    pub(crate) fn new(most: usize) -> Self {
        Self {
            tones: Vec::with_capacity(most),
            order: Vec::with_capacity(most),
        }
    }

    /// Forgets all tones.
    pub(crate) fn clear(&mut self) {
        self.tones.clear();
    }

    /// Adds a tone of a note, by the places of both. One that is silent meets nobody, and one that there is
    /// no room for is left out.
    pub(crate) fn add(&mut self, places: [usize; 2], hertz: f64, strength: f64) {
        self.add_one(places, hertz, strength, false);
    }

    /// The same for one that stays whatever it meets.
    pub(crate) fn add_firm(&mut self, places: [usize; 2], hertz: f64, strength: f64) {
        self.add_one(places, hertz, strength, true);
    }

    fn add_one(&mut self, [note, place]: [usize; 2], hertz: f64, strength: f64, is_firm: bool) {
        if strength > 0.0 && hertz.is_finite() && self.tones.len() < self.tones.capacity() {
            self.tones.push(Met {
                hertz,
                strength,
                note,
                place,
                is_firm,
                stays: false,
            });
        }
    }

    /// Tells the places of the note and the tone for each one that has to give way.
    ///
    /// Of two that are equally strong, the lower one stays. One that gives way itself is in nobody's way.
    pub(crate) fn find(&mut self, mut gives_way: impl FnMut([usize; 2])) {
        /// In a flood of equal notes, only so many neighbours on each side are looked at.
        const MOST: usize = 64;

        let tones = &mut self.tones;
        tones.sort_unstable_by(|one, other| {
            let by_pitch = one.hertz.total_cmp(&other.hertz);
            by_pitch.then(one.note.cmp(&other.note))
        });
        self.order.clear();
        self.order.extend(0..tones.len());
        self.order.sort_unstable_by(|one, other| {
            let by_strength = tones[*other].strength.total_cmp(&tones[*one].strength);
            by_strength.then(one.cmp(other))
        });
        for index in &self.order {
            let tone = tones[*index];
            let is_near = |other: &&Met| (tone.hertz - other.hertz).abs() < APART[1];
            let below = tones[..*index].iter().rev().take(MOST).take_while(is_near);
            let above = tones[*index + 1..].iter().take(MOST).take_while(is_near);
            let mut stronger = below
                .chain(above)
                .filter(|other| other.stays && other.note != tone.note);
            if !tone.is_firm && stronger.any(|other| tremble(other.hertz, tone.hertz)) {
                gives_way([tone.note, tone.place]);
            } else {
                tones[*index].stays = true;
            }
        }
    }
}

/// How far the tones of one note have given way.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Yielding<const COUNT: usize> {
    has_to: [bool; COUNT],
    gone: [f64; COUNT],
}

impl<const COUNT: usize> Yielding<COUNT> {
    /// For a note that nobody has to make room for.
    pub(crate) const NONE: Self = Self {
        has_to: [false; COUNT],
        gone: [0.0; COUNT],
    };

    /// Lets all of them come back, unless they are told to give way once more.
    pub(crate) fn come_back(&mut self) {
        self.has_to = [false; COUNT];
    }

    /// Lets one of them give way.
    pub(crate) fn give_way(&mut self, place: usize) {
        self.has_to[place] = true;
    }

    /// Goes on, so that such a part of the way is left, or none before the note is heard.
    pub(crate) fn go(&mut self, left: f64) {
        for (gone, has_to) in self.gone.iter_mut().zip(self.has_to) {
            let wanted = if has_to { 1.0 } else { 0.0 };
            *gone = wanted + (*gone - wanted) * left;
        }
    }

    /// What is left of each.
    pub(crate) fn left(&self) -> [f64; COUNT] {
        self.gone.map(|gone| 1.0 - gone)
    }
}

#[cfg(test)]
mod tests {
    use tonemill_core::PitchClass;

    use super::*;

    /// Which of these tones give way, each a note of its own.
    fn yielding(tones: &[(f64, f64)]) -> Vec<usize> {
        let mut meetings = Meetings::new(tones.len());
        for (note, (hertz, strength)) in tones.iter().enumerate() {
            meetings.add([note, 0], *hertz, *strength);
        }
        let mut yielding = Vec::new();
        meetings.find(|[note, _]| yielding.push(note));
        yielding.sort_unstable();
        yielding
    }

    #[test]
    fn the_weaker_of_two_that_tremble_gives_way() {
        assert_eq!(yielding(&[(220.0, 1.0), (233.0, 0.9)]), [1]);
        assert_eq!(yielding(&[(220.0, 0.9), (233.0, 1.0)]), [0]);
        assert_eq!(yielding(&[(233.0, 1.0), (220.0, 1.0)]), [0]);
    }

    /// They only sway, or are heard as two.
    #[test]
    fn tones_that_do_not_tremble_stay() {
        assert_eq!(yielding(&[(220.0, 1.0), (220.8, 0.5)]), []);
        assert_eq!(yielding(&[(220.0, 1.0), (240.0, 0.5)]), []);
        assert_eq!(yielding(&[(3_000.0, 1.0), (3_030.0, 0.5)]), []);
        assert_eq!(yielding(&[(220.0, 1.0), (233.0, 0.0)]), []);
    }

    #[test]
    fn one_that_gives_way_takes_nobody_with_it() {
        assert_eq!(yielding(&[(130.8, 1.0), (138.6, 0.9), (146.8, 0.8)]), [1]);
    }

    #[test]
    fn a_chord_is_met_in_every_octave() {
        let class = |semitones| PitchClass::from(Pitch::new(semitones).expect("a pitch"));
        let chord = Chord::new(class(0.0), [0.0, 4.0, 7.0].map(class)).expect("a chord");
        let hertz = |semitones| Pitch::new(semitones).expect("a pitch").hertz();
        // It lies 31 cents below a B flat, far from every note of the chord.
        assert!(!meets_chord(7.0 * hertz(36.0), &chord));
        // Below and above the E and the G, and on both.
        for (semitones, meets) in [
            (54.0, true),
            (51.0, true),
            (53.0, true),
            (52.0, false),
            (56.0, true),
            (55.0, false),
        ] {
            assert_eq!(meets_chord(hertz(semitones), &chord), meets, "{semitones}");
        }
        // So high they are heard as two.
        assert!(!meets_chord(hertz(99.0), &chord));
    }

    #[test]
    fn a_firm_tone_stays() {
        let mut meetings = Meetings::new(2);
        meetings.add([0, 0], 220.0, 1.0);
        meetings.add_firm([1, 0], 233.0, 0.5);
        meetings.find(|places| panic!("{places:?}"));
    }

    #[test]
    fn the_tones_of_one_note_belong_together() {
        let mut meetings = Meetings::new(2);
        meetings.add([0, 0], 220.0, 1.0);
        meetings.add([0, 1], 226.0, 0.5);
        // There is no room for this one.
        meetings.add([1, 0], 223.0, 0.1);
        meetings.find(|places| panic!("{places:?}"));
        meetings.clear();
        meetings.add([1, 0], 223.0, 0.1);
        meetings.find(|places| panic!("{places:?}"));
    }
}

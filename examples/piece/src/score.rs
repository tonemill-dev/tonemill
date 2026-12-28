//! How the music is written down: in bars, sixteenths and keys, and nothing of samples or seconds.

use std::ops::Range;

use tonemill::curve::Shape;
use tonemill::graph::{EdgeId, NodeId};
use tonemill::parameter::Key;
use tonemill::unit::{Quantity, Ratio, Unit};

use crate::graph::DRUMS;
use crate::plan::Moved;

/// A whole piece.
#[derive(Debug)]
pub(crate) struct Score {
    /// Quarter notes in a minute at the beginning.
    pub(crate) tempo: u32,
    /// The parts, one after the other.
    pub(crate) parts: Vec<Part>,
    /// All notes, in any order.
    pub(crate) notes: Vec<Note>,
    pub(crate) movements: Vec<Movement>,
}

/// Some bars with the same meter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    pub(crate) first_bar: u32,
    pub(crate) bars: u32,
    /// Beats in a bar, and such beats in a whole note.
    pub(crate) meter: [u8; 2],
    pub(crate) change: Option<TempoChange>,
}

/// A tempo that moves to another one in a straight line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TempoChange {
    /// The bar with which it begins, counted from that of the part.
    pub(crate) from_bar: u32,
    /// How many bars it takes.
    pub(crate) bars: u32,
    /// Quarter notes in a minute at its end.
    pub(crate) to: u32,
}

/// A place in the piece: a bar, and sixteenths after its beginning. These can be more than it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub(crate) bar: u32,
    pub(crate) sixteenth: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Note {
    /// The instrument.
    pub(crate) node: NodeId,
    pub(crate) start: Place,
    /// In sixteenths.
    pub(crate) length: u32,
    /// The key, as in MIDI.
    pub(crate) pitch: u8,
    /// How hard it is struck, from 0 to 1.
    pub(crate) velocity: f64,
}

/// The way of a value through several points, from where it stands at the start.
#[derive(Debug)]
pub(crate) struct Movement {
    pub(crate) what: Moved,
    pub(crate) unit: Unit,
    pub(crate) start: Place,
    pub(crate) points: Vec<(Place, f64, Shape)>,
}

/// A chord, from its place to that of the next one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chord {
    pub(crate) place: Place,
    pub(crate) bass: u8,
    /// Four voices, from the lowest to the highest, each with a short way to the next chord.
    pub(crate) voices: [u8; 4],
}

/// One tone of a figure that is played over chords.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stroke {
    pub(crate) sixteenth: u32,
    pub(crate) length: u32,
    pub(crate) tone: Tone,
    pub(crate) velocity: f64,
}

/// A tone of the chord that holds when it is played.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Tone {
    /// The bass, and so many semitones above it.
    Bass(u8),
    /// One of the four voices, counted from 0. Number 4 is the lowest one an octave higher, and so on.
    Voice(u8),
}

impl Score {
    pub(crate) fn new(tempo: u32) -> Self {
        Self {
            tempo,
            parts: Vec::new(),
            notes: Vec::new(),
            movements: Vec::new(),
        }
    }

    /// Adds a part at the end, and gives what writes into it.
    pub(crate) fn part(
        &mut self,
        bars: u32,
        meter: [u8; 2],
        change: Option<TempoChange>,
    ) -> Writer<'_> {
        let part = Part {
            first_bar: self.end().bar,
            bars,
            meter,
            change,
        };
        self.parts.push(part);
        Writer { score: self, part }
    }

    /// The bar line after the last part.
    pub(crate) fn end(&self) -> Place {
        Place::bar(
            self.parts
                .last()
                .map_or(0, |last| last.first_bar + last.bars),
        )
    }
}

impl Part {
    /// Sixteenths in a bar.
    pub(crate) fn bar_length(&self) -> u32 {
        let [beats, whole] = self.meter.map(u32::from);
        beats * 16 / whole
    }
}

impl Chord {
    pub(crate) const fn new(bar: u32, sixteenth: u32, bass: u8, voices: [u8; 4]) -> Self {
        Self {
            place: Place::new(bar, sixteenth),
            bass,
            voices,
        }
    }

    /// The same chord with its voices an octave higher.
    pub(crate) fn octave_higher(self) -> Self {
        let voices = self.voices.map(|pitch| pitch + 12);
        Self { voices, ..self }
    }

    fn has(&self, pitch: u8) -> bool {
        let mut all = self.voices.iter().chain([&self.bass]);
        all.any(|tone| tone % 12 == pitch % 12)
    }
}

impl Stroke {
    pub(crate) const fn new(sixteenth: u32, length: u32, tone: Tone, velocity: f64) -> Self {
        Self {
            sixteenth,
            length,
            tone,
            velocity,
        }
    }
}

impl Place {
    pub(crate) const fn new(bar: u32, sixteenth: u32) -> Self {
        Self { bar, sixteenth }
    }

    /// The beginning of a bar.
    pub(crate) const fn bar(bar: u32) -> Self {
        Self::new(bar, 0)
    }
}

impl Note {
    pub(crate) const fn end(&self) -> Place {
        Place::new(self.start.bar, self.start.sixteenth + self.length)
    }
}

/// Writes into one part of a score. Its bars are counted from the first one of the part.
#[derive(Debug)]
pub(crate) struct Writer<'a> {
    score: &'a mut Score,
    part: Part,
}

impl Writer<'_> {
    /// Notes one by one: bar, sixteenth, length in sixteenths, key and velocity.
    pub(crate) fn melody(&mut self, node: NodeId, notes: &[(u32, u32, u32, u8, f64)]) {
        for &(bar, sixteenth, length, pitch, velocity) in notes {
            self.score.notes.push(Note {
                node,
                start: Place::new(self.part.first_bar + bar, sixteenth),
                length,
                pitch,
                velocity,
            });
        }
    }

    /// Holds the voices of each chord until the next one. What two chords have in common sounds on.
    pub(crate) fn hold(&mut self, node: NodeId, velocity: f64, chords: &[Chord]) {
        let end = self.part.bars * self.part.bar_length();
        let begins = |index: usize| {
            chords
                .get(index)
                .map_or(end, |chord| self.sixteenths(chord.place))
        };
        let mut notes = Vec::new();
        for (index, chord) in chords.iter().enumerate() {
            let is_held = |pitch| index > 0 && chords[index - 1].voices.contains(pitch);
            for pitch in chord.voices.iter().filter(|pitch| !is_held(pitch)) {
                let later = chords[index..].iter();
                let count = later
                    .take_while(|chord| chord.voices.contains(pitch))
                    .count();
                let length = begins(index + count) - begins(index);
                notes.push((
                    chord.place.bar,
                    chord.place.sixteenth,
                    length,
                    *pitch,
                    velocity,
                ));
            }
        }
        self.melody(node, &notes);
    }

    /// Plays a figure in each of these bars, with the tones of the chord that holds. A tone ends early
    /// where a chord comes that does not have it, in whichever octave.
    pub(crate) fn figure(
        &mut self,
        node: NodeId,
        bars: Range<u32>,
        chords: &[Chord],
        figure: &[Stroke],
    ) {
        for bar in bars {
            for stroke in figure {
                let place = Place::new(bar, stroke.sixteenth);
                let mut earlier = chords.iter().rev();
                let chord = earlier.find(|chord| chord.place <= place);
                let chord = chord.expect("a chord at the start of the part");
                let pitch = match stroke.tone {
                    Tone::Bass(above) => chord.bass + above,
                    Tone::Voice(voice) => chord.voices[usize::from(voice % 4)] + voice / 4 * 12,
                };
                let clash = chords
                    .iter()
                    .find(|next| next.place > place && !next.has(pitch))
                    .map_or(u32::MAX, |next| {
                        self.sixteenths(next.place) - self.sixteenths(place)
                    });
                let length = stroke.length.min(clash);
                self.melody(
                    node,
                    &[(bar, stroke.sixteenth, length, pitch, stroke.velocity)],
                );
            }
        }
    }

    /// Plays drums in each of these bars: key, sixteenth and velocity.
    pub(crate) fn beat(&mut self, bars: Range<u32>, strikes: &[(u8, u32, f64)]) {
        for bar in bars {
            for &(key, sixteenth, velocity) in strikes {
                self.melody(DRUMS, &[(bar, sixteenth, 1, key, velocity)]);
            }
        }
    }

    /// Moves a parameter from a bar line on, through values at places: bar, sixteenth, value, and the
    /// way there.
    pub(crate) fn movement<Q: Quantity>(
        &mut self,
        node: NodeId,
        key: Key<Q>,
        from: u32,
        points: &[(u32, u32, Q, Shape)],
    ) {
        self.move_from(
            Moved::Parameter(node, key.name(), key.place()),
            from,
            points,
        );
    }

    /// The same for the gain of an edge.
    pub(crate) fn movement_of_gain(
        &mut self,
        edge: EdgeId,
        from: u32,
        points: &[(u32, u32, Ratio, Shape)],
    ) {
        self.move_from(Moved::Gain(edge), from, points);
    }

    fn move_from<Q: Quantity>(&mut self, what: Moved, from: u32, points: &[(u32, u32, Q, Shape)]) {
        let place = |bar, sixteenth| Place::new(self.part.first_bar + bar, sixteenth);
        let points = points.iter();
        let points = points
            .map(|&(bar, sixteenth, value, shape)| (place(bar, sixteenth), value.into(), shape));
        self.score.movements.push(Movement {
            what,
            unit: Q::UNIT,
            start: place(from, 0),
            points: points.collect(),
        });
    }

    /// Sixteenths from the start of the part to a place in it.
    fn sixteenths(&self, place: Place) -> u32 {
        place.bar * self.part.bar_length() + place.sixteenth
    }
}

#[cfg(test)]
mod tests {
    use tonemill::graph::NodeId;

    use super::{Chord, Score, Stroke, Tone};

    #[test]
    fn a_tone_of_a_figure_ends_where_a_chord_lacks_it() {
        let node = NodeId::from_name("string");
        let mut score = Score::new(60);
        let mut part = score.part(2, [4, 4], None);
        // The second chord has the lowest voice of the first one an octave higher, and not the next.
        let chords = [
            Chord::new(0, 0, 36, [60, 64, 67, 71]),
            Chord::new(1, 0, 36, [65, 69, 72, 76]),
        ];
        let strokes = [0, 2].map(|voice| Stroke::new(12, 8, Tone::Voice(voice), 0.5));
        part.figure(node, 0..1, &chords, &strokes);
        let lengths: Vec<_> = score.notes.iter().map(|note| note.length).collect();
        assert_eq!(lengths, [8, 4]);
    }
}

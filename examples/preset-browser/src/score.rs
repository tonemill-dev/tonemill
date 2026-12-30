//! What is played: steps in the order of time. A melody of the page and a MIDI file both become this.

use std::num::NonZeroU32;

use tonemill::{Amount, Tempo};

use crate::melodies::{Melody, PARTS, To};

/// A loop. All times are in ticks from its start.
#[derive(Debug)]
pub(crate) struct Score {
    pub(crate) length: i64,
    /// At one time, they are in the order of [`What::order`].
    pub(crate) steps: Vec<Step>,
    pub(crate) paces: Paces,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Step {
    pub(crate) at: i64,
    pub(crate) what: What,
}

/// What happens at a step. Notes have numbers, which stay the same however often the loop is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum What {
    Tempo(Tempo),
    /// The pedal goes somewhere in a straight line, within so many ticks: from 0, which is up, to 1.
    Pedal {
        to: f64,
        length: u32,
    },
    /// The key of this note goes up.
    End(usize),
    Start(usize, Strike),
    /// Something about notes goes elsewhere in a straight line, within so many ticks.
    Move {
        who: Who,
        to: To,
        length: u32,
    },
}

/// How a note begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strike {
    /// The part of the music to which it belongs.
    pub(crate) part: u16,
    /// As in MIDI.
    pub(crate) key: u8,
    pub(crate) velocity: Amount,
    /// In semitones from the key.
    pub(crate) bend: f64,
    pub(crate) pressure: f64,
    pub(crate) timbre: f64,
}

/// Who moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Who {
    Note(usize),
    /// Every note of this part that is held.
    Part(u16),
}

impl What {
    /// What comes first at one time.
    pub(crate) const fn order(&self) -> u8 {
        match self {
            Self::Tempo(_) => 0,
            // It catches a note whose key goes up at the same time.
            Self::Pedal { .. } => 1,
            Self::End(_) => 2,
            Self::Start(..) => 3,
            Self::Move { .. } => 4,
        }
    }
}

impl Score {
    pub(crate) fn new(length: i64, steps: &[Step], paces: Paces) -> Self {
        Self {
            length,
            steps: sorted(steps, |step| (step.at, step.what.order())),
            paces,
        }
    }

    /// The ticks of a melody are parts of a sixteenth. It has 100 quarter notes in a minute, so that a
    /// tempo is also a speed in percent.
    pub(crate) fn of(melody: &Melody) -> Self {
        let notes = (melody.notes)().into_iter().enumerate();
        let steps = notes.flat_map(|(note, written)| {
            let strike = Strike {
                part: 0,
                key: written.pitch,
                velocity: Amount::clamped(written.velocity),
                bend: 0.0,
                pressure: 0.0,
                timbre: 0.5,
            };
            let end = written.start + written.length;
            [
                (written.start, What::Start(note, strike)),
                (end, What::End(note)),
            ]
        });
        let moves = melody.moves.iter().map(|one| {
            let (who, length) = (Who::Note(one.note), PARTS * one.length);
            let to = one.to;
            (one.start, What::Move { who, to, length })
        });
        let steps = steps
            .chain(moves)
            .map(|(sixteenth, what)| (PARTS * sixteenth, what));
        let presses = (melody.pedal)().into_iter().map(|one| {
            let (to, length) = (one.to, one.length);
            (one.start, What::Pedal { to, length })
        });
        let steps = steps.chain(presses).map(|(at, what)| Step {
            at: at.into(),
            what,
        });
        let quarter = NonZeroU32::new(4 * PARTS).expect("not 0");
        let tempo = Tempo::from_bpm(100).expect("a valid tempo");
        Self::new(
            (PARTS * melody.length).into(),
            &steps.collect::<Vec<_>>(),
            Paces::new(quarter, tempo),
        )
    }

    /// How long it lasts at its own tempo, in seconds.
    pub(crate) fn seconds(&self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "exact for each file that is read"
        )]
        self.paces.seconds(self.length as f64)
    }

    /// What moves in it: bend, pressure, timbre and the pedal.
    pub(crate) fn uses(&self) -> [bool; 4] {
        let mut uses = [false; 4];
        for step in &self.steps {
            match step.what {
                What::Pedal { .. } => uses[3] = true,
                What::Move { to, .. } => {
                    uses[match to {
                        To::Bend(_) => 0,
                        To::Pressure(_) => 1,
                        To::Timbre(_) => 2,
                    }] = true;
                }
                What::Start(_, strike) => {
                    uses[0] |= strike.bend != 0.0;
                    uses[1] |= strike.pressure != 0.0;
                    uses[2] |= (strike.timbre - 0.5).abs() > 0.0;
                }
                What::Tempo(_) | What::End(_) => {}
            }
        }
        uses
    }

    /// The keys of all notes.
    pub(crate) fn keys(&self) -> impl Iterator<Item = i32> {
        self.steps.iter().filter_map(|step| match step.what {
            What::Start(_, strike) => Some(strike.key.into()),
            _ => None,
        })
    }
}

/// Things in the order of time and of a number. Of equal ones, the first stays the first. Sorting their
/// places instead of them, the program has the code for it once.
pub(crate) fn sorted<T: Copy>(all: &[T], key: impl Fn(&T) -> (i64, u8)) -> Vec<T> {
    let mut places: Vec<_> = all.iter().map(key).zip(0_usize..).collect();
    places.sort_unstable();
    places.into_iter().map(|(_, place)| all[place]).collect()
}

/// The tempos of some music, and with them the time at each tick.
#[derive(Debug, Clone)]
pub(crate) struct Paces {
    /// Ticks in a quarter note.
    pub(crate) quarter: NonZeroU32,
    /// In the order of time. The first one begins with the music.
    all: Vec<Pace>,
}

#[derive(Debug, Clone, Copy)]
struct Pace {
    at: i64,
    /// The time at which it begins.
    seconds: f64,
    tempo: Tempo,
}

/// Of tempos and other values that follow each other faster than this, in seconds, only the last one
/// counts.
pub(crate) const SHORTEST: f64 = 0.005;

#[expect(
    clippy::cast_precision_loss,
    reason = "exact for each file that is read"
)]
impl Paces {
    pub(crate) fn new(quarter: NonZeroU32, tempo: Tempo) -> Self {
        let first = Pace {
            at: 0,
            seconds: 0.0,
            tempo,
        };
        Self {
            quarter,
            all: vec![first],
        }
    }

    /// Another tempo from here on. This is after all that are there.
    pub(crate) fn add(&mut self, at: i64, tempo: Tempo) {
        let seconds = self.seconds(at as f64);
        let last = self.all.last_mut().expect("there is always one");
        if at == last.at || seconds - last.seconds < SHORTEST {
            last.tempo = tempo;
        } else if last.tempo != tempo {
            self.all.push(Pace { at, seconds, tempo });
        }
    }

    /// Each tempo and where it begins.
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (i64, Tempo)> {
        self.all.iter().map(|pace| (pace.at, pace.tempo))
    }

    /// The tempo at a tick.
    pub(crate) fn tempo(&self, at: i64) -> Tempo {
        self.last(|pace| pace.at <= at).tempo
    }

    /// The time of a tick.
    pub(crate) fn seconds(&self, at: f64) -> f64 {
        let pace = self.last(|pace| pace.at as f64 <= at);
        pace.seconds + (at - pace.at as f64) * self.length(pace.tempo)
    }

    /// The tick at a time.
    pub(crate) fn at(&self, seconds: f64) -> f64 {
        let pace = self.last(|pace| pace.seconds <= seconds);
        pace.at as f64 + (seconds - pace.seconds) / self.length(pace.tempo)
    }

    /// The length of a tick in seconds.
    fn length(&self, tempo: Tempo) -> f64 {
        60_000.0 / (f64::from(tempo.milli_bpm()) * f64::from(self.quarter.get()))
    }

    fn last(&self, is_before: impl Fn(&Pace) -> bool) -> &Pace {
        let next = self.all.partition_point(is_before);
        &self.all[next.saturating_sub(1)]
    }
}

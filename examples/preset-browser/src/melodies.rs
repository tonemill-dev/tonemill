//! What the instruments play: short loops, as data.

/// A loop.
#[derive(Debug)]
pub(crate) struct Melody {
    /// Its name.
    pub(crate) name: &'static str,
    /// The heading under which it is listed, together with its neighbours.
    pub(crate) group: &'static str,
    /// What one hears with it.
    pub(crate) text: &'static str,
    /// Its length in sixteenths.
    pub(crate) length: u32,
    /// Its notes, in any order.
    pub(crate) notes: fn() -> Vec<Written>,
    /// What changes while they are held, in the order of time.
    pub(crate) moves: &'static [Move],
    /// What the foot does on the sustain pedal, in the order of time. The pedal is up when the melody
    /// begins, and stays where it is from the end of the loop to its start.
    pub(crate) pedal: fn() -> Vec<Press>,
}

/// A note. All times are in sixteenths from the start of the loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Written {
    pub(crate) start: u32,
    pub(crate) length: u32,
    /// As in MIDI.
    pub(crate) pitch: u8,
    /// From 0 to 1.
    pub(crate) velocity: f64,
}

/// Something about a note goes elsewhere in a straight line. Times are in sixteenths from the start of
/// the loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Move {
    /// The place of the note in the list.
    pub(crate) note: usize,
    pub(crate) start: u32,
    /// How long it takes. A move of length 0 at the start of a note says how the note begins.
    pub(crate) length: u32,
    pub(crate) to: To,
}

/// What a note goes to. It begins with no bend, pressure 0 and timbre 0.5.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum To {
    /// So many semitones from its key.
    Bend(f64),
    /// How hard the key is held down, from 0 to 1.
    Pressure(f64),
    /// From 0 to 1.
    Timbre(f64),
}

/// The pedal goes somewhere in a straight line. Times are in parts of a sixteenth, as the foot is a
/// little later than the hands: it changes the pedal just after a new harmony, and not on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Press {
    pub(crate) start: u32,
    pub(crate) length: u32,
    /// From 0, which is up, to 1. In between, the dampers only touch the strings.
    pub(crate) to: f64,
}

impl Melody {
    /// What moves in it: bend, pressure, timbre and the pedal.
    pub(crate) fn uses(&self) -> [bool; 4] {
        let moves = |kind: fn(&To) -> bool| self.moves.iter().any(|one| kind(&one.to));
        [
            moves(|to| matches!(to, To::Bend(_))),
            moves(|to| matches!(to, To::Pressure(_))),
            moves(|to| matches!(to, To::Timbre(_))),
            !(self.pedal)().is_empty(),
        ]
    }
}

/// So many parts of a sixteenth are the unit of the pedal.
pub(crate) const PARTS: u32 = 4;

/// Sixteenths in a bar of 4/4.
const BAR: u32 = 16;
/// Of 3/4.
const THREE_FOUR: u32 = 12;
/// And of 6/8.
const SIX_EIGHTHS: u32 = 12;

const LINES: &str = "Melodies";
const HARMONY: &str = "Chords";
const PEDAL: &str = "With the sustain pedal";
const BASS: &str = "Bass";
const COMPARING: &str = "To compare sounds";
const RHYTHM: &str = "Beats";

/// For everything with a pitch.
pub(crate) const TUNES: &[Melody] = &[
    Melody {
        name: "Slow line",
        group: LINES,
        text: "A calm melody. Some of its notes overlap, so that a glide is heard.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 9, 69, 0.7),
                (8, 8, 72, 0.65),
                (16, 13, 71, 0.7),
                (28, 5, 67, 0.6),
                (32, 17, 69, 0.7),
                (48, 10, 64, 0.55),
                (64, 9, 65, 0.65),
                (72, 9, 69, 0.7),
                (80, 9, 72, 0.75),
                (88, 8, 76, 0.85),
                (96, 13, 74, 0.8),
                (108, 5, 71, 0.65),
                (112, 11, 69, 0.6),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Low line",
        group: LINES,
        text: "Long, low notes with room between them.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 14, 45, 0.7),
                (16, 12, 48, 0.6),
                (32, 14, 43, 0.7),
                (48, 6, 45, 0.55),
                (56, 7, 47, 0.6),
                (64, 14, 48, 0.75),
                (80, 12, 52, 0.7),
                (96, 14, 50, 0.65),
                (112, 13, 45, 0.6),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Bends and pressure",
        group: LINES,
        text: "Notes that bend, swell and change their colour while they are held.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 12, 69, 0.7),
                (12, 4, 72, 0.65),
                (16, 14, 74, 0.7),
                (32, 15, 71, 0.7),
                (48, 14, 64, 0.6),
                (64, 6, 67, 0.7),
                (69, 12, 69, 0.75),
                (84, 11, 76, 0.8),
                (96, 14, 74, 0.75),
                (112, 12, 69, 0.6),
            ])
        },
        moves: &[
            moved(0, 0, 0, To::Bend(-2.0)),
            moved(0, 1, 2, To::Bend(0.0)),
            moved(0, 6, 4, To::Pressure(0.7)),
            moved(0, 10, 2, To::Pressure(0.0)),
            moved(2, 22, 2, To::Bend(2.0)),
            moved(2, 26, 2, To::Bend(0.0)),
            moved(3, 34, 5, To::Timbre(1.0)),
            moved(3, 41, 5, To::Timbre(0.5)),
            moved(4, 50, 8, To::Pressure(1.0)),
            moved(4, 58, 4, To::Pressure(0.0)),
            moved(6, 74, 2, To::Bend(3.0)),
            moved(6, 78, 2, To::Bend(0.0)),
            moved(7, 88, 1, To::Bend(-2.0)),
            moved(7, 91, 1, To::Bend(0.0)),
            moved(8, 98, 6, To::Timbre(0.0)),
            moved(8, 104, 4, To::Timbre(0.5)),
            moved(9, 113, 5, To::Pressure(0.8)),
            moved(9, 119, 5, To::Bend(-12.0)),
        ],
        pedal: Vec::new,
    },
    Melody {
        name: "Call and answer",
        group: LINES,
        text: "A short phrase, an answer below it, and long rests in which each sound dies away.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 2, 76, 0.85),
                (2, 2, 74, 0.7),
                (4, 4, 72, 0.8),
                (32, 2, 60, 0.6),
                (34, 2, 62, 0.6),
                (36, 4, 57, 0.7),
                (64, 1, 79, 0.9),
                (66, 1, 79, 0.7),
                (68, 3, 76, 0.85),
                (96, 2, 55, 0.6),
                (98, 2, 59, 0.6),
                (100, 6, 57, 0.65),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Two hands",
        group: LINES,
        text: "A melody above a moving bass, high and low at once.",
        length: 4 * BAR,
        notes: || {
            written(&[
                (0, 8, 38, 0.6),
                (8, 4, 45, 0.5),
                (12, 4, 53, 0.5),
                (16, 8, 43, 0.6),
                (24, 4, 50, 0.5),
                (28, 4, 59, 0.5),
                (32, 8, 36, 0.6),
                (40, 4, 48, 0.5),
                (44, 4, 55, 0.5),
                (48, 8, 45, 0.6),
                (56, 4, 52, 0.5),
                (60, 4, 61, 0.5),
                (0, 6, 77, 0.8),
                (6, 2, 76, 0.6),
                (8, 4, 74, 0.7),
                (12, 4, 69, 0.6),
                (16, 8, 71, 0.75),
                (24, 2, 74, 0.6),
                (26, 2, 76, 0.65),
                (28, 4, 77, 0.75),
                (32, 6, 76, 0.8),
                (38, 2, 72, 0.6),
                (40, 6, 67, 0.65),
                (46, 2, 69, 0.55),
                (48, 4, 73, 0.75),
                (52, 4, 76, 0.7),
                (56, 6, 69, 0.65),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Chords",
        group: HARMONY,
        text: "Four notes at a time, each chord a bar long.",
        length: 8 * BAR,
        notes: || chords(&PROGRESSION, &[(0, 15)], 0.6),
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Short chords",
        group: HARMONY,
        text: "The same chords, played briefly between the beats.",
        length: 8 * BAR,
        notes: || chords(&PROGRESSION, &[(2, 2), (6, 1), (10, 2), (13, 1)], 0.75),
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Slow chords",
        group: HARMONY,
        text: "Some of the five voices hold on while the others move.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 32, 45, 0.6),
                (32, 32, 41, 0.6),
                (64, 32, 48, 0.6),
                (96, 30, 43, 0.6),
                (0, 96, 52, 0.55),
                (96, 30, 50, 0.55),
                (0, 64, 60, 0.55),
                (64, 62, 55, 0.55),
                (0, 32, 67, 0.55),
                (32, 32, 69, 0.55),
                (64, 62, 67, 0.55),
                (0, 32, 71, 0.6),
                (32, 64, 72, 0.6),
                (96, 30, 71, 0.6),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Rising arpeggio",
        group: HARMONY,
        text: "Broken chords from low to high, where each note is held for the next ones.",
        length: 4 * BAR,
        notes: || {
            const CHORDS: [[u8; 8]; 4] = [
                [50, 57, 60, 65, 69, 72, 76, 81],
                [46, 53, 60, 62, 65, 69, 74, 77],
                [48, 55, 60, 64, 67, 71, 74, 79],
                [45, 52, 57, 61, 64, 69, 73, 76],
            ];
            let bars = (0..).step_by(BAR as usize).zip(CHORDS);
            let notes = bars.flat_map(|(bar, chord)| {
                (0..)
                    .step_by(2)
                    .zip(chord)
                    .map(move |(step, pitch)| Written {
                        start: bar + step,
                        length: BAR - step,
                        pitch,
                        velocity: if step == 0 { 0.75 } else { 0.55 },
                    })
            });
            notes.collect()
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Fast notes",
        group: HARMONY,
        text: "Broken chords in even sixteenths, up and down.",
        length: 4 * BAR,
        notes: || {
            const CHORDS: [[u8; 5]; 4] = [
                [57, 64, 69, 72, 76],
                [53, 60, 65, 69, 72],
                [60, 64, 67, 72, 76],
                [55, 62, 67, 71, 74],
            ];
            const WAY: [usize; 16] = [0, 1, 2, 3, 4, 3, 2, 1, 2, 3, 4, 3, 2, 3, 2, 1];
            let bars = (0..).step_by(BAR as usize).zip(CHORDS);
            let notes = bars.flat_map(|(bar, chord)| {
                (0..).zip(WAY).map(move |(step, place)| Written {
                    start: bar + step,
                    length: 1,
                    pitch: chord[place],
                    velocity: if step % 4 == 0 { 0.8 } else { 0.55 },
                })
            });
            notes.collect()
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Broken chords",
        group: PEDAL,
        text: "A melody over a slow broken left hand. The pedal is changed with each harmony.",
        length: 8 * BAR,
        notes: || {
            let left = (0..).step_by(BAR as usize).zip([
                [41, 48, 52, 57],
                [40, 47, 50, 55],
                [38, 45, 48, 53],
                [36, 43, 48, 52],
                [34, 41, 50, 57],
                [33, 40, 48, 55],
                [31, 38, 46, 53],
                [36, 43, 46, 52],
            ]);
            let left = left.flat_map(|(bar, [low, second, third, high])| {
                let keys = [low, second, third, high, third, second, third, second];
                (bar..).step_by(2).zip(keys).map(move |(start, pitch)| {
                    // The hand waits on the first one until the pedal is down.
                    if start == bar {
                        (start, 3, pitch, 0.5)
                    } else {
                        (start, 2, pitch, 0.35)
                    }
                })
            });
            let mut notes = written(&left.collect::<Vec<_>>());
            notes.extend(written(&[
                (0, 12, 69, 0.65),
                (12, 4, 72, 0.6),
                (16, 8, 71, 0.65),
                (24, 8, 67, 0.55),
                (32, 4, 69, 0.55),
                (36, 4, 65, 0.5),
                (40, 8, 64, 0.55),
                (48, 16, 67, 0.55),
                (64, 6, 74, 0.7),
                (70, 2, 72, 0.6),
                (72, 8, 69, 0.6),
                (80, 12, 72, 0.7),
                (92, 4, 71, 0.55),
                (96, 8, 70, 0.6),
                (104, 4, 69, 0.55),
                (108, 4, 67, 0.5),
                (112, 8, 67, 0.55),
                (120, 4, 70, 0.55),
                (124, 4, 72, 0.6),
            ]));
            notes
        },
        moves: &[],
        pedal: || changed((0..8).map(|bar| bar * BAR), 3),
    },
    Melody {
        name: "Low note and chords",
        group: PEDAL,
        text: "A slow waltz. The pedal holds the low note while the hand goes up to the chords.",
        length: 8 * THREE_FOUR,
        notes: || {
            let left = (0..).step_by(THREE_FOUR as usize).zip([
                (33, [57, 60, 64]),
                (38, [57, 62, 65]),
                (31, [59, 62, 65]),
                (36, [55, 60, 64]),
                (29, [57, 60, 65]),
                (35, [57, 62, 65]),
                (40, [56, 62, 64]),
                (33, [57, 60, 64]),
            ]);
            let left = left.flat_map(|(bar, (low, chord))| {
                let chords = [4, 8].into_iter().flat_map(move |beat| {
                    chord
                        .into_iter()
                        .map(move |pitch| (bar + beat, 2, pitch, 0.35))
                });
                std::iter::once((bar, 3, low, 0.55)).chain(chords)
            });
            let mut notes = written(&left.collect::<Vec<_>>());
            notes.extend(written(&[
                (0, 8, 76, 0.65),
                (8, 4, 72, 0.55),
                (12, 8, 77, 0.7),
                (20, 2, 76, 0.55),
                (22, 2, 74, 0.55),
                (24, 8, 74, 0.65),
                (32, 4, 71, 0.55),
                (36, 12, 72, 0.6),
                (48, 6, 81, 0.75),
                (54, 2, 79, 0.6),
                (56, 4, 77, 0.6),
                (60, 8, 77, 0.65),
                (68, 4, 74, 0.55),
                (72, 4, 71, 0.6),
                (76, 4, 74, 0.6),
                (80, 4, 68, 0.55),
                (84, 12, 69, 0.6),
            ]));
            notes
        },
        moves: &[],
        pedal: || changed((0..8).map(|bar| bar * THREE_FOUR), 3),
    },
    Melody {
        name: "High bells",
        group: PEDAL,
        text: "High chords that are struck briefly, and ring into each other for two bars at a time.",
        length: 8 * BAR,
        notes: || {
            let chords: [(u32, &[u8], f64); 16] = [
                (0, &[43], 0.45),
                (0, &[74, 79, 83], 0.55),
                (6, &[81, 86], 0.45),
                (12, &[78, 83, 90], 0.6),
                (32, &[36], 0.45),
                (32, &[76, 79, 83], 0.55),
                (38, &[86, 91], 0.45),
                (44, &[83, 88], 0.55),
                (64, &[45], 0.45),
                (64, &[72, 76, 83], 0.55),
                (70, &[79, 84], 0.45),
                (76, &[81, 88], 0.6),
                (96, &[38], 0.45),
                (96, &[74, 79, 81], 0.5),
                (102, &[81, 86], 0.45),
                (108, &[78, 84, 90], 0.55),
            ];
            let notes = chords.iter().flat_map(|&(start, chord, velocity)| {
                chord.iter().map(move |&pitch| (start, 3, pitch, velocity))
            });
            written(&notes.collect::<Vec<_>>())
        },
        moves: &[],
        pedal: || changed((0..4).map(|harmony| harmony * 2 * BAR), 3),
    },
    Melody {
        name: "Long wash",
        group: PEDAL,
        text: "Slow notes over a low one that rings for four bars. On a piano, half a pedal thins them out.",
        length: 8 * BAR,
        notes: || {
            written(&[
                (0, 6, 26, 0.55),
                (0, 6, 38, 0.65),
                (4, 4, 65, 0.45),
                (8, 4, 69, 0.5),
                (12, 4, 72, 0.5),
                (16, 6, 76, 0.6),
                (22, 2, 74, 0.45),
                (24, 8, 72, 0.5),
                (32, 4, 67, 0.45),
                (36, 4, 71, 0.5),
                (40, 4, 74, 0.5),
                (44, 4, 76, 0.5),
                (48, 8, 77, 0.6),
                (56, 8, 76, 0.5),
                (64, 6, 31, 0.55),
                (64, 6, 43, 0.65),
                (68, 4, 65, 0.45),
                (72, 4, 71, 0.5),
                (76, 4, 74, 0.5),
                (80, 6, 77, 0.6),
                (86, 2, 76, 0.45),
                (88, 8, 74, 0.5),
                (96, 4, 64, 0.45),
                (100, 4, 67, 0.5),
                (104, 4, 72, 0.5),
                (108, 4, 74, 0.5),
                (112, 8, 76, 0.6),
                (120, 8, 69, 0.45),
            ])
        },
        moves: &[],
        pedal: || {
            let presses = (0..8).flat_map(|bar| {
                let up = if bar % 4 == 0 { 0.0 } else { 0.5 };
                change(bar * BAR, 4, up)
            });
            presses.collect()
        },
    },
    Melody {
        name: "Without and with",
        group: PEDAL,
        text: "The same short notes twice: first without the pedal, and then with it.",
        length: 8 * BAR,
        notes: || {
            let bars = [
                [45, 52, 57, 60, 64, 69, 64, 60],
                [41, 48, 53, 57, 60, 65, 60, 57],
                [36, 43, 52, 55, 60, 64, 60, 55],
                [43, 50, 55, 59, 62, 67, 62, 59],
            ];
            let keys = bars.iter().chain(&bars).flatten();
            let notes = (0..).step_by(2).zip(keys).map(|(start, &pitch)| {
                // The hand waits on the first one until the pedal is down.
                if start % BAR == 0 {
                    (start, 2, pitch, 0.7)
                } else {
                    (start, 1, pitch, 0.5)
                }
            });
            written(&notes.collect::<Vec<_>>())
        },
        moves: &[],
        pedal: || {
            // It goes up a moment after the loop has begun again.
            let mut presses = vec![pressed(1, 2, 0.0)];
            presses.extend(changed((4..8).map(|bar| bar * BAR), 2));
            presses
        },
    },
    Melody {
        name: "Bass line",
        group: BASS,
        text: "Low notes, soft and hard ones, short and slurred.",
        length: 4 * BAR,
        notes: || {
            written(&[
                (0, 3, 33, 0.9),
                (3, 2, 45, 0.55),
                (6, 3, 43, 0.65),
                (8, 4, 40, 0.8),
                (12, 2, 36, 0.6),
                (14, 2, 38, 0.6),
                (16, 3, 41, 0.9),
                (19, 2, 41, 0.5),
                (22, 3, 45, 0.65),
                (24, 4, 48, 0.8),
                (28, 2, 45, 0.6),
                (30, 2, 43, 0.6),
                (32, 3, 36, 0.9),
                (35, 2, 48, 0.55),
                (38, 3, 43, 0.65),
                (40, 4, 40, 0.8),
                (44, 2, 43, 0.6),
                (46, 2, 40, 0.6),
                (48, 3, 43, 0.9),
                (51, 2, 43, 0.5),
                (54, 3, 38, 0.65),
                (56, 4, 40, 0.85),
                (60, 3, 32, 0.7),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Leaping bass",
        group: BASS,
        text: "Off the beat, with rests and octaves, for how fast a sound begins and ends.",
        length: 4 * BAR,
        notes: || {
            written(&[
                (0, 2, 38, 0.9),
                (3, 1, 50, 0.6),
                (6, 2, 38, 0.7),
                (10, 1, 50, 0.65),
                (11, 2, 45, 0.7),
                (16, 2, 38, 0.9),
                (19, 1, 50, 0.6),
                (23, 3, 41, 0.8),
                (28, 1, 53, 0.65),
                (30, 2, 43, 0.7),
                (35, 3, 43, 0.85),
                (39, 1, 55, 0.6),
                (42, 2, 43, 0.7),
                (46, 1, 55, 0.6),
                (47, 3, 46, 0.8),
                (54, 1, 45, 0.7),
                (55, 1, 57, 0.6),
                (58, 2, 45, 0.75),
                (62, 1, 40, 0.6),
                (63, 1, 37, 0.65),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Long note",
        group: COMPARING,
        text: "One note for three bars and a bar of rest, for sounds that move by themselves.",
        length: 4 * BAR,
        notes: || written(&[(0, 3 * BAR, 45, 0.8)]),
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Five octaves",
        group: COMPARING,
        text: "One long note in each octave, from low to high.",
        length: 10 * BAR,
        notes: || {
            written(&[
                (0, 24, 33, 0.75),
                (32, 24, 45, 0.75),
                (64, 24, 57, 0.75),
                (96, 24, 69, 0.75),
                (128, 24, 81, 0.75),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Rising strength",
        group: COMPARING,
        text: "The same key from soft to hard, first low and then high.",
        length: 4 * BAR,
        notes: || {
            let notes = (1..=8).flat_map(|level| {
                [(0, 45), (2 * BAR, 69)].map(|(start, pitch)| Written {
                    start: start + 4 * (level - 1),
                    length: 3,
                    pitch,
                    velocity: f64::from(level) / 8.0,
                })
            });
            notes.collect()
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Whole range",
        group: COMPARING,
        text: "A scale over five octaves, for what changes with the height and what stays.",
        length: 5 * BAR,
        notes: || {
            let scale = (36..=96).filter(|key| [0, 2, 4, 5, 7, 9, 11].contains(&(key % 12)));
            let notes = (0..).step_by(2).zip(scale);
            notes
                .map(|(start, pitch)| Written {
                    start,
                    length: 2,
                    pitch,
                    velocity: 0.7,
                })
                .collect()
        },
        moves: &[],
        pedal: Vec::new,
    },
];

/// For a drum kit in the order of General MIDI.
pub(crate) const BEATS: &[Melody] = &[
    Melody {
        name: "Plain beat",
        group: RHYTHM,
        text: "Bass drum, snare and hi-hat.",
        length: 2 * BAR,
        notes: || {
            strokes(&[
                (36, 0.9, &[0, 7, 10, 16, 26]),
                (38, 0.85, &[4, 12, 20, 28]),
                (
                    42,
                    0.55,
                    &[0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28],
                ),
                (46, 0.6, &[30]),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Sparse beat",
        group: RHYTHM,
        text: "Few strokes with room between them, so that each one rings out.",
        length: 4 * BAR,
        notes: || {
            strokes(&[
                (36, 0.9, &[0, 22, 32, 54]),
                (37, 0.65, &[8, 40]),
                (38, 0.7, &[24, 56]),
                (44, 0.4, &[4, 12, 20, 28, 36, 44, 52, 60]),
                (53, 0.45, &[14, 46]),
                (41, 0.6, &[62]),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Busy beat",
        group: RHYTHM,
        text: "Soft and hard strokes close together, with cymbals and toms.",
        length: 4 * BAR,
        notes: || {
            strokes(&[
                (49, 0.8, &[0]),
                (36, 0.9, &[0, 3, 8, 11, 16, 19, 26, 32, 35, 40, 43, 48, 51]),
                (38, 0.85, &[4, 12, 20, 28, 36, 44, 52]),
                (38, 0.25, &[7, 9, 15, 23, 25, 39, 41, 47]),
                (
                    51,
                    0.6,
                    &[2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30],
                ),
                (42, 0.5, &[32, 34, 36, 38, 40, 42, 44, 46, 48, 50, 52]),
                (42, 0.25, &[33, 35, 37, 39, 41, 43, 45, 47, 49, 51]),
                (50, 0.75, &[54, 55]),
                (47, 0.8, &[56, 57, 58]),
                (43, 0.85, &[60, 61, 62]),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Beat in six",
        group: RHYTHM,
        text: "Six eighths in a bar, with soft strokes between the loud ones.",
        length: 4 * SIX_EIGHTHS,
        notes: || {
            strokes(&[
                (36, 0.9, &[0, 10, 12, 24, 34, 36, 40]),
                (38, 0.85, &[6, 18, 30, 42]),
                (38, 0.25, &[4, 9, 16, 21, 28, 33]),
                (42, 0.6, &[0, 6, 12, 18, 24, 30, 36, 42]),
                (
                    42,
                    0.35,
                    &[2, 4, 8, 10, 14, 16, 20, 22, 26, 28, 32, 34, 38, 40],
                ),
                (48, 0.7, &[43, 44]),
                (45, 0.75, &[45]),
                (41, 0.8, &[46, 47]),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Hand drums",
        group: RHYTHM,
        text: "Congas, bongos, maracas, claves and a cowbell.",
        length: 2 * BAR,
        notes: || {
            strokes(&[
                (62, 0.5, &[0, 2, 8, 16, 18, 24]),
                (63, 0.75, &[3, 10, 12, 19, 26]),
                (64, 0.8, &[6, 14, 22, 27, 30]),
                (60, 0.6, &[4, 5, 21]),
                (61, 0.65, &[15, 31]),
                (70, 0.5, &[0, 4, 8, 12, 16, 20, 24, 28]),
                (70, 0.3, &[2, 6, 10, 14, 18, 22, 26, 30]),
                (75, 0.5, &[0, 5, 11, 20, 25]),
                (56, 0.4, &[8, 24]),
            ])
        },
        moves: &[],
        pedal: Vec::new,
    },
    Melody {
        name: "Rolls and cymbals",
        group: COMPARING,
        text: "A snare and a cymbal from soft to loud, and a cymbal that a hand stops.",
        length: 4 * BAR,
        notes: || {
            let mut notes = written(&[
                (16, 12, 49, 0.9),
                (48, 12, 49, 0.9),
                (16, 2, 36, 0.9),
                (48, 2, 36, 0.9),
            ]);
            for (first, pitch) in [(0, 38), (32, 57)] {
                notes.extend((0..BAR).map(|step| Written {
                    start: first + step,
                    length: 1,
                    pitch,
                    velocity: 0.1 + 0.05 * f64::from(step),
                }));
            }
            notes
        },
        moves: &[
            moved(0, 22, 1, To::Pressure(1.0)),
            moved(1, 50, 8, To::Timbre(0.0)),
        ],
        pedal: Vec::new,
    },
    Melody {
        name: "One after the other",
        group: COMPARING,
        text: "Every sound of the kit in the order of its keys, one on each beat.",
        length: 12 * BAR,
        notes: || {
            let keys = (0..).step_by(4).zip(35..=81);
            let notes = keys.map(|(start, pitch)| Written {
                start,
                length: 2,
                pitch,
                velocity: 0.8,
            });
            notes.collect()
        },
        moves: &[],
        pedal: Vec::new,
    },
];

/// The pedal is changed at each of these sixteenths: it goes up a moment after the new harmony is struck,
/// so that the old one ends, and is down again when the hand leaves the first keys, this many sixteenths
/// later. The dampers of a piano need that time for the low strings.
fn changed(harmonies: impl Iterator<Item = u32>, first: u32) -> Vec<Press> {
    harmonies
        .flat_map(|start| change(start, first, 0.0))
        .collect()
}

/// One of these changes, which goes up only as far as this.
fn change(start: u32, first: u32, up: f64) -> [Press; 2] {
    let [start, end] = [start, start + first].map(|sixteenth| PARTS * sixteenth);
    [pressed(start + 1, 1, up), pressed(end - 2, 2, 1.0)]
}

const fn pressed(start: u32, length: u32, to: f64) -> Press {
    Press { start, length, to }
}

/// One chord for each bar, from the lowest note to the highest.
const PROGRESSION: [[u8; 4]; 8] = [
    [57, 60, 64, 67],
    [53, 57, 60, 64],
    [55, 60, 64, 67],
    [55, 59, 62, 67],
    [57, 60, 64, 69],
    [50, 57, 60, 65],
    [52, 57, 59, 64],
    [52, 56, 59, 64],
];

/// Notes by start, length, pitch and velocity.
fn written(notes: &[(u32, u32, u8, f64)]) -> Vec<Written> {
    let notes = notes
        .iter()
        .map(|&(start, length, pitch, velocity)| Written {
            start,
            length,
            pitch,
            velocity,
        });
    notes.collect()
}

const fn moved(note: usize, start: u32, length: u32, to: To) -> Move {
    Move {
        note,
        start,
        length,
        to,
    }
}

/// Every chord at each of these starts in its bar, with these lengths.
fn chords(progression: &[[u8; 4]], rhythm: &[(u32, u32)], velocity: f64) -> Vec<Written> {
    let bars = (0..).step_by(BAR as usize).zip(progression);
    let notes = bars.flat_map(|(bar, chord)| {
        rhythm.iter().flat_map(move |&(start, length)| {
            chord.iter().map(move |&pitch| Written {
                start: bar + start,
                length,
                pitch,
                velocity,
            })
        })
    });
    notes.collect()
}

/// Strokes by key, velocity and starts.
fn strokes(lines: &[(u8, f64, &[u32])]) -> Vec<Written> {
    let notes = lines.iter().flat_map(|&(pitch, velocity, starts)| {
        starts.iter().map(move |&start| Written {
            start,
            length: 1,
            pitch,
            velocity,
        })
    });
    notes.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A move would do nothing before or after its note, and two at once would be one.
    #[test]
    fn every_move_belongs_to_a_note_that_is_held() {
        for melody in TUNES.iter().chain(BEATS) {
            let notes = (melody.notes)();
            assert!(melody.moves.is_sorted_by_key(|one| one.start));
            for (index, one) in melody.moves.iter().enumerate() {
                let (note, end) = (notes[one.note], one.start + one.length);
                assert!(note.start <= one.start && end <= note.start + note.length);
                let kind = std::mem::discriminant(&one.to);
                let mut later = melody.moves[index + 1..].iter();
                let next = later.find(|other| {
                    other.note == one.note && std::mem::discriminant(&other.to) == kind
                });
                assert!(next.is_none_or(|next| next.start >= end), "{one:?}");
            }
        }
    }

    /// The foot does one thing at a time. What only holds notes or lets go of them, as in most
    /// instruments, does so at the start of a way, so a way through the middle has to be short.
    #[test]
    fn the_foot_does_one_thing_at_a_time() {
        for melody in TUNES.iter().chain(BEATS) {
            let presses = (melody.pedal)();
            let mut from = presses.last().map_or(0.0, |last| last.to);
            for (index, one) in presses.iter().enumerate() {
                let end = one.start + one.length;
                let next = presses.get(index + 1);
                assert!(next.is_none_or(|next| next.start >= end), "{one:?}");
                assert!(end <= PARTS * melody.length && (0.0..=1.0).contains(&one.to));
                assert!((from >= 0.5) == (one.to >= 0.5) || one.length <= PARTS);
                from = one.to;
            }
            // A note whose key goes up while the pedal is on its way down would be cut in a piano.
            for note in (melody.notes)() {
                let up = PARTS * (note.start + note.length);
                let is_cut =
                    |one: &Press| one.to >= 0.5 && one.start <= up && up < one.start + one.length;
                assert!(!presses.iter().any(is_cut), "{}: {note:?}", melody.name);
            }
            // Otherwise all notes would pile up.
            assert!(presses.is_empty() || presses.iter().any(|one| one.to == 0.0));
        }
    }

    /// A list shows each group once.
    #[test]
    fn groups_stay_together_and_names_differ() {
        for melodies in [TUNES, BEATS] {
            let mut groups: Vec<_> = melodies.iter().map(|melody| melody.group).collect();
            groups.dedup();
            let mut names: Vec<_> = melodies.iter().map(|melody| melody.name).collect();
            for list in [&mut groups, &mut names] {
                let count = list.len();
                list.sort_unstable();
                list.dedup();
                assert_eq!(list.len(), count, "{list:?}");
            }
        }
    }

    /// Otherwise a note would hang over into the next round, or be cut off by itself.
    #[test]
    fn every_note_ends_within_its_loop_and_before_it_is_played_again() {
        for melody in TUNES.iter().chain(BEATS) {
            let mut notes = (melody.notes)();
            assert!(!notes.is_empty(), "{}", melody.name);
            notes.sort_by_key(|note| (note.pitch, note.start));
            for note in &notes {
                assert!(note.length > 0 && note.start + note.length <= melody.length);
                assert!(note.velocity > 0.0 && note.velocity <= 1.0);
            }
            for pair in notes.windows(2) {
                let [one, next] = [pair[0], pair[1]];
                let is_over = one.pitch != next.pitch || one.start + one.length <= next.start;
                assert!(is_over, "{}: {one:?} and {next:?}", melody.name);
            }
        }
    }
}

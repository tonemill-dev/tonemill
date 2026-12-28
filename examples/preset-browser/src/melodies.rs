//! What the instruments play: short loops in 4/4, as data.

/// A loop.
#[derive(Debug)]
pub(crate) struct Melody {
    /// Its name.
    pub(crate) name: &'static str,
    /// What one hears with it.
    pub(crate) text: &'static str,
    /// Its length in bars.
    pub(crate) bars: u32,
    /// Its notes, in any order.
    pub(crate) notes: fn() -> Vec<Written>,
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

/// Sixteenths in a bar.
pub(crate) const BAR: u32 = 16;

/// For everything with a pitch.
pub(crate) const TUNES: &[Melody] = &[
    Melody {
        name: "Slow line",
        text: "A calm melody. Some of its notes overlap, so that a glide is heard.",
        bars: 8,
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
    },
    Melody {
        name: "Low line",
        text: "Long, low notes with room between them.",
        bars: 8,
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
    },
    Melody {
        name: "Chords",
        text: "Four notes at a time, each chord a bar long.",
        bars: 8,
        notes: || chords(&PROGRESSION, &[(0, 15)], 0.6),
    },
    Melody {
        name: "Short chords",
        text: "The same chords, played briefly between the beats.",
        bars: 8,
        notes: || chords(&PROGRESSION, &[(2, 2), (6, 1), (10, 2), (13, 1)], 0.75),
    },
    Melody {
        name: "Bass line",
        text: "Low notes, soft and hard ones, short and slurred.",
        bars: 4,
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
    },
    Melody {
        name: "Fast notes",
        text: "Broken chords in even sixteenths, up and down.",
        bars: 4,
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
    },
    Melody {
        name: "Long note",
        text: "One note for three bars and a bar of rest, for sounds that move by themselves.",
        bars: 4,
        notes: || written(&[(0, 3 * BAR, 45, 0.8)]),
    },
];

/// For a drum kit in the order of General MIDI.
pub(crate) const BEATS: &[Melody] = &[
    Melody {
        name: "Plain beat",
        text: "Bass drum, snare and hi-hat.",
        bars: 2,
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
    },
    Melody {
        name: "Busy beat",
        text: "Soft and hard strokes close together, with cymbals and toms.",
        bars: 4,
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
    },
    Melody {
        name: "One after the other",
        text: "Every sound of the kit in the order of its keys, one on each beat.",
        bars: 12,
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
    },
];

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

    /// Otherwise a note would hang over into the next round, or be cut off by itself.
    #[test]
    fn every_note_ends_within_its_loop_and_before_it_is_played_again() {
        for melody in TUNES.iter().chain(BEATS) {
            let mut notes = (melody.notes)();
            assert!(!notes.is_empty(), "{}", melody.name);
            notes.sort_by_key(|note| (note.pitch, note.start));
            for note in &notes {
                assert!(note.length > 0 && note.start + note.length <= BAR * melody.bars);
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

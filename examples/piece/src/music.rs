//! The music. It is in D major, goes to F major for a waltz and to D minor for a dance in 7/8, and
//! comes back.
//!
//! One phrase holds it together: a step up, a leap of a fifth and a rest there. The string has it first,
//! at half the speed, and later the lead and others play it in every meter.

#![expect(clippy::too_many_lines, reason = "most of them are notes")]

use tonemill::curve::Shape::{Exponential, Linear, SShaped};
use tonemill::nodes::basic::gain;
use tonemill::nodes::{reverb, synthesizer};
use tonemill::unit::{Decibels, Hertz, Ratio, Seconds};

use crate::graph::{
    BASS, BELL, LEAD, LEAD_TO_ECHO, ORGAN, ORGAN_FADER, PAD, PIANO, PLUCK, PLUCK_TO_ECHO, ROOM,
};
use crate::score::Tone::{Bass, Voice};
use crate::score::{Chord, Score, Stroke, TempoChange};
use crate::sounds::key::{CRASH, HAT, KICK, OPEN_HAT, RIDE, SHAKER, SNARE, STICK, TOM};

/// All of it.
pub(crate) fn score() -> Score {
    let mut score = Score::new(84);
    dawn(&mut score);
    song(&mut score);
    waltz(&mut score);
    dance(&mut score);
    return_of_the_song(&mut score);
    dusk(&mut score);
    score
}

// The bell is an accent, far behind the others. Its strongest partials are its octave, the twelfth, and
// one that is no harmonic, a minor third above the note. So a note fits best on the root of a minor
// triad in the chord, like F sharp over D with C sharp.

/// Only the pad, the string and a little of the bell. The pad opens slowly.
fn dawn(score: &mut Score) {
    let mut part = score.part(6, [4, 4], None);
    let chords = [
        Chord::new(0, 0, D2, [A3, D4, E4, FS4]),
        Chord::new(2, 0, G2, [A3, B3, D4, FS4]),
        Chord::new(4, 0, B1, [A3, B3, D4, E4]),
        Chord::new(5, 0, A1, [G3, B3, D4, E4]),
    ];
    part.hold(PAD, 0.6, &chords);
    part.movement(
        PAD,
        synthesizer::CUTOFF,
        0,
        &[(6, 0, Hertz(1_300.0), Exponential)],
    );
    // The phrase, twice as slow as later.
    part.melody(
        PLUCK,
        &[
            (0, 8, 8, A4, 0.45),
            (1, 4, 4, B4, 0.4),
            (1, 8, 16, FS5, 0.6),
            (2, 12, 8, E5, 0.45),
            (3, 4, 16, D5, 0.45),
            (4, 0, 8, B4, 0.4),
            (4, 8, 14, D5, 0.5),
            (5, 8, 4, E5, 0.5),
            (5, 12, 2, FS4, 0.4),
            (5, 14, 2, G4, 0.45),
        ],
    );
    part.melody(
        BASS,
        &[
            (2, 0, 28, G2, 0.5),
            (4, 0, 14, B1, 0.5),
            (5, 0, 14, A1, 0.55),
        ],
    );
    part.beat(
        4..6,
        &[
            (SHAKER, 0, 0.3),
            (SHAKER, 4, 0.4),
            (SHAKER, 8, 0.3),
            (SHAKER, 12, 0.45),
        ],
    );
    part.melody(BELL, &[(1, 8, 16, FS4, 0.3), (5, 0, 14, E4, 0.34)]);
}

/// The chords under the first two phrases of the song, which come back at the end.
const SONG: [Chord; 10] = [
    Chord::new(0, 0, D2, [FS3, A3, CS4, E4]),
    Chord::new(1, 0, FS2, [FS3, A3, CS4, E4]),
    Chord::new(2, 0, G2, [FS3, A3, B3, D4]),
    Chord::new(3, 0, A2, [G3, A3, B3, D4]),
    Chord::new(3, 12, A2, [G3, A3, CS4, E4]),
    Chord::new(4, 0, B1, [FS3, A3, B3, D4]),
    Chord::new(5, 0, A1, [FS3, A3, CS4, E4]),
    Chord::new(6, 0, G1, [FS3, A3, B3, D4]),
    Chord::new(7, 0, E2, [G3, B3, D4, E4]),
    Chord::new(7, 8, A1, [G3, B3, D4, E4]),
];

/// The string sings the first phrase over the piano. Then it goes over to a figure, the lead and the
/// piano sing, and the drums join.
fn song(score: &mut Score) {
    let mut part = score.part(12, [4, 4], None);
    let last_phrase = [
        Chord::new(8, 0, G2, [A3, B3, D4, FS4]),
        Chord::new(9, 0, FS2, [A3, CS4, E4, FS4]),
        Chord::new(10, 0, E2, [G3, B3, D4, E4]),
        // A minor chord from the other side: it leads to F.
        Chord::new(11, 0, G2, [G3, BF3, D4, E4]),
    ];
    let chords = [&SONG[..], &last_phrase].concat();
    part.hold(PAD, 0.6, &chords);
    part.melody(
        PLUCK,
        &[
            (0, 0, 7, A4, 0.65),
            (0, 6, 3, B4, 0.6),
            (0, 8, 9, FS5, 0.75),
            (1, 0, 7, E5, 0.67),
            (1, 6, 3, CS5, 0.57),
            (1, 8, 9, A4, 0.6),
            (2, 0, 7, B4, 0.61),
            (2, 6, 3, CS5, 0.6),
            (2, 8, 5, D5, 0.65),
            (2, 12, 5, FS5, 0.7),
            (3, 0, 9, E5, 0.67),
            (3, 8, 5, D5, 0.6),
            (3, 12, 5, CS5, 0.55),
        ],
    );
    // The second phrase and the third: the lead, and the piano softly with it.
    let melody = [
        (4, 0, 7, A4, 0.58),
        (4, 6, 2, B4, 0.56),
        (4, 8, 9, FS5, 0.7),
        (5, 0, 7, A5, 0.74),
        (5, 6, 2, FS5, 0.58),
        (5, 8, 8, E5, 0.6),
        (6, 0, 7, D5, 0.58),
        (6, 6, 3, E5, 0.56),
        (6, 8, 5, FS5, 0.64),
        (6, 12, 5, B4, 0.53),
        (7, 0, 9, D5, 0.58),
        (7, 8, 8, E5, 0.6),
        (8, 0, 7, FS5, 0.68),
        (8, 6, 3, E5, 0.58),
        (8, 8, 8, D5, 0.58),
        (9, 0, 7, E5, 0.6),
        (9, 6, 3, CS5, 0.5),
        (9, 8, 8, A4, 0.53),
        (10, 0, 5, G4, 0.48),
        (10, 4, 5, B4, 0.53),
        (10, 8, 4, D5, 0.58),
        (10, 12, 5, FS5, 0.64),
        (11, 0, 14, E5, 0.58),
    ];
    part.melody(LEAD, &melody);
    part.melody(
        PIANO,
        &melody.map(|(bar, at, length, key, velocity)| (bar, at, length, key, velocity - 0.15)),
    );
    // The left hand: open tenths, which leave the middle to the pad.
    let left = [
        Stroke::new(0, 14, Bass(0), 0.4),
        Stroke::new(4, 10, Voice(1), 0.35),
        Stroke::new(8, 6, Voice(2), 0.38),
    ];
    part.figure(PIANO, 0..4, &chords, &left);
    part.figure(PIANO, 4..11, &chords, &left[..1]);

    part.figure(
        PLUCK,
        4..11,
        &chords,
        &[
            Stroke::new(0, 6, Voice(0), 0.5),
            Stroke::new(2, 6, Voice(1), 0.4),
            Stroke::new(4, 6, Voice(3), 0.48),
            Stroke::new(6, 6, Voice(2), 0.38),
            Stroke::new(8, 6, Voice(5), 0.5),
            Stroke::new(10, 6, Voice(3), 0.4),
            Stroke::new(12, 6, Voice(2), 0.42),
            Stroke::new(14, 6, Voice(1), 0.36),
        ],
    );

    part.figure(BASS, 0..4, &chords, &[Stroke::new(0, 15, Bass(0), 0.6)]);
    part.figure(
        BASS,
        4..11,
        &chords,
        &[
            Stroke::new(0, 9, Bass(0), 0.68),
            Stroke::new(10, 3, Bass(0), 0.5),
            Stroke::new(13, 3, Bass(7), 0.55),
        ],
    );
    part.melody(BASS, &[(11, 0, 13, G2, 0.6), (11, 12, 4, E2, 0.5)]);

    let hats = [
        (HAT, 2, 0.35),
        (HAT, 6, 0.42),
        (HAT, 10, 0.35),
        (HAT, 14, 0.45),
    ];
    part.beat(4..11, &hats);
    part.beat(4..11, &[(KICK, 0, 0.6), (KICK, 10, 0.45), (STICK, 8, 0.5)]);
    part.beat(
        8..11,
        &[
            (SHAKER, 0, 0.35),
            (SHAKER, 4, 0.5),
            (SHAKER, 8, 0.35),
            (SHAKER, 12, 0.5),
        ],
    );
    part.beat(7..8, &[(OPEN_HAT, 15, 0.35)]);
    part.beat(11..12, &[(KICK, 0, 0.5)]);
    part.melody(BELL, &[(5, 0, 14, FS4, 0.36), (11, 0, 14, G4, 0.36)]);
}

/// The lead sings the phrase in F major, over a bass that goes down step by step.
fn waltz(score: &mut Score) {
    let mut part = score.part(16, [3, 4], None);
    let chords = [
        Chord::new(0, 0, F2, [A3, C4, E4, G4]),
        Chord::new(1, 0, E2, [G3, C4, E4, G4]),
        Chord::new(2, 0, D2, [A3, C4, D4, F4]),
        Chord::new(3, 0, C2, [G3, A3, C4, E4]),
        Chord::new(4, 0, BF1, [A3, C4, D4, F4]),
        Chord::new(5, 0, A1, [A3, C4, D4, F4]),
        Chord::new(6, 0, G1, [G3, BF3, D4, F4]),
        Chord::new(7, 0, C2, [G3, BF3, D4, F4]),
        Chord::new(7, 8, C2, [G3, BF3, C4, E4]),
        Chord::new(8, 0, F2, [A3, C4, E4, G4]),
        Chord::new(9, 0, E2, [A3, CS4, E4, G4]),
        Chord::new(10, 0, D2, [A3, C4, D4, F4]),
        Chord::new(11, 0, C2, [A3, C4, D4, F4]),
        Chord::new(12, 0, BF1, [A3, C4, D4, F4]),
        Chord::new(13, 0, G1, [G3, BF3, D4, F4]),
        Chord::new(14, 0, E2, [G3, BF3, D4, E4]),
        Chord::new(15, 0, A1, [G3, A3, CS4, E4]),
    ];
    part.hold(PAD, 0.55, &chords);
    part.melody(
        LEAD,
        &[
            (0, 0, 5, C5, 0.6),
            (0, 4, 2, D5, 0.6),
            (0, 6, 7, A5, 0.72),
            (1, 0, 8, G5, 0.68),
            (1, 8, 4, E5, 0.55),
            (2, 0, 5, F5, 0.62),
            (2, 4, 5, E5, 0.58),
            (2, 8, 4, A4, 0.52),
            (3, 0, 7, C5, 0.56),
            (3, 6, 3, D5, 0.55),
            (3, 8, 4, E5, 0.58),
            (4, 0, 5, D5, 0.6),
            (4, 4, 2, F5, 0.62),
            (4, 6, 7, A5, 0.72),
            (5, 0, 4, G5, 0.66),
            (5, 4, 5, F5, 0.6),
            (5, 8, 4, C5, 0.54),
            (6, 0, 5, BF4, 0.54),
            (6, 4, 5, C5, 0.56),
            (6, 8, 4, D5, 0.6),
            (7, 0, 7, D5, 0.6),
            (7, 6, 3, C5, 0.54),
            (7, 8, 4, E5, 0.6),
            (8, 0, 5, C5, 0.62),
            (8, 4, 2, D5, 0.62),
            (8, 6, 7, A5, 0.75),
            (9, 0, 6, G5, 0.72),
            (9, 6, 3, E5, 0.6),
            (9, 8, 5, CS5, 0.58),
            (10, 0, 5, D5, 0.6),
            (10, 4, 5, E5, 0.62),
            (10, 8, 4, F5, 0.66),
            (11, 0, 9, A5, 0.74),
            (11, 8, 5, G5, 0.66),
            (12, 0, 5, F5, 0.66),
            (12, 4, 2, G5, 0.7),
            (12, 6, 7, C6, 0.84),
            (13, 0, 6, BF5, 0.78),
            (13, 6, 3, A5, 0.7),
            (13, 8, 4, G5, 0.64),
            (14, 0, 5, G5, 0.64),
            (14, 4, 5, E5, 0.6),
            (14, 8, 4, D5, 0.56),
            (15, 0, 4, CS5, 0.58),
            (15, 4, 9, E5, 0.52),
        ],
    );
    // Its last note goes far into the echo.
    let throw = [
        (15, 4, Ratio(0.5), Linear),
        (16, 0, Ratio(0.5), Linear),
        (16, 4, Ratio(0.2), Linear),
    ];
    part.movement_of_gain(LEAD_TO_ECHO, 15, &throw);

    part.figure(
        PIANO,
        0..15,
        &chords,
        &[
            Stroke::new(4, 3, Voice(1), 0.34),
            Stroke::new(4, 3, Voice(2), 0.34),
            Stroke::new(4, 3, Voice(3), 0.36),
            Stroke::new(8, 3, Voice(1), 0.28),
            Stroke::new(8, 3, Voice(2), 0.28),
            Stroke::new(8, 3, Voice(3), 0.3),
        ],
    );
    // An answer where the melody rests.
    part.melody(
        PIANO,
        &[
            (15, 0, 12, A2, 0.4),
            (15, 4, 8, G3, 0.34),
            (15, 8, 4, E4, 0.32),
        ],
    );
    part.figure(BASS, 0..8, &chords, &[Stroke::new(0, 10, Bass(0), 0.6)]);
    let steps = [
        Stroke::new(0, 8, Bass(0), 0.66),
        Stroke::new(8, 4, Bass(7), 0.46),
    ];
    part.figure(BASS, 8..9, &chords, &steps);
    part.figure(BASS, 10..14, &chords, &steps);
    // The fifth above the bass of bar 9 is not in its chord, the fourth is.
    part.melody(BASS, &[(9, 0, 8, E2, 0.66), (9, 8, 4, A2, 0.46)]);
    part.melody(BASS, &[(14, 0, 12, E2, 0.6), (15, 0, 12, A1, 0.62)]);
    part.figure(
        PLUCK,
        8..15,
        &chords,
        &[
            Stroke::new(0, 6, Voice(0), 0.42),
            Stroke::new(2, 6, Voice(2), 0.34),
            Stroke::new(4, 6, Voice(3), 0.4),
            Stroke::new(6, 6, Voice(5), 0.42),
            Stroke::new(8, 6, Voice(3), 0.36),
            Stroke::new(10, 6, Voice(2), 0.32),
        ],
    );
    part.beat(4..8, &[(SHAKER, 0, 0.4), (SHAKER, 8, 0.32)]);
    part.beat(
        8..15,
        &[
            (KICK, 0, 0.42),
            (SHAKER, 0, 0.45),
            (SHAKER, 4, 0.3),
            (SHAKER, 8, 0.36),
        ],
    );
    part.beat(8..15, &[(STICK, 8, 0.3), (HAT, 4, 0.3), (HAT, 8, 0.3)]);
    part.melody(
        BELL,
        &[
            (4, 0, 12, D4, 0.38),
            (7, 0, 12, G4, 0.38),
            (11, 0, 12, D4, 0.4),
        ],
    );
}

/// Seven eighths to a bar, in D minor. The string begins, the others join, and at the end it gets
/// faster.
fn dance(score: &mut Score) {
    let faster = TempoChange {
        from_bar: 12,
        bars: 4,
        to: 96,
    };
    let mut part = score.part(16, [7, 8], Some(faster));
    let chords = [
        Chord::new(0, 0, D2, [F3, A3, C4, E4]),
        Chord::new(2, 0, BF1, [F3, A3, C4, D4]),
        Chord::new(4, 0, B1, [F3, G3, B3, D4]),
        Chord::new(6, 0, C2, [E3, G3, C4, D4]),
        Chord::new(8, 0, D2, [F3, A3, C4, D4]),
        Chord::new(10, 0, BF1, [F3, A3, C4, D4]),
        Chord::new(12, 0, G1, [F3, G3, BF3, D4]),
        Chord::new(14, 0, A1, [G3, A3, D4, E4]),
        Chord::new(15, 0, A1, [G3, A3, CS4, E4]),
    ];
    // Two and two and three.
    let string = [
        Stroke::new(0, 5, Voice(0), 0.6),
        Stroke::new(2, 5, Voice(2), 0.42),
        Stroke::new(4, 5, Voice(1), 0.54),
        Stroke::new(6, 5, Voice(3), 0.42),
        Stroke::new(8, 5, Voice(5), 0.6),
        Stroke::new(10, 5, Voice(3), 0.44),
        Stroke::new(12, 5, Voice(2), 0.46),
    ];
    part.figure(PLUCK, 0..16, &chords, &string);
    part.hold(ORGAN, 0.5, &chords);
    part.movement(
        ORGAN_FADER,
        gain::GAIN,
        0,
        &[
            (0, 0, Decibels(-30.0), Linear),
            (6, 0, Decibels(-11.0), SShaped),
            (12, 0, Decibels(-9.0), Linear),
            (16, 0, Decibels(-6.0), Linear),
        ],
    );
    part.melody(
        LEAD,
        &[
            (4, 0, 5, G4, 0.5),
            (4, 4, 4, A4, 0.5),
            (4, 8, 14, E5, 0.62),
            (5, 8, 6, D5, 0.48),
            (6, 0, 5, E5, 0.5),
            (6, 4, 4, D5, 0.46),
            (6, 8, 14, G5, 0.6),
        ],
    );
    // The organ and the piano sing together.
    let melody = [
        (8, 0, 5, F5, 0.6),
        (8, 4, 5, E5, 0.56),
        (8, 8, 7, C5, 0.6),
        (9, 0, 9, A4, 0.54),
        (9, 8, 7, C5, 0.56),
        (10, 0, 5, D5, 0.6),
        (10, 4, 5, C5, 0.56),
        (10, 8, 7, A5, 0.7),
        (11, 0, 14, F5, 0.62),
        (12, 0, 5, BF4, 0.58),
        (12, 4, 5, D5, 0.62),
        (12, 8, 7, F5, 0.68),
        (13, 0, 9, A5, 0.74),
        (13, 8, 7, G5, 0.7),
        (14, 0, 5, D5, 0.66),
        (14, 4, 5, E5, 0.7),
        (14, 8, 7, A5, 0.8),
        (15, 0, 9, G5, 0.78),
        (15, 8, 7, E5, 0.76),
    ];
    part.melody(
        ORGAN,
        &melody.map(|(bar, at, length, key, velocity)| (bar, at, length, key, velocity + 0.2)),
    );
    part.melody(PIANO, &melody);
    let steps = [
        Stroke::new(0, 4, Bass(0), 0.62),
        Stroke::new(4, 3, Bass(7), 0.5),
        Stroke::new(8, 6, Bass(0), 0.6),
    ];
    part.figure(BASS, 0..4, &chords, &steps[..1]);
    // Here the bass has the third of the chord, and a fifth above it would hurt.
    part.melody(
        BASS,
        &[
            (4, 0, 12, B1, 0.62),
            (5, 0, 8, B1, 0.6),
            (5, 8, 6, G1, 0.55),
        ],
    );
    part.figure(BASS, 6..15, &chords, &steps);
    part.melody(
        BASS,
        &[
            (15, 0, 5, A1, 0.66),
            (15, 4, 5, B1, 0.66),
            (15, 8, 6, CS2, 0.72),
        ],
    );

    let shaker = [
        (SHAKER, 0, 0.5),
        (SHAKER, 4, 0.42),
        (SHAKER, 8, 0.5),
        (SHAKER, 10, 0.3),
        (SHAKER, 12, 0.36),
    ];
    part.beat(2..16, &shaker);
    part.beat(
        4..16,
        &[
            (KICK, 0, 0.6),
            (KICK, 8, 0.48),
            (STICK, 4, 0.4),
            (STICK, 12, 0.34),
        ],
    );
    part.beat(8..16, &[(HAT, 2, 0.35), (HAT, 6, 0.35), (HAT, 10, 0.4)]);
    part.beat(14..15, &[(TOM, 10, 0.4), (TOM, 12, 0.5)]);
    part.beat(
        15..16,
        &[
            (TOM, 0, 0.5),
            (TOM, 4, 0.56),
            (TOM, 8, 0.62),
            (SNARE, 10, 0.4),
            (SNARE, 12, 0.55),
        ],
    );

    // The pad waits, and comes back out of the dark.
    part.movement(
        PAD,
        synthesizer::CUTOFF,
        0,
        &[
            (12, 0, Hertz(600.0), Exponential),
            (16, 0, Hertz(3_000.0), Exponential),
        ],
    );
    part.hold(PAD, 0.6, &chords[6..]);
    part.melody(BELL, &[(0, 0, 16, A4, 0.4), (8, 0, 16, D4, 0.42)]);
}

/// The song again, faster and with all eight. The lead has the melody.
fn return_of_the_song(score: &mut Score) {
    let mut part = score.part(12, [4, 4], None);
    let last_phrase = [
        Chord::new(8, 0, G2, [A3, B3, D4, FS4]),
        Chord::new(9, 0, G2, [A3, CS4, E4, FS4]),
        Chord::new(10, 0, FS2, [A3, CS4, E4, FS4]),
        Chord::new(10, 8, B1, [A3, B3, D4, FS4]),
        Chord::new(11, 0, E2, [G3, B3, D4, E4]),
        Chord::new(11, 8, A1, [G3, A3, D4, E4]),
    ];
    let chords = [&SONG[..], &last_phrase].concat();
    part.hold(PAD, 0.8, &chords);
    // Above the pad, where it can be heard.
    let high: Vec<_> = chords.iter().copied().map(Chord::octave_higher).collect();
    part.hold(ORGAN, 0.5, &high);
    part.movement(
        ORGAN_FADER,
        gain::GAIN,
        8,
        &[(12, 0, Decibels(-24.0), Linear)],
    );
    part.movement(
        PAD,
        synthesizer::CUTOFF,
        8,
        &[(12, 0, Hertz(1_200.0), Exponential)],
    );
    part.melody(
        LEAD,
        &[
            (0, 0, 7, A4, 0.66),
            (0, 6, 2, B4, 0.66),
            (0, 8, 9, FS5, 0.8),
            (1, 0, 6, E5, 0.74),
            (1, 6, 3, CS5, 0.62),
            (1, 8, 8, A4, 0.62),
            (2, 0, 7, B4, 0.64),
            (2, 6, 3, CS5, 0.64),
            (2, 8, 4, D5, 0.7),
            (2, 12, 5, FS5, 0.75),
            (3, 0, 7, E5, 0.74),
            (3, 6, 2, FS5, 0.7),
            (3, 8, 5, D5, 0.68),
            (3, 12, 4, CS5, 0.62),
            (4, 0, 7, A4, 0.66),
            (4, 6, 2, B4, 0.68),
            (4, 8, 8, FS5, 0.82),
            (5, 0, 6, A5, 0.88),
            (5, 6, 3, FS5, 0.74),
            (5, 8, 4, E5, 0.74),
            (5, 12, 4, CS5, 0.66),
            (6, 0, 7, D5, 0.7),
            (6, 6, 2, E5, 0.7),
            (6, 8, 5, FS5, 0.78),
            (6, 12, 5, A5, 0.82),
            (7, 0, 6, G5, 0.8),
            (7, 6, 3, FS5, 0.74),
            (7, 8, 7, E5, 0.74),
            (8, 0, 7, D5, 0.74),
            (8, 6, 2, E5, 0.76),
            (8, 8, 9, B5, 0.92),
            (9, 0, 6, A5, 0.86),
            (9, 6, 3, E5, 0.7),
            (9, 8, 8, CS5, 0.68),
            (10, 0, 8, A5, 0.82),
            (10, 8, 9, FS5, 0.74),
            (11, 0, 6, G5, 0.72),
            (11, 6, 3, FS5, 0.64),
            (11, 8, 8, E5, 0.6),
        ],
    );
    // The piano answers in the gaps of the melody.
    part.figure(
        PIANO,
        0..12,
        &chords,
        &[
            Stroke::new(0, 14, Bass(0), 0.45),
            Stroke::new(0, 6, Voice(2), 0.42),
            Stroke::new(0, 6, Voice(3), 0.42),
        ],
    );
    part.melody(
        PIANO,
        &[
            (1, 10, 3, CS5, 0.45),
            (1, 12, 3, E5, 0.48),
            (1, 14, 3, A5, 0.5),
            (5, 14, 3, A5, 0.45),
            (7, 10, 3, B4, 0.45),
            (7, 12, 3, D5, 0.48),
            (7, 14, 3, FS5, 0.5),
            (9, 10, 3, A4, 0.45),
            (9, 12, 3, CS5, 0.48),
            (9, 14, 3, E5, 0.5),
        ],
    );
    part.figure(
        PLUCK,
        0..11,
        &chords,
        &[
            Stroke::new(0, 6, Voice(0), 0.5),
            Stroke::new(2, 6, Voice(2), 0.42),
            Stroke::new(4, 6, Voice(4), 0.52),
            Stroke::new(6, 6, Voice(3), 0.42),
            Stroke::new(8, 6, Voice(5), 0.52),
            Stroke::new(10, 6, Voice(3), 0.42),
            Stroke::new(12, 6, Voice(6), 0.48),
            Stroke::new(14, 6, Voice(3), 0.4),
        ],
    );
    let bass = [
        Stroke::new(0, 6, Bass(0), 0.74),
        Stroke::new(6, 3, Bass(0), 0.56),
        Stroke::new(8, 5, Bass(7), 0.64),
        Stroke::new(14, 2, Bass(12), 0.5),
    ];
    part.figure(BASS, 0..3, &chords, &bass);
    part.figure(BASS, 3..4, &chords, &bass[..3]);
    part.figure(BASS, 4..7, &chords, &bass);
    part.melody(
        BASS,
        &[(7, 0, 8, E2, 0.72), (7, 8, 5, A1, 0.7), (7, 12, 4, E2, 0.6)],
    );
    part.figure(BASS, 8..9, &chords, &bass);
    part.melody(
        BASS,
        &[
            (9, 0, 15, G2, 0.68),
            (10, 0, 9, FS2, 0.66),
            (10, 8, 8, B1, 0.66),
            (11, 0, 9, E2, 0.62),
            (11, 8, 8, A1, 0.58),
        ],
    );

    part.beat(0..11, &[(KICK, 0, 0.7), (KICK, 6, 0.42), (KICK, 10, 0.55)]);
    part.beat(0..11, &[(SNARE, 4, 0.5), (SNARE, 12, 0.54)]);
    part.beat(
        0..11,
        &[
            (HAT, 0, 0.45),
            (HAT, 2, 0.36),
            (HAT, 4, 0.45),
            (HAT, 6, 0.36),
            (HAT, 8, 0.45),
            (HAT, 10, 0.36),
            (HAT, 12, 0.45),
        ],
    );
    part.beat(0..8, &[(OPEN_HAT, 14, 0.36)]);
    part.beat(
        8..11,
        &[
            (SHAKER, 0, 0.4),
            (SHAKER, 4, 0.5),
            (SHAKER, 8, 0.4),
            (SHAKER, 12, 0.5),
        ],
    );
    part.beat(0..1, &[(CRASH, 0, 0.5)]);
    part.beat(7..8, &[(SNARE, 15, 0.35)]);
    part.beat(11..12, &[(KICK, 0, 0.5), (RIDE, 0, 0.36)]);
    part.melody(
        BELL,
        &[
            (0, 0, 14, FS4, 0.5),
            (6, 0, 14, B4, 0.44),
            (10, 0, 8, FS4, 0.48),
        ],
    );
}

/// It gets slower. The string sings the phrase once more, over the pad and the piano, which has the last
/// chord with the bell.
fn dusk(score: &mut Score) {
    let slower = TempoChange {
        from_bar: 0,
        bars: 5,
        to: 56,
    };
    let mut part = score.part(8, [4, 4], Some(slower));
    let chords = [
        Chord::new(0, 0, D2, [A3, D4, E4, FS4]),
        Chord::new(1, 0, G2, [A3, B3, D4, FS4]),
        Chord::new(2, 0, G2, [G3, BF3, D4, E4]),
        Chord::new(3, 0, D2, [FS3, A3, D4, E4]),
        Chord::new(4, 0, G1, [G3, BF3, D4, E4]),
        Chord::new(5, 0, D2, [FS3, A3, D4, E4]),
    ];
    part.hold(PAD, 0.55, &chords);
    part.movement(
        PAD,
        synthesizer::CUTOFF,
        0,
        &[(8, 0, Hertz(300.0), Exponential)],
    );
    // While the tempo falls, echoes would go flat.
    part.movement_of_gain(PLUCK_TO_ECHO, 0, &[(1, 0, Ratio(0.0), Linear)]);
    // The last chord fades like the light, and the bass with it, or its end would cut the chord off.
    part.movement(
        PAD,
        synthesizer::LEVEL,
        5,
        &[
            (6, 0, Decibels(0.0), Linear),
            (8, 0, Decibels(-18.0), Linear),
        ],
    );
    part.movement(
        BASS,
        synthesizer::LEVEL,
        5,
        &[(6, 8, Decibels(-18.0), Linear)],
    );
    part.movement(ROOM, reverb::DECAY, 0, &[(4, 0, Seconds(4.0), Linear)]);
    part.melody(
        PLUCK,
        &[
            (0, 0, 7, A4, 0.61),
            (0, 6, 3, B4, 0.57),
            (0, 8, 9, FS5, 0.69),
            (1, 0, 7, E5, 0.61),
            (1, 6, 3, D5, 0.53),
            (1, 8, 9, B4, 0.55),
            (2, 0, 7, BF4, 0.55),
            (2, 6, 3, D5, 0.55),
            (2, 8, 9, E5, 0.61),
            (3, 0, 9, A4, 0.53),
            (3, 8, 9, FS4, 0.47),
            (4, 0, 7, G4, 0.47),
            (4, 6, 3, BF4, 0.47),
            (4, 8, 9, E5, 0.51),
        ],
    );
    part.melody(
        PIANO,
        &[
            (0, 0, 16, D3, 0.42),
            (1, 0, 16, G2, 0.4),
            (2, 0, 16, G2, 0.4),
            (3, 0, 16, D3, 0.38),
            (4, 0, 16, G2, 0.36),
            (5, 0, 40, D2, 0.4),
            (5, 0, 40, A3, 0.34),
            (5, 2, 38, D4, 0.32),
            (5, 4, 36, FS4, 0.34),
            (5, 6, 34, A4, 0.32),
            (5, 8, 32, D5, 0.36),
        ],
    );
    part.figure(BASS, 0..5, &chords, &[Stroke::new(0, 14, Bass(0), 0.5)]);
    part.melody(BASS, &[(5, 0, 24, D2, 0.46)]);
    part.beat(0..1, &[(KICK, 0, 0.45)]);
    part.melody(BELL, &[(3, 0, 14, FS4, 0.36), (6, 0, 32, FS4, 0.28)]);
}

// The keys as MIDI counts them. C4 is the C in the middle, S is sharp and F after a letter is flat.
const G1: u8 = 31;
const A1: u8 = 33;
const BF1: u8 = 34;
const B1: u8 = 35;
const C2: u8 = 36;
const CS2: u8 = 37;
const D2: u8 = 38;
const E2: u8 = 40;
const F2: u8 = 41;
const FS2: u8 = 42;
const G2: u8 = 43;
const A2: u8 = 45;
const D3: u8 = 50;
const E3: u8 = 52;
const F3: u8 = 53;
const FS3: u8 = 54;
const G3: u8 = 55;
const A3: u8 = 57;
const BF3: u8 = 58;
const B3: u8 = 59;
const C4: u8 = 60;
const CS4: u8 = 61;
const D4: u8 = 62;
const E4: u8 = 64;
const F4: u8 = 65;
const FS4: u8 = 66;
const G4: u8 = 67;
const A4: u8 = 69;
const BF4: u8 = 70;
const B4: u8 = 71;
const C5: u8 = 72;
const CS5: u8 = 73;
const D5: u8 = 74;
const E5: u8 = 76;
const F5: u8 = 77;
const FS5: u8 = 78;
const G5: u8 = 79;
const A5: u8 = 81;
const BF5: u8 = 82;
const B5: u8 = 83;
const C6: u8 = 84;

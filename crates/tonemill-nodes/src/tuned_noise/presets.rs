//! Values to begin with. What a preset does not name is at its default.
//!
//! `../tuned_noise.rs` explains each parameter. To add a sound, copy one that is close, and change its id,
//! its name, its sentence and its values. Values that are the default are left out.
//!
//! C4 at full velocity has a mean level between -29 and -20 dB. Nothing but `LEVEL` changes it much, so a
//! preset hardly ever needs one.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Ratio, Seconds, Semitones};

use super::{
    ATTACK, BAND_LEVEL, BAND_TUNING, BANDWIDTH, GUSTS, HIGH_CUT, LEVELS, MOVEMENT, MOVEMENT_TIME,
    RELEASE, RINGING, TUNINGS, WIDTH,
};

const SILENCE: f64 = f64::NEG_INFINITY;

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    [air(), harps()].into_iter().flatten().collect()
}

/// The levels of the four bands, of which only those that differ from the defaults are written down.
fn levels(preset: Preset, levels: [f64; 4]) -> Preset {
    let differs = |band: usize| levels[band].to_bits() != LEVELS[band].to_bits();
    let bands = (0..)
        .zip(0..levels.len())
        .filter(|(_, band)| differs(*band));
    bands.fold(preset, |preset, (number, band)| {
        preset.with_value(BAND_LEVEL.at(number), Decibels(levels[band]))
    })
}

/// Their distances from the note in semitones, as above.
fn tunings(preset: Preset, tunings: [f64; 4]) -> Preset {
    let differs = |band: usize| tunings[band].to_bits() != TUNINGS[band].to_bits();
    let bands = (0..)
        .zip(0..tunings.len())
        .filter(|(_, band)| differs(*band));
    bands.fold(preset, |preset, (number, band)| {
        preset.with_value(BAND_TUNING.at(number), Semitones(tunings[band]))
    })
}

fn air() -> Vec<Preset> {
    let air = |id, name, text| Preset::new(id, name).with_category("air").with_text(text);
    vec![
        air(
            "far-breath",
            "Far breath",
            "Dark air that comes and goes slowly, and only hints at the chord, to lie under \
             everything else.",
        )
        .with_value(HIGH_CUT, Hertz(700.0))
        .with_value(BANDWIDTH, Hertz(110.0))
        .with_value(ATTACK, Seconds(3.0))
        .with_value(RELEASE, Seconds(5.0)),
        tunings(
            levels(
                air(
                    "blown-pipes",
                    "Blown pipes",
                    "Air over the ends of open pipes, close and narrow, for slow melodies.",
                ),
                [0.0, -9.0, -14.0, -22.0],
            ),
            [0.0, 12.0, 19.0, 24.0],
        )
        .with_value(BANDWIDTH, Hertz(50.0))
        .with_value(HIGH_CUT, Hertz(3_500.0))
        .with_value(MOVEMENT, Ratio(0.2))
        .with_value(ATTACK, Seconds(0.08))
        .with_value(RELEASE, Seconds(0.35))
        .with_value(WIDTH, Ratio(0.5)),
        levels(
            air(
                "whispered-chords",
                "Whispered chords",
                "Wide, bright breath that starts and stops at once, for rhythms without a drum.",
            ),
            [-4.0, 0.0, -1.0, -3.0],
        )
        .with_value(BANDWIDTH, Hertz(260.0))
        .with_value(HIGH_CUT, Hertz(7_000.0))
        .with_value(MOVEMENT, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.02))
        .with_value(RELEASE, Seconds(0.25)),
        tunings(
            levels(
                air(
                    "night-wind",
                    "Night wind",
                    "Low wind in gusts that go through all notes at once, for long, slow chords.",
                ),
                [-2.0, 0.0, -6.0, -14.0],
            ),
            [-12.0, 0.0, 12.0, 24.0],
        )
        .with_value(HIGH_CUT, Hertz(800.0))
        .with_value(GUSTS, Ratio(0.7))
        .with_value(MOVEMENT_TIME, Seconds(16.0))
        .with_value(ATTACK, Seconds(2.0))
        .with_value(RELEASE, Seconds(4.0)),
        air(
            "half-voice",
            "Half voice",
            "Tones with as much air around them, like a choir that hardly sings, for chords.",
        )
        .with_value(RINGING, Ratio(0.55))
        .with_value(HIGH_CUT, Hertz(2_400.0))
        .with_value(ATTACK, Seconds(0.8))
        .with_value(RELEASE, Seconds(2.0)),
    ]
}

fn harps() -> Vec<Preset> {
    let harp = |id, name, text| {
        let harp = Preset::new(id, name).with_category("wind harps");
        harp.with_text(text).with_value(RINGING, Ratio(1.0))
    };
    vec![
        levels(
            harp(
                "wind-harp",
                "Wind harp",
                "Strings that only the wind plays, each octave by itself, for chords that take \
                 their time.",
            ),
            [-6.0, 0.0, -4.0, -14.0],
        )
        .with_value(HIGH_CUT, Hertz(2_400.0))
        .with_value(ATTACK, Seconds(4.0))
        .with_value(RELEASE, Seconds(8.0)),
        tunings(
            levels(
                harp(
                    "hollow-harp",
                    "Hollow harp",
                    "Fifths above each note, wide and calm, for single notes and open chords.",
                ),
                [-3.0, 0.0, -4.0, -8.0],
            ),
            [0.0, 12.0, 19.0, 24.0],
        )
        .with_value(HIGH_CUT, Hertz(1_600.0))
        .with_value(MOVEMENT, Ratio(0.75))
        .with_value(MOVEMENT_TIME, Seconds(36.0))
        .with_value(ATTACK, Seconds(3.0))
        .with_value(RELEASE, Seconds(6.0))
        .with_value(WIDTH, Ratio(1.0)),
        levels(
            harp(
                "thin-ice",
                "Thin ice",
                "High and cold, with next to nothing at the note itself, to float above a mix.",
            ),
            [-26.0, 0.0, -1.0, -20.0],
        )
        .with_value(HIGH_CUT, Hertz(4_000.0))
        .with_value(ATTACK, Seconds(2.0))
        .with_value(RELEASE, Seconds(7.0))
        .with_value(WIDTH, Ratio(1.0)),
        tunings(
            levels(
                harp(
                    "deep-pipe",
                    "Deep pipe",
                    "A low hum with a little above it, for the lowest notes of a slow piece.",
                ),
                [0.0, -5.0, -16.0, SILENCE],
            ),
            [-12.0, 0.0, 7.0, 36.0],
        )
        .with_value(HIGH_CUT, Hertz(600.0))
        .with_value(MOVEMENT, Ratio(0.3))
        .with_value(ATTACK, Seconds(1.0))
        .with_value(RELEASE, Seconds(3.0))
        .with_value(WIDTH, Ratio(0.4)),
        harp(
            "tides",
            "Tides",
            "Whole chords that swell and sink every few seconds, for a piece without a beat.",
        )
        .with_value(GUSTS, Ratio(1.0))
        .with_value(MOVEMENT_TIME, Seconds(9.0))
        .with_value(ATTACK, Seconds(1.5))
        .with_value(RELEASE, Seconds(4.0)),
    ]
}

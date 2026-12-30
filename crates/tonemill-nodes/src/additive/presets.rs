//! Values to begin with. What a preset does not name is at its default.
//!
//! `../additive.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out.
//!
//! C4 at full velocity has a mean level between -29 and -20 dB. Nothing but `LEVEL` changes it much, so a
//! preset hardly ever needs one.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Octaves, Plain, Ratio, Seconds};

use super::{
    ATTACK, BREATH, DECAY, DETUNE, HIGH_CUT, LEVEL, MOVEMENT, MOVEMENT_TIME, PARTIAL_DECAY,
    PARTIAL_LEVEL, PARTIAL_PITCH, PARTIAL_TUNING, PARTIALS, PULSE, PartialTuning, RELEASE,
    RESONANCE, START_PHASE, SUSTAIN, SWEEP, SWEEP_TIME, UNISON, WIDTH, saw,
};
use crate::synthesizer::StartPhase;
use crate::tools::number;

/// No partial at all.
const NONE: f64 = f64::NEG_INFINITY;

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    [pads(), organs(), winds(), basses(), plucks()]
        .into_iter()
        .flatten()
        .collect()
}

/// The levels of the partials in decibels, of which only those that differ from the defaults are written
/// down. Those that are not named are silent.
fn levels(preset: Preset, levels: &[f64]) -> Preset {
    let all = levels.iter().copied().chain(std::iter::repeat(NONE));
    let all = (0..).zip(all.take(PARTIALS)).zip(1..);
    all.fold(preset, |preset, ((place, level), partial)| {
        if level.to_bits() == saw(number(partial)).to_bits() {
            preset
        } else {
            preset.with_value(PARTIAL_LEVEL.at(place), Decibels(level))
        }
    })
}

/// The pitches of some partials that are no harmonics, by their places from 0 on.
fn pitches(preset: Preset, pitches: &[(u32, f64)]) -> Preset {
    pitches.iter().fold(preset, |preset, (place, pitch)| {
        preset.with_value(PARTIAL_PITCH.at(*place), Plain(*pitch))
    })
}

/// The times in seconds in which the first partials fade.
fn decays(preset: Preset, decays: &[f64]) -> Preset {
    (0..).zip(decays).fold(preset, |preset, (place, decay)| {
        preset.with_value(PARTIAL_DECAY.at(place), Seconds(*decay))
    })
}

fn pads() -> Vec<Preset> {
    let pad = |id, name, text| {
        let pad = Preset::new(id, name).with_category("pads");
        pad.with_text(text)
    };
    vec![
        pad(
            "opening-saws",
            "Opening saws",
            "Warm and wide, a little brighter the longer a chord lasts, for slow changes of harmony.",
        )
        .with_value(DETUNE, Hertz(0.45))
        .with_value(HIGH_CUT, Hertz(650.0))
        .with_value(SWEEP, Octaves(-1.0))
        .with_value(SWEEP_TIME, Seconds(10.0))
        .with_value(MOVEMENT, Ratio(0.5))
        .with_value(WIDTH, Ratio(0.9))
        .with_value(ATTACK, Seconds(2.0))
        .with_value(RELEASE, Seconds(6.0)),
        levels(
            pad(
                "slow-ensemble",
                "Slow ensemble",
                "Three players on each note who drift apart and meet again, for chords in the middle.",
            ),
            &[
                0.0, -4.0, -8.0, -14.0, -24.0, -12.0, -12.0, -26.0, -34.0, -17.0, -17.0, -34.0, -20.0,
                -22.0,
            ],
        )
        .with_value(UNISON, Ratio(1.0))
        .with_value(HIGH_CUT, Hertz(1_500.0))
        .with_value(MOVEMENT_TIME, Seconds(11.0))
        .with_value(WIDTH, Ratio(1.0))
        .with_value(ATTACK, Seconds(1.5))
        .with_value(RELEASE, Seconds(4.0)),
        pitches(
            levels(
                pad(
                    "bowed-plates",
                    "Bowed plates",
                    "Metal under a bow, with two partials that belong to no harmonic, for wide, cold chords.",
                ),
                &[
                    0.0, -13.0, -20.0, -7.5, -26.0, NONE, NONE, -20.0, -30.0, -26.0,
                ],
            ),
            &[(4, 5.45), (8, 8.85)],
        )
        .with_value(HIGH_CUT, Hertz(1_500.0))
        .with_value(MOVEMENT, Ratio(0.55))
        .with_value(MOVEMENT_TIME, Seconds(18.0))
        .with_value(WIDTH, Ratio(1.0))
        .with_value(ATTACK, Seconds(3.0))
        .with_value(RELEASE, Seconds(8.0)),
        levels(
            pad(
                "hollow-hall",
                "Hollow hall",
                "Only odd harmonics, soft and round like a low clarinet, for quiet chords.",
            ),
            &[
                0.0, NONE, -4.5, NONE, -24.0, NONE, -13.0, NONE, -18.0, NONE, -24.0,
            ],
        )
        .with_value(HIGH_CUT, Hertz(1_050.0))
        .with_value(ATTACK, Seconds(1.5))
        .with_value(RELEASE, Seconds(5.0)),
        pad(
            "turning-wheel",
            "Turning wheel",
            "A pulse whose width moves slowly, so its harmonics pass by one after the other.",
        )
        .with_value(PULSE, Ratio(1.0))
        .with_value(DETUNE, Hertz(0.35))
        .with_value(HIGH_CUT, Hertz(1_350.0))
        .with_value(MOVEMENT, Ratio(0.2))
        .with_value(WIDTH, Ratio(0.9))
        .with_value(ATTACK, Seconds(1.5))
        .with_value(RELEASE, Seconds(5.0)),
        levels(
            pad(
                "horns-far-off",
                "Horns far off",
                "Brass across a valley, which opens within some seconds, for long notes in the middle.",
            ),
            &[-2.0, 0.0, -8.0, -9.0, -14.0, -23.0],
        )
        .with_value(DETUNE, Hertz(0.2))
        .with_value(HIGH_CUT, Hertz(1_000.0))
        .with_value(SWEEP, Octaves(-2.0))
        .with_value(SWEEP_TIME, Seconds(5.0))
        .with_value(MOVEMENT, Ratio(0.25))
        .with_value(MOVEMENT_TIME, Seconds(26.0))
        .with_value(WIDTH, Ratio(0.6))
        .with_value(ATTACK, Seconds(1.0))
        .with_value(RELEASE, Seconds(3.0)),
    ]
}

fn organs() -> Vec<Preset> {
    let organ = |id, name, text| {
        let organ = Preset::new(id, name).with_category("organs");
        organ.with_text(text).with_value(MOVEMENT, Ratio(0.0))
    };
    vec![
        levels(
            organ(
                "drawbars",
                "Drawbars",
                "A bright electric organ whose keys speak at once, for chords and quick lines.",
            ),
            &[
                0.0, -1.5, -3.0, -6.0, -15.0, -9.0, NONE, -9.0, NONE, -18.0, NONE, -15.0, NONE, NONE,
                NONE, -12.0,
            ],
        )
        .with_value(DETUNE, Hertz(0.6))
        .with_value(HIGH_CUT, Hertz(5_000.0))
        .with_value(ATTACK, Seconds(0.005))
        .with_value(RELEASE, Seconds(0.08)),
        levels(
            organ(
                "chapel",
                "Chapel",
                "A few soft stops that swell so slowly that nobody notices, to lie under a whole piece.",
            ),
            &[
                0.0, -4.5, -7.5, -9.5, -22.0, -16.0, -28.0, -18.0, NONE, -28.0, NONE, -30.0,
            ],
        )
        .with_value(DETUNE, Hertz(0.12))
        .with_value(HIGH_CUT, Hertz(700.0))
        .with_value(MOVEMENT, Ratio(0.55))
        .with_value(MOVEMENT_TIME, Seconds(40.0))
        .with_value(WIDTH, Ratio(0.6))
        .with_value(ATTACK, Seconds(1.2))
        .with_value(RELEASE, Seconds(4.0)),
        levels(
            organ(
                "small-harmonium",
                "Small harmonium",
                "Reeds with all their harmonics, close and a little sharp, for songs and simple chords.",
            ),
            &[
                -2.0, -3.0, -2.5, -5.0, -4.5, -7.5, -7.0, -10.0, -9.5, -12.0, -11.5, -14.0, -14.0,
                -16.0, -16.5, -18.5,
            ],
        )
        .with_value(PARTIAL_TUNING, PartialTuning::Pure)
        .with_value(DETUNE, Hertz(0.8))
        .with_value(HIGH_CUT, Hertz(1_600.0))
        .with_value(MOVEMENT, Ratio(0.15))
        .with_value(MOVEMENT_TIME, Seconds(8.0))
        .with_value(WIDTH, Ratio(0.4))
        .with_value(ATTACK, Seconds(0.09))
        .with_value(RELEASE, Seconds(0.25)),
    ]
}

fn winds() -> Vec<Preset> {
    let wind = |id, name, text| {
        let wind = Preset::new(id, name).with_category("winds");
        wind.with_text(text)
    };
    vec![
        levels(
            wind(
                "breathing-flutes",
                "Breathing flutes",
                "Several flutes with air in their tone, for slow melodies and high chords.",
            ),
            &[0.0, -9.0, -11.0, -12.0],
        )
        .with_value(BREATH, Ratio(0.15))
        .with_value(DETUNE, Hertz(0.25))
        .with_value(HIGH_CUT, Hertz(1_400.0))
        .with_value(MOVEMENT_TIME, Seconds(16.0))
        .with_value(ATTACK, Seconds(0.4))
        .with_value(RELEASE, Seconds(1.5)),
        levels(
            wind(
                "bottle-choir",
                "Bottle choir",
                "Breath over open bottles, with little more than one tone each, for low, slow notes.",
            ),
            &[0.0, -24.0, -10.0, -14.0],
        )
        .with_value(BREATH, Ratio(0.35))
        .with_value(DETUNE, Hertz(0.1))
        .with_value(HIGH_CUT, Hertz(500.0))
        .with_value(MOVEMENT, Ratio(0.7))
        .with_value(MOVEMENT_TIME, Seconds(18.0))
        .with_value(ATTACK, Seconds(0.8))
        .with_value(RELEASE, Seconds(2.0))
        .with_value(LEVEL, Decibels(-3.0)),
    ]
}

fn basses() -> Vec<Preset> {
    let bass = |id, name, text| {
        let bass = Preset::new(id, name).with_category("basses");
        bass.with_text(text)
            .with_value(MOVEMENT, Ratio(0.0))
            .with_value(DETUNE, Hertz(0.0))
            .with_value(WIDTH, Ratio(0.0))
    };
    vec![
        levels(
            bass(
                "warm-floor",
                "Warm floor",
                "Low and round with nothing sharp in it, for long notes under a slow piece.",
            ),
            &[0.0, -4.5, -8.0, -13.0, -17.0, -22.0],
        )
        .with_value(HIGH_CUT, Hertz(260.0))
        .with_value(SWEEP, Octaves(0.6))
        .with_value(SWEEP_TIME, Seconds(2.0))
        .with_value(ATTACK, Seconds(0.12))
        .with_value(DECAY, Seconds(2.0))
        .with_value(SUSTAIN, Ratio(0.7))
        .with_value(RELEASE, Seconds(1.2)),
        bass(
            "springy-bass",
            "Springy bass",
            "A short note that closes at once, for lines that move.",
        )
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(HIGH_CUT, Hertz(210.0))
        .with_value(RESONANCE, Decibels(7.0))
        .with_value(SWEEP, Octaves(1.6))
        .with_value(SWEEP_TIME, Seconds(0.5))
        .with_value(ATTACK, Seconds(0.01))
        .with_value(DECAY, Seconds(2.0))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.5)),
        decays(
            levels(
                bass(
                    "resting-finger",
                    "Resting finger",
                    "A thick string that is plucked softly, whose high partials are gone before the low ones.",
                ),
                &[
                    -1.0, 0.0, -14.0, -19.0, -23.0, -18.0, -19.0, -19.0, -19.0, -20.0, -21.0, -21.0,
                ],
            ),
            &[
                12.0, 6.0, 3.0, 1.7, 0.7, 0.6, 0.46, 0.4, 0.3, 0.25, 0.2, 0.2,
            ],
        )
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(HIGH_CUT, Hertz(500.0))
        .with_value(ATTACK, Seconds(0.006))
        .with_value(DECAY, Seconds(5.0))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.4)),
    ]
}

fn plucks() -> Vec<Preset> {
    let pluck = |id, name, text| {
        let pluck = Preset::new(id, name).with_category("plucks");
        pluck
            .with_text(text)
            .with_value(START_PHASE, StartPhase::Fixed)
            .with_value(MOVEMENT, Ratio(0.0))
            .with_value(ATTACK, Seconds(0.003))
            .with_value(SUSTAIN, Ratio(0.0))
    };
    vec![
        decays(
            levels(
                pluck(
                    "paper-lute",
                    "Paper lute",
                    "Thin strings that are bright for a moment and then hum, for patterns and arpeggios.",
                ),
                &[
                    0.0, -3.0, -5.0, -9.0, -8.0, -12.0, -14.0, -13.0, -17.0, -18.0, -20.0, -22.0,
                ],
            ),
            &[
                6.0, 4.0, 2.6, 1.8, 1.3, 1.0, 0.8, 0.6, 0.5, 0.4, 0.35, 0.3,
            ],
        )
        .with_value(HIGH_CUT, Hertz(4_000.0))
        .with_value(DECAY, Seconds(5.0))
        .with_value(RELEASE, Seconds(0.6)),
        decays(
            pitches(
                levels(
                    pluck(
                        "sleepy-chimes",
                        "Sleepy chimes",
                        "Small bars of metal whose partials lie between the harmonics, for a few high notes.",
                    ),
                    &[0.0, -7.0, -12.0, -17.0, -22.0],
                ),
                &[(1, 2.76), (2, 5.4), (3, 8.93), (4, 13.34)],
            ),
            &[14.0, 6.0, 2.5, 1.2, 0.7],
        )
        .with_value(PARTIAL_TUNING, PartialTuning::Pure)
        .with_value(DETUNE, Hertz(0.5))
        .with_value(HIGH_CUT, Hertz(6_000.0))
        .with_value(DECAY, Seconds(14.0))
        .with_value(RELEASE, Seconds(3.0)),
    ]
}

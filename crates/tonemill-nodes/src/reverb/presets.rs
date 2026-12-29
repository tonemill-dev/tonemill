//! Values to begin with. All but one give only the room, as behind a send.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Hertz, Ratio, Seconds};

use super::{
    DECAY, HIGH_CROSSOVER, HIGH_CUT, HIGH_DECAY_RATIO, LOW_CUT, LOW_DECAY_RATIO, MIX, MOVEMENT,
    PRE_DELAY, SIZE, WIDTH,
};

/// The first three are those that the documentation of the reverb names.
pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("drum-room", "Drum room")
            .with_category("drums")
            .with_text(
                "Short, bright and without boom, to give drums a place without blurring them.",
            )
            .with_value(SIZE, Ratio(0.15))
            .with_value(DECAY, Seconds(0.5))
            .with_value(LOW_DECAY_RATIO, Ratio(0.8))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.6))
            .with_value(PRE_DELAY, Seconds(0.0).into())
            .with_value(LOW_CUT, Hertz(150.0))
            .with_value(HIGH_CUT, Hertz(14_000.0)),
        Preset::new("plate", "Plate")
            .with_category("voice")
            .with_text("Dense and bright at once and lean in the bass, for voices and snares.")
            .with_value(SIZE, Ratio(0.35))
            .with_value(DECAY, Seconds(1.8))
            .with_value(LOW_DECAY_RATIO, Ratio(0.7))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.6))
            .with_value(PRE_DELAY, Seconds(0.01).into())
            .with_value(LOW_CUT, Hertz(200.0))
            .with_value(HIGH_CUT, Hertz(40_000.0)),
        Preset::new("hall", "Hall")
            .with_category("instruments")
            .with_text(
                "Wide and warm, and it lets the highs go first, for chords, strings and a \
                 piano.",
            )
            .with_value(SIZE, Ratio(0.75))
            .with_value(DECAY, Seconds(2.6))
            .with_value(LOW_DECAY_RATIO, Ratio(1.2))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.4))
            .with_value(PRE_DELAY, Seconds(0.025).into())
            .with_value(LOW_CUT, Hertz(60.0))
            .with_value(HIGH_CUT, Hertz(10_000.0)),
        Preset::new("chamber", "Chamber")
            .with_category("instruments")
            .with_text(
                "Small, soft and nearly in the middle, to bring a dry recording into the same \
                 room as the rest.",
            )
            .with_value(SIZE, Ratio(0.1))
            .with_value(DECAY, Seconds(0.9))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.35))
            .with_value(PRE_DELAY, Seconds(0.005).into())
            .with_value(LOW_CUT, Hertz(120.0))
            .with_value(HIGH_CUT, Hertz(6_000.0))
            .with_value(WIDTH, Ratio(0.35)),
        Preset::new("cathedral", "Cathedral")
            .with_category("space")
            .with_text("Vast and slow with a long bass, for single lines that have time to fade.")
            .with_value(SIZE, Ratio(1.0))
            .with_value(DECAY, Seconds(7.0))
            .with_value(LOW_DECAY_RATIO, Ratio(1.3))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.3))
            .with_value(PRE_DELAY, Seconds(0.05).into())
            .with_value(LOW_CUT, Hertz(80.0))
            .with_value(HIGH_CUT, Hertz(7_000.0)),
        Preset::new("dark-cave", "Dark cave")
            .with_category("space")
            .with_text(
                "Only the warm part of the sound comes back, far behind it, for a hidden depth.",
            )
            .with_value(SIZE, Ratio(0.85))
            .with_value(DECAY, Seconds(4.0))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.2))
            .with_value(HIGH_CROSSOVER, Hertz(1_500.0))
            .with_value(PRE_DELAY, Seconds(0.08).into())
            .with_value(LOW_CUT, Hertz(100.0))
            .with_value(HIGH_CUT, Hertz(1_800.0)),
        Preset::new("endless-space", "Endless space")
            .with_category("space")
            .with_text("Keeps notes for up to half a minute, which turns a few of them into a pad.")
            .with_value(SIZE, Ratio(0.95))
            .with_value(DECAY, Seconds(30.0))
            .with_value(LOW_DECAY_RATIO, Ratio(0.6))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.4))
            .with_value(PRE_DELAY, Seconds(0.06).into())
            .with_value(LOW_CUT, Hertz(200.0))
            .with_value(HIGH_CUT, Hertz(8_000.0))
            .with_value(MOVEMENT, Ratio(0.7)),
        Preset::new("light-ambience", "Light ambience")
            .with_category("insert")
            .with_text(
                "Mostly the sound as it came, with a small room around it, to use without a \
                 send.",
            )
            .with_value(SIZE, Ratio(0.2))
            .with_value(DECAY, Seconds(0.5))
            .with_value(HIGH_DECAY_RATIO, Ratio(0.6))
            .with_value(PRE_DELAY, Seconds(0.01).into())
            .with_value(LOW_CUT, Hertz(200.0))
            .with_value(MIX, Ratio(0.2)),
    ]
}

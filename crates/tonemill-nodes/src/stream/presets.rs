//! Values to begin with. What a preset does not name is at its default.
//!
//! `../stream.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Ratio};

use super::{CALM, FLOW, LEVEL, SIZE, SPARKLE, SPEED};

/// Every sound.
pub(super) fn presets() -> Vec<Preset> {
    let water = |id, name, text| Preset::new(id, name).with_category("water").with_text(text);
    vec![
        water(
            "small-stream",
            "Small stream",
            "A lively little stream close by, with a few bright bubbles now and then.",
        )
        .with_value(SPARKLE, Ratio(0.4)),
        water(
            "over-stones",
            "Over stones",
            "A brook that runs over many stones, with small bubbles everywhere.",
        )
        .with_value(FLOW, Ratio(0.83))
        .with_value(SIZE, Ratio(0.36))
        .with_value(CALM, Ratio(0.0)),
        water(
            "calm-water",
            "Calm water",
            "Water that gurgles softly at a few places, with time between the bubbles.",
        )
        .with_value(SPEED, Ratio(0.4))
        .with_value(SIZE, Ratio(0.46))
        .with_value(CALM, Ratio(0.6)),
        water(
            "hardly-moving",
            "Hardly moving",
            "Single gulps after long pauses, in water that is nearly still.",
        )
        // Water that is so slow is softer than the others.
        .with_value(LEVEL, Decibels(3.5))
        .with_value(SPEED, Ratio(0.05))
        .with_value(SIZE, Ratio(0.46))
        .with_value(CALM, Ratio(0.6)),
    ]
}

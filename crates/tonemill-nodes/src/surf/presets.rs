//! Values to begin with. What a preset does not name is at its default.
//!
//! `../surf.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Ratio, Seconds};

use super::{
    CRASH_TIME, DISTANCE, DISTANCE_MOVEMENT, FAR_SURF, LEVEL, SIDE_MOVEMENT, SIZE, WASH, WAVE_TIME,
};

/// Every sound.
pub(super) fn presets() -> Vec<Preset> {
    let surf = |id, name, text| Preset::new(id, name).with_category("water").with_text(text);
    vec![
        surf(
            "rolling-surf",
            "Rolling surf",
            "Waves that take two seconds to break, some coming closer and some going away.",
        )
        .with_value(CRASH_TIME, Seconds(2.0)),
        surf(
            "heavy-surf",
            "Heavy surf",
            "Large, slow and dark waves with a deep boom, and a long pause after each.",
        )
        .with_value(WAVE_TIME, Seconds(13.0))
        .with_value(SIZE, Ratio(0.9))
        .with_value(CRASH_TIME, Seconds(1.8)),
        surf(
            "small-waves",
            "Small waves",
            "Light and bright waves close by that follow each other fast, with a lot of wash.",
        )
        .with_value(WAVE_TIME, Seconds(5.0))
        .with_value(SIZE, Ratio(0.1))
        .with_value(CRASH_TIME, Seconds(0.7))
        .with_value(DISTANCE, Ratio(0.2))
        .with_value(DISTANCE_MOVEMENT, Ratio(0.4))
        .with_value(WASH, Decibels(3.0))
        .with_value(FAR_SURF, Decibels(-6.0))
        .with_value(LEVEL, Decibels(-4.0)),
        surf(
            "behind-the-dunes",
            "Behind the dunes",
            "Dull waves some way off, over the steady sound of the coast.",
        )
        .with_value(SIZE, Ratio(0.6))
        .with_value(CRASH_TIME, Seconds(2.5))
        .with_value(DISTANCE, Ratio(1.0))
        .with_value(DISTANCE_MOVEMENT, Ratio(0.5))
        .with_value(WASH, Decibels(-12.0)),
        surf(
            "along-the-beach",
            "Along the beach",
            "Waves that break from one side to the other.",
        )
        .with_value(CRASH_TIME, Seconds(2.5))
        .with_value(DISTANCE_MOVEMENT, Ratio(0.3))
        .with_value(SIDE_MOVEMENT, Ratio(1.0)),
    ]
}

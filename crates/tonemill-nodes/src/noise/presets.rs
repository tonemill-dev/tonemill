//! Values to begin with. What a preset does not name is at its default.
//!
//! `../noise.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out.
//!
//! Nothing but `LEVEL` changes the mean loudness much. The strongest gusts are far above the mean, so deep
//! ones need a lower level to stay below full scale.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Seconds};

use super::{
    COLOUR, GUST_DEPTH, GUST_TIME, GUST_WIDTH, GUSTS_TO_HIGH_CUT, HIGH_CUT, LEVEL, LOW_CUT,
    MOVEMENT, MOVEMENT_TIME, SUDDEN_GUSTS, WAVES, WIDTH,
};

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    [wind(), water()].into_iter().flatten().collect()
}

fn wind() -> Vec<Preset> {
    let wind = |id, name, text| Preset::new(id, name).with_category("wind").with_text(text);
    vec![
        wind(
            "far-wind",
            "Far wind",
            "Dark steady wind a long way off, which only changes its colour.",
        )
        .with_value(HIGH_CUT, Hertz(500.0))
        .with_value(MOVEMENT, Ratio(0.8))
        .with_value(MOVEMENT_TIME, Seconds(40.0)),
        wind(
            "wind-in-trees",
            "Wind in trees",
            "Gusts that rise in the needles and almost fade out before the next one.",
        )
        .with_value(COLOUR, Decibels(-4.0))
        .with_value(LOW_CUT, Hertz(60.0))
        .with_value(HIGH_CUT, Hertz(700.0))
        .with_value(MOVEMENT, Ratio(0.5))
        .with_value(MOVEMENT_TIME, Seconds(30.0))
        .with_value(GUST_DEPTH, Decibels(36.0))
        .with_value(GUST_TIME, Seconds(18.0))
        .with_value(LEVEL, Decibels(-8.0)),
        wind(
            "gusty-trees",
            "Gusty trees",
            "Wind in the needles on a restless day, where many a gust comes at once.",
        )
        .with_value(COLOUR, Decibels(-4.0))
        .with_value(LOW_CUT, Hertz(60.0))
        .with_value(HIGH_CUT, Hertz(700.0))
        .with_value(MOVEMENT, Ratio(0.5))
        .with_value(MOVEMENT_TIME, Seconds(30.0))
        .with_value(GUST_DEPTH, Decibels(20.0))
        .with_value(GUST_TIME, Seconds(18.0))
        .with_value(SUDDEN_GUSTS, Ratio(0.6))
        .with_value(LEVEL, Decibels(-3.5)),
        wind(
            "dry-leaves",
            "Dry leaves",
            "Light and bright rustling that a gust makes louder but hardly brighter.",
        )
        .with_value(COLOUR, Decibels(-2.0))
        .with_value(LOW_CUT, Hertz(200.0))
        .with_value(HIGH_CUT, Hertz(5_000.0))
        .with_value(MOVEMENT, Ratio(0.4))
        .with_value(GUST_DEPTH, Decibels(18.0))
        .with_value(GUST_TIME, Seconds(14.0))
        .with_value(GUSTS_TO_HIGH_CUT, Octaves(0.5)),
        wind(
            "storm",
            "Storm",
            "Strong gusts that follow each other fast and open up the highs.",
        )
        .with_value(HIGH_CUT, Hertz(500.0))
        .with_value(MOVEMENT, Ratio(0.5))
        .with_value(MOVEMENT_TIME, Seconds(30.0))
        .with_value(GUST_DEPTH, Decibels(24.0))
        .with_value(GUST_TIME, Seconds(9.0))
        .with_value(LEVEL, Decibels(-5.0))
        .with_value(GUSTS_TO_HIGH_CUT, Octaves(3.0)),
        wind(
            "open-ridge",
            "Open ridge",
            "A bright storm on high ground, with gusts that pass from one side to the other.",
        )
        .with_value(HIGH_CUT, Hertz(920.0))
        .with_value(MOVEMENT, Ratio(0.5))
        .with_value(GUST_DEPTH, Decibels(26.0))
        .with_value(GUST_TIME, Seconds(8.2))
        .with_value(LEVEL, Decibels(-6.5))
        .with_value(GUST_WIDTH, Ratio(1.0))
        .with_value(GUSTS_TO_HIGH_CUT, Octaves(3.0)),
    ]
}

fn water() -> Vec<Preset> {
    let water = |id, name, text| Preset::new(id, name).with_category("water").with_text(text);
    vec![
        water(
            "waves-on-a-shore",
            "Waves on a shore",
            "Uneven waves that break fast and run out slowly, some brighter than others.",
        )
        .with_value(COLOUR, Decibels(-3.5))
        .with_value(HIGH_CUT, Hertz(900.0))
        .with_value(WIDTH, Ratio(0.9))
        .with_value(MOVEMENT, Ratio(0.4))
        .with_value(MOVEMENT_TIME, Seconds(40.0))
        .with_value(GUST_DEPTH, Decibels(18.0))
        .with_value(GUST_TIME, Seconds(9.0))
        .with_value(LEVEL, Decibels(-0.5))
        .with_value(GUSTS_TO_HIGH_CUT, Octaves(3.0))
        .with_value(WAVES, Ratio(1.0)),
        water(
            "slow-swell",
            "Slow swell",
            "Large dark waves with a long pull between them.",
        )
        .with_value(COLOUR, Decibels(-4.0))
        .with_value(LOW_CUT, Hertz(30.0))
        .with_value(HIGH_CUT, Hertz(600.0))
        .with_value(WIDTH, Ratio(0.9))
        .with_value(MOVEMENT, Ratio(0.4))
        .with_value(MOVEMENT_TIME, Seconds(40.0))
        .with_value(GUST_DEPTH, Decibels(22.0))
        .with_value(GUST_TIME, Seconds(14.0))
        .with_value(LEVEL, Decibels(-2.5))
        .with_value(GUSTS_TO_HIGH_CUT, Octaves(3.5))
        .with_value(WAVES, Ratio(1.0)),
    ]
}

//! Values to begin with, for sound with peaks a few decibels below full scale. A quieter sound needs
//! a lower threshold.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds};

use super::{
    ATTACK, DETECTOR, Detector, EXTERNAL, KNEE, LOOK_AHEAD, MAKE_UP, MIX, RATIO, RELEASE,
    SIDECHAIN_LOW_CUT, SLOW_STAGE, THRESHOLD,
};

pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("gentle-levelling", "Gentle levelling")
            .with_category("voice")
            .with_text(
                "Evens out loud and soft phrases and is hardly noticed, for voices and \
                 melodies.",
            )
            .with_value(THRESHOLD, Decibels(-24.0))
            .with_value(RATIO, Plain(2.5))
            .with_value(KNEE, Decibels(12.0))
            .with_value(ATTACK, Seconds(0.015))
            .with_value(RELEASE, Seconds(0.2))
            .with_value(MAKE_UP, Decibels(3.0)),
        Preset::new("mix-glue", "Mix glue")
            .with_category("mix")
            .with_text(
                "Moves all parts a little together and does not react to the deepest bass, for \
                 a whole mix.",
            )
            .with_value(THRESHOLD, Decibels(-20.0))
            .with_value(RATIO, Plain(1.8))
            .with_value(KNEE, Decibels(12.0))
            .with_value(ATTACK, Seconds(0.03))
            .with_value(RELEASE, Seconds(0.15))
            .with_value(SIDECHAIN_LOW_CUT, Hertz(100.0))
            .with_value(SLOW_STAGE, true)
            .with_value(MAKE_UP, Decibels(1.5)),
        Preset::new("punchy-drums", "Punchy drums")
            .with_category("drums")
            .with_text(
                "Lets each stroke through and holds down what follows, so that the attack \
                 stands out.",
            )
            .with_value(THRESHOLD, Decibels(-26.0))
            .with_value(RATIO, Plain(4.0))
            .with_value(KNEE, Decibels(3.0))
            .with_value(ATTACK, Seconds(0.025))
            .with_value(RELEASE, Seconds(0.09))
            .with_value(MAKE_UP, Decibels(2.0)),
        Preset::new("parallel-drums", "Parallel drums")
            .with_category("drums")
            .with_text(
                "Adds a copy without any peaks under the drums, for weight without losing \
                 strokes.",
            )
            .with_setting(DETECTOR, Detector::Peaks)
            // The make-up gain is large, so no stroke may pass before the gain is down.
            .with_setting(LOOK_AHEAD, Seconds(0.002))
            .with_value(THRESHOLD, Decibels(-36.0))
            .with_value(RATIO, Plain(12.0))
            .with_value(ATTACK, Seconds(0.0005))
            .with_value(RELEASE, Seconds(0.12))
            .with_value(MAKE_UP, Decibels(24.0))
            .with_value(MIX, Ratio(0.5)),
        Preset::new("even-bass", "Even bass")
            .with_category("bass")
            .with_text(
                "Firm, so that soft and hard notes of a bass line come much closer to each \
                 other.",
            )
            .with_value(THRESHOLD, Decibels(-34.0))
            .with_value(RATIO, Plain(8.0))
            .with_value(ATTACK, Seconds(0.006))
            .with_value(RELEASE, Seconds(0.2))
            .with_value(MAKE_UP, Decibels(12.0)),
        Preset::new("peak-catcher", "Peak catcher")
            .with_category("repair")
            .with_text("Turns down only the highest peaks just before they come, and nothing else.")
            .with_setting(DETECTOR, Detector::Peaks)
            .with_setting(LOOK_AHEAD, Seconds(0.002))
            .with_value(THRESHOLD, Decibels(-10.0))
            .with_value(RATIO, Plain(10.0))
            .with_value(KNEE, Decibels(2.0))
            .with_value(ATTACK, Seconds(0.0005))
            .with_value(RELEASE, Seconds(0.05)),
        Preset::new("duck-to-the-kick", "Duck to the kick")
            .with_category("sidechain")
            .with_text(
                "Pushes a pad or a bass down on each beat of a kick at the sidechain, for dance \
                 music.",
            )
            .with_value(EXTERNAL, true)
            .with_value(THRESHOLD, Decibels(-36.0))
            .with_value(RATIO, Plain(8.0))
            .with_value(ATTACK, Seconds(0.003))
            .with_value(RELEASE, Seconds(0.16)),
    ]
}

//! Values to begin with. How much is bent depends on the level of what comes in: sound that is louder
//! needs as much less drive.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Plain, Ratio};

use super::{BIAS, CURVE, Curve, DRIVE, MIX, TILT_AFTER, TILT_BEFORE};

pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("tape", "Tape")
            .with_category("warmth")
            .with_text("A little denser and still clean, for a mix or a group of instruments.")
            .with_value(DRIVE, Decibels(7.5)),
        Preset::new("tube", "Tube")
            .with_category("warmth")
            .with_text("Fuller by even harmonics, for a voice, a bass or keys that sound thin.")
            .with_value(DRIVE, Decibels(6.0))
            .with_value(BIAS, Plain(0.5)),
        Preset::new("crunch", "Crunch")
            .with_category("distortion")
            .with_text(
                "Strokes lose their peaks and get a rough edge, for drums that should be loud.",
            )
            .with_value(DRIVE, Decibels(18.0))
            .with_value(CURVE, Curve::Hard)
            .with_value(MIX, Ratio(0.8)),
        Preset::new("fuzz", "Fuzz")
            .with_category("distortion")
            .with_text(
                "Loud, dense and rough with softened highs, for solos and for drums that should \
                 fall apart.",
            )
            .with_value(DRIVE, Decibels(20.0))
            .with_value(BIAS, Plain(0.3))
            .with_value(TILT_AFTER, Decibels(-4.0))
            .with_value(CURVE, Curve::Hard),
        Preset::new("bright-edge", "Bright edge")
            .with_category("colour")
            .with_text(
                "Bends and lifts the highs more than the rest, which wakes up dull drums and \
                 strings.",
            )
            .with_value(DRIVE, Decibels(18.0))
            .with_value(TILT_BEFORE, Decibels(12.0))
            .with_value(TILT_AFTER, Decibels(-6.0))
            .with_value(MIX, Ratio(0.5)),
        Preset::new("bass-for-small-speakers", "Bass for small speakers")
            .with_category("bass")
            .with_text(
                "Gives a deep bass overtones, by which a telephone or a laptop lets it be \
                 heard.",
            )
            .with_value(DRIVE, Decibels(24.0))
            .with_value(CURVE, Curve::Hard)
            .with_value(BIAS, Plain(0.4))
            .with_value(MIX, Ratio(0.4))
            .with_value(TILT_BEFORE, Decibels(-12.0))
            .with_value(TILT_AFTER, Decibels(12.0)),
    ]
}

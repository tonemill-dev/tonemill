//! Values to begin with. Bands that are not named stay neutral.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Plain, Seconds};

use super::{
    ATTACK, BANDS, EXTERNAL, FREQUENCY, GAIN, KIND, Kind, Q, RANGE, RATIO, RELEASE, THRESHOLD,
};

pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("clear-voice", "Clear voice")
            .with_category("voice")
            .with_text("Less rumble and boom and more of the consonants, for speech and singing.")
            .with_value(KIND.at(0), Kind::LowCut12)
            .with_value(FREQUENCY.at(0), Hertz(90.0))
            .with_value(FREQUENCY.at(1), Hertz(300.0))
            .with_value(GAIN.at(1), Decibels(-3.0))
            .with_value(FREQUENCY.at(2), Hertz(3_500.0))
            .with_value(GAIN.at(2), Decibels(2.5))
            .with_value(FREQUENCY.at(3), Hertz(11_000.0))
            .with_value(GAIN.at(3), Decibels(2.0)),
        Preset::new("full-bottom", "Full bottom")
            .with_category("tone")
            .with_text("More weight and less mud, for drums and mixes that sound small.")
            .with_value(GAIN.at(0), Decibels(4.0))
            .with_value(FREQUENCY.at(1), Hertz(330.0))
            .with_value(GAIN.at(1), Decibels(-2.5)),
        Preset::new("open-top", "Open top")
            .with_category("tone")
            .with_text(
                "Raises the air above everything and thins the low mids, for dull recordings.",
            )
            .with_value(FREQUENCY.at(1), Hertz(400.0))
            .with_value(GAIN.at(1), Decibels(-1.5))
            .with_value(FREQUENCY.at(3), Hertz(9_000.0))
            .with_value(GAIN.at(3), Decibels(5.0)),
        Preset::new("no-rumble", "No rumble")
            .with_category("repair")
            .with_text(
                "Takes away what lies below the deepest notes, which only costs power and \
                 headroom.",
            )
            .with_setting(BANDS, 1)
            .with_value(KIND.at(0), Kind::LowCut24)
            .with_value(FREQUENCY.at(0), Hertz(22.0)),
        Preset::new("less-harsh", "Less harsh")
            .with_category("repair")
            .with_text(
                "Lowers the range where sound hurts, and only while it does, for cymbals and \
                 voices.",
            )
            .with_setting(BANDS, 1)
            .with_value(FREQUENCY.at(0), Hertz(3_400.0))
            .with_value(THRESHOLD.at(0), Decibels(-36.0))
            .with_value(RATIO.at(0), Plain(3.0))
            .with_value(RANGE.at(0), Decibels(8.0))
            .with_value(ATTACK.at(0), Seconds(0.003))
            .with_value(RELEASE.at(0), Seconds(0.08)),
        Preset::new("steady-lows", "Steady lows")
            .with_category("repair")
            .with_text(
                "Holds back the deepest notes of a bass where they get loud, and hardly touches \
                 quiet ones.",
            )
            .with_setting(BANDS, 1)
            .with_value(KIND.at(0), Kind::LowShelf)
            .with_value(FREQUENCY.at(0), Hertz(130.0))
            .with_value(RATIO.at(0), Plain(4.0))
            .with_value(RANGE.at(0), Decibels(9.0))
            .with_value(ATTACK.at(0), Seconds(0.02))
            .with_value(RELEASE.at(0), Seconds(0.25)),
        Preset::new("telephone", "Telephone")
            .with_category("colour")
            .with_text(
                "Only the narrow middle is left, for a voice from far away or a break in a \
                 song.",
            )
            .with_setting(BANDS, 3)
            .with_value(KIND.at(0), Kind::LowCut24)
            .with_value(FREQUENCY.at(0), Hertz(420.0))
            .with_value(FREQUENCY.at(1), Hertz(1_600.0))
            .with_value(GAIN.at(1), Decibels(6.0))
            .with_value(KIND.at(2), Kind::HighCut24)
            .with_value(FREQUENCY.at(2), Hertz(3_200.0)),
        Preset::new("room-for-a-voice", "Room for a voice")
            .with_category("sidechain")
            .with_text(
                "Dips the middle of a backing while a voice at the sidechain sounds, so both \
                 are clear.",
            )
            .with_setting(BANDS, 1)
            .with_value(FREQUENCY.at(0), Hertz(1_800.0))
            .with_value(Q.at(0), Plain(0.5))
            .with_value(THRESHOLD.at(0), Decibels(-40.0))
            .with_value(RATIO.at(0), Plain(2.0))
            .with_value(RANGE.at(0), Decibels(6.0))
            .with_value(ATTACK.at(0), Seconds(0.02))
            .with_value(RELEASE.at(0), Seconds(0.3))
            .with_value(EXTERNAL.at(0), true),
    ]
}

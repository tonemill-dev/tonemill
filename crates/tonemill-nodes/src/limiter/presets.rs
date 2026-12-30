//! Values to begin with. How much is held down depends on the level of what comes in.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Seconds};

use super::{CEILING, LOOK_AHEAD, RELEASE, SLOW_STAGE};

pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("smooth-master", "Smooth master")
            .with_category("mix")
            .with_text(
                "Stays down between dense peaks and so pumps less, for a finished mix that \
                 should stay calm.",
            )
            .with_setting(LOOK_AHEAD, Seconds(0.01))
            .with_value(RELEASE, Seconds(0.08))
            .with_value(SLOW_STAGE, true),
        Preset::new("loud-master", "Loud master")
            .with_category("mix")
            .with_text(
                "Comes back at once after each peak, which keeps more of the loudness of a \
                 dense mix.",
            )
            .with_setting(LOOK_AHEAD, Seconds(0.003))
            .with_value(CEILING, Decibels(-0.5))
            .with_value(RELEASE, Seconds(0.03)),
        Preset::new("lossy-files", "Lossy files")
            .with_category("mix")
            .with_text(
                "Leaves more room below full scale, as files with lossy compression add peaks.",
            )
            .with_value(CEILING, Decibels(-2.0))
            .with_value(RELEASE, Seconds(0.2)),
        Preset::new("single-track", "Single track")
            .with_category("repair")
            .with_text(
                "Holds a drum or a voice that jumps out well below full scale, and delays it \
                 very little.",
            )
            .with_setting(LOOK_AHEAD, Seconds(0.001))
            .with_value(CEILING, Decibels(-6.0))
            .with_value(RELEASE, Seconds(0.05)),
    ]
}

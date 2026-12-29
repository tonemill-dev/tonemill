//! Values to begin with. All but one give only the echoes, as behind a send.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Plain, QuarterNotes, Ratio, Seconds};

use super::{
    BEND_TIME, Change, FEEDBACK, FEEDBACK_DRIVE, FEEDBACK_HIGH_CUT, FEEDBACK_LOW_CUT, LEVEL, MIX,
    OUTPUT_LAYOUT, OutputLayout, PAN, PING_PONG, TAPS, TIME, TIME_CHANGE,
};

pub(super) fn presets() -> Vec<Preset> {
    vec![
        Preset::new("ping-pong", "Ping-pong")
            .with_category("rhythm")
            .with_text(
                "Dotted eighths that jump between left and right and get quieter, for leads and \
                 plucks.",
            )
            .with_setting(OUTPUT_LAYOUT, OutputLayout::Stereo)
            .with_value(TIME.at(0), QuarterNotes(0.75).into())
            .with_value(PING_PONG, true)
            .with_value(FEEDBACK, Ratio(0.45))
            .with_value(FEEDBACK_LOW_CUT, Hertz(250.0))
            .with_value(FEEDBACK_HIGH_CUT, Hertz(4_500.0)),
        Preset::new("walking-taps", "Walking taps")
            .with_category("rhythm")
            .with_text(
                "Four echoes in an uneven rhythm wander across the room and repeat quieter, for \
                 sparse notes.",
            )
            .with_setting(OUTPUT_LAYOUT, OutputLayout::Stereo)
            .with_setting(TAPS, 4)
            .with_value(TIME.at(0), QuarterNotes(0.75).into())
            .with_value(TIME.at(1), QuarterNotes(1.5).into())
            .with_value(TIME.at(2), QuarterNotes(2.5).into())
            .with_value(TIME.at(3), QuarterNotes(4.0).into())
            .with_value(LEVEL.at(1), Decibels(-3.0))
            .with_value(LEVEL.at(2), Decibels(-5.0))
            .with_value(LEVEL.at(3), Decibels(-8.0))
            .with_value(PAN.at(0), Plain(-0.8))
            .with_value(PAN.at(1), Plain(0.3))
            .with_value(PAN.at(2), Plain(0.9))
            .with_value(PAN.at(3), Plain(-0.3))
            .with_value(FEEDBACK, Ratio(0.25))
            .with_value(FEEDBACK_HIGH_CUT, Hertz(5_000.0)),
        Preset::new("slapback", "Slapback")
            .with_category("voice")
            .with_text(
                "One quick echo right behind the sound, for voices and guitars that should stay \
                 close.",
            )
            .with_value(TIME.at(0), Seconds(0.11).into())
            .with_value(FEEDBACK, Ratio(0.0)),
        Preset::new("worn-tape", "Worn tape")
            .with_category("colour")
            .with_text(
                "Echoes that get darker, denser and thinner each time, and slide when the time \
                 moves.",
            )
            .with_value(TIME.at(0), Seconds(0.38).into())
            .with_value(FEEDBACK, Ratio(0.6))
            .with_value(FEEDBACK_LOW_CUT, Hertz(180.0))
            .with_value(FEEDBACK_HIGH_CUT, Hertz(2_800.0))
            .with_value(FEEDBACK_DRIVE, Decibels(10.0))
            .with_value(TIME_CHANGE, Change::Bend)
            .with_value(BEND_TIME, Seconds(0.8)),
        Preset::new("metal-tube", "Metal tube")
            .with_category("colour")
            .with_text(
                "Echoes so close that they ring with a pitch of their own, for drums and noise.",
            )
            .with_value(TIME.at(0), Seconds(0.0055).into())
            .with_value(FEEDBACK, Ratio(0.93))
            .with_value(FEEDBACK_HIGH_CUT, Hertz(9_000.0)),
        Preset::new("endless-echoes", "Endless echoes")
            .with_category("space")
            .with_text(
                "Echoes whose middle stays until the feedback is turned down, to build walls of \
                 sound.",
            )
            .with_value(TIME.at(0), QuarterNotes(1.5).into())
            .with_value(FEEDBACK, Ratio(1.03))
            .with_value(FEEDBACK_LOW_CUT, Hertz(200.0))
            .with_value(FEEDBACK_HIGH_CUT, Hertz(2_500.0))
            .with_value(FEEDBACK_DRIVE, Decibels(8.0)),
        Preset::new("doubling", "Doubling")
            .with_category("insert")
            .with_text(
                "A copy on each side, too soon to be heard as an echo, to make a sound wide \
                 where mono does not matter.",
            )
            .with_setting(OUTPUT_LAYOUT, OutputLayout::Stereo)
            .with_setting(TAPS, 2)
            .with_value(TIME.at(0), Seconds(0.017).into())
            .with_value(TIME.at(1), Seconds(0.027).into())
            .with_value(PAN.at(0), Plain(-1.0))
            .with_value(PAN.at(1), Plain(1.0))
            .with_value(FEEDBACK, Ratio(0.0))
            .with_value(MIX, Ratio(0.45)),
    ]
}

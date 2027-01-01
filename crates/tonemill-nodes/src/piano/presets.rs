//! Values to begin with. What a preset does not name is at its default.
//!
//! `../piano.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out. The pedal belongs to the player,
//! so no preset moves it.
//!
//! `LEVEL` makes each about as loud as the others, over whole phrases in low, middle and high keys, and a little softer
//! than the piano without a preset. That leaves room for eight notes at full strength with the pedal down. How late each
//! hammer is decides how high their peak gets. The levels follow from many chances, and with each of them it stayed below
//! full scale. Where there are two pairs of microphones, all of that is so for both together.
//!
//! Sounds for playing alone are heard through a wide pair of omnis, which is a part of how they sound, and most others
//! through the crossed pair that is usual, which keeps every key in mono.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Degrees, Plain, Ratio, Seconds, Semitones};

use super::{
    ANGLE, DAMPING, DECAY, DISTANCE, FELT, HARDNESS, KIND, Kind, LEVEL, LOOSE_STRENGTH,
    LOOSE_TIMING, MICROPHONES, Microphone, NOISE, PATTERN, RINGING_ALONG, SPREAD, STRETCH, TUNING,
    VELOCITY, VELOCITY_TO_BRIGHTNESS,
};

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    let categories = [solo(), mix(), character(), atmosphere()];
    categories.into_iter().flatten().collect()
}

fn solo() -> Vec<Preset> {
    let piano = |id, name, text| Preset::new(id, name).with_category("solo").with_text(text);
    vec![
        piano(
            "under-the-lid",
            "Under the lid",
            "Full and close to the hammers, and with the pedal many strings that ring along, \
             for playing alone.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Hammers)
        .with_value(PATTERN.at(0), Ratio(0.0))
        .with_value(SPREAD.at(0), Plain(1.3))
        .with_value(HARDNESS, Ratio(0.6))
        .with_value(NOISE, Decibels(8.0))
        .with_value(DECAY, Plain(1.4))
        .with_value(DAMPING, Ratio(0.4))
        .with_value(RINGING_ALONG, Decibels(8.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.7))
        .with_value(LOOSE_TIMING, Seconds(0.001))
        .with_value(LOOSE_STRENGTH, Ratio(0.03))
        .with_value(LEVEL, Decibels(-3.2)),
        piano(
            "from-the-hall",
            "From the hall",
            "Round and further away, where notes melt together, for slow pieces with much \
             pedal.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Front)
        .with_value(DISTANCE.at(0), Plain(1.3))
        .with_value(PATTERN.at(0), Ratio(0.0))
        .with_value(SPREAD.at(0), Plain(1.0))
        .with_value(HARDNESS, Ratio(0.3))
        .with_value(NOISE, Decibels(-18.0))
        .with_value(DECAY, Plain(1.6))
        .with_value(DAMPING, Ratio(0.35))
        .with_value(RINGING_ALONG, Decibels(8.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.4))
        .with_value(LOOSE_TIMING, Seconds(0.002))
        .with_value(LEVEL, Decibels(-2.0)),
        piano(
            "soft-and-close",
            "Soft and close",
            "Dark and near, so that one hears each hammer knock, for calm pieces.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Hammers)
        .with_value(PATTERN.at(0), Ratio(0.0))
        .with_value(SPREAD.at(0), Plain(0.5))
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(FELT, Ratio(0.25))
        .with_value(NOISE, Decibels(9.0))
        .with_value(VELOCITY, Ratio(0.5))
        .with_value(RINGING_ALONG, Decibels(3.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.3))
        .with_value(LOOSE_TIMING, Seconds(0.002))
        .with_value(LOOSE_STRENGTH, Ratio(0.05))
        .with_value(LEVEL, Decibels(0.3)),
    ]
}

fn mix() -> Vec<Preset> {
    let piano = |id, name, text| Preset::new(id, name).with_category("mix").with_text(text);
    vec![
        piano(
            "bright-edge",
            "Bright edge",
            "Hard and clear at each stroke, to be heard through drums and guitars.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Hammers)
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(NOISE, Decibels(6.0))
        .with_value(VELOCITY, Ratio(0.7))
        .with_value(DECAY, Plain(0.8))
        .with_value(RINGING_ALONG, Decibels(-12.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.3))
        .with_value(LEVEL, Decibels(-3.2)),
        piano(
            "dry-and-short",
            "Dry and short",
            "Firm strokes that soon make room again, for quick chords and rhythms.",
        )
        .with_value(DISTANCE.at(0), Plain(0.7))
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(VELOCITY, Ratio(0.65))
        .with_value(DECAY, Plain(0.35))
        .with_value(DAMPING, Ratio(0.85))
        .with_value(RINGING_ALONG, Decibels(-24.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.6))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(-1.9)),
        piano(
            "narrow-and-even",
            "Narrow and even",
            "In the middle, with soft and hard notes close to each other, to stay behind a \
             voice.",
        )
        .with_value(DISTANCE.at(0), Plain(1.5))
        .with_value(ANGLE.at(0), Degrees(50.0))
        .with_value(HARDNESS, Ratio(0.4))
        .with_value(NOISE, Decibels(-6.0))
        .with_value(VELOCITY, Ratio(0.3))
        .with_value(DECAY, Plain(0.6))
        .with_value(DAMPING, Ratio(0.7))
        .with_value(RINGING_ALONG, Decibels(-9.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.0))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(-3.3)),
    ]
}

fn character() -> Vec<Preset> {
    let piano = |id, name, text| {
        Preset::new(id, name)
            .with_category("character")
            .with_text(text)
    };
    vec![
        piano(
            "out-of-tune",
            "Out of tune",
            "Octaves that rub against each other, knocking and loose like an old piano in a \
             corner, for rags and sad waltzes.",
        )
        .with_setting(KIND, Kind::SmallUpright)
        .with_value(MICROPHONES.at(0), Microphone::Player)
        .with_value(HARDNESS, Ratio(0.8))
        .with_value(NOISE, Decibels(6.0))
        .with_value(DECAY, Plain(0.55))
        .with_value(DAMPING, Ratio(0.25))
        .with_value(STRETCH, Semitones(0.05))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.7))
        .with_value(LOOSE_TIMING, Seconds(0.006))
        .with_value(LOOSE_STRENGTH, Ratio(0.12))
        .with_value(LEVEL, Decibels(-1.4)),
        piano(
            "muted-strings",
            "Muted strings",
            "Dull and stopped at once, as with a hand on the strings, for patterns that tick \
             along.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Behind)
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(NOISE, Decibels(-9.0))
        .with_value(VELOCITY, Ratio(0.2))
        .with_value(DECAY, Plain(0.22))
        .with_value(DAMPING, Ratio(0.8))
        .with_value(RINGING_ALONG, Decibels(-24.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.2))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(-0.8)),
        piano(
            "deep-and-huge",
            "Deep and huge",
            "An octave below the key with long, growling strings, for bass lines and single \
             dark notes.",
        )
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(NOISE, Decibels(-3.0))
        .with_value(DECAY, Plain(2.0))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(1.0))
        .with_value(LOOSE_TIMING, Seconds(0.001))
        .with_value(LEVEL, Decibels(-3.9)),
        piano(
            "small-and-thin",
            "Small and thin",
            "An octave above the key, short and glassy, for playful melodies.",
        )
        .with_value(DISTANCE.at(0), Plain(0.8))
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(VELOCITY, Ratio(0.05))
        .with_value(DECAY, Plain(0.7))
        .with_value(DAMPING, Ratio(0.6))
        .with_value(TUNING, Semitones(12.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.1))
        .with_value(LOOSE_TIMING, Seconds(0.003))
        .with_value(LOOSE_STRENGTH, Ratio(0.1))
        .with_value(RINGING_ALONG, Decibels(-6.0))
        .with_value(LEVEL, Decibels(-3.1)),
    ]
}

fn atmosphere() -> Vec<Preset> {
    let piano = |id, name, text| {
        Preset::new(id, name)
            .with_category("atmosphere")
            .with_text(text)
    };
    vec![
        piano(
            "endless",
            "Endless",
            "Soft strokes that go on long after their end and pile up, for few and slow notes.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Crook)
        .with_value(DISTANCE.at(0), Plain(1.2))
        .with_value(HARDNESS, Ratio(0.15))
        .with_value(NOISE, Decibels(-18.0))
        .with_value(DECAY, Plain(4.0))
        .with_value(DAMPING, Ratio(0.0))
        .with_value(RINGING_ALONG, Decibels(12.0))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.3))
        .with_value(LOOSE_TIMING, Seconds(0.004))
        .with_value(LEVEL, Decibels(-5.5)),
        piano(
            "shimmer",
            "Shimmer",
            "High strings that hardly stop, with octaves a little too wide, for sparse \
             chords above everything else.",
        )
        .with_value(MICROPHONES.at(0), Microphone::Front)
        .with_value(PATTERN.at(0), Ratio(0.0))
        .with_value(SPREAD.at(0), Plain(1.5))
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(NOISE, Decibels(-12.0))
        .with_value(DECAY, Plain(3.0))
        .with_value(DAMPING, Ratio(0.05))
        .with_value(RINGING_ALONG, Decibels(15.0))
        .with_value(TUNING, Semitones(12.0))
        .with_value(STRETCH, Semitones(0.05))
        .with_value(VELOCITY_TO_BRIGHTNESS, Ratio(0.2))
        .with_value(LOOSE_TIMING, Seconds(0.003))
        .with_value(LEVEL, Decibels(-3.8)),
    ]
}

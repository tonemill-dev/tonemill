//! Values to begin with. What a preset does not name is at its default.
//!
//! `../piano.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out. The pedal belongs to the player,
//! so no preset moves it.
//!
//! `LEVEL` makes each about as loud as the piano without a preset, over whole phrases in low, middle and
//! high keys. Hard chords with the pedal down stay below full scale.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Plain, Ratio, Seconds, Semitones};

use super::{
    DAMPING, DECAY, DISTANCE, HARDNESS, LEVEL, LOOSE_STRENGTH, LOOSE_TIMING, NOISE, RINGING_ALONG,
    SEAT, STRETCH, Seat, TUNING, VELOCITY, WIDTH,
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
            "Wide and full, with near hammers, and with the pedal many strings that ring \
             along, for playing alone.",
        )
        .with_value(DISTANCE, Ratio(0.0))
        .with_value(WIDTH, Ratio(1.0))
        .with_value(HARDNESS, Ratio(0.6))
        .with_value(NOISE, Decibels(8.0))
        .with_value(DECAY, Plain(1.4))
        .with_value(DAMPING, Ratio(0.4))
        .with_value(RINGING_ALONG, Decibels(8.0))
        .with_value(LOOSE_TIMING, Seconds(0.001))
        .with_value(LOOSE_STRENGTH, Ratio(0.03))
        .with_value(LEVEL, Decibels(-2.0)),
        piano(
            "from-the-hall",
            "From the hall",
            "Round and further away, where notes melt together, for slow pieces with much \
             pedal.",
        )
        .with_value(SEAT, Seat::Front)
        .with_value(DISTANCE, Ratio(1.0))
        .with_value(WIDTH, Ratio(0.7))
        .with_value(HARDNESS, Ratio(0.3))
        .with_value(NOISE, Decibels(-18.0))
        .with_value(DECAY, Plain(1.6))
        .with_value(DAMPING, Ratio(0.35))
        .with_value(RINGING_ALONG, Decibels(8.0))
        .with_value(LOOSE_TIMING, Seconds(0.002))
        .with_value(LEVEL, Decibels(-0.5)),
        piano(
            "soft-and-close",
            "Soft and close",
            "Dark and near, so that one hears each hammer knock, for calm pieces.",
        )
        .with_value(DISTANCE, Ratio(0.0))
        .with_value(WIDTH, Ratio(0.35))
        .with_value(HARDNESS, Ratio(0.0))
        .with_value(NOISE, Decibels(9.0))
        .with_value(VELOCITY, Ratio(0.5))
        .with_value(RINGING_ALONG, Decibels(3.0))
        .with_value(LOOSE_TIMING, Seconds(0.002))
        .with_value(LOOSE_STRENGTH, Ratio(0.05))
        .with_value(LEVEL, Decibels(-2.5)),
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
        .with_value(DISTANCE, Ratio(0.0))
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(NOISE, Decibels(6.0))
        .with_value(VELOCITY, Ratio(0.7))
        .with_value(DECAY, Plain(0.8))
        .with_value(RINGING_ALONG, Decibels(-12.0))
        .with_value(LEVEL, Decibels(-1.5)),
        piano(
            "dry-and-short",
            "Dry and short",
            "Firm strokes that soon make room again, for quick chords and rhythms.",
        )
        .with_value(DISTANCE, Ratio(0.1))
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(VELOCITY, Ratio(0.75))
        .with_value(DECAY, Plain(0.35))
        .with_value(DAMPING, Ratio(0.85))
        .with_value(RINGING_ALONG, Decibels(-24.0))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(0.1)),
        piano(
            "narrow-and-even",
            "Narrow and even",
            "In the middle, with soft and hard notes close to each other, to stay behind a \
             voice.",
        )
        .with_value(DISTANCE, Ratio(0.6))
        .with_value(WIDTH, Ratio(0.1))
        .with_value(HARDNESS, Ratio(0.4))
        .with_value(NOISE, Decibels(-6.0))
        .with_value(VELOCITY, Ratio(0.3))
        .with_value(DECAY, Plain(0.6))
        .with_value(DAMPING, Ratio(0.7))
        .with_value(RINGING_ALONG, Decibels(-9.0))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(-1.5)),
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
            "Octaves that rub against each other, knocking and short like an old piano in a \
             corner, for rags and sad waltzes.",
        )
        .with_value(DISTANCE, Ratio(0.5))
        .with_value(WIDTH, Ratio(0.25))
        .with_value(HARDNESS, Ratio(0.8))
        .with_value(NOISE, Decibels(6.0))
        .with_value(DECAY, Plain(0.55))
        .with_value(DAMPING, Ratio(0.25))
        .with_value(STRETCH, Semitones(0.15))
        .with_value(LOOSE_TIMING, Seconds(0.006))
        .with_value(LOOSE_STRENGTH, Ratio(0.12))
        .with_value(LEVEL, Decibels(1.5)),
        piano(
            "muted-strings",
            "Muted strings",
            "Dull and stopped at once, as with a hand on the strings, for patterns that tick \
             along.",
        )
        .with_value(DISTANCE, Ratio(0.8))
        .with_value(WIDTH, Ratio(0.6))
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(NOISE, Decibels(-9.0))
        .with_value(VELOCITY, Ratio(0.6))
        .with_value(DECAY, Plain(0.15))
        .with_value(DAMPING, Ratio(0.8))
        .with_value(RINGING_ALONG, Decibels(-24.0))
        .with_value(LOOSE_TIMING, Seconds(0.0))
        .with_value(LEVEL, Decibels(2.8)),
        piano(
            "deep-and-huge",
            "Deep and huge",
            "An octave below the key with long, growling strings, for bass lines and single \
             dark notes.",
        )
        .with_value(DISTANCE, Ratio(0.2))
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(NOISE, Decibels(-3.0))
        .with_value(DECAY, Plain(2.0))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LOOSE_TIMING, Seconds(0.001))
        .with_value(LEVEL, Decibels(-2.5)),
        piano(
            "small-and-thin",
            "Small and thin",
            "An octave above the key, short and glassy, for playful melodies.",
        )
        .with_value(DISTANCE, Ratio(0.3))
        .with_value(WIDTH, Ratio(0.15))
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(NOISE, Decibels(4.0))
        .with_value(VELOCITY, Ratio(0.3))
        .with_value(DECAY, Plain(0.4))
        .with_value(DAMPING, Ratio(0.6))
        .with_value(TUNING, Semitones(12.0))
        .with_value(LOOSE_TIMING, Seconds(0.003))
        .with_value(LOOSE_STRENGTH, Ratio(0.1))
        .with_value(LEVEL, Decibels(1.4)),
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
        .with_value(DISTANCE, Ratio(0.6))
        .with_value(WIDTH, Ratio(0.8))
        .with_value(HARDNESS, Ratio(0.15))
        .with_value(NOISE, Decibels(-18.0))
        .with_value(DECAY, Plain(4.0))
        .with_value(DAMPING, Ratio(0.0))
        .with_value(RINGING_ALONG, Decibels(12.0))
        .with_value(LOOSE_TIMING, Seconds(0.004))
        .with_value(LEVEL, Decibels(-4.0)),
        piano(
            "shimmer",
            "Shimmer",
            "High strings that hardly stop, with octaves a little too wide, for sparse \
             chords above everything else.",
        )
        .with_value(DISTANCE, Ratio(0.7))
        .with_value(WIDTH, Ratio(1.0))
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(NOISE, Decibels(-12.0))
        .with_value(DECAY, Plain(3.0))
        .with_value(DAMPING, Ratio(0.05))
        .with_value(RINGING_ALONG, Decibels(15.0))
        .with_value(TUNING, Semitones(12.0))
        .with_value(STRETCH, Semitones(0.1))
        .with_value(LOOSE_TIMING, Seconds(0.003))
        .with_value(LEVEL, Decibels(-1.5)),
    ]
}

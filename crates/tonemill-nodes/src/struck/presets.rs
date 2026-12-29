//! Values to begin with. What a preset does not name is at its default.
//!
//! `../struck.rs` explains each parameter. To add a sound, copy one that is close, and change its name,
//! its sentence and its values. Values that are the default are left out.
//!
//! What is none of the materials has partials of its own. Each is a line with its pitch as a multiple
//! of that of the note, its level, and the seconds in which it falls by 60 dB. They are the same for low
//! and for high notes.
//!
//! C4 at full velocity has a level between -29 and -20 dB where it is loudest, and a peak below -6 dB.
//! `LEVEL` sets it. Long tones pile up, so a bass line has to stay below full scale by some decibels too.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};

use super::{
    DAMPING, DECAY, HARDNESS, LEVEL, MATERIAL, Material, NOISE, PARTIALS, PLACE, TUNING, WIDTH,
};

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    let categories = [bars(), bells(), glass_and_metal(), strings(), textures()];
    categories.into_iter().flatten().collect()
}

fn bars() -> Vec<Preset> {
    let bar = |name, text| Preset::new(name).with_category("bars").with_text(text);
    vec![
        bar(
            "Soft mallets",
            "Bars of metal under felt, round and without a stroke, and they ring on after each \
             note, for calm chords.",
        )
        .with_value(HARDNESS, Ratio(0.0))
        .with_value(NOISE, Decibels(-9.0))
        .with_value(DAMPING, Ratio(0.15))
        .with_value(LEVEL, Decibels(-2.0)),
        bar(
            "Hard mallets",
            "Bars of metal under hard mallets, bright at the stroke and round soon after, for \
             melodies that lead.",
        )
        .with_value(HARDNESS, Ratio(0.9))
        .with_value(PLACE, Ratio(0.2))
        .with_value(LEVEL, Decibels(5.0)),
        bar(
            "Muted bar",
            "Short and dull like a bar with a hand on it, for patterns that stay behind.",
        )
        .with_numbers(PARTIALS, MUTED_BAR.as_flattened())
        .with_value(HARDNESS, Ratio(0.4))
        .with_value(LEVEL, Decibels(4.5)),
        bar(
            "Deep wood",
            "Large bars of wood under soft mallets, warm and low, for bass lines and slow \
             patterns.",
        )
        .with_value(MATERIAL, Material::Marimba)
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LEVEL, Decibels(-4.0)),
        bar(
            "Dry wood",
            "Small bars of wood under hard mallets, high, knocking and gone at once, for fast \
             figures.",
        )
        .with_value(MATERIAL, Material::Marimba)
        .with_value(HARDNESS, Ratio(0.95))
        .with_value(NOISE, Decibels(4.0))
        .with_value(DECAY, Plain(0.3))
        .with_value(TUNING, Semitones(12.0))
        .with_value(LEVEL, Decibels(3.0)),
        bar(
            "Steel bars",
            "Two octaves above the key, thin and glittering, to double a melody.",
        )
        .with_value(MATERIAL, Material::Glockenspiel)
        .with_value(TUNING, Semitones(24.0))
        .with_value(LEVEL, Decibels(2.0)),
        bar(
            "Music box",
            "Small and clear with a faint click, and notes ring into each other, for lullabies.",
        )
        .with_numbers(PARTIALS, COMB.as_flattened())
        .with_value(NOISE, Decibels(-4.0))
        .with_value(DAMPING, Ratio(0.0))
        .with_value(TUNING, Semitones(12.0))
        .with_value(WIDTH, Ratio(0.25)),
    ]
}

fn bells() -> Vec<Preset> {
    let bell = |name, text| Preset::new(name).with_category("bells").with_text(text);
    vec![
        bell(
            "Tower bell",
            "Heavy and dark with a minor third in its ring, for single strokes that have time to \
             fade.",
        )
        .with_value(MATERIAL, Material::ChurchBell)
        .with_value(DECAY, Plain(1.5))
        .with_value(DAMPING, Ratio(0.0))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LEVEL, Decibels(-7.5)),
        bell(
            "Handbell",
            "Bright for a moment and then nearly one pure tone, for clear and simple melodies.",
        )
        .with_value(MATERIAL, Material::SmallBell)
        .with_value(LEVEL, Decibels(-1.0)),
        bell(
            "Tube chimes",
            "Solemn and bright, with a pitch that seems to come from below, for accents.",
        )
        .with_value(MATERIAL, Material::TubularBell)
        .with_value(HARDNESS, Ratio(0.65))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(LEVEL, Decibels(1.0)),
    ]
}

fn glass_and_metal() -> Vec<Preset> {
    let body = |name, text| {
        let preset = Preset::new(name).with_category("glass and metal");
        preset.with_text(text)
    };
    vec![
        body(
            "Wine glasses",
            "Thin and clear with a slight waver and short highs, for sparse notes.",
        )
        .with_numbers(PARTIALS, GLASS.as_flattened())
        .with_value(DAMPING, Ratio(0.3))
        .with_value(TUNING, Semitones(12.0)),
        body(
            "Singing bowl",
            "A few tones that swell and ebb slowly for half a minute, for moments of rest.",
        )
        .with_numbers(PARTIALS, BOWL.as_flattened())
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(NOISE, Decibels(-12.0))
        .with_value(DAMPING, Ratio(0.1))
        .with_value(LEVEL, Decibels(-7.5)),
        body(
            "Dark gong",
            "Deep, dense and without a clear pitch, and its highs go long before its lows, for the \
             start of something large.",
        )
        .with_numbers(PARTIALS, GONG.as_flattened())
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LEVEL, Decibels(-4.0)),
    ]
}

fn strings() -> Vec<Preset> {
    let string = |name, text| {
        let preset = Preset::new(name).with_category("strings").with_text(text);
        preset.with_value(MATERIAL, Material::PluckedString)
    };
    vec![
        string(
            "Steel string",
            "Plucked near its end, thin and bright, for broken chords that cut through.",
        )
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(PLACE, Ratio(0.15))
        .with_value(LEVEL, Decibels(1.0)),
        string(
            "Soft harp",
            "Plucked nearer to the middle with a soft finger, round and ringing on, for slow \
             figures.",
        )
        .with_value(HARDNESS, Ratio(0.35))
        .with_value(PLACE, Ratio(0.7))
        .with_value(DAMPING, Ratio(0.1)),
        string(
            "Long wire",
            "Two octaves below the key, buzzing with all its overtones and slow to fall, for \
             drones.",
        )
        .with_value(HARDNESS, Ratio(1.0))
        .with_value(PLACE, Ratio(0.0))
        .with_value(DECAY, Plain(3.0))
        .with_value(DAMPING, Ratio(0.1))
        .with_value(TUNING, Semitones(-24.0))
        .with_value(LEVEL, Decibels(-1.0)),
    ]
}

fn textures() -> Vec<Preset> {
    let texture = |name, text| Preset::new(name).with_category("texture").with_text(text);
    vec![
        texture(
            "Undertones",
            "Its partials lie below the key instead of above it and add up to a minor chord, for \
             strange and dark melodies.",
        )
        .with_numbers(PARTIALS, UNDERTONES.as_flattened())
        .with_value(HARDNESS, Ratio(0.3))
        .with_value(NOISE, Decibels(-9.0))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(LEVEL, Decibels(-6.0)),
        texture(
            "Glass dust",
            "Only fine high tones that shimmer without a clear pitch, to lay over other sounds.",
        )
        .with_numbers(PARTIALS, DUST.as_flattened())
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(DAMPING, Ratio(0.0))
        .with_value(LEVEL, Decibels(-2.0)),
    ]
}

/// The first three partials of a tuned bar, which a hand takes away at once, the highs first.
const MUTED_BAR: [[f64; 3]; 3] = [[1.0, 1.0, 0.4], [4.0, 0.5, 0.15], [10.0, 0.25, 0.06]];

/// A tooth of steel that is held at one end.
const COMB: [[f64; 3]; 3] = [[1.0, 1.0, 3.5], [6.27, 0.3, 0.7], [17.55, 0.12, 0.15]];

/// Those of the rim of a glass. Its two halves are never quite the same, so each partial is a pair.
const GLASS: [[f64; 3]; 10] = [
    [1.0, 1.0, 3.0],
    [1.0012, 0.4, 3.0],
    [2.32, 0.7, 2.0],
    [2.3245, 0.3, 2.0],
    [4.25, 0.5, 1.2],
    [4.256, 0.2, 1.2],
    [6.63, 0.3, 0.7],
    [6.641, 0.15, 0.7],
    [9.38, 0.2, 0.4],
    [9.4, 0.1, 0.4],
];

/// Pairs that lie so close that they swell and ebb, each at a pace of its own, and faster for high keys.
const BOWL: [[f64; 3]; 8] = [
    [1.0, 1.0, 60.0],
    [1.0015, 0.7, 60.0],
    [2.71, 0.6, 35.0],
    [2.7132, 0.4, 35.0],
    [5.04, 0.35, 12.0],
    [5.0428, 0.25, 12.0],
    [7.95, 0.2, 6.0],
    [7.958, 0.1, 6.0],
];

/// Many tones at irregular distances, of which none stands out.
const GONG: [[f64; 3]; 28] = [
    [0.5, 0.7, 30.0],
    [0.83, 0.8, 28.0],
    [1.0, 1.0, 26.0],
    [1.013, 0.6, 26.0],
    [1.37, 0.8, 22.0],
    [1.52, 0.6, 20.0],
    [1.79, 0.7, 18.0],
    [2.04, 0.7, 17.0],
    [2.31, 0.6, 15.0],
    [2.38, 0.5, 15.0],
    [2.77, 0.6, 13.0],
    [3.06, 0.5, 12.0],
    [3.41, 0.6, 11.0],
    [3.58, 0.5, 10.0],
    [4.03, 0.5, 9.0],
    [4.46, 0.5, 8.0],
    [4.71, 0.4, 7.5],
    [5.25, 0.5, 6.5],
    [5.83, 0.4, 5.5],
    [6.12, 0.4, 5.0],
    [6.87, 0.4, 4.2],
    [7.49, 0.3, 3.6],
    [8.36, 0.4, 3.0],
    [9.11, 0.3, 2.6],
    [10.3, 0.3, 2.1],
    [11.7, 0.3, 1.7],
    [13.2, 0.2, 1.3],
    [15.1, 0.2, 1.0],
];

/// The pitch of the key divided by 1, 2, 3 and so on, where overtones multiply it.
const UNDERTONES: [[f64; 3]; 6] = [
    [1.0, 1.0, 3.0],
    [0.5, 0.8, 5.0],
    [0.333_333, 0.7, 6.0],
    [0.25, 0.6, 7.0],
    [0.2, 0.5, 8.0],
    [0.166_667, 0.5, 9.0],
];

/// Tones far above the key at uneven distances, so that none of them gives the shimmer a pitch.
const DUST: [[f64; 3]; 24] = [
    [6.13, 0.5, 2.6],
    [6.91, 0.6, 1.4],
    [7.58, 0.7, 3.4],
    [8.37, 0.5, 0.9],
    [9.05, 0.8, 2.2],
    [9.13, 0.6, 2.0],
    [10.4, 0.7, 1.1],
    [11.2, 0.9, 3.0],
    [11.9, 0.6, 0.7],
    [12.8, 0.8, 1.8],
    [13.7, 1.0, 2.5],
    [14.1, 0.5, 0.6],
    [15.3, 0.8, 1.5],
    [16.6, 0.9, 2.1],
    [16.7, 0.7, 1.9],
    [18.2, 0.8, 0.8],
    [19.5, 0.9, 1.7],
    [21.1, 0.7, 1.2],
    [22.4, 0.8, 0.5],
    [24.7, 0.9, 1.4],
    [27.3, 0.7, 0.9],
    [30.2, 0.8, 1.1],
    [33.8, 0.6, 0.6],
    [38.1, 0.6, 0.8],
];

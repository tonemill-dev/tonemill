//! Values to begin with. What a preset does not name is at its default.
//!
//! `../struck.rs` explains each parameter. To add a sound, copy one that is close, and change its id, its
//! name, its sentence and its values. Values that are the default are left out.
//!
//! What is none of the materials has partials of its own. Each is a line with its pitch as a multiple
//! of that of the note, its level, and the seconds in which it falls by 60 dB. They are the same for low
//! and for high notes. Some have a fourth number, the seconds in which they build up. A few presets give their
//! partials one by one as parameters, so that all of them can be moved by hand.
//!
//! C4 at full velocity has a level between -29 and -20 dB where it is loudest, and a peak below -6 dB.
//! `LEVEL` sets it. Long tones pile up, so a bass line has to stay below full scale by some decibels too.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds, Semitones};

use super::{
    ATTACK, DAMPING, DECAY, DETUNE, HARDNESS, HIGH_CUT, KEY_TO_DECAY, LEVEL, MATERIAL, Material,
    NOISE, PARTIAL_DECAY, PARTIAL_LEVEL, PARTIAL_PITCH, PARTIALS, PLACE, RISES, SWELL, TUNING,
    WIDTH,
};
use crate::common::is;

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    let categories = [bars(), bells(), glass_and_metal(), strings(), textures()];
    categories.into_iter().flatten().collect()
}

fn bars() -> Vec<Preset> {
    let bar = |id, name, text| Preset::new(id, name).with_category("bars").with_text(text);
    vec![
        bar(
            "soft-mallets",
            "Soft mallets",
            "Bars of metal under felt, round and without a stroke, and they ring on after each \
             note, for calm chords.",
        )
        .with_value(HARDNESS, Ratio(0.0))
        .with_value(NOISE, Decibels(-9.0))
        .with_value(DAMPING, Ratio(0.15))
        .with_value(LEVEL, Decibels(-2.0)),
        bar(
            "hard-mallets",
            "Hard mallets",
            "Bars of metal under hard mallets, bright at the stroke and round soon after, for \
             melodies that lead.",
        )
        .with_value(HARDNESS, Ratio(0.9))
        .with_value(PLACE, Ratio(0.2))
        .with_value(LEVEL, Decibels(5.0)),
        bar(
            "muted-bar",
            "Muted bar",
            "Short and dull like a bar with a hand on it, for patterns that stay behind.",
        )
        .with_numbers(PARTIALS, MUTED_BAR.as_flattened())
        .with_value(HARDNESS, Ratio(0.4))
        .with_value(LEVEL, Decibels(4.5)),
        bar(
            "deep-wood",
            "Deep wood",
            "Large bars of wood under soft mallets, warm and low, for bass lines and slow \
             patterns.",
        )
        .with_value(MATERIAL, Material::Marimba)
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LEVEL, Decibels(-4.0)),
        bar(
            "dry-wood",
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
            "steel-bars",
            "Steel bars",
            "Two octaves above the key, thin and glittering, to double a melody.",
        )
        .with_value(MATERIAL, Material::Glockenspiel)
        .with_value(TUNING, Semitones(24.0))
        .with_value(LEVEL, Decibels(2.0)),
        bar(
            "music-box",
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
    let bell = |id, name, text| Preset::new(id, name).with_category("bells").with_text(text);
    vec![
        bell(
            "tower-bell",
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
            "handbell",
            "Handbell",
            "Bright for a moment and then nearly one pure tone, for clear and simple melodies.",
        )
        .with_value(MATERIAL, Material::SmallBell)
        .with_value(LEVEL, Decibels(-1.0)),
        bell(
            "tube-chimes",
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
    let body = |id, name, text| {
        let preset = Preset::new(id, name).with_category("glass and metal");
        preset.with_text(text)
    };
    vec![
        body(
            "wine-glasses",
            "Wine glasses",
            "Thin and clear with a slight waver and short highs, for sparse notes.",
        )
        .with_numbers(PARTIALS, GLASS.as_flattened())
        .with_value(DAMPING, Ratio(0.3))
        .with_value(TUNING, Semitones(12.0)),
        body(
            "singing-bowl",
            "Singing bowl",
            "A few tones that swell and ebb slowly for half a minute, for moments of rest.",
        )
        .with_numbers(PARTIALS, BOWL.as_flattened())
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(NOISE, Decibels(-12.0))
        .with_value(DAMPING, Ratio(0.1))
        .with_value(LEVEL, Decibels(-7.5)),
        rising(
            body(
                "dark-gong",
                "Dark gong",
                "Deep, dense and without a clear pitch, and its highs go long before its lows, for the \
                 start of something large.",
            ),
            &GONG,
        )
        .with_value(SWELL, Ratio(0.0))
        .with_value(HARDNESS, Ratio(0.2))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(TUNING, Semitones(-12.0))
        .with_value(LEVEL, Decibels(-4.0)),
        rising(
            body(
                "round-gong",
                "Round gong",
                "One clear pitch that sways slowly under a soft stroke, for a slow pulse or a \
                 calm bass line.",
            ),
            &ROUND_GONG,
        )
        .with_value(HARDNESS, Ratio(0.3))
        .with_value(NOISE, Decibels(-6.0))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(LEVEL, Decibels(-2.1)),
        rising(
            body(
                "small-gong",
                "Small gong",
                "High, bright and clanging, and gone after two seconds, for accents that cut \
                 through.",
            ),
            &SMALL_GONG,
        )
        .with_value(HARDNESS, Ratio(0.6))
        .with_value(DAMPING, Ratio(0.2))
        .with_value(TUNING, Semitones(12.0))
        .with_value(LEVEL, Decibels(0.9)),
        rising(
            body(
                "opening-gong",
                "Opening gong",
                "A dull stroke out of which a bright shimmer opens, for a change that announces \
                 itself.",
            ),
            &OPENING_GONG,
        )
        .with_value(DAMPING, Ratio(0.2))
        .with_value(LEVEL, Decibels(-0.2)),
        one_by_one(
            body(
                "rubbed-rims",
                "Rubbed rims",
                "Glasses that a wet finger rubs, which come without a stroke and sway slowly, for \
                 calm lines and long notes.",
            ),
            &[[1.0, 0.0, 12.0], [2.0, -12.0, 8.0], [3.0, -16.0, 6.0]],
        )
        .with_value(NOISE, Decibels(f64::NEG_INFINITY))
        .with_value(ATTACK, Seconds(0.35))
        .with_value(DETUNE, Hertz(0.5))
        .with_value(KEY_TO_DECAY, Ratio(0.5))
        .with_value(HIGH_CUT, Hertz(2_500.0))
        .with_value(DAMPING, Ratio(0.1))
        .with_value(LEVEL, Decibels(-3.0)),
    ]
}

/// Gives a preset partials that can move: the pitch of each, its level in decibels and its decay. Those that
/// lie where the parameters begin are left out.
fn one_by_one(preset: Preset, partials: &[[f64; 3]]) -> Preset {
    let preset = preset.with_value(MATERIAL, Material::Own);
    let partials = partials.iter().zip(0..);
    partials.fold(preset, |preset, ([pitch, level, decay], place)| {
        let preset = if is(*pitch, f64::from(place) + 1.0) {
            preset
        } else {
            preset.with_value(PARTIAL_PITCH.at(place), Plain(*pitch))
        };
        preset
            .with_value(PARTIAL_LEVEL.at(place), Decibels(*level))
            .with_value(PARTIAL_DECAY.at(place), Seconds(*decay))
    })
}

/// Gives a preset partials of its own that build up.
fn rising(preset: Preset, partials: &[[f64; 4]]) -> Preset {
    let tones = partials.iter().flat_map(|[tone @ .., _]| *tone);
    let rises = partials.iter().map(|[.., rise]| *rise);
    preset
        .with_numbers(PARTIALS, &tones.collect::<Vec<_>>())
        .with_numbers(RISES, &rises.collect::<Vec<_>>())
}

fn strings() -> Vec<Preset> {
    let string = |id, name, text| {
        let preset = Preset::new(id, name)
            .with_category("strings")
            .with_text(text);
        preset.with_value(MATERIAL, Material::PluckedString)
    };
    vec![
        string(
            "steel-string",
            "Steel string",
            "Plucked near its end, thin and bright, for broken chords that cut through.",
        )
        .with_value(HARDNESS, Ratio(0.7))
        .with_value(PLACE, Ratio(0.15))
        .with_value(LEVEL, Decibels(1.0)),
        string(
            "soft-harp",
            "Soft harp",
            "Plucked nearer to the middle with a soft finger, round and ringing on, for slow \
             figures.",
        )
        .with_value(HARDNESS, Ratio(0.35))
        .with_value(PLACE, Ratio(0.7))
        .with_value(DAMPING, Ratio(0.1)),
        string(
            "long-wire",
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
        one_by_one(
            string(
                "evening-lute",
                "Evening lute",
                "Round and dark, and it sways a little while it fades, for quiet lines that leave \
                 room.",
            ),
            &[
                [1.0, 0.0, 4.0],
                [2.0, -7.0, 2.2],
                [3.0, -9.0, 1.3],
                [4.0, -14.0, 0.9],
                [5.0, -18.0, 0.7],
                [6.0, -22.0, 0.5],
            ],
        )
        .with_value(NOISE, Decibels(-12.0))
        .with_value(ATTACK, Seconds(0.008))
        .with_value(DETUNE, Hertz(0.45))
        .with_value(KEY_TO_DECAY, Ratio(0.5))
        .with_value(HIGH_CUT, Hertz(1_500.0))
        .with_value(DAMPING, Ratio(0.15)),
    ]
}

fn textures() -> Vec<Preset> {
    let texture = |id, name, text| {
        Preset::new(id, name)
            .with_category("texture")
            .with_text(text)
    };
    vec![
        texture(
            "undertones",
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
            "glass-dust",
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
const GONG: [[f64; 4]; 28] = [
    [0.5, 0.7, 30.0, 0.0],
    [0.83, 0.8, 28.0, 0.0],
    [1.0, 1.0, 26.0, 0.0],
    [1.013, 0.6, 26.0, 0.0],
    [1.37, 0.8, 22.0, 0.0],
    [1.52, 0.6, 20.0, 0.0],
    [1.79, 0.7, 18.0, 0.17],
    [2.04, 0.7, 17.0, 0.19],
    [2.31, 0.6, 15.0, 0.22],
    [2.38, 0.5, 15.0, 0.23],
    [2.77, 0.6, 13.0, 0.27],
    [3.06, 0.5, 12.0, 0.3],
    [3.41, 0.6, 11.0, 0.33],
    [3.58, 0.5, 10.0, 0.35],
    [4.03, 0.5, 9.0, 0.4],
    [4.46, 0.5, 8.0, 0.44],
    [4.71, 0.4, 7.5, 0.47],
    [5.25, 0.5, 6.5, 0.52],
    [5.83, 0.4, 5.5, 0.58],
    [6.12, 0.4, 5.0, 0.61],
    [6.87, 0.4, 4.2, 0.69],
    [7.49, 0.3, 3.6, 0.76],
    [8.36, 0.4, 3.0, 0.85],
    [9.11, 0.3, 2.6, 0.93],
    [10.3, 0.3, 2.1, 1.06],
    [11.7, 0.3, 1.7, 1.21],
    [13.2, 0.2, 1.3, 1.38],
    [15.1, 0.2, 1.0, 1.58],
];

/// A thick one with a dome in its middle, which tunes the strongest of them. The two of a pair sway
/// against each other, slower the closer they lie.
const ROUND_GONG: [[f64; 4]; 13] = [
    [1.0, 1.0, 14.0, 0.0],
    [1.007, 0.45, 13.0, 0.0],
    [1.52, 0.12, 6.0, 0.02],
    [2.0, 0.45, 8.0, 0.04],
    [2.013, 0.25, 7.5, 0.04],
    [2.74, 0.2, 4.5, 0.06],
    [3.01, 0.25, 4.0, 0.06],
    [3.46, 0.12, 3.0, 0.08],
    [4.04, 0.16, 2.6, 0.08],
    [4.9, 0.1, 2.0, 0.1],
    [5.6, 0.1, 1.6, 0.1],
    [6.9, 0.07, 1.1, 0.12],
    [8.3, 0.06, 0.8, 0.12],
];

/// A thin plate with a bent rim. Its middle moves alone, with tones far from any scale.
const SMALL_GONG: [[f64; 4]; 15] = [
    [1.0, 0.9, 2.6, 0.0],
    [1.51, 0.6, 2.2, 0.0],
    [1.94, 0.7, 2.2, 0.01],
    [2.73, 0.8, 1.8, 0.01],
    [3.01, 0.7, 1.7, 0.02],
    [3.62, 0.5, 1.5, 0.02],
    [4.1, 0.6, 1.4, 0.03],
    [4.76, 0.6, 1.3, 0.03],
    [5.42, 0.5, 1.1, 0.03],
    [6.2, 0.5, 1.0, 0.04],
    [7.15, 0.4, 0.9, 0.04],
    [8.39, 0.4, 0.8, 0.05],
    [9.6, 0.3, 0.7, 0.05],
    [11.2, 0.25, 0.6, 0.06],
    [13.1, 0.2, 0.5, 0.06],
];

/// A wide and thin one, whose lows feed its highs after the stroke. Longer times for these let it open
/// later.
const OPENING_GONG: [[f64; 4]; 44] = [
    [0.62, 0.55, 11.4, 0.0],
    [0.76, 0.93, 13.2, 0.0],
    [0.82, 0.8, 11.3, 0.0],
    [0.97, 0.68, 13.1, 0.0],
    [1.04, 0.56, 11.3, 0.0],
    [1.11, 0.94, 13.1, 0.0],
    [1.28, 0.81, 11.1, 0.0],
    [1.37, 0.69, 12.9, 0.0],
    [1.57, 0.57, 10.9, 0.0],
    [1.67, 0.99, 9.4, 0.18],
    [1.77, 0.91, 11.2, 0.15],
    [2.02, 0.88, 9.7, 0.21],
    [2.14, 0.76, 11.5, 0.24],
    [2.27, 1.32, 10.0, 0.18],
    [2.58, 1.26, 11.6, 0.24],
    [2.73, 1.13, 10.3, 0.3],
    [3.09, 1.02, 8.8, 0.27],
    [3.27, 1.74, 10.5, 0.33],
    [3.46, 1.6, 9.1, 0.39],
    [3.9, 1.49, 10.6, 0.33],
    [4.12, 1.29, 9.4, 0.39],
    [4.63, 2.29, 10.8, 0.51],
    [4.89, 2.08, 9.6, 0.42],
    [5.16, 1.87, 8.3, 0.51],
    [5.8, 1.65, 9.6, 0.66],
    [6.12, 2.62, 8.2, 0.51],
    [6.45, 2.24, 9.3, 0.63],
    [7.23, 1.89, 7.5, 0.81],
    [7.62, 1.54, 8.6, 0.66],
    [8.52, 2.42, 7.0, 0.84],
    [8.98, 2.1, 5.9, 1.02],
    [9.45, 1.79, 6.7, 0.81],
    [10.6, 1.43, 5.4, 1.05],
    [11.1, 2.27, 6.2, 1.26],
    [11.7, 1.99, 5.3, 0.99],
    [13.0, 1.68, 5.8, 1.29],
    [13.7, 1.36, 4.8, 1.53],
    [15.3, 2.13, 3.8, 1.29],
    [16.1, 1.85, 4.5, 1.59],
    [16.9, 1.57, 3.7, 1.89],
    [18.8, 1.29, 4.0, 2.4],
    [19.8, 2.03, 3.4, 1.95],
    [22.0, 1.75, 3.7, 2.49],
    [23.1, 1.47, 3.0, 2.94],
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

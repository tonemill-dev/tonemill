//! Values to begin with: whole kits, each in the order of General MIDI. What a kit does not name is as in
//! the standard kit.
//!
//! A kit is a list of what differs for some of its keys. The first entry that names a key counts, so
//! single keys come before groups, and one without keys, for all the others, comes last.
//! `../drums.rs` explains each value, and `kit.rs` says what the sounds are. The choke group and the pan
//! come with the sound, also on a key that usually has another one. `KIT_LEVEL` makes a kit about as
//! loud as the others in the same beat.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks the presets. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added kit.
#![expect(clippy::too_many_lines, reason = "they are lists")]

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};

use super::kit::{STANDARD_KIT, Sound};
use super::{CHOKE_GROUP, DECAY, KIT_LEVEL, LEVEL, NOISE, PLACES, SOUND, TONE, TUNING, VARIATION};

/// What a kit does to some of its keys.
#[derive(Clone, Copy)]
struct Drum {
    /// By their numbers in MIDI. None stands for all that no entry before has named.
    keys: &'static [u32],
    /// Another sound than that of the standard kit.
    sound: Option<Sound>,
    /// In semitones.
    tuning: f64,
    decay: f64,
    tone: f64,
    /// In decibels, as the level.
    noise: f64,
    level: f64,
    /// Another choke group than that of the sound, or 0 for none.
    choke_group: Option<u32>,
}

/// A drum of the standard kit, from which the others differ.
const USUAL: Drum = Drum {
    keys: &[],
    sound: None,
    tuning: 0.0,
    decay: 1.0,
    tone: 0.0,
    noise: 0.0,
    level: 0.0,
    choke_group: None,
};

const KICKS: &[u32] = &[35, 36];
const SNARES: &[u32] = &[38, 40];
const TOMS: &[u32] = &[41, 43, 45, 47, 48, 50];
const HI_HATS: &[u32] = &[42, 44, 46];
const CRASHES: &[u32] = &[49, 52, 55, 57];
const RIDES: &[u32] = &[51, 53, 59];

/// The settings and the values for all keys that differ.
fn kit(mut preset: Preset, drums: &[Drum]) -> Preset {
    // One that does not say how many places it has has all of them.
    let places = preset.settings.get(PLACES).unwrap_or(u32::MAX);
    let places = || (0..places).zip(STANDARD_KIT);
    let entry_for = |key: u32| {
        let is_for = |drum: &Drum| drum.keys.is_empty() || drum.keys.contains(&key);
        drums.iter().position(is_for)
    };
    // A key that does not exist, or one that an earlier entry has already taken.
    debug_assert!(
        (0..drums.len()).all(|entry| places().any(|(_, (key, _))| entry_for(key) == Some(entry))),
        "{} has an entry that no key uses",
        preset.name
    );
    for (place, (key, usual)) in places() {
        let drum = entry_for(key).map_or(&USUAL, |entry| &drums[entry]);
        preset = drum.put_into(preset, place, usual);
    }
    preset
}

impl Drum {
    fn put_into(&self, mut kit: Preset, place: u32, usual: Sound) -> Preset {
        if let Some(sound) = self.sound.filter(|sound| *sound != usual) {
            kit = kit.with_setting(SOUND.at(place), sound);
        }
        if self.tuning != USUAL.tuning {
            kit = kit.with_value(TUNING.at(place), Semitones(self.tuning));
        }
        if self.decay != USUAL.decay {
            kit = kit.with_value(DECAY.at(place), Plain(self.decay));
        }
        if self.tone != USUAL.tone {
            kit = kit.with_value(TONE.at(place), Plain(self.tone));
        }
        if self.noise != USUAL.noise {
            kit = kit.with_value(NOISE.at(place), Decibels(self.noise));
        }
        if self.level != USUAL.level {
            kit = kit.with_value(LEVEL.at(place), Decibels(self.level));
        }
        if let Some(group) = self.choke_group {
            kit = kit.with_value(CHOKE_GROUP.at(place), group);
        }
        kit
    }
}

/// Every kit, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    let categories = [acoustic(), quiet(), electronic(), percussion()];
    categories.into_iter().flatten().collect()
}

fn acoustic() -> Vec<Preset> {
    let named = |id, name, text| {
        let preset = Preset::new(id, name).with_category("acoustic");
        preset.with_text(text)
    };
    vec![
        kit(
            named(
                "dry-and-close",
                "Dry and close",
                "Damped skins and short cymbals with clear strokes, for tight grooves and small \
                 rooms.",
            )
            .with_value(KIT_LEVEL, Decibels(1.5)),
            &[
                Drum {
                    keys: KICKS,
                    decay: 0.4,
                    noise: 4.0,
                    ..USUAL
                },
                Drum {
                    keys: SNARES,
                    decay: 0.45,
                    noise: 1.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    decay: 0.35,
                    noise: 3.0,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    decay: 0.6,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    decay: 0.3,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    decay: 0.35,
                    tone: -0.2,
                    ..USUAL
                },
                Drum {
                    decay: 0.6,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "high-and-tight",
                "High and tight",
                "Small drums tuned high, bright and snapping, for fast beats with many strokes.",
            )
            .with_value(KIT_LEVEL, Decibels(-1.0)),
            &[
                Drum {
                    keys: KICKS,
                    tuning: 5.0,
                    decay: 0.6,
                    tone: 0.4,
                    ..USUAL
                },
                Drum {
                    keys: SNARES,
                    tuning: 6.0,
                    decay: 0.7,
                    tone: 0.3,
                    noise: 2.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    tuning: 7.0,
                    decay: 0.6,
                    tone: 0.2,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    tuning: 4.0,
                    decay: 0.6,
                    tone: 0.2,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    tuning: 6.0,
                    decay: 0.5,
                    tone: 0.2,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    tuning: 4.0,
                    decay: 0.7,
                    tone: 0.2,
                    ..USUAL
                },
                Drum {
                    tuning: 4.0,
                    decay: 0.8,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "loose-and-loud",
                "Loose and loud",
                "Rattling wires, open skins and cymbals that wash over everything, for choruses.",
            )
            .with_value(KIT_LEVEL, Decibels(-4.5)),
            &[
                Drum {
                    keys: KICKS,
                    decay: 1.6,
                    noise: 3.0,
                    ..USUAL
                },
                Drum {
                    keys: SNARES,
                    tuning: -1.0,
                    decay: 2.2,
                    noise: 4.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    decay: 1.6,
                    noise: 2.0,
                    ..USUAL
                },
                // The closed one is not quite closed.
                Drum {
                    keys: &[42],
                    decay: 3.0,
                    ..USUAL
                },
                Drum {
                    keys: &[44, 46],
                    decay: 1.5,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    decay: 1.5,
                    level: 2.0,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    decay: 1.4,
                    tone: 0.2,
                    level: 3.0,
                    ..USUAL
                },
                Drum {
                    decay: 1.4,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "deep-and-heavy",
                "Deep and heavy",
                "Large skins tuned low that ring for long under dark cymbals, for slow music.",
            )
            .with_value(KIT_LEVEL, Decibels(-2.5)),
            &[
                Drum {
                    keys: KICKS,
                    tuning: -5.0,
                    decay: 1.8,
                    tone: -0.2,
                    ..USUAL
                },
                Drum {
                    keys: SNARES,
                    tuning: -6.0,
                    decay: 1.7,
                    tone: -0.2,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    tuning: -7.0,
                    decay: 1.8,
                    tone: -0.2,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    tuning: -5.0,
                    decay: 1.2,
                    tone: -0.4,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    tuning: -7.0,
                    decay: 1.3,
                    tone: -0.4,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    tuning: -5.0,
                    decay: 1.3,
                    tone: -0.4,
                    ..USUAL
                },
                Drum {
                    tuning: -7.0,
                    decay: 1.5,
                    tone: -0.2,
                    ..USUAL
                },
            ],
        ),
    ]
}

fn quiet() -> Vec<Preset> {
    let named = |id, name, text| Preset::new(id, name).with_category("quiet").with_text(text);
    vec![
        kit(
            named(
                "under-felt",
                "Under felt",
                "Dark and round, as if a cloth lay on every drum, for calm music.",
            )
            .with_value(KIT_LEVEL, Decibels(1.0)),
            &[
                Drum {
                    keys: KICKS,
                    decay: 0.8,
                    tone: -0.7,
                    noise: -8.0,
                    ..USUAL
                },
                Drum {
                    keys: SNARES,
                    tuning: -2.0,
                    decay: 0.7,
                    tone: -0.8,
                    noise: -7.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    decay: 0.8,
                    tone: -0.8,
                    noise: -6.0,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    decay: 0.6,
                    tone: -0.9,
                    noise: -6.0,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    decay: 0.8,
                    tone: -0.9,
                    noise: -6.0,
                    level: -4.0,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    decay: 0.8,
                    tone: -0.9,
                    noise: -12.0,
                    level: -2.0,
                    ..USUAL
                },
                Drum {
                    decay: 0.8,
                    tone: -0.7,
                    noise: -4.0,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "wire-brushes",
                "Wire brushes",
                "Taps and sweeps of brushes on the snare, with a soft kick and cymbals that are \
                 hardly touched, for ballads and quiet swing.",
            )
            // With more, the hand that sweeps is too restless for quiet music.
            .with_value(VARIATION, Ratio(0.25))
            .with_value(KIT_LEVEL, Decibels(3.0)),
            &[
                Drum {
                    keys: KICKS,
                    decay: 0.7,
                    tone: -0.4,
                    noise: -5.0,
                    level: -4.0,
                    ..USUAL
                },
                // A tap, a sweep there and back that takes two beats at about 100 BPM, and one in one way for a
                // single beat.
                Drum {
                    keys: &[38],
                    sound: Some(Sound::BrushTap),
                    ..USUAL
                },
                Drum {
                    keys: &[39],
                    sound: Some(Sound::BrushDoubleSweep),
                    decay: 2.0,
                    level: -7.0,
                    ..USUAL
                },
                Drum {
                    keys: &[40],
                    sound: Some(Sound::BrushSweep),
                    level: -3.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    decay: 0.8,
                    tone: -0.4,
                    noise: 3.0,
                    level: -4.0,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    tone: -0.2,
                    noise: -4.0,
                    level: -4.0,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    tone: -0.3,
                    noise: -6.0,
                    level: -5.0,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    tone: -0.2,
                    noise: -12.0,
                    level: -1.0,
                    ..USUAL
                },
                Drum {
                    tone: -0.2,
                    noise: -2.0,
                    level: -4.0,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "swept-skins",
                "Swept skins",
                "Soft noise that sweeps in place of a snare, rather than brushes, with a gentle \
                 kick and a ride with hardly any stroke, for calm electronic beats.",
            )
            .with_value(KIT_LEVEL, Decibels(4.0)),
            &[
                Drum {
                    keys: KICKS,
                    decay: 0.7,
                    tone: -0.4,
                    noise: -5.0,
                    level: -3.0,
                    ..USUAL
                },
                // A short breath of noise, and two long ones.
                Drum {
                    keys: &[38],
                    sound: Some(Sound::Cabasa),
                    tuning: -18.0,
                    decay: 1.5,
                    tone: -0.3,
                    level: 6.0,
                    ..USUAL
                },
                Drum {
                    keys: &[39],
                    sound: Some(Sound::Cabasa),
                    tuning: -23.0,
                    decay: 4.0,
                    tone: -0.3,
                    level: 1.0,
                    ..USUAL
                },
                Drum {
                    keys: &[40],
                    sound: Some(Sound::Cabasa),
                    tuning: -18.0,
                    decay: 4.0,
                    tone: -0.3,
                    level: 1.0,
                    ..USUAL
                },
                Drum {
                    keys: TOMS,
                    decay: 0.7,
                    tone: -0.5,
                    noise: 2.0,
                    level: -3.0,
                    ..USUAL
                },
                Drum {
                    keys: HI_HATS,
                    tone: -0.3,
                    noise: -4.0,
                    level: -3.0,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    tone: -0.4,
                    noise: -4.0,
                    level: -4.0,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    tone: -0.2,
                    noise: -15.0,
                    ..USUAL
                },
                Drum {
                    tone: -0.3,
                    noise: -2.0,
                    level: -3.0,
                    ..USUAL
                },
            ],
        ),
    ]
}

fn electronic() -> Vec<Preset> {
    let named = |id, name, text| {
        let preset = Preset::new(id, name).with_category("electronic");
        preset.with_text(text)
    };
    // The bass drum drops from high above its pitch, which on a small drum is a sweep.
    let sweep = |tuning| Drum {
        sound: Some(Sound::BassDrum),
        tuning,
        tone: -0.6,
        noise: -12.0,
        ..USUAL
    };
    vec![
        kit(
            named(
                "drum-machine",
                "Drum machine",
                "A long humming kick, toms that sweep and thin cymbals, each stroke like the one \
                 before, for electronic beats.",
            )
            .with_value(VARIATION, Ratio(0.0))
            .with_value(KIT_LEVEL, Decibels(-1.5)),
            &[
                Drum {
                    keys: &[35],
                    decay: 1.0,
                    ..sweep(2.0)
                },
                Drum {
                    keys: &[36],
                    decay: 4.0,
                    ..sweep(-2.0)
                },
                Drum {
                    keys: &[38],
                    sound: Some(Sound::ElectricSnare),
                    decay: 0.8,
                    ..USUAL
                },
                Drum {
                    keys: &[40],
                    tuning: 5.0,
                    decay: 0.5,
                    ..USUAL
                },
                Drum {
                    keys: &[41],
                    ..sweep(5.0)
                },
                Drum {
                    keys: &[43],
                    ..sweep(8.0)
                },
                Drum {
                    keys: &[45],
                    ..sweep(11.0)
                },
                Drum {
                    keys: &[47],
                    ..sweep(14.0)
                },
                Drum {
                    keys: &[48],
                    ..sweep(17.0)
                },
                Drum {
                    keys: &[50],
                    ..sweep(20.0)
                },
                Drum {
                    keys: HI_HATS,
                    tuning: 8.0,
                    decay: 0.4,
                    tone: 0.5,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    tuning: 8.0,
                    decay: 0.5,
                    tone: 0.4,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    tuning: 8.0,
                    decay: 0.4,
                    tone: 0.3,
                    ..USUAL
                },
                Drum {
                    decay: 0.7,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "clicks-and-hiss",
                "Clicks and hiss",
                "Tiny ticks, blips and puffs of noise in place of drums, for sparse electronic \
                 music.",
            )
            .with_value(VARIATION, Ratio(0.2))
            .with_value(KIT_LEVEL, Decibels(4.0)),
            &[
                Drum {
                    keys: KICKS,
                    tuning: 2.0,
                    decay: 0.2,
                    tone: 0.3,
                    level: -6.0,
                    ..USUAL
                },
                Drum {
                    keys: &[38],
                    sound: Some(Sound::Maracas),
                    tuning: -5.0,
                    decay: 0.6,
                    level: 6.0,
                    ..USUAL
                },
                Drum {
                    keys: &[40],
                    sound: Some(Sound::Maracas),
                    tuning: 3.0,
                    decay: 0.3,
                    level: 7.0,
                    ..USUAL
                },
                Drum {
                    keys: &[41],
                    decay: 0.2,
                    ..sweep(12.0)
                },
                Drum {
                    keys: &[43],
                    decay: 0.2,
                    ..sweep(15.0)
                },
                Drum {
                    keys: &[45],
                    decay: 0.2,
                    ..sweep(18.0)
                },
                Drum {
                    keys: &[47],
                    decay: 0.2,
                    ..sweep(20.0)
                },
                Drum {
                    keys: &[48],
                    decay: 0.2,
                    ..sweep(22.0)
                },
                Drum {
                    keys: &[50],
                    decay: 0.2,
                    ..sweep(24.0)
                },
                Drum {
                    keys: &[42, 44],
                    sound: Some(Sound::Claves),
                    tuning: 18.0,
                    decay: 0.2,
                    level: 6.0,
                    ..USUAL
                },
                Drum {
                    keys: &[46],
                    sound: Some(Sound::Cabasa),
                    tuning: 5.0,
                    decay: 1.5,
                    level: 2.0,
                    ..USUAL
                },
                Drum {
                    keys: CRASHES,
                    sound: Some(Sound::Cabasa),
                    decay: 4.0,
                    level: -3.0,
                    ..USUAL
                },
                Drum {
                    keys: RIDES,
                    sound: Some(Sound::Claves),
                    tuning: 12.0,
                    decay: 0.4,
                    level: 5.0,
                    ..USUAL
                },
                Drum {
                    keys: &[69, 70],
                    decay: 0.3,
                    level: 8.0,
                    ..USUAL
                },
                Drum {
                    decay: 0.3,
                    ..USUAL
                },
            ],
        ),
    ]
}

fn percussion() -> Vec<Preset> {
    let named = |id, name, text| {
        let preset = Preset::new(id, name).with_category("percussion");
        preset.with_text(text)
    };
    let of = |sound, tuning| Drum {
        sound: Some(sound),
        tuning,
        ..USUAL
    };
    let metal = |keys, sound, tuning| Drum {
        keys,
        decay: 1.5,
        ..of(sound, tuning)
    };
    vec![
        kit(
            named(
                "played-by-hand",
                "Played by hand",
                "Congas, bongos, shakers and jingles on the keys of a drum kit, to turn any beat \
                 into a lighter one.",
            )
            .with_value(KIT_LEVEL, Decibels(2.0)),
            &[
                Drum {
                    keys: &[35],
                    decay: 1.3,
                    ..of(Sound::LowConga, -14.0)
                },
                Drum {
                    keys: &[36],
                    decay: 1.2,
                    ..of(Sound::LowConga, -11.0)
                },
                Drum {
                    keys: &[38],
                    level: 6.0,
                    ..of(Sound::MuteHighConga, 3.0)
                },
                Drum {
                    keys: &[40],
                    decay: 0.7,
                    level: 6.0,
                    ..of(Sound::HighBongo, 2.0)
                },
                Drum {
                    keys: &[41],
                    ..of(Sound::LowConga, -5.0)
                },
                Drum {
                    keys: &[43],
                    ..of(Sound::LowConga, -2.0)
                },
                Drum {
                    keys: &[45],
                    ..of(Sound::LowConga, 1.0)
                },
                Drum {
                    keys: &[47],
                    level: 2.0,
                    ..of(Sound::OpenHighConga, 0.0)
                },
                Drum {
                    keys: &[48],
                    level: 5.0,
                    ..of(Sound::LowBongo, 0.0)
                },
                Drum {
                    keys: &[50],
                    level: 5.0,
                    ..of(Sound::HighBongo, 0.0)
                },
                Drum {
                    keys: &[42],
                    level: 4.0,
                    ..of(Sound::Maracas, 0.0)
                },
                Drum {
                    keys: &[44],
                    level: 4.0,
                    ..of(Sound::Cabasa, 0.0)
                },
                Drum {
                    keys: &[46],
                    decay: 3.0,
                    ..of(Sound::Cabasa, 0.0)
                },
                Drum {
                    keys: &[49],
                    decay: 2.5,
                    ..of(Sound::Tambourine, 0.0)
                },
                Drum {
                    keys: &[52, 57],
                    decay: 3.0,
                    ..of(Sound::Tambourine, -5.0)
                },
                Drum {
                    keys: &[55],
                    ..of(Sound::Tambourine, 3.0)
                },
                Drum {
                    keys: &[51, 59],
                    decay: 0.7,
                    level: 5.0,
                    ..of(Sound::Tambourine, 0.0)
                },
                Drum {
                    keys: &[53],
                    ..of(Sound::HighAgogo, 0.0)
                },
            ],
        ),
        kit(
            named(
                "bare-metal",
                "Bare metal",
                "Bells, bars and plates of metal on every key, for sparse and cold patterns.",
            )
            .with_value(KIT_LEVEL, Decibels(4.0)),
            &[
                Drum {
                    keys: &[35],
                    decay: 4.0,
                    ..of(Sound::Cowbell, -24.0)
                },
                Drum {
                    keys: &[36],
                    decay: 3.0,
                    ..of(Sound::LowAgogo, -24.0)
                },
                Drum {
                    keys: &[37],
                    decay: 0.4,
                    ..of(Sound::HighAgogo, 0.0)
                },
                Drum {
                    keys: &[38],
                    decay: 1.5,
                    level: 2.0,
                    ..of(Sound::Cowbell, -7.0)
                },
                Drum {
                    keys: &[39],
                    level: 4.0,
                    choke_group: Some(0),
                    ..of(Sound::MuteTriangle, -12.0)
                },
                Drum {
                    keys: &[40],
                    decay: 1.5,
                    ..of(Sound::Cowbell, 0.0)
                },
                Drum {
                    keys: &[41],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -17.0)
                },
                Drum {
                    keys: &[43],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -14.0)
                },
                Drum {
                    keys: &[45],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -10.0)
                },
                Drum {
                    keys: &[47],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -7.0)
                },
                Drum {
                    keys: &[48],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -5.0)
                },
                Drum {
                    keys: &[50],
                    decay: 2.0,
                    ..of(Sound::LowAgogo, -2.0)
                },
                Drum {
                    keys: &[42, 44],
                    level: 3.0,
                    ..of(Sound::MuteTriangle, 0.0)
                },
                Drum {
                    keys: &[46],
                    ..of(Sound::OpenTriangle, 0.0)
                },
                // Else the hi-hat, which is a triangle too, would stop them.
                Drum {
                    keys: CRASHES,
                    decay: 2.0,
                    choke_group: Some(0),
                    ..of(Sound::OpenTriangle, -12.0)
                },
                Drum {
                    keys: RIDES,
                    decay: 0.6,
                    level: -3.0,
                    ..of(Sound::RideBell, 0.0)
                },
                // In place of skins, wood, seeds and whistles.
                metal(&[58], Sound::Cowbell, 7.0),
                metal(&[60], Sound::HighAgogo, 9.0),
                metal(&[61], Sound::HighAgogo, 7.0),
                metal(&[62], Sound::HighAgogo, 4.0),
                metal(&[63], Sound::HighAgogo, 2.0),
                metal(&[64], Sound::HighAgogo, -3.0),
                metal(&[65], Sound::Cowbell, 4.0),
                metal(&[66], Sound::Cowbell, 2.0),
                metal(&[69], Sound::Tambourine, 5.0),
                metal(&[70], Sound::Tambourine, -5.0),
                metal(&[71], Sound::HighAgogo, 12.0),
                metal(&[72], Sound::HighAgogo, 14.0),
                metal(&[73], Sound::Cowbell, 9.0),
                metal(&[74], Sound::Cowbell, 12.0),
                metal(&[75], Sound::HighAgogo, 17.0),
                metal(&[76], Sound::Cowbell, -2.0),
                metal(&[77], Sound::Cowbell, -4.0),
                metal(&[78], Sound::LowAgogo, 5.0),
                metal(&[79], Sound::LowAgogo, 3.0),
                Drum {
                    decay: 1.5,
                    ..USUAL
                },
            ],
        ),
        kit(
            named(
                "only-cymbals",
                "Only cymbals",
                "Plates of metal from a low clang to a short splash, with nothing from key 60 up, \
                 for swells and restless backgrounds.",
            )
            // Those above are no part of a set of drums and cymbals.
            .with_setting(PLACES, 25),
            &[
                Drum {
                    keys: &[35],
                    decay: 0.4,
                    level: 2.0,
                    ..of(Sound::SecondCrashCymbal, -24.0)
                },
                Drum {
                    keys: &[36],
                    decay: 0.2,
                    level: 6.0,
                    ..of(Sound::ChineseCymbal, -24.0)
                },
                Drum {
                    keys: &[37],
                    decay: 0.1,
                    level: 3.0,
                    ..of(Sound::RideBell, 0.0)
                },
                Drum {
                    keys: &[38],
                    decay: 0.3,
                    ..of(Sound::ChineseCymbal, 0.0)
                },
                Drum {
                    keys: &[39],
                    decay: 0.2,
                    ..of(Sound::SplashCymbal, 7.0)
                },
                Drum {
                    keys: &[40],
                    decay: 0.4,
                    ..of(Sound::SplashCymbal, 0.0)
                },
                Drum {
                    keys: &[41],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -19.0)
                },
                Drum {
                    keys: &[43],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -16.0)
                },
                Drum {
                    keys: &[45],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -13.0)
                },
                Drum {
                    keys: &[47],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -10.0)
                },
                Drum {
                    keys: &[48],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -7.0)
                },
                Drum {
                    keys: &[50],
                    decay: 0.4,
                    ..of(Sound::CrashCymbal, -4.0)
                },
                Drum {
                    keys: &[54],
                    decay: 0.5,
                    ..of(Sound::SplashCymbal, 10.0)
                },
                Drum {
                    keys: &[56],
                    ..of(Sound::RideBell, 7.0)
                },
                Drum {
                    keys: &[58],
                    decay: 1.5,
                    ..of(Sound::ChineseCymbal, -9.0)
                },
            ],
        ),
    ]
}

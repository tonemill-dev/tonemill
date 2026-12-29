//! The sounds of the kit, as numbers. To tune them, nothing else has to be read.
//!
//! The kick, the snare and the toms follow recordings of one jazz kit, Virtuosity Drums
//! (<https://github.com/sfzinstruments/virtuosity_drums>), which are in the public domain under CC0.
//! The brushes follow those of another one, Swirly Drums
//! (<https://github.com/sfzinstruments/karoryfer.swirly-drums>), and for the way of a hand two more,
//! "brush rubbing on snare head" (<https://freesound.org/s/20298/>) and "Brushed Snare"
//! (<https://freesound.org/s/725845/>), all under CC0 as well.
//! Where a name of someone else stands beside a table, the pitches are from there. All other numbers
//! are set by comparing and by ear, and so are the level and the place of each sound: a kit of our
//! own, about as loud from drum to drum.

use super::recipe::{Body, Drop, Plate, Recipe, Single, Skin, Sweep, Trill, Wash};
use crate::choices::names;
use crate::tools::{Blow, Strokes};

/// The kit of General MIDI, with the MIDI pitch and the sound of each place. It stays as it is when
/// there are more sounds.
pub(super) const STANDARD_KIT: [(u32, Sound); PLACE_COUNT] = [
    (35, Sound::AcousticBassDrum),
    (36, Sound::BassDrum),
    (37, Sound::SideStick),
    (38, Sound::AcousticSnare),
    (39, Sound::HandClap),
    (40, Sound::ElectricSnare),
    (41, Sound::LowFloorTom),
    (42, Sound::ClosedHiHat),
    (43, Sound::HighFloorTom),
    (44, Sound::PedalHiHat),
    (45, Sound::LowTom),
    (46, Sound::OpenHiHat),
    (47, Sound::LowMidTom),
    (48, Sound::HighMidTom),
    (49, Sound::CrashCymbal),
    (50, Sound::HighTom),
    (51, Sound::RideCymbal),
    (52, Sound::ChineseCymbal),
    (53, Sound::RideBell),
    (54, Sound::Tambourine),
    (55, Sound::SplashCymbal),
    (56, Sound::Cowbell),
    (57, Sound::SecondCrashCymbal),
    (58, Sound::Vibraslap),
    (59, Sound::SecondRideCymbal),
    (60, Sound::HighBongo),
    (61, Sound::LowBongo),
    (62, Sound::MuteHighConga),
    (63, Sound::OpenHighConga),
    (64, Sound::LowConga),
    (65, Sound::HighTimbale),
    (66, Sound::LowTimbale),
    (67, Sound::HighAgogo),
    (68, Sound::LowAgogo),
    (69, Sound::Cabasa),
    (70, Sound::Maracas),
    (71, Sound::ShortWhistle),
    (72, Sound::LongWhistle),
    (73, Sound::ShortGuiro),
    (74, Sound::LongGuiro),
    (75, Sound::Claves),
    (76, Sound::HighWoodBlock),
    (77, Sound::LowWoodBlock),
    (78, Sound::MuteCuica),
    (79, Sound::OpenCuica),
    (80, Sound::MuteTriangle),
    (81, Sound::OpenTriangle),
];
/// Places in a kit, at most.
pub(super) const PLACE_COUNT: usize = 47;

macro_rules! sounds {
    ($($sound:ident, $name:literal, $text:literal;)*) => {
        /// What a place of the kit sounds like: those of General MIDI in its order, and then others.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Sound {
            $(#[doc = $text] $sound,)*
        }

        names! {
            Sound {
                $($sound: $name,)*
            }
        }
    };
}

sounds! {
    AcousticBassDrum, "acoustic bass drum", "A large bass drum.";
    BassDrum, "bass drum", "A tight bass drum.";
    SideStick, "side stick", "A stick on the rim of a snare drum.";
    AcousticSnare, "acoustic snare", "A snare drum with its wires.";
    HandClap, "hand clap", "Several hands that clap.";
    ElectricSnare, "electric snare", "A snare drum that is short and bright.";
    LowFloorTom, "low floor tom", "The lowest tom.";
    ClosedHiHat, "closed hi-hat", "A hi-hat that is closed.";
    HighFloorTom, "high floor tom", "The second lowest tom.";
    PedalHiHat, "pedal hi-hat", "A hi-hat that is closed with the foot.";
    LowTom, "low tom", "The third lowest tom.";
    OpenHiHat, "open hi-hat", "A hi-hat that rings until it is closed.";
    LowMidTom, "low-mid tom", "The tom in the middle.";
    HighMidTom, "high-mid tom", "The second highest tom.";
    CrashCymbal, "crash cymbal", "A cymbal that is struck hard.";
    HighTom, "high tom", "The highest tom.";
    RideCymbal, "ride cymbal", "A heavy cymbal, struck with the tip of a stick.";
    ChineseCymbal, "chinese cymbal", "A cymbal with its edge bent up.";
    RideBell, "ride bell", "The dome in the middle of a ride cymbal.";
    Tambourine, "tambourine", "Pairs of small discs that jingle.";
    SplashCymbal, "splash cymbal", "A small cymbal that is soon silent.";
    Cowbell, "cowbell", "A bell of sheet metal.";
    SecondCrashCymbal, "second crash cymbal", "A larger crash cymbal.";
    Vibraslap, "vibraslap", "Teeth that rattle in a box.";
    SecondRideCymbal, "second ride cymbal", "A lighter ride cymbal.";
    HighBongo, "high bongo", "The smaller bongo.";
    LowBongo, "low bongo", "The larger bongo.";
    MuteHighConga, "mute high conga", "A high conga with the hand left on it.";
    OpenHighConga, "open high conga", "A high conga that rings.";
    LowConga, "low conga", "A low conga that rings.";
    HighTimbale, "high timbale", "A small drum with a shell of metal.";
    LowTimbale, "low timbale", "A larger drum with a shell of metal.";
    HighAgogo, "high agogo", "The smaller of two bells.";
    LowAgogo, "low agogo", "The larger of two bells.";
    Cabasa, "cabasa", "Beads that are turned around a cylinder.";
    Maracas, "maracas", "Seeds that are shaken in a shell.";
    ShortWhistle, "short whistle", "A whistle that is blown for a moment.";
    LongWhistle, "long whistle", "A whistle that is blown for longer.";
    ShortGuiro, "short guiro", "A stick that is drawn over teeth, quickly.";
    LongGuiro, "long guiro", "A stick that is drawn over teeth, slowly.";
    Claves, "claves", "Two sticks of hard wood.";
    HighWoodBlock, "high wood block", "The smaller of two blocks of wood.";
    LowWoodBlock, "low wood block", "The larger of two blocks of wood.";
    MuteCuica, "mute cuica", "A drum whose skin is rubbed, for a moment.";
    OpenCuica, "open cuica", "A drum whose skin is rubbed, with a pitch that rises.";
    MuteTriangle, "mute triangle", "A triangle that is held.";
    OpenTriangle, "open triangle", "A triangle that rings.";
    BrushTap, "brush tap", "Brushes of wire that tap a snare drum.";
    BrushSweep, "brush sweep", "Brushes of wire that are drawn over a snare drum.";
    BrushDoubleSweep, "brush double sweep", "Brushes of wire that are drawn over a snare drum and back.";
}

impl Sound {
    /// How it is made.
    #[expect(clippy::too_many_lines, reason = "a table")]
    pub(super) const fn recipe(self) -> Recipe {
        match self {
            Self::AcousticBassDrum => Recipe {
                body: Body::Skin(Skin {
                    hertz: 49.0,
                    seconds: 0.9,
                    others: 0.55,
                }),
                drop: Drop {
                    ratio: 1.9,
                    seconds: 0.018,
                    follows: true,
                },
                level: 3.5,
                ..KICK
            },
            Self::BassDrum => Recipe {
                body: Body::Skin(Skin {
                    hertz: 54.0,
                    seconds: 0.42,
                    others: 0.55,
                }),
                noises: &[
                    BEATER,
                    SHELL,
                    Blow {
                        band: [2_500.0, 9_000.0],
                        rise: 0.000_1,
                        fall: 0.008,
                        level: 0.12,
                        ..NOISE
                    },
                ],
                drop: Drop {
                    ratio: 3.0,
                    seconds: 0.018,
                    follows: true,
                },
                level: 5.0,
                ..KICK
            },
            Self::SideStick => Recipe {
                body: Body::Tones(SIDE_STICK),
                noises: &[Blow {
                    level: 0.6,
                    ..KNOCK
                }],
                pan: 0.0,
                level: 6.0,
                ..BLOCK
            },
            Self::AcousticSnare => Recipe {
                body: Body::Tones(SNARE_SKINS),
                noises: &[WIRES, STICK, SHELL],
                drop: Drop {
                    ratio: 1.12,
                    seconds: 0.012,
                    follows: true,
                },
                level: 6.0,
                ..SNARE
            },
            Self::HandClap => Recipe {
                noises: &[
                    Blow {
                        band: [850.0, 3_200.0],
                        rise: 0.000_3,
                        fall: 0.22,
                        level: 1.1,
                        strokes: Strokes {
                            count: 3,
                            apart: 0.010_5,
                            fall: 0.022,
                            together: f64::INFINITY,
                        },
                    },
                    Blow {
                        band: [900.0, 6_500.0],
                        rise: 0.000_3,
                        fall: 0.16,
                        level: 0.7,
                        strokes: Strokes {
                            count: 3,
                            apart: 0.011_7,
                            fall: 0.022,
                            together: f64::INFINITY,
                        },
                    },
                ],
                width: 0.35,
                level: 3.0,
                ..PLAIN
            },
            Self::ElectricSnare => Recipe {
                body: Body::Tones(ELECTRIC_SNARE),
                noises: &[
                    Blow {
                        band: [1_600.0, 12_000.0],
                        rise: 0.000_4,
                        fall: 0.3,
                        level: 1.1,
                        ..NOISE
                    },
                    STICK,
                ],
                drop: Drop {
                    ratio: 1.6,
                    seconds: 0.012,
                    follows: true,
                },
                level: 4.0,
                ..SNARE
            },
            Self::LowFloorTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 73.0,
                    seconds: 1.25,
                    others: 0.9,
                }),
                pan: 0.25,
                ..TOM
            },
            Self::ClosedHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [350.0, 9_500.0],
                    apart: 10.0,
                    seconds: 0.3,
                    shorter: 20_000.0,
                    bright: 10_000.0,
                    rise: 0.0,
                    key: 42,
                    wash: Wash {
                        highs: 1.0,
                        middle: 0.6,
                        fall: 0.93,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(1.5) },
                ..HI_HAT
            },
            Self::HighFloorTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 87.0,
                    seconds: 1.1,
                    others: 0.9,
                }),
                pan: 0.2,
                ..TOM
            },
            Self::PedalHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [350.0, 9_500.0],
                    apart: 10.0,
                    seconds: 0.3,
                    shorter: 20_000.0,
                    bright: 9_000.0,
                    rise: 0.02,
                    key: 42,
                    wash: Wash {
                        highs: 1.2,
                        middle: 0.6,
                        fall: 0.93,
                    },
                    ..CYMBAL
                }),
                level: -8.0,
                ..HI_HAT
            },
            Self::LowTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 104.0,
                    seconds: 1.0,
                    others: 0.9,
                }),
                pan: 0.1,
                ..TOM
            },
            Self::OpenHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [350.0, 9_500.0],
                    apart: 10.0,
                    seconds: 4.2,
                    bright: 9_000.0,
                    rise: 0.01,
                    key: 42,
                    wash: Wash {
                        highs: 0.7,
                        middle: 0.25,
                        fall: 0.48,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(1.5) },
                level: -5.5,
                ..HI_HAT
            },
            Self::LowMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 124.0,
                    seconds: 0.9,
                    others: 0.9,
                }),
                pan: 0.03,
                ..TOM
            },
            Self::HighMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 147.0,
                    seconds: 0.8,
                    others: 0.9,
                }),
                pan: -0.08,
                ..TOM
            },
            Self::CrashCymbal => Recipe {
                body: Body::Plate(Plate { key: 49, ..CYMBAL }),
                noises: const { &tip(1.0) },
                pan: -0.23,
                ..CRASH
            },
            Self::HighTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 175.0,
                    seconds: 0.7,
                    others: 0.9,
                }),
                pan: -0.15,
                ..TOM
            },
            Self::RideCymbal => Recipe {
                body: Body::Plate(RIDE_PLATE),
                noises: const { &tip(6.0) },
                pan: 0.23,
                ..RIDE
            },
            Self::ChineseCymbal => Recipe {
                body: Body::Plate(Plate {
                    seconds: 3.5,
                    bright: 6_000.0,
                    rise: 0.04,
                    key: 52,
                    wash: Wash {
                        highs: 0.5,
                        middle: 0.45,
                        fall: 0.43,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(1.0) },
                pan: 0.28,
                ..CRASH
            },
            Self::RideBell => Recipe {
                body: Body::Plate(Plate {
                    rise: 0.0,
                    dome: RIDE_DOME,
                    ..RIDE_PLATE
                }),
                noises: const { &tip(6.0) },
                pan: 0.23,
                ..RIDE
            },
            Self::Tambourine => Recipe {
                body: Body::Plate(JINGLES),
                noises: &[Blow {
                    band: [6_000.0, 16_000.0],
                    rise: 0.001,
                    fall: 0.13,
                    level: 0.8,
                    strokes: Strokes {
                        count: 2,
                        apart: 0.017,
                        fall: 0.03,
                        together: 0.2,
                    },
                }],
                pan: 0.1,
                width: 0.15,
                level: -6.0,
                ..PLAIN
            },
            Self::SplashCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [450.0, 9_500.0],
                    apart: 14.0,
                    seconds: 2.5,
                    bright: 7_000.0,
                    rise: 0.03,
                    key: 55,
                    wash: Wash {
                        highs: 0.5,
                        middle: 0.35,
                        fall: 0.48,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(1.5) },
                pan: -0.1,
                ..CRASH
            },
            Self::Cowbell => Recipe {
                body: Body::Tones(COWBELL),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.13,
                level: -2.0,
                ..BLOCK
            },
            Self::SecondCrashCymbal => Recipe {
                body: Body::Plate(Plate {
                    apart: 6.0,
                    seconds: 7.5,
                    bright: 4_500.0,
                    rise: 0.1,
                    key: 57,
                    wash: Wash {
                        highs: 0.35,
                        middle: 0.5,
                        fall: 0.35,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(1.0) },
                pan: 0.2,
                ..CRASH
            },
            Self::Vibraslap => Recipe {
                body: Body::Tones(VIBRASLAP),
                noises: &[Blow {
                    band: [1_900.0, 5_500.0],
                    rise: 0.000_3,
                    fall: 0.03,
                    level: 1.3,
                    strokes: Strokes {
                        count: 26,
                        apart: 0.036,
                        fall: 0.03,
                        together: 1.5,
                    },
                }],
                pan: -0.15,
                level: -5.5,
                ..PLAIN
            },
            Self::SecondRideCymbal => Recipe {
                body: Body::Plate(Plate {
                    apart: 9.0,
                    seconds: 7.0,
                    shorter: 5_500.0,
                    bright: 9_000.0,
                    rise: 0.01,
                    key: 59,
                    wash: Wash {
                        highs: 0.8,
                        middle: 0.2,
                        fall: 0.19,
                    },
                    ..CYMBAL
                }),
                noises: const { &tip(5.0) },
                pan: 0.18,
                ..RIDE
            },
            Self::HighBongo => Recipe {
                body: Body::Skin(Skin {
                    hertz: 415.0,
                    seconds: 0.22,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.6, ..SLAP }],
                pan: -0.13,
                ..HAND_DRUM
            },
            Self::LowBongo => Recipe {
                body: Body::Skin(Skin {
                    hertz: 305.0,
                    seconds: 0.28,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.5, ..SLAP }],
                pan: -0.05,
                ..HAND_DRUM
            },
            Self::MuteHighConga => Recipe {
                body: Body::Skin(Skin {
                    hertz: 245.0,
                    seconds: 0.09,
                    others: 0.5,
                }),
                noises: &[Blow { level: 1.1, ..SLAP }],
                pan: 0.13,
                ..HAND_DRUM
            },
            Self::OpenHighConga => Recipe {
                body: Body::Skin(Skin {
                    hertz: 232.0,
                    seconds: 0.5,
                    others: 0.5,
                }),
                noises: &[Blow {
                    level: 0.35,
                    ..SLAP
                }],
                pan: 0.13,
                ..HAND_DRUM
            },
            Self::LowConga => Recipe {
                body: Body::Skin(Skin {
                    hertz: 172.0,
                    seconds: 0.6,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.3, ..SLAP }],
                pan: 0.05,
                ..HAND_DRUM
            },
            Self::HighTimbale => Recipe {
                body: Body::Skin(Skin {
                    hertz: 390.0,
                    seconds: 0.55,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.9, ..SLAP }],
                pan: 0.15,
                ..HAND_DRUM
            },
            Self::LowTimbale => Recipe {
                body: Body::Skin(Skin {
                    hertz: 275.0,
                    seconds: 0.65,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.8, ..SLAP }],
                pan: 0.23,
                ..HAND_DRUM
            },
            Self::HighAgogo => Recipe {
                body: Body::Tones(HIGH_AGOGO),
                noises: &[Blow {
                    level: 0.2,
                    ..KNOCK
                }],
                pan: -0.2,
                level: -6.0,
                ..BLOCK
            },
            Self::LowAgogo => Recipe {
                body: Body::Tones(LOW_AGOGO),
                noises: &[Blow {
                    level: 0.2,
                    ..KNOCK
                }],
                pan: -0.2,
                level: -5.0,
                ..BLOCK
            },
            Self::Cabasa => Recipe {
                noises: &[Blow {
                    band: [5_000.0, 13_000.0],
                    rise: 0.012,
                    fall: 0.09,
                    level: 1.0,
                    ..NOISE
                }],
                pan: -0.18,
                level: 7.0,
                ..PLAIN
            },
            Self::Maracas => Recipe {
                noises: &[Blow {
                    band: [3_800.0, 11_000.0],
                    rise: 0.005,
                    fall: 0.07,
                    level: 1.0,
                    ..NOISE
                }],
                pan: 0.2,
                level: 6.0,
                ..PLAIN
            },
            Self::ShortWhistle => Recipe {
                noises: &[Blow {
                    fall: 0.5,
                    ..BREATH
                }],
                hold: 0.12,
                ..WHISTLE
            },
            Self::LongWhistle => Recipe {
                noises: &[Blow {
                    fall: 3.0,
                    ..BREATH
                }],
                hold: 0.55,
                ..WHISTLE
            },
            Self::ShortGuiro => Recipe {
                noises: &[Blow {
                    band: [1_700.0, 6_500.0],
                    rise: 0.000_4,
                    fall: 0.03,
                    level: 1.4,
                    strokes: Strokes {
                        count: 8,
                        apart: 0.009,
                        fall: 0.012,
                        together: f64::INFINITY,
                    },
                }],
                ..GUIRO
            },
            Self::LongGuiro => Recipe {
                noises: &[Blow {
                    band: [1_600.0, 6_000.0],
                    rise: 0.000_4,
                    fall: 0.05,
                    level: 1.3,
                    strokes: Strokes {
                        count: 30,
                        apart: 0.013,
                        fall: 0.016,
                        together: f64::INFINITY,
                    },
                }],
                ..GUIRO
            },
            Self::Claves => Recipe {
                body: Body::Tones(CLAVES),
                noises: &[Blow {
                    level: 0.15,
                    ..KNOCK
                }],
                pan: 0.1,
                level: -1.0,
                ..BLOCK
            },
            Self::HighWoodBlock => Recipe {
                body: Body::Tones(HIGH_BLOCK),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.18,
                level: 4.0,
                ..BLOCK
            },
            Self::LowWoodBlock => Recipe {
                body: Body::Tones(LOW_BLOCK),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.18,
                level: 4.0,
                ..BLOCK
            },
            Self::MuteCuica => Recipe {
                drop: Drop {
                    ratio: 1.25,
                    seconds: 0.03,
                    follows: false,
                },
                hold: 0.07,
                ..CUICA
            },
            Self::OpenCuica => Recipe {
                drop: Drop {
                    ratio: 0.72,
                    seconds: 0.09,
                    follows: false,
                },
                hold: 0.26,
                ..CUICA
            },
            Self::MuteTriangle => Recipe {
                body: Body::Tones(MUTE_TRIANGLE),
                noises: &[Blow {
                    level: 0.1,
                    ..KNOCK
                }],
                pan: -0.25,
                level: -4.0,
                choke_group: 5,
                ..BLOCK
            },
            Self::OpenTriangle => Recipe {
                body: Body::Tones(TRIANGLE),
                noises: &[Blow {
                    level: 0.1,
                    ..KNOCK
                }],
                pan: -0.25,
                level: -14.0,
                choke_group: 5,
                ..BLOCK
            },
            Self::BrushTap => Recipe {
                body: Body::Tones(BRUSHED_SKIN),
                noises: const {
                    &[
                        // The wires arrive one after the other. Those of both halves are never at the same
                        // pace, which would be heard as a tone.
                        fan(0.003_7),
                        fan(0.005_3),
                        // The wires below the drum.
                        Blow {
                            band: [600.0, 3_600.0],
                            rise: 0.006,
                            fall: 0.5,
                            level: 0.4,
                            ..NOISE
                        },
                    ]
                },
                level: 1.0,
                ..SNARE
            },
            Self::BrushSweep => Recipe {
                noises: &[SWEEP, SWEEP, SWEPT_SKIN],
                sweep: Some(Sweep {
                    seconds: 0.62,
                    ways: 1.0,
                }),
                level: -10.5,
                ..SNARE
            },
            Self::BrushDoubleSweep => Recipe {
                sweep: Some(Sweep {
                    seconds: 0.62,
                    ways: 2.0,
                }),
                ..Self::BrushSweep.recipe()
            },
        }
    }
}

type Tones = &'static [Single];

/// What noises have that say nothing else. It is silent itself.
const NOISE: Blow = Blow {
    band: [1_000.0; 2],
    rise: 0.0,
    fall: 0.0,
    level: 0.0,
    strokes: Strokes::NONE,
};

/// What most sounds leave as it is.
const PLAIN: Recipe = Recipe {
    body: Body::None,
    noises: &[],
    drop: Drop {
        ratio: 1.0,
        seconds: 1.0,
        follows: false,
    },
    trill: Trill {
        hertz: 0.0,
        depth: 0.0,
    },
    sweep: None,
    hold: f64::INFINITY,
    choke_group: 0,
    pan: 0.0,
    width: 0.0,
    level: 0.0,
};

/// The felt of a beater.
const BEATER: Blow = Blow {
    band: [900.0, 4_500.0],
    rise: 0.000_3,
    fall: 0.018,
    level: 0.45,
    ..NOISE
};
/// The shell and the air in it, which ring on softly below the skin. More makes a drum sound larger and
/// the room around it closer, and too much makes it sound like a box.
const SHELL: Blow = Blow {
    band: [200.0, 2_000.0],
    rise: 0.001,
    fall: 0.5,
    level: 0.12,
    ..NOISE
};
const KICK: Recipe = Recipe {
    noises: &[BEATER, SHELL],
    ..PLAIN
};

/// Wires that lie against the lower skin, which has to move before they do. A longer `rise` moves them
/// away from the stroke, a longer `fall` loosens them, and more `level` makes the snare brighter.
const WIRES: Blow = Blow {
    band: [1_100.0, 7_000.0],
    rise: 0.012,
    fall: 0.3,
    level: 0.7,
    ..NOISE
};
/// The bead of a stick.
const STICK: Blow = Blow {
    band: [900.0, 5_000.0],
    rise: 0.000_1,
    fall: 0.014,
    level: 0.3,
    ..NOISE
};
const SNARE: Recipe = Recipe {
    width: 0.15,
    ..PLAIN
};

/// A brush that falls on the skin, whose wires arrive so many seconds apart. A lower end of the band makes
/// it heavier, and a higher one more like a shaker. More strokes make the tap broader and softer.
const fn fan(apart: f64) -> Blow {
    Blow {
        band: [600.0, 3_600.0],
        rise: 0.001,
        fall: 0.16,
        level: 1.0,
        strokes: Strokes {
            count: 3,
            apart,
            fall: 0.03,
            together: f64::INFINITY,
        },
    }
}
/// A brush that is drawn over the skin, as it is at the highest speed of the hand. So many wires rub at
/// once that no single one is heard.
const SWEEP: Blow = Blow {
    band: [1_000.0, 6_000.0],
    rise: 0.015,
    fall: f64::INFINITY,
    level: 1.0,
    ..NOISE
};
/// What it moves of the skin, which tells a sweep on a drum from a breath.
const SWEPT_SKIN: Blow = Blow {
    band: [250.0, 650.0],
    rise: 0.015,
    fall: f64::INFINITY,
    level: 0.4,
    ..NOISE
};
/// A larger `ratio` of the drop makes it sound struck harder, and with 1 it is a plain tone.
const TOM: Recipe = Recipe {
    noises: &[
        Blow {
            band: [300.0, 3_500.0],
            rise: 0.000_2,
            fall: 0.03,
            level: 0.35,
            ..NOISE
        },
        SHELL,
    ],
    drop: Drop {
        ratio: 1.35,
        seconds: 0.03,
        follows: true,
    },
    width: 0.2,
    level: 3.5,
    ..PLAIN
};

/// A hand or a thin stick.
const SLAP: Blow = Blow {
    band: [700.0, 5_000.0],
    rise: 0.000_2,
    fall: 0.025,
    level: 0.5,
    ..NOISE
};
/// A small drum that is played by hand, or a timbale.
const HAND_DRUM: Recipe = Recipe {
    drop: Drop {
        ratio: 1.12,
        seconds: 0.012,
        follows: true,
    },
    width: 0.15,
    level: 1.0,
    ..PLAIN
};

/// Two cymbals on a stand.
const HI_HAT: Recipe = Recipe {
    choke_group: 1,
    pan: -0.15,
    width: 0.15,
    level: -3.5,
    ..PLAIN
};

/// A thin cymbal that is struck at its edge, from which the others differ. `Plate` says which way to turn
/// each number.
const CYMBAL: Plate = Plate {
    band: [250.0, 9_500.0],
    apart: 7.0,
    seconds: 6.0,
    shorter: 8_000.0,
    bright: 5_000.0,
    slope: 0.2,
    rise: 0.065,
    wash: Wash {
        highs: 0.55,
        middle: 0.5,
        fall: 0.37,
    },
    dome: &[],
    key: 0,
};
const CRASH: Recipe = Recipe {
    width: 0.6,
    level: -3.5,
    ..PLAIN
};

/// The tip of a stick on metal, for both halves. More makes each stroke clearer.
const fn tip(level: f64) -> [Blow; 2] {
    [Blow {
        band: [4_000.0, 16_000.0],
        rise: 0.000_1,
        fall: 0.015,
        level,
        ..NOISE
    }; 2]
}

/// A heavy cymbal, of which the ride bell is the dome.
const RIDE_PLATE: Plate = Plate {
    apart: 10.0,
    seconds: 7.0,
    shorter: 5_000.0,
    bright: 9_000.0,
    slope: -0.2,
    rise: 0.01,
    key: 51,
    wash: Wash {
        highs: 0.8,
        middle: 0.15,
        fall: 0.2,
    },
    ..CYMBAL
};
const RIDE: Recipe = Recipe {
    width: 0.15,
    level: -8.0,
    ..PLAIN
};

/// The knock of two hard things.
const KNOCK: Blow = Blow {
    band: [1_000.0, 8_000.0],
    rise: 0.000_1,
    fall: 0.012,
    level: 0.3,
    ..NOISE
};
/// Something small and hard that rings on a few tones.
const BLOCK: Recipe = Recipe {
    width: 0.1,
    ..PLAIN
};

const BREATH: Blow = Blow {
    band: [1_800.0, 5_000.0],
    rise: 0.005,
    fall: 0.5,
    level: 0.12,
    ..NOISE
};
const WHISTLE: Recipe = Recipe {
    body: Body::Tones(WHISTLE_TONES),
    drop: Drop {
        ratio: 0.94,
        seconds: 0.012,
        follows: false,
    },
    trill: Trill {
        hertz: 38.0,
        depth: 0.35,
    },
    choke_group: 2,
    pan: 0.15,
    width: 0.1,
    level: -12.0,
    ..PLAIN
};
const GUIRO: Recipe = Recipe {
    choke_group: 3,
    pan: -0.2,
    level: -3.0,
    ..PLAIN
};
const CUICA: Recipe = Recipe {
    body: Body::Tones(CUICA_TONES),
    choke_group: 4,
    pan: 0.15,
    width: 0.1,
    level: -8.0,
    ..PLAIN
};

/// The modes of a snare drum, after T. D. Rossing: first those in which both skins move with or against
/// each other, and then two series above them.
const SNARE_SKINS: Tones = &[
    Single {
        hertz: 180.0,
        level: 1.0,
        seconds: 0.2,
    },
    Single {
        hertz: 330.0,
        level: 0.8,
        seconds: 0.16,
    },
    Single {
        hertz: 286.0,
        level: 0.3,
        seconds: 0.12,
    },
    Single {
        hertz: 335.0,
        level: 0.25,
        seconds: 0.12,
    },
    Single {
        hertz: 411.0,
        level: 0.25,
        seconds: 0.1,
    },
    Single {
        hertz: 436.0,
        level: 0.2,
        seconds: 0.1,
    },
    Single {
        hertz: 520.0,
        level: 0.2,
        seconds: 0.09,
    },
    Single {
        hertz: 550.0,
        level: 0.15,
        seconds: 0.09,
    },
    Single {
        hertz: 627.0,
        level: 0.12,
        seconds: 0.08,
    },
];
/// The skins under a brush, which is too light to move the lowest tone much.
const BRUSHED_SKIN: Tones = &[
    Single {
        hertz: 185.0,
        level: 0.4,
        seconds: 0.45,
    },
    Single {
        hertz: 310.0,
        level: 1.0,
        seconds: 0.45,
    },
    Single {
        hertz: 445.0,
        level: 0.6,
        seconds: 0.35,
    },
    Single {
        hertz: 565.0,
        level: 0.35,
        seconds: 0.28,
    },
    Single {
        hertz: 680.0,
        level: 0.25,
        seconds: 0.22,
    },
];
const ELECTRIC_SNARE: Tones = &[
    Single {
        hertz: 205.0,
        level: 1.0,
        seconds: 0.16,
    },
    Single {
        hertz: 370.0,
        level: 0.6,
        seconds: 0.12,
    },
];
/// The rim and the shell under a stick that lies on the skin.
const SIDE_STICK: Tones = &[
    Single {
        hertz: 430.0,
        level: 0.4,
        seconds: 0.05,
    },
    Single {
        hertz: 1_050.0,
        level: 0.8,
        seconds: 0.05,
    },
    Single {
        hertz: 1_720.0,
        level: 1.0,
        seconds: 0.055,
    },
    Single {
        hertz: 2_600.0,
        level: 0.5,
        seconds: 0.04,
    },
    Single {
        hertz: 3_900.0,
        level: 0.3,
        seconds: 0.03,
    },
];
const COWBELL: Tones = &[
    Single {
        hertz: 560.0,
        level: 1.0,
        seconds: 0.45,
    },
    Single {
        hertz: 835.0,
        level: 0.9,
        seconds: 0.4,
    },
    Single {
        hertz: 1_610.0,
        level: 0.4,
        seconds: 0.2,
    },
    Single {
        hertz: 2_420.0,
        level: 0.4,
        seconds: 0.2,
    },
    Single {
        hertz: 3_480.0,
        level: 0.2,
        seconds: 0.15,
    },
    Single {
        hertz: 4_700.0,
        level: 0.2,
        seconds: 0.12,
    },
];
const HIGH_AGOGO: Tones = &[
    Single {
        hertz: 1_175.0,
        level: 1.0,
        seconds: 0.7,
    },
    Single {
        hertz: 2_830.0,
        level: 0.5,
        seconds: 0.4,
    },
    Single {
        hertz: 4_410.0,
        level: 0.3,
        seconds: 0.25,
    },
    Single {
        hertz: 6_900.0,
        level: 0.2,
        seconds: 0.15,
    },
];
const LOW_AGOGO: Tones = &[
    Single {
        hertz: 784.0,
        level: 1.0,
        seconds: 0.8,
    },
    Single {
        hertz: 1_890.0,
        level: 0.5,
        seconds: 0.45,
    },
    Single {
        hertz: 2_950.0,
        level: 0.3,
        seconds: 0.3,
    },
    Single {
        hertz: 4_600.0,
        level: 0.2,
        seconds: 0.18,
    },
];
/// Hard wood, whose overtones are not tuned.
const CLAVES: Tones = &[
    Single {
        hertz: 2_500.0,
        level: 1.0,
        seconds: 0.11,
    },
    Single {
        hertz: 6_890.0,
        level: 0.2,
        seconds: 0.04,
    },
];
const HIGH_BLOCK: Tones = &[
    Single {
        hertz: 1_180.0,
        level: 1.0,
        seconds: 0.09,
    },
    Single {
        hertz: 1_900.0,
        level: 0.4,
        seconds: 0.06,
    },
    Single {
        hertz: 3_250.0,
        level: 0.3,
        seconds: 0.04,
    },
];
const LOW_BLOCK: Tones = &[
    Single {
        hertz: 790.0,
        level: 1.0,
        seconds: 0.11,
    },
    Single {
        hertz: 1_270.0,
        level: 0.4,
        seconds: 0.07,
    },
    Single {
        hertz: 2_180.0,
        level: 0.3,
        seconds: 0.05,
    },
];
/// A bent bar of steel, struck so that no tone stands out.
const TRIANGLE: Tones = &[
    Single {
        hertz: 1_620.0,
        level: 0.25,
        seconds: 3.5,
    },
    Single {
        hertz: 2_410.0,
        level: 0.3,
        seconds: 3.2,
    },
    Single {
        hertz: 3_890.0,
        level: 0.7,
        seconds: 3.0,
    },
    Single {
        hertz: 5_230.0,
        level: 1.0,
        seconds: 2.8,
    },
    Single {
        hertz: 6_740.0,
        level: 0.6,
        seconds: 2.2,
    },
    Single {
        hertz: 8_380.0,
        level: 0.8,
        seconds: 1.8,
    },
    Single {
        hertz: 9_910.0,
        level: 0.4,
        seconds: 1.4,
    },
    Single {
        hertz: 12_600.0,
        level: 0.4,
        seconds: 1.0,
    },
    Single {
        hertz: 15_300.0,
        level: 0.2,
        seconds: 0.7,
    },
];
const MUTE_TRIANGLE: Tones = &[
    Single {
        hertz: 1_620.0,
        level: 0.25,
        seconds: 0.16,
    },
    Single {
        hertz: 2_410.0,
        level: 0.3,
        seconds: 0.15,
    },
    Single {
        hertz: 3_890.0,
        level: 0.7,
        seconds: 0.14,
    },
    Single {
        hertz: 5_230.0,
        level: 1.0,
        seconds: 0.13,
    },
    Single {
        hertz: 6_740.0,
        level: 0.6,
        seconds: 0.11,
    },
    Single {
        hertz: 8_380.0,
        level: 0.8,
        seconds: 0.09,
    },
    Single {
        hertz: 9_910.0,
        level: 0.4,
        seconds: 0.08,
    },
    Single {
        hertz: 12_600.0,
        level: 0.4,
        seconds: 0.06,
    },
];
/// A plate that holds the sound of teeth that rattle.
const VIBRASLAP: Tones = &[
    Single {
        hertz: 2_350.0,
        level: 1.0,
        seconds: 0.5,
    },
    Single {
        hertz: 3_120.0,
        level: 0.6,
        seconds: 0.35,
    },
];
/// It does not fall by itself while somebody blows.
const WHISTLE_TONES: Tones = &[
    Single {
        hertz: 2_310.0,
        level: 1.0,
        seconds: 30.0,
    },
    Single {
        hertz: 4_620.0,
        level: 0.12,
        seconds: 30.0,
    },
];
const CUICA_TONES: Tones = &[
    Single {
        hertz: 520.0,
        level: 1.0,
        seconds: 2.0,
    },
    Single {
        hertz: 1_040.0,
        level: 0.5,
        seconds: 1.5,
    },
    Single {
        hertz: 1_560.0,
        level: 0.35,
        seconds: 1.0,
    },
    Single {
        hertz: 2_080.0,
        level: 0.15,
        seconds: 0.7,
    },
    Single {
        hertz: 2_600.0,
        level: 0.1,
        seconds: 0.5,
    },
];
const RIDE_DOME: Tones = &[
    Single {
        hertz: 690.0,
        level: 4.8,
        seconds: 5.2,
    },
    Single {
        hertz: 1_130.0,
        level: 7.2,
        seconds: 5.6,
    },
    Single {
        hertz: 1_810.0,
        level: 15.0,
        seconds: 5.2,
    },
    Single {
        hertz: 2_670.0,
        level: 16.8,
        seconds: 4.8,
    },
    Single {
        hertz: 3_620.0,
        level: 13.2,
        seconds: 4.0,
    },
    Single {
        hertz: 4_870.0,
        level: 12.0,
        seconds: 3.2,
    },
    Single {
        hertz: 6_300.0,
        level: 8.4,
        seconds: 2.4,
    },
    Single {
        hertz: 8_100.0,
        level: 6.6,
        seconds: 1.6,
    },
];
/// Pairs of small discs.
const JINGLES: Plate = Plate {
    band: [4_800.0, 14_500.0],
    apart: 300.0,
    seconds: 0.35,
    shorter: 14_000.0,
    bright: 20_000.0,
    slope: 0.2,
    rise: 0.0,
    wash: Wash::NONE,
    dome: &[],
    key: 54,
};

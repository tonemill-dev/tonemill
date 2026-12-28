//! The sounds of the kit, as numbers. To tune them, nothing else has to be read.

use tonemill_core::parameter::Choice;

use super::recipe::{Body, Drop, Plate, Recipe, Skin, Trill};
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
        /// What a place of the kit sounds like, in the order of General MIDI.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Sound {
            $(#[doc = $text] $sound,)*
        }

        impl Choice for Sound {
            const ALL: &'static [Self] = &[$(Self::$sound,)*];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$sound => $name,)*
                }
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
}

impl Sound {
    /// How it is made.
    #[expect(clippy::too_many_lines, reason = "a table")]
    pub(super) const fn recipe(self) -> Recipe {
        match self {
            Self::AcousticBassDrum => Recipe {
                body: Body::Skin(Skin {
                    hertz: 49.0,
                    seconds: 0.75,
                    others: 0.3,
                }),
                drop: Drop {
                    ratio: 1.9,
                    seconds: 0.018,
                },
                level: 4.0,
                ..KICK
            },
            Self::BassDrum => Recipe {
                body: Body::Skin(Skin {
                    hertz: 54.0,
                    seconds: 0.42,
                    others: 0.3,
                }),
                noises: &[
                    BEATER,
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
                },
                level: 3.5,
                ..KICK
            },
            Self::SideStick => Recipe {
                body: Body::Tones(SIDE_STICK),
                noises: &[Blow {
                    level: 0.6,
                    ..KNOCK
                }],
                pan: 0.0,
                level: 3.0,
                ..BLOCK
            },
            Self::AcousticSnare => Recipe {
                body: Body::Tones(SNARE_SKINS),
                noises: &[WIRES, STICK],
                drop: Drop {
                    ratio: 1.12,
                    seconds: 0.012,
                },
                level: 3.5,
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
                level: 1.0,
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
                },
                level: 2.0,
                ..SNARE
            },
            Self::LowFloorTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 73.0,
                    seconds: 0.83,
                    others: 0.45,
                }),
                pan: 0.5,
                ..TOM
            },
            Self::ClosedHiHat => Recipe {
                body: Body::Plate(Plate {
                    seconds: [0.09, 0.06],
                    ..HATS
                }),
                noises: &[Blow {
                    band: [7_000.0, 16_000.0],
                    rise: 0.000_1,
                    fall: 0.045,
                    level: 0.6,
                    ..NOISE
                }],
                level: -2.0,
                ..HI_HAT
            },
            Self::HighFloorTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 87.0,
                    seconds: 0.75,
                    others: 0.45,
                }),
                pan: 0.4,
                ..TOM
            },
            Self::PedalHiHat => Recipe {
                body: Body::Plate(Plate {
                    seconds: [0.07, 0.045],
                    ..HATS
                }),
                noises: &[
                    Blow {
                        band: [5_000.0, 14_000.0],
                        rise: 0.002,
                        fall: 0.05,
                        level: 0.4,
                        ..NOISE
                    },
                    Blow {
                        band: [400.0, 2_500.0],
                        rise: 0.001,
                        fall: 0.03,
                        level: 0.4,
                        ..NOISE
                    },
                ],
                level: -4.5,
                ..HI_HAT
            },
            Self::LowTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 104.0,
                    seconds: 0.67,
                    others: 0.45,
                }),
                pan: 0.2,
                ..TOM
            },
            Self::OpenHiHat => Recipe {
                body: Body::Plate(Plate {
                    seconds: [1.1, 0.8],
                    ..HATS
                }),
                noises: &[
                    Blow {
                        band: [6_000.0, 16_000.0],
                        rise: 0.000_3,
                        fall: 0.75,
                        level: 0.45,
                        ..NOISE
                    },
                    Blow {
                        band: [6_000.0, 16_000.0],
                        rise: 0.000_3,
                        fall: 0.75,
                        level: 0.45,
                        ..NOISE
                    },
                ],
                level: -7.0,
                ..HI_HAT
            },
            Self::LowMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 124.0,
                    seconds: 0.60,
                    others: 0.45,
                }),
                pan: 0.05,
                ..TOM
            },
            Self::HighMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 147.0,
                    seconds: 0.53,
                    others: 0.45,
                }),
                pan: -0.15,
                ..TOM
            },
            Self::CrashCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [310.0, 11_500.0],
                    seconds: [3.5, 2.6],
                    rise: 0.03,
                    key: 49,
                    ..CYMBAL
                }),
                noises: &[Blow { fall: 2.2, ..WASH }, Blow { fall: 2.2, ..WASH }],
                pan: -0.45,
                ..CRASH
            },
            Self::HighTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 175.0,
                    seconds: 0.47,
                    others: 0.45,
                }),
                pan: -0.3,
                ..TOM
            },
            Self::RideCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [420.0, 11_000.0],
                    seconds: [4.5, 1.6],
                    rise: 0.01,
                    key: 51,
                    ..CYMBAL
                }),
                noises: &[Blow { level: 0.9, ..PING }, RIDE_WASH],
                pan: 0.45,
                ..RIDE
            },
            Self::ChineseCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [240.0, 8_500.0],
                    seconds: [1.7, 1.3],
                    rise: 0.015,
                    key: 52,
                    ..CYMBAL
                }),
                noises: &[Blow { fall: 1.0, ..WASH }, Blow { fall: 1.0, ..WASH }],
                pan: 0.55,
                ..CRASH
            },
            Self::RideBell => Recipe {
                body: Body::Tones(RIDE_DOME),
                noises: &[
                    Blow {
                        band: [3_000.0, 12_000.0],
                        rise: 0.000_1,
                        fall: 0.025,
                        level: 0.4,
                        ..NOISE
                    },
                    Blow {
                        band: [5_000.0, 13_000.0],
                        rise: 0.02,
                        fall: 1.0,
                        level: 0.1,
                        ..NOISE
                    },
                ],
                pan: 0.45,
                level: -6.0,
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
                pan: 0.2,
                width: 0.15,
                level: -6.0,
                ..PLAIN
            },
            Self::SplashCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [620.0, 13_000.0],
                    seconds: [1.0, 0.8],
                    rise: 0.008,
                    key: 55,
                    ..CYMBAL
                }),
                noises: &[Blow { fall: 0.7, ..WASH }, Blow { fall: 0.7, ..WASH }],
                pan: -0.2,
                ..CRASH
            },
            Self::Cowbell => Recipe {
                body: Body::Tones(COWBELL),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.25,
                level: -2.0,
                ..BLOCK
            },
            Self::SecondCrashCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [250.0, 10_500.0],
                    seconds: [4.2, 3.0],
                    rise: 0.04,
                    key: 57,
                    ..CYMBAL
                }),
                noises: &[Blow { fall: 2.6, ..WASH }, Blow { fall: 2.6, ..WASH }],
                pan: 0.4,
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
                pan: -0.3,
                level: -5.5,
                ..PLAIN
            },
            Self::SecondRideCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [510.0, 12_500.0],
                    seconds: [3.6, 1.5],
                    rise: 0.008,
                    key: 59,
                    ..CYMBAL
                }),
                noises: &[Blow { level: 0.7, ..PING }, RIDE_WASH],
                pan: 0.35,
                ..RIDE
            },
            Self::HighBongo => Recipe {
                body: Body::Skin(Skin {
                    hertz: 415.0,
                    seconds: 0.22,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.6, ..SLAP }],
                pan: -0.25,
                ..HAND_DRUM
            },
            Self::LowBongo => Recipe {
                body: Body::Skin(Skin {
                    hertz: 305.0,
                    seconds: 0.28,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.5, ..SLAP }],
                pan: -0.1,
                ..HAND_DRUM
            },
            Self::MuteHighConga => Recipe {
                body: Body::Skin(Skin {
                    hertz: 245.0,
                    seconds: 0.09,
                    others: 0.5,
                }),
                noises: &[Blow { level: 1.1, ..SLAP }],
                pan: 0.25,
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
                pan: 0.25,
                ..HAND_DRUM
            },
            Self::LowConga => Recipe {
                body: Body::Skin(Skin {
                    hertz: 172.0,
                    seconds: 0.6,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.3, ..SLAP }],
                pan: 0.1,
                ..HAND_DRUM
            },
            Self::HighTimbale => Recipe {
                body: Body::Skin(Skin {
                    hertz: 390.0,
                    seconds: 0.55,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.9, ..SLAP }],
                pan: 0.3,
                ..HAND_DRUM
            },
            Self::LowTimbale => Recipe {
                body: Body::Skin(Skin {
                    hertz: 275.0,
                    seconds: 0.65,
                    others: 0.5,
                }),
                noises: &[Blow { level: 0.8, ..SLAP }],
                pan: 0.45,
                ..HAND_DRUM
            },
            Self::HighAgogo => Recipe {
                body: Body::Tones(HIGH_AGOGO),
                noises: &[Blow {
                    level: 0.2,
                    ..KNOCK
                }],
                pan: -0.4,
                level: -6.0,
                ..BLOCK
            },
            Self::LowAgogo => Recipe {
                body: Body::Tones(LOW_AGOGO),
                noises: &[Blow {
                    level: 0.2,
                    ..KNOCK
                }],
                pan: -0.4,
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
                pan: -0.35,
                level: 4.0,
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
                pan: 0.4,
                level: 3.0,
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
                pan: 0.2,
                level: -1.0,
                ..BLOCK
            },
            Self::HighWoodBlock => Recipe {
                body: Body::Tones(HIGH_BLOCK),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.35,
                level: 2.0,
                ..BLOCK
            },
            Self::LowWoodBlock => Recipe {
                body: Body::Tones(LOW_BLOCK),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.35,
                level: 2.0,
                ..BLOCK
            },
            Self::MuteCuica => Recipe {
                drop: Drop {
                    ratio: 1.25,
                    seconds: 0.03,
                },
                hold: 0.07,
                ..CUICA
            },
            Self::OpenCuica => Recipe {
                drop: Drop {
                    ratio: 0.72,
                    seconds: 0.09,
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
                pan: -0.5,
                level: -7.0,
                choke_group: 5,
                ..BLOCK
            },
            Self::OpenTriangle => Recipe {
                body: Body::Tones(TRIANGLE),
                noises: &[Blow {
                    level: 0.1,
                    ..KNOCK
                }],
                pan: -0.5,
                level: -14.0,
                choke_group: 5,
                ..BLOCK
            },
        }
    }
}

/// The pitch of each partial in hertz, its level, and the seconds in which it falls by 60 dB.
type Tones = &'static [(f64, f64, f64)];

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
    },
    trill: Trill {
        hertz: 0.0,
        depth: 0.0,
    },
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
const KICK: Recipe = Recipe {
    noises: &[BEATER],
    ..PLAIN
};

/// Wires that lie against the lower skin.
const WIRES: Blow = Blow {
    band: [1_100.0, 9_500.0],
    rise: 0.001_2,
    fall: 0.24,
    level: 1.2,
    ..NOISE
};
/// The bead of a stick.
const STICK: Blow = Blow {
    band: [2_500.0, 12_000.0],
    rise: 0.000_1,
    fall: 0.02,
    level: 0.5,
    ..NOISE
};
const SNARE: Recipe = Recipe {
    width: 0.15,
    ..PLAIN
};

const TOM: Recipe = Recipe {
    noises: &[Blow {
        band: [300.0, 3_500.0],
        rise: 0.000_2,
        fall: 0.03,
        level: 0.35,
        ..NOISE
    }],
    drop: Drop {
        ratio: 1.35,
        seconds: 0.03,
    },
    width: 0.2,
    level: 2.0,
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
    },
    width: 0.15,
    level: 1.0,
    ..PLAIN
};

/// Two plates that meet. All hi-hats are the same two.
const HATS: Plate = Plate {
    band: [2_600.0, 15_000.0],
    count: 48,
    seconds: [1.1, 0.8],
    rise: 0.0,
    key: 42,
};
const HI_HAT: Recipe = Recipe {
    choke_group: 1,
    pan: -0.3,
    width: 0.15,
    ..PLAIN
};

const CYMBAL: Plate = Plate {
    band: [310.0, 11_500.0],
    count: 64,
    seconds: [3.5, 2.6],
    rise: 0.03,
    key: 49,
};
/// What rings between the partials of a cymbal.
const WASH: Blow = Blow {
    band: [3_500.0, 15_000.0],
    rise: 0.012,
    fall: 2.2,
    level: 0.55,
    ..NOISE
};
const CRASH: Recipe = Recipe {
    width: 0.6,
    level: -1.5,
    ..PLAIN
};

/// The tip of a stick on a cymbal.
const PING: Blow = Blow {
    band: [3_000.0, 12_000.0],
    rise: 0.000_2,
    fall: 0.03,
    level: 0.9,
    ..NOISE
};
const RIDE_WASH: Blow = Blow {
    band: [4_000.0, 13_000.0],
    rise: 0.02,
    fall: 1.1,
    level: 0.12,
    ..NOISE
};
const RIDE: Recipe = Recipe {
    width: 0.15,
    level: -5.0,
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
    },
    trill: Trill {
        hertz: 38.0,
        depth: 0.35,
    },
    choke_group: 2,
    pan: 0.3,
    width: 0.1,
    level: -12.0,
    ..PLAIN
};
const GUIRO: Recipe = Recipe {
    choke_group: 3,
    pan: -0.4,
    level: -3.0,
    ..PLAIN
};
const CUICA: Recipe = Recipe {
    body: Body::Tones(CUICA_TONES),
    choke_group: 4,
    pan: 0.3,
    width: 0.1,
    level: -8.0,
    ..PLAIN
};

/// The modes of a snare drum, about as T. D. Rossing has measured them: those in which both skins move with or against each other, at 180 and
/// 330 Hz, and two series above them.
const SNARE_SKINS: Tones = &[
    (180.0, 1.0, 0.2),
    (330.0, 0.8, 0.16),
    (286.0, 0.3, 0.12),
    (335.0, 0.25, 0.12),
    (411.0, 0.25, 0.1),
    (436.0, 0.2, 0.1),
    (520.0, 0.2, 0.09),
    (550.0, 0.15, 0.09),
    (627.0, 0.12, 0.08),
];
const ELECTRIC_SNARE: Tones = &[(205.0, 1.0, 0.16), (370.0, 0.6, 0.12)];
/// The rim and the shell under a stick that lies on the skin.
const SIDE_STICK: Tones = &[
    (430.0, 0.4, 0.05),
    (1_050.0, 0.8, 0.05),
    (1_720.0, 1.0, 0.055),
    (2_600.0, 0.5, 0.04),
    (3_900.0, 0.3, 0.03),
];
const COWBELL: Tones = &[
    (560.0, 1.0, 0.45),
    (835.0, 0.9, 0.4),
    (1_610.0, 0.4, 0.2),
    (2_420.0, 0.4, 0.2),
    (3_480.0, 0.2, 0.15),
    (4_700.0, 0.2, 0.12),
];
const HIGH_AGOGO: Tones = &[
    (1_175.0, 1.0, 0.7),
    (2_830.0, 0.5, 0.4),
    (4_410.0, 0.3, 0.25),
    (6_900.0, 0.2, 0.15),
];
const LOW_AGOGO: Tones = &[
    (784.0, 1.0, 0.8),
    (1_890.0, 0.5, 0.45),
    (2_950.0, 0.3, 0.3),
    (4_600.0, 0.2, 0.18),
];
/// Hard wood, whose overtones are not tuned.
const CLAVES: Tones = &[(2_500.0, 1.0, 0.11), (6_890.0, 0.2, 0.04)];
const HIGH_BLOCK: Tones = &[
    (1_180.0, 1.0, 0.09),
    (1_900.0, 0.4, 0.06),
    (3_250.0, 0.3, 0.04),
];
const LOW_BLOCK: Tones = &[
    (790.0, 1.0, 0.11),
    (1_270.0, 0.4, 0.07),
    (2_180.0, 0.3, 0.05),
];
/// A bent bar of steel, struck so that no tone stands out.
const TRIANGLE: Tones = &[
    (1_620.0, 0.25, 3.5),
    (2_410.0, 0.3, 3.2),
    (3_890.0, 0.7, 3.0),
    (5_230.0, 1.0, 2.8),
    (6_740.0, 0.6, 2.2),
    (8_380.0, 0.8, 1.8),
    (9_910.0, 0.4, 1.4),
    (12_600.0, 0.4, 1.0),
    (15_300.0, 0.2, 0.7),
];
const MUTE_TRIANGLE: Tones = &[
    (1_620.0, 0.25, 0.16),
    (2_410.0, 0.3, 0.15),
    (3_890.0, 0.7, 0.14),
    (5_230.0, 1.0, 0.13),
    (6_740.0, 0.6, 0.11),
    (8_380.0, 0.8, 0.09),
    (9_910.0, 0.4, 0.08),
    (12_600.0, 0.4, 0.06),
];
/// A plate that holds the sound of teeth that rattle.
const VIBRASLAP: Tones = &[(2_350.0, 1.0, 0.5), (3_120.0, 0.6, 0.35)];
/// It does not fall by itself while somebody blows.
const WHISTLE_TONES: Tones = &[(2_310.0, 1.0, 30.0), (4_620.0, 0.12, 30.0)];
const CUICA_TONES: Tones = &[
    (520.0, 1.0, 2.0),
    (1_040.0, 0.5, 1.5),
    (1_560.0, 0.35, 1.0),
    (2_080.0, 0.15, 0.7),
    (2_600.0, 0.1, 0.5),
];
const RIDE_DOME: Tones = &[
    (690.0, 0.5, 2.6),
    (1_130.0, 0.6, 2.8),
    (1_810.0, 0.9, 2.6),
    (2_670.0, 1.0, 2.4),
    (3_620.0, 0.8, 2.0),
    (4_870.0, 0.7, 1.6),
    (6_300.0, 0.5, 1.2),
    (8_100.0, 0.4, 0.8),
];
/// Pairs of small discs.
const JINGLES: Plate = Plate {
    band: [4_800.0, 14_500.0],
    count: 32,
    seconds: [0.35, 0.18],
    rise: 0.0,
    key: 54,
};

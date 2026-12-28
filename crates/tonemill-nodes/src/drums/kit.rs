//! The sounds of the kit, as numbers. To tune them, nothing else has to be read.
//!
//! "Measured" means from recordings of the drums and cymbals of one jazz kit through microphones above
//! it, Virtuosity Drums (<https://github.com/sfzinstruments/virtuosity_drums>), which are in the public
//! domain under CC0. Only levels and times in bands were read from them. Where a name of someone else
//! stands beside a table, the pitches are from there. All other numbers are chosen, and so are the
//! level and the place of each sound: a kit of our own, about as loud from drum to drum.

use tonemill_core::parameter::Choice;

use super::recipe::{Body, Drop, Plate, Recipe, Single, Skin, Trill};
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
                pan: 0.5,
                ..TOM
            },
            Self::ClosedHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [350.0, 9_000.0],
                    seconds: [0.24, 0.2],
                    rise: 0.0,
                    key: 42,
                    ..CYMBAL
                }),
                noises: const { &sizzle(0.2) },
                ..HI_HAT
            },
            Self::HighFloorTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 87.0,
                    seconds: 1.1,
                    others: 0.9,
                }),
                pan: 0.4,
                ..TOM
            },
            Self::PedalHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [200.0, 6_000.0],
                    seconds: [0.3, 0.25],
                    rise: 0.0,
                    key: 42,
                    ..CYMBAL
                }),
                noises: &[
                    Blow {
                        band: [300.0, 2_500.0],
                        rise: 0.02,
                        fall: 0.3,
                        level: 2.5,
                        ..NOISE
                    },
                    Blow {
                        band: [300.0, 2_500.0],
                        rise: 0.02,
                        fall: 0.3,
                        level: 2.5,
                        ..NOISE
                    },
                    Blow {
                        band: [2_500.0, 14_000.0],
                        rise: 0.025,
                        fall: 0.3,
                        level: 4.5,
                        ..NOISE
                    },
                    Blow {
                        band: [2_500.0, 14_000.0],
                        rise: 0.025,
                        fall: 0.3,
                        level: 4.5,
                        ..NOISE
                    },
                ],
                level: -15.0,
                ..HI_HAT
            },
            Self::LowTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 104.0,
                    seconds: 1.0,
                    others: 0.9,
                }),
                pan: 0.2,
                ..TOM
            },
            Self::OpenHiHat => Recipe {
                body: Body::Plate(Plate {
                    band: [350.0, 9_000.0],
                    seconds: [4.0, 2.5],
                    rise: 0.0,
                    key: 42,
                    ..CYMBAL
                }),
                noises: const { &sizzle(2.2) },
                level: -16.0,
                ..HI_HAT
            },
            Self::LowMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 124.0,
                    seconds: 0.9,
                    others: 0.9,
                }),
                pan: 0.05,
                ..TOM
            },
            Self::HighMidTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 147.0,
                    seconds: 0.8,
                    others: 0.9,
                }),
                pan: -0.15,
                ..TOM
            },
            Self::CrashCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [300.0, 6_500.0],
                    seconds: [6.0, 4.5],
                    rise: 0.06,
                    key: 49,
                    ..CYMBAL
                }),
                noises: const { &wash(1.0, 1.0) },
                pan: -0.45,
                ..CRASH
            },
            Self::HighTom => Recipe {
                body: Body::Skin(Skin {
                    hertz: 175.0,
                    seconds: 0.7,
                    others: 0.9,
                }),
                pan: -0.3,
                ..TOM
            },
            Self::RideCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [300.0, 6_000.0],
                    seconds: [6.0, 4.0],
                    rise: 0.0,
                    key: 51,
                    ..CYMBAL
                }),
                noises: const { &ping(1.0, 1.0) },
                pan: 0.45,
                ..RIDE
            },
            Self::ChineseCymbal => Recipe {
                body: Body::Plate(Plate {
                    band: [240.0, 5_000.0],
                    seconds: [2.6, 2.0],
                    rise: 0.03,
                    key: 52,
                    ..CYMBAL
                }),
                noises: const { &wash(0.8, 0.4) },
                pan: 0.55,
                ..CRASH
            },
            Self::RideBell => Recipe {
                body: Body::Tones(RIDE_DOME),
                noises: const { &ping(1.0, 1.0) },
                pan: 0.45,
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
                    band: [600.0, 9_000.0],
                    seconds: [1.8, 1.3],
                    rise: 0.02,
                    key: 55,
                    ..CYMBAL
                }),
                noises: const { &wash(1.4, 0.28) },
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
                    band: [250.0, 5_500.0],
                    seconds: [7.0, 5.0],
                    rise: 0.07,
                    key: 57,
                    ..CYMBAL
                }),
                noises: const { &wash(0.85, 1.15) },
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
                    band: [370.0, 7_000.0],
                    seconds: [5.0, 3.5],
                    rise: 0.0,
                    key: 59,
                    ..CYMBAL
                }),
                noises: const { &ping(1.15, 0.85) },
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
                pan: 0.4,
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
                level: 4.0,
                ..BLOCK
            },
            Self::LowWoodBlock => Recipe {
                body: Body::Tones(LOW_BLOCK),
                noises: &[Blow {
                    level: 0.3,
                    ..KNOCK
                }],
                pan: 0.35,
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
                pan: -0.5,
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
                pan: -0.5,
                level: -14.0,
                choke_group: 5,
                ..BLOCK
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
/// The shell and the air in it. Measured: after a strike, 400 to 2,500 Hz ring on for about half a
/// second, 20 to 30 dB below the skin.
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

/// Wires that lie against the lower skin, which has to move before they do. Measured: they are loudest
/// 15 to 60 ms after the strike. They are closer to the skins here than the 20 dB below them that this
/// snare has, as it was recorded from above and is a dark one.
const WIRES: Blow = Blow {
    band: [1_100.0, 7_000.0],
    rise: 0.012,
    fall: 0.3,
    level: 0.9,
    ..NOISE
};
/// The bead of a stick.
const STICK: Blow = Blow {
    band: [900.0, 5_000.0],
    rise: 0.000_1,
    fall: 0.014,
    level: 0.5,
    ..NOISE
};
const SNARE: Recipe = Recipe {
    width: 0.15,
    ..PLAIN
};

/// The skin rings about as long as measured on the two toms of the kit, and its pitch falls as chosen.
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
    pan: -0.3,
    width: 0.15,
    level: -11.0,
    ..PLAIN
};

/// The partials of cymbals that are heard one by one. Those above lie so close that they are noise.
const CYMBAL: Plate = Plate {
    band: [300.0, 6_500.0],
    count: 64,
    seconds: [6.0, 4.5],
    rise: 0.0,
    key: 0,
};
/// What rings between the partials of a cymbal that is struck hard, for each of its halves. The energy
/// goes from the low ones to the high ones.
///
/// Measured on a crash: up to 2.5 kHz it is loudest within 30 ms, and from 2.5 to 9 kHz after 0.1 to
/// 0.25 s. It loses about 10 dB in the first second. This one is brighter above 9 kHz.
const fn wash(pitch: f64, seconds: f64) -> [Blow; 6] {
    let low = Blow {
        band: [300.0 * pitch, 3_000.0 * pitch],
        rise: 0.003,
        fall: 5.0 * seconds,
        level: 1.4,
        ..NOISE
    };
    let middle = Blow {
        band: [2_200.0 * pitch, 6_000.0 * pitch],
        rise: 0.05,
        fall: 5.0 * seconds,
        level: 1.7,
        ..NOISE
    };
    let high = Blow {
        band: [5_000.0 * pitch, 9_500.0 * pitch],
        rise: 0.03,
        fall: 3.0 * seconds,
        level: 0.7,
        ..NOISE
    };
    [low, low, middle, middle, high, high]
}
const CRASH: Recipe = Recipe {
    width: 0.6,
    level: -10.5,
    ..PLAIN
};

/// The click of the tip of a stick, and what rings between the partials after it.
///
/// Measured on two rides: the click lasts 5 ms and is above all higher than 5 kHz. What follows is more
/// than 10 dB weaker, and has the same strength in each octave. Up to 5 kHz it rings for more than 5 s,
/// and above that for about 2.
const fn ping(pitch: f64, seconds: f64) -> [Blow; 6] {
    let click = Blow {
        band: [4_000.0, 16_000.0],
        rise: 0.000_1,
        fall: 0.015,
        level: 9.0,
        ..NOISE
    };
    let low = Blow {
        band: [400.0 * pitch, 4_500.0 * pitch],
        rise: 0.001,
        fall: 5.5 * seconds,
        level: 1.5,
        ..NOISE
    };
    let high = Blow {
        band: [4_500.0 * pitch, 15_000.0],
        rise: 0.001,
        fall: 2.2 * seconds,
        level: 2.0,
        ..NOISE
    };
    [click, click, low, low, high, high]
}
/// Two cymbals under a stick, the lower of which shakes against the upper one.
///
/// Measured: closed, all bands from 400 Hz up fall by 60 dB in 0.2 to 0.4 s. Open, those above 9 kHz
/// ring for 2 to 3 s and the lower ones longer. There is about as much below 2.5 kHz as in each octave
/// above, of which this one has somewhat less.
const fn sizzle(seconds: f64) -> [Blow; 6] {
    let click = Blow {
        band: [6_000.0, 16_000.0],
        rise: 0.000_1,
        fall: 0.012,
        level: 5.0,
        ..NOISE
    };
    let low = Blow {
        band: [350.0, 3_500.0],
        rise: 0.000_3,
        fall: 1.4 * seconds,
        level: 1.8,
        ..NOISE
    };
    let high = Blow {
        band: [3_500.0, 16_000.0],
        rise: 0.000_3,
        fall: seconds,
        level: 3.5,
        ..NOISE
    };
    [click, click, low, low, high, high]
}
const RIDE: Recipe = Recipe {
    width: 0.15,
    level: -15.0,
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

/// The modes of a snare drum, about as T. D. Rossing has measured them: those in which both skins move
/// with or against each other, at 180 and 330 Hz, and two series above them.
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
        level: 0.5,
        seconds: 2.6,
    },
    Single {
        hertz: 1_130.0,
        level: 0.6,
        seconds: 2.8,
    },
    Single {
        hertz: 1_810.0,
        level: 0.9,
        seconds: 2.6,
    },
    Single {
        hertz: 2_670.0,
        level: 1.0,
        seconds: 2.4,
    },
    Single {
        hertz: 3_620.0,
        level: 0.8,
        seconds: 2.0,
    },
    Single {
        hertz: 4_870.0,
        level: 0.7,
        seconds: 1.6,
    },
    Single {
        hertz: 6_300.0,
        level: 0.5,
        seconds: 1.2,
    },
    Single {
        hertz: 8_100.0,
        level: 0.4,
        seconds: 0.8,
    },
];
/// Pairs of small discs.
const JINGLES: Plate = Plate {
    band: [4_800.0, 14_500.0],
    count: 32,
    seconds: [0.35, 0.18],
    rise: 0.0,
    key: 54,
};

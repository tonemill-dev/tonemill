//! A drum kit: a sound for each pitch.

use std::f64::consts::TAU;

use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{ControlStep, Layout, Note, NoteAction, NoteEvent, Sample, SampleRate, math};

use crate::basic::pan::Law;
pub use crate::common::{NOTES, OUT};
use crate::common::{activity, key_of, line};
use crate::strike::{
    Blow, Burst, Fades, Strokes, TIMES, audible, heard, phase, pressed, seconds, tilted,
};
use crate::tools::{
    Envelope, GivingWay, Memory, Partial, Partials, Playing, Tail, Tone, Voice, VoiceAction,
    Voices, number, scatter,
};

/// The name of the type.
pub const NAME: &str = "drums";
/// The setting for how many strikes ring at once, from 1 to 64. It begins at 24.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for how many places the kit has, from 1 to 47, each with a sound and a pitch. It
/// begins at 47.
pub const PLACES: Key<u32> = Key::new("places");
/// The setting for the MIDI pitch that plays each place, from 0 to 127. They begin at 35 and go up to
/// 81, as in General MIDI. If several have the same, the first one plays.
pub const PITCH: Key<u32> = Key::new("pitch");
/// The setting for the sound of each place. They begin in the order of General MIDI.
pub const SOUND: Key<Sound> = Key::new("sound");
/// The parameter for the tuning of each place, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how long each place rings, from 0.1 to 4 times as long as its sound does by
/// itself. It begins at 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for the tone of each place, from -1 for dark to 1 for bright. It begins at 0.
pub const TONE: Key<Plain> = Key::new("tone");
/// The parameter for the noise in the sound of each place, from silence to 12 dB. It begins at 0.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for the level of each place, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");
/// The parameter for where each place is, from -1 at the left to 1 at the right. It begins where the
/// sound usually is, as heard by the drummer.
pub const PAN: Key<Plain> = Key::new("pan");
/// The parameter for the choke group of each place, from 1 to 16, or 0 for none. It begins with that
/// of its sound: the hi-hats, whistles, guiros, cuicas and triangles have one each.
pub const CHOKE_GROUP: Key<u32> = Key::new("choke group");
/// The parameter for how much each strike differs by chance, from 0 to 1. It begins at 0.5.
pub const VARIATION: Key<Ratio> = Key::new("variation");
/// The parameter for how much velocity changes level and tone, from 0 to 1. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much pressure chokes a sound, from 0 to 1. It begins at 1.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre moves the tone, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");

/// The most partials of a sound, where each that builds up counts twice.
const MOST: usize = 128;
/// The mean level of the partials of a sound at full velocity, before that of its own.
const LOUD: f64 = 0.11;
/// The kit of General MIDI, with the MIDI pitch and the sound of each place. It stays as it is when
/// there are more sounds.
const STANDARD_KIT: [(u32, Sound); PLACE_COUNT] = [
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
const PLACE_COUNT: usize = 47;

macro_rules! sounds {
    ($($sound:ident, $name:literal, $text:literal, $recipe:expr;)*) => {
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

        impl Sound {
            /// How it is made.
            const fn recipe(self) -> Recipe {
                match self {
                    $(Self::$sound => $recipe,)*
                }
            }
        }
    };
}

/// How a sound is made. The modes of a snare drum are measured, and so is that the highs of a cymbal
/// build up within tens of milliseconds. The ratios of a skin and the even spread of the modes of a
/// plate are those of theory. The other numbers are chosen for this kit.
///
/// It is something that rings, up to two noises, and what moves them.
#[derive(Debug, Clone, Copy)]
struct Recipe {
    body: Body,
    noises: [Blow; 2],
    /// Its pitch at the strike as a multiple of that at which it stays, and the time in seconds in
    /// which 63% of the way there are gone: the skin is stretched by the blow.
    drop: (f64, f64),
    /// How often in a second it trills, and how deep.
    trill: (f64, f64),
    /// The seconds after which it stops, for what is blown or rubbed.
    hold: f64,
    choke_group: u32,
    pan: f64,
    /// How far its two halves lie to the left and to the right of that. Every other partial and one
    /// of the noises belong to each half.
    width: f64,
    /// In decibels.
    level: f64,
}

/// What rings.
#[derive(Debug, Clone, Copy)]
enum Body {
    /// Nothing but noise.
    None,
    /// The frequency in hertz of each partial, its level, and the seconds in which it falls by 60 dB.
    Partials(&'static [(f64, f64, f64)]),
    /// A round skin with its lowest frequency, the seconds in which that falls by 60 dB, and the level
    /// of the others.
    Skin(f64, f64, f64),
    /// A plate of metal.
    Plate(Plate),
}

/// A plate of metal, with so many partials that none is heard alone.
#[derive(Debug, Clone, Copy)]
struct Plate {
    /// From where to where they lie, in hertz.
    band: [f64; 2],
    count: u8,
    /// The seconds in which the lowest and the highest one fall by 60 dB.
    seconds: [f64; 2],
    /// The time in seconds in which 63% of the highest one have built up. The energy of a blow goes
    /// from the low ones to the high ones.
    rise: f64,
    /// Tells it from other plates.
    key: u64,
}

/// No noise.
const NONE: Blow = Blow {
    band: [1_000.0; 2],
    rise: 0.0,
    fall: 0.0,
    level: 0.0,
    strokes: Strokes::NONE,
};

/// What most sounds leave as it is.
const PLAIN: Recipe = Recipe {
    body: Body::None,
    noises: [NONE; 2],
    drop: (1.0, 1.0),
    trill: (0.0, 0.0),
    hold: f64::INFINITY,
    choke_group: 0,
    pan: 0.0,
    width: 0.0,
    level: 0.0,
};

/// Noise in a band, with the seconds in which it rises and falls, and its level against that of what
/// rings.
const fn noise(low: f64, high: f64, rise: f64, fall: f64, level: f64) -> Blow {
    Blow {
        band: [low, high],
        rise,
        fall,
        level,
        strokes: Strokes::NONE,
    }
}

/// The same after so many quick strokes.
const fn strokes(count: u16, apart: f64, fall: f64, together: f64, last: Blow) -> Blow {
    Blow {
        strokes: Strokes {
            count,
            apart,
            fall,
            together,
        },
        ..last
    }
}

const fn kick(pitch: f64, seconds: f64, drop: f64, noises: [Blow; 2], level: f64) -> Recipe {
    let body = Body::Skin(pitch, seconds, 0.3);
    Recipe {
        body,
        noises,
        drop: (drop, 0.018),
        level,
        ..PLAIN
    }
}

const fn tom(pitch: f64, pan: f64) -> Recipe {
    Recipe {
        body: Body::Skin(pitch, 110.0 / (pitch + 60.0), 0.45),
        noises: [noise(300.0, 3_500.0, 0.000_2, 0.03, 0.35), NONE],
        drop: (1.35, 0.03),
        pan,
        width: 0.2,
        level: 2.0,
        ..PLAIN
    }
}

/// A small drum that is played by hand, or a timbale.
const fn hand_drum(pitch: f64, seconds: f64, slap: f64, pan: f64) -> Recipe {
    Recipe {
        body: Body::Skin(pitch, seconds, 0.5),
        noises: [noise(700.0, 5_000.0, 0.000_2, 0.025, slap), NONE],
        drop: (1.12, 0.012),
        pan,
        width: 0.15,
        level: 1.0,
        ..PLAIN
    }
}

/// Two plates that meet. All of a hi-hat are the same plates.
const fn hi_hat(seconds: f64, high_seconds: f64, noises: [Blow; 2], level: f64) -> Recipe {
    Recipe {
        body: Body::Plate(Plate {
            band: [2_600.0, 15_000.0],
            count: 48,
            seconds: [seconds, high_seconds],
            rise: 0.0,
            key: 42,
        }),
        noises,
        choke_group: 1,
        pan: -0.3,
        width: 0.15,
        level,
        ..PLAIN
    }
}

const fn cymbal(band: [f64; 2], seconds: [f64; 2], rise: f64, key: u64) -> Plate {
    Plate {
        band,
        count: 64,
        seconds,
        rise,
        key,
    }
}

const fn crash(plate: Plate, wash: f64, pan: f64) -> Recipe {
    Recipe {
        body: Body::Plate(plate),
        noises: [
            noise(3_500.0, 15_000.0, 0.012, wash, 0.55),
            noise(3_500.0, 15_000.0, 0.012, wash, 0.55),
        ],
        pan,
        width: 0.6,
        level: -1.5,
        ..PLAIN
    }
}

const fn ride(plate: Plate, ping: f64, pan: f64) -> Recipe {
    Recipe {
        body: Body::Plate(plate),
        noises: [
            noise(3_000.0, 12_000.0, 0.000_2, 0.03, ping),
            noise(4_000.0, 13_000.0, 0.02, 1.1, 0.12),
        ],
        pan,
        width: 0.15,
        level: -5.0,
        ..PLAIN
    }
}

/// Something small and hard that rings on a few tones.
const fn block(partials: &'static [(f64, f64, f64)], knock: f64, pan: f64, level: f64) -> Recipe {
    Recipe {
        body: Body::Partials(partials),
        noises: [noise(1_000.0, 8_000.0, 0.000_1, 0.012, knock), NONE],
        pan,
        width: 0.1,
        level,
        ..PLAIN
    }
}

/// Beads or teeth, which are nothing but noise.
const fn rattle(noise: Blow, choke_group: u32, pan: f64, level: f64) -> Recipe {
    Recipe {
        noises: [noise, NONE],
        choke_group,
        pan,
        level,
        ..PLAIN
    }
}

/// A sound that is blown or rubbed, and so lasts for a time.
const fn blown(
    partials: &'static [(f64, f64, f64)],
    drop: (f64, f64),
    hold: f64,
    choke_group: u32,
    level: f64,
) -> Recipe {
    Recipe {
        body: Body::Partials(partials),
        drop,
        hold,
        choke_group,
        pan: 0.3,
        width: 0.1,
        level,
        ..PLAIN
    }
}

/// The modes of a snare drum, about as T. D. Rossing has measured them: those in which both skins move with or against each other, at 180 and
/// 330 Hz, and two series above them.
const SNARE: &[(f64, f64, f64)] = &[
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
const ELECTRIC_SNARE: &[(f64, f64, f64)] = &[(205.0, 1.0, 0.16), (370.0, 0.6, 0.12)];
/// The rim and the shell under a stick that lies on the skin.
const SIDE_STICK: &[(f64, f64, f64)] = &[
    (430.0, 0.4, 0.05),
    (1_050.0, 0.8, 0.05),
    (1_720.0, 1.0, 0.055),
    (2_600.0, 0.5, 0.04),
    (3_900.0, 0.3, 0.03),
];
const COWBELL: &[(f64, f64, f64)] = &[
    (560.0, 1.0, 0.45),
    (835.0, 0.9, 0.4),
    (1_610.0, 0.4, 0.2),
    (2_420.0, 0.4, 0.2),
    (3_480.0, 0.2, 0.15),
    (4_700.0, 0.2, 0.12),
];
const HIGH_AGOGO: &[(f64, f64, f64)] = &[
    (1_175.0, 1.0, 0.7),
    (2_830.0, 0.5, 0.4),
    (4_410.0, 0.3, 0.25),
    (6_900.0, 0.2, 0.15),
];
const LOW_AGOGO: &[(f64, f64, f64)] = &[
    (784.0, 1.0, 0.8),
    (1_890.0, 0.5, 0.45),
    (2_950.0, 0.3, 0.3),
    (4_600.0, 0.2, 0.18),
];
/// Hard wood, whose overtones are not tuned.
const CLAVES: &[(f64, f64, f64)] = &[(2_500.0, 1.0, 0.11), (6_890.0, 0.2, 0.04)];
const HIGH_BLOCK: &[(f64, f64, f64)] = &[
    (1_180.0, 1.0, 0.09),
    (1_900.0, 0.4, 0.06),
    (3_250.0, 0.3, 0.04),
];
const LOW_BLOCK: &[(f64, f64, f64)] = &[
    (790.0, 1.0, 0.11),
    (1_270.0, 0.4, 0.07),
    (2_180.0, 0.3, 0.05),
];
/// A bent bar of steel, struck so that no tone stands out.
const TRIANGLE: &[(f64, f64, f64)] = &[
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
const MUTE_TRIANGLE: &[(f64, f64, f64)] = &[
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
const VIBRASLAP: &[(f64, f64, f64)] = &[(2_350.0, 1.0, 0.5), (3_120.0, 0.6, 0.35)];
/// It does not fall by itself while somebody blows.
const WHISTLE: &[(f64, f64, f64)] = &[(2_310.0, 1.0, 30.0), (4_620.0, 0.12, 30.0)];
const CUICA: &[(f64, f64, f64)] = &[
    (520.0, 1.0, 2.0),
    (1_040.0, 0.5, 1.5),
    (1_560.0, 0.35, 1.0),
    (2_080.0, 0.15, 0.7),
    (2_600.0, 0.1, 0.5),
];
/// Pairs of small discs.
const JINGLES: Plate = Plate {
    band: [4_800.0, 14_500.0],
    count: 32,
    seconds: [0.35, 0.18],
    rise: 0.0,
    key: 54,
};

/// Wires that lie against the lower skin.
const WIRES: Blow = noise(1_100.0, 9_500.0, 0.001_2, 0.24, 1.2);
/// The bead of a stick, or the felt of a beater.
const STICK: Blow = noise(2_500.0, 12_000.0, 0.000_1, 0.02, 0.5);
const BEATER: Blow = noise(900.0, 4_500.0, 0.000_3, 0.018, 0.45);

sounds! {
    AcousticBassDrum, "acoustic bass drum", "A large bass drum.",
        kick(49.0, 0.75, 1.9, [BEATER, NONE], 4.0);
    BassDrum, "bass drum", "A tight bass drum.",
        kick(54.0, 0.42, 3.0, [BEATER, noise(2_500.0, 9_000.0, 0.000_1, 0.008, 0.12)], 3.5);
    SideStick, "side stick", "A stick on the rim of a snare drum.",
        block(SIDE_STICK, 0.6, 0.0, 3.0);
    AcousticSnare, "acoustic snare", "A snare drum with its wires.",
        Recipe {
            body: Body::Partials(SNARE),
            noises: [WIRES, STICK],
            drop: (1.12, 0.012),
            width: 0.15,
            level: 3.5,
            ..PLAIN
        };
    HandClap, "hand clap", "Several hands that clap.",
        Recipe {
            noises: [
                strokes(3, 0.010_5, 0.022, f64::INFINITY, noise(850.0, 3_200.0, 0.000_3, 0.22, 1.1)),
                strokes(3, 0.011_7, 0.022, f64::INFINITY, noise(900.0, 6_500.0, 0.000_3, 0.16, 0.7)),
            ],
            width: 0.35,
            level: 1.0,
            ..PLAIN
        };
    ElectricSnare, "electric snare", "A snare drum that is short and bright.",
        Recipe {
            body: Body::Partials(ELECTRIC_SNARE),
            noises: [noise(1_600.0, 12_000.0, 0.000_4, 0.3, 1.1), STICK],
            drop: (1.6, 0.012),
            width: 0.15,
            level: 2.0,
            ..PLAIN
        };
    LowFloorTom, "low floor tom", "The lowest tom.", tom(73.0, 0.5);
    ClosedHiHat, "closed hi-hat", "A hi-hat that is closed.",
        hi_hat(0.09, 0.06, [noise(7_000.0, 16_000.0, 0.000_1, 0.045, 0.6), NONE], -2.0);
    HighFloorTom, "high floor tom", "The second lowest tom.", tom(87.0, 0.4);
    PedalHiHat, "pedal hi-hat", "A hi-hat that is closed with the foot.",
        hi_hat(0.07, 0.045, [
            noise(5_000.0, 14_000.0, 0.002, 0.05, 0.4),
            noise(400.0, 2_500.0, 0.001, 0.03, 0.4),
        ], -4.5);
    LowTom, "low tom", "The third lowest tom.", tom(104.0, 0.2);
    OpenHiHat, "open hi-hat", "A hi-hat that rings until it is closed.",
        hi_hat(1.1, 0.8, [
            noise(6_000.0, 16_000.0, 0.000_3, 0.75, 0.45),
            noise(6_000.0, 16_000.0, 0.000_3, 0.75, 0.45),
        ], -7.0);
    LowMidTom, "low-mid tom", "The tom in the middle.", tom(124.0, 0.05);
    HighMidTom, "high-mid tom", "The second highest tom.", tom(147.0, -0.15);
    CrashCymbal, "crash cymbal", "A cymbal that is struck hard.",
        crash(cymbal([310.0, 11_500.0], [3.5, 2.6], 0.03, 49), 2.2, -0.45);
    HighTom, "high tom", "The highest tom.", tom(175.0, -0.3);
    RideCymbal, "ride cymbal", "A heavy cymbal, struck with the tip of a stick.",
        ride(cymbal([420.0, 11_000.0], [4.5, 1.6], 0.01, 51), 0.9, 0.45);
    ChineseCymbal, "chinese cymbal", "A cymbal with its edge bent up.",
        crash(cymbal([240.0, 8_500.0], [1.7, 1.3], 0.015, 52), 1.0, 0.55);
    RideBell, "ride bell", "The dome in the middle of a ride cymbal.",
        Recipe {
            body: Body::Partials(&[
                (690.0, 0.5, 2.6),
                (1_130.0, 0.6, 2.8),
                (1_810.0, 0.9, 2.6),
                (2_670.0, 1.0, 2.4),
                (3_620.0, 0.8, 2.0),
                (4_870.0, 0.7, 1.6),
                (6_300.0, 0.5, 1.2),
                (8_100.0, 0.4, 0.8),
            ]),
            noises: [noise(3_000.0, 12_000.0, 0.000_1, 0.025, 0.4), noise(5_000.0, 13_000.0, 0.02, 1.0, 0.1)],
            pan: 0.45,
            width: 0.15,
            level: -6.0,
            ..PLAIN
        };
    Tambourine, "tambourine", "Pairs of small discs that jingle.",
        Recipe {
            body: Body::Plate(JINGLES),
            noises: [
                strokes(2, 0.017, 0.03, 0.2, noise(6_000.0, 16_000.0, 0.001, 0.13, 0.8)),
                NONE,
            ],
            pan: 0.2,
            width: 0.15,
            level: -6.0,
            ..PLAIN
        };
    SplashCymbal, "splash cymbal", "A small cymbal that is soon silent.",
        crash(cymbal([620.0, 13_000.0], [1.0, 0.8], 0.008, 55), 0.7, -0.2);
    Cowbell, "cowbell", "A bell of sheet metal.", block(COWBELL, 0.3, 0.25, -2.0);
    SecondCrashCymbal, "second crash cymbal", "A larger crash cymbal.",
        crash(cymbal([250.0, 10_500.0], [4.2, 3.0], 0.04, 57), 2.6, 0.4);
    Vibraslap, "vibraslap", "Teeth that rattle in a box.",
        Recipe {
            body: Body::Partials(VIBRASLAP),
            noises: [strokes(26, 0.036, 0.03, 1.5, noise(1_900.0, 5_500.0, 0.000_3, 0.03, 1.3)), NONE],
            pan: -0.3,
            level: -5.5,
            ..PLAIN
        };
    SecondRideCymbal, "second ride cymbal", "A lighter ride cymbal.",
        ride(cymbal([510.0, 12_500.0], [3.6, 1.5], 0.008, 59), 0.7, 0.35);
    HighBongo, "high bongo", "The smaller bongo.", hand_drum(415.0, 0.22, 0.6, -0.25);
    LowBongo, "low bongo", "The larger bongo.", hand_drum(305.0, 0.28, 0.5, -0.1);
    MuteHighConga, "mute high conga", "A high conga with the hand left on it.",
        hand_drum(245.0, 0.09, 1.1, 0.25);
    OpenHighConga, "open high conga", "A high conga that rings.",
        hand_drum(232.0, 0.5, 0.35, 0.25);
    LowConga, "low conga", "A low conga that rings.", hand_drum(172.0, 0.6, 0.3, 0.1);
    HighTimbale, "high timbale", "A small drum with a shell of metal.",
        hand_drum(390.0, 0.55, 0.9, 0.3);
    LowTimbale, "low timbale", "A larger drum with a shell of metal.",
        hand_drum(275.0, 0.65, 0.8, 0.45);
    HighAgogo, "high agogo", "The smaller of two bells.", block(HIGH_AGOGO, 0.2, -0.4, -6.0);
    LowAgogo, "low agogo", "The larger of two bells.", block(LOW_AGOGO, 0.2, -0.4, -5.0);
    Cabasa, "cabasa", "Beads that are turned around a cylinder.",
        rattle(noise(5_000.0, 13_000.0, 0.012, 0.09, 1.0), 0, -0.35, 4.0);
    Maracas, "maracas", "Seeds that are shaken in a shell.",
        rattle(noise(3_800.0, 11_000.0, 0.005, 0.07, 1.0), 0, 0.4, 3.0);
    ShortWhistle, "short whistle", "A whistle that is blown for a moment.",
        Recipe {
            noises: [noise(1_800.0, 5_000.0, 0.005, 0.5, 0.12), NONE],
            trill: (38.0, 0.35),
            ..blown(WHISTLE, (0.94, 0.012), 0.12, 2, -12.0)
        };
    LongWhistle, "long whistle", "A whistle that is blown for longer.",
        Recipe {
            noises: [noise(1_800.0, 5_000.0, 0.005, 3.0, 0.12), NONE],
            trill: (38.0, 0.35),
            ..blown(WHISTLE, (0.94, 0.012), 0.55, 2, -12.0)
        };
    ShortGuiro, "short guiro", "A stick that is drawn over teeth, quickly.",
        rattle(strokes(8, 0.009, 0.012, f64::INFINITY, noise(1_700.0, 6_500.0, 0.000_4, 0.03, 1.4)), 3, -0.4, -3.0);
    LongGuiro, "long guiro", "A stick that is drawn over teeth, slowly.",
        rattle(strokes(30, 0.013, 0.016, f64::INFINITY, noise(1_600.0, 6_000.0, 0.000_4, 0.05, 1.3)), 3, -0.4, -3.0);
    Claves, "claves", "Two sticks of hard wood.", block(CLAVES, 0.15, 0.2, -1.0);
    HighWoodBlock, "high wood block", "The smaller of two blocks of wood.",
        block(HIGH_BLOCK, 0.3, 0.35, 2.0);
    LowWoodBlock, "low wood block", "The larger of two blocks of wood.",
        block(LOW_BLOCK, 0.3, 0.35, 2.0);
    MuteCuica, "mute cuica", "A drum whose skin is rubbed, for a moment.",
        blown(CUICA, (1.25, 0.03), 0.07, 4, -8.0);
    OpenCuica, "open cuica", "A drum whose skin is rubbed, with a pitch that rises.",
        blown(CUICA, (0.72, 0.09), 0.26, 4, -8.0);
    MuteTriangle, "mute triangle", "A triangle that is held.",
        Recipe { choke_group: 5, ..block(MUTE_TRIANGLE, 0.1, -0.5, -7.0) };
    OpenTriangle, "open triangle", "A triangle that rings.",
        Recipe { choke_group: 5, ..block(TRIANGLE, 0.1, -0.5, -14.0) };
}

/// A drum kit with 47 sounds in the order of General MIDI, or any choice of them.
///
/// Each sound is made of partials that decay, as those of a skin or a plate of metal, and of noise. It
/// rings until it has decayed: the end of a note means nothing. A sound of the same choke group ends
/// it, and so does pressure. A pitch without a place in the kit is silent.
///
/// Whatever the kit, an attack begins at the sample of its note, and without variation it is always the
/// same.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Drums;

/// The settings of a [`Drums`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
    places: Box<[Assigned]>,
}

/// What a place of the kit is.
#[derive(Debug, Clone, Copy)]
struct Assigned {
    pitch: u32,
    sound: Sound,
}

impl NodeType for Drums {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays a drum kit, with another sound for each pitch."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let most = u32::try_from(PLACE_COUNT).unwrap_or(u32::MAX);
        let [(first_pitch, first_sound), ..] = STANDARD_KIT;
        Ok(Descriptions::settings([
            Description::whole(
                VOICES,
                "How many strikes ring at once before the quietest one makes room.",
                1..=64,
                24,
            )?,
            Description::whole(
                PLACES,
                "How many sounds the kit has, each with controls of its own.",
                1..=most,
                most,
            )?,
            Description::whole(
                PITCH,
                "The key that plays this sound, by its number in MIDI.",
                0..=127,
                first_pitch,
            )?
            .repeated_with(STANDARD_KIT.map(|(pitch, _)| pitch))?,
            Description::choice(SOUND, "Which drum this is.", first_sound)?
                .repeated_with(STANDARD_KIT.map(|(_, sound)| sound))?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let place = |place| {
            Ok(Assigned {
                pitch: settings.get(PITCH.at(place))?,
                sound: settings.get(SOUND.at(place))?,
            })
        };
        let places = (0..settings.get(PLACES)?).map(place);
        Ok(Settings {
            voices: settings.get(VOICES)?,
            places: places.collect::<Result<_, NodeError>>()?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The strikes, each with the pitch of its drum.")
            .with_audio_output(
                OUT,
                "The sound of the whole kit, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters(settings)?)?))
    }
}

/// The descriptions of all parameters.
fn parameters(settings: &Settings) -> Result<[Description; 11], NodeError> {
    let places = u32::try_from(settings.places.len()).unwrap_or(u32::MAX);
    let share = |key, text, default| {
        Description::number(key, text, Ratio(0.0)..=Ratio(1.0), Ratio(default))?
            .in_steps_of(Ratio(0.01))
    };
    let level = |key, text| {
        let levels = Decibels(f64::NEG_INFINITY)..=Decibels(12.0);
        let level = Description::number(key, text, levels, Decibels(0.0))?;
        Ok::<_, NodeError>(level.in_steps_of(Decibels(0.1))?.repeated(places))
    };
    let recipes = settings.places.iter().map(|place| place.sound.recipe());
    let pans = recipes.clone().map(|recipe| Plain(recipe.pan));
    let groups = recipes.map(|recipe| recipe.choke_group);
    let ends = Plain(-1.0)..=Plain(1.0);
    Ok([
        Description::number(
            TUNING,
            "Tightens the skin or loosens it, which moves this sound up or down.",
            Semitones(-24.0)..=Semitones(24.0),
            Semitones(0.0),
        )?
        .in_steps_of(Semitones(0.01))?
        .repeated(places),
        Description::number(
            DECAY,
            "How long this sound rings, as a multiple of what is natural for it.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?
        .repeated(places),
        Description::number(
            TONE,
            "Below 0 this sound gets darker, and above 0 brighter.",
            ends.clone(),
            Plain(0.0),
        )?
        .in_steps_of(Plain(0.01))?
        .repeated(places),
        level(
            NOISE,
            "How loud the wires, the beads or the stick of this sound are, against what rings.",
        )?,
        level(LEVEL, "How loud this sound is.")?,
        Description::number(
            PAN,
            "Below 0 this sound moves to the left, and above 0 to the right.",
            ends,
            Plain(0.0),
        )?
        .in_steps_of(Plain(0.01))?
        .repeated_with(pans)?,
        Description::whole(
            CHOKE_GROUP,
            "Sounds with the same number stop each other, as an open and a closed hi-hat do, and 0 is \
             for none.",
            0..=16,
            0,
        )?
        .repeated_with(groups)?,
        share(
            VARIATION,
            "How much each strike differs from the one before, as with a hand that holds the stick.",
            0.5,
        )?,
        share(
            VELOCITY,
            "More makes soft strikes quieter and darker than hard ones, and at 0 all are the same.",
            1.0,
        )?,
        share(
            PRESSURE,
            "How firmly pressing a key down further stops its sound, as a hand on a cymbal does.",
            1.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes its sound brighter or darker.",
            1.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Drums {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let memory = vec![S::ZERO; step.samples()].into_boxed_slice();
        let place = |(place, assigned): (u32, &Assigned)| {
            let recipe = assigned.sound.recipe();
            Ok(KitPlace {
                pitch: f64::from(assigned.pitch),
                choke_group: start.place(CHOKE_GROUP.at(place))?,
                key: scatter(u64::from(place)),
                modes: recipe.modes(),
                middle: recipe.body.middle(),
                recipe,
                tuning: start.place(TUNING.at(place))?,
                decay: start.place(DECAY.at(place))?,
                tone: start.place(TONE.at(place))?,
                noise: start.place(NOISE.at(place))?,
                level: start.place(LEVEL.at(place))?,
                pan: start.place(PAN.at(place))?,
            })
        };
        let places = (0..).zip(&settings.places).map(place);
        Ok(Running {
            output: start.place(OUT)?,
            kit: Kit {
                rate,
                step: step.samples(),
                places: places.collect::<Result<_, NodeError>>()?,
                variation: start.place(VARIATION)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
            },
            rings: Rings {
                all: (0..voices.places())
                    .map(|_| Ring::new(rate, step))
                    .collect(),
                fades: Fades::new(rate, step),
                tails: [Tail::new(rate), Tail::new(rate)],
                memory: [(); 6].map(|()| memory.clone()),
            },
            voices,
        })
    }
}

/// The kit, with the places of all parameters.
#[derive(Debug)]
struct Kit {
    rate: SampleRate,
    /// Samples in a control step.
    step: usize,
    places: Box<[KitPlace]>,
    variation: Place<Ratio>,
    velocity: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
}

/// A place of the kit.
#[derive(Debug)]
struct KitPlace {
    pitch: f64,
    choke_group: Place<u32>,
    /// Tells its chance from that of the others.
    key: u64,
    recipe: Recipe,
    modes: Box<[Mode]>,
    /// The frequency around which its tone tilts.
    middle: f64,
    tuning: Place<Semitones>,
    decay: Place<Plain>,
    tone: Place<Plain>,
    noise: Place<Decibels>,
    level: Place<Decibels>,
    pan: Place<Plain>,
}

impl Kit {
    /// The place that a note plays. Between two keys, it is the one that is closer.
    fn find(&self, note: &Note, sample: u64) -> Option<usize> {
        let pitch = note.pitch(sample).semitones();
        let mut places = self.places.iter();
        places.position(|place| (place.pitch - pitch).abs() <= 0.5)
    }

    fn seconds(&self, samples: usize) -> f64 {
        number(samples) / f64::from(self.rate.hz())
    }
}

/// A partial of a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    hertz: f64,
    level: f64,
    seconds: f64,
    /// The time in seconds in which 63% of it have built up.
    rise: f64,
}

/// The ratios of a round skin: the zeros of the Bessel functions, against the first one.
const SKIN: [f64; 12] = [
    1.0, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.5, 3.598, 3.647, 4.059, 4.132,
];

impl Recipe {
    /// Its partials, with their levels at full velocity. Whatever rings, it is about as loud.
    fn modes(&self) -> Box<[Mode]> {
        let mut modes = self.body.modes();
        let loud = modes.iter().map(|mode| mode.level * heard(mode.hertz));
        let power: f64 = loud.map(|loud| loud * loud).sum();
        for mode in &mut modes {
            mode.level *= self.gain() * (2.0 / power).sqrt();
        }
        modes.into()
    }

    /// The mean level at full velocity, of what rings and of a noise with a level of 1.
    fn gain(&self) -> f64 {
        LOUD * math::db_to_gain(self.level)
    }

    /// The age in seconds from which on it moves no more by itself.
    fn settled(&self, step: f64) -> f64 {
        /// After this many times the time of a drop, less than 1% of it is left.
        const OVER: f64 = 5.0;

        let (drop, within) = self.drop;
        let drops = if (drop - 1.0).abs() > 0.0 {
            OVER * within
        } else {
            0.0
        };
        let holds = if self.hold < f64::INFINITY {
            self.hold + step
        } else {
            0.0
        };
        let trills = if self.trill.1 > 0.0 {
            f64::INFINITY
        } else {
            0.0
        };
        math::max(math::max(drops, holds), trills)
    }
}

impl Body {
    fn modes(&self) -> Vec<Mode> {
        match *self {
            Self::None => Vec::new(),
            Self::Partials(partials) => (partials.iter())
                .map(|(hertz, level, seconds)| Mode {
                    hertz: *hertz,
                    level: *level,
                    seconds: *seconds,
                    rise: 0.0,
                })
                .collect(),
            Self::Skin(lowest, seconds, others) => (SKIN.into_iter().enumerate())
                .map(|(place, ratio)| Mode {
                    hertz: lowest * ratio,
                    level: if place == 0 {
                        1.0
                    } else {
                        others / number(place + 1).sqrt()
                    },
                    seconds: seconds / math::powf(ratio, 1.4),
                    rise: 0.0,
                })
                .collect(),
            Self::Plate(plate) => plate.modes(),
        }
    }

    fn middle(&self) -> f64 {
        match self {
            Self::None => 1_000.0,
            Self::Partials(partials) => partials[0].0,
            Self::Skin(lowest, ..) => *lowest,
            Self::Plate(plate) => (plate.band[0] * plate.band[1]).sqrt(),
        }
    }
}

impl Plate {
    fn modes(&self) -> Vec<Mode> {
        let chance = Chance(self.key);
        let mode = |place: u8| {
            let share = |what: u64| 0.5 + 0.5 * chance.get(3 * u64::from(place) + what);
            // Each somewhere in a part of the band of its own.
            let part = (f64::from(place) + share(0)) / f64::from(self.count);
            let [first, last] = self.seconds;
            // A plate has about as many modes in each hertz. Here there are somewhat more of the low
            // ones, which are heard one by one.
            let [low, high] = self.band;
            Mode {
                hertz: low + (high - low) * part * part.sqrt(),
                level: (0.3 + 0.7 * share(1)) * (1.0 - 0.5 * part),
                seconds: first * math::powf(last / first, part) * (0.7 + 0.6 * share(2)),
                rise: self.rise * part * part,
            }
        };
        (0..self.count).map(mode).collect()
    }
}

/// Numbers from -1 to 1 that follow from a key.
#[derive(Debug, Clone, Copy)]
struct Chance(u64);

impl Chance {
    fn get(self, what: u64) -> f64 {
        let [a, b, c, d, ..] = scatter(scatter(what) ^ self.0).to_be_bytes();
        f64::from(i32::from_be_bytes([a, b, c, d])) / 2_147_483_648.0
    }
}

/// What the note and the parameters do to a sound.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Touch {
    /// The pitch, as a multiple of that of the recipe.
    ratio: f64,
    /// How long it rings, as a multiple of what is natural.
    decay: f64,
    /// How often 60 dB are taken away in a second beside that.
    damped: f64,
    /// How many times 6 dB are added for each octave.
    tone: f64,
}

impl Touch {
    fn band(&self, [low, high]: [f64; 2]) -> [f64; 2] {
        let within = |hertz: f64| math::clamp(hertz, 20.0, 20_000.0);
        [
            within(low * self.ratio * math::exp2(0.5 * self.tone)),
            within(high * self.ratio * math::exp2(self.tone)),
        ]
    }
}

/// What a sound does by itself at some age.
#[derive(Debug, Clone, Copy)]
struct Moment {
    ratio: f64,
    gain: f64,
}

impl Moment {
    fn new(recipe: &Recipe, age: f64, settled: f64) -> Self {
        let (drop, within) = recipe.drop;
        let (often, depth) = recipe.trill;
        // Up and down by turns, from its loudest moment on.
        let trill = if depth > 0.0 {
            math::cos(TAU * (age * often).fract())
        } else {
            1.0
        };
        let is_settled = age >= settled;
        Self {
            ratio: if is_settled {
                1.0
            } else {
                (1.0 + (drop - 1.0) * math::exp(-age / within)) * (1.0 + 0.1 * depth * trill)
            },
            gain: 1.0 - depth * (0.5 - 0.5 * trill),
        }
    }

    /// The tones of a mode and their signs. One that builds up is two that begin as opposites, of
    /// which one is soon over.
    fn tones(
        &self,
        mode: &Mode,
        touch: &Touch,
        middle: f64,
    ) -> impl Iterator<Item = (f64, Tone)> + use<> {
        let tone = |natural: f64| Tone {
            hertz: self.ratio * touch.ratio * mode.hertz,
            seconds: seconds(natural * touch.decay, touch.damped),
            gain: self.gain
                * tilted(mode.hertz / middle, touch.tone)
                * audible(self.ratio * touch.ratio * mode.hertz),
        };
        let opposite = seconds(mode.seconds, 1.0 / (TIMES * mode.rise));
        let count = if mode.rise > 0.0 { 2 } else { 1 };
        [(1.0, tone(mode.seconds)), (-1.0, tone(opposite))]
            .into_iter()
            .take(count)
    }
}

/// The level of a sound, that of its noise, and where it is.
type Loudness = (Decibels, Decibels, Plain);

/// How loud a sound and its noise are, and where its two halves are.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Mix {
    level: f64,
    noise: f64,
    /// The gains of the left and of the right side for each half, with the level.
    halves: [[f64; 2]; 2],
}

impl Mix {
    fn new((level, noise, Plain(pan)): Loudness, width: f64) -> Self {
        let level = math::db_to_gain(level.0);
        let halves = [-width, width].map(|aside| {
            let pan = Plain(math::clamp(pan + aside, -1.0, 1.0));
            Law::default().gains(pan, true).map(|gain| gain * level)
        });
        Self {
            level,
            noise: math::db_to_gain(noise.0),
            halves,
        }
    }
}

/// Adds sound behind a gain for each sample.
fn add<S: Sample>(sum: &mut [S], sound: &[S], gains: &[S]) {
    for ((sum, sample), gain) in sum.iter_mut().zip(sound).zip(gains) {
        *sum += *sample * *gain;
    }
}

/// The sound of one strike.
///
/// It moves by its own clock, in steps from the strike on. So an attack is the same wherever in a
/// control step it begins.
#[derive(Debug)]
struct Ring<S> {
    /// Its place in the kit.
    place: usize,
    /// Every other partial, so that they can spread between left and right.
    halves: [Partials<S>; 2],
    /// One noise for each half.
    bursts: [Burst; 2],
    /// By how much this strike is higher and brighter, by chance and velocity.
    higher: f64,
    brighter: f64,
    /// The note as it was when the sound last followed it.
    note: Option<Note>,
    touch: Touch,
    /// The values from which the mix follows, and that at both ends of the control step.
    values: Loudness,
    mix: [Mix; 2],
    /// Samples since the strike, and the age in seconds from which on it moves no more by itself.
    age: usize,
    settled: f64,
    /// Whether something has choked it, or its time is over.
    is_stopped: bool,
    /// Whether it still has to be struck.
    waits: bool,
    /// Fades once it has given way.
    fade: Option<Envelope>,
}

impl<S: Sample> Ring<S> {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            place: 0,
            halves: [(); 2].map(|()| Partials::new(MOST / 2, rate, step)),
            bursts: [(); 2].map(|()| Burst::new(rate, step)),
            higher: 0.0,
            brighter: 0.0,
            note: None,
            touch: Touch::default(),
            values: Loudness::default(),
            mix: [Mix::default(); 2],
            age: 0,
            settled: 0.0,
            is_stopped: false,
            waits: false,
            fade: None,
        }
    }

    /// Starts at a sample.
    fn strike(&mut self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, sample: u64) {
        let place = &kit.places[self.place];
        let recipe = &place.recipe;
        let Ratio(variation) = controls.parameter(kit.variation).now;
        let Ratio(velocity) = controls.parameter(kit.velocity).now;
        // Without variation, every strike is the same.
        let key = if variation > 0.0 {
            key_of(note, sample) ^ place.key
        } else {
            place.key
        };
        let chance = Chance(key);
        let varied = |what: u64, most: f64| variation * most * chance.get(what);
        let hard = note.velocity().get();
        self.higher = varied(1, 0.25);
        self.brighter = velocity * 0.9 * (hard - 0.7) + varied(2, 0.15);
        let level = math::powf(hard, 1.6 * velocity) * math::db_to_gain(varied(3, 1.5));
        let loudness = recipe.gain() * level;
        self.age = 0;
        self.settled = recipe.settled(kit.seconds(kit.step));
        self.note = Some(*note);
        self.touch = self.touched(note, kit, controls, sample);

        let moment = Moment::new(recipe, 0.0, self.settled);
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = place.modes.iter().zip(0_u8..).enumerate();
            partials.strike(
                modes
                    .skip(half)
                    .step_by(2)
                    .flat_map(|(index, (mode, what))| {
                        // No strike hits the same spot.
                        let varied = math::db_to_gain(varied(10 + u64::from(what), 2.0));
                        // What is not heard at the strike does not come back, and costs nothing.
                        let is_heard = audible(self.touch.ratio * mode.hertz) > 0.0;
                        let level = if is_heard {
                            level * varied * mode.level
                        } else {
                            0.0
                        };
                        let tones = moment.tones(mode, &self.touch, place.middle);
                        tones.map(move |(sign, tone)| Partial {
                            tone,
                            level: sign * level,
                            phase: phase(index),
                        })
                    }),
            );
        }
        for ((burst, blow), other) in self.bursts.iter_mut().zip(recipe.noises).zip(1..) {
            let blow = Blow {
                level: blow.level * loudness,
                ..blow
            };
            let band = self.touch.band(blow.band);
            burst.strike(scatter(key ^ other), &blow, band);
            burst.follow(band, self.touch.decay, self.touch.damped);
        }

        let level = controls.parameter(place.level);
        let noise = controls.parameter(place.noise);
        let pan = controls.parameter(place.pan);
        self.values = (level.now, noise.now, pan.now);
        let before = (level.before, noise.before, pan.before);
        self.mix = [before, self.values].map(|values| Mix::new(values, recipe.width));
    }

    /// What the note and the parameters do to it at a sample.
    fn touched(&self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, sample: u64) -> Touch {
        /// How often 60 dB are taken away in a second from what stops. Two hi-hats that close need
        /// about as long.
        const STOPS: f64 = 20.0;

        let place = &kit.places[self.place];
        let Semitones(tuning) = controls.parameter(place.tuning).now;
        let Plain(tone) = controls.parameter(place.tone).now;
        let Ratio(pressure) = controls.parameter(kit.pressure).now;
        let Ratio(timbre) = controls.parameter(kit.timbre).now;
        // The key itself only says which drum it is.
        let bend = note.pitch(sample).semitones() - place.pitch;
        let stops = if self.is_stopped { STOPS } else { 0.0 };
        Touch {
            ratio: math::semitones_to_ratio(tuning + bend + self.higher),
            decay: controls.parameter(place.decay).now.0,
            damped: stops + pressed(pressure * note.pressure(sample).get()),
            tone: tone + self.brighter + timbre * 2.0 * (note.timbre(sample).get() - 0.5),
        }
    }

    /// Lets it go where the note and the parameters are at a sample, a control step from the next
    /// one. `is_due` says that it moves by itself as well.
    fn follow(
        &mut self,
        note: &Note,
        kit: &Kit,
        controls: &Controls<'_, S>,
        sample: u64,
        is_due: bool,
    ) {
        let place = &kit.places[self.place];
        let touch = self.touched(note, kit, controls, sample);
        self.note = Some(*note);
        let is_touched = touch != self.touch;
        if !is_touched && !is_due {
            return;
        }
        self.touch = touch;
        let age = kit.seconds(self.age + kit.step);
        let moment = Moment::new(&place.recipe, age, self.settled);
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = place.modes.iter().skip(half).step_by(2);
            partials.go_to(modes.flat_map(|mode| {
                let tones = moment.tones(mode, &touch, place.middle);
                tones.map(|(_, tone)| tone)
            }));
        }
        if is_touched {
            for (burst, blow) in self.bursts.iter_mut().zip(place.recipe.noises) {
                burst.follow(touch.band(blow.band), touch.decay, touch.damped);
            }
        }
    }

    /// Begins a control step that ends at a sample.
    fn begin_step(&mut self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, end: u64) {
        let place = &kit.places[self.place];
        self.mix[0] = self.mix[1];
        let values = (
            controls.parameter(place.level).now,
            controls.parameter(place.noise).now,
            controls.parameter(place.pan).now,
        );
        if values != self.values {
            self.values = values;
            self.mix[1] = Mix::new(values, place.recipe.width);
        }
        self.follow(note, kit, controls, end, false);
    }

    /// Adds the samples of a piece to the left and to the right.
    fn play(
        &mut self,
        note: &Note,
        kit: &Kit,
        piece: &Stretch<'_, S>,
        fades: &Fades,
        [left, right, mut memory @ ..]: [&mut [S]; 6],
    ) {
        let controls = piece.controls();
        let mut passed = 0;
        while passed < piece.frames() {
            let within = self.age % kit.step;
            let is_settled = kit.seconds(self.age) >= self.settled;
            let samples = if is_settled {
                piece.frames() - passed
            } else {
                if within == 0 {
                    let next = kit.seconds(self.age + kit.step);
                    self.is_stopped |= next > kit.places[self.place].recipe.hold;
                    let end = piece.sample() + (passed + kit.step) as u64;
                    self.follow(note, kit, &controls, end, true);
                }
                (kit.step - within).min(piece.frames() - passed)
            };
            let part = passed..passed + samples;
            let sides = [&mut left[part.clone()], &mut right[part]];
            self.add_to(
                fades,
                piece.offset() + passed,
                sides,
                memory.each_mut().map(|one| &mut **one),
            );
            self.age += samples;
            passed += samples;
        }
    }

    /// Adds the next samples to both sides. The first one has this place in the control step.
    fn add_to(
        &mut self,
        fades: &Fades,
        first: usize,
        mut sides: [&mut [S]; 2],
        memory: [&mut [S]; 4],
    ) {
        let samples = sides[0].len();
        let [part, noise, gains, other] = memory.map(|memory| &mut memory[..samples]);
        let [before, now] = self.mix;
        let fade = self.fade;
        for (half, (partials, burst)) in self.halves.iter_mut().zip(&mut self.bursts).enumerate() {
            part.fill(S::ZERO);
            partials.add_to(part);
            if !burst.is_over() {
                noise.fill(S::ZERO);
                burst.add_to(noise, other);
                line([before.noise, now.noise], fades.step).write(first, gains);
                add(part, noise, gains);
            }
            if let Some(mut fade) = fade {
                // Both halves fade alike.
                fades.process(&mut fade, part, other);
                self.fade = Some(fade);
            }
            let ways = before.halves[half].into_iter().zip(now.halves[half]);
            for (side, (before, now)) in sides.iter_mut().zip(ways) {
                line([before, now], fades.step).write(first, gains);
                add(side, part, gains);
            }
        }
    }

    fn is_faded(&self) -> bool {
        self.fade.is_some_and(|fade| fade.is_over())
    }

    /// Ends a control step, and tells whether nothing is left of it.
    fn end_step(&mut self) -> bool {
        let [one, other] = &mut self.halves;
        let [first, second] = &mut self.bursts;
        let parts: &mut [&mut dyn Memory] = &mut [one, other, first, second];
        parts.end_step() || self.is_faded()
    }

    /// How loud it is, to find out which one gives way.
    fn level(&self) -> f64 {
        if self.waits {
            // It is about to be struck, and nothing is louder.
            return f64::INFINITY;
        }
        let [one, other] = self.halves.each_ref().map(Partials::level);
        let [first, second] = self
            .bursts
            .each_ref()
            .map(|burst| self.mix[1].noise * burst.level());
        let level = (one * one + other * other + first * first + second * second).sqrt();
        let faded = self.fade.map_or(1.0, |fade| fade.level());
        faded * self.mix[1].level * level
    }
}

/// The sound of all strikes, and what is needed to compute it.
#[derive(Debug)]
struct Rings<S> {
    all: Box<[Ring<S>]>,
    fades: Fades,
    /// The ends of sounds that lost their place in a flood, for the left and the right.
    tails: [Tail<S>; 2],
    /// Memory for a control step: the left, the right, and four more.
    memory: [Box<[S]>; 6],
}

impl<S: Sample> Rings<S> {
    /// Does what a strike at this sample leads to.
    fn act(&mut self, action: VoiceAction, kit: &Kit, controls: &Controls<'_, S>, sample: u64) {
        match action {
            VoiceAction::Start { place, voice } => self.start(place, &voice, kit, controls, sample),
            VoiceAction::Drop { place } => self.all[place].waits = false,
            VoiceAction::Move { from, to } => {
                self.all.swap(from, to);
                self.all[to].fade = Some(self.fades.begin());
            }
            VoiceAction::Finish { place, .. } => self.finish(place),
            // A drum rings until it has decayed, and there is no legato.
            VoiceAction::Release { .. } | VoiceAction::Continue { .. } => {}
        }
    }

    fn start(
        &mut self,
        place: usize,
        voice: &Voice,
        kit: &Kit,
        controls: &Controls<'_, S>,
        sample: u64,
    ) {
        let Some(sound) = kit.find(voice.note(), sample) else {
            return;
        };
        let group = |place: usize| controls.parameter(kit.places[place].choke_group).now;
        let own = group(sound);
        for ring in &mut self.all {
            // Sounds that begin together do not stop each other.
            if own != 0 && group(ring.place) == own && !ring.waits {
                ring.is_stopped = true;
                // So that it follows.
                ring.note = None;
            }
        }
        let ring = &mut self.all[place];
        ring.place = sound;
        ring.waits = true;
        ring.is_stopped = false;
        ring.fade = None;
    }

    /// Computes the rest of a fade.
    fn finish(&mut self, place: usize) {
        let ring = &mut self.all[place];
        let mut later = 0;
        while ring.fade.is_some_and(|fade| !fade.is_over()) {
            let [left, right, memory @ ..] = &mut self.memory;
            left.fill(S::ZERO);
            right.fill(S::ZERO);
            let memory = memory.each_mut().map(|memory| &mut **memory);
            // From the end of the control step on, the mix stands still.
            ring.add_to(&self.fades, left.len(), [&mut *left, &mut *right], memory);
            for (tail, sum) in self.tails.iter_mut().zip([left, right]) {
                tail.add(later, sum);
            }
            later += self.fades.step.samples();
        }
    }
}

/// A [`Drums`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    kit: Kit,
    voices: Voices,
    rings: Rings<S>,
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, controls: &Controls<'_, S>, sample: u64, events: &[NoteEvent]) {
        let kit = &self.kit;
        let playing = Playing {
            giving_way: GivingWay::Quietest,
            ..Playing::default()
        };
        // A pitch without a place takes no voice from others.
        let is_missing = |event: &NoteEvent| {
            Note::start(event).is_some_and(|note| kit.find(&note, sample).is_none())
        };
        for event in events {
            let mut event = *event;
            if let NoteAction::Start { id, velocity, .. } = event.action {
                // It still ends the note that had its id, as every start does.
                if is_missing(&event) {
                    event.action = NoteAction::End { id, velocity };
                }
            }
            self.voices.hear(
                sample,
                &[event],
                playing,
                &mut self.rings,
                |rings, place| rings.all[place].level(),
                |rings, action| rings.act(action, kit, controls, sample),
            );
        }
        // Strikes wait until all events are heard. So sounds that give way at the very sample at
        // which they begin cost nothing, and changes at that sample hold from the start.
        for (place, voice) in self.voices.sounding() {
            let ring = &mut self.rings.all[place];
            let is_struck = std::mem::take(&mut ring.waits);
            if is_struck {
                ring.strike(voice.note(), kit, controls, sample);
            }
            if is_struck || ring.note.as_ref() != Some(voice.note()) {
                let end = sample + kit.step as u64;
                ring.follow(voice.note(), kit, controls, end, false);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let end = controls.sample() + self.kit.step as u64;
        for (place, voice) in self.voices.sounding() {
            self.rings.all[place].begin_step(voice.note(), &self.kit, controls, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(&piece.controls(), piece.sample(), piece.notes());
            }
            let frames = piece.frames();
            let rings = &mut self.rings;
            let mut memory = rings.memory.each_mut().map(|memory| &mut memory[..frames]);
            memory[0].fill(S::ZERO);
            memory[1].fill(S::ZERO);
            for (place, voice) in self.voices.sounding() {
                let memory = memory.each_mut().map(|memory| &mut **memory);
                rings.all[place].play(voice.note(), &self.kit, &piece, &rings.fades, memory);
            }
            let mut output = piece.output(self.output);
            let outputs = output.channels_mut().zip(memory).zip(&mut rings.tails);
            for ((output, sum), tail) in outputs {
                tail.add_to(sum);
                output.copy_from_slice(sum);
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        let mut is_silent = true;
        for place in 0..self.voices.places() {
            if self.voices.voice(place).is_none() {
                continue;
            }
            if self.rings.all[place].end_step() {
                self.voices.free(place);
            } else {
                is_silent = false;
            }
        }
        activity(self.rings.tails.end_step() && is_silent)
    }
}

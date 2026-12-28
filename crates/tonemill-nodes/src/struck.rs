//! An instrument that is struck or plucked: bells, mallets, strings, a simple piano.

use std::f64::consts::PI;

use tonemill_core::data::{Content, Data, DataId};
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{ControlStep, Layout, Note, NoteEvent, Sample, SampleRate, math};

pub use crate::common::{NOTES, OUT};
use crate::common::{activity, key_of};
use crate::strike::{Blow, Burst, Fades, Strokes, audible, heard, phase, pressed, seconds, tilted};
use crate::tools::{
    Envelope, Memory, Partial, Partials, Playing, Tail, Tone, VoiceAction, Voices, number,
};

/// The name of the type.
pub const NAME: &str = "struck";
/// The setting for how many notes ring at once, from 1 to 64. It begins at 24.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for partials of the application: three numbers for each, which are its pitch as a
/// multiple of that of the note, its level as a gain, and the seconds in which it falls by 60 dB.
/// There can be up to 80 of them. With them, [`MATERIAL`] begins at [`Material::Own`].
pub const PARTIALS: Key<DataId> = Key::new("partials");
/// The parameter for what is struck, for the notes that start from then on.
pub const MATERIAL: Key<Material> = Key::new("material");
/// The parameter for how hard the mallet is, from 0 to 1. It begins at 0.5, as is usual for the
/// material.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
/// The parameter for the place that is struck, from 0 at the edge to 1 in the middle. It begins at
/// 0.5, as is usual for the material.
pub const PLACE: Key<Ratio> = Key::new("place");
/// The parameter for the noise of the strike, from silence to 12 dB. It begins at 0, as is usual for
/// the material.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for how long notes ring, from 0.1 to 4 times as long as is natural. It begins at 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for how firmly a note is damped when it ends, from 0 to 1. It begins at 0.5, as is
/// usual for the material.
pub const DAMPING: Key<Ratio> = Key::new("damping");
/// The parameter for the tuning, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how much wider than pure an octave is, from -0.5 to 0.5 semitones, counted from
/// the A at 440 Hz. It begins at 0.
pub const STRETCH: Key<Semitones> = Key::new("stretch");
/// The parameter for how much velocity changes level and brightness, from 0 to 1. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much pressure damps a note, from 0 to 1. It begins at 1.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre changes the brightness, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");
/// The parameter for how far notes and their partials spread between left and right, from 0 to 1. It
/// begins at 0.5.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The most partials of a note.
const MOST: usize = 80;
/// The mean level of a note at full velocity.
const LOUD: f64 = 0.11;

/// What is struck, with the mallet, hammer or pick that is usual for it.
///
/// The pitches of partials are those of measured instruments, and so is how they change from low
/// notes to high ones. How long they ring follows what is known of the losses in each material.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Material {
    /// A bar of aluminium above a tube, with overtones two octaves and more than three octaves up.
    #[default]
    Vibraphone,
    /// A bar of rosewood above a tube, tuned as that of a vibraphone. It is soon silent.
    Marimba,
    /// A bar of steel, whose overtones are not tuned, struck with something hard.
    Glockenspiel,
    /// A tube that hangs, with a tone that the ear finds an octave below the strongest partials.
    TubularBell,
    /// A bell of a tower, tuned with a minor third above its tone and a hum an octave below.
    ChurchBell,
    /// A bell that fits a hand. Each of its partials is a pair that beats slowly.
    SmallBell,
    /// A steel string, plucked and damped with a finger.
    PluckedString,
    /// Strings struck by a hammer of felt, which fall fast at first and then slowly.
    Piano,
    /// The partials of the setting. Without them it is silent.
    Own,
}

impl Choice for Material {
    const ALL: &'static [Self] = &[
        Self::Vibraphone,
        Self::Marimba,
        Self::Glockenspiel,
        Self::TubularBell,
        Self::ChurchBell,
        Self::SmallBell,
        Self::PluckedString,
        Self::Piano,
        Self::Own,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Vibraphone => "vibraphone",
            Self::Marimba => "marimba",
            Self::Glockenspiel => "glockenspiel",
            Self::TubularBell => "tubular bell",
            Self::ChurchBell => "church bell",
            Self::SmallBell => "small bell",
            Self::PluckedString => "plucked string",
            Self::Piano => "piano",
            Self::Own => "own",
        }
    }
}

/// What a material does at one pitch, apart from its partials.
struct Character {
    /// Up to about here the usual mallet excites everything, in hertz. It is half the inverse of the
    /// time for which it touches.
    contact: f64,
    /// Where it is struck with the parameter at 0, 0.5 and 1, in parts of the length.
    places: [f64; 3],
    /// How long a note rings after its end, in seconds, if nothing says otherwise.
    release: f64,
    /// The noise of the strike: its level against that of the tone, its band in hertz, and how long
    /// it takes to fall by 60 dB.
    noise: f64,
    band: [f64; 2],
    knock: f64,
}

impl Material {
    fn character(self, hertz: f64) -> Character {
        let octaves = math::log2(hertz / 261.6);
        // Small things are struck with small mallets, which leave sooner.
        let contact = |at_middle_c: f64, slope: f64| at_middle_c * math::exp2(slope * octaves);
        let character = |contact, places, release, noise, band, knock| Character {
            contact,
            places,
            release,
            noise,
            band,
            knock,
        };
        match self {
            Self::Vibraphone => character(
                contact(1_100.0, 0.4),
                [0.0, 0.42, 0.5],
                0.35,
                0.12,
                [200.0, 2_500.0],
                0.03,
            ),
            Self::Marimba => character(
                contact(800.0, 0.4),
                [0.0, 0.42, 0.5],
                // Nobody damps it.
                4.0,
                0.3,
                [120.0, 1_600.0],
                0.05,
            ),
            Self::Glockenspiel => character(
                contact(2_500.0, 0.3),
                [0.0, 0.4, 0.5],
                2.5,
                0.12,
                [2_000.0, 9_000.0],
                0.02,
            ),
            Self::TubularBell => character(
                contact(1_300.0, 0.3),
                [0.0, 0.01, 0.4],
                1.2,
                0.12,
                [500.0, 5_000.0],
                0.04,
            ),
            Self::ChurchBell => character(
                contact(1_500.0, 0.5),
                [0.0, 0.05, 0.8],
                4.0,
                0.12,
                [800.0, 6_000.0],
                0.05,
            ),
            Self::SmallBell => character(
                contact(2_200.0, 0.4),
                [0.0, 0.05, 0.8],
                0.6,
                0.08,
                [2_500.0, 10_000.0],
                0.03,
            ),
            Self::PluckedString => character(
                contact(2_500.0, 0.2),
                [0.03, 0.19, 0.5],
                0.12,
                0.15,
                [1_000.0, 7_000.0],
                0.025,
            ),
            // The hammer touches a string for 4 ms in the bass and for less than 1 ms at the top.
            Self::Piano => character(
                contact(900.0, 0.33),
                [0.03, 0.12, 0.5],
                // The highest strings have no dampers.
                if hertz < 1_450.0 {
                    0.25 * math::exp2(-0.25 * octaves)
                } else {
                    20.0
                },
                0.25,
                [80.0, 1_100.0],
                0.12,
            ),
            Self::Own => character(2_000.0, [0.0, 0.5, 1.0], 0.5, 0.12, [300.0, 4_000.0], 0.03),
        }
    }
}

/// The mode of a struck body, apart from its pitch.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Mode {
    /// The pitch as a multiple of that of the note.
    ratio: f64,
    /// How loud it is at the strike.
    level: f64,
    /// The time in which it falls by 60 dB if nothing damps it.
    seconds: f64,
    /// Which partial it belongs to, as the parts of one begin together.
    partial: usize,
}

/// The modes of one note.
#[derive(Debug, Clone)]
struct Modes {
    all: Box<[Mode]>,
    count: usize,
    /// How many partials they are.
    partials: usize,
}

impl Modes {
    /// Memory for as many as there can be.
    fn new() -> Self {
        Self {
            all: vec![Mode::default(); MOST].into(),
            count: 0,
            partials: 0,
        }
    }

    fn get(&self) -> &[Mode] {
        &self.all[..self.count]
    }

    fn push(&mut self, ratio: f64, level: f64, seconds: f64) {
        self.push_all([(ratio, level, seconds)]);
    }

    /// Parts of one partial that beat with each other. They begin together, so that it is there from
    /// the strike on. What is beyond the room for them is left out.
    fn push_all(&mut self, parts: impl IntoIterator<Item = (f64, f64, f64)>) {
        let room = self.all[self.count..].iter_mut();
        for (mode, (ratio, level, seconds)) in room.zip(parts) {
            *mode = Mode {
                ratio,
                level,
                seconds,
                partial: self.partials,
            };
            self.count += 1;
        }
        self.partials += 1;
    }

    /// Those of a material at a pitch, struck at a place in parts of the length.
    fn set(&mut self, material: Material, own: &[Mode], hertz: f64, place: f64) {
        self.count = 0;
        self.partials = 0;
        // What rings at this pitch, a power of the pitch away from what is known.
        let at = |known: f64, seconds: f64, power: f64| {
            math::max(seconds * math::powf(known / hertz, power), 0.35)
        };
        match material {
            Material::Vibraphone => {
                let first = at(220.0, 14.0, 0.7);
                self.bar(&measured(&VIBRAPHONE, 220.0, hertz), place, 1.5, |ratio| {
                    first / math::powf(ratio, 1.2)
                });
            }
            Material::Marimba => {
                let first = at(164.8, 1.5, 0.64);
                self.bar(&measured(&MARIMBA, 110.0, hertz), place, 1.5, |ratio| {
                    // Wood loses about the same part of an overtone with each cycle.
                    if ratio > 1.0 {
                        math::min(first, CYCLES * 100.0 / (ratio * hertz))
                    } else {
                        first
                    }
                });
            }
            Material::Glockenspiel => {
                let first = at(880.0, 5.5, 0.6);
                self.bar(
                    &measured(&GLOCKENSPIEL, 885.3, hertz),
                    place,
                    1.0,
                    |ratio| first / math::powf(ratio, 0.9),
                );
            }
            Material::TubularBell => {
                let first = at(440.0, 9.0, 0.5);
                for mode in 1_u8..=10 {
                    let odd = f64::from(2 * mode + 1);
                    let ratio = odd * odd / 40.5;
                    let heard = ratio * hertz / (ratio * hertz + 500.0);
                    self.push(
                        ratio,
                        heard * of_bar(usize::from(mode), place),
                        first / math::max(ratio.sqrt(), 1.0),
                    );
                }
            }
            Material::ChurchBell => {
                for (ratio, circles, level) in CHURCH_BELL {
                    let level = level * of_bell(circles, place);
                    // The two halves of a bell are never quite the same.
                    self.push_all([ratio, ratio * 1.000_4].map(|ratio| {
                        let seconds = CYCLES * 1_000.0 / (ratio * hertz);
                        (ratio, level, math::clamp(seconds, 0.35, 30.0))
                    }));
                }
            }
            Material::SmallBell => {
                let first = at(1_312.0, 4.0, 0.5);
                for (index, pair) in SMALL_BELL.into_iter().enumerate() {
                    let circles = if index == 0 { 0.5 } else { 1.5 };
                    // A strike excites one half more than the other, so it never beats to silence.
                    let halves = pair.into_iter().zip([1.0, 0.3]);
                    self.push_all(halves.map(|(partial, share)| {
                        let ratio = partial / SMALL_BELL[0][0];
                        let level = share * of_bell(circles, place) / ratio.sqrt();
                        (ratio, level, first / ratio)
                    }));
                }
            }
            Material::PluckedString => {
                let first = at(110.0, 9.0, 0.45);
                for partial in 1..=64_u8 {
                    let place = f64::from(partial) * place;
                    let ratio = stretched(partial, 0.000_06);
                    let level = math::sin(PI * place).abs() / f64::from(partial);
                    self.push(ratio, level, with_losses(first, 3_000.0, ratio * hertz));
                }
            }
            Material::Piano => self.piano(hertz, place, at(311.1, 14.0, 0.7)),
            Material::Own => {
                self.all[..own.len()].copy_from_slice(own);
                self.count = own.len();
            }
        }
    }

    /// Those of a bar that is struck at a place, above a tube that makes the first one louder.
    fn bar(&mut self, ratios: &[f64], place: f64, tube: f64, seconds: impl Fn(f64) -> f64) {
        for (ratio, mode) in ratios.iter().zip(1..) {
            let tube = if mode == 1 { tube } else { 1.0 };
            self.push(*ratio, tube * of_bar(mode, place), seconds(*ratio));
        }
    }

    /// The strings of a piano. All those of a note first swing together and lose much to the
    /// soundboard. What is left swings against each other, or along the board, and loses little.
    fn piano(&mut self, hertz: f64, place: f64, first: f64) {
        /// Partials for which the second part of the decay is heard.
        const SLOW: u8 = 16;

        let key = 69.0 + math::ratio_to_semitones(hertz / 440.0);
        let stiffness = math::exp(0.092_6 * key - 13.64) + math::exp(-0.084_7 * key - 5.82);
        for partial in 1..=64_u8 {
            let ratio = stretched(partial, stiffness);
            let here = ratio * hertz;
            // The soundboard is too small for the lowest partials.
            let board = here * here / (here * here + 90.0 * 90.0);
            let level = board * math::sin(PI * place * f64::from(partial)).abs();
            let fast = (ratio, level, with_losses(first, 2_000.0, here));
            if partial > SLOW {
                self.push_all([fast]);
                continue;
            }
            // As far as the strings are out of tune with each other.
            let slow = (
                ratio * 1.000_4,
                0.13 * level,
                with_losses(4.0 * first, 5_000.0, here),
            );
            // Every other partial goes to the other side.
            self.push_all(if partial % 2 == 1 {
                [fast, slow]
            } else {
                [slow, fast]
            });
        }
    }
}

/// The cycles in which a mode falls by 60 dB, for each unit of its quality: ln(1,000) / pi.
const CYCLES: f64 = 2.198_806_796;

/// Overtones of rosewood marimba bars at 110, 220, 440 and 880 Hz, as measured for the thesis
/// "Acoustics of Bar Percussion Instruments" (Ohio State University, 1970). It has none for the last
/// places of the higher bars, where these numbers go on as those before.
const MARIMBA: [[f64; 5]; 4] = [
    [1.0, 4.03, 10.07, 17.90, 26.0],
    [1.0, 4.01, 10.00, 16.86, 25.15],
    [1.0, 4.04, 9.14, 15.0, 22.0],
    [1.0, 3.32, 6.43, 10.3, 15.0],
];
/// The same of aluminium vibraphone bars at 220, 440 and 880 Hz.
const VIBRAPHONE: [[f64; 5]; 3] = [
    [1.0, 4.01, 10.55, 17.33, 25.6],
    [1.0, 4.02, 9.11, 13.88, 20.08],
    [1.0, 3.79, 7.40, 11.56, 16.5],
];
/// The same of steel glockenspiel bars at 885, 1,777 and 3,552 Hz.
const GLOCKENSPIEL: [[f64; 5]; 3] = [
    [1.0, 2.72, 5.29, 8.64, 12.68],
    [1.0, 2.69, 5.11, 8.25, 12.0],
    [1.0, 2.62, 4.91, 7.8, 11.2],
];
/// A tuned church bell: the ratio, half a wave for each circle around the bell that stands still, and
/// the level.
const CHURCH_BELL: [(f64, f64, f64); 10] = [
    (0.5, 0.5, 0.5),
    (1.0, 1.5, 0.8),
    (1.2, 0.5, 1.0),
    (1.5, 1.5, 0.35),
    (2.0, 1.5, 1.2),
    (2.5, 1.5, 0.4),
    (2.67, 1.5, 0.35),
    (3.0, 1.5, 0.9),
    (4.0, 1.5, 0.8),
    (5.33, 1.5, 0.5),
];
/// The partials of a small handbell in hertz, in pairs.
const SMALL_BELL: [[f64; 2]; 10] = [
    [1_312.0, 1_314.5],
    [2_353.3, 2_362.9],
    [3_306.5, 3_309.4],
    [3_923.8, 3_928.2],
    [4_966.6, 4_993.7],
    [5_994.4, 6_003.0],
    [6_598.9, 6_619.7],
    [7_753.2, 7_971.7],
    [8_413.1, 8_453.3],
    [9_292.4, 9_305.2],
];

/// The ratios at a pitch, from those of bars that are an octave apart.
fn measured<const N: usize>(bars: &[[f64; N]], lowest: f64, hertz: f64) -> [f64; N] {
    let last = bars.len() - 1;
    let place = math::clamp(math::log2(hertz / lowest), 0.0, number(last));
    let below = (0..last)
        .rev()
        .find(|bar| number(*bar) <= place)
        .unwrap_or(0);
    let part = place - number(below);
    std::array::from_fn(|mode| {
        let (low, high) = (bars[below][mode], bars[last.min(below + 1)][mode]);
        low + (high - low) * part
    })
}

/// How far a mode of a bar that is free at both ends moves at a place, against its end.
fn of_bar(mode: usize, place: f64) -> f64 {
    let angle = if mode == 1 {
        4.730
    } else {
        (number(mode) + 0.5) * PI
    };
    let angle = angle * place;
    0.5 * (math::cos(angle) - math::sin(angle) + math::exp(-angle)).abs()
}

/// How far a mode of a bell moves on the way from the rim to the top, against the rim.
fn of_bell(half_waves: f64, place: f64) -> f64 {
    math::cos(PI * half_waves * place).abs()
}

/// The ratio of a partial of a string that is stiff, by the inharmonicity of its material and size.
fn stretched(partial: u8, stiffness: f64) -> f64 {
    let partial = f64::from(partial);
    partial * ((1.0 + stiffness * partial * partial) / (1.0 + stiffness)).sqrt()
}

/// The time of a partial from what the body takes away, and what the string itself loses with each
/// cycle, by its quality.
fn with_losses(natural: f64, quality: f64, hertz: f64) -> f64 {
    seconds(natural, hertz / (CYCLES * quality))
}

/// Bells, mallets, plucked strings and a simple piano, made of partials that decay.
///
/// Every note is struck anew and rings until it has decayed, also while it is held. When it ends, it
/// is damped. When there are too many notes, the quietest of those that have ended gives way.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Struck;

/// The settings of a [`Struck`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
    partials: Option<DataId>,
}

impl NodeType for Struck {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays bells, mallets, plucked strings and a simple piano."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let voices = Description::whole(
            VOICES,
            "How many notes ring at once before the quietest one that has ended makes room.",
            1..=64,
            24,
        )?;
        let partials = Description::data(
            PARTIALS,
            "Tones of your own, for a bell or a string that is not among the materials.",
            Content::Numbers {
                meaning:
                    "for each partial its pitch as a multiple of the note, its level as a gain, \
                          and the seconds in which it falls by 60 dB"
                        .to_owned(),
            },
        );
        Ok(Descriptions::settings([voices, partials])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let partials = settings.by_name(PARTIALS.name(), 0);
        Ok(Settings {
            voices: settings.get(VOICES)?,
            partials: partials.map(|_| settings.get(PARTIALS)).transpose()?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_audio_output(
                OUT,
                "The sound of all notes, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters(settings)?)?))
    }
}

/// The descriptions of all parameters.
fn parameters(settings: &Settings) -> Result<[Description; 13], NodeError> {
    let material = if settings.partials.is_some() {
        Material::Own
    } else {
        Material::default()
    };
    let share = |key, text, default| {
        Description::number(key, text, Ratio(0.0)..=Ratio(1.0), Ratio(default))?
            .in_steps_of(Ratio(0.01))
    };
    let level = |key, text| {
        let levels = Decibels(f64::NEG_INFINITY)..=Decibels(12.0);
        Description::number(key, text, levels, Decibels(0.0))?.in_steps_of(Decibels(0.1))
    };
    let interval = |key, text, most: f64| {
        let intervals = Semitones(-most)..=Semitones(most);
        Description::number(key, text, intervals, Semitones(0.0))?.in_steps_of(Semitones(0.01))
    };
    Ok([
        Description::choice(
            MATERIAL,
            "What is struck, for the notes that start from now on.",
            material,
        )?,
        share(
            HARDNESS,
            "More strikes with something harder, which sounds brighter, and half is usual for the \
             material.",
            0.5,
        )?,
        share(
            PLACE,
            "Less strikes nearer to the edge, which sounds thinner, and more nearer to the middle, \
             which sounds rounder or hollow.",
            0.5,
        )?,
        level(
            NOISE,
            "How loud the knock of the strike is, where 0 is usual for the material.",
        )?,
        Description::number(
            DECAY,
            "How long notes ring, as a multiple of what is natural for the material.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?,
        share(
            DAMPING,
            "More stops a note sooner after its end, none lets it ring on, and half is usual for \
             the material.",
            0.5,
        )?,
        interval(TUNING, "Moves all notes up or down.", 24.0)?,
        interval(
            STRETCH,
            "How much wider than pure each octave is, where 0.03 is about that of a piano.",
            0.5,
        )?,
        share(
            VELOCITY,
            "More makes soft notes quieter and darker than hard ones, and at 0 all are the same.",
            1.0,
        )?,
        share(
            PRESSURE,
            "How firmly pressing a key down further damps its note, as a hand on the bar does.",
            1.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes it brighter or darker while it rings.",
            1.0,
        )?,
        share(
            WIDTH,
            "More spreads low and high notes further to the left and to the right, and 0 is mono.",
            0.5,
        )?,
        level(LEVEL, "How loud the instrument is.")?,
    ])
}

impl<S: Sample> MakeNode<S> for Struck {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let own = match settings.partials {
            Some(id) => own(&*start.data(id)?)?,
            None => Box::default(),
        };
        let voices = Voices::new(settings.voices as usize, rate, step);
        let memory = vec![S::ZERO; step.samples()].into_boxed_slice();
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                material: start.place(MATERIAL)?,
                hardness: start.place(HARDNESS)?,
                place: start.place(PLACE)?,
                noise: start.place(NOISE)?,
                decay: start.place(DECAY)?,
                damping: start.place(DAMPING)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                width: start.place(WIDTH)?,
                level: start.place(LEVEL)?,
            },
            sounds: Sounds {
                step,
                own,
                fades: Fades::new(rate, step),
                all: (0..voices.places())
                    .map(|_| Sound::new(rate, step))
                    .collect(),
                tails: [Tail::new(rate), Tail::new(rate)],
                memory: [(); 4].map(|()| memory.clone()),
            },
            now: Now::default(),
            voices,
        })
    }
}

/// The partials of an application.
fn own(data: &Data) -> Result<Box<[Mode]>, NodeError> {
    let refused = |reason: String| NodeError::refused(PARTIALS, reason);
    let Data::Numbers(numbers) = data else {
        return Err(refused("they are no list of numbers".to_owned()));
    };
    if numbers.len() % 3 != 0 {
        let count = numbers.len();
        return Err(refused(format!("{count} numbers are not three for each")));
    }
    if numbers.len() > 3 * MOST {
        let count = numbers.len() / 3;
        return Err(refused(format!("{count} are more than {MOST}")));
    }
    let modes = numbers.chunks_exact(3).enumerate().map(|(index, three)| {
        let [ratio, level, seconds] = [three[0], three[1], three[2]];
        let is_right = [ratio, seconds]
            .iter()
            .all(|one| *one > 0.0 && one.is_finite());
        if !is_right || !(0.0..=1e6).contains(&level) {
            return Err(refused(format!(
                "partial {index} has {ratio}, {level} and {seconds}, which has to be a pitch above \
                 0, a level from 0 to 1,000,000 and a time above 0"
            )));
        }
        Ok(Mode {
            ratio,
            level,
            seconds,
            partial: index,
        })
    });
    modes.collect()
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    material: Place<Material>,
    hardness: Place<Ratio>,
    place: Place<Ratio>,
    noise: Place<Decibels>,
    decay: Place<Plain>,
    damping: Place<Ratio>,
    tuning: Place<Semitones>,
    stretch: Place<Semitones>,
    velocity: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
    width: Place<Ratio>,
    level: Place<Decibels>,
}

/// The values of the parameters at the end of a control step.
#[derive(Debug, Default, Clone, Copy)]
struct Now {
    material: Material,
    hardness: f64,
    place: f64,
    noise: f64,
    decay: f64,
    damping: f64,
    tuning: f64,
    stretch: f64,
    velocity: f64,
    pressure: f64,
    timbre: f64,
}

impl Places {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>) -> Now {
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        Now {
            material: controls.parameter(self.material).now,
            hardness: share(self.hardness),
            place: share(self.place),
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            decay: controls.parameter(self.decay).now.0,
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
            pressure: share(self.pressure),
            timbre: share(self.timbre),
        }
    }
}

/// What moves all partials of a note.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Motion {
    hertz: f64,
    /// How long it rings, as a multiple of what is natural.
    decay: f64,
    /// The part of 60 dB that a hand or a damper takes away in a second.
    damped: f64,
    /// By how many octaves of level each octave of pitch is raised.
    tilt: f64,
    gain: f64,
}

impl Motion {
    fn tone(&self, mode: &Mode) -> Tone {
        let hertz = mode.ratio * self.hertz;
        // Soft dampers take away the highs first.
        let damped = self.damped * (1.0 + hertz / 4_000.0);
        Tone {
            hertz,
            seconds: seconds(mode.seconds * self.decay, damped),
            gain: self.gain * tilted(mode.ratio, self.tilt) * audible(hertz),
        }
    }
}

/// The sound of one note.
#[derive(Debug)]
struct Sound<S> {
    modes: Modes,
    /// Every other partial, so that they can spread between left and right.
    halves: [Partials<S>; 2],
    /// Where these are, from -1 at the left to 1 at the right.
    sides: [f64; 2],
    burst: Burst,
    /// The note as it was when the partials last followed it.
    note: Option<Note>,
    motion: Motion,
    /// Its pitch at the strike in hertz.
    struck: f64,
    /// Semitones by which the stretch of the tuning moves the note.
    stretched: f64,
    /// How long it rings after its end if damping is as usual, and whether it has ended.
    release: f64,
    is_released: bool,
    /// Whether it still has to be struck.
    waits: bool,
    /// Fades once the note has given way.
    fade: Option<Envelope>,
}

impl<S: Sample> Sound<S> {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            modes: Modes::new(),
            halves: [(); 2].map(|()| Partials::new(MOST / 2, rate, step)),
            sides: [0.0; 2],
            burst: Burst::new(rate, step),
            note: None,
            motion: Motion::default(),
            struck: 0.0,
            stretched: 0.0,
            release: 0.0,
            is_released: false,
            waits: false,
            fade: None,
        }
    }

    /// Starts a note at a sample.
    fn strike(&mut self, note: &Note, own: &[Mode], now: &Now, sample: u64) {
        let key = note.pitch(sample).semitones();
        self.stretched = now.stretch * (key - 69.0) / 12.0;
        let hertz = self.hertz(note, now, sample);
        // Far below and above what can be heard, a note is made like the last one that can.
        self.struck = math::clamp(hertz, 16.0, 16_000.0);
        let motion = self.motion_of(note, now, sample);
        let hertz = self.struck;
        let character = now.material.character(hertz);
        self.release = character.release;

        let [edge, usual, middle] = character.places;
        let place = if now.place < 0.5 {
            edge + (usual - edge) * 2.0 * now.place
        } else {
            usual + (middle - usual) * (2.0 * now.place - 1.0)
        };
        self.modes.set(now.material, own, hertz, place);

        // A harder mallet, and a harder strike, leave sooner, and so excite more highs.
        let velocity = note.velocity().get();
        let harder = 5.0 * (now.hardness - 0.5) + 3.0 * now.velocity * (velocity - 0.7);
        let contact = character.contact * math::exp2(harder);
        let excited =
            |hertz: f64, contact: f64| 1.0 / (1.0 + (hertz / contact) * (hertz / contact));
        // The parts of a partial add up at the strike.
        let (mut power, mut latest) = (0.0, (0, 0.0));
        for mode in &mut self.modes.all[..self.modes.count] {
            let audible = audible(mode.ratio * motion.hertz);
            let hertz = mode.ratio * hertz;
            if audible == 0.0 {
                // It does not come back, and costs nothing.
                mode.level = 0.0;
                continue;
            }
            mode.level *= excited(hertz, contact);
            if now.material == Material::Own {
                // Its levels already are those of the usual mallet.
                mode.level /= excited(hertz, character.contact);
            }
            let loud = mode.level * audible * heard(hertz);
            if mode.partial != latest.0 {
                power += latest.1 * latest.1;
                latest = (mode.partial, 0.0);
            }
            latest.1 += loud;
        }
        power += latest.1 * latest.1;
        // Whatever is struck, and wherever, a note is about as loud.
        let level = LOUD * math::powf(velocity, 1.6 * now.velocity);
        let gain = if power > 0.0 {
            level * (2.0 / power).sqrt()
        } else {
            0.0
        };
        self.motion = motion;
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = self.modes.get().iter().skip(half).step_by(2);
            partials.strike(modes.map(|mode| Partial {
                tone: motion.tone(mode),
                level: gain * mode.level,
                phase: phase(mode.partial),
            }));
        }
        let [low, high] = character.band;
        let brighter = math::clamp(math::exp2(0.5 * harder), 0.5, 2.0);
        let band = [low, high * brighter];
        self.burst.strike(
            key_of(note, sample),
            &Blow {
                band,
                rise: 0.000_1,
                fall: character.knock,
                level: level * now.noise * character.noise,
                strokes: Strokes::NONE,
            },
            band,
        );
        let place = math::clamp((key - 60.0) / 40.0, -1.0, 1.0);
        self.sides = [0.65 * place - 0.35, 0.65 * place + 0.35];
        self.note = Some(*note);
    }

    /// What moves the partials at a sample.
    fn motion_of(&self, note: &Note, now: &Now, sample: u64) -> Motion {
        let hertz = self.hertz(note, now, sample);
        let pressure = now.pressure * note.pressure(sample).get();
        let released = if self.is_released {
            damped(now.damping, self.release)
        } else {
            0.0
        };
        Motion {
            hertz,
            decay: now.decay,
            damped: released + pressed(pressure),
            tilt: now.timbre * 2.0 * (note.timbre(sample).get() - 0.5),
            // A bend to where the ear hears more makes it no louder.
            gain: math::min(heard(self.struck) / heard(hertz), 1.0),
        }
    }

    fn hertz(&self, note: &Note, now: &Now, sample: u64) -> f64 {
        let pitch = note.pitch(sample).semitones() + now.tuning + self.stretched;
        440.0 * math::semitones_to_ratio(pitch - 69.0)
    }

    /// Lets the partials go where the note and the parameters are at a sample, a control step from
    /// the next one.
    fn follow(&mut self, note: &Note, now: &Now, sample: u64) {
        let motion = self.motion_of(note, now, sample);
        self.note = Some(*note);
        if motion == self.motion {
            return;
        }
        self.motion = motion;
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = self.modes.get().iter().skip(half).step_by(2);
            partials.go_to(modes.map(|mode| motion.tone(mode)));
        }
    }

    /// Adds the next samples to the middle, and to what the sides differ from it by.
    fn add_to(&mut self, fades: &Fades, memory: [&mut [S]; 4]) {
        let [middle, side, part, other] = memory;
        let halves = self.halves.iter_mut().zip(self.sides);
        for (half, (partials, place)) in halves.enumerate() {
            part.fill(S::ZERO);
            partials.add_to(part);
            if half == 0 {
                self.burst.add_to(part, other);
            }
            if let Some(fade) = &self.fade {
                // Both halves fade alike, and the state goes on after the last one.
                let mut fade = *fade;
                fades.process(&mut fade, part, other);
                if half == 1 {
                    self.fade = Some(fade);
                }
            }
            let place = S::from_f64(place);
            for ((middle, side), sample) in middle.iter_mut().zip(&mut *side).zip(&*part) {
                *middle += *sample;
                *side += *sample * place;
            }
        }
    }

    fn is_faded(&self) -> bool {
        self.fade.is_some_and(|fade| fade.is_over())
    }

    /// Ends a control step, and tells whether nothing is left of the note.
    fn end_step(&mut self) -> bool {
        let [one, other] = &mut self.halves;
        let parts: &mut [&mut dyn Memory] = &mut [one, other, &mut self.burst];
        parts.end_step() || self.is_faded()
    }

    /// How loud it is, to find out which note gives way.
    fn level(&self) -> f64 {
        if self.waits {
            // It is about to be struck, and nothing is louder.
            return f64::INFINITY;
        }
        let [one, other] = self.halves.each_ref().map(Partials::level);
        let faded = self.fade.map_or(1.0, |fade| fade.level());
        faded * (one * one + other * other).sqrt()
    }
}

/// How much of 60 dB a damper takes away in a second, if it usually takes `usual` seconds for them.
fn damped(damping: f64, usual: f64) -> f64 {
    /// The same for the firmest one.
    const FIRMEST: f64 = 0.04;

    let twice = 2.0 * damping;
    if twice <= 1.0 {
        twice * twice * twice / usual
    } else {
        math::powf(usual, twice - 2.0) * math::powf(FIRMEST, 1.0 - twice)
    }
}

/// The sound of all notes, and what is needed to compute it.
#[derive(Debug)]
struct Sounds<S> {
    step: ControlStep,
    own: Box<[Mode]>,
    all: Box<[Sound<S>]>,
    fades: Fades,
    /// The ends of notes that lost their place in a flood, for the middle and the side.
    tails: [Tail<S>; 2],
    /// Memory for a control step: the middle, the side, and two more.
    memory: [Box<[S]>; 4],
}

impl<S: Sample> Sounds<S> {
    fn act(&mut self, action: VoiceAction) {
        match action {
            VoiceAction::Start { place, .. } => {
                let sound = &mut self.all[place];
                sound.waits = true;
                sound.is_released = false;
                sound.fade = None;
            }
            VoiceAction::Drop { place } => self.all[place].waits = false,
            VoiceAction::Release { place, .. } => {
                self.all[place].is_released = true;
                // So that it follows.
                self.all[place].note = None;
            }
            VoiceAction::Move { from, to } => {
                self.all.swap(from, to);
                self.all[to].fade = Some(self.fades.begin());
            }
            VoiceAction::Finish { place, .. } => self.finish(place),
            // There is no legato.
            VoiceAction::Continue { .. } => {}
        }
    }

    /// Computes the rest of a fade.
    fn finish(&mut self, place: usize) {
        let sound = &mut self.all[place];
        let mut later = 0;
        while sound.fade.is_some_and(|fade| !fade.is_over()) {
            let [middle, side, part, other] = &mut self.memory;
            middle.fill(S::ZERO);
            side.fill(S::ZERO);
            sound.add_to(&self.fades, [&mut *middle, &mut *side, part, other]);
            for (tail, sum) in self.tails.iter_mut().zip([middle, side]) {
                tail.add(later, sum);
            }
            later += self.step.samples();
        }
    }
}

/// A [`Struck`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    now: Now,
    voices: Voices,
    sounds: Sounds<S>,
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, sample: u64, events: &[NoteEvent]) {
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            |sounds, place| sounds.all[place].level(),
            Sounds::act,
        );
        let step = self.sounds.step;
        // Strikes wait until all events are heard. So notes that give way at the very sample at which
        // they begin cost nothing, and changes at that sample hold from the start.
        for (place, voice) in self.voices.sounding() {
            let sound = &mut self.sounds.all[place];
            let is_struck = std::mem::take(&mut sound.waits);
            if is_struck {
                sound.strike(voice.note(), &self.sounds.own, &self.now, sample);
            }
            if is_struck || sound.note.as_ref() != Some(voice.note()) {
                sound.follow(voice.note(), &self.now, sample + step.samples() as u64);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls);
        let end = controls.sample() + self.sounds.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            self.sounds.all[place].follow(voice.note(), &self.now, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(piece.sample(), piece.notes());
            }
            let frames = piece.frames();
            let sounds = &mut self.sounds;
            let [middle, side, part, other] = &mut sounds.memory;
            let [middle, side] = [middle, side].map(|sum| &mut sum[..frames]);
            middle.fill(S::ZERO);
            side.fill(S::ZERO);
            for (place, _) in self.voices.sounding() {
                let memory = [
                    &mut *middle,
                    &mut *side,
                    &mut part[..frames],
                    &mut other[..frames],
                ];
                sounds.all[place].add_to(&sounds.fades, memory);
            }
            let [tail, side_tail] = &mut sounds.tails;
            tail.add_to(middle);
            side_tail.add_to(side);

            let [widths, levels] = [part, other].map(|line| &mut line[..frames]);
            piece.write_line(piece.parameter(self.places.width), widths);
            piece.write_line(piece.parameter(self.places.level), levels);
            for (side, (width, level)) in side.iter_mut().zip(widths.iter().zip(&*levels)) {
                *side *= *width * *level;
            }
            for (middle, level) in middle.iter_mut().zip(&*levels) {
                *middle *= *level;
            }
            let mut output = piece.output(self.output);
            let [left, right] = output.channel_array_mut().expect("it is stereo");
            for ((left, right), (middle, side)) in
                left.iter_mut().zip(right).zip(middle.iter().zip(&*side))
            {
                *left = *middle - *side;
                *right = *middle + *side;
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        let mut is_silent = true;
        for place in 0..self.voices.places() {
            if self.voices.voice(place).is_none() {
                continue;
            }
            if self.sounds.all[place].end_step() {
                self.voices.free(place);
            } else {
                is_silent = false;
            }
        }
        activity(self.sounds.tails.end_step() && is_silent)
    }
}

//! An instrument that is struck or plucked: bells, mallets, strings.
//!
//! It has materials to choose from. Partials can also be given one by one, and then move from note to note
//! as other parameters do. [`Key::at`] says which one is meant, counted from 0:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Decibels, Plain, Seconds};
//! # use tonemill_nodes::struck::{self, Material};
//! // A tone, and a softer one above it that fades sooner.
//! let bell = NodeSpec::new(struck::NAME)
//!     .with_value(struck::MATERIAL, Material::Own)
//!     .with_value(struck::PARTIAL_LEVEL.at(0), Decibels(0.0))
//!     .with_value(struck::PARTIAL_PITCH.at(1), Plain(2.76))
//!     .with_value(struck::PARTIAL_LEVEL.at(1), Decibels(-9.0))
//!     .with_value(struck::PARTIAL_DECAY.at(1), Seconds(0.7));
//! ```

use tonemill_core::chance::Chance;
use tonemill_core::data::{Content, Data, DataId};
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, ParameterType, Values};
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{
    Chord, ControlStep, Flicks, Layout, Note, NoteAction, NoteEvent, Sample, SampleRate, math,
};

mod materials;
mod modes;
#[cfg(feature = "presets")]
mod presets;

use self::modes::{Harmony, Mode, Modes, OneByOne, Own, Second};
use crate::choices::names;
pub use crate::common::{NOTES, OUT};
use crate::common::{level, ratio, semitones};
use crate::strike::{
    Loudness, Strike, Strikes, USUAL, audible, counted, phase, pressed, seconds, spread, strength,
};
use crate::tools::{
    Blow, Burst, Memory, Partial, Partials, Playing, Strokes, TIMES, Tone, VoiceAction, Voices,
    number, whole,
};

/// The name of the type.
pub const NAME: &str = "struck";
/// The setting for how many notes ring at once, from 1 to 64. It begins at 24.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for up to 80 partials of the application, made with [`OwnPartial::data`]. With them,
/// [`MATERIAL`] begins at [`Material::Own`]. For partials that can move while the instrument plays, there is
/// [`PARTIAL_LEVEL`].
pub const PARTIALS: Key<DataId> = Key::new("partials");
/// The setting for how slowly the partials of [`PARTIALS`] build up after the strike, as the highs of a
/// gong do: for each of them in their order the seconds in which 63% of it have come, as
/// [`Data::Numbers`]. Those beyond the end of the list are there at once, as with 0. A partial that falls
/// before it has built up stays quiet, also when a short [`DECAY`] makes it fall sooner. [`SWELL`] makes
/// all of these times shorter.
pub const RISES: Key<DataId> = Key::new("rises");
/// The parameter for what is struck, for the notes that start from then on.
pub const MATERIAL: Key<Material> = Key::new("material");
/// The parameters for the pitch of each of 16 partials of [`Material::Own`], as a multiple of that of the
/// note, from 0.25 to 64, for the notes that start from then on. They begin at 1 to 16, which are the
/// harmonics. The partial is heard once its [`PARTIAL_LEVEL`] is above silence.
pub const PARTIAL_PITCH: Key<Plain> = Key::new("partial pitch");
/// The parameters for the level of each of these partials, from silence, where all begin, to 0 dB, for the
/// notes that start from then on.
///
/// They sound only with [`MATERIAL`] at [`Material::Own`], together with those of [`PARTIALS`] if there are
/// any, where 0 dB is as loud as a level of 1. Only the differences count, as a note is always about equally
/// loud. A note keeps the partials of its strike, so while the parameters move, one instrument turns into
/// another from note to note.
pub const PARTIAL_LEVEL: Key<Decibels> = Key::new("partial level");
/// The parameters for the time in which each of these partials falls by 60 dB, from 0.01 to 100 seconds, for
/// the notes that start from then on. They begin at 2.
pub const PARTIAL_DECAY: Key<Seconds> = Key::new("partial decay");
/// The parameter for whether partials move to the notes of the chord, for the notes that start from then on.
/// It begins as [`PartialTuning::Natural`].
pub const PARTIAL_TUNING: Key<PartialTuning> = Key::new("partial tuning");
/// The parameter for how far a weak second tone lies above each of the first four partials, from 0, where it
/// begins and there is none, to 5 Hz, for the notes that start from then on. Of [`Material::Own`], those of
/// [`PARTIALS`] come first, and silent ones count as well.
///
/// This is about how often the note sways in a second, in every register alike, and each partial has a pace
/// of its own. From 1 Hz on it trembles. The partials of bells are such pairs already, and stay as they are.
pub const DETUNE: Key<Hertz> = Key::new("detune");
/// The parameter for the time in which the second tones of [`DETUNE`] come after the strike, from 0, where it
/// begins and they are there at once, to 30 seconds, for the notes that start from then on. By then 63% of
/// them are there, so a note begins still and opens.
pub const DETUNE_TIME: Key<Seconds> = Key::new("detune time");
/// The parameter for how the second tones of [`DETUNE`] sway a note, from louder and softer at 0, where it
/// begins, to left and right at 1, for the notes that start from then on. It takes some [`WIDTH`] to hear that.
pub const DETUNE_WIDTH: Key<Ratio> = Key::new("detune width");
/// The parameter for how hard the mallet is, from something like felt at 0 to metal at 1, for the notes
/// that start from then on. It begins at 0.5, as is usual for the material.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
/// The parameter for the place that is struck, from 0 at the edge to 1 in the middle, for the notes that
/// start from then on. It begins at 0.5, as is usual for the material. [`Material::Own`] has no places.
pub const PLACE: Key<Ratio> = Key::new("place");
/// The parameter for the noise of the strike, from silence to 12 dB, for the notes that start from then
/// on. It begins at 0, as is usual for the material.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for the time in which the tone of a note comes, from 0, where it begins, to 5 seconds, for
/// the notes that start from then on. The knock is there at once, and partials fall from the strike on, so
/// those that are short are hardly heard after a long attack.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for how slowly the partials with [`RISES`] build up, from all at once at 0 to as slowly as
/// these say at 1, for the notes that start from then on. The times go with its square, so 0.5 makes a
/// quarter of them. All partials get louder by what a note loses to the build-up, so that it is about as
/// loud over its whole length. One that is held only for a moment gets softer. Without such times it does
/// nothing. It begins at 1.
pub const SWELL: Key<Ratio> = Key::new("swell");
/// The parameter for how long notes ring, from 0.1 to 4 times as long as is natural. It begins at 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for how much sooner high notes fade than low ones, around the A at 440 Hz and on top of what
/// is natural for the material, for the notes that start from then on. At 0, where it begins, nothing is
/// added, and at 1 a note rings half as long as the one an octave below.
pub const KEY_TO_DECAY: Key<Ratio> = Key::new("key to decay");
/// The parameter for the frequency above which partials get weaker, by 12 dB with each octave, from 20 to
/// 40,000 Hz, where it begins and nothing is cut. It moves what rings as well.
///
/// Partials up to the pitch of the note stay, so a low cut makes most notes darker and only a little softer.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how firmly a note is damped when it ends, from 0 to 1. It begins at 0.5, as is
/// usual for the material.
pub const DAMPING: Key<Ratio> = Key::new("damping");
/// The parameter for the tuning, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how much wider than pure an octave is, from -0.5 to 0.5 semitones, counted from
/// the A at 440 Hz. It begins at 0.
pub const STRETCH: Key<Semitones> = Key::new("stretch");
/// The parameter for how much velocity changes level and brightness, from 0 to 1, for the notes that
/// start from then on. It begins at 1.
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

/// A partial of an application, for [`PARTIALS`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnPartial {
    /// Its pitch as a multiple of that of the note, above 0.
    pub ratio: f64,
    /// Its level as a gain, from 0 to 1,000,000. Only how it compares to the others matters.
    pub level: f64,
    /// The seconds in which it falls by 60 dB, above 0. More than 1,000,000 count as that, which is as
    /// good as endless.
    pub seconds: f64,
}

impl OwnPartial {
    /// The data for a list of them: the three numbers of each, in the order of the fields.
    #[must_use]
    pub fn data(partials: &[Self]) -> Data {
        let numbers = partials
            .iter()
            .flat_map(|partial| [partial.ratio, partial.level, partial.seconds]);
        Data::Numbers(numbers.collect())
    }
}

/// The most partials of the setting.
const MOST: usize = 80;
/// The partials of the parameters.
const MOVING: usize = 16;
/// How many partials [`DETUNE`] gives a second tone.
const DETUNED: usize = 4;
/// The most sines of a note, but for the opposites of those that build up or lean to a side.
const ROOM: usize = MOST + MOVING + DETUNED;
/// How many opposites each second tone may have in each half of a note.
const OPPOSITES: usize = 3;
/// The highest [`HIGH_CUT`], at which nothing is cut.
const OPEN: f64 = 40_000.0;
/// The mean level of a note at full velocity. It moves the whole instrument, so that chords have room
/// below full scale.
const LOUD: f64 = 0.08;

/// What is struck, with the mallet or pick that is usual for it.
///
/// The pitches of partials are those of real instruments, and so is how they change from low notes to
/// high ones. How long they ring follows what is known of the losses in each material.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Material {
    /// A bar of aluminium above a tube, with overtones two octaves and more than three octaves up.
    #[default]
    Vibraphone,
    /// A bar of rosewood above a tube, tuned as that of a vibraphone. High notes are short.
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
    /// The partials of the setting [`PARTIALS`] and those of the parameters [`PARTIAL_PITCH`],
    /// [`PARTIAL_LEVEL`] and [`PARTIAL_DECAY`], all together. Without any of them only the knock is heard.
    ///
    /// They are as loud as given if the [`HARDNESS`] is usual and the velocity 0.7. Harder and faster strikes
    /// raise the highs. [`DECAY`] and [`KEY_TO_DECAY`] change how long they ring. [`RISES`] are for those of
    /// the setting only, and the others are there at once.
    Own,
}

/// Where the partials of a note lie.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PartialTuning {
    /// Where the material or the application has them.
    #[default]
    Natural,
    /// On the notes of the chord in the note signal, so that a bell suits the harmony. On the root of a major
    /// chord its third is a major one, and on that of a minor chord a minor one.
    ///
    /// This moves the partials between the note and five times its pitch that are no whole multiple of it.
    /// Each goes to the nearest note of the chord that is not too close to another partial, or to an octave
    /// of the note itself. For one that still rings when the next chord begins, only notes that both have
    /// count. The strike settles this, so nothing that rings ever glides. Before the first chord nothing
    /// moves.
    Chord,
}

names! {
    Material {
        Vibraphone: "vibraphone",
        Marimba: "marimba",
        Glockenspiel: "glockenspiel",
        TubularBell: "tubular bell",
        ChurchBell: "church bell",
        SmallBell: "small bell",
        PluckedString: "plucked string",
        Own: "own",
    }
    PartialTuning {
        Natural: "natural",
        Chord: "chord",
    }
}

/// Bells, mallets and plucked strings, made of partials that decay.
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
    rises: Option<DataId>,
}

impl NodeType for Struck {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays bells, mallets and plucked strings."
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
        let rises = Description::data(
            RISES,
            "How slowly your own tones build up after the strike, as the highs of a gong do.",
            Content::Numbers {
                meaning:
                    "for each partial the seconds in which 63% of it have come, or 0 for at once"
                        .to_owned(),
            },
        );
        Ok(Descriptions::settings([voices, partials, rises])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let data = |key: Key<DataId>| {
            let data = settings.by_name(key.name(), 0);
            data.map(|_| settings.get(key)).transpose()
        };
        Ok(Settings {
            voices: settings.get(VOICES)?,
            partials: data(PARTIALS)?,
            rises: data(RISES)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let all = [body(settings)?, stroke()?, ring()?];
        Ok(NodeDescription::new()
            .with_note_input(
                NOTES,
                "The notes to play, and the chord that partials can be tuned to.",
            )
            .with_audio_output(
                OUT,
                "The sound of all notes, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(all.into_iter().flatten())?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

type Described = Result<Vec<Description>, NodeError>;

fn share(key: Key<Ratio>, text: &'static str, default: f64) -> Result<Description, NodeError> {
    ratio(key, text, [0.0, 1.0], default)
}

/// The parameters for what is struck.
fn body(settings: &Settings) -> Described {
    let material = if settings.partials.is_some() {
        Material::Own
    } else {
        Material::default()
    };
    Ok(vec![
        Description::choice(
            MATERIAL,
            "What is struck, for the notes that start from now on.",
            material,
        )?,
        Description::number(
            PARTIAL_PITCH,
            "The pitch of this tone of your own as a multiple of that of the note, for the material \"own\" \
             and notes that start from then on.",
            Plain(0.25)..=Plain(64.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?
        .repeated_with((1..=MOVING).map(|place| Plain(number(place))))?,
        level(
            PARTIAL_LEVEL,
            "How loud this tone of your own is against the others, for the material \"own\" and notes that \
             start from then on.",
            0.0,
            f64::NEG_INFINITY,
        )?
        .repeated_with([Decibels(f64::NEG_INFINITY); MOVING])?,
        Description::number(
            PARTIAL_DECAY,
            "How long this tone of your own rings, for the material \"own\" and notes that start from then on.",
            Seconds(0.01)..=Seconds(100.0),
            Seconds(2.0),
        )?
        .logarithmic()?
        .in_steps_of(Seconds(0.01))?
        .repeated_with([Seconds(2.0); MOVING])?,
        Description::choice(
            PARTIAL_TUNING,
            "Whether the overtones that are no harmonics stay as they are or move to notes of the chord, \
             for notes that start from then on.",
            PartialTuning::default(),
        )?,
        Description::number(
            DETUNE,
            "How fast each note sways, by a weak second tone beside its first ones, for notes that start \
             from then on.",
            Hertz(0.0)..=Hertz(5.0),
            Hertz(0.0),
        )?
        .in_steps_of(Hertz(0.01))?,
        Description::number(
            DETUNE_TIME,
            "How long after the strike a note takes to sway, for notes that start from then on.",
            Seconds(0.0)..=Seconds(30.0),
            Seconds(0.0),
        )?
        .in_steps_of(Seconds(0.01))?,
        share(
            DETUNE_WIDTH,
            "Whether the detune sways notes in their level or from side to side, for notes that start from \
             then on.",
            0.0,
        )?,
    ])
}

/// The parameters for how it is struck.
fn stroke() -> Described {
    Ok(vec![
        share(
            HARDNESS,
            "How hard the strike is, from dull felt to metal that clicks, where half is usual for the \
             material, for notes that start from then on.",
            0.5,
        )?,
        share(
            PLACE,
            "Less strikes nearer to the edge, which sounds thinner, and more nearer to the middle, \
             which sounds rounder or hollow, for notes that start from then on.",
            0.5,
        )?,
        level(
            NOISE,
            "How loud the knock of the strike is, where 0 is usual for the material, for notes that start \
             from then on.",
            12.0,
            0.0,
        )?,
        Description::number(
            ATTACK,
            "How long the tone of a note takes to come after the knock, for notes that start from then on.",
            Seconds(0.0)..=Seconds(5.0),
            Seconds(0.0),
        )?
        .in_steps_of(Seconds(0.001))?,
        share(
            SWELL,
            "How slowly your own tones build up after the strike, from all at once to as slowly as their \
             times say, where half makes a quarter of the times and all tones get louder to make up for \
             what comes later, for notes that start from then on.",
            1.0,
        )?,
    ])
}

/// The parameters for how it rings.
fn ring() -> Described {
    Ok(vec![
        Description::number(
            DECAY,
            "How long notes ring, as a multiple of what is natural for the material.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?,
        share(
            KEY_TO_DECAY,
            "How much sooner high notes fade than low ones, beyond what is natural for the material, for \
             notes that start from then on.",
            0.0,
        )?,
        Description::number(
            HIGH_CUT,
            "Above this frequency partials get weaker, which makes notes darker, and at the top nothing is \
             cut.",
            Hertz(20.0)..=Hertz(OPEN),
            Hertz(OPEN),
        )?
        .logarithmic()?
        .in_steps_of(Hertz(1.0))?,
        share(
            DAMPING,
            "More stops a note sooner after its end, none lets it ring on, and half is usual for \
             the material.",
            0.5,
        )?,
        semitones(
            TUNING,
            "Moves all notes up or down.",
            [-24.0, 24.0],
            0.01,
            0.0,
        )?,
        semitones(
            STRETCH,
            "How much wider than pure each octave is.",
            [-0.5, 0.5],
            0.01,
            0.0,
        )?,
        share(
            VELOCITY,
            "How much quieter and darker soft notes are than hard ones, where 0 makes all the same, for \
             notes that start from then on.",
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
            "How wide each note is, and how far low notes lie to the left and high ones to the right, where 0 is mono.",
            0.5,
        )?,
        level(LEVEL, "How loud the instrument is.", 12.0, 0.0)?,
    ])
}

impl<S: Sample> MakeNode<S> for Struck {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let mut own = match settings.partials {
            Some(id) => own(&*start.data(id)?)?,
            None => Box::default(),
        };
        if let Some(id) = settings.rises {
            let_rise(&mut own, &*start.data(id)?)?;
        }
        // One that builds up is two sines.
        let most = if settings.rises.is_some() {
            2 * ROOM
        } else {
            ROOM
        };
        let most = most + 2 * OPPOSITES * DETUNED;
        let voices = Voices::new(settings.voices as usize, rate, step);
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                material: start.place(MATERIAL)?,
                pitches: places(start, PARTIAL_PITCH)?,
                levels: places(start, PARTIAL_LEVEL)?,
                decays: places(start, PARTIAL_DECAY)?,
                partial_tuning: start.place(PARTIAL_TUNING)?,
                detune: start.place(DETUNE)?,
                detune_time: start.place(DETUNE_TIME)?,
                detune_width: start.place(DETUNE_WIDTH)?,
                hardness: start.place(HARDNESS)?,
                place: start.place(PLACE)?,
                noise: start.place(NOISE)?,
                attack: start.place(ATTACK)?,
                swell: start.place(SWELL)?,
                decay: start.place(DECAY)?,
                key_to_decay: start.place(KEY_TO_DECAY)?,
                high_cut: start.place(HIGH_CUT)?,
                damping: start.place(DAMPING)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                width: start.place(WIDTH)?,
                level: start.place(LEVEL)?,
            },
            sounds: Strikes::new(&voices, rate, step, || Sound::new(most, session)),
            own,
            moving: [SILENT; MOVING],
            chords: None,
            step,
            now: Now::default(),
            voices,
        })
    }
}

/// The places of a parameter that is there for each of the partials that can move.
fn places<T: ParameterType>(
    start: &Start<'_>,
    key: Key<T>,
) -> Result<[Place<T>; MOVING], NodeError> {
    let first = start.place(key.at(0))?;
    let mut places = [first; MOVING];
    for (place, number) in places.iter_mut().zip(0..) {
        *place = start.place(key.at(number))?;
    }
    Ok(places)
}

/// The partials of an application.
fn own(data: &Data) -> Result<Box<[Mode]>, NodeError> {
    /// Nobody hears what falls more slowly than in so many seconds, and with it all energies stay finite.
    const ENDLESS: f64 = 1e6;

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
        Ok(Mode::new(ratio, level, math::min(seconds, ENDLESS), index))
    });
    modes.collect()
}

/// Sets how slowly the partials of an application build up.
fn let_rise(own: &mut [Mode], data: &Data) -> Result<(), NodeError> {
    let refused = |reason: String| NodeError::refused(RISES, reason);
    let Data::Numbers(rises) = data else {
        return Err(refused("they are no list of numbers".to_owned()));
    };
    if rises.len() > own.len() {
        let (count, partials) = (rises.len(), own.len());
        return Err(refused(format!(
            "{count} are more than the {partials} partials"
        )));
    }
    for (index, (mode, rise)) in own.iter_mut().zip(rises).enumerate() {
        if !(*rise >= 0.0 && rise.is_finite()) {
            return Err(refused(format!(
                "partial {index} has {rise}, which has to be a time from 0"
            )));
        }
        mode.rise = *rise;
    }
    Ok(())
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    material: Place<Material>,
    pitches: [Place<Plain>; MOVING],
    levels: [Place<Decibels>; MOVING],
    decays: [Place<Seconds>; MOVING],
    partial_tuning: Place<PartialTuning>,
    detune: Place<Hertz>,
    detune_time: Place<Seconds>,
    detune_width: Place<Ratio>,
    hardness: Place<Ratio>,
    place: Place<Ratio>,
    noise: Place<Decibels>,
    attack: Place<Seconds>,
    swell: Place<Ratio>,
    decay: Place<Plain>,
    key_to_decay: Place<Ratio>,
    high_cut: Place<Hertz>,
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
    partial_tuning: PartialTuning,
    detune: f64,
    detune_time: f64,
    detune_width: f64,
    hardness: f64,
    place: f64,
    noise: f64,
    attack: f64,
    swell: f64,
    decay: f64,
    key_to_decay: f64,
    /// Without end if nothing is cut.
    high_cut: f64,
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
        let high_cut = controls.parameter(self.high_cut).now.0;
        Now {
            material: controls.parameter(self.material).now,
            partial_tuning: controls.parameter(self.partial_tuning).now,
            detune: controls.parameter(self.detune).now.0,
            detune_time: controls.parameter(self.detune_time).now.0,
            detune_width: share(self.detune_width),
            hardness: share(self.hardness),
            place: share(self.place),
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            attack: controls.parameter(self.attack).now.0,
            swell: share(self.swell),
            decay: controls.parameter(self.decay).now.0,
            key_to_decay: share(self.key_to_decay),
            high_cut: if high_cut < OPEN {
                high_cut
            } else {
                f64::INFINITY
            },
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
            pressure: share(self.pressure),
            timbre: share(self.timbre),
        }
    }

    /// The partials of the parameters.
    fn moving<S: Sample>(&self, controls: &Controls<'_, S>) -> [OneByOne; MOVING] {
        std::array::from_fn(|place| OneByOne {
            ratio: controls.parameter(self.pitches[place]).now.0,
            level: controls.parameter(self.levels[place]).now,
            seconds: controls.parameter(self.decays[place]).now.0,
        })
    }
}

/// A sine of a mode. One that builds up is two that begin as opposites, of which one falls faster. One that
/// leans to a side has an opposite in the other half of the note.
#[derive(Debug, Clone, Copy)]
struct Part<'a> {
    mode: &'a Mode,
    /// Its share of the level of the mode.
    share: f64,
    falls_faster: bool,
}

impl Part<'_> {
    fn level(&self) -> f64 {
        self.share * self.mode.level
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
    loudness: Loudness,
    /// The frequency above which partials get weaker.
    high_cut: f64,
}

impl Motion {
    fn tone(&self, part: Part<'_>) -> Tone {
        /// Soft dampers take away the highs first, and at this pitch in hertz twice as fast as the lows. A
        /// lower number makes them softer.
        const FELT: f64 = 4_000.0;

        let mode = part.mode;
        let hertz = mode.ratio * self.hertz;
        let mut damped = self.damped * (1.0 + hertz / FELT);
        if part.falls_faster {
            damped += 1.0 / (TIMES * mode.rise);
        }
        // What others made up for at the strike does not come back in a bend, or the note would leap up.
        let audible = math::min(audible(hertz), mode.most);
        Tone::new(hertz, seconds(mode.seconds * self.decay, damped))
            .with_gain(self.loudness.of(mode.octaves) * audible * self.uncut(hertz))
    }

    /// What the high cut leaves of a frequency, against the pitch of the note. So a high note stays as
    /// loud as a low one, and only its highs go.
    fn uncut(&self, hertz: f64) -> f64 {
        let lost = |hertz: f64| {
            let times = hertz / self.high_cut;
            1.0 + times * times
        };
        math::min(lost(self.hertz) / lost(hertz), 1.0)
    }
}

/// What a note loses by partials that build up, so that it can be made up for.
#[derive(Debug, Default, Clone, Copy)]
struct Swell {
    /// The energy if all were there at once, and as they are.
    at_once: f64,
    slowly: f64,
}

impl Swell {
    /// Adds a partial that is so loud, and rings `longer` than it does by itself.
    fn add(&mut self, loud: f64, mode: &Mode, longer: f64) {
        let energy = loud * loud * mode.seconds * longer;
        self.at_once += energy;
        self.slowly += energy * mode.built_up(longer);
    }

    fn gain(self) -> f64 {
        /// Where hardly anything can build up before it falls, a note stays quieter. More would lift the
        /// little that is left too far.
        const MOST: f64 = 4.0;

        if self.slowly > 0.0 {
            math::min((self.at_once / self.slowly).sqrt(), MOST)
        } else {
            1.0
        }
    }
}

/// The start of a strike that takes time. Whatever strikes a bell pushes for a moment, and the sound is there
/// in full when it has let go. An attack makes this longer.
#[derive(Debug, Default, Clone, Copy)]
struct Push {
    samples: usize,
    passed: usize,
}

impl Push {
    fn new(seconds: f64, rate: SampleRate) -> Self {
        Self {
            samples: whole((seconds * f64::from(rate.hz())).round()),
            passed: 0,
        }
    }

    /// Lets the next samples of a sound begin softly.
    fn process<S: Sample>(self, sound: &mut [S]) {
        let left = self.samples.saturating_sub(self.passed);
        for (sample, place) in sound.iter_mut().take(left).zip(self.passed + 1..) {
            let part = number(place) / number(self.samples + 1);
            *sample *= S::from_f64(part * part * (3.0 - 2.0 * part));
        }
    }
}

/// The sound of one note.
#[derive(Debug)]
struct Sound<S> {
    rate: SampleRate,
    modes: Modes,
    /// Every other partial, so that they can spread between left and right.
    halves: [Partials<S>; 2],
    /// Where these are, from -1 at the left to 1 at the right, and where the note is.
    sides: [f64; 2],
    place: f64,
    burst: Burst,
    push: Push,
    /// The note as it was when the partials last followed it, and whether more than that has changed.
    note: Option<Note>,
    is_stale: bool,
    motion: Motion,
    /// Its pitch at the strike in hertz.
    struck: f64,
    /// Semitones by which the stretch of the tuning moves the note.
    stretched: f64,
    /// How long it rings after its end if damping is as usual, and whether it has ended.
    release: f64,
    is_released: bool,
}

impl<S: Sample> Sound<S> {
    /// One with room for so many sines.
    fn new(most: usize, session: &Session) -> Self {
        let (rate, step) = (session.rate(), session.step());
        let rest_level = session.profile().rest_level();
        let half = |()| Partials::new(most / 2, rate, step).with_rest_level(rest_level);
        Self {
            rate,
            modes: Modes::new(),
            halves: [(); 2].map(half),
            sides: [0.0; 2],
            place: 0.0,
            burst: Burst::new(rate, step),
            push: Push::default(),
            note: None,
            is_stale: false,
            motion: Motion::default(),
            struck: 0.0,
            stretched: 0.0,
            release: 0.0,
            is_released: false,
        }
    }

    /// Starts a note at a sample.
    fn strike(&mut self, note: &Note, given: &Given<'_>, chance: Chance, sample: u64) {
        /// How many octaves of highs lie between the softest strike and the hardest one, which leaves
        /// sooner. More makes soft strikes darker and hard ones brighter.
        const HARDER: f64 = 3.0;

        let now = given.now;
        let recipe = now.material.recipe();
        let key = note.pitch(sample).semitones();
        self.stretched = now.stretch * (key - 69.0) / 12.0;
        self.is_released = false;
        let hertz = self.hertz(note, now, sample);
        // Far below and above what can be heard, a note is made like the last one that can.
        self.struck = math::clamp(hertz, 16.0, 16_000.0);
        let motion = self.motion_of(note, now, sample);
        let hertz = self.struck;
        self.release = recipe.release.at(hertz);

        self.set_modes(given, hertz, sample);

        let velocity = note.velocity().get();
        let [felt, metal] = recipe.mallet.reach;
        let mallet = 2.0 * now.hardness - 1.0;
        let mallet = mallet * if mallet < 0.0 { felt } else { metal };
        let harder = mallet + HARDER * now.velocity * (velocity - USUAL);
        let usual = recipe.mallet.contact.at(hertz);
        let contact = usual * math::exp2(harder);
        let excited = |hertz: f64, contact: f64| {
            1.0 / (1.0 + math::powf(hertz / contact, recipe.mallet.falls))
        };
        // The parts of a partial add up at the strike.
        let mut partials = [0.0; ROOM];
        // The most that is played of any partial.
        let mut most = 0.0;
        let mut swell = Swell::default();
        for mode in self.modes.get_mut() {
            // A step is heard the more the nearer it is to 0, so the square makes those smaller.
            mode.rise = math::max(mode.rise * (now.swell * now.swell), mode.comes);
            let place = mode.ratio * motion.hertz;
            let audible = audible(place);
            let hertz = mode.ratio * hertz;
            if audible == 0.0 {
                // It does not come back, and costs nothing.
                mode.level = 0.0;
                continue;
            }
            let heard = audible * counted(hertz);
            mode.level *= excited(hertz, contact);
            if now.material == Material::Own {
                // Its levels already are those of the usual mallet.
                mode.level /= excited(hertz, usual);
            }
            let loud = mode.middle() * heard;
            mode.most = audible;
            if loud != 0.0 {
                most = math::max(most, audible);
            }
            // With what this mallet excites. A soft one leaves out the highs, so what builds up slowly is
            // little of the note, and there is little to make up for.
            swell.add(loud, mode, now.decay);
            partials[mode.partial] += loud;
        }
        if most > 0.0 {
            for mode in self.modes.get_mut() {
                mode.most /= most;
            }
        }
        let power: f64 = partials.iter().map(|loud| loud * loud).sum();
        // Whatever is struck, and wherever, a note is about as loud. The others make up for a partial that is
        // too high to be heard, but a note fades if all of them are. What the high cut takes away is not made
        // up for, or the note would leap up when that opens.
        let level = LOUD * math::db_to_gain(recipe.level) * strength(velocity, now.velocity);
        let gain = if power > 0.0 {
            level * swell.gain() * most * (2.0 / power).sqrt()
        } else {
            0.0
        };
        self.motion = motion;
        let touches = if recipe.knock.clicks {
            0.5 / contact
        } else {
            0.0
        };
        self.push = Push::new(touches + now.attack, self.rate);
        for (half, partials) in self.halves.iter_mut().enumerate() {
            partials.strike(parts(&self.modes, half).map(|part| Partial {
                tone: motion.tone(part),
                level: gain * part.level(),
                phase: if recipe.knock.clicks {
                    0.0
                } else {
                    phase(part.mode.partial)
                },
            }));
        }
        let [low, high] = recipe.knock.band;
        let brighter = math::clamp(math::exp2(0.5 * harder), 0.5, 2.0);
        let band = [low, high * brighter];
        let middle = (low * high).sqrt();
        let mut knock = level * now.noise * recipe.knock.level.at(hertz) * motion.uncut(middle);
        if recipe.knock.clicks {
            knock *= excited(middle, contact) / excited(middle, usual);
        }
        self.burst.strike(
            chance,
            &Blow {
                band,
                rise: 0.000_1,
                fall: recipe.knock.seconds,
                level: knock,
                strokes: Strokes::NONE,
            },
            band,
        );
        self.place = recipe.wide * math::clamp((key - recipe.middle) / 36.0, -1.0, 1.0);
        self.sides = self.placed(now.decay);
        self.is_stale = true;
    }

    /// Finds the modes of a note at a pitch in hertz that is struck at a sample.
    fn set_modes(&mut self, given: &Given<'_>, hertz: f64, sample: u64) {
        let now = given.now;
        let recipe = now.material.recipe();
        let materials::Places {
            edge,
            usual,
            middle,
        } = recipe.places;
        let place = if now.place < 0.5 {
            edge + (usual - edge) * 2.0 * now.place
        } else {
            usual + (middle - usual) * (2.0 * now.place - 1.0)
        };
        self.modes.set(recipe, &given.own, hertz, place);
        let octaves = math::log2(hertz / 440.0);
        let longer = math::exp2(-now.key_to_decay * octaves);
        for mode in self.modes.get_mut() {
            mode.seconds *= longer;
        }
        if let Some(harmony) = given.harmony(sample, self.rate) {
            self.modes.agree(&harmony, 69.0 + 12.0 * octaves, now.decay);
        }
        if now.detune > 0.0 {
            self.modes.pair(Second {
                apart: now.detune / hertz,
                comes: now.detune_time,
                leans: now.detune_width,
            });
        }
    }

    /// Where the two halves of a note lie that rings `longer` than it does by itself.
    ///
    /// The half that sounds more is closer to the middle, so that a note leans to neither side by them.
    fn placed(&self, longer: f64) -> [f64; 2] {
        /// How far the half that sounds less lies from the note. More makes each note wider.
        const HALVES: f64 = 0.5;
        /// Notes are seldom held for more seconds than this, so what rings longer counts no more.
        const LONG: f64 = 2.0;

        let mut energies = [0.0; 2];
        for (mode, half) in self.modes.get().iter().zip([0, 1].into_iter().cycle()) {
            let level = mode.middle() * self.motion.uncut(mode.ratio * self.motion.hertz);
            let energy = level * level * math::min(mode.seconds, LONG);
            energies[half] += energy * mode.built_up(longer);
        }
        let most = math::max(energies[0], energies[1]);
        let [left, right] = energies.map(|energy| if most > 0.0 { energy / most } else { 0.0 });
        [self.place - HALVES * right, self.place + HALVES * left]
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
            loudness: Loudness::new(
                [self.struck, hertz].map(counted),
                now.timbre * 2.0 * (note.timbre(sample).get() - 0.5),
            ),
            high_cut: now.high_cut,
        }
    }

    fn hertz(&self, note: &Note, now: &Now, sample: u64) -> f64 {
        let pitch = note.pitch(sample).semitones() + now.tuning + self.stretched;
        440.0 * math::semitones_to_ratio(pitch - 69.0)
    }

    /// Lets the partials go where the note and the parameters are at a sample, a control step from
    /// the next one.
    fn follow(&mut self, note: &Note, now: &Now, sample: u64) {
        self.is_stale = false;
        let motion = self.motion_of(note, now, sample);
        self.note = Some(*note);
        if motion == self.motion {
            return;
        }
        self.motion = motion;
        for (half, partials) in self.halves.iter_mut().enumerate() {
            partials.go_to(parts(&self.modes, half).map(|part| motion.tone(part)));
        }
    }

    /// Whether it has to follow a note.
    fn is_behind(&self, note: &Note) -> bool {
        self.is_stale || self.note.as_ref() != Some(note)
    }
}

/// The sines of every other partial, from the first or the second one on, and the opposites of those of the
/// other half that lean to a side. What falls faster comes last, as the end of a list costs nothing once it is
/// silent.
fn parts(modes: &Modes, half: usize) -> impl Iterator<Item = Part<'_>> {
    let every_other = |first| modes.get().iter().skip(first).step_by(2);
    let own = every_other(half).map(|mode| (mode, 1.0));
    let leaning = every_other(1 - half).filter(|mode| mode.leans > 0.0);
    let all = own.chain(leaning.map(|mode| (mode, -mode.leans)));
    let part = |sign: f64, falls_faster| {
        move |(mode, share)| Part {
            mode,
            share: sign * share,
            falls_faster,
        }
    };
    let rising = all.clone().filter(|(mode, _)| mode.rise > 0.0);
    all.map(part(1.0, false))
        .chain(rising.map(part(-1.0, true)))
}

impl<S: Sample> Strike<S> for Sound<S> {
    /// Adds the next samples to the middle, and to what the sides differ from it by.
    fn add_rest(&mut self, [middle, side]: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        let [part, ..] = memory;
        let mut add = |part: &[S], place: f64| {
            let place = S::from_f64(place);
            for ((middle, side), sample) in middle.iter_mut().zip(&mut *side).zip(part) {
                *middle += *sample;
                *side += *sample * place;
            }
        };
        for (partials, place) in self.halves.iter_mut().zip(self.sides) {
            part.fill(S::ZERO);
            partials.add_to(part);
            self.push.process(part);
            add(part, place);
        }
        if !self.burst.is_over() {
            part.fill(S::ZERO);
            self.burst.add_to(part);
            add(part, self.place);
        }
        self.push.passed = self.push.samples.min(self.push.passed + middle.len());
    }

    fn end_step(&mut self) -> bool {
        let [one, other] = &mut self.halves;
        let parts: &mut [&mut dyn Memory] = &mut [one, other, &mut self.burst];
        parts.end_step()
    }

    fn level(&self) -> f64 {
        let [one, other] = self.halves.each_ref().map(Partials::level);
        (one * one + other * other).sqrt()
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

/// A partial of the parameters that is not there.
const SILENT: OneByOne = OneByOne {
    ratio: 1.0,
    level: Decibels(f64::NEG_INFINITY),
    seconds: 1.0,
};

/// What a strike meets.
#[derive(Debug)]
struct Given<'a> {
    now: &'a Now,
    own: Own<'a>,
    chords: Option<&'a Chords>,
}

/// The chords that a note signal has told of.
#[derive(Debug)]
struct Chords {
    present: Chord,
    /// The one after it, with the time at which it begins.
    next: Option<(Chord, Flicks)>,
}

impl Given<'_> {
    /// What partials are tuned to at a sample, if they are.
    fn harmony(&self, sample: u64, rate: SampleRate) -> Option<Harmony<'_>> {
        let Chords { present, next } = self.chords?;
        let next = next.as_ref().map(|(chord, begins)| {
            let samples = begins.sample(rate).saturating_sub(sample);
            let samples = u32::try_from(samples).unwrap_or(u32::MAX);
            (chord, f64::from(samples) / f64::from(rate.hz()))
        });
        (self.now.partial_tuning == PartialTuning::Chord).then_some(Harmony { present, next })
    }
}

/// A [`Struck`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    now: Now,
    /// The partials of the setting, and those of the parameters at the end of the control step.
    own: Box<[Mode]>,
    moving: [OneByOne; MOVING],
    chords: Option<Chords>,
    step: ControlStep,
    voices: Voices,
    /// The sounds of all notes, with the middle and the side as channels.
    sounds: Strikes<Sound<S>, S>,
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, chance: Chance, sample: u64, events: &[NoteEvent]) {
        for event in events {
            if let NoteAction::Chord { present, next } = event.action {
                self.chords = Some(Chords { present, next });
            }
        }
        let now = &self.now;
        let given = Given {
            now,
            own: Own {
                fixed: &self.own,
                moving: &self.moving,
            },
            chords: self.chords.as_ref(),
        };
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    let sound = sounds.begin(place);
                    sound.strike(note, &given, chance.of_note(note), sample);
                }
                VoiceAction::Release { place, .. } => {
                    let sound = sounds.get(place);
                    sound.is_released = true;
                    sound.is_stale = true;
                }
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.finish(place),
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        let end = sample + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            if sound.is_behind(voice.note()) {
                sound.follow(voice.note(), now, end);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls);
        if self.now.material == Material::Own {
            self.moving = self.places.moving(controls);
        }
        let end = controls.sample() + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            self.sounds.get(place).follow(voice.note(), &self.now, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(piece.chance(), piece.sample(), piece.notes());
            }
            let ([middle, side], [widths, levels, ..]) =
                self.sounds
                    .compute(&self.voices, piece.frames(), |sound, _, sum, memory| {
                        sound.add_rest(sum, memory);
                    });
            piece.write_line(piece.parameter(self.places.width), widths);
            piece.write_line(piece.parameter(self.places.level), levels);
            let mut output = piece.output(self.output);
            let sides = output.channel_array_mut().expect("it is stereo");
            spread(sides, [&*middle, &*side], [&*widths, &*levels]);
        }
    }

    fn end_step(&mut self) -> Activity {
        self.sounds.end_step(&mut self.voices)
    }
}

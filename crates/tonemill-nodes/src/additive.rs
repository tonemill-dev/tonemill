//! An instrument that adds up partials, like an organ with drawbars whose stops listen to each other.
//!
//! Each of 16 partials has a pitch, a level and a decay of its own, and all of them can move while notes
//! sound. In a chord they agree: a partial lies on the pitch of a note that is close to it, and where two of
//! different notes would still tremble, the weaker one gives way. So wide, slow chords stay calm which any
//! filter behind two oscillators would let flutter.
//!
//! Here is a hollow pad, without the second and the fourth harmonic:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Decibels, Seconds};
//! # use tonemill_nodes::additive;
//! let pad = NodeSpec::new(additive::NAME)
//!     .with_value(additive::PARTIAL_LEVEL.at(1), Decibels(f64::NEG_INFINITY))
//!     .with_value(additive::PARTIAL_LEVEL.at(3), Decibels(f64::NEG_INFINITY))
//!     .with_value(additive::ATTACK, Seconds(3.0))
//!     .with_value(additive::RELEASE, Seconds(6.0));
//! ```

#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, ParameterType, Values};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Plain, Ratio, Seconds};
use tonemill_core::{
    Chord, ControlStep, Layout, Note, NoteAction, NoteEvent, Sample, SampleRate, math,
};

use crate::choices::names;
use crate::common::{
    Following, decibels, is, level, line, octaves, ratio, scale, seconds, steps_per_second,
};
pub use crate::common::{NOTES, OUT};
use crate::strike::{Strikes, carried, counted};
use crate::sustained::{Looks, Sound, Tones, find_beats};
use crate::synthesizer::StartPhase;
use crate::tools::{
    Block, Blow, Burst, Carriers, EnvelopeRates, EnvelopeTimes, Gains, Group, Meetings, Memory,
    Playing, Point, QUIETEST, SlowNoise, Spreads, Strokes, Swings, TIMES, VoiceAction, Voices,
    Yielding, cycle, meets_chord, number, settle, swell, tempered, whites, whole,
};

/// The name of the type.
pub const NAME: &str = "additive";
/// The setting for how many notes sound at once, from 1 to 64. It begins at 16.
pub const VOICES: Key<u32> = Key::new("voices");

/// The parameters for the pitch of each of the 16 partials, as a multiple of that of the note, from 0.25 to
/// 64. They begin at 1 to 16, which are the harmonics.
pub const PARTIAL_PITCH: Key<Plain> = Key::new("partial pitch");
/// The parameters for the level of each partial, from silence to 0 dB. They begin with those of a saw, where
/// the second one has half of the first, the third one a third and so on.
///
/// Only the differences count, as a note is always about equally loud. With all of them at silence there is
/// none.
pub const PARTIAL_LEVEL: Key<Decibels> = Key::new("partial level");
/// The parameters for the time in which each partial falls by 60 dB from the start of a note on, from 0.01
/// to 1,000 seconds. At 1,000, where all begin, it does not fall.
pub const PARTIAL_DECAY: Key<Seconds> = Key::new("partial decay");
/// The parameter for where partials lie that are close to the pitch of a note. It begins as
/// [`PartialTuning::Tempered`].
pub const PARTIAL_TUNING: Key<PartialTuning> = Key::new("partial tuning");
/// The parameter for what happens to a partial that would tremble with a stronger one of another note. It
/// begins as [`Beating::GivesWay`].
pub const BEATING: Key<Beating> = Key::new("beating");
/// The parameter for where the partials of a note begin. It begins as [`StartPhase::Chance`].
///
/// While a note at the same pitch still sounds, a repeated one goes on in step with it, whatever this says.
/// Otherwise both could cancel each other.
pub const START_PHASE: Key<StartPhase> = Key::new("start phase");
/// The parameter for how far the weaker second tone of each partial lies from it, from 0 to 5 Hz. It begins
/// at 0.3.
///
/// This is how fast the sound sways, in every register alike. From 1 Hz on it trembles.
pub const DETUNE: Key<Hertz> = Key::new("detune");
/// The parameter for whether the second tone of a partial sways from side to side, at 0, where it begins, or
/// comes and goes in unison with a third one, at 1.
///
/// In unison one of both leans to the left and is a little sharp, and the other one leans to the right and is
/// a little flat.
pub const UNISON: Key<Ratio> = Key::new("unison");
/// The parameter for the time in which the tones of [`UNISON`] come out, from 1 to 60 seconds. It begins at
/// 10. They take as long to go back.
pub const UNISON_TIME: Key<Seconds> = Key::new("unison time");
/// The parameter for how much breath there is around the first four partials, against their own level, from 0,
/// where it begins, to 1.
pub const BREATH: Key<Ratio> = Key::new("breath");
/// The parameter for the noise of whatever starts a note, such as a finger on a string, a bow or the breath
/// in a pipe, from silence, where it begins, to 12 dB, for the notes that start from then on.
///
/// At 0 dB it is as loud at the start of a note as the note itself. It lies in the middle and between 150 Hz
/// and the [`HIGH_CUT`] at that moment, with the [`SWEEP`] in it, and depends on nothing else of the note.
pub const TOUCH: Key<Decibels> = Key::new("touch");
/// The parameter for the time in which the noise of [`TOUCH`] falls by 60 dB, from 0.01 to 5 seconds, for the
/// notes that start from then on. It begins at 0.07, as for a finger. A bow or breath takes longer.
pub const TOUCH_TIME: Key<Seconds> = Key::new("touch time");
/// The parameter for how far the partials come and go like those of a pulse whose width moves, from 0, where
/// it begins, to 1. With [`PARTIAL_LEVEL`] as at the start, that is what it is at 1.
pub const PULSE: Key<Ratio> = Key::new("pulse");
/// The parameter for the frequency above which partials get weaker, by 12 dB with each octave, from 20 to
/// 40,000 Hz. It begins at 1,200. The note stays about as loud.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how much partials at the [`HIGH_CUT`] stand out, from 0 to 18 dB. It begins at 0.
pub const RESONANCE: Key<Decibels> = Key::new("resonance");
/// The parameter for how far above the [`HIGH_CUT`] each note begins, from -6 to 6 octaves. It begins at 0.
/// Below that the note opens.
pub const SWEEP: Key<Octaves> = Key::new("sweep");
/// The parameter for the time in which it gets from there to the [`HIGH_CUT`], from 0.01 to 30 seconds. It
/// begins at 1.
pub const SWEEP_TIME: Key<Seconds> = Key::new("sweep time");
/// The parameter for how far each partial of each note swells and fades by itself, from 0 to 1. It begins at
/// 0.4. At 1 each one is gone for a moment now and then.
pub const MOVEMENT: Key<Ratio> = Key::new("movement");
/// The parameter for how long a swell of [`MOVEMENT`] or [`PULSE`] takes, from 1 to 300 seconds. It begins at
/// 20. One takes up to twice as long as another.
pub const MOVEMENT_TIME: Key<Seconds> = Key::new("movement time");
/// The parameter for how much left and right differ, from 0 to 1. It begins at 0.8. Low partials are nearer to
/// the middle.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the time in which a note comes, from 0.001 to 30 seconds. It begins at 0.3.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for the time from there to the level of [`SUSTAIN`], from 0.001 to 60 seconds. It begins at
/// 1.
pub const DECAY: Key<Seconds> = Key::new("decay");
/// The parameter for the level of a held note, from 0 to 1, where it begins.
pub const SUSTAIN: Key<Ratio> = Key::new("sustain");
/// The parameter for the time in which a note falls by 60 dB after its end, from 0.001 to 60 seconds. It
/// begins at 1.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// The parameter for how much quieter the softest notes are, up to 60 dB. It begins at 20.
pub const VELOCITY_TO_LEVEL: Key<Decibels> = Key::new("velocity to level");
/// The parameter for how much louder full pressure makes a note, up to 24 dB. It begins at 6.
pub const PRESSURE_TO_LEVEL: Key<Decibels> = Key::new("pressure to level");
/// The parameter for how far the timbre of a note moves the [`HIGH_CUT`], up to 6 octaves in both directions.
/// It begins at 2.
pub const TIMBRE_TO_HIGH_CUT: Key<Octaves> = Key::new("timbre to high cut");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The partials of a note, and how many of them are computed side by side.
const PARTIALS: usize = 16;
const LANES: usize = 4;
const GROUPS: usize = PARTIALS / LANES;
/// The longest [`PARTIAL_DECAY`], at which nothing falls.
const ENDLESS: f64 = 1_000.0;
/// How wide the breath around a partial is, in hertz. A narrower one flutters.
const BREATH_WIDTH: f64 = 200.0;
/// The level at which a note plays, which is about as loud as in other instruments.
const LOUD: f64 = 0.06;

/// Where partials lie that are close to the pitch of a note.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PartialTuning {
    /// At whole semitones from the note, if they are within a fifth of one, as in an organ whose stops share
    /// their pipes. The fifth harmonic is then the major third that other notes play.
    #[default]
    Tempered,
    /// At their exact multiples, so that a single note has a steady wave.
    Pure,
}

/// What happens to a partial so close to a stronger one of another note that both would tremble.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Beating {
    /// It gives way within about two seconds, and comes back once it is alone. The first partial always stays.
    #[default]
    GivesWay,
    /// It also gives way to the notes of the chord in the note signal, which something else may play.
    GivesWayToChord,
    /// Both stay, and tremble.
    Stays,
}

names! {
    PartialTuning {
        Tempered: "tempered",
        Pure: "pure",
    }
    Beating {
        GivesWay: "gives way",
        GivesWayToChord: "gives way to the chord too",
        Stays: "stays",
    }
}

/// Plays notes as sums of partials: organs, reeds, flutes, slow strings, wide pads and soft basses.
///
/// Each partial is a tone in the middle and one or two weaker ones less than a hertz or so away, so it leans
/// slowly from side to side and never vanishes on either. A filter is no more than a gain for each partial, so
/// it can move at any speed and rings on for nothing.
///
/// A note is about equally loud whatever the levels of its partials, the cut and the breath are. What moves
/// within a note, such as a sweep, a decay or a swell, does change its loudness.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Additive;

/// The settings of [`Additive`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
}

impl NodeType for Additive {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays notes as sums of partials that agree with each other, for calm pads, organs and basses."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([Description::whole(
            VOICES,
            "How many notes can sound at once, after which older ones give way to new ones.",
            1..=64,
            16,
        )?])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let voices = settings.get(VOICES)?;
        Ok(Settings { voices })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let all = [partials()?, tone()?, notes()?];
        Ok(NodeDescription::new()
            .with_note_input(
                NOTES,
                "The notes to play, and the chord that partials may give way to.",
            )
            .with_audio_output(
                OUT,
                "The sound of all notes, in stereo.",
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

fn partials() -> Described {
    let pitch = Description::number(
        PARTIAL_PITCH,
        "The pitch of this partial as a multiple of that of the note, where whole numbers are harmonics.",
        Plain(0.25)..=Plain(64.0),
        Plain(1.0),
    )?;
    let numbers = || (1..=PARTIALS).map(number);
    Ok(vec![
        pitch
            .logarithmic()?
            .in_steps_of(Plain(0.01))?
            .repeated_with(numbers().map(Plain))?,
        level(
            PARTIAL_LEVEL,
            "How loud this partial is against the others, as with the drawbar of an organ.",
            0.0,
            0.0,
        )?
        .repeated_with(numbers().map(|number| Decibels(saw(number))))?,
        seconds(
            PARTIAL_DECAY,
            "How long this partial takes to fade while the note goes on, where the longest time is for ever.",
            [0.01, ENDLESS],
            0.01,
            ENDLESS,
        )?
        .repeated_with([Seconds(ENDLESS); PARTIALS])?,
        Description::choice(
            PARTIAL_TUNING,
            "Tempered partials lie on the notes of the keyboard and agree in a chord, and pure ones make a \
             steadier single note.",
            PartialTuning::default(),
        )?,
        Description::choice(
            BEATING,
            "Whether the weaker of two partials that would tremble with each other gives way to the other.",
            Beating::default(),
        )?,
        Description::choice(
            START_PHASE,
            "By chance the notes of a chord spread and each attack differs a little, and fixed makes all \
             attacks the same but those of notes that are repeated before they have faded.",
            StartPhase::default(),
        )?,
    ])
}

/// The level in decibels of a harmonic of a saw, to a tenth.
fn saw(number: f64) -> f64 {
    let level = math::gain_to_db(1.0 / number);
    (10.0 * level).round() / 10.0
}

fn tone() -> Described {
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    let cut = Description::number(
        HIGH_CUT,
        "Above this frequency partials get weaker, which makes the sound darker and not softer.",
        Hertz(20.0)..=Hertz(40_000.0),
        Hertz(1_200.0),
    )?;
    Ok(vec![
        Description::number(
            DETUNE,
            "How fast the sound sways, by a second tone beside each partial.",
            Hertz(0.0)..=Hertz(5.0),
            Hertz(0.3),
        )?
        .in_steps_of(Hertz(0.01))?,
        share(
            UNISON,
            "From a sound that leans from side to side to three voices that spread and come together again.",
            0.0,
        )?,
        seconds(
            UNISON_TIME,
            "How long the voices of the unison take to spread.",
            [1.0, 60.0],
            0.1,
            10.0,
        )?,
        share(
            BREATH,
            "How much air there is around the lowest partials, as in a flute.",
            0.0,
        )?,
        level(
            TOUCH,
            "How loud the noise is of a finger, a bow or breath that starts a note, for notes that start from \
             then on.",
            12.0,
            f64::NEG_INFINITY,
        )?,
        seconds(
            TOUCH_TIME,
            "How long that noise takes to fade, from a finger to a bow, for notes that start from then on.",
            [0.01, 5.0],
            0.01,
            0.07,
        )?,
        share(
            PULSE,
            "How far the partials come and go one after the other, like those of a pulse whose width moves.",
            0.0,
        )?,
        cut.logarithmic()?.in_steps_of(Hertz(1.0))?,
        decibels(
            RESONANCE,
            "How much the partials at the high cut stand out.",
            18.0,
            0.0,
        )?,
        octaves(
            SWEEP,
            "How far above the high cut each note begins, or below it to let the note open.",
            [-6.0, 6.0],
            0.0,
        )?,
        seconds(
            SWEEP_TIME,
            "How long a note takes from there to the high cut.",
            [0.01, 30.0],
            0.01,
            1.0,
        )?,
        share(
            MOVEMENT,
            "How far each partial of each note swells and fades by itself.",
            0.4,
        )?,
        seconds(
            MOVEMENT_TIME,
            "How long it takes to swell, fade and come back.",
            [1.0, 300.0],
            0.1,
            20.0,
        )?,
        share(
            WIDTH,
            "How far the sound spreads to the left and the right, where low partials spread less.",
            0.8,
        )?,
    ])
}

fn notes() -> Described {
    let time = |key, text| seconds(key, text, [0.001, 60.0], 0.001, 1.0);
    Ok(vec![
        seconds(
            ATTACK,
            "How long a note takes to come.",
            [0.001, 30.0],
            0.001,
            0.3,
        )?,
        time(
            DECAY,
            "How long a note takes from its peak to its sustained level.",
        )?,
        ratio(
            SUSTAIN,
            "The level at which a note stays while it is held.",
            [0.0, 1.0],
            1.0,
        )?,
        time(RELEASE, "How long a note takes to fade after its end.")?,
        decibels(
            VELOCITY_TO_LEVEL,
            "How much quieter soft notes are than hard ones, where 0 makes all equally loud.",
            60.0,
            20.0,
        )?,
        decibels(
            PRESSURE_TO_LEVEL,
            "How much louder a key makes its note when it is pressed further.",
            24.0,
            6.0,
        )?,
        octaves(
            TIMBRE_TO_HIGH_CUT,
            "How far the timbre of a note, such as a finger that slides along its key, moves the high cut.",
            [0.0, 6.0],
            2.0,
        )?,
        level(
            LEVEL,
            "How loud the instrument is, down to silence.",
            12.0,
            0.0,
        )?,
    ])
}

/// A number for each partial.
type Each = [f64; PARTIALS];

fn each(value: impl FnMut(usize) -> f64) -> Each {
    std::array::from_fn(value)
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    pitches: [Place<Plain>; PARTIALS],
    levels: [Place<Decibels>; PARTIALS],
    decays: [Place<Seconds>; PARTIALS],
    tuning: Place<PartialTuning>,
    beating: Place<Beating>,
    start_phase: Place<StartPhase>,
    detune: Place<Hertz>,
    unison: Place<Ratio>,
    unison_time: Place<Seconds>,
    breath: Place<Ratio>,
    touch: Place<Decibels>,
    touch_time: Place<Seconds>,
    pulse: Place<Ratio>,
    high_cut: Place<Hertz>,
    resonance: Place<Decibels>,
    sweep: Place<Octaves>,
    sweep_time: Place<Seconds>,
    movement: Place<Ratio>,
    movement_time: Place<Seconds>,
    width: Place<Ratio>,
    attack: Place<Seconds>,
    decay: Place<Seconds>,
    sustain: Place<Ratio>,
    release: Place<Seconds>,
    velocity: Place<Decibels>,
    pressure: Place<Decibels>,
    timbre: Place<Octaves>,
    level: Place<Decibels>,
}

impl Places {
    fn new(start: &Start<'_>) -> Result<Self, NodeError> {
        Ok(Self {
            pitches: places(start, PARTIAL_PITCH)?,
            levels: places(start, PARTIAL_LEVEL)?,
            decays: places(start, PARTIAL_DECAY)?,
            tuning: start.place(PARTIAL_TUNING)?,
            beating: start.place(BEATING)?,
            start_phase: start.place(START_PHASE)?,
            detune: start.place(DETUNE)?,
            unison: start.place(UNISON)?,
            unison_time: start.place(UNISON_TIME)?,
            breath: start.place(BREATH)?,
            touch: start.place(TOUCH)?,
            touch_time: start.place(TOUCH_TIME)?,
            pulse: start.place(PULSE)?,
            high_cut: start.place(HIGH_CUT)?,
            resonance: start.place(RESONANCE)?,
            sweep: start.place(SWEEP)?,
            sweep_time: start.place(SWEEP_TIME)?,
            movement: start.place(MOVEMENT)?,
            movement_time: start.place(MOVEMENT_TIME)?,
            width: start.place(WIDTH)?,
            attack: start.place(ATTACK)?,
            decay: start.place(DECAY)?,
            sustain: start.place(SUSTAIN)?,
            release: start.place(RELEASE)?,
            velocity: start.place(VELOCITY_TO_LEVEL)?,
            pressure: start.place(PRESSURE_TO_LEVEL)?,
            timbre: start.place(TIMBRE_TO_HIGH_CUT)?,
            level: start.place(LEVEL)?,
        })
    }
}

fn places<T: ParameterType>(
    start: &Start<'_>,
    key: Key<T>,
) -> Result<[Place<T>; PARTIALS], NodeError> {
    let first = start.place(key.at(0))?;
    let mut all = [first; PARTIALS];
    for (number, place) in (0..).zip(&mut all) {
        *place = start.place(key.at(number))?;
    }
    Ok(all)
}

/// The partials as they are at the end of a control step.
#[derive(Debug, Clone, Copy)]
struct Bank {
    /// What the parameters said when the rest was computed.
    said: [Each; 3],
    tuning: PartialTuning,
    ratios: Each,
    levels: Each,
    /// What a control step leaves of each one.
    keeps: Each,
    /// Another number whenever a pitch or a level has changed.
    version: u64,
}

impl Default for Bank {
    fn default() -> Self {
        Self {
            said: [[f64::NAN; PARTIALS]; 3],
            tuning: PartialTuning::default(),
            ratios: [1.0; PARTIALS],
            levels: [0.0; PARTIALS],
            keeps: [1.0; PARTIALS],
            version: 0,
        }
    }
}

impl Bank {
    /// Computes only what has moved, as all of them hardly ever do.
    fn follow(&mut self, said: &[Each; 3], tuning: PartialTuning, step_seconds: f64) {
        let has_changed = self.tuning != tuning;
        self.tuning = tuning;
        for place in 0..PARTIALS {
            let [pitch, level, decay] = [0, 1, 2].map(|row| said[row][place]);
            if has_changed || !is(pitch, self.said[0][place]) {
                self.ratios[place] = match tuning {
                    PartialTuning::Tempered => tempered(pitch),
                    PartialTuning::Pure => pitch,
                };
                self.version = self.version.wrapping_add(1);
            }
            if !is(level, self.said[1][place]) {
                self.levels[place] = math::db_to_gain(level);
                self.version = self.version.wrapping_add(1);
            }
            if !is(decay, self.said[2][place]) {
                self.keeps[place] = if decay < ENDLESS {
                    math::exp(-TIMES * step_seconds / decay)
                } else {
                    1.0
                };
            }
        }
        self.said = *said;
    }
}

/// A low-pass of second order, as the gain of a steady tone.
#[derive(Debug, Clone, Copy)]
struct Cut {
    /// The inverse of its frequency.
    per_hertz: f64,
    /// How sharp it bends, so that it is flat at 2.
    bend: f64,
}

impl Cut {
    #[inline]
    fn gain(self, hertz: f64) -> f64 {
        let place = hertz * self.per_hertz;
        let squared = place * place;
        let below = 1.0 - squared;
        1.0 / (below * below + self.bend * squared).sqrt()
    }
}

/// What holds for all notes at the end of a control step.
#[derive(Debug, Default, Clone, Copy)]
struct Now {
    bank: Bank,
    start_phase: StartPhase,
    /// How many cycles the second tone goes ahead of the first one in a control step.
    detune: f64,
    unison: f64,
    /// How far the unison opens or closes in a control step, where 1 is both.
    opens: f64,
    breath: f64,
    touch: Decibels,
    touch_seconds: f64,
    pulse: f64,
    high_cut: f64,
    bend: f64,
    sweep: f64,
    /// What a control step leaves of the sweep.
    sweep_keeps: f64,
    movement: f64,
    width: f64,
    /// How much of its own breath each side has, and how much of that of the other one.
    shares: [f64; 2],
    velocity: f64,
    pressure: f64,
    timbre: f64,
}

impl Now {
    /// The high cut of a note at a sample, without its sweep.
    fn high_cut_of(&self, note: &Note, sample: u64) -> f64 {
        let timbre = 2.0 * note.timbre(sample).get() - 1.0;
        self.high_cut * math::exp2(timbre * self.timbre)
    }
}

/// What the chance of a note is for. The second and the third tone take the number after that for paces, and
/// the two after that for phases.
const SWINGS: u64 = 0;
const PACES: u64 = 1;
const PHASES: u64 = 3;
const BEGIN: u64 = 6;
const NOISE: u64 = 7;
const OF_TOUCH: u64 = 8;

/// Things that hold for a node as long as it lives.
#[derive(Debug, Clone, Copy)]
struct Fixed {
    rate: f64,
    /// Samples in a control step, from one value of the breath to the next, and in a block.
    step: usize,
    piece: usize,
    block: usize,
    following: Following,
    /// How much of its way a partial that gives way has before it after a control step.
    yields: f64,
    breath: Spreads<LANES>,
}

/// How loud the partials of a note are where nothing moves within it, which only a bend or a parameter
/// changes.
#[derive(Debug, Clone, Copy)]
struct Rests {
    /// What the rest follows from: the pitch, the high cut, how sharp that bends, and the breath.
    said: [f64; 4],
    version: u64,
    hertz: Each,
    /// The levels behind the high cut, and those before it with what the rate can hold.
    levels: Each,
    open: Each,
    /// The gain by which all together are as loud as they should be.
    gain: f64,
    /// The pitches of the lowest partial that sounds and of the strongest one.
    leading: [f64; 2],
}

impl Rests {
    const UNKNOWN: Self = Self {
        said: [f64::NAN; 4],
        version: 0,
        hertz: [0.0; PARTIALS],
        levels: [0.0; PARTIALS],
        open: [0.0; PARTIALS],
        gain: 0.0,
        leading: [1.0; 2],
    };

    fn follow(&mut self, pitch: f64, cut: Cut, now: &Now, rate: f64) {
        let said = [pitch, cut.per_hertz, cut.bend, now.breath];
        if self.version == now.bank.version && said.map(f64::to_bits) == self.said.map(f64::to_bits)
        {
            return;
        }
        (self.said, self.version) = (said, now.bank.version);
        self.hertz = hertz(pitch, now, rate);
        self.leading = [0.5 * rate, pitch];
        let mut most = 0.0;
        let mut power = 0.0;
        for (place, hertz) in self.hertz.into_iter().enumerate() {
            self.open[place] = now.bank.levels[place] * carried(hertz, rate);
            self.levels[place] = self.open[place] * cut.gain(hertz);
            let [lowest, strongest] = &mut self.leading;
            if self.open[place] > 0.0 {
                *lowest = math::min(*lowest, hertz);
            }
            if self.levels[place] > most {
                (most, *strongest) = (self.levels[place], hertz);
            }
            let loud = self.levels[place] * counted(hertz);
            let air = if place < LANES {
                now.breath * above_rumble(hertz)
            } else {
                0.0
            };
            power += loud * loud * (1.0 + air * air);
        }
        self.gain = if power > 0.0 {
            LOUD * (2.0 / power).sqrt()
        } else {
            0.0
        };
    }
}

/// The partials of one note.
#[derive(Debug)]
struct Partials<S> {
    fixed: Fixed,
    chance: Chance,
    swings: Group<{ PARTIALS + 1 }>,
    /// The pace of the second and the third tone of each partial, against the detune.
    paces: [Each; 2],
    /// How far they are ahead of the first one, in cycles.
    ahead: [Each; 2],
    /// Where the unison is between two times that it is closed, from 0 to 1.
    opening: f64,
    /// What is left of the sweep, and of each partial by its decay.
    swept: f64,
    left: Each,
    yielding: Yielding<PARTIALS>,
    rests: Rests,
    /// The gain by what the player does.
    played: f64,
    /// How loud others find each partial.
    strengths: Each,
    /// The levels at the end of the control step, without what moves by itself.
    levels: Each,
    carriers: [Carriers<S, LANES>; GROUPS],
    /// The gains at both ends of the control step, by turns, which of them are the later ones, and whether
    /// anything is heard of each group in it and at its end.
    gains: [[Gains<LANES>; GROUPS]; 2],
    last: usize,
    is_heard: [bool; GROUPS],
    is_loud: [bool; GROUPS],
    /// How many samples of the control step are computed.
    done: usize,
    noise: SlowNoise<LANES>,
    /// The levels of the breath at both ends of the control step, and what each side has of it.
    airs: [[f64; LANES]; 2],
    shares: [[f64; 2]; 2],
    /// The gains of the first group with breath at both ends of a piece, by turns.
    breaths: [Gains<LANES>; 2],
    /// The number of the next value of the noise.
    next: u64,
    /// The noise of what starts the note.
    touch: Burst,
}

/// Where all tones of a note are in their cycles.
#[derive(Debug, Clone, Copy)]
struct Phases {
    points: [[Point; LANES]; GROUPS],
    ahead: [Each; 2],
}

impl<S: Sample> Partials<S> {
    fn new(fixed: Fixed, rate: SampleRate, step: ControlStep) -> Self {
        Self {
            fixed,
            chance: Chance::new(0),
            swings: Group::new(0, Chance::new(0)),
            paces: [[1.0; PARTIALS]; 2],
            ahead: [[0.0; PARTIALS]; 2],
            opening: 0.0,
            swept: 0.0,
            left: [1.0; PARTIALS],
            yielding: Yielding::NONE,
            rests: Rests::UNKNOWN,
            played: 0.0,
            strengths: [0.0; PARTIALS],
            levels: [0.0; PARTIALS],
            carriers: std::array::from_fn(|_| Carriers::new(rate, fixed.piece)),
            gains: [[[[0.0; LANES]; 4]; GROUPS]; 2],
            last: 0,
            is_heard: [false; GROUPS],
            is_loud: [false; GROUPS],
            done: 0,
            noise: SlowNoise::SILENT,
            airs: [[0.0; LANES]; 2],
            shares: [[1.0, 0.0]; 2],
            breaths: [[[0.0; LANES]; 4]; 2],
            next: 0,
            touch: Burst::new(rate, step),
        }
    }

    /// Starts a note. Its tones come with [`place`](Self::place), and its first gains with
    /// [`follow`](Self::follow).
    fn start(&mut self, chance: Chance, now: &Now) {
        self.chance = chance;
        // As far as they are apart, their paces have nothing in common.
        let first = whole(chance.of(PACES + 1).share() * 1_000.0) * (PARTIALS + 1);
        self.swings = Group::new(first, chance.of(SWINGS));
        let shares = |name: u64| {
            let chance = chance.of(name);
            each(|place| chance.of(place as u64).share())
        };
        // Sharp and flat, each partial at its own pace.
        self.paces = [(PACES, 1.0), (PACES + 1, -1.0)]
            .map(|(name, side)| shares(name).map(|share| side * (0.6 + 0.8 * share)));
        self.ahead = match now.start_phase {
            StartPhase::Chance => [PHASES + 1, PHASES + 2].map(shares),
            // A quarter of a cycle away it leans to neither side, and goes to either by turns.
            StartPhase::Fixed => {
                let one = each(|place| if place % 2 == 0 { 0.25 } else { 0.75 });
                [one, one.map(|phase| 1.0 - phase)]
            }
        };
        self.opening = 0.0;
        self.swept = 1.0;
        self.left = [1.0; PARTIALS];
        self.yielding = Yielding::NONE;
        self.noise = SlowNoise::new(chance.of(BEGIN), &self.fixed.breath);
        self.next = 0;
        self.touch.reset();
    }

    /// Lets the noise of what starts the note begin, behind the high cut as it is at this sample.
    fn touch(&mut self, note: &Note, sample: u64, now: &Now) {
        /// The lowest and the highest frequencies in the noise. Below, it would be a thump, and nobody hears
        /// more of it above.
        const LOW: f64 = 150.0;
        const HIGH: [f64; 2] = [300.0, 16_000.0];

        let level = LOUD * self.played * math::db_to_gain(now.touch.0);
        if level == 0.0 {
            return;
        }
        let high_cut = now.high_cut_of(note, sample) * math::exp2(now.sweep);
        let band = [LOW, math::clamp(high_cut, HIGH[0], HIGH[1])];
        let blow = Blow {
            band,
            // Too fast to be heard as a swell, and slow enough not to click.
            rise: 0.01 * now.touch_seconds,
            fall: now.touch_seconds,
            level,
            strokes: Strokes::NONE,
        };
        self.touch.strike(self.chance.of(OF_TOUCH), &blow, band);
    }

    /// Puts each partial where it is so many samples before the note is heard.
    fn place(&mut self, hertz: &Each, before: usize, now: &Now) {
        // Two partials at one pitch have one phase, or they would cancel each other in some notes.
        let seconds = number(before) / self.fixed.rate;
        let chance = self.chance.of(PHASES);
        for (group, carriers) in self.carriers.iter_mut().enumerate() {
            let hertz = lanes(hertz, group);
            let phases = std::array::from_fn(|lane| {
                let begin = match now.start_phase {
                    StartPhase::Chance => chance
                        .of(now.bank.ratios[group * LANES + lane].to_bits())
                        .share(),
                    StartPhase::Fixed => 0.0,
                };
                (begin - hertz[lane] * seconds).rem_euclid(1.0)
            });
            carriers.start(hertz, phases);
        }
    }

    /// Where the partials were at the start of the control step.
    fn phases(&self) -> Phases {
        let blocks = self.done / self.fixed.block;
        Phases {
            points: std::array::from_fn(|group| {
                self.carriers[group].points(if self.is_heard[group] { blocks } else { 0 })
            }),
            ahead: self.ahead,
        }
    }

    /// Goes on from the partials of another note at the same pitch.
    fn join(&mut self, phases: &Phases) {
        for (carriers, points) in self.carriers.iter_mut().zip(&phases.points) {
            carriers.go_on_from(*points);
        }
        self.ahead = phases.ahead;
    }

    /// Lets everything go where the note and the parameters are at a sample, a control step from the next
    /// one, or be there at once.
    fn follow(&mut self, note: &Note, sample: u64, now: &Now, swings: &Swings, at_once: bool) {
        /// Far below what a sample of 24 bits can hold.
        const LEAST: f64 = 1e-9;

        let pressure = note.pressure(sample).get() * now.pressure;
        let softer = (1.0 - note.velocity().get()) * now.velocity;
        self.played = math::db_to_gain(pressure - softer);

        if !at_once {
            self.swept *= now.sweep_keeps;
            for (left, keeps) in self.left.iter_mut().zip(&now.bank.keeps) {
                *left *= keeps;
            }
            settle(&mut self.left, QUIETEST);
            for (ahead, paces) in self.ahead.iter_mut().zip(&self.paces) {
                for (ahead, pace) in ahead.iter_mut().zip(paces) {
                    // Without its whole cycles it stays exact however long a note is.
                    let place = *ahead + now.detune * pace;
                    *ahead = place - place.floor();
                }
            }
            self.opening = (self.opening + now.opens).fract();
        }
        let high_cut = now.high_cut_of(note, sample);
        let cut = Cut {
            per_hertz: 1.0 / high_cut,
            bend: now.bend,
        };
        let pitch = note.pitch(sample).hertz();
        self.rests.follow(pitch, cut, now, self.fixed.rate);
        let Rests {
            hertz,
            levels: rests,
            open,
            gain,
            leading,
            ..
        } = &self.rests;
        let gain = gain * self.played;

        self.yielding
            .go(if at_once { 0.0 } else { self.fixed.yields });
        let present = self.yielding.left();
        let following = self.fixed.following;
        let bend = now.sweep * self.swept;
        // Less than that moves nothing that anybody could hear.
        let sweeps = (bend.abs() > 1e-6).then(|| Cut {
            per_hertz: cut.per_hertz * math::exp2(-bend),
            ..cut
        });
        // A sweep that opens keeps the level of the strongest partial, and one from below that of the lowest,
        // which it lets through first.
        let makeup = sweeps.map_or(1.0, |sweeps| {
            let [lowest, strongest] = leading.map(|hertz| cut.gain(hertz) / sweeps.gain(hertz));
            math::min(lowest, strongest)
        });
        for place in 0..PARTIALS {
            let left = gain * self.left[place];
            let level = match sweeps {
                Some(sweeps) => makeup * open[place] * sweeps.gain(hertz[place]),
                None => rests[place],
            };
            self.strengths[place] = left * level;
            let wanted = left * level * present[place];
            self.levels[place] = following.go(self.levels[place], wanted, at_once);
        }

        for group in 0..GROUPS {
            let is_loud = lanes(&self.levels, group)
                .iter()
                .any(|level| *level > LEAST);
            // It also has to be heard on its way down.
            self.is_heard[group] = is_loud || (self.is_loud[group] && !at_once);
            self.is_loud[group] = is_loud;
        }
        self.last = 1 - self.last;
        self.done = 0;
        let hertz = *hertz;
        self.lean(&hertz, now, swings);
        self.airs[0] = self.airs[1];
        self.airs[1] = std::array::from_fn(|lane| {
            let [one, ahead, other, other_ahead] = self.gains[self.last][0].map(|row| row[lane]);
            let power = one * one + ahead * ahead + other * other + other_ahead * other_ahead;
            (0.5 * power).sqrt() * now.breath * above_rumble(hertz[lane])
        });
        self.shares = [self.shares[1], now.shares];
        if at_once {
            self.gains[1 - self.last] = self.gains[self.last];
            self.airs[0] = self.airs[1];
            self.shares[0] = self.shares[1];
        }
        for (group, carriers) in self.carriers.iter_mut().enumerate() {
            if at_once {
                continue;
            }
            let hertz = lanes(&hertz, group);
            if self.is_heard[group] {
                carriers.go_to(hertz, self.fixed.step);
            } else {
                carriers.leap_to(hertz);
            }
        }
    }

    /// Computes the gains at the end of the control step from the levels: each partial is a tone in the
    /// middle and its companions.
    fn lean(&mut self, hertz: &Each, now: &Now, swings: &Swings) {
        /// Of the tone that sways from side to side, against that in the middle, high up and at full width.
        /// With more, one ear would lose a partial from time to time.
        const SIDE: f64 = 0.78;
        /// Where half of that is left. Low sounds are the same on both sides.
        const NARROW: f64 = 250.0;
        /// What both tones of the unison add to the two sides alike, and what they add to one and take from
        /// the other. The two sides are then never more than a quarter of a cycle apart, so that one
        /// speaker loses at most 3 dB, whatever the detune.
        const ALIKE: f64 = 0.25;
        const OPPOSITE: f64 = 0.43;
        /// Where half of the unison is left, as a body that comes and goes is not calm.
        const BODY: f64 = 150.0;
        /// How far it is out when a note begins.
        const AT_FIRST: f64 = 0.15;

        let swing = self.swings.values(swings);
        let pulse = Pulse::new(now.pulse, swing[PARTIALS]);
        let open = AT_FIRST + (1.0 - AT_FIRST) * 0.5 * (1.0 - cycle(self.opening + 0.25));
        let unison = now.unison * open;
        let is_unison = unison > 0.0;
        let alone = (1.0 - now.unison) * SIDE * now.width;
        for (group, gains) in self.gains[self.last].iter_mut().enumerate() {
            *gains = [[0.0; LANES]; 4];
            if !self.is_heard[group] {
                continue;
            }
            for lane in 0..LANES {
                let place = group * LANES + lane;
                let hertz = hertz[place];
                let strength = unison * hertz / (hertz + BODY);
                let alike = strength * ALIKE;
                let flat = strength * now.width * OPPOSITE;
                let sharp = flat + alone * hertz / (hertz + NARROW);
                // As loud as without them.
                let power = 1.0 + 2.0 * alike * alike + sharp * sharp + flat * flat;
                let moved = swell(now.movement, swing[place]) * pulse.gain(now.bank.ratios[place]);
                let level = self.levels[place] * moved / power.sqrt();

                let [one, other] = [self.ahead[0][place], self.ahead[1][place]];
                let [across, up] = [cycle(one + 0.25), cycle(one)];
                let [other_across, other_up] = if is_unison {
                    [cycle(other + 0.25), cycle(other)]
                } else {
                    [0.0; 2]
                };
                let middle = [
                    1.0 + alike * (across + other_across),
                    alike * (up + other_up),
                ];
                let side = [
                    sharp * across - flat * other_across,
                    sharp * up - flat * other_up,
                ];
                gains[0][lane] = level * (middle[0] + side[0]);
                gains[1][lane] = level * (middle[1] + side[1]);
                gains[2][lane] = level * (middle[0] - side[0]);
                gains[3][lane] = level * (middle[1] - side[1]);
            }
        }
    }

    /// Whether anything of the breath is heard in this control step.
    fn has_breath(&self) -> bool {
        self.airs.iter().flatten().any(|level| *level > 0.0)
    }

    /// Goes on to the gains of the first group with the present value of the breath, so many samples from the
    /// start of the control step.
    fn breathe(&mut self, passed: usize) {
        let way = number(passed) / number(self.fixed.step);
        let between = |from: f64, to: f64| from + (to - from) * way;
        let mut own = [[0.0; LANES]; 4];
        let levels = std::array::from_fn(|lane| between(self.airs[0][lane], self.airs[1][lane]));
        self.noise.add_to(&mut own, &levels, &self.fixed.breath);
        self.breaths[0] = self.breaths[1];
        let [near, far] =
            std::array::from_fn(|side| between(self.shares[0][side], self.shares[1][side]));
        let [from, to] = [1 - self.last, self.last].map(|end| &self.gains[end][0]);
        for (row, gains) in self.breaths[1].iter_mut().enumerate() {
            for (lane, gain) in gains.iter_mut().enumerate() {
                let breath = own[row][lane] * near + own[(row + 2) % 4][lane] * far;
                *gain = between(from[row][lane], to[row][lane]) + breath;
            }
        }
    }
}

impl<S: Sample> Tones<S> for Partials<S> {
    fn block(&self) -> usize {
        self.fixed.block
    }

    fn next_block(&mut self, block: &mut Block<S>) {
        let Fixed { step, piece, .. } = self.fixed;
        if self.done == step {
            // Nobody moves it any more.
            self.gains[1 - self.last] = self.gains[self.last];
            self.airs[0] = self.airs[1];
            self.shares[0] = self.shares[1];
            self.done = 0;
        }
        let has_breath = self.has_breath();
        if has_breath && self.done % piece == 0 {
            if self.done == 0 {
                self.breathe(0);
            }
            let whites = whites(self.chance.of(NOISE).of(self.next));
            self.next = self.next.wrapping_add(1);
            self.noise.step(&whites, &self.fixed.breath);
            self.breathe(self.done + piece);
        }
        for side in block.iter_mut() {
            side.fill(S::ZERO);
        }
        for (group, carriers) in self.carriers.iter_mut().enumerate() {
            if !self.is_heard[group] {
                continue;
            }
            if group == 0 && has_breath {
                let [from, to] = &self.breaths;
                carriers.add_block([from, to], self.done % piece, piece, block);
            } else {
                let [from, to] = [1 - self.last, self.last].map(|end| &self.gains[end][group]);
                carriers.add_block([from, to], self.done, step, block);
            }
        }
        self.done += self.fixed.block;
    }

    fn played(&self) -> f64 {
        self.played
    }

    fn tell(&self, meetings: &mut Meetings, note: usize, share: f64) {
        let hertz = self.carriers.iter().flat_map(Carriers::hertz);
        for (place, (hertz, strength)) in hertz.zip(&self.strengths).enumerate() {
            let strength = share * strength;
            // The first one carries the note.
            if place == 0 {
                meetings.add_firm([note, place], *hertz, strength);
            } else {
                meetings.add([note, place], *hertz, strength);
            }
        }
    }

    fn come_back(&mut self) {
        self.yielding.come_back();
    }

    fn give_way(&mut self, place: usize) {
        self.yielding.give_way(place);
    }

    fn add_beside(&mut self, [left, right]: [&mut [S]; 2]) {
        const MOST: usize = 32;

        if self.touch.is_over() {
            return;
        }
        for (left, right) in left.chunks_mut(MOST).zip(right.chunks_mut(MOST)) {
            let mut noise = [S::ZERO; MOST];
            let noise = &mut noise[..left.len()];
            self.touch.add_to(noise);
            for ((left, right), noise) in left.iter_mut().zip(right).zip(noise) {
                *left += *noise;
                *right += *noise;
            }
        }
    }

    fn end_step(&mut self) -> bool {
        self.touch.end_step()
    }
}

/// The pitches of the partials of a note at this one.
fn hertz(hertz: f64, now: &Now, rate: f64) -> Each {
    let ratios = now.bank.ratios;
    ratios.map(|ratio| math::clamp(hertz * ratio, 1.0, 0.5 * rate))
}

/// Those of a group.
fn lanes(all: &Each, group: usize) -> [f64; LANES] {
    std::array::from_fn(|lane| all[group * LANES + lane])
}

/// Keeps the breath out of the lowest range, where a band as wide as [`BREATH_WIDTH`] is a rumble.
fn above_rumble(hertz: f64) -> f64 {
    let below = 150.0 / hertz;
    let squared = below * below;
    1.0 / (1.0 + squared * squared)
}

/// What turns the partials of a saw into those of a pulse, as far as it says.
#[derive(Debug, Clone, Copy)]
struct Pulse {
    depth: f64,
    /// The part of a cycle that it takes, and the gain with which it has the power of the saw.
    width: f64,
    gain: f64,
}

impl Pulse {
    /// A swing from -1 to 1 leads from an eighth of a cycle to a half.
    fn new(depth: f64, swing: f64) -> Self {
        let width = 0.315 + 0.185 * swing;
        Self {
            depth,
            width,
            gain: 1.0 / (3.0 * width * (1.0 - width)).sqrt(),
        }
    }

    /// The gain of a partial. In a mix of both waves the even ones go one after the other, and not at once
    /// as they would if the depth were the width.
    #[inline]
    fn gain(self, ratio: f64) -> f64 {
        let pulse = cycle(0.5 * self.width * ratio).abs() * self.gain;
        1.0 + self.depth * (pulse - 1.0)
    }
}

impl<S: Sample> MakeNode<S> for Additive {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let (rate, step) = (start.session().rate(), start.session().step());
        let steps = steps_per_second(start.session());
        let piece = step.samples().min(ControlStep::for_rate(rate).samples());
        let hz = f64::from(rate.hz());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let fixed = Fixed {
            rate: hz,
            step: step.samples(),
            piece,
            block: Carriers::<S, LANES>::new(rate, piece).block(),
            following: Following::new(rate, step),
            yields: math::exp(-1.0 / steps),
            breath: Spreads::new([BREATH_WIDTH; LANES], hz / number(piece)),
        };
        Ok(Running {
            output: start.place(OUT)?,
            places: Places::new(start)?,
            step,
            rate,
            step_seconds: 1.0 / steps,
            looks: Looks::new(start.session()),
            now: Now::default(),
            beating: Beating::default(),
            following: fixed.following,
            attack: 0.0,
            chord: None,
            swings: Swings::default(),
            rates: EnvelopeTimes::default().rates(rate),
            sustain: [1.0; 2],
            level: [0.0; 2],
            is_silent: true,
            meetings: Meetings::new(voices.places() * PARTIALS),
            sounds: Strikes::new(&voices, rate, step, || {
                Sound::new(Partials::new(fixed, rate, step))
            }),
            voices,
        })
    }
}

/// An [`Additive`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    step: ControlStep,
    rate: SampleRate,
    /// The length of a control step.
    step_seconds: f64,
    looks: Looks,
    now: Now,
    beating: Beating,
    following: Following,
    /// The time in which notes come, in seconds.
    attack: f64,
    chord: Option<Chord>,
    swings: Swings,
    rates: EnvelopeRates,
    /// The level of held notes at both ends of the control step.
    sustain: [f64; 2],
    /// The gain of all notes at both ends of the control step.
    level: [f64; 2],
    is_silent: bool,
    voices: Voices,
    sounds: Strikes<Sound<Partials<S>, S>, S>,
    meetings: Meetings,
}

impl<S: Sample> Running<S> {
    /// Finds out which partials give way.
    fn find_beats(&mut self) {
        let (voices, sounds) = (&self.voices, &mut self.sounds);
        if self.beating == Beating::Stays {
            for (place, _) in voices.sounding() {
                sounds.get(place).tones.come_back();
            }
            return;
        }
        find_beats(&mut self.meetings, voices, sounds, self.attack);
        let chord = self.chord.as_ref();
        let Some(chord) = chord.filter(|_| self.beating == Beating::GivesWayToChord) else {
            return;
        };
        for (place, _) in voices.sounding() {
            let tones = &mut sounds.get(place).tones;
            for partial in 1..PARTIALS {
                if meets_chord(
                    tones.carriers[partial / LANES].hertz()[partial % LANES],
                    chord,
                ) {
                    tones.give_way(partial);
                }
            }
        }
    }

    /// Does what the events before a sample of the control step lead to. A bend follows with the next step.
    fn hear(&mut self, chance: Chance, events: &[NoteEvent], sample: u64, first: usize) {
        if events.is_empty() {
            return;
        }
        for event in events {
            if let NoteAction::Chord { present, .. } = event.action {
                self.chord = Some(present);
            }
        }
        let (now, swings, rate) = (&self.now, &self.swings, f64::from(self.rate.hz()));
        let mut has_started = false;
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    has_started = true;
                    // A repeated note goes on from the one that still sounds. Out of step, both would cancel
                    // each other or add up, by chance.
                    let hertz = hertz(note.pitch(sample).hertz(), now, rate);
                    let same = |sound: &&mut Sound<Partials<S>, S>| {
                        let first = sound.tones.carriers[0].hertz()[0];
                        !sound.envelope.is_over() && is(first, hertz[0])
                    };
                    let before = sounds.iter_mut().filter(same).max_by(|one, other| {
                        let [one, other] = [one, other].map(|sound| sound.envelope.level());
                        one.total_cmp(&other)
                    });
                    let before = before.map(|sound| sound.tones.phases());
                    let sound = sounds.begin(place);
                    sound.start(first);
                    sound.tones.start(chance.of_note(note), now);
                    sound.tones.place(&hertz, first, now);
                    if let Some(before) = before {
                        sound.tones.join(&before);
                    }
                    sound.tones.follow(note, sample, now, swings, true);
                    sound.tones.touch(note, sample, now);
                }
                VoiceAction::Release { place, .. } => sounds.get(place).envelope.release(),
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.finish(place),
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        if !has_started || !self.looks.start() {
            return;
        }
        self.find_beats();
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            // Nobody has heard it yet, so what gives way has nothing to fade.
            if sound.is_unheard() {
                sound
                    .tones
                    .follow(voice.note(), sample, &self.now, &self.swings, true);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let places = &self.places;
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        let time = controls.parameter(places.movement_time);
        self.swings
            .begin(time.map(|time| time.0), self.step_seconds);
        if self.is_silent {
            // What came before a silence has no part in what follows, as the core may have left it out.
            self.swings.restart();
        }
        let said = [
            places.pitches.map(|place| controls.parameter(place).now.0),
            places.levels.map(|place| controls.parameter(place).now.0),
            places.decays.map(|place| controls.parameter(place).now.0),
        ];
        self.now.bank.follow(
            &said,
            controls.parameter(places.tuning).now,
            self.step_seconds,
        );
        // The gain at the cut.
        let stands = FRAC_1_SQRT_2 * math::db_to_gain(controls.parameter(places.resonance).now.0);
        // Those that act on whole tones would tick in a leap.
        let (following, is_silent) = (self.following, self.is_silent);
        let glide = |before, place| following.go(before, share(place), is_silent);
        let before = self.now;
        let width = glide(before.width, places.width);
        let apart = FRAC_PI_4 * (1.0 - width);
        self.now = Now {
            bank: before.bank,
            shares: [math::cos(apart), math::sin(apart)],
            start_phase: controls.parameter(places.start_phase).now,
            detune: controls.parameter(places.detune).now.0 * self.step_seconds,
            unison: glide(before.unison, places.unison),
            opens: 0.5 * self.step_seconds / controls.parameter(places.unison_time).now.0,
            breath: glide(before.breath, places.breath),
            touch: controls.parameter(places.touch).now,
            touch_seconds: controls.parameter(places.touch_time).now.0,
            pulse: glide(before.pulse, places.pulse),
            high_cut: controls.parameter(places.high_cut).now.0,
            bend: 1.0 / (stands * stands),
            sweep: controls.parameter(places.sweep).now.0,
            sweep_keeps: math::exp(
                -TIMES * self.step_seconds / controls.parameter(places.sweep_time).now.0,
            ),
            movement: glide(before.movement, places.movement),
            width,
            velocity: controls.parameter(places.velocity).now.0,
            pressure: controls.parameter(places.pressure).now.0,
            timbre: controls.parameter(places.timbre).now.0,
        };
        self.beating = controls.parameter(places.beating).now;
        self.attack = controls.parameter(places.attack).now.0;
        self.rates = EnvelopeTimes {
            attack: self.attack,
            decay: controls.parameter(places.decay).now.0,
            release: controls.parameter(places.release).now.0,
        }
        .rates(self.rate);
        let sustain = controls.parameter(places.sustain);
        self.sustain = [sustain.before.0, sustain.now.0];
        let level = controls.parameter(places.level);
        self.level = [level.before, level.now].map(|level| math::db_to_gain(level.0));

        let step = controls.sample() / self.step.samples() as u64;
        if self.looks.begin_step(step) {
            self.find_beats();
        }
        let end = controls.sample() + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            let tones = &mut self.sounds.get(place).tones;
            tones.follow(voice.note(), end, &self.now, &self.swings, false);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let first = piece.offset();
            self.hear(piece.chance(), piece.notes(), piece.sample(), first);
            let (rates, sustain) = (&self.rates, line(self.sustain, self.step));
            let (sum, [levels, ..]) =
                self.sounds
                    .compute(&self.voices, piece.frames(), |sound, _, sum, memory| {
                        let [levels, ..] = memory;
                        sound.envelope.process(rates, sustain, first, levels);
                        sound.add_to(sum, levels);
                    });
            line(self.level, self.step).write(first, levels);
            let mut output = piece.output(self.output);
            let sides = output.channel_array_mut::<2>().expect("it is stereo");
            for (side, sum) in sides.into_iter().zip(sum) {
                scale(side, sum, levels);
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        let activity = self.sounds.end_step(&mut self.voices);
        self.is_silent = activity == Activity::Resting;
        activity
    }
}

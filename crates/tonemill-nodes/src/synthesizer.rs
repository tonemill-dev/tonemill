//! An instrument that makes sound from simple waves, a filter and slow movement.
//!
//! ```
//! use tonemill_core::graph::NodeSpec;
//! use tonemill_core::registry::Registry;
//! use tonemill_core::unit::{Decibels, Hertz, Ratio, Seconds, Semitones};
//! use tonemill_nodes::synthesizer::{self, Synthesizer};
//!
//! let mut types = Registry::<f32>::new();
//! types.insert(Synthesizer::default())?;
//!
//! // A plucked bass: one oscillator an octave below the other one, and a filter that closes soon.
//! let bass = NodeSpec::new(synthesizer::NAME)
//!     .with_value(synthesizer::TUNING.at(1), Semitones(-12.0))
//!     .with_value(synthesizer::CUTOFF, Hertz(300.0))
//!     .with_value(synthesizer::FILTER_DECAY, Seconds(0.2))
//!     .with_value(synthesizer::SUSTAIN, Ratio(0.0))
//!     .with_value(synthesizer::DRIVE, Decibels(6.0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// The way of a note through these files: once in each control step, `instrument::Running` reads the
// parameters (`moment`) and moves the slow oscillators (`slow`) and what each note moves of its own
// (`voice::Motion`). It hears notes at their samples, and `Voices` tells it which slot plays them. The
// parameters decide which `sound::Stage` computes all voices, by the rate that they need. For each
// voice it reads the tables of both oscillators (`oscillate`, from `waves` and `unison`), adds ring and
// noise (`fill_lanes`), and lets up to four channels side by side through filter, `breath`, drive and
// envelope into the sum (`pass_on`). That comes down to the rate of the session once.

mod breath;
mod instrument;
mod moment;
#[cfg(feature = "presets")]
mod presets;
mod slow;
mod sound;
mod unison;
mod voice;
mod waves;

use std::sync::Arc;

use tonemill_core::data::{Content, Data, DataId};
use tonemill_core::node::{
    AudioInput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, Session, Start,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{
    Decibels, Hertz, Octaves, QuarterNotes, Rate, Ratio, Seconds, Semitones,
};
use tonemill_core::{Layout, Sample};

use crate::choices::names;
pub use crate::common::{NOTES, OUT};
use crate::common::{level, ratio, semitones};
use crate::tools::{GlideNotes, GlideTime, NoiseColour, Slope, VoiceMode};
use instrument::Running;

/// The name of the type.
pub const NAME: &str = "synthesizer";
/// Mono sound that modulates the frequency of all voices, as far as [`INPUT_MODULATION`] lets it.
pub const MODULATION: Key<AudioInput> = Key::new("modulation");
/// The setting for how many notes sound at once, from 1 to 64. It begins at 16. Notes that give way
/// fade beside them.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for the wave that each oscillator plays as [`Waveform::Own`]: the levels of its
/// harmonics from the first one on, as [`Data::Numbers`]. Only their proportions count. A second
/// oscillator without one takes that of the first.
pub const OWN_WAVE: Key<DataId> = Key::new("own wave");

/// The parameter for how many notes play at once. It begins as [`VoiceMode::Poly`].
pub const MODE: Key<VoiceMode> = Key::new("mode");
/// The parameter for how long the pitch takes from one note to the next, up to 5 seconds. It begins
/// at 0.001, where the pitch does not glide at all.
pub const GLIDE: Key<Seconds> = Key::new("glide");
/// The parameter for what the time of a glide is for. It begins as [`GlideTime::Step`].
pub const GLIDE_TIME: Key<GlideTime> = Key::new("glide time");
/// The parameter for the notes to which the pitch glides. It begins as [`GlideNotes::Overlapping`].
pub const GLIDE_NOTES: Key<GlideNotes> = Key::new("glide notes");
/// The parameter for where the waves are when a note starts. It begins as [`StartPhase::Chance`].
pub const START_PHASE: Key<StartPhase> = Key::new("start phase");

/// The parameter for the wave of each oscillator. Both begin as [`Waveform::Saw`]. Notes that sound
/// keep theirs.
pub const WAVE: Key<Waveform> = Key::new("wave");
/// The parameter for the wave of each oscillator between both of them: 0 is the [`WAVE`] of the first
/// one, and 1 that of the second one. It begins at 0 for the first and at 1 for the second one, so
/// each plays its own.
///
/// On the way, the harmonics of one wave go over into those of the other, as in a wavetable with two
/// waves, and the oscillator stays as strong as it is with its own. Only harmonics that are opposite in
/// both waves take away from each other.
pub const WAVE_POSITION: Key<Ratio> = Key::new("wave position");
/// The parameter for how far each oscillator is above the note, from -36 to 36 semitones.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The same for small steps, from -1 to 1 semitone. The second oscillator begins 0.08 higher.
///
/// Harmonics of both that are equally strong cancel each other once in each beat. Many harmonics do so
/// at different times, but two sines are gone altogether for a moment.
pub const FINE_TUNING: Key<Semitones> = Key::new("fine tuning");
/// The parameter for the level of each oscillator, up to 6 dB. It begins at -3 dB for both.
///
/// An oscillator without a level still modulates the other one, and is still in the ring.
pub const OSCILLATOR_LEVEL: Key<Decibels> = Key::new("oscillator level");
/// The parameter for the part of its cycle in which a pulse is high, from 0.02 to 0.98. It begins at
/// 0.5, where only odd harmonics are left.
pub const WIDTH: Key<Ratio> = Key::new("pulse width");
/// The parameter for how often each oscillator sounds in unison, from 1 to 9. It begins at 1. Notes
/// that sound keep theirs.
pub const UNISON_COUNT: Key<u32> = Key::new("unison");
/// The parameter for how far the outermost ones of these are from the note, up to 1 semitone. It
/// begins at 0.15.
pub const UNISON_DETUNE: Key<Semitones> = Key::new("unison detune");
/// The parameter for how far they lie between left and right. It begins at 0.7. In mono the level
/// changes by up to 1.5 dB with it.
pub const UNISON_SPREAD: Key<Ratio> = Key::new("unison spread");
/// The parameter for the level of both oscillators multiplied with each other, up to 6 dB. It begins
/// at silence.
///
/// Without unison, both start as they do for [`FREQUENCY_MODULATION`], so that a ring of two at the same
/// pitch hardly thumps. Saws and pulses leave more of a constant part than the other waves.
pub const RING_LEVEL: Key<Decibels> = Key::new("ring level");
/// The parameter for how far the second oscillator swings the frequency of the first one, from 0 to 2
/// times that frequency. It begins at 0.
///
/// Only the wave of the second one counts, not its level. Without unison, both start so that a second
/// one at the same pitch or an octave below leaves little of a constant part, with which a note would
/// thump. With a fixed [`START_PHASE`] that is the second one at its peak and the first one at 0, and
/// by chance it is anywhere in the same movement. It cannot work if the first one is a pulse with
/// another width than 0.5, and a saw as the second one leaves some of it, more with a deeper swing.
pub const FREQUENCY_MODULATION: Key<Ratio> = Key::new("frequency modulation");
/// The same for the sound at [`MODULATION`], which swings both oscillators. It begins at 0.
pub const INPUT_MODULATION: Key<Ratio> = Key::new("input modulation");
/// The parameter for the level of the noise, up to 6 dB. It begins at silence.
pub const NOISE_LEVEL: Key<Decibels> = Key::new("noise level");
/// The parameter for the colour of the noise. It begins as [`NoiseColour::Pink`]. Notes that sound
/// keep theirs.
pub const NOISE_COLOUR: Key<NoiseColour> = Key::new("noise colour");
/// The parameter for how much the noise differs between left and right, also that of the breath. It
/// begins at 0, where both sides are the same. At 1 they have nothing in common, and in mono the noise
/// is 3 dB softer.
pub const NOISE_WIDTH: Key<Ratio> = Key::new("noise width");
/// The parameter for the level of the breath against the tone, up to -10 dB. It begins at silence.
///
/// Breath is noise around each harmonic of a voice, behind its filter. It follows their pitch and their
/// levels, so it stays as far below the tone however loud that is. The level is that on a sine, and
/// waves with strong high harmonics get more. A note begins with more of it, most of which is gone
/// after 0.1 seconds.
pub const BREATH_LEVEL: Key<Decibels> = Key::new("breath level");

/// The parameter for the kind of the filter. It begins as [`Filtering::Low`]. Notes that sound keep
/// theirs.
pub const FILTER: Key<Filtering> = Key::new("filter");
/// The parameter for how steep the filter is. It begins as [`Slope::Db24`]. Notes that sound keep
/// theirs.
pub const SLOPE: Key<Slope> = Key::new("slope");
/// The parameter for the frequency of the filter, from 20 to 20,000 Hz. It begins at 1,800 Hz, from
/// where the envelope opens it.
pub const CUTOFF: Key<Hertz> = Key::new("cutoff");
/// The parameter for how much the filter raises what lies at its frequency. It begins at 0.2. At 1
/// the filter sounds by itself, and with [`KEY_TO_CUTOFF`] at 1 it can be played.
pub const RESONANCE: Key<Ratio> = Key::new("resonance");
/// The parameter for how far the sound of each voice is driven into a soft curve behind the filter,
/// up to 24 dB. It begins at 0, where nothing is bent. A loud sound keeps about its level. What is
/// quiet, or leaves little behind the filter, gets louder, by the whole drive at most.
///
/// A driven voice takes about ten times as long to compute.
pub const DRIVE: Key<Decibels> = Key::new("drive");
/// The parameter for how much the filter follows the pitch, around C4, often called key tracking or
/// key follow. 0 is off, and 1 is full. It begins at 0.4.
pub const KEY_TO_CUTOFF: Key<Ratio> = Key::new("key to cutoff");
/// The parameter for how far the filter envelope moves the filter, from -8 to 8 octaves. It begins at
/// 2.
pub const ENVELOPE_TO_CUTOFF: Key<Octaves> = Key::new("envelope to cutoff");
/// The parameter for how far the filter envelope moves the pitch, from -48 to 48 semitones. It begins
/// at 0.
pub const ENVELOPE_TO_PITCH: Key<Semitones> = Key::new("envelope to pitch");
/// The parameter for how much further the second oscillator swings the first one at the top of the
/// filter envelope, from -2 to 2. It begins at 0. Together with [`FREQUENCY_MODULATION`] it stays
/// between 0 and 2.
pub const ENVELOPE_TO_FREQUENCY_MODULATION: Key<Ratio> =
    Key::new("envelope to frequency modulation");
/// The parameter for how far each oscillator follows the filter envelope, from -1 to 1. It begins at
/// 0, where the envelope leaves its level alone.
///
/// At 1 the oscillator is as loud as [`OSCILLATOR_LEVEL`] says at the top of the envelope, and silent
/// where the envelope is at 0. At -1 it is the other way round, so the oscillator is also heard at the
/// very start of a note, and after its end once the envelope has gone. The ring and the depth of
/// modulation do not follow.
pub const ENVELOPE_TO_OSCILLATOR_LEVEL: Key<Ratio> = Key::new("envelope to oscillator level");

/// The parameter for how long a note takes to its full level, from 0.0001 to 10 seconds. It begins
/// at 0.005.
///
/// Below 0.001 it needs [`StartPhase::Fixed`], no unison, and a silent second oscillator if that
/// modulates or rings. Otherwise a note would begin with a click, and takes 0.001.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for how long it takes from there to the level of [`SUSTAIN`], from 0.001 to 20
/// seconds. It begins at 0.6.
pub const DECAY: Key<Seconds> = Key::new("decay");
/// The parameter for the level while a note is held. It begins at 0.7.
pub const SUSTAIN: Key<Ratio> = Key::new("sustain");
/// The parameter for how long a note fades after its end, from 0.001 to 20 seconds. It
/// begins at 0.3.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// As [`ATTACK`], for the filter envelope, which moves what the parameters from
/// [`ENVELOPE_TO_CUTOFF`] on say. It begins at 0.005.
pub const FILTER_ATTACK: Key<Seconds> = Key::new("filter attack");
/// As [`DECAY`], for the filter envelope. It begins at 0.6.
pub const FILTER_DECAY: Key<Seconds> = Key::new("filter decay");
/// As [`SUSTAIN`], for the filter envelope. It begins at 0.3.
pub const FILTER_SUSTAIN: Key<Ratio> = Key::new("filter sustain");
/// As [`RELEASE`], for the filter envelope. It begins at 0.3.
pub const FILTER_RELEASE: Key<Seconds> = Key::new("filter release");

/// The parameter for how fast each slow oscillator, or LFO, swings, from 0.01 to 20 Hz or from 1/16 to 64
/// quarter notes. They begin at 5 and 0.2 Hz.
///
/// In quarter notes it follows the bars while the transport runs. If the music jumps or the rate
/// moves, it is back with them after about two cycles, without a leap. Notes for which it starts anew
/// do not follow.
pub const SLOW_RATE: Key<Rate> = Key::new("slow rate");
/// The parameter for the wave of each slow oscillator. Both begin as [`SlowWave::Sine`].
pub const SLOW_WAVE: Key<SlowWave> = Key::new("slow wave");
/// The parameter that lets a slow oscillator start with each note, for that note alone. It begins
/// switched off: then all voices move together, and it starts with the first note after silence.
pub const SLOW_RESTART: Key<bool> = Key::new("slow restart");
/// The parameter for how long the movement of each slow oscillator takes to its full depth in a note,
/// up to 10 seconds. It begins at 0.001, where it is there from the start.
///
/// It grows slowly at first. Notes that sound keep their time, and a legato note goes on with the
/// movement of the one before.
pub const SLOW_FADE_IN: Key<Seconds> = Key::new("slow fade in");
/// The parameter for how far each slow oscillator moves the pitch, up to 12 semitones in both
/// directions. This and the other depths begin at 0.
pub const SLOW_TO_PITCH: Key<Semitones> = Key::new("slow to pitch");
/// The same for the width of a pulse, up to 0.48.
pub const SLOW_TO_WIDTH: Key<Ratio> = Key::new("slow to width");
/// The same for the [position](WAVE_POSITION) between both waves, up to 1. It moves both
/// oscillators, each as far as there is way left.
pub const SLOW_TO_WAVE_POSITION: Key<Ratio> = Key::new("slow to wave position");
/// The same for the filter, up to 5 octaves.
pub const SLOW_TO_CUTOFF: Key<Octaves> = Key::new("slow to cutoff");
/// The parameter for how much quieter each slow oscillator makes the voices at its lowest point, up
/// to 40 dB.
pub const SLOW_TO_LEVEL: Key<Decibels> = Key::new("slow to level");

/// The parameter for how much quieter the softest notes are, up to 60 dB. It begins at 20 dB.
pub const VELOCITY_TO_LEVEL: Key<Decibels> = Key::new("velocity to level");
/// The parameter for how much lower the filter is for the softest notes, up to 6 octaves. It begins
/// at 1.
pub const VELOCITY_TO_CUTOFF: Key<Octaves> = Key::new("velocity to cutoff");
/// The parameter for how much louder full pressure makes a note, up to 24 dB. It begins at 6 dB.
pub const PRESSURE_TO_LEVEL: Key<Decibels> = Key::new("pressure to level");
/// The parameter for how far full pressure moves the filter, up to 6 octaves. It begins at 1.
pub const PRESSURE_TO_CUTOFF: Key<Octaves> = Key::new("pressure to cutoff");
/// The parameter for how far the timbre of a note moves the filter, up to 6 octaves in both
/// directions. It begins at 2.
pub const TIMBRE_TO_CUTOFF: Key<Octaves> = Key::new("timbre to cutoff");
/// The parameter for how far the timbre of a note moves the width of a pulse, up to 0.48 in both
/// directions. It begins at 0.2.
pub const TIMBRE_TO_WIDTH: Key<Ratio> = Key::new("timbre to width");
/// The parameter for the level of everything, down to silence and up to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The value at which [`GLIDE`] and [`SLOW_FADE_IN`] take no time.
const AT_ONCE: f64 = 0.001;

/// The wave of an oscillator.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Waveform {
    /// All harmonics, bright and full.
    #[default]
    Saw,
    /// High for a part of its cycle that can move. Hollow in the middle, and thin at both ends.
    Pulse,
    /// Few harmonics, soft.
    Triangle,
    /// One harmonic.
    Sine,
    /// The one of the oscillator from [`OWN_WAVE`], or a sine if there is none.
    Own,
}

/// Where the waves of a note begin.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StartPhase {
    /// Anywhere, so that the notes of a chord spread. It follows from the id of the note and from the
    /// sample at which it starts.
    #[default]
    Chance,
    /// At the same place for every note, so that all attacks are the same.
    Fixed,
}

/// What the filter lets through.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Filtering {
    /// Everything.
    Off,
    /// What lies below its frequency.
    #[default]
    Low,
    /// What lies around it.
    Band,
    /// What lies above it.
    High,
}

/// How a slow oscillator moves. Steps take about 2 ms, so that they do not click.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SlowWave {
    /// Smoothly from the middle up, down and back.
    #[default]
    Sine,
    /// The same in straight lines.
    Triangle,
    /// Up in a line, and back at once.
    Rise,
    /// Down in a line, and back at once.
    Fall,
    /// High for one half of the cycle, and then low.
    Square,
    /// To another level at the start of each cycle.
    Random,
    /// To another level with each cycle as well, but smoothly all the way.
    Wander,
}

names! {
    Waveform {
        Saw: "saw",
        Pulse: "pulse",
        Triangle: "triangle",
        Sine: "sine",
        Own: "own",
    }
    StartPhase {
        Chance: "chance",
        Fixed: "fixed",
    }
    Filtering {
        Off: "off",
        Low: "low pass",
        Band: "band pass",
        High: "high pass",
    }
    SlowWave {
        Sine: "sine",
        Triangle: "triangle",
        Rise: "rise",
        Fall: "fall",
        Square: "square",
        Random: "random",
        Wander: "wander",
    }
}

/// A synthesizer with two oscillators, noise, a filter with drive for each voice, two envelopes and
/// two slow oscillators.
///
/// Its first note sounds without any setting. Every note bends, presses and changes its timbre on its
/// own. Without a note it gives exact silence and rests.
///
/// Voices are computed at twice the rate of the session. While something modulates a frequency at
/// audio rate, or rings, it is eight times the rate, and with [`DRIVE`] 32 times, or 16 times from
/// 88.2 kHz up. A profile with less oversampling lowers these. When a parameter leads from one of
/// them to another, both are heard for 5 ms, one fading into the other.
///
/// All synthesizers that are made by one value of this type, or by its clones, share the tables of
/// their waves.
#[derive(Debug, Default, Clone)]
pub struct Synthesizer {
    waves: waves::Library,
}

/// The settings of a [`Synthesizer`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
    own_waves: [Option<DataId>; 2],
}

impl NodeType for Synthesizer {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays notes with simple waves, a filter and slow movement, for basses, pads, leads and more."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let voices = Description::whole(
            VOICES,
            "How many notes can sound at once, after which older ones give way to new ones.",
            1..=64,
            16,
        )?;
        let meaning = "the level of each harmonic, from the first one on".into();
        let own_wave = Description::data(
            OWN_WAVE,
            "A wave of your own, for an oscillator whose wave is set to own, where the second one takes \
             that of the first if it has none.",
            Content::Numbers { meaning },
        )
        .repeated(2);
        Ok(Descriptions::settings([voices, own_wave])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let own_wave = |place| {
            let given = settings.by_name(OWN_WAVE.name(), place);
            given.map(|_| settings.get(OWN_WAVE.at(place))).transpose()
        };
        Ok(Settings {
            voices: settings.get(VOICES)?,
            own_waves: [own_wave(0)?, own_wave(1)?],
        })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let parameters = playing()?
            .into_iter()
            .chain(oscillators()?)
            .chain(noise()?)
            .chain(filter()?)
            .chain(envelopes()?)
            .chain(slow_oscillators()?)
            .chain(expression()?);
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_listening_input(
                MODULATION,
                "A tone that makes the pitch swing so fast that new tones appear, once the input \
                 modulation is turned up.",
                Channels::Fixed(Layout::mono()),
            )
            .with_audio_output(
                OUT,
                "All notes together.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters)?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

type Described = Result<Vec<Description>, NodeError>;

/// A number of decibels from 0 on.
fn decibels(
    key: Key<Decibels>,
    text: &'static str,
    highest: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Decibels(0.0)..=Decibels(highest);
    let number = Description::number(key, text, range, Decibels(default))?;
    Ok(number.in_steps_of(Decibels(0.1))?)
}

fn octaves(
    key: Key<Octaves>,
    text: &'static str,
    range: [f64; 2],
    default: f64,
) -> Result<Description, NodeError> {
    let range = Octaves(range[0])..=Octaves(range[1]);
    let number = Description::number(key, text, range, Octaves(default))?;
    Ok(number.in_steps_of(Octaves(0.1))?)
}

fn seconds(
    key: Key<Seconds>,
    text: &'static str,
    range: [f64; 2],
    step: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Seconds(range[0])..=Seconds(range[1]);
    let number = Description::number(key, text, range, Seconds(default))?;
    Ok(number.logarithmic()?.in_steps_of(Seconds(step))?)
}

/// How notes follow each other.
fn playing() -> Described {
    Ok(vec![
        Description::choice(
            MODE,
            "Poly plays chords, mono plays one note at a time, and legato is mono without a new \
             attack while notes overlap.",
            VoiceMode::default(),
        )?,
        seconds(
            GLIDE,
            "How long the pitch slides from one note to the next, where the lowest value lets it \
             jump.",
            [AT_ONCE, 5.0],
            0.001,
            AT_ONCE,
        )?,
        Description::choice(
            GLIDE_TIME,
            "Whether each slide takes the time of the glide, or each octave of it does.",
            GlideTime::default(),
        )?,
        Description::choice(
            GLIDE_NOTES,
            "Whether the pitch slides only to notes that overlap with the one before, or to all.",
            GlideNotes::default(),
        )?,
        Description::choice(
            START_PHASE,
            "By chance the notes of a chord spread and each attack differs a little, and fixed makes \
             all attacks the same, which suits drums.",
            StartPhase::default(),
        )?,
    ])
}

/// What makes the sound.
fn oscillators() -> Described {
    Ok(vec![
        Description::choice(
            WAVE,
            "The colour of the tone: saw is bright, pulse is hollow, triangle is soft, and sine is \
             the purest, for notes that start from then on.",
            Waveform::default(),
        )?
        .repeated(2),
        ratio(
            WAVE_POSITION,
            "Which wave the oscillator plays: 0 is that of the first oscillator, 1 that of the second \
             one, and between them one turns into the other.",
            [0.0, 1.0],
            0.0,
        )?
        .repeated_with([0.0, 1.0].map(Ratio))?,
        semitones(
            TUNING,
            "How far the oscillator plays above or below the note, where 12 is an octave.",
            [-36.0, 36.0],
            1.0,
            0.0,
        )?
        .repeated(2),
        semitones(
            FINE_TUNING,
            "How far the oscillator plays above or below the note in small steps, so that both \
             beat slowly against each other and sound wider, or fade out and in as two equal sines \
             do.",
            [-1.0, 1.0],
            0.01,
            0.0,
        )?
        .repeated_with([Semitones(0.0), Semitones(0.08)])?,
        level(
            OSCILLATOR_LEVEL,
            "How loud the oscillator is, down to silence.",
            6.0,
            -3.0,
        )?
        .repeated(2),
        ratio(
            WIDTH,
            "How long each cycle of a pulse is high: 0.5 is hollow, and further away it gets \
             thinner.",
            [0.02, 0.98],
            0.5,
        )?
        .repeated(2),
        Description::whole(
            UNISON_COUNT,
            "How many slightly different copies of the oscillator play together, where more is \
             bigger and softer, for notes that start from then on.",
            1..=9,
            1,
        )?
        .repeated(2),
        semitones(
            UNISON_DETUNE,
            "How far the copies in unison are out of tune: a little is lush, and a lot is rough.",
            [0.0, 1.0],
            0.01,
            0.15,
        )?
        .repeated(2),
        ratio(
            UNISON_SPREAD,
            "How far the copies in unison lie apart between left and right.",
            [0.0, 1.0],
            0.7,
        )?
        .repeated(2),
        level(
            RING_LEVEL,
            "How loud both oscillators are multiplied with each other, which sounds metallic if they \
             are tuned apart.",
            6.0,
            f64::NEG_INFINITY,
        )?,
        ratio(
            FREQUENCY_MODULATION,
            "How far the second oscillator makes the pitch of the first one swing, from a little edge \
             to bells and noise.",
            [0.0, 2.0],
            0.0,
        )?,
        ratio(
            INPUT_MODULATION,
            "How far the sound at the modulation input makes the pitch of all voices swing.",
            [0.0, 2.0],
            0.0,
        )?,
    ])
}

/// What sounds beside it.
fn noise() -> Described {
    Ok(vec![
        level(
            NOISE_LEVEL,
            "How loud noise is beside the oscillators, for wind and attacks.",
            6.0,
            f64::NEG_INFINITY,
        )?,
        Description::choice(
            NOISE_COLOUR,
            "White noise hisses, pink noise is as strong in the bass as in the highs, and brown noise is \
             dark as a distant waterfall, for notes that start from then on.",
            NoiseColour::default(),
        )?,
        ratio(
            NOISE_WIDTH,
            "How much the noise and the breath differ between left and right, from the middle to all \
             around.",
            [0.0, 1.0],
            0.0,
        )?,
        level(
            BREATH_LEVEL,
            "How loud breath is around the tone, against the tone itself: -30 suits a flute, and much \
             more sounds like wind.",
            -10.0,
            f64::NEG_INFINITY,
        )?,
    ])
}

/// What shapes it.
fn filter() -> Described {
    Ok(vec![
        Description::choice(
            FILTER,
            "Which part of the sound is left: low pass makes it darker, high pass thinner, and band \
             pass leaves the middle, for notes that start from then on.",
            Filtering::default(),
        )?,
        Description::choice(
            SLOPE,
            "How steeply the filter takes away the rest for each octave, for notes that start from \
             then on.",
            Slope::default(),
        )?,
        Description::number(
            CUTOFF,
            "Where the filter begins to take away, so that with a low pass more is brighter.",
            Hertz(20.0)..=Hertz(20_000.0),
            Hertz(1_800.0),
        )?
        .logarithmic()?
        .in_steps_of(Semitones(1.0))?,
        ratio(
            RESONANCE,
            "How much the filter stresses the place where it begins, up to a whistle of its own at \
             the end.",
            [0.0, 1.0],
            0.2,
        )?,
        decibels(
            DRIVE,
            "More makes each note warmer at first and then distorted, and quiet or dark sound louder, \
             for about ten times as much computing.",
            24.0,
            0.0,
        )?,
        ratio(
            KEY_TO_CUTOFF,
            "How far the filter follows the keys, often called key tracking or key follow: 0 is \
             off, and 1 is full, so that all keys have the same colour.",
            [0.0, 1.0],
            0.4,
        )?,
        octaves(
            ENVELOPE_TO_CUTOFF,
            "How far the filter envelope opens the filter at the start of a note, or closes it below \
             0.",
            [-8.0, 8.0],
            2.0,
        )?,
        semitones(
            ENVELOPE_TO_PITCH,
            "How far the filter envelope moves the pitch at the start of a note, for kicks and \
             effects.",
            [-48.0, 48.0],
            1.0,
            0.0,
        )?,
        ratio(
            ENVELOPE_TO_FREQUENCY_MODULATION,
            "How much further the second oscillator makes the pitch of the first one swing while the \
             filter envelope is up, so that a note begins bright and settles.",
            [-2.0, 2.0],
            0.0,
        )?,
        ratio(
            ENVELOPE_TO_OSCILLATOR_LEVEL,
            "How far the oscillator, but not its ring or its modulation, follows the filter envelope: \
             at 1 it fades out with it, as the strike of a key does, and at -1 it is heard while the \
             envelope is down, also at the very start and after the end.",
            [-1.0, 1.0],
            0.0,
        )?
        .repeated(2),
    ])
}

/// How it begins and ends.
fn envelopes() -> Described {
    Ok(vec![
        seconds(
            ATTACK,
            "How long a note takes to its full level, where less than 0.001 needs the fixed start phase, \
             no unison, and a silent second oscillator if that modulates or rings.",
            [0.0001, 10.0],
            0.0001,
            0.005,
        )?,
        seconds(
            DECAY,
            "How long a note then takes down to the level at which it is held.",
            [0.001, 20.0],
            0.001,
            0.6,
        )?,
        ratio(
            SUSTAIN,
            "The level at which a note is held, where 0 lets it die away.",
            [0.0, 1.0],
            0.7,
        )?,
        seconds(
            RELEASE,
            "How long a note fades after its end.",
            [0.001, 20.0],
            0.001,
            0.3,
        )?,
        seconds(
            FILTER_ATTACK,
            "How long the filter envelope, which can also move the pitch and the oscillators, takes to \
             its highest point.",
            [0.0001, 10.0],
            0.0001,
            0.005,
        )?,
        seconds(
            FILTER_DECAY,
            "How long the filter envelope then takes down to where it is held.",
            [0.001, 20.0],
            0.001,
            0.6,
        )?,
        ratio(
            FILTER_SUSTAIN,
            "Where the filter envelope stays while a note is held.",
            [0.0, 1.0],
            0.3,
        )?,
        seconds(
            FILTER_RELEASE,
            "How long the filter envelope takes back to its start after the end of a note.",
            [0.001, 20.0],
            0.001,
            0.3,
        )?,
    ])
}

/// What moves it slowly.
fn slow_oscillators() -> Described {
    Ok(vec![
        Description::rate(
            SLOW_RATE,
            "How fast the slow oscillator (LFO) swings, or how long a swing takes in time with the \
             music.",
            Hertz(0.01)..=Hertz(20.0),
            QuarterNotes(0.0625)..=QuarterNotes(64.0),
            Rate::Hertz(5.0),
        )?
        .logarithmic()?
        .in_steps_of(Hertz(0.01))?
        .repeated_with([5.0, 0.2].map(Rate::Hertz))?,
        Description::choice(
            SLOW_WAVE,
            "How the slow oscillator (LFO) moves: smoothly, in lines, in steps, or by chance, where random \
             jumps and wander drifts.",
            SlowWave::default(),
        )?
        .repeated(2),
        Description::switch(
            SLOW_RESTART,
            "When on, the movement begins anew with each note, and otherwise all notes move \
             together.",
            false,
        )
        .repeated(2),
        seconds(
            SLOW_FADE_IN,
            "How long the slow oscillator takes to its full depth after a note has started, as when \
             a player lets the vibrato come in late.",
            [AT_ONCE, 10.0],
            0.001,
            AT_ONCE,
        )?
        .repeated(2),
        semitones(
            SLOW_TO_PITCH,
            "How far the slow oscillator moves the pitch, where a little is a vibrato.",
            [0.0, 12.0],
            0.01,
            0.0,
        )?
        .repeated(2),
        ratio(
            SLOW_TO_WIDTH,
            "How far the slow oscillator moves the width of a pulse, which sounds like several \
             oscillators.",
            [0.0, 0.48],
            0.0,
        )?
        .repeated(2),
        ratio(
            SLOW_TO_WAVE_POSITION,
            "How far the slow oscillator moves both oscillators between their two waves, so that \
             overtones come and go.",
            [0.0, 1.0],
            0.0,
        )?
        .repeated(2),
        octaves(
            SLOW_TO_CUTOFF,
            "How far the slow oscillator moves the filter, for sweeps and pulsing chords.",
            [0.0, 5.0],
            0.0,
        )?
        .repeated(2),
        decibels(
            SLOW_TO_LEVEL,
            "How much quieter the slow oscillator makes the sound at its lowest point, for a \
             tremolo.",
            40.0,
            0.0,
        )?
        .repeated(2),
    ])
}

/// What the player does.
fn expression() -> Described {
    Ok(vec![
        decibels(
            VELOCITY_TO_LEVEL,
            "How much quieter soft notes are than hard ones, where 0 makes all equally loud.",
            60.0,
            20.0,
        )?,
        octaves(
            VELOCITY_TO_CUTOFF,
            "How much darker soft notes are than hard ones.",
            [0.0, 6.0],
            1.0,
        )?,
        decibels(
            PRESSURE_TO_LEVEL,
            "How much louder a key makes its note when it is pressed further.",
            24.0,
            6.0,
        )?,
        octaves(
            PRESSURE_TO_CUTOFF,
            "How much brighter a key makes its note when it is pressed further.",
            [0.0, 6.0],
            1.0,
        )?,
        octaves(
            TIMBRE_TO_CUTOFF,
            "How far the timbre of a note, such as a finger that slides along its key, moves the \
             filter.",
            [0.0, 6.0],
            2.0,
        )?,
        ratio(
            TIMBRE_TO_WIDTH,
            "How far the timbre of a note moves the width of a pulse.",
            [0.0, 0.48],
            0.2,
        )?,
        level(LEVEL, "How loud everything is, down to silence.", 12.0, 0.0)?,
    ])
}

impl<S: Sample> MakeNode<S> for Synthesizer {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let rate = start.session().rate();
        let own = |id| {
            let refused = |reason| NodeError::refused(OWN_WAVE, reason);
            match &*start.data(id)? {
                Data::Numbers(levels) => waves::own(levels, rate).map_err(refused),
                _ => Err(refused("it is no list of numbers".to_owned())),
            }
        };
        let [first, second] = settings.own_waves;
        let first = first.map(own).transpose()?.map(Arc::new);
        let second = second.map(own).transpose()?.map(Arc::new);
        let own = [first.clone(), second.or(first)];
        let voices = usize::try_from(settings.voices).unwrap_or(usize::MAX);
        Running::new(start, voices, own, self.waves.waves(rate))
    }
}

//! A piano: a grand or an upright.

use std::ops::Range;
use std::sync::Arc;

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, DescriptionError, Descriptions, Key, Values};
use tonemill_core::profile::Fidelity;
use tonemill_core::unit::{Decibels, Degrees, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{AudioMut, ControlStep, Layout, NoteEvent, Sample, SampleRate, math};

mod board;
mod even;
mod four;
mod microphones;
mod numbers;
#[cfg(feature = "presets")]
mod presets;
mod sound;
mod strings;
mod uneven;

use self::board::{Bank, Crossing, highest};
use self::microphones::{Delay, HIGHS_FROM, LOWS_TO, Microphones, Past, Placed, follows};
use self::sound::{Sound, channels};
use self::strings::{Along, BoardTuning, Felt, Instrument, Shared, Tuned};
use crate::choices::names;
use crate::common::{Library, activity, level, ratio, samples, semitones};
pub use crate::common::{NOTES, OUT};
use crate::strike::{Strike, Strikes};
use crate::tools::{
    Factor, Memory, PhaseResponse, Playing, Raiser, VoiceAction, Voices, number, whole,
};

/// The name of the type.
pub const NAME: &str = "piano";
/// The setting for the kind of piano. It begins with the [`Grand`](Kind::Grand).
pub const KIND: Key<Kind> = Key::new("kind");
/// The setting for the panels of an upright. They begin [`On`](Panels::On). A grand has none, so there it changes nothing.
///
/// As with every setting, changing it silences what rings. How much brighter a piano is without them is up to
/// [`BRIGHTNESS_WITHOUT_PANELS`].
pub const PANELS: Key<Panels> = Key::new("panels");
/// The setting for how many notes ring at once, from 1 to 64. It begins at 32.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for the rate at which the piano is computed. It begins as the quality says.
///
/// At half the rate, notes begin at every other sample. At the usual rates the piano is heard about a tenth of
/// a millisecond later, and its highest partials two to four times as late. That is no single number of samples, and too
/// little for a graph to delay all that plays beside it, so the latency is 0 as with a synthesizer. The highs
/// are a trace louder.
pub const COMPUTING_RATE: Key<ComputingRate> = Key::new("computing rate");
/// The setting for how many pairs of microphones there are, 1 or 2. It begins at 1.
///
/// The second one is heard at an output of its own, [`SECOND`], and takes less time to compute than a second piano. Each
/// has its own [`MICROPHONES`], [`TO_THE_TREBLE`], [`ALONG_THE_STRINGS`], [`DISTANCE`], [`SPREAD`], [`PATTERN`] and
/// [`ANGLE`], the first one [at](Key::at) 0 and the second one at 1. Whether the pair that is further away hears
/// everything later is up to [`LINED_UP`].
pub const PAIRS: Key<u32> = Key::new("pairs");
/// What the second of two [pairs](PAIRS) of microphones hears, in stereo.
pub const SECOND: Key<AudioOutput> = Key::new("second pair");
/// The parameter for the pedal that lifts all dampers, from 0 to 1. It begins at 0. In between, the
/// dampers only touch the strings.
pub const SUSTAIN_PEDAL: Key<Ratio> = Key::new("sustain pedal");
/// The parameter for whether the dampers finish what a change of pedal begins. It begins on.
///
/// A change is a jump of the [`SUSTAIN_PEDAL`] from fully down to fully up, within two control steps at
/// most, as switches and notation programs make it. They are often down again long before dampers can have
/// done anything. What only the pedal held then fades until it is silent. So do notes whose keys go up
/// before the pedal is down again, as long as dampers would still be at work. A note that a key holds until
/// then rings on. Half a pedal, and any way through the places between, are no change and are followed as
/// they are.
///
/// Off, a short lift of the pedal thins the sound and no more, also as a jump.
pub const WHOLE_PEDAL_CHANGES: Key<bool> = Key::new("whole pedal changes");
/// The parameter for how hard the felt of the hammers is, from 0 to 1, for the notes that start from then
/// on. It begins at 0.5. Soft notes are dark as they are, and change little below half.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
/// The parameter for how thick the strip of felt is that hangs between hammers and strings, from 0, which is
/// none, to 1, for the notes that start from then on. It begins at 0. Half is the strip that many uprights
/// have for the hours in which others sleep. More is darker and quieter, and leaves the knock as loud against
/// the tone as it was.
pub const FELT: Key<Ratio> = Key::new("felt");
/// The parameter for the knock of the hammers, from silence to 12 dB, for the notes that start from then
/// on. It begins at 0.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for how long all strings ring, from 0.1 to 4 times as long as is natural. It begins at
/// 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for how firmly the dampers stop a note when it ends, and all that rings along when the
/// pedal goes up, from 0 to 1. It begins at 0.5.
pub const DAMPING: Key<Ratio> = Key::new("damping");
/// The parameter for how loud the strings that are not struck ring along, from silence to 18 dB, where 0 is
/// what is usual, at which it begins. With the [`SUSTAIN_PEDAL`] these are all strings, and without it only
/// the highest ones, which have no dampers. Those that ring already follow it at once.
pub const RINGING_ALONG: Key<Decibels> = Key::new("ringing along");
/// The parameter for the tuning, from -24 to 24 semitones. It begins at 0.
///
/// The soundboard goes along with it, so keys stay as even as they are. While anything sounds, it does so from where it
/// was, or notes that ring would change their level. So notes that are struck after a long glide are less even, until the
/// piano has been silent.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how much wider each octave is than a tuner makes it on this piano, from -0.5 to 0.5
/// semitones, counted from the A at 440 Hz. It begins at 0. The soundboard does not go along with it, so with much of it
/// high keys are less even.
pub const STRETCH: Key<Semitones> = Key::new("stretch");
/// The parameter for how much of the velocity counts, for level and brightness, from 0 to 1, for the notes that
/// start from then on. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much brighter hard strikes are than soft ones, from 0 to 1, for the notes that
/// start from then on. It begins at 0.5, as on real pianos. At 0 all of them have the color of a strike of
/// middle strength. It leaves the level alone.
pub const VELOCITY_TO_BRIGHTNESS: Key<Ratio> = Key::new("velocity to brightness");
/// The parameter for how late a hammer can arrive, by chance, from 0 to 20 ms, for the notes that start from then
/// on. It begins at 0.5 ms. At 0 each one arrives at the sample of its note. The key, its damper and the pedal
/// never wait, so there is no latency.
pub const LOOSE_TIMING: Key<Seconds> = Key::new("loose timing");
/// The parameter for how much stronger or weaker each note can be than it was played, by chance, from 0 to 0.3
/// of its strength, for the notes that start from then on. It begins at 0. No note gets stronger than the
/// strongest one. It comes after what [`VELOCITY`] leaves of the differences.
pub const LOOSE_STRENGTH: Key<Ratio> = Key::new("loose strength");
/// The parameter for how much pressure damps a note, from 0 to 1. It begins at 0, as a key of a
/// piano does nothing more once it is down.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre changes the brightness, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");
/// The parameter for whether two [pairs](PAIRS) of microphones hear a note at the same time, wherever they are. It begins
/// on, and is there only if there are two.
///
/// Off, the pair that is further away hears everything as much later as it does in the air. That gives more depth. But
/// in the mix, the two then take the same pitches from each other in all notes, the lower the further they are apart.
/// While the piano sounds, the pair gets there slowly, within some seconds, as its pitch has to stay.
pub const LINED_UP: Key<bool> = Key::new("lined up");
/// The parameter for where a pair of microphones is. The first one begins over the [`Strings`](Microphone::Strings), and
/// the second one in [`Front`](Microphone::Front) of the piano.
///
/// While notes ring, a pair can go elsewhere, and so with all that follows about places. Levels take some tenths of a
/// second for that. When a note reaches each microphone changes so slowly that its pitch stays, within 3 cents, and at
/// once for the notes that start from then on. How much later one pair hears than the other is the same for all notes,
/// and changes slowly until the piano is silent.
pub const MICROPHONES: Key<Microphone> = Key::new("microphones");
/// The parameter for how far a pair of microphones is moved to the treble, from -1.5 to 1.5 meters. It begins at 0.
///
/// The pair does not turn towards the piano on its way. So microphones that face away from each other hear it more and more
/// on one side.
pub const TO_THE_TREBLE: Key<Plain> = Key::new("to the treble");
/// The parameter for how far a pair of microphones is moved along the strings, away from the hammers, from -1.5 to 1.5
/// meters. It begins at 0.
pub const ALONG_THE_STRINGS: Key<Plain> = Key::new("along the strings");
/// The parameter for how far away a pair of microphones is, from a quarter to four times as far as is usual in its place.
/// It begins at 1.
pub const DISTANCE: Key<Plain> = Key::new("distance");
/// The parameter for how far the microphones of a pair are apart, from 0, where both are in one point, to twice as far as
/// is usual for a spaced pair in their place. It begins at 0.
///
/// What is between them makes each key sooner at one of them. That is wide, but in mono many keys lose some of their
/// partials, and some of them much. Two in one point lose next to nothing there.
pub const SPREAD: Key<Plain> = Key::new("spread");
/// The parameter for how much the microphones of a pair hear by the direction from which sound comes, from 0 to 1. It
/// begins at 0.5.
///
/// 0 is an omni, which hears all directions alike, 0.5 a cardioid, which does not hear what is behind it, and 1 a figure of
/// eight, which does not hear what is beside it. Two omnis without any [`SPREAD`] are mono.
///
/// A key comes from a region of the soundboard and not from a point. So where a figure of eight faces past a key, that
/// key gets weaker on its side, the less so the closer it is, and never falls silent.
pub const PATTERN: Key<Ratio> = Key::new("pattern");
/// The parameter for how far the microphones of a pair face away from each other, from 0 to 180 degrees. It begins at 110,
/// which is usual for two crossed cardioids. With a [`PATTERN`] of 0 it changes nothing.
pub const ANGLE: Key<Degrees> = Key::new("angle");
/// The parameter for how much louder the highs of an upright are without its [`PANELS`], and its strings and hammers
/// themselves, from 0 to 12 dB. It begins at 6, and is there only if the panels are off and the piano is no grand, which has
/// none.
///
/// At 0 the piano sounds as with its panels on. More is louder in front of it as well, most of all for high keys. Only
/// microphones in front of the soundboard hear all of it: behind it this changes nothing, and over the open top hardly
/// anything, unless they are further away. Notes that ring follow it within some tenths of a second.
pub const BRIGHTNESS_WITHOUT_PANELS: Key<Decibels> = Key::new("brightness without panels");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// What kind of piano a [`Piano`] is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// A grand piano, with a deep bass that rings for long.
    #[default]
    Grand,
    /// A tall upright, close to a small grand, with less of the lowest tones and slower dampers.
    TallUpright,
    /// A small upright, with softer hammers, a rough bass with more of their knock, and slow dampers.
    SmallUpright,
}

/// The panels of an upright [`Piano`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Panels {
    /// Both are on. Only for microphones at the strings, the lower one is off.
    #[default]
    On,
    /// The panels above and below the keys are off, and the lid is up. Microphones in front of the piano hear more of the
    /// highs, and of strings and hammers themselves. So the piano is louder there, most of all its high keys. Behind it
    /// nothing changes, and hardly anything over its top, unless they are further away.
    Off,
}

/// The rate at which a [`Piano`] is computed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ComputingRate {
    /// The whole one with full [fidelity](Fidelity), as in a render, and half of it with reduced
    /// fidelity, as in a draft.
    #[default]
    ByQuality,
    /// Half the rate of the session, which takes much less time to compute.
    ///
    /// It is the whole rate where the highest partials of the piano would not fit into half of it, which is
    /// at rates a little below 44.1 kHz and lower, and where a rate or a control step cannot be halved.
    Half,
    /// The rate of the session, whatever the quality of the rest is.
    Whole,
}

/// Where the microphones of a [`Piano`] are.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Microphone {
    /// Over the hammers.
    Hammers,
    /// Over the middle of the strings.
    #[default]
    Strings,
    /// At the ears of the player.
    Player,
    /// Where the case curves in, under the open lid.
    Crook,
    /// Behind the piano, past the end of the longest strings.
    Behind,
    /// In front of the open lid, some meters away.
    Front,
}

names! {
    Kind {
        Grand: "grand",
        TallUpright: "tall upright",
        SmallUpright: "small upright",
    }
    Panels {
        On: "on",
        Off: "off",
    }
    ComputingRate {
        ByQuality: "by quality",
        Half: "half",
        Whole: "whole",
    }
    Microphone {
        Hammers: "hammers",
        Strings: "strings",
        Player: "player",
        Crook: "crook",
        Behind: "behind",
        Front: "front",
    }
}

impl ComputingRate {
    /// Half the rate of a session and its control step, if the piano is to be computed at that.
    fn half(self, session: &Session) -> Option<(SampleRate, ControlStep)> {
        let is_half = match self {
            Self::ByQuality => session.profile().fidelity() == Fidelity::Reduced,
            Self::Half => true,
            Self::Whole => false,
        };
        let (hz, samples) = (session.rate().hz(), session.step().samples());
        if !is_half || hz % 2 != 0 {
            return None;
        }
        let rate = SampleRate::new(hz / 2)?;
        let has_all = highest(rate) >= highest(session.rate());
        has_all.then_some((rate, ControlStep::new(samples / 2)?))
    }
}

/// A grand piano or an upright with all its keys, computed from what is known of hammers, strings and soundboards.
///
/// The hammer of each key meets its strings, is pressed and is thrown back. How long that takes makes a
/// note dark or brilliant, and gives it its knock. The strings pull at the bridge together, lose their
/// sound fast, drift apart, and sing on. All of it is heard through one soundboard, which makes no two
/// keys alike. All this belongs to the piano: it is the same for each note of a key, and in each session.
///
/// A note rings while it is held, and with the [`SUSTAIN_PEDAL`] after its end as well. Then the other strings
/// ring along. The highest keys have no dampers.
///
/// It is heard through two crossed cardioids in one point, which lose next to nothing in mono. Two omnis, with a
/// [`PATTERN`] of 0 and a [`SPREAD`] of 1, are wider.
///
/// All pianos that are made by one value of this type, or by its clones, share what is computed of
/// their keys. It takes much longer to compute than any other node takes to be made, and stays for as long
/// as one of these values does, as in the [registry](tonemill_core::registry::Registry) of a core. So
/// [prepare](tonemill_core::control::Preparer::prepare) an edit that adds a piano before the music needs one,
/// and drop it. Every later piano of the same [`KIND`] with the same [`COMPUTING_RATE`] in effect is there at
/// once.
#[derive(Debug, Default, Clone)]
pub struct Piano {
    /// What is computed of each [`Kind`].
    instruments: [Library; 3],
}

/// The settings of a [`Piano`].
#[derive(Debug, Clone)]
pub struct Settings {
    kind: Kind,
    panels: Panels,
    voices: u32,
    pairs: u32,
    computing_rate: ComputingRate,
}

impl Settings {
    /// Whether it is an upright whose panels are off.
    fn has_no_panels(&self) -> bool {
        self.kind != Kind::Grand && self.panels == Panels::Off
    }
}

impl NodeType for Piano {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays a grand piano or an upright."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let kind = Description::choice(
            KIND,
            "What kind of piano it is, from a grand to a small upright with a rough bass and slow dampers.",
            Kind::default(),
        )?;
        let panels = Description::choice(
            PANELS,
            "Whether the panels of an upright are on or off, where off is brighter, and a grand has none.",
            Panels::default(),
        )?;
        let voices = Description::whole(
            VOICES,
            "How many notes ring at once before the quietest one that has ended makes room.",
            1..=64,
            32,
        )?;
        let computing_rate = Description::choice(
            COMPUTING_RATE,
            "At which rate the piano is computed, against that of the session, where half takes less time and \
             changes the sound a trace, and by quality a draft takes half and a render the whole.",
            ComputingRate::default(),
        )?;
        let pairs = Description::whole(
            PAIRS,
            "How many pairs of microphones hear the piano, each with an output and controls of its own, so \
             that a close and a distant sound can be mixed.",
            1..=2,
            1,
        )?;
        Ok(Descriptions::settings([
            kind,
            voices,
            computing_rate,
            pairs,
            panels,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            kind: settings.get(KIND)?,
            panels: settings.get(PANELS)?,
            voices: settings.get(VOICES)?,
            pairs: settings.get(PAIRS)?,
            computing_rate: settings.get(COMPUTING_RATE)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let parameters = parameters()?
            .into_iter()
            .chain(of_microphones(settings.pairs)?)
            .chain(
                settings
                    .has_no_panels()
                    .then(brightness_without_panels)
                    .transpose()?,
            )
            .chain((settings.pairs > 1).then(|| {
                Description::switch(
                    LINED_UP,
                    "When on, both pairs of microphones hear a note at the same time, so that they mix well.",
                    true,
                )
            }));
        let stereo = Channels::Fixed(Layout::stereo());
        let description = NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_audio_output(
                OUT,
                "The sound of all notes, always in stereo.",
                stereo.clone(),
            )
            .with_parameters(Descriptions::parameters(parameters)?);
        if settings.pairs == 1 {
            return Ok(description);
        }
        let text = "The same as the second pair of microphones hears it, in stereo.";
        Ok(description.with_audio_output(SECOND, text, stereo))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

/// The descriptions of all parameters that are there once.
fn parameters() -> Result<[Description; 17], NodeError> {
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok([
        share(
            SUSTAIN_PEDAL,
            "Lifts the dampers, so that notes ring on after their end.",
            0.0,
        )?,
        Description::switch(
            WHOLE_PEDAL_CHANGES,
            "When on, a pedal that jumps up and is soon down again still ends all notes that only it held.",
            true,
        ),
        share(
            HARDNESS,
            "How hard the felt of the hammers is, where more is brighter and half is usual, for notes \
             that start from then on, while soft notes are dark as they are and change little below half.",
            0.5,
        )?,
        level(
            NOISE,
            "How loud the knock of the hammers is, where 0 is usual, for notes that start from then on.",
            12.0,
            0.0,
        )?,
        Description::number(
            DECAY,
            "How long notes ring, as a multiple of what is natural.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?,
        share(
            DAMPING,
            "More stops a note sooner after its end, none lets it ring on, and half is usual.",
            0.5,
        )?,
        level(
            RINGING_ALONG,
            "How loud the strings that are not struck ring along while the pedal is down, where 0 is usual.",
            18.0,
            0.0,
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
            "How much wider each octave is than a tuner makes it.",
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
            "How firmly pressing a key down further damps its note.",
            0.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes it brighter or darker while it rings.",
            1.0,
        )?,
        level(LEVEL, "How loud the instrument is.", 12.0, 0.0)?,
        share(
            VELOCITY_TO_BRIGHTNESS,
            "How much brighter hard strikes are than soft ones, for notes that start from then on.",
            0.5,
        )?,
        share(
            FELT,
            "How thick a strip of felt mutes the hammers, for notes that start from then on.",
            0.0,
        )?,
        Description::number(
            LOOSE_TIMING,
            "How late each hammer can arrive, by chance, for notes that start from then on, where 0 is exact.",
            Seconds(0.0)..=Seconds(0.02),
            Seconds(0.000_5),
        )?
        .in_steps_of(Seconds(0.000_1))?,
        ratio(
            LOOSE_STRENGTH,
            "By which part of its strength each note can be stronger or weaker, by chance, for notes that start from then on.",
            [0.0, 0.3],
            0.0,
        )?,
    ])
}

/// The description of the parameter that is there only for an upright without panels.
fn brightness_without_panels() -> Result<Description, DescriptionError> {
    Description::number(
        BRIGHTNESS_WITHOUT_PANELS,
        "How much louder the highs of an upright are in front of it than with its panels on, which changes nothing \
         behind it.",
        Decibels(0.0)..=Decibels(12.0),
        Decibels(numbers::OPEN),
    )?
    .in_steps_of(Decibels(0.1))
}

/// Where each of so many pairs begins.
const BEGINS_AT: [Microphone; 2] = [Microphone::Strings, Microphone::Front];

/// The descriptions of the parameters that each of so many pairs of microphones has.
fn of_microphones(pairs: u32) -> Result<[Description; 7], DescriptionError> {
    let plain = |key, text, from, to, default| {
        Description::number(key, text, Plain(from)..=Plain(to), Plain(default))
    };
    let step = Plain(0.01);
    let usual = Placed::at(Microphone::default());
    Ok([
        Description::choice(MICROPHONES, "Where the microphones are.", Microphone::default())?
            .repeated_with(BEGINS_AT.into_iter().take(pairs as usize))?,
        plain(
            TO_THE_TREBLE,
            "How many meters the microphones are moved to the treble, or to the bass below 0.",
            -1.5,
            1.5,
            0.0,
        )?
        .in_steps_of(step)?
        .repeated(pairs),
        plain(
            ALONG_THE_STRINGS,
            "How many meters the microphones are moved along the strings, away from the hammers, or the other \
             way below 0.",
            -1.5,
            1.5,
            0.0,
        )?
        .in_steps_of(step)?
        .repeated(pairs),
        plain(
            DISTANCE,
            "How far away the microphones are, as a multiple of what is usual where they are.",
            0.25,
            4.0,
            1.0,
        )?
        .logarithmic()?
        .in_steps_of(step)?
        .repeated(pairs),
        plain(
            SPREAD,
            "How far apart the microphones are, as a multiple of what is usual for a wide pair where they are, \
             where 0 is one point, which is best in mono.",
            0.0,
            2.0,
            usual.spread,
        )?
        .in_steps_of(step)?
        .repeated(pairs),
        Description::number(
            PATTERN,
            "How much the microphones hear by direction, where 0 is omni, a half is cardioid and 1 is figure of eight.",
            Ratio(0.0)..=Ratio(1.0),
            Ratio(usual.pattern),
        )?
        .in_steps_of(Ratio(0.01))?
        .repeated(pairs),
        Description::number(
            ANGLE,
            "How many degrees the microphones face away from each other, which does nothing where they are omnis.",
            Degrees(0.0)..=Degrees(180.0),
            Degrees(usual.angle),
        )?
        .in_steps_of(Degrees(1.0))?
        .repeated(pairs),
    ])
}

impl<S: Sample> MakeNode<S> for Piano {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(if settings.pairs == 1 {
            Heard::ByOne(Running::new(self, settings, start)?)
        } else {
            Heard::ByTwo(Running::new(self, settings, start)?)
        })
    }
}

/// A [`Piano`] in a graph, with as many pairs of microphones as there are.
///
/// Each number has a type of its own, so that a second one costs nothing where there is none.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "there are few pianos, and each stays where it is"
)]
enum Heard<S> {
    ByOne(Running<S, 1, { channels(1) }>),
    ByTwo(Running<S, 2, { channels(2) }>),
}

impl<S: Sample> Node<S> for Heard<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        match self {
            Self::ByOne(piano) => piano.begin_step(controls),
            Self::ByTwo(piano) => piano.begin_step(controls),
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        match self {
            Self::ByOne(piano) => piano.compute(stretch),
            Self::ByTwo(piano) => piano.compute(stretch),
        }
    }

    fn end_step(&mut self) -> Activity {
        match self {
            Self::ByOne(piano) => piano.end_step(),
            Self::ByTwo(piano) => piano.end_step(),
        }
    }
}

impl<S: Sample, const PAIRS: usize, const CHANNELS: usize> Running<S, PAIRS, CHANNELS> {
    fn new(piano: &Piano, settings: &Settings, start: &Start<'_>) -> Result<Self, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let half = settings.computing_rate.half(session);
        let touch = whole(numbers::TOUCH * f64::from(rate.hz())) as u64;
        // From here on, all of the piano has the rate at which it is computed.
        let (rate, step) = half.unwrap_or((rate, step));
        let body = settings.kind.body();
        let [grand, tall, small] = &piano.instruments;
        let instruments = match settings.kind {
            Kind::Grand => grand,
            Kind::TallUpright => tall,
            Kind::SmallUpright => small,
        };
        let instrument = instruments.get(rate, || Instrument::<S>::new(body, rate));
        let along = Along::new(body);
        let along_banks = along.banks(Tuned::USUAL, rate);
        let pairs = (0..settings.pairs).map(|pair| {
            Pair::new(
                pair,
                start,
                [half.is_some(), PAIRS > 1],
                (rate, step),
                &instrument,
            )
        });
        let mut running = Self {
            pairs: pairs.collect::<Result<_, _>>()?,
            places: Places {
                pedal: start.place(SUSTAIN_PEDAL)?,
                has_whole_changes: start.place(WHOLE_PEDAL_CHANGES)?,
                hardness: start.place(HARDNESS)?,
                felt: start.place(FELT)?,
                noise: start.place(NOISE)?,
                decay: start.place(DECAY)?,
                damping: start.place(DAMPING)?,
                ringing_along: start.place(RINGING_ALONG)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                velocity_to_brightness: start.place(VELOCITY_TO_BRIGHTNESS)?,
                loose_timing: start.place(LOOSE_TIMING)?,
                loose_strength: start.place(LOOSE_STRENGTH)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                level: start.place(LEVEL)?,
            },
            sounds: Strikes::new(&voices, rate, step, || {
                Sound::new(rate, step, instrument.clone())
            }),
            ended: along_banks[0].clone(),
            is_changing: false,
            pedal_before: 0.0,
            ending: memory(step),
            along_banks,
            along,
            instrument,
            tuned: Tuned::USUAL,
            board_tuning: BoardTuning::default(),
            is_silent: true,
            aside: [(); 2].map(|()| memory(step)),
            input: memory(step),
            rate,
            step,
            is_raised: half.is_some(),
            is_lined_up: (PAIRS > 1).then(|| start.place(LINED_UP)).transpose()?,
            brightness_without_panels: settings
                .has_no_panels()
                .then(|| start.place(BRIGHTNESS_WITHOUT_PANELS))
                .transpose()?,
            touch,
            offset: 0,
            now: Now::default(),
            voices,
        };
        running.wait(true, true);
        Ok(running)
    }
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    pedal: Place<Ratio>,
    has_whole_changes: Place<bool>,
    hardness: Place<Ratio>,
    felt: Place<Ratio>,
    noise: Place<Decibels>,
    decay: Place<Plain>,
    damping: Place<Ratio>,
    ringing_along: Place<Decibels>,
    tuning: Place<Semitones>,
    stretch: Place<Semitones>,
    velocity: Place<Ratio>,
    velocity_to_brightness: Place<Ratio>,
    loose_timing: Place<Seconds>,
    loose_strength: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
    level: Place<Decibels>,
}

/// The values of the parameters at the end of a control step.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Now {
    pedal: f64,
    hammer: Felt,
    noise: f64,
    decay: f64,
    damping: f64,
    tuning: f64,
    stretch: f64,
    velocity: f64,
    /// How many samples late a hammer can arrive.
    late: usize,
    /// By which part of its strength a note can be off.
    off: f64,
    pressure: f64,
    timbre: f64,
}

impl Places {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>, rate: SampleRate) -> Now {
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        Now {
            pedal: share(self.pedal),
            hammer: Felt {
                hardness: share(self.hardness),
                brightens: share(self.velocity_to_brightness),
                strip: share(self.felt),
            },
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            decay: controls.parameter(self.decay).now.0,
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
            late: samples(controls.parameter(self.loose_timing).now, rate),
            off: share(self.loose_strength),
            pressure: share(self.pressure),
            timbre: share(self.timbre),
        }
    }
}

impl Now {
    fn tuned(&self) -> Tuned {
        Tuned {
            tuning: self.tuning,
            stretch: self.stretch,
            decay: self.decay,
        }
    }

    /// The same for what a change of pedal ends: the pedal does not lift its dampers again.
    fn with_dampers(self) -> Self {
        let pedal = if self.pedal > PEDAL_UP {
            0.0
        } else {
            self.pedal
        };
        Self { pedal, ..self }
    }

    /// How much the dampers do, against what is usual without the pedal.
    fn damps(&self) -> f64 {
        let twice = 2.0 * self.damping;
        let firm = if twice <= 1.0 {
            twice * twice * twice
        } else {
            math::powf(numbers::RELEASE_FIRMEST, twice - 1.0)
        };
        let lifted = 1.0 - self.pedal;
        firm * lifted * lifted
    }
}

/// What chance decides of a note: how late its hammer is, and how strong.
const LATE: u64 = 0;
const OFF: u64 = 1;

/// From here on the pedal is fully down, as the dampers do next to nothing.
const PEDAL_DOWN: f64 = 0.9;
/// Up to here it is fully up.
const PEDAL_UP: f64 = 0.1;

/// A pair of microphones, with all that it hears by itself.
#[derive(Debug)]
struct Pair<S> {
    output: Place<AudioOutput>,
    places: OfPair,
    microphones: Microphones,
    /// The way across the soundboard, and the board itself, which both sides move.
    crossing: Crossing,
    board: Bank<S, 2>,
    /// How fast each filter follows: for the strings themselves, for what comes from nearby and for the lows.
    follow: [S; 3],
    /// Where they are, for each microphone.
    held: [[S; 3]; 2],
    /// What [`now`](Self::now) gave a control step before.
    before: [f64; 5],
    /// If there is another pair, what comes later here than there.
    later: Option<Later<S>>,
    /// What there is only at half the rate.
    raised: Option<Raised<S>>,
    /// Memory for a control step: what moves the soundboard, and what is heard.
    forces: [Box<[S]>; 2],
    heard: [Box<[S]>; 2],
}

/// The places of the parameters of a pair of microphones.
#[derive(Debug)]
struct OfPair {
    at: Place<Microphone>,
    moved: [Place<Plain>; 2],
    distance: Place<Plain>,
    spread: Place<Plain>,
    pattern: Place<Ratio>,
    angle: Place<Degrees>,
}

impl OfPair {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>, open: f64) -> Placed {
        let plain = |place| controls.parameter::<Plain>(place).now.0;
        Placed {
            at: controls.parameter(self.at).now,
            moved: self.moved.map(plain),
            distance: plain(self.distance),
            spread: plain(self.spread),
            pattern: controls.parameter(self.pattern).now.0,
            angle: controls.parameter(self.angle).now.0,
            open,
        }
    }
}

/// How much later a pair hears everything than the one that is closer.
#[derive(Debug)]
struct Later<S> {
    past: [Past<S>; 2],
    delay: Delay,
    /// What it was a control step before.
    before: f64,
    /// The samples until nothing of the past is left, and how many those are at first.
    left: usize,
    all: usize,
}

impl<S: Sample> Later<S> {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        let past = [(); 2].map(|()| Past::of_pairs(rate, step));
        Self {
            all: past[0].count(),
            past,
            delay: Delay::default(),
            before: 0.0,
            left: 0,
        }
    }

    /// Holds sound back, from a sample of a control step on.
    fn process(&mut self, [from, step]: [usize; 2], sound: [&mut [S]; 2]) {
        let is_steady = self.delay.is_steady(self.before);
        for (past, sound) in self.past.iter_mut().zip(sound) {
            past.take(sound);
            let count = sound.len();
            if is_steady {
                let [first, rest] = past.later(count, self.delay.now);
                sound[..first.len()].copy_from_slice(first);
                sound[first.len()..].copy_from_slice(rest);
                continue;
            }
            for (sample, sound) in sound.iter_mut().enumerate() {
                let share = number(from + sample + 1) / number(step);
                let delay = self.before + share * (self.delay.now - self.before);
                *sound = past.between([sample, count], delay);
            }
        }
    }

    /// Ends a control step in which nothing came in or something did, and tells whether nothing is left.
    fn end_step(&mut self, is_silent: bool, step: usize) -> bool {
        self.left = if is_silent {
            self.left.saturating_sub(step)
        } else {
            self.all
        };
        self.left == 0
    }
}

impl<S: Sample> Pair<S> {
    fn new(
        pair: u32,
        start: &Start<'_>,
        [is_raised, has_other]: [bool; 2],
        (rate, step): (SampleRate, ControlStep),
        instrument: &Instrument<S>,
    ) -> Result<Self, NodeError> {
        let placed = Placed::at(BEGINS_AT[pair as usize]);
        let mut all = Self {
            output: start.place([OUT, SECOND][pair as usize])?,
            places: OfPair {
                at: start.place(MICROPHONES.at(pair))?,
                moved: [
                    start.place(TO_THE_TREBLE.at(pair))?,
                    start.place(ALONG_THE_STRINGS.at(pair))?,
                ],
                distance: start.place(DISTANCE.at(pair))?,
                spread: start.place(SPREAD.at(pair))?,
                pattern: start.place(PATTERN.at(pair))?,
                angle: start.place(ANGLE.at(pair))?,
            },
            microphones: Microphones::new(
                instrument.body.case,
                rate,
                step,
                &instrument.levels,
                placed,
                Arc::clone(&instrument.evens),
            ),
            crossing: Crossing::new(rate),
            board: instrument.bank.clone(),
            follow: [numbers::CLOSE_FROM, HIGHS_FROM, LOWS_TO]
                .map(|hertz| S::from_f64(follows(hertz, rate))),
            held: [[S::ZERO; 3]; 2],
            before: [0.0; 5],
            later: has_other.then(|| Later::new(rate, step)),
            raised: is_raised.then(|| Raised::new(start.session())),
            forces: [(); 2].map(|()| memory(step)),
            heard: [(); 2].map(|()| memory(step)),
        };
        all.hear_from_there();
        all.before = all.now();
        Ok(all)
    }

    /// Goes on to where the parameters say, or is there at once. `open` is as in [`Placed`].
    fn begin_step(&mut self, controls: &Controls<'_, S>, open: f64, at_once: bool) {
        self.before = self.now();
        if self
            .microphones
            .go(self.places.read(controls, open), at_once)
        {
            self.hear_from_there();
            if at_once {
                self.before = self.now();
            }
        }
    }

    fn hear_from_there(&mut self) {
        let tones = self.microphones.tones.iter();
        self.board
            .hear_by(tones.map(|tone| tone.map(|level| level.now)));
    }

    /// How much is heard of the strings themselves and is lost of the lows, on both sides, and how far those are apart.
    fn now(&self) -> [f64; 5] {
        let [close, other_close] = self.microphones.close;
        let [lost, other_lost] = self.microphones.lost;
        let all = [close, other_close, lost, other_lost, self.microphones.apart];
        all.map(|level| level.now)
    }

    /// Hears the next samples, from one of a control step on: the force on the soundboard with how much more there is of
    /// the highs, and the strings that ring along, in the middle and at the sides.
    fn hear(
        &mut self,
        [from, step]: [usize; 2],
        forces: &[&mut [S]],
        highs: &[&mut [S]],
        [middle, side]: [&[S]; 2],
        levels: &[S],
    ) {
        let frames = levels.len();
        // Counted for each sample, as a sum would depend on where a control step is cut.
        let now = self.now();
        let line = |which: usize, factor: f64| {
            let [before, now] = [self.before[which], now[which]].map(|level| factor * level);
            let grows = (now - before) / number(step);
            let [begins, grows] = [before + grows, grows].map(S::from_f64);
            move |sample: usize| begins + grows * S::from_f64(number(from + sample))
        };
        let apart = line(4, 1.0);
        let near = math::db_to_gain(numbers::CLOSE);
        let close = [line(0, near), line(1, near)];
        let lost = [line(2, 1.0), line(3, 1.0)];

        let [follow_close, follow_highs, follow_lows] = self.follow;
        let sides = self.forces.iter_mut().zip(forces.iter().zip(highs));
        for ((all, (force, highs)), (held, sign)) in
            sides.zip(self.held.iter_mut().zip([-S::ONE, S::ONE]))
        {
            let along = middle.iter().zip(side);
            let parts = force.iter().zip(&**highs).zip(along);
            for (sample, (all, ((force, highs), (middle, side)))) in
                all.iter_mut().zip(parts).enumerate()
            {
                held[1] += follow_highs * (*highs - held[1]);
                *all = *force + *highs - held[1] + *middle + sign * apart(sample) * *side;
            }
        }
        // What is heard of the strings themselves does not cross the soundboard.
        let [left, right] = self.heard.each_mut().map(|heard| &mut heard[..frames]);
        let parts = self.forces.iter().zip([&mut *left, &mut *right]);
        for (((force, direct), held), close) in parts.zip(&mut self.held).zip(&close) {
            for (sample, (direct, force)) in direct.iter_mut().zip(&**force).enumerate() {
                held[0] += follow_close * (*force - held[0]);
                *direct = close(sample) * (*force - held[0]);
            }
        }
        let [one, other] = self.forces.each_mut().map(|force| &mut force[..frames]);
        self.crossing.process([&mut *one, &mut *other]);
        self.board
            .add([&*one, &*other], |_| S::ONE, [&mut *left, &mut *right]);
        for ((side, held), lost) in [left, right].into_iter().zip(&mut self.held).zip(&lost) {
            for (sample, (sound, level)) in side.iter_mut().zip(levels).enumerate() {
                held[2] += follow_lows * (*sound - held[2]);
                *sound = (*sound - lost(sample) * held[2]) * *level;
            }
        }
        if let Some(later) = &mut self.later {
            later.process(
                [from, step],
                self.heard.each_mut().map(|heard| &mut heard[..frames]),
            );
        }
    }

    /// Writes what it has heard to its output.
    fn give(
        &mut self,
        [from, frames]: [usize; 2],
        here: Range<usize>,
        mut output: AudioMut<'_, S>,
    ) {
        let sides: [&mut [S]; 2] = output.channel_array_mut().expect("it is stereo");
        let heard = self.heard.each_ref().map(|heard| &heard[..frames]);
        if let Some(raised) = &mut self.raised {
            raised.raise(from, heard);
            for (side, raised) in sides.into_iter().zip(&raised.sound) {
                side.copy_from_slice(&raised[here.clone()]);
            }
        } else {
            for (side, heard) in sides.into_iter().zip(heard) {
                side.copy_from_slice(heard);
            }
        }
    }

    /// Ends a control step in which nothing came in or something did, and tells whether nothing is left.
    fn end_step(&mut self, is_silent: bool, step: usize) -> bool {
        let is_silent = self.board.end_step() && is_silent;
        if is_silent {
            self.crossing.rest();
            self.held = [[S::ZERO; 3]; 2];
        }
        // While other strings ring on, these come to an end, and numbers next to nothing take long to compute.
        self.crossing.end_step();
        let least = S::from_f64(f32::MIN_POSITIVE.into());
        for held in self.held.iter_mut().flatten() {
            if held.abs() < least {
                *held = S::ZERO;
            }
        }
        let is_later = self
            .later
            .as_mut()
            .is_some_and(|later| !later.end_step(is_silent, step));
        let is_raised = self.raised.as_mut().is_none_or(Raised::end_step);
        is_silent && !is_later && is_raised
    }
}

/// The way from half the rate to that of the session, for both sides.
#[derive(Debug)]
struct Raised<S> {
    raisers: [Raiser<S>; 2],
    /// A control step at the rate of the session.
    sound: [Box<[S]>; 2],
}

impl<S: Sample> Raised<S> {
    fn new(session: &Session) -> Self {
        // Nobody has to wait for it. All that plays beside a node with latency would have to be delayed.
        let phase = PhaseResponse::Minimum;
        let raiser = || Raiser::new(Factor::X2, session.profile().fidelity(), phase);
        Self {
            raisers: [(); 2].map(|()| raiser()),
            sound: [(); 2].map(|()| memory(session.step())),
        }
    }

    /// Raises the samples from a place in the control step on.
    fn raise(&mut self, from: usize, sound: [&[S]; 2]) {
        let ways = self.raisers.iter_mut().zip(&mut self.sound);
        for ((raiser, raised), sound) in ways.zip(sound) {
            raiser.process(sound, &mut raised[2 * from..2 * (from + sound.len())]);
        }
    }

    /// Ends a control step, and tells whether nothing is left.
    fn end_step(&mut self) -> bool {
        let is_silent = self.raisers.end_step();
        if is_silent {
            // The next sound can begin at the second sample of a pair, of which nobody computes the first.
            for sound in &mut self.sound {
                sound.fill(S::ZERO);
            }
        }
        is_silent
    }
}

/// Memory for a control step.
fn memory<S: Sample>(step: ControlStep) -> Box<[S]> {
    vec![S::ZERO; step.samples()].into()
}

/// A [`Piano`] in a graph, with some pairs of microphones and the [channels] for them.
#[derive(Debug)]
struct Running<S, const PAIRS: usize, const CHANNELS: usize> {
    pairs: Box<[Pair<S>]>,
    places: Places,
    now: Now,
    /// The rate at which it is computed, and a control step at that.
    rate: SampleRate,
    step: ControlStep,
    /// Whether that is half the rate of the session.
    is_raised: bool,
    /// Whether all pairs hear a note at the same time, if there are more than one.
    is_lined_up: Option<Place<bool>>,
    /// How much louder highs are in front of it than with panels, if it is an upright that has none.
    brightness_without_panels: Option<Place<Decibels>>,
    /// The sample of the session's control step at which the next stretch begins.
    offset: usize,
    /// How many samples of the session a hammer touches strings that ring.
    touch: u64,
    voices: Voices,
    /// The forces of all notes on the soundboard, and what the microphones hear of them.
    sounds: Strikes<Sound<S, PAIRS>, S, CHANNELS>,
    /// The strings that ring along, with dampers and without, and how they are tuned.
    along: Along,
    along_banks: [Bank<S, 1>; 2],
    instrument: Shared<S>,
    /// What a change of pedal ends of those with dampers.
    ended: Bank<S, 1>,
    /// The pedal has jumped up, and is not down again.
    is_changing: bool,
    /// Where the pedal was before the last control step, or 0 if that belongs to a change already.
    pedal_before: f64,
    tuned: Tuned,
    board_tuning: BoardTuning,
    is_silent: bool,
    /// Memory for a control step: the strings that ring along, in the middle and at the sides, and what sets them in motion.
    aside: [Box<[S]>; 2],
    input: Box<[S]>,
    /// The part of the force that is of notes which a change of pedal ends.
    ending: Box<[S]>,
}

impl<S: Sample, const PAIRS: usize, const CHANNELS: usize> Running<S, PAIRS, CHANNELS> {
    /// How many samples of the session there are for one that is computed.
    const fn ratio(&self) -> usize {
        if self.is_raised { 2 } else { 1 }
    }

    /// The first sample to compute that is not before a sample of the session, both in the control step.
    const fn place(&self, sample: usize) -> usize {
        sample.div_ceil(self.ratio())
    }

    /// Lets each pair be as much later than the closest one as it is further away, unless they are lined up.
    fn wait(&mut self, is_lined_up: bool, at_once: bool) {
        let firsts = self.pairs.iter().map(|pair| pair.microphones.first);
        let first = firsts.fold(f64::MAX, math::min);
        for pair in &mut self.pairs {
            let further = (pair.microphones.first - first).round();
            let to = if is_lined_up { 0.0 } else { further };
            if let Some(later) = &mut pair.later {
                later.before = later.delay.now;
                later.delay.go(to, &pair.microphones.pace);
                if at_once {
                    later.delay = Delay::at(to);
                    later.before = to;
                }
            }
        }
    }

    /// Finds out whether the pedal [changes](WHOLE_PEDAL_CHANGES) in a control step.
    fn change_pedal(&mut self, controls: &Controls<'_, S>) {
        let pedal = controls.parameter(self.places.pedal);
        let has_whole_changes = controls.parameter(self.places.has_whole_changes).now;
        let is_up = pedal.now.0 <= PEDAL_UP;
        // Behind a latency that is no whole number of control steps, a jump takes two of them.
        let was_down = math::max(self.pedal_before, pedal.before.0) >= PEDAL_DOWN;
        self.pedal_before = pedal.before.0;
        if has_whole_changes && is_up && was_down {
            self.pedal_before = 0.0;
            self.is_changing = true;
            for (place, _) in self.voices.sounding() {
                self.sounds.get(place).pedal_up(&self.now);
            }
        } else if self.is_changing && !is_up {
            self.is_changing = false;
            for (place, _) in self.voices.sounding() {
                self.sounds.get(place).pedal_down();
            }
            self.ended.take(&mut self.along_banks[0]);
        }
    }

    /// Does what the events of a sample lead to.
    fn hear(&mut self, chance: Chance, sample: u64, events: &[NoteEvent]) {
        let (now, touch, ratio) = (&self.now, self.touch, self.ratio() as u64);
        let (pairs, offset) = (&self.pairs, self.place(self.offset));
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    let pitch = note.pitch(sample).semitones();
                    let chance = chance.of_note(note);
                    let waits = whole(number(now.late) * chance.of(LATE).share());
                    let arrives = sample + ratio * waits as u64;
                    let touches = arrives..arrives + touch;
                    for sound in sounds.iter_mut() {
                        if (sound.pitch - pitch).abs() < 0.5 {
                            sound.strike_again(sample, &touches);
                        }
                    }
                    let off = now.off * (2.0 * chance.of(OFF).share() - 1.0);
                    let sound = sounds.begin(place);
                    sound.strike(note, now, sample, waits, off);
                    sound.begins_at(pairs.iter().map(|pair| &pair.microphones), offset);
                }
                VoiceAction::Release { place, .. } => sounds.get(place).release(),
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => {
                    sounds.get(place).hold();
                    sounds.finish(place);
                }
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        self.follow(sample, false);
    }

    /// Lets the notes go from a sample to where they are at the end of the control step.
    fn follow(&mut self, sample: u64, is_all: bool) {
        let samples = self.step.samples();
        let end = sample + (samples * self.ratio() - self.offset) as u64;
        let ahead = samples - self.place(self.offset);
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            if is_all || sound.is_behind(voice.note()) {
                sound.follow(voice.note(), &self.now, end, ahead);
            }
        }
    }
}

impl<S: Sample, const PAIRS: usize, const CHANNELS: usize> Node<S> for Running<S, PAIRS, CHANNELS> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls, self.rate);
        self.offset = 0;
        let open = self.brightness_without_panels.map_or(1.0, |place| {
            math::db_to_gain(controls.parameter(place).now.0)
        });
        for pair in &mut self.pairs {
            pair.begin_step(controls, open, self.is_silent);
        }
        let is_lined_up = self
            .is_lined_up
            .is_none_or(|place| controls.parameter(place).now);
        self.wait(is_lined_up, self.is_silent);
        for (place, _) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            for (index, pair) in self.pairs.iter().enumerate() {
                sound.heard_by(index, &pair.microphones);
            }
        }
        self.change_pedal(controls);
        let tuned = self.now.tuned();
        let before = self.tuned.tuning;
        let board = &mut self.board_tuning;
        if board.follow(before, tuned.tuning, self.is_silent) {
            for pair in &mut self.pairs {
                let turns = self.instrument.turns(self.board_tuning.by, self.rate);
                pair.board.turn_by(turns);
            }
        }
        if tuned != self.tuned {
            self.tuned = tuned;
            for (index, bank) in self.along_banks.iter_mut().enumerate() {
                bank.turn_by(self.along.turns(index, tuned, self.rate));
            }
            self.ended.turn_by(self.along.turns(0, tuned, self.rate));
        }
        let damped = [
            (&mut self.along_banks[0], self.now),
            (&mut self.ended, self.now.with_dampers()),
        ];
        for (bank, now) in damped {
            bank.damp(now.damps() * numbers::ALONG_DAMPED, self.rate);
        }
        self.follow(controls.sample(), true);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            self.offset = piece.offset();
            if !piece.notes().is_empty() {
                self.hear(piece.chance(), piece.sample(), piece.notes());
            }
            let here = self.offset..self.offset + piece.frames();
            let [from, to] = [here.start, here.end].map(|sample| self.place(sample));
            let (frames, step) = (to - from, self.step);
            let ending = &mut self.ending[..frames];
            ending.fill(S::ZERO);
            let (mut sounds, [first, second, silence]) =
                self.sounds
                    .compute(&self.voices, frames, |sound, _, sum, [one, more, most]| {
                        sound.add_rest(sum, [&mut *one, more, most]);
                        if sound.is_ending() {
                            for (ending, one) in ending.iter_mut().zip(&*one) {
                                *ending += *one;
                            }
                        }
                    });
            let (force, heard) = sounds.split_at_mut(1);
            let force = &*force[0];
            let input = &mut self.input[..frames];
            let pedal = piece.parameter(self.places.pedal).line(step);
            pedal.write(from, first);
            // What a change ends would otherwise set the strings in motion that ring for the new harmony.
            let lasting = force
                .iter()
                .zip(&*ending)
                .map(|(force, ending)| *force - *ending);
            for ((input, force), pedal) in input.iter_mut().zip(lasting).zip(&*first) {
                *input = force * *pedal;
            }
            let [damped, open] = &mut self.along_banks;
            first.copy_from_slice(force);
            // Behind the strings, so that those that ring already get quieter as well.
            let ringing_along = piece.parameter(self.places.ringing_along).line(step);
            ringing_along.write(from, second);
            let [middle, side] = self.aside.each_mut().map(|aside| &mut aside[..frames]);
            middle.fill(S::ZERO);
            side.fill(S::ZERO);
            damped.add([&*input], |at| second[at], [&mut *middle, &mut *side]);
            open.add([&*first], |at| second[at], [&mut *middle, &mut *side]);
            silence.fill(S::ZERO);
            self.ended
                .add([&*silence], |at| second[at], [&mut *middle, &mut *side]);
            let level = piece.parameter(self.places.level).line(step);
            level.write(from, first);
            let (whole, highs) = heard.split_at(2 * PAIRS);
            let sides = whole.chunks(2).zip(highs.chunks(2));
            for (pair, (whole, highs)) in self.pairs.iter_mut().zip(sides) {
                pair.hear(
                    [from, step.samples()],
                    whole,
                    highs,
                    [&*middle, &*side],
                    first,
                );
                pair.give([from, frames], here.clone(), piece.output(pair.output));
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        let sounds = self.sounds.end_step(&mut self.voices);
        let [damped, open] = &mut self.along_banks;
        let banks: &mut [&mut dyn Memory] = &mut [damped, open, &mut self.ended];
        let is_still = banks.end_step() && (sounds == Activity::Resting);
        let mut is_silent = is_still;
        for pair in &mut self.pairs {
            is_silent &= pair.end_step(is_still, self.step.samples());
        }
        if is_still {
            // There is nothing that a change could end.
            (self.is_changing, self.pedal_before) = (false, 0.0);
        }
        self.is_silent = is_silent;
        activity(is_silent)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tonemill_core::audio::AudioIo;
    use tonemill_core::control::Core;
    use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
    use tonemill_core::nodes::sink;
    use tonemill_core::profile::Profile;
    use tonemill_core::registry::Registry;
    use tonemill_core::{Amount, Audio, Flicks, NoteAction, NoteChange, NoteId, Pitch};

    use super::*;

    /// It takes a while and some megabytes to compute one, so it is there once for all of them, also for one
    /// that comes back after the last one has gone.
    #[test]
    fn pianos_share_what_is_computed_of_their_keys() {
        let piano = Piano::default();
        let mut types = Registry::<f32>::new();
        types.insert(piano.clone()).expect("a new name");
        let mut graph = Graph::default();
        graph.nodes.insert(NodeId::new(1), NodeSpec::new(NAME));
        let rate = SampleRate::new(48_000).expect("a valid rate");
        drop(Core::new(Session::new(rate), types).start(&graph));
        let is_there = || -> Instrument<f32> { unreachable!("the piano in the graph has made it") };
        let [grands, tall, _] = &piano.instruments;
        let _grand = grands.get(rate, is_there);
        // Another kind is computed for itself.
        let mut is_made = false;
        tall.get(rate, || is_made = true);
        assert!(is_made);
    }

    /// The quality chooses the rate, unless the setting does. Where half the rate would not hold all
    /// partials, or where there is none, it stays whole.
    #[test]
    fn the_quality_chooses_the_rate_unless_somebody_does() {
        use ComputingRate::{ByQuality, Half, Whole};

        let session = |hz| Session::new(SampleRate::new(hz).expect("a valid rate"));
        let half = |rate: ComputingRate, session: &Session| {
            let half = rate.half(session);
            half.map(|(rate, step)| (rate.hz(), step.samples()))
        };
        for (profile, by_quality) in [
            (Profile::render(), None),
            (Profile::draft(), Some((24_000, 16))),
        ] {
            let session = session(48_000).with_profile(profile);
            assert_eq!(half(ByQuality, &session), by_quality);
            assert_eq!(half(Half, &session), Some((24_000, 16)));
            assert_eq!(half(Whole, &session), None);
        }

        for (hz, expected) in [
            (32_000, None),
            (42_222, None),
            (42_224, Some((21_112, 16))),
            (48_001, None),
            (96_000, Some((48_000, 32))),
        ] {
            assert_eq!(half(Half, &session(hz)), expected, "{hz} Hz");
        }
        let step = ControlStep::new(1).expect("a power of two");
        assert_eq!(half(Half, &session(48_000).with_step(step)), None);
    }

    /// A piano that looks after each control step whether its filters, its banks or its notes hold numbers next to nothing,
    /// which take long to compute, and counts in how many steps the filters hold something.
    #[derive(Default)]
    struct Watched {
        piano: Piano,
        steps: Arc<AtomicUsize>,
    }

    impl NodeType for Watched {
        type Settings = Settings;

        fn name(&self) -> &'static str {
            NAME
        }

        fn text(&self) -> &'static str {
            self.piano.text()
        }

        fn settings(&self) -> Result<Descriptions, NodeError> {
            self.piano.settings()
        }

        fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
            self.piano.read(settings)
        }

        fn describe(
            &self,
            settings: &Settings,
            session: &Session,
        ) -> Result<NodeDescription, NodeError> {
            self.piano.describe(settings, session)
        }
    }

    impl MakeNode<f32> for Watched {
        fn make(
            &self,
            settings: &Settings,
            start: &Start<'_>,
        ) -> Result<impl Node<f32>, NodeError> {
            Ok(Watching {
                piano: Running::new(&self.piano, settings, start)?,
                steps: Arc::clone(&self.steps),
            })
        }
    }

    struct Watching {
        piano: Running<f32, 1, { channels(1) }>,
        steps: Arc<AtomicUsize>,
    }

    impl Node<f32> for Watching {
        fn begin_step(&mut self, controls: &Controls<'_, f32>) {
            self.piano.begin_step(controls);
        }

        fn compute(&mut self, stretch: &mut Stretch<'_, f32>) {
            self.piano.compute(stretch);
        }

        fn end_step(&mut self) -> Activity {
            let activity = self.piano.end_step();
            let held = || self.piano.pairs[0].held.iter().flatten();
            assert!(held().all(|held| *held == 0.0 || held.is_normal()));
            let pair = &self.piano.pairs[0];
            let [damped, open] = &self.piano.along_banks;
            let banks = [damped, open, &self.piano.ended].map(Bank::held);
            let banks = banks.into_iter().flatten().chain(pair.board.held());
            let notes = self.piano.sounds.iter_mut().flat_map(|sound| sound.held());
            // In `f64` a number that `f32` cannot hold well is still an ordinary one.
            let least = f64::from(f32::MIN_POSITIVE);
            for held in pair.crossing.held().chain(banks).chain(notes) {
                assert!(held == 0.0 || held.abs() >= least, "{held}");
            }
            let holds = held().any(|held| *held != 0.0);
            self.steps.fetch_add(holds.into(), Ordering::Relaxed);
            activity
        }
    }

    /// Hears nothing and says nothing.
    struct Nobody;

    impl AudioIo<f32> for Nobody {
        fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
            sound.frames()
        }

        fn write(&mut self, _: NodeId, _: usize, _: Audio<'_, f32>) {}
    }

    /// While other strings ring on with the pedal down, the notes themselves and the filters behind them fade to nothing.
    #[test]
    fn nothing_holds_numbers_next_to_nothing() {
        // Either a note is over soon, or its low partials ring for long beside what is gone.
        hold_no_small_numbers(0.1);
        hold_no_small_numbers(1.0);
    }

    fn hold_no_small_numbers(decay: f64) {
        const PIANO: NodeId = NodeId::new(1);

        let watched = Watched::default();
        let steps = Arc::clone(&watched.steps);
        let mut types = Registry::<f32>::new();
        types.insert(watched).expect("a new name");
        let mut graph = Graph::default();
        let spec = NodeSpec::new(NAME)
            .with_value(SUSTAIN_PEDAL, Ratio(1.0))
            .with_value(DECAY, Plain(decay));
        graph.nodes.insert(PIANO, spec);
        let sink = NodeId::new(2);
        graph.nodes.insert(sink, NodeSpec::new(sink::NAME));
        let edge = Edge::new((PIANO, OUT), (sink, sink::IN));
        graph.edges.insert(EdgeId::new(3), edge);
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        let samples = session.step().samples();
        let (mut control, mut audio) = Core::new(session, types).start(&graph).expect("a graph");
        let id = NoteId(1);
        let pitch = |pitch| Pitch::new(pitch).expect("in range");
        for step in 0..12_000 {
            let action = match step {
                100 => NoteAction::Start {
                    id,
                    pitch: pitch(48.0),
                    velocity: Amount::HALF,
                },
                // Its highest partials are beyond what the piano has, and gone before the others.
                200 => NoteAction::Change {
                    id,
                    to: NoteChange::Pitch(pitch(65.0)),
                    over: Flicks::ZERO,
                },
                400 => NoteAction::End {
                    id,
                    velocity: Amount::HALF,
                },
                _ => {
                    audio.compute(samples, &mut Nobody);
                    continue;
                }
            };
            control
                .send_note(PIANO, audio.time(), action)
                .expect("room");
            audio.compute(samples, &mut Nobody);
        }
        assert!(steps.load(Ordering::Relaxed) > 1_000, "it has played");
    }
}

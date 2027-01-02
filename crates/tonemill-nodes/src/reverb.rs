//! An effect that puts sound into a room.

#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2, TAU};
use std::fmt::Debug;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, DescriptionError, Descriptions, Key, Values};
use tonemill_core::profile::Fidelity;
use tonemill_core::unit::{Decibels, Hertz, QuarterNotes, Ratio, Seconds, Semitones, Time};
use tonemill_core::{AudioBuffer, AudioMut, ControlStep, Layout, Line, Sample, SampleRate, math};

use crate::common::{
    Cut, Gliding, Latest, NO_HIGH_CUT, NO_LOW_CUT, activity, hold, is_zero, mix, samples,
    steps_per_second,
};
pub use crate::common::{IN, OUT};
use crate::tools::{DelayLine, FilterKind, Memory, QUIETEST, number, settle};

/// The name of the type.
pub const NAME: &str = "reverb";
/// The parameter for the size of the room, from 0 to 1. It begins at 0.5.
///
/// At 0 the walls are as close as in a small chamber, and at 1 as far apart as in a cathedral. It
/// sets how fast echoes follow each other, and not how long they last. The first one comes 5.5 ms
/// after the pre-delay at 0, 9 ms at 0.5 and 14 ms at 1. With 16 [`ECHO_LINES`] it comes up to a
/// tenth later, and with 64 up to a fifth sooner.
///
/// Small rooms suit short decays. Below 0.3, one that lasts longer than about 1.5 s gets a colour of
/// its own, as a small plate does.
///
/// A new size or [`PRE_DELAY`] is there within 0.4 s, or 0.5 s if the one before is still on its way.
/// Only a control step that is longer than this makes it later: then it is there with the end of the
/// step. The pitch of what sounds stays. A very long sound gets some decibels quieter while the size
/// swings.
pub const SIZE: Key<Ratio> = Key::new("size");
/// The parameter for the time in which the sound falls by 60 dB, from 0.1 to 60 s. It begins at 2 s.
///
/// It holds between the two crossovers, whatever the size and the sample rate are. A held sound is
/// equally loud with every decay. So a short one, such as a drum, gets quieter by 2 to 3 dB each time
/// that the decay doubles.
pub const DECAY: Key<Seconds> = Key::new("decay");
/// The parameter for how many times as long as the [`DECAY`] lows last, from 0.2 to 4. It begins at 1.
pub const LOW_DECAY_RATIO: Key<Ratio> = Key::new("low decay ratio");
/// The parameter for how many times as long as the [`DECAY`] highs last, from 0.1 to 1. It begins at
/// 0.5.
///
/// The way from one to the other is gentle, and the same at every size. At 0.1, what lies an octave
/// below the crossover lasts 0.7 times as long as the decay says, and two octaves below, as long as
/// it says.
pub const HIGH_DECAY_RATIO: Key<Ratio> = Key::new("high decay ratio");
/// The parameter for the frequency below which the decay of the lows takes over, from 50 Hz to
/// 1 kHz. It begins at 250 Hz.
pub const LOW_CROSSOVER: Key<Hertz> = Key::new("low crossover");
/// The parameter for the frequency above which the decay of the highs takes over, from 1 to 16 kHz.
/// It begins at 4 kHz.
pub const HIGH_CROSSOVER: Key<Hertz> = Key::new("high crossover");
/// The parameter for the time before the room answers, from 0 to 0.5 s or to 4 quarter notes. It
/// begins at 20 ms.
///
/// In quarter notes it follows the tempo, and is held at 0.5 s: that is a quarter note at 120 per
/// minute.
pub const PRE_DELAY: Key<Time> = Key::new("pre-delay");
/// The parameter for the frequency below which less enters the room, by 12 dB for each octave, from
/// 20 Hz to 1 kHz. It begins at 20 Hz, where it is off and leaves every bit as it is.
pub const LOW_CUT: Key<Hertz> = Key::new("low cut");
/// The parameter for the frequency above which less enters the room, by 12 dB for each octave, from
/// 1 to 40 kHz. It begins at 12 kHz. At 40 kHz it is off and leaves every bit as it is.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how much the room changes while it sounds, from 0 to 1. It begins at 0.35.
///
/// Every room favours some pitches. With movement, these are never the same for long, so that
/// nothing rings on alone. The more there is, the livelier a held tone gets. At 0 the room stands
/// still. A room that sounds for longer than about 6 s moves slower, so that a held tone stays one.
pub const MOVEMENT: Key<Ratio> = Key::new("movement");
/// The parameter for how much the channels differ, from 0, where all of them are the same, to 1,
/// where they have nothing in common. It begins at 1. No value cancels anything in mono.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for how much of the room is heard. The rest is the sound as it came. It begins with
/// nothing but the room, as behind a send. At 0 the sound passes bit for bit.
///
/// The more of the room there is, the less there is of the sound as it came: 2.5 dB less at 0.25, and
/// 6 dB less at 0.5. For a dry sound that stays where it is, use a send.
pub const MIX: Key<Ratio> = Key::new("mix");

/// The setting for how many lines make the echoes. It begins as the quality says.
///
/// With more of them the room rings more evenly, and it takes more to compute. It stays as loud and
/// lasts as long. Only in a layout with more channels than lines do some channels share one, where what
/// they have in common gets louder.
pub const ECHO_LINES: Key<EchoLines> = Key::new("echo lines");

/// How many lines make the echoes of a [`Reverb`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EchoLines {
    /// 32 with full [fidelity](Fidelity), as in a render, and 16 with reduced fidelity, as in a draft.
    #[default]
    ByQuality,
    /// Takes little more than half of what 32 take, as in a draft.
    Sixteen,
    /// The echoes of a render, whatever the quality of the rest is.
    ThirtyTwo,
    /// The pitches at which the room rings stand out less than with 32. Echoes are no denser, and it
    /// takes more than twice as long to compute.
    SixtyFour,
}

impl Choice for EchoLines {
    const ALL: &'static [Self] = &[
        Self::ByQuality,
        Self::Sixteen,
        Self::ThirtyTwo,
        Self::SixtyFour,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::ByQuality => "by quality",
            Self::Sixteen => "16",
            Self::ThirtyTwo => "32",
            Self::SixtyFour => "64",
        }
    }
}

impl EchoLines {
    fn room<S: Sample>(self, layout: &Layout, session: &Session) -> Box<dyn AnyRoom<S>> {
        match (self, session.profile().fidelity()) {
            (Self::Sixteen, _) | (Self::ByQuality, Fidelity::Reduced) => {
                Box::new(Room::<S, 16>::new(layout, session))
            }
            (Self::ThirtyTwo, _) | (Self::ByQuality, Fidelity::Full) => {
                Box::new(Room::<S, 32>::new(layout, session))
            }
            (Self::SixtyFour, _) => Box::new(Room::<S, 64>::new(layout, session)),
        }
    }
}

/// The largest pre-delay.
const LONGEST_PRE_DELAY: Seconds = Seconds(0.5);
/// The most that a line takes away from lows or highs each time, in decibels.
const DEEPEST: f64 = 80.0;
/// Samples that are computed at once, at most.
const STRETCH: usize = 128;
/// Samples in which lines turn or fade along a straight line, at most.
const CHUNK: usize = 32;
/// The time in which a line goes to another length.
const FADE: Seconds = Seconds(0.1);
/// So many groups of lines take turns with that.
const TURNS: usize = 4;
/// By how much a longer decay turns down what enters.
///
/// With 1, a held sound is equally loud with every decay, and a short one gets quieter by up to 3 dB
/// each time that the decay doubles. With 0, a short one stays as loud, and a held one gets louder.
/// All values give the same at a decay of 2 s.
const EVENNESS: f64 = 1.0;

/// One value for each line.
type PerLine<S, const LINES: usize> = [S; LINES];
/// A stretch of a line.
type OfLine<S> = [S; STRETCH];

/// Puts sound into a room, from a small chamber to a cathedral.
///
/// The room answers with echoes that are dense from the start, and that come from everywhere. Where a
/// sound stands is told by the dry sound beside it.
///
/// These are good places to start from:
///
/// | | Drum room | Plate | Hall |
/// |---|---|---|---|
/// | [`SIZE`] | 0.15 | 0.35 | 0.75 |
/// | [`DECAY`] | 0.5 s | 1.8 s | 2.6 s |
/// | [`LOW_DECAY_RATIO`] | 0.8 | 0.7 | 1.2 |
/// | [`HIGH_DECAY_RATIO`] | 0.6 | 0.6 | 0.4 |
/// | [`PRE_DELAY`] | 0 | 10 ms | 25 ms |
/// | [`LOW_CUT`] | 150 Hz | 200 Hz | 60 Hz |
/// | [`HIGH_CUT`] | 14 kHz | 40 kHz | 10 kHz |
///
/// With reduced [fidelity](Fidelity), as in a draft, fewer echoes make up the room, which takes
/// less to compute. It is as loud and lasts as long, so what is set by ear in a draft holds in the
/// render. It rings a little less evenly. [`ECHO_LINES`] can fix the number, or take more.
///
/// A channel for low effects, as in 5.1, neither goes into the room nor hears it. Only its dry sound
/// passes, by the [`MIX`] of all channels.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Reverb;

/// What can change while it plays.
fn parameters() -> Result<Descriptions, DescriptionError> {
    let share = |key, text, default| {
        Description::number(key, text, Ratio(0.0)..=Ratio(1.0), Ratio(default))?
            .in_steps_of(Ratio(0.01))
    };
    let times = |key, text, from, to, default| {
        Description::number(key, text, Ratio(from)..=Ratio(to), Ratio(default))?
            .logarithmic()?
            .in_steps_of(Ratio(0.01))
    };
    let hertz = |key, text, from, to, default| {
        Description::number(key, text, Hertz(from)..=Hertz(to), Hertz(default))?
            .logarithmic()?
            .in_steps_of(Semitones(1.0))
    };
    let decay = Seconds(0.1)..=Seconds(60.0);
    Descriptions::parameters([
        share(
            SIZE,
            "More moves the walls further apart, so that echoes follow each other more slowly.",
            START.size,
        )?,
        Description::number(
            DECAY,
            "How long the room rings on after a sound ends.",
            decay,
            Seconds(START.decay),
        )?
        .logarithmic()?
        .in_steps_of(Seconds(0.1))?,
        times(
            LOW_DECAY_RATIO,
            "Above 1 the bass rings for longer than the rest, and below 1 it is gone sooner.",
            0.2,
            4.0,
            START.low_decay,
        )?,
        times(
            HIGH_DECAY_RATIO,
            "Less makes the highs fade sooner, which sounds darker and softer.",
            0.1,
            1.0,
            START.high_decay,
        )?,
        hertz(
            LOW_CROSSOVER,
            "More lets the decay of the bass reach further up.",
            50.0,
            1_000.0,
            START.low_crossover,
        )?,
        hertz(
            HIGH_CROSSOVER,
            "More lets only the highest sounds fade sooner, so the room stays brighter.",
            1_000.0,
            16_000.0,
            START.high_crossover,
        )?,
        Description::time(
            PRE_DELAY,
            "How long the room waits before it answers, which sets the sound apart from it.",
            Seconds(0.0)..=LONGEST_PRE_DELAY,
            QuarterNotes(0.0)..=QuarterNotes(4.0),
            Time::Seconds(0.02),
        )?
        .in_steps_of(Seconds(0.001))?,
        hertz(
            LOW_CUT,
            "A higher value keeps more bass out of the room, which makes it clearer.",
            NO_LOW_CUT,
            1_000.0,
            NO_LOW_CUT,
        )?,
        hertz(
            HIGH_CUT,
            "A lower value keeps more of the highs out of the room, which makes it darker.",
            1_000.0,
            NO_HIGH_CUT,
            12_000.0,
        )?,
        share(
            MOVEMENT,
            "More makes the room livelier while it rings, and at 0 it stands still.",
            0.35,
        )?,
        share(
            WIDTH,
            "More spreads the room out around the listener, and at 0 all channels are the \
             same.",
            1.0,
        )?,
        share(
            MIX,
            "More brings the room forward and the original back, until only the room is left \
             at 1.",
            1.0,
        )?,
    ])
}

/// The settings of a [`Reverb`].
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    echo_lines: EchoLines,
}

impl NodeType for Reverb {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Puts sound into a room, from a small chamber to a cathedral."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let echo_lines = Description::choice(
            ECHO_LINES,
            "How many delay lines make the echoes, where more ring more evenly and take longer to \
             compute, and the choice by quality takes 16 in a draft and 32 in a render.",
            EchoLines::default(),
        )?;
        Ok(Descriptions::settings([echo_lines])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            echo_lines: settings.get(ECHO_LINES)?,
        })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that goes into the room.", Channels::OfNode)
            .with_audio_output(
                OUT,
                "The sound of the room, with as much of the original as the mix leaves.",
                Channels::OfNode,
            )
            .with_parameters(parameters()?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

impl<S: Sample> MakeNode<S> for Reverb {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let layout = start.layout(IN)?;
        let channels = layout.channels().len();
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            parameters: Parameters {
                size: start.place(SIZE)?,
                decay: start.place(DECAY)?,
                low_decay: start.place(LOW_DECAY_RATIO)?,
                high_decay: start.place(HIGH_DECAY_RATIO)?,
                low_crossover: start.place(LOW_CROSSOVER)?,
                high_crossover: start.place(HIGH_CROSSOVER)?,
                pre_delay: start.place(PRE_DELAY)?,
                cuts: [start.place(LOW_CUT)?, start.place(HIGH_CUT)?],
                movement: start.place(MOVEMENT)?,
                width: start.place(WIDTH)?,
                mix: start.place(MIX)?,
            },
            pace: Pace::new(1.0 / steps_per_second(session)),
            cuts: [FilterKind::LowCut, FilterKind::HighCut]
                .map(|kind| Cut::new(kind, channels, session)),
            room: settings.echo_lines.room(layout, session),
            is_silent: true,
            is_input_zero: true,
            mix: Gliding::default(),
            memory: Scratch {
                sound: AudioBuffer::new(channels, session.step().samples()),
                shares: vec![S::ZERO; session.step().samples()].into(),
            },
        })
    }
}

#[derive(Debug)]
struct Parameters {
    size: Place<Ratio>,
    decay: Place<Seconds>,
    low_decay: Place<Ratio>,
    high_decay: Place<Ratio>,
    low_crossover: Place<Hertz>,
    high_crossover: Place<Hertz>,
    pre_delay: Place<Time>,
    cuts: [Place<Hertz>; 2],
    movement: Place<Ratio>,
    width: Place<Ratio>,
    mix: Place<Ratio>,
}

/// What decides how the room answers.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Character {
    size: f64,
    decay: f64,
    low_decay: f64,
    high_decay: f64,
    low_crossover: f64,
    high_crossover: f64,
}

/// What the parameters ask of the room.
#[derive(Debug, Clone, Copy)]
struct Wanted {
    character: Character,
    pre_delay: f64,
    movement: f64,
    width: f64,
}

/// Where the room begins.
const START: Character = Character {
    size: 0.5,
    decay: 2.0,
    low_decay: 1.0,
    high_decay: 0.5,
    low_crossover: 250.0,
    high_crossover: 4_000.0,
};

/// How far the parameters go in a control step, or in a part of it.
///
/// Sound that is under way in the room gets louder or quieter at once when one of them leaps, which
/// ticks. So a share takes 20 ms from one end to the other, and all others 10 ms for each octave.
#[derive(Debug, Clone, Copy)]
struct Pace {
    share: f64,
    factor: f64,
}

impl Pace {
    fn new(seconds: f64) -> Self {
        Self {
            share: seconds / 0.02,
            factor: math::exp2(seconds / 0.01),
        }
    }

    fn octaves(self, from: f64, to: f64) -> f64 {
        math::clamp(to, from / self.factor, from * self.factor)
    }
}

impl Character {
    /// How much of the movement is left.
    ///
    /// In each round, some of the sound turns to a slightly other pitch. After many rounds, a held
    /// tone would be a band of noise. A sound that lasts goes round more often, so it has to turn
    /// slower. From 6 s on, it gets as wide by the end of the decay in every room.
    fn calm(self) -> f64 {
        let rounds = self.decay / scale(self.size);
        math::min((6.0 / scale(START.size) / rounds).sqrt(), 1.0)
    }

    /// The first stop on a way to another one that takes so many equal steps.
    fn on_way(self, to: Self, steps: usize) -> Self {
        if steps < 2 || self == to {
            return to;
        }
        let share = 1.0 / number(steps);
        let octaves = |from: f64, to: f64| from * math::powf(to / from, share);
        Self {
            size: self.size + (to.size - self.size) * share,
            decay: octaves(self.decay, to.decay),
            low_decay: octaves(self.low_decay, to.low_decay),
            high_decay: octaves(self.high_decay, to.high_decay),
            low_crossover: octaves(self.low_crossover, to.low_crossover),
            high_crossover: octaves(self.high_crossover, to.high_crossover),
        }
    }

    /// Goes toward another one for as long as the pace is for.
    fn toward(self, to: Self, pace: Pace) -> Self {
        Self {
            size: math::clamp(to.size, self.size - pace.share, self.size + pace.share),
            decay: pace.octaves(self.decay, to.decay),
            low_decay: pace.octaves(self.low_decay, to.low_decay),
            high_decay: pace.octaves(self.high_decay, to.high_decay),
            low_crossover: pace.octaves(self.low_crossover, to.low_crossover),
            high_crossover: pace.octaves(self.high_crossover, to.high_crossover),
        }
    }
}

/// A [`Reverb`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    parameters: Parameters,
    pace: Pace,
    /// Low and high, in front of the room.
    cuts: [Cut; 2],
    room: Box<dyn AnyRoom<S>>,
    /// Whether nothing of any sound is left, neither in the room nor of one that passes it by.
    is_silent: bool,
    /// Whether only zeros came in so far in this control step.
    is_input_zero: bool,
    mix: Gliding,
    memory: Scratch<S>,
}

/// Memory for what is computed in one go. Nothing in it is kept.
#[derive(Debug)]
struct Scratch<S> {
    sound: AudioBuffer<S>,
    shares: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let parameters = &self.parameters;
        let share = |place: Place<Ratio>| controls.parameter(place).now.0;
        let hertz = |place: Place<Hertz>| controls.parameter(place).now.0;
        let seconds = |place: Place<Seconds>| controls.parameter(place).now.0;
        let wanted = Wanted {
            character: Character {
                size: share(parameters.size),
                decay: seconds(parameters.decay),
                low_decay: share(parameters.low_decay),
                high_decay: share(parameters.high_decay),
                low_crossover: hertz(parameters.low_crossover),
                high_crossover: hertz(parameters.high_crossover),
            },
            pre_delay: controls.parameter(parameters.pre_delay).now.0,
            movement: share(parameters.movement),
            width: share(parameters.width),
        };
        // Without any sound left nothing can tick. It also makes no difference then whether the
        // core left the node out while it was silent and a parameter moved.
        let pace = (!self.is_silent).then_some(self.pace);
        self.mix
            .begin(share(parameters.mix), pace.map(|pace| pace.share));
        for (cut, hertz) in self.cuts.iter_mut().zip(parameters.cuts) {
            cut.begin_at(controls.parameter(hertz).now, pace.map(|pace| pace.share));
        }
        self.room.begin(&wanted, pace);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (first, step) = (stretch.offset(), stretch.session().step());
        let input = stretch.input(self.input);
        self.is_input_zero &= is_zero(input);
        let mut output = stretch.output(self.output);
        for (output, input) in output.channels_mut().zip(input.channels()) {
            output.copy_from_slice(input);
        }
        let Scratch { sound, shares } = &mut self.memory;
        for cut in &mut self.cuts {
            cut.process(&mut output, step, first, sound, shares);
        }
        self.room.process(&mut output, first);
        mix(input, &mut output, self.mix, step, first, shares);
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        // The room remembers what came for half a second, and a cut has forgotten it long before.
        self.cuts.end_step();
        // The room does not hear low effects, but the mix lets them pass.
        let is_input_zero = std::mem::replace(&mut self.is_input_zero, true);
        self.is_silent = self.room.end_step() && is_input_zero;
        activity(self.is_silent)
    }
}

/// How far apart the walls are.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lengths {
    size: f64,
    pre_delay: f64,
}

/// How much shorter all lines are than in the largest room.
fn scale(size: f64) -> f64 {
    const SMALLEST: f64 = 0.4;
    math::exp2((1.0 - size) * math::log2(SMALLEST))
}

/// The three ways through lines that sound takes, one after the other. In the first one each line
/// reads the sound of a channel at another place, so that one sound becomes many. In the second one,
/// each of these becomes as many again. The last one goes round.
const ENTRY: usize = 0;
const SPREAD: usize = 1;
const ROUND: usize = 2;

/// The time that each line takes in the largest room, in seconds.
///
/// In a room, about the same number of echoes begins at every moment, and each lasts until it meets
/// the next wall. The lengths of the last lines are spread in this way, with many short and few long
/// ones. So the sound swells nowhere, and falls evenly from the start. The longer all of them are
/// together, the fewer gaps lie between the pitches that the room favours. So each of 16 lines is
/// longer on average than each of 32, which makes up for a part of their number.
fn seconds<const LINES: usize>() -> [[f64; LINES]; 3] {
    const SHORTEST: f64 = 0.008;
    // Multiples of a number fall between 0 and 1 without an order. These numbers are the ones out of
    // some hundreds that gave the evenest spectrum with so many lines.
    let (mean, strides) = match LINES {
        16 => (0.1, [0.402, 0.371, 0.697]),
        64 => (0.085, [0.437, 0.631, 0.226]),
        _ => (0.07, [0.763, 0.207, 0.89]),
    };
    let places =
        |stride: f64| std::array::from_fn(|line| ((number(line) + 0.5) * stride + 0.515).fract());
    let round = |place: f64| SHORTEST - mean * math::ln(1.0 - 0.985 * place);
    [
        places(strides[ENTRY]).map(|place: f64| 0.02 * place),
        places(strides[SPREAD]).map(|place: f64| 0.007 * place),
        places(strides[ROUND]).map(round),
    ]
}

/// Where a line is read, in samples, and where it will be after the fade.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Reach {
    from: usize,
    to: usize,
}

/// What a shelf does in each line: the numbers of a filter with two states, as in
/// [`Filter`](crate::tools::Filter), and how much of the sound and of each state is in its result.
#[derive(Debug, Clone, Copy)]
struct Shelf<S, const LINES: usize> {
    own: PerLine<S, LINES>,
    cross: PerLine<S, LINES>,
    tuning: PerLine<S, LINES>,
    mix: [PerLine<S, LINES>; 3],
}

/// By how much each line makes sound quieter. It is little, and always so much that the sound falls
/// by 60 dB in the time that it should, however long the line is.
#[derive(Debug, Clone, Copy)]
struct Gains<S, const LINES: usize> {
    entry: PerLine<S, LINES>,
    spread: PerLine<S, LINES>,
    /// For the lows, and for the highs, which go through theirs twice. The first one contains the gain
    /// for all.
    shelves: [Shelf<S, LINES>; 2],
}

impl<S: Sample, const LINES: usize> Shelf<S, LINES> {
    const SILENT: Self = Self {
        own: [S::ZERO; LINES],
        cross: [S::ZERO; LINES],
        tuning: [S::ZERO; LINES],
        mix: [[S::ZERO; LINES]; 3],
    };

    /// Sets one line of a shelf without a bump, which reaches half of its decibels at the crossover,
    /// and then takes what is left behind a gain.
    ///
    /// It is a low shelf or a high one. `tangent` is that of half the angle that a sample takes at the
    /// crossover.
    fn set(
        &mut self,
        line: usize,
        kind: FilterKind,
        tangent: f64,
        Decibels(level): Decibels,
        gain: f64,
    ) {
        let root = math::db_to_gain(0.25 * level);
        let half_gain = root * root;
        let (tuning, mix) = if kind == FilterKind::LowShelf {
            let band = SQRT_2 * (half_gain - 1.0);
            (tangent / root, [1.0, band, half_gain * half_gain - 1.0])
        } else {
            let band = SQRT_2 * (1.0 - half_gain) * half_gain;
            let all = half_gain * half_gain;
            (tangent * root, [all, band, 1.0 - all])
        };
        let own = 1.0 / (1.0 + tuning * (tuning + SQRT_2));
        self.own[line] = S::from_f64(own);
        self.cross[line] = S::from_f64(tuning * own);
        self.tuning[line] = S::from_f64(tuning);
        for (to, from) in self.mix.iter_mut().zip(mix) {
            to[line] = S::from_f64(gain * from);
        }
    }

    /// The same with less to compute for each sample.
    fn steps(&self) -> Steps<S, LINES> {
        let [direct, from_one, from_two] = &self.mix;
        let half = S::from_f64(0.5);
        Steps {
            own: self.own.map(|own| own + own),
            cross: self.cross.map(|cross| cross + cross),
            tuning: self.tuning,
            mix: [
                *direct,
                std::array::from_fn(|line| {
                    (from_one[line] + from_two[line] * self.tuning[line]) * half
                }),
                *from_two,
            ],
        }
    }
}

/// What a [`Shelf`] does from one sample to the next. Its first state goes to the other side of a
/// value between two samples. Everything follows from twice that value.
#[derive(Debug, Clone, Copy)]
struct Steps<S, const LINES: usize> {
    own: PerLine<S, LINES>,
    cross: PerLine<S, LINES>,
    tuning: PerLine<S, LINES>,
    /// How much of the sound, of that value and of the second state is in the result.
    mix: [PerLine<S, LINES>; 3],
}

impl<S: Sample, const LINES: usize> Steps<S, LINES> {
    /// Becomes those of a shelf on the way from one to another. They are written in place, as they
    /// are large and this runs for each sample.
    fn go_between(&mut self, from: &Shelf<S, LINES>, to: &Shelf<S, LINES>, share: S) {
        let half = S::from_f64(0.5);
        let [direct, from_twice, from_two] = &mut self.mix;
        for line in 0..LINES {
            let way = |from: &PerLine<S, LINES>, to: &PerLine<S, LINES>| {
                from[line] + (to[line] - from[line]) * share
            };
            let [own, cross] = [way(&from.own, &to.own), way(&from.cross, &to.cross)];
            self.own[line] = own + own;
            self.cross[line] = cross + cross;
            self.tuning[line] = way(&from.tuning, &to.tuning);
            direct[line] = way(&from.mix[0], &to.mix[0]);
            from_two[line] = way(&from.mix[2], &to.mix[2]);
            let from_one = way(&from.mix[1], &to.mix[1]);
            from_twice[line] = (from_one + from_two[line] * self.tuning[line]) * half;
        }
    }

    fn process(&self, [ones, twos]: &mut [PerLine<S, LINES>; 2], sound: &mut PerLine<S, LINES>) {
        let [direct, from_twice, from_two] = &self.mix;
        for line in 0..LINES {
            let (one, two) = (ones[line], twos[line]);
            let twice = self.own[line] * one + self.cross[line] * (sound[line] - two);
            ones[line] = twice - one;
            twos[line] = two + self.tuning[line] * twice;
            sound[line] =
                direct[line] * sound[line] + from_twice[line] * twice + from_two[line] * two;
        }
    }
}

/// Lets sound go through the low shelf once and through the high one twice.
#[inline]
fn go_through_shelves<S: Sample, const LINES: usize>(
    [lows, highs]: &[Steps<S, LINES>; 2],
    [low, high, high_again]: &mut [[PerLine<S, LINES>; 2]; 3],
    frames: &mut [PerLine<S, LINES>],
) {
    for sound in frames {
        lows.process(low, sound);
        highs.process(high, sound);
        highs.process(high_again, sound);
    }
}

/// By how much the crossover of a high shelf has to move up, so that the mids keep their share.
///
/// The deeper a shelf is, the further it reaches down. Long lines have deep ones, and in a large room
/// they would take more from the mids than the decay says. At this place, about half the frequency of
/// the crossover loses the same share of the decibels as with a shelf that takes next to nothing.
fn up(Decibels(level): Decibels) -> f64 {
    // At x times the crossover, a shelf with the gain g leaves (1 + g * x^4) / (1 + x^4 / g) of the
    // power. For a gain near 1, the share of the decibels is there x^4 / (1 + x^4). With this x^4, it
    // is a sixteenth, so roots are enough. This runs for each line while a parameter moves.
    const POWER: f64 = 1.0 / 15.0;
    if level > -0.01 {
        return 1.0;
    }
    let gain = math::db_to_gain(level);
    let left = gain.sqrt().sqrt().sqrt();
    let place = gain * (1.0 - left) / (left - gain * gain);
    (POWER / place).sqrt().sqrt()
}

impl<S: Sample, const LINES: usize> Gains<S, LINES> {
    fn new(character: Character, channels: usize, rate: SampleRate) -> Self {
        // What `scatter` leaves to its callers.
        let even = 1.0 / number(LINES).sqrt();
        let fall = -60.0 / character.decay * scale(character.size);
        let decibels = seconds::<LINES>().map(|lines| lines.map(|seconds| fall * seconds));
        let gains = decibels.map(|lines| lines.map(math::db_to_gain));

        let hertz = f64::from(rate.hz());
        let tangent = |crossover| math::tan(PI * math::min(crossover / hertz, 0.45));
        let low = tangent(character.low_crossover);
        let mut shelves = [Shelf::SILENT; 2];
        let [lows, highs] = &mut shelves;
        for (line, decibels) in decibels[ROUND].iter().enumerate() {
            // A line that takes so much away gives nothing to what lasts.
            let more = |times: f64| math::max(decibels * (1.0 / times - 1.0), -DEEPEST);
            let gain = gains[ROUND][line] * even;
            let level = Decibels(more(character.low_decay));
            lows.set(line, FilterKind::LowShelf, low, level, gain);
            let half = Decibels(0.5 * more(character.high_decay));
            let high = tangent(character.high_crossover * up(half));
            highs.set(line, FilterKind::HighShelf, high, half, 1.0);
        }

        // The power that is left after each way, if the lines share it evenly. With this gain the
        // room gives back as much power in all channels as goes in, however long it lasts. It lies
        // in front of the room, so that a new decay does not change what sounds already.
        let kept =
            gains.map(|gains| gains.iter().map(|gain| gain * gain).sum::<f64>() / number(LINES));
        let sum = kept[ENTRY] * kept[SPREAD] * kept[ROUND] / (1.0 - kept[ROUND]);
        let even_level = (number(LINES) / (number(channels) * sum)).sqrt();
        let enter = even_level * math::powf(character.decay / START.decay, 0.5 * (1.0 - EVENNESS));
        Self {
            entry: gains[ENTRY].map(|gain| S::from_f64(gain * even * enter)),
            spread: gains[SPREAD].map(|gain| S::from_f64(gain * even)),
            shelves,
        }
    }
}

/// A network of lines that turn slowly into each other.
///
/// Sound goes round through lines of different lengths, and after each round every line gets an
/// even mixture of all of them. So one sound soon becomes thousands of scattered echoes. The mixture
/// keeps the power exactly, whatever it is, and each line takes away what its length asks for.
/// So nothing can grow, and the decay is right for every length.
///
/// Lines that stand still ring at pitches that stand still. Turning pairs of lines into each other
/// moves these pitches a little all the time, and keeps the power too. The lengths stay, as moving
/// them would bend the pitch of what sounds.
#[derive(Debug)]
struct Room<S, const LINES: usize> {
    rate: SampleRate,
    step: ControlStep,
    /// So many samples are computed at once: a power of two, and not more than the shortest line or a
    /// control step has.
    stretch: usize,
    /// So many samples make a chunk, which is a part of a stretch or all of it.
    chunk: usize,
    /// The number of each channel among those that go into the room and hear it. One for low effects
    /// does neither.
    seats: Box<[Option<usize>]>,
    /// One for each channel inside, with room for the pre-delay.
    entry: Box<[DelayLine<S>]>,
    /// By how much each channel is made quieter, as it goes into several lines.
    shares: Box<[S]>,
    spread: Box<[DelayLine<S>]>,
    round: Box<[DelayLine<S>]>,

    /// Where each line should be read, for these lengths.
    wanted: Latest<Lengths, [[usize; LINES]; 3]>,
    reaches: [[Reach; LINES]; 3],
    /// The group of lines that fades, or did so last.
    turn: usize,
    is_fading: bool,
    /// Chunks of the fade that have passed, out of so many.
    faded: usize,
    fade: usize,
    /// How much of the other length is heard in each sample of this stretch, while a line fades.
    shares_of_fade: [S; CHUNK],

    /// Samples in which the character goes evenly from one to another: a control step, or a part of one that is
    /// longer than usual. A shelf that went through octaves in one line would be louder than both ends on the
    /// way, and sound that goes round would grow.
    part: ControlStep,
    pace: Pace,
    /// Where the character goes by the end of this step, and how much of the movement it has there.
    goal: Character,
    wanted_movement: f64,
    /// At the end of this part.
    character: Character,
    latest: Latest<Character, Gains<S, LINES>>,
    /// At the end of the part before, and of this one.
    gains: [Gains<S, LINES>; 2],
    is_moving: bool,
    /// Of the low shelf, and of both ways through the high one.
    states: [[PerLine<S, LINES>; 2]; 3],

    /// With this movement the pairs turn.
    movement: f64,
    pairs: Box<[Pair<S>]>,
    /// The chunks of this control step for which they have turned.
    turned: usize,

    /// The shares of the mixture that a channel has alone, and of the one that all have. One of them
    /// changes fast where the other hardly does, so each goes at its own speed.
    widths: [Gliding; 2],
    memory: LineScratch<S, LINES>,
}

/// Memory for one stretch of all lines. Nothing in it is kept.
#[derive(Debug, Default)]
struct LineScratch<S, const LINES: usize> {
    /// What enters, on its way to the lines that go round.
    entering: Box<[OfLine<S>]>,
    /// What comes out of these.
    round: Box<[OfLine<S>]>,
    /// Mixtures of it for the channels.
    heard: Box<[OfLine<S>]>,
    /// What goes back into them, side by side.
    across: Box<[PerLine<S, LINES>]>,
}

/// Two lines that turn into each other. All angles are a cosine and a sine.
#[derive(Debug, Clone, Copy)]
struct Pair<S> {
    /// How far it turns in a chunk.
    speed: [f64; 2],
    /// How far it has turned, and how at the beginning and at the end of this chunk.
    angle: [f64; 2],
    way: [[S; 2]; 2],
}

/// A cosine and a sine.
fn direction(turns: f64) -> [f64; 2] {
    [math::cos(TAU * turns), math::sin(TAU * turns)]
}

impl<S: Sample, const LINES: usize> Room<S, LINES> {
    fn new(layout: &Layout, session: &Session) -> Self {
        let mut channels = 0;
        let seats = layout.channels().iter().map(|channel| {
            let seat = (!channel.is_for_low_effects()).then_some(channels);
            channels += usize::from(seat.is_some());
            seat
        });
        let seats = seats.collect();
        let (rate, step) = (session.rate(), session.step());
        let times = seconds::<LINES>();
        let shortest = times[ROUND].iter().copied().fold(1.0, math::min) * scale(0.0);
        let shortest = samples(Seconds(shortest), rate).clamp(1, STRETCH.min(step.samples()));
        let stretch = 1 << shortest.ilog2();
        let chunk = stretch.min(CHUNK);
        let part = step.min(ControlStep::for_rate(rate));

        let line = |time: f64| DelayLine::new(samples(Seconds(time), rate).max(stretch), stretch);
        let longest = times[ENTRY].iter().copied().fold(0.0, math::max) + LONGEST_PRE_DELAY.0;
        let shares = (0..channels).map(|channel| {
            let lines = (LINES.max(channels) - channel).div_ceil(channels);
            S::from_f64(1.0 / number(lines).sqrt())
        });
        let lengths = Lengths {
            size: START.size,
            pre_delay: 0.0,
        };
        let latest = Latest::new(START, |character| Gains::new(character, channels, rate));
        Self {
            rate,
            step,
            stretch,
            chunk,
            seats,
            entry: vec![line(longest); channels].into(),
            shares: shares.collect(),
            spread: times[SPREAD].map(line).into(),
            round: times[ROUND].map(line).into(),
            wanted: Latest::new(lengths, |lengths| places(lengths, rate, stretch)),
            reaches: [[Reach::default(); LINES]; 3],
            turn: 0,
            is_fading: false,
            faded: 0,
            fade: samples(FADE, rate).div_ceil(chunk),
            shares_of_fade: [S::ZERO; CHUNK],
            part,
            pace: Pace::new(number(part.samples()) / f64::from(rate.hz())),
            goal: START,
            wanted_movement: 0.0,
            character: START,
            latest,
            gains: [latest.value(); 2],
            is_moving: false,
            states: [[[S::ZERO; LINES]; 2]; 3],
            movement: 0.0,
            pairs: vec![
                Pair {
                    speed: direction(0.0),
                    angle: direction(0.0),
                    way: [[S::ONE, S::ZERO]; 2],
                };
                LINES / 2
            ]
            .into(),
            turned: 0,
            widths: [Gliding::default(); 2],
            memory: LineScratch {
                entering: vec![[S::ZERO; STRETCH]; LINES].into(),
                round: vec![[S::ZERO; STRETCH]; LINES].into(),
                heard: vec![[S::ZERO; STRETCH]; LINES].into(),
                across: vec![[S::ZERO; LINES]; STRETCH].into(),
            },
        }
    }

    /// Begins a part of the control step, where so many are left with this one.
    fn begin_part(&mut self, left: usize) {
        let before = self.character;
        let next = before.on_way(self.goal, left);
        self.character = before.toward(next, self.pace);
        self.follow(before);
    }

    /// Whether the next part of the control step differs from this one.
    fn goes_on(&self) -> bool {
        self.is_moving || self.character != self.goal
    }

    /// Sets everything that depends on the character, which has come from another one.
    fn follow(&mut self, before: Character) {
        self.is_moving = before != self.character;
        let movement = self.wanted_movement * self.character.calm();
        if movement.to_bits() != self.movement.to_bits() {
            self.movement = movement;
            let time = number(self.chunk) / f64::from(self.rate.hz());
            for (index, pair) in self.pairs.iter_mut().enumerate() {
                // No two of them are alike, and all are far slower than what is heard as a beat.
                let speed = 0.25 + 0.4 * ((number(index) + 0.5) * 0.618_034).fract();
                let speed = if index % 2 == 0 { speed } else { -speed };
                pair.speed = direction(movement * speed * time);
            }
        }
        let (channels, rate) = (self.entry.len(), self.rate);
        self.gains = [before, self.character].map(|character| {
            let gains = |character| Gains::new(character, channels, rate);
            self.latest.get(character, gains)
        });
    }

    /// Goes on with the fade by a chunk. After the last one, the next group of lines that has to go
    /// somewhere begins.
    ///
    /// This does not wait for a control step, as a long one would make all groups wait.
    fn go_on(&mut self) {
        self.faded += 1;
        if self.is_fading && self.faded < self.fade {
            return;
        }
        for reach in self.reaches.as_flattened_mut() {
            reach.from = reach.to;
        }
        self.is_fading = false;
        self.faded = 0;
        let wanted = self.wanted.value();
        let lines = self.reaches.as_flattened().iter();
        let mut lines = lines.zip(wanted.as_flattened());
        if lines.all(|(reach, wanted)| reach.to == *wanted) {
            return;
        }
        for _ in 0..TURNS {
            self.turn = (self.turn + 1) % TURNS;
            // The number of lines is a multiple of that of the groups.
            let lines = self.reaches.as_flattened_mut().iter_mut();
            let lines = lines.zip(wanted.as_flattened()).skip(self.turn);
            for (reach, wanted) in lines.step_by(TURNS) {
                reach.to = *wanted;
                self.is_fading |= reach.to != reach.from;
            }
            if self.is_fading {
                return;
            }
        }
    }

    /// Computes at most as many samples as a stretch has, or a chunk while a line fades.
    fn process_stretch(&mut self, sound: &mut AudioMut<'_, S>, first: usize) {
        let frames = sound.frames();
        if self.is_fading {
            let length = number(self.fade * self.chunk);
            let faded = self.faded * self.chunk + first % self.chunk + 1;
            for (share, faded) in self.shares_of_fade.iter_mut().zip(faded..) {
                *share = S::from_f64(number(faded) / length);
            }
        }
        // The methods below borrow the whole room. Apart from it, the compiler also knows that the two do
        // not overlap. The empty boxes that this leaves take no memory.
        let mut memory = std::mem::take(&mut self.memory);
        let LineScratch {
            entering: lines,
            round,
            heard,
            across,
        } = &mut memory;
        self.enter(sound, lines, first);
        scatter(lines, frames);
        for (line, sound) in self.spread.iter_mut().zip(lines.iter()) {
            line.write(&sound[..frames]);
        }
        for (index, sound) in lines.iter_mut().enumerate() {
            let gains = self.gains.each_ref().map(|gains| gains.spread[index]);
            let reach = self.reaches[SPREAD][index];
            self.read(
                &self.spread[index],
                reach,
                gains,
                first,
                &mut sound[..frames],
            );
        }
        scatter(lines, frames);

        for ((line, reach), sound) in self
            .round
            .iter()
            .zip(self.reaches[ROUND])
            .zip(round.iter_mut())
        {
            self.read(line, reach, [S::ONE; 2], first, &mut sound[..frames]);
        }
        self.turn(round, frames, first);
        self.leave(round, heard, sound, first);
        scatter(round, frames);
        // Each sample depends on the one before, so the lines are computed side by side.
        let across = &mut across[..frames];
        for (index, (line, round)) in lines.iter().zip(round).enumerate() {
            for (across, (line, round)) in across.iter_mut().zip(line.iter().zip(round)) {
                across[index] = *line + *round;
            }
        }
        self.damp(across, first);
        for (index, (line, sound)) in self.round.iter_mut().zip(lines).enumerate() {
            let sound = &mut sound[..frames];
            for (sound, across) in sound.iter_mut().zip(across.iter()) {
                *sound = across[index];
            }
            line.write(sound);
        }
        for lines in [&mut self.entry, &mut self.spread, &mut self.round] {
            for line in lines {
                line.advance(frames);
            }
        }
        self.memory = memory;
    }

    /// Lets each line hear a channel, and each channel go into as many lines as any other, or one
    /// more.
    fn enter(&mut self, sound: &mut AudioMut<'_, S>, lines: &mut [OfLine<S>], first: usize) {
        for (sound, seat) in sound.channels_mut().zip(&self.seats) {
            if let Some(channel) = seat {
                self.entry[*channel].write(sound);
            }
        }
        let channels = self.entry.len();
        for source in 0..LINES.max(channels) {
            let (index, channel) = (source % LINES, source % channels);
            let share = self.shares[channel];
            let gains = self
                .gains
                .each_ref()
                .map(|gains| gains.entry[index] * share);
            let (line, reach) = (&self.entry[channel], self.reaches[ENTRY][index]);
            let entering = &mut lines[index][..sound.frames()];
            if source < LINES {
                self.read(line, reach, gains, first, entering);
                continue;
            }
            // With more channels than lines, some lines hear another one.
            let mut heard = [S::ZERO; STRETCH];
            let heard = &mut heard[..sound.frames()];
            self.read(line, reach, gains, first, heard);
            for (sample, heard) in entering.iter_mut().zip(heard) {
                *sample += *heard;
            }
        }
    }

    /// Gives each channel a mixture of its own.
    ///
    /// Each one has all lines with the same weight, and only their signs differ. Half of the signs
    /// are the same in any two mixtures, so no two have anything in common. The common one, which a
    /// smaller width adds, has nothing in common with any of them either.
    fn leave(
        &self,
        round: &[OfLine<S>],
        heard: &mut [OfLine<S>],
        sound: &mut AudioMut<'_, S>,
        first: usize,
    ) {
        let (near, frames) = (LINES / 4, sound.frames());
        // These signs keep a mixture from being what goes back into one of the lines. Its first echo
        // would be heard as a pitch.
        let signs = |line: usize| {
            let turns = line & (line >> 1) ^ (line >> 2) & (line >> 3) ^ (line >> 4) & (line >> 5);
            if turns & 1 == 1 { -S::ONE } else { S::ONE }
        };
        // The first mixtures come from sums of lines, and few layouts need more.
        if self.entry.len() < near {
            for (index, sum) in heard[..near].iter_mut().enumerate() {
                let lines = [0, 1, 2, 3].map(|group| index + group * near);
                let ([a, b, c, d], signs) = (lines.map(|line| &round[line]), lines.map(signs));
                for (frame, sum) in sum[..frames].iter_mut().enumerate() {
                    *sum = (a[frame] * signs[0] + b[frame] * signs[1])
                        + (c[frame] * signs[2] + d[frame] * signs[3]);
                }
            }
            scatter(&mut heard[..near], frames);
        } else {
            for (line, (heard, round)) in heard.iter_mut().zip(round).enumerate() {
                let sign = signs(line);
                for (heard, sample) in heard[..frames].iter_mut().zip(round) {
                    *heard = *sample * sign;
                }
            }
            scatter(heard, frames);
        }
        let (common, mixtures) = (&heard[0], &heard[1..]);
        let count = mixtures.len();

        let mut shares = [[S::ZERO; STRETCH]; 2];
        for (shares, width) in shares.iter_mut().zip(self.widths) {
            width.line(self.step).write(first, &mut shares[..frames]);
        }
        for (sound, seat) in sound.channels_mut().zip(&self.seats) {
            let Some(channel) = *seat else {
                sound.fill(S::ZERO);
                continue;
            };
            // With more channels than mixtures, each further one gets two, and at most one of them
            // together with another channel.
            let one = &mixtures[channel % count];
            let other = &mixtures[(channel + channel / count) % count];
            let half = S::from_f64(if channel < count { 0.5 } else { FRAC_1_SQRT_2 });
            for (frame, sample) in sound.iter_mut().enumerate() {
                let own = (one[frame] + other[frame]) * half;
                *sample = own * shares[0][frame] + common[frame] * shares[1][frame];
            }
        }
    }

    /// Reads a line, with a gain that goes from one to another in this part of the control
    /// step. While the line fades, it is read by a chunk at most.
    fn read(
        &self,
        line: &DelayLine<S>,
        reach: Reach,
        gains: [S; 2],
        first: usize,
        sound: &mut [S],
    ) {
        let [from, to] = gains;
        if reach.from == reach.to && from == to {
            line.read_with_gain(reach.to, to, sound);
            return;
        }
        line.read(reach.from, sound);
        if reach.from != reach.to {
            let mut other = [S::ZERO; CHUNK];
            let other = &mut other[..sound.len()];
            line.read(reach.to, other);
            for ((sound, other), share) in sound.iter_mut().zip(other).zip(&self.shares_of_fade) {
                *sound += (*other - *sound) * *share;
            }
        }
        let line = Line::new(from, to, self.part);
        let first = first % self.part.samples();
        // In parts, so that a short stretch has little memory to clear.
        for (sound, first) in sound.chunks_mut(CHUNK).zip((first..).step_by(CHUNK)) {
            let mut gains = [S::ZERO; CHUNK];
            let gains = &mut gains[..sound.len()];
            line.write(first, gains);
            for (sound, gain) in sound.iter_mut().zip(gains) {
                *sound *= *gain;
            }
        }
    }

    /// Takes away from each line what the sound loses in it.
    fn damp(&mut self, frames: &mut [PerLine<S, LINES>], first: usize) {
        let [from, to] = self.gains.each_ref().map(|gains| &gains.shelves);
        let mut steps = to.each_ref().map(Shelf::steps);
        if !self.is_moving {
            go_through_shelves(&steps, &mut self.states, frames);
            return;
        }
        let part = self.part.samples();
        for (sound, place) in frames.iter_mut().zip(first % part..) {
            let share = S::from_f64(number(place + 1) / number(part));
            for ((steps, from), to) in steps.iter_mut().zip(from).zip(to) {
                steps.go_between(from, to, share);
            }
            go_through_shelves(&steps, &mut self.states, std::slice::from_mut(sound));
        }
    }

    /// Turns pairs of lines into each other.
    fn turn(&mut self, lines: &mut [OfLine<S>], frames: usize, first: usize) {
        let mut done = 0;
        while done < frames {
            let place = (first + done) % self.chunk;
            let end = frames.min(done + self.chunk - place);
            // After a rest, the first sound can come late in a step. The pairs have to be where they
            // would be if the room had computed all of it.
            while self.turned * self.chunk <= first + done {
                self.pairs.iter_mut().for_each(Pair::go_on);
                self.turned += 1;
            }
            let shares: [S; CHUNK] = std::array::from_fn(|frame| {
                S::from_f64(number(place + frame + 1) / number(self.chunk))
            });
            let (ones, others) = lines.split_at_mut(LINES / 2);
            for ((ones, others), pair) in ones.iter_mut().zip(others).zip(&self.pairs) {
                let [from, to] = pair.way;
                let lines = ones[done..end].iter_mut().zip(&mut others[done..end]);
                for ((one, other), share) in lines.zip(shares) {
                    // The straight line between two points of a circle lies within it, so nothing
                    // gets louder.
                    let cos = from[0] + (to[0] - from[0]) * share;
                    let sin = from[1] + (to[1] - from[1]) * share;
                    (*one, *other) = (*one * cos - *other * sin, *one * sin + *other * cos);
                }
            }
            done = end;
        }
    }
}

impl<S: Sample> Pair<S> {
    /// Turns by a chunk.
    fn go_on(&mut self) {
        let ([x, y], [cos, sin]) = (self.angle, self.speed);
        let (a, b) = (x * cos - y * sin, x * sin + y * cos);
        // Keeps the length at 1, from which rounding would lead away.
        let length = 0.5 * (3.0 - (a * a + b * b));
        self.angle = [a * length, b * length];
        self.way = [[x, y], self.angle].map(|angle| angle.map(S::from_f64));
    }
}

/// A room with any number of lines.
trait AnyRoom<S>: Debug + Send {
    /// Begins a control step. Without a pace, as when no sound is left, everything begins anew where
    /// it is wanted.
    fn begin(&mut self, to: &Wanted, pace: Option<Pace>);

    /// Puts what the room answers in the place of the sound.
    fn process(&mut self, sound: &mut AudioMut<'_, S>, first: usize);

    /// Ends a control step, and tells whether nothing is left of any sound.
    fn end_step(&mut self) -> bool;
}

impl<S: Sample, const LINES: usize> AnyRoom<S> for Room<S, LINES> {
    fn begin(&mut self, to: &Wanted, pace: Option<Pace>) {
        let widths = [to.width, (1.0 - to.width * to.width).sqrt()];
        for (share, wanted) in self.widths.iter_mut().zip(widths) {
            share.begin(wanted, pace.map(|pace| pace.share));
        }

        self.turned = 0;
        self.goal = to.character;
        self.wanted_movement = to.movement;
        if pace.is_some() {
            self.begin_part(self.step.samples() / self.part.samples());
        } else {
            self.character = self.goal;
            self.follow(self.goal);
        }

        let lengths = Lengths {
            size: to.character.size,
            pre_delay: to.pre_delay,
        };
        let (stretch, rate) = (self.stretch, self.rate);
        let wanted = self
            .wanted
            .get(lengths, |lengths| places(lengths, rate, stretch));
        if pace.is_none() {
            self.reaches = wanted.map(|lines| {
                lines.map(|place| Reach {
                    from: place,
                    to: place,
                })
            });
            self.turn = 0;
            self.is_fading = false;
            for (index, pair) in self.pairs.iter_mut().enumerate() {
                pair.angle = direction(number(index) / number(LINES));
            }
        }
    }

    fn process(&mut self, sound: &mut AudioMut<'_, S>, first: usize) {
        let mut done = 0;
        while done < sound.frames() {
            // Chunks begin at the same places however the control step is cut.
            let place = first + done;
            if place % self.chunk == 0 {
                self.go_on();
            }
            let part = self.part.samples();
            if place > 0 && place % part == 0 && self.goes_on() {
                self.begin_part((self.step.samples() - place) / part);
            }
            // Without a fade nothing else begins until the next control step.
            let length = if self.is_fading {
                self.chunk
            } else {
                self.stretch
            };
            let length = if self.goes_on() {
                length.min(part)
            } else {
                length
            };
            // The last one is shorter if the sound ends before it.
            let frames = length - place % length;
            self.process_stretch(&mut sound.slice_mut(done..done + frames), place);
            done += frames;
        }
    }

    fn end_step(&mut self) -> bool {
        // Each of them has to end its step, as lines count what they are given until then.
        self.entry.end_step()
            & self.spread.end_step()
            & self.round.end_step()
            & settle(self.states.as_flattened_mut().as_flattened_mut(), QUIETEST)
    }
}

/// Where each line has to be read.
fn places<const LINES: usize>(
    lengths: Lengths,
    rate: SampleRate,
    stretch: usize,
) -> [[usize; LINES]; 3] {
    let scale = scale(lengths.size);
    let [entry, spread, round] = seconds();
    let place = |time: f64| samples(Seconds(time), rate);
    [
        entry.map(|time| place(lengths.pre_delay + scale * time)),
        spread.map(|time| place(scale * time)),
        // What goes round is read before it is written.
        round.map(|time| place(scale * time).max(stretch)),
    ]
}

/// Mixes so many frames of all lines evenly, by a Hadamard matrix: each line gets the sum of all,
/// with other signs. The caller has to divide by the square root of their number, which keeps the
/// power.
///
/// Their number is a power of two, from four on. Four and then eight lines at a time go to the memory
/// and back less often than two.
fn scatter<S: Sample>(lines: &mut [OfLine<S>], frames: usize) {
    // With this limit, the compiler needs no checks in the loops.
    let frames = frames.min(STRETCH);
    if let Ok(lines) = <&mut [OfLine<S>; 8]>::try_from(&mut *lines) {
        for frame in 0..frames {
            // Those that lie an even number of lines apart, and then each pair of neighbours.
            let evens = scatter_four(std::array::from_fn(|pair| lines[2 * pair][frame]));
            let odds = scatter_four(std::array::from_fn(|pair| lines[2 * pair + 1][frame]));
            for (pair, (one, other)) in evens.into_iter().zip(odds).enumerate() {
                lines[2 * pair][frame] = one + other;
                lines[2 * pair + 1][frame] = one - other;
            }
        }
        return;
    }
    let quarter = lines.len() / 4;
    let (first, second) = lines.split_at_mut(2 * quarter);
    let ((a, b), (c, d)) = (first.split_at_mut(quarter), second.split_at_mut(quarter));
    for (((a, b), c), d) in a.iter_mut().zip(b).zip(c).zip(d) {
        for frame in 0..frames {
            [a[frame], b[frame], c[frame], d[frame]] =
                scatter_four([a[frame], b[frame], c[frame], d[frame]]);
        }
    }
    if quarter > 1 {
        for quarter in lines.chunks_exact_mut(quarter) {
            scatter(quarter, frames);
        }
    }
}

#[inline]
fn scatter_four<S: Sample>([a, b, c, d]: [S; 4]) -> [S; 4] {
    let ((sum, difference), (other_sum, other_difference)) = ((a + b, a - b), (c + d, c - d));
    [
        sum + other_sum,
        difference + other_difference,
        sum - other_sum,
        difference - other_difference,
    ]
}

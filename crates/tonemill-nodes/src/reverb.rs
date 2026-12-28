//! An effect that puts sound into a room.

use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2, TAU};

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, QuarterNotes, Ratio, Seconds, Semitones, Time};
use tonemill_core::{AudioBuffer, AudioMut, ControlStep, Layout, Line, Sample, SampleRate, math};

use crate::common::{
    Gliding, Latest, carries_low_effects, cut, describe_layout, ends_step, fade, hold, mix,
    samples, steps_per_second, toward_hertz,
};
pub use crate::common::{IN, LAYOUT, OUT};
use crate::tools::{DelayLine, Filter, FilterKind, Memory, MovingBand, QUIETEST, number, settle};

/// The name of the type.
pub const NAME: &str = "reverb";
/// The parameter for the size of the room, from 0 to 1. It begins at 0.5.
///
/// At 0 the walls are as close as in a small chamber, and at 1 as far apart as in a cathedral. It
/// sets how fast echoes follow each other, and not how long they last. The first one comes 5.5 ms
/// after the pre-delay at 0, 9 ms at 0.5 and 14 ms at 1.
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

/// The largest pre-delay.
const LONGEST_PRE_DELAY: Seconds = Seconds(0.5);
/// Lines side by side.
const LINES: usize = 32;
/// The most that a line takes away from lows or highs each time, in decibels.
const DEEPEST: f64 = 80.0;
/// Samples that are computed at once, at most.
const CHUNK: usize = 32;
/// The time in which a line goes to another length.
const FADE: Seconds = Seconds(0.1);
/// So many groups of lines take turns with that.
const TURNS: usize = 4;
/// The frequencies at which the cuts are off.
const NO_LOW_CUT: f64 = 20.0;
const NO_HIGH_CUT: f64 = 40_000.0;
/// By how much a longer decay turns down what enters.
///
/// With 1, a held sound is equally loud with every decay, and a short one gets quieter by up to 3 dB
/// each time that the decay doubles. With 0, a short one stays as loud, and a held one gets louder.
/// All values give the same at a decay of 2 s.
const EVENNESS: f64 = 1.0;

/// One value for each line.
type PerLine<S> = [S; LINES];
/// A chunk of each line.
type Lines<S> = [[S; CHUNK]; LINES];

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
/// A channel for low effects, as in 5.1, neither goes into the room nor hears it. Only its dry sound
/// passes, by the [`MIX`] of all channels.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Reverb;

/// The settings of a [`Reverb`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
}

impl NodeType for Reverb {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([describe_layout()?])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            channels: settings.get(LAYOUT)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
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
        let parameters = [
            share(SIZE, "Size", START.size)?,
            Description::number(DECAY, "Decay", decay, Seconds(START.decay))?
                .logarithmic()?
                .in_steps_of(Seconds(0.1))?,
            times(
                LOW_DECAY_RATIO,
                "Low decay ratio",
                0.2,
                4.0,
                START.low_decay,
            )?,
            times(
                HIGH_DECAY_RATIO,
                "High decay ratio",
                0.1,
                1.0,
                START.high_decay,
            )?,
            hertz(
                LOW_CROSSOVER,
                "Low crossover",
                50.0,
                1_000.0,
                START.low_crossover,
            )?,
            hertz(
                HIGH_CROSSOVER,
                "High crossover",
                1_000.0,
                16_000.0,
                START.high_crossover,
            )?,
            Description::time(
                PRE_DELAY,
                "Pre-delay",
                Seconds(0.0)..=LONGEST_PRE_DELAY,
                QuarterNotes(0.0)..=QuarterNotes(4.0),
                Time::Seconds(0.02),
            )?
            .in_steps_of(Seconds(0.001))?,
            hertz(LOW_CUT, "Low cut", NO_LOW_CUT, 1_000.0, NO_LOW_CUT)?,
            hertz(HIGH_CUT, "High cut", 1_000.0, NO_HIGH_CUT, 12_000.0)?,
            share(MOVEMENT, "Movement", 0.35)?,
            share(WIDTH, "Width", 1.0)?,
            share(MIX, "Mix", 1.0)?,
        ];
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, settings.channels)
            .with_parameters(Descriptions::parameters(parameters)?))
    }
}

impl<S: Sample> MakeNode<S> for Reverb {
    type Node = Running<S>;

    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<Running<S>, NodeError> {
        let session = start.session();
        let layout = settings.channels.layout(session);
        let channels = layout.channels().len();
        let place = |kind, key| -> Result<Cut, NodeError> {
            Ok(Cut {
                kind,
                frequency: start.place(key)?,
                hertz: 0.0,
                band: MovingBand::new(cut(kind, 1_000.0), session.rate(), session.step()),
                filter: Filter::new(channels),
                share: Gliding::default(),
            })
        };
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
                movement: start.place(MOVEMENT)?,
                width: start.place(WIDTH)?,
                mix: start.place(MIX)?,
            },
            pace: Pace::new(session),
            cuts: [
                place(FilterKind::LowCut, LOW_CUT)?,
                place(FilterKind::HighCut, HIGH_CUT)?,
            ],
            room: Room::new(&layout, session),
            is_silent: true,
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

/// How far the parameters go in a control step.
///
/// Sound that is under way in the room gets louder or quieter at once when one of them leaps, which
/// ticks. So a share takes 20 ms from one end to the other, and all others 10 ms for each octave.
#[derive(Debug, Clone, Copy)]
struct Pace {
    share: f64,
    factor: f64,
}

impl Pace {
    fn new(session: &Session) -> Self {
        let seconds = 1.0 / steps_per_second(session);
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

    /// Goes toward another one for a control step.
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
pub struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    parameters: Parameters,
    pace: Pace,
    /// Low and high, in front of the room.
    cuts: [Cut; 2],
    room: Room<S>,
    is_silent: bool,
    mix: Gliding,
    memory: Scratch<S>,
}

/// Memory for what is computed in one go. Nothing in it is kept.
#[derive(Debug)]
struct Scratch<S> {
    sound: AudioBuffer<S>,
    shares: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// Works out where a control step goes.
    fn begin(&mut self, stretch: &Stretch<'_, S>) {
        let parameters = &self.parameters;
        let share = |place: Place<Ratio>| stretch.parameter(place).now.0;
        let hertz = |place: Place<Hertz>| stretch.parameter(place).now.0;
        let seconds = |place: Place<Seconds>| stretch.parameter(place).now.0;
        let wanted = Wanted {
            character: Character {
                size: share(parameters.size),
                decay: seconds(parameters.decay),
                low_decay: share(parameters.low_decay),
                high_decay: share(parameters.high_decay),
                low_crossover: hertz(parameters.low_crossover),
                high_crossover: hertz(parameters.high_crossover),
            },
            pre_delay: stretch.parameter(parameters.pre_delay).now.0,
            movement: share(parameters.movement),
            width: share(parameters.width),
        };
        // Without any sound left nothing can tick. It also makes no difference then whether the
        // core left the node out while it was silent and a parameter moved.
        let pace = (!self.is_silent).then_some(self.pace);
        self.mix
            .begin(share(parameters.mix), pace.map(|pace| pace.share));
        for cut in &mut self.cuts {
            cut.begin(hertz(cut.frequency), pace);
        }
        self.room.begin(&wanted, pace);
    }
}

/// A cut in front of the room, which can be off.
#[derive(Debug)]
struct Cut {
    kind: FilterKind,
    frequency: Place<Hertz>,
    /// Where it is at the end of the control step.
    hertz: f64,
    band: MovingBand,
    filter: Filter,
    /// How much of the sound goes through it.
    share: Gliding,
}

impl Cut {
    fn begin(&mut self, wanted: f64, pace: Option<Pace>) {
        // A control with a logarithmic scale can miss its end by the last bits.
        let is_on = match self.kind {
            FilterKind::LowCut => wanted > 1.000_1 * NO_LOW_CUT,
            _ => wanted < NO_HIGH_CUT / 1.000_1,
        };
        if pace.is_none() || self.share.value() == 0.0 {
            self.hertz = wanted;
            self.filter.reset();
        }
        let share = if is_on { 1.0 } else { 0.0 };
        self.share.begin(share, pace.map(|pace| pace.share));
        let before = cut(self.kind, self.hertz);
        self.hertz = toward_hertz(before.hertz, wanted, before.q);
        if !self.share.stands_at(0.0) {
            self.band.begin(before, cut(self.kind, self.hertz));
        }
    }

    /// Takes away what this cut does. While it is off, every bit stays.
    fn process<S: Sample>(
        &mut self,
        sound: &mut AudioMut<'_, S>,
        step: ControlStep,
        first: usize,
        memory: &mut Scratch<S>,
    ) {
        if self.share.stands_at(0.0) {
            return;
        }
        if self.share.stands_at(1.0) {
            self.filter
                .process(self.band.line(), first, sound.channels_mut());
            return;
        }
        let frames = sound.frames();
        let mut other = memory.sound.write(0..frames);
        for (other, sound) in other.channels_mut().zip(sound.channels_mut()) {
            other.copy_from_slice(sound);
        }
        self.filter
            .process(self.band.line(), first, other.channels_mut());
        let shares = &mut memory.shares[..frames];
        self.share.line(step).write(first, shares);
        for (sound, other) in sound.channels_mut().zip(other.channels_mut()) {
            fade(sound, other, shares);
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) -> Activity {
        if self.is_silent && stretch.is_silent(self.input) {
            return Activity::Resting;
        }
        if stretch.offset() == 0 {
            self.begin(stretch);
        }
        let (first, step) = (stretch.offset(), stretch.session().step());
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for (output, input) in output.channels_mut().zip(input.channels()) {
            output.copy_from_slice(input);
        }
        for cut in &mut self.cuts {
            cut.process(&mut output, step, first, &mut self.memory);
        }
        self.room.process(&mut output, first);
        let shares = &mut self.memory.shares;
        mix(input, &mut output, self.mix, step, first, shares);
        hold(&mut output);

        if ends_step(stretch) {
            // The room remembers what came for half a second, and a cut has forgotten it long before.
            for cut in &mut self.cuts {
                cut.filter.end_step();
            }
            self.is_silent = self.room.end_step();
        }
        if self.is_silent {
            Activity::Resting
        } else {
            Activity::Sounding
        }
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
/// reads the sound of a channel at another place, so that one sound becomes 32. In the second one,
/// each of these becomes 32 again. The last one goes round.
const ENTRY: usize = 0;
const SPREAD: usize = 1;
const ROUND: usize = 2;

/// The time that each line takes in the largest room, in seconds.
///
/// In a room, about the same number of echoes begins at every moment, and each lasts until it meets
/// the next wall. The lengths of the last lines are spread in this way, with many short and few long
/// ones. So the sound swells nowhere, and falls evenly from the start. A sum of all of them of 2.5 s
/// leaves few gaps between the pitches that the room favours.
fn seconds() -> [[f64; LINES]; 3] {
    const SHORTEST: f64 = 0.008;
    const MEAN: f64 = 0.07;
    // Multiples of a number fall between 0 and 1 without an order. These numbers are the ones out of
    // some hundreds that gave the evenest spectrum.
    let places =
        |stride: f64| std::array::from_fn(|line| ((number(line) + 0.5) * stride + 0.515).fract());
    let round = |place: f64| SHORTEST - MEAN * math::ln(1.0 - 0.985 * place);
    [
        places(0.763).map(|place: f64| 0.02 * place),
        places(0.207).map(|place: f64| 0.007 * place),
        places(0.89).map(round),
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
struct Shelf<S> {
    own: PerLine<S>,
    cross: PerLine<S>,
    tuning: PerLine<S>,
    mix: [PerLine<S>; 3],
}

/// By how much each line makes sound quieter. It is little, and always so much that the sound falls
/// by 60 dB in the time that it should, however long the line is.
#[derive(Debug, Clone, Copy)]
struct Gains<S> {
    entry: PerLine<S>,
    spread: PerLine<S>,
    /// For the lows, and for the highs, which go through theirs twice. The first one contains the gain
    /// for all.
    shelves: [Shelf<S>; 2],
}

impl<S: Sample> Shelf<S> {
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

    /// Becomes a shelf on the way from one to another.
    fn go_between(&mut self, from: &Self, to: &Self, share: S) {
        let way = |row: &mut PerLine<S>, from: &PerLine<S>, to: &PerLine<S>| {
            for line in 0..LINES {
                row[line] = from[line] + (to[line] - from[line]) * share;
            }
        };
        way(&mut self.own, &from.own, &to.own);
        way(&mut self.cross, &from.cross, &to.cross);
        way(&mut self.tuning, &from.tuning, &to.tuning);
        for ((row, from), to) in self.mix.iter_mut().zip(&from.mix).zip(&to.mix) {
            way(row, from, to);
        }
    }

    fn process(&self, [ones, twos]: &mut [PerLine<S>; 2], sound: &mut PerLine<S>) {
        let [direct, from_one, from_two] = &self.mix;
        for line in 0..LINES {
            let rest = sound[line] - twos[line];
            let one = self.own[line] * ones[line] + self.cross[line] * rest;
            let half = self.tuning[line] * one;
            let two = twos[line] + half;
            ones[line] = one + one - ones[line];
            twos[line] = two + half;
            sound[line] = direct[line] * sound[line] + from_one[line] * one + from_two[line] * two;
        }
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

impl<S: Sample> Gains<S> {
    fn new(character: Character, channels: usize, rate: SampleRate) -> Self {
        // What `scatter` leaves to its callers.
        let even = 1.0 / number(LINES).sqrt();
        let fall = -60.0 / character.decay * scale(character.size);
        let decibels = seconds().map(|lines| lines.map(|seconds| fall * seconds));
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
/// Sound goes round through 32 lines of different lengths, and after each round every line gets an
/// even mixture of all of them. So one sound soon becomes thousands of scattered echoes. The mixture
/// keeps the power exactly, whatever it is, and each line takes away what its length asks for.
/// So nothing can grow, and the decay is right for every length.
///
/// Lines that stand still ring at pitches that stand still. Turning pairs of lines into each other
/// moves these pitches a little all the time, and keeps the power too. The lengths stay, as moving
/// them would bend the pitch of what sounds.
#[derive(Debug)]
struct Room<S> {
    rate: SampleRate,
    step: ControlStep,
    /// So many samples are computed at once: a power of two, and not more than the shortest line has.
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

    /// At the end of this step.
    character: Character,
    latest: Latest<Character, Gains<S>>,
    /// At the end of the step before, and of this one.
    gains: [Gains<S>; 2],
    is_moving: bool,
    /// Of the low shelf, and of both ways through the high one.
    states: [[PerLine<S>; 2]; 3],

    movement: f64,
    /// How far each pair turns in a chunk, as a cosine and a sine.
    speeds: Latest<f64, [[f64; 2]; LINES / 2]>,
    /// How far it has turned, and how at the beginning and at the end of this chunk.
    angles: [[f64; 2]; LINES / 2],
    ways: [[[S; 2]; 2]; LINES / 2],

    /// The shares of the mixture that a channel has alone, and of the one that all have. One of them
    /// changes fast where the other hardly does, so each goes at its own speed.
    widths: [Gliding; 2],
}

/// A cosine and a sine.
fn direction(turns: f64) -> [f64; 2] {
    [math::cos(TAU * turns), math::sin(TAU * turns)]
}

impl<S: Sample> Room<S> {
    fn new(layout: &Layout, session: &Session) -> Self {
        let mut channels = 0;
        let seats = layout.channels().iter().map(|channel| {
            let seat = (!carries_low_effects(*channel)).then_some(channels);
            channels += usize::from(seat.is_some());
            seat
        });
        let seats = seats.collect();
        let (rate, step) = (session.rate(), session.step());
        let times = seconds();
        let shortest = times[ROUND].iter().copied().fold(1.0, math::min) * scale(0.0);
        let shortest = samples(Seconds(shortest), rate).clamp(1, CHUNK.min(step.samples()));
        let chunk = 1 << shortest.ilog2();

        let line = |time: f64| DelayLine::new(samples(Seconds(time), rate).max(chunk), chunk);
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
            chunk,
            seats,
            entry: vec![line(longest); channels].into(),
            shares: shares.collect(),
            spread: times[SPREAD].map(line).into(),
            round: times[ROUND].map(line).into(),
            wanted: Latest::new(lengths, |lengths| places(lengths, rate, chunk)),
            reaches: [[Reach::default(); LINES]; 3],
            turn: 0,
            is_fading: false,
            faded: 0,
            fade: samples(FADE, rate).div_ceil(chunk),
            character: START,
            latest,
            gains: [latest.value(); 2],
            is_moving: false,
            states: [[[S::ZERO; LINES]; 2]; 3],
            movement: 0.0,
            speeds: Latest::new(0.0, |_| [direction(0.0); LINES / 2]),
            angles: [direction(0.0); LINES / 2],
            ways: [[[S::ONE, S::ZERO]; 2]; LINES / 2],
            widths: [Gliding::default(); 2],
        }
    }

    /// Begins a control step. Without a pace, as when no sound is left, everything begins anew where
    /// it is wanted.
    fn begin(&mut self, to: &Wanted, pace: Option<Pace>) {
        let widths = [to.width, (1.0 - to.width * to.width).sqrt()];
        for (share, wanted) in self.widths.iter_mut().zip(widths) {
            share.begin(wanted, pace.map(|pace| pace.share));
        }

        let before = pace.map_or(to.character, |_| self.character);
        self.character = pace.map_or(before, |pace| before.toward(to.character, pace));
        self.is_moving = before != self.character;
        self.movement = to.movement * self.character.calm();
        let (channels, rate) = (self.entry.len(), self.rate);
        self.gains = [before, self.character].map(|character| {
            let gains = |character| Gains::new(character, channels, rate);
            self.latest.get(character, gains)
        });

        let lengths = Lengths {
            size: to.character.size,
            pre_delay: to.pre_delay,
        };
        let chunk = self.chunk;
        let wanted = self
            .wanted
            .get(lengths, |lengths| places(lengths, rate, chunk));
        if pace.is_none() {
            self.reaches = wanted.map(|lines| {
                lines.map(|place| Reach {
                    from: place,
                    to: place,
                })
            });
            self.turn = 0;
            self.is_fading = false;
            self.angles = std::array::from_fn(|pair| direction(number(pair) / number(LINES)));
        }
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

    /// Ends a control step, and tells whether nothing is left of any sound.
    fn end_step(&mut self) -> bool {
        // Each of them has to end its step, as lines count what they are given until then.
        self.entry.end_step()
            & self.spread.end_step()
            & self.round.end_step()
            & settle(self.states.as_flattened_mut().as_flattened_mut(), QUIETEST)
    }

    /// Puts what the room answers in the place of the sound.
    fn process(&mut self, sound: &mut AudioMut<'_, S>, first: usize) {
        let mut done = 0;
        while done < sound.frames() {
            // Chunks begin at the same places however the control step is cut. The last one is shorter
            // if the sound ends before it.
            let place = first + done;
            let frames = self.chunk - place % self.chunk;
            self.process_chunk(&mut sound.slice_mut(done..done + frames), place);
            done += frames;
        }
    }

    fn process_chunk(&mut self, sound: &mut AudioMut<'_, S>, first: usize) {
        if first % self.chunk == 0 {
            self.go_on();
        }
        let mut lines = self.enter(sound, first);
        let frames = sound.frames();
        self.scale(&mut lines, |gains| &gains.entry, first);
        scatter(&mut lines);
        for (line, sound) in self.spread.iter_mut().zip(&lines) {
            line.write(&sound[..frames]);
        }
        self.read(
            &self.spread,
            &self.reaches[SPREAD],
            &mut lines,
            first,
            frames,
        );
        self.scale(&mut lines, |gains| &gains.spread, first);
        scatter(&mut lines);

        let mut round = [[S::ZERO; CHUNK]; LINES];
        self.read(&self.round, &self.reaches[ROUND], &mut round, first, frames);
        self.turn(&mut round, first);
        self.leave(&round, sound, first);
        scatter(&mut round);
        for (line, round) in lines
            .as_flattened_mut()
            .iter_mut()
            .zip(round.as_flattened())
        {
            *line += *round;
        }
        self.damp(&mut lines, first, frames);
        for (line, sound) in self.round.iter_mut().zip(&lines) {
            line.write(&sound[..frames]);
        }
        for lines in [&mut self.entry, &mut self.spread, &mut self.round] {
            for line in lines {
                line.advance(frames);
            }
        }
    }

    /// Lets each line hear a channel, and each channel go into as many lines as any other, or one
    /// more.
    fn enter(&mut self, sound: &mut AudioMut<'_, S>, first: usize) -> Lines<S> {
        for (sound, seat) in sound.channels_mut().zip(&self.seats) {
            if let Some(channel) = seat {
                self.entry[*channel].write(sound);
            }
        }
        let mut lines = [[S::ZERO; CHUNK]; LINES];
        let channels = self.entry.len();
        for source in 0..LINES.max(channels) {
            let (line, channel) = (source % LINES, source % channels);
            let mut heard = [S::ZERO; CHUNK];
            let reach = self.reaches[ENTRY][line];
            self.read_line(
                &self.entry[channel],
                reach,
                first,
                &mut heard[..sound.frames()],
            );
            for (sum, heard) in lines[line].iter_mut().zip(heard) {
                *sum += heard * self.shares[channel];
            }
        }
        lines
    }

    /// Gives each channel a mixture of its own.
    ///
    /// Each one has all lines with the same weight, and only their signs differ. Half of the signs
    /// are the same in any two mixtures, so no two have anything in common. The common one, which a
    /// smaller width adds, has nothing in common with any of them either.
    fn leave(&self, round: &Lines<S>, sound: &mut AudioMut<'_, S>, first: usize) {
        const MIXTURES: usize = LINES - 1;
        let mut heard = *round;
        for (line, sound) in heard.iter_mut().enumerate() {
            // These signs keep a mixture from being what goes back into one of the lines. Its
            // first echo would be heard as a pitch.
            if (line & (line >> 1) ^ (line >> 2) & (line >> 3)) & 1 == 1 {
                for sample in sound {
                    *sample = -*sample;
                }
            }
        }
        scatter(&mut heard);
        let ([common, mixtures @ ..], frames) = (&heard, sound.frames());

        let mut shares = [[S::ZERO; CHUNK]; 2];
        for (shares, width) in shares.iter_mut().zip(self.widths) {
            width.line(self.step).write(first, &mut shares[..frames]);
        }
        for (sound, seat) in sound.channels_mut().zip(&self.seats) {
            let Some(channel) = *seat else {
                sound.fill(S::ZERO);
                continue;
            };
            // Beyond 31 channels, each gets two mixtures, and at most one of them together with
            // another channel.
            let one = &mixtures[channel % MIXTURES];
            let other = &mixtures[(channel + channel / MIXTURES) % MIXTURES];
            let half = S::from_f64(if channel < MIXTURES {
                0.5
            } else {
                FRAC_1_SQRT_2
            });
            for (frame, sample) in sound.iter_mut().enumerate() {
                let own = (one[frame] + other[frame]) * half;
                *sample = own * shares[0][frame] + common[frame] * shares[1][frame];
            }
        }
    }

    fn read(
        &self,
        from: &[DelayLine<S>],
        reaches: &[Reach; LINES],
        lines: &mut Lines<S>,
        first: usize,
        frames: usize,
    ) {
        for ((line, reach), sound) in from.iter().zip(reaches).zip(lines) {
            self.read_line(line, *reach, first, &mut sound[..frames]);
        }
    }

    fn read_line(&self, line: &DelayLine<S>, reach: Reach, first: usize, sound: &mut [S]) {
        line.read(reach.from, sound);
        if reach.from == reach.to {
            return;
        }
        let mut other = [S::ZERO; CHUNK];
        let other = &mut other[..sound.len()];
        line.read(reach.to, other);
        let length = number(self.fade * self.chunk);
        let faded = self.faded * self.chunk + first % self.chunk + 1;
        for ((sound, other), faded) in sound.iter_mut().zip(other).zip(faded..) {
            *sound += (*other - *sound) * S::from_f64(number(faded) / length);
        }
    }

    fn scale(&self, lines: &mut Lines<S>, row: fn(&Gains<S>) -> &PerLine<S>, first: usize) {
        let [from, to] = self.gains.each_ref().map(row);
        for (line, sound) in lines.iter_mut().enumerate() {
            let mut gains = [to[line]; CHUNK];
            if self.is_moving {
                Line::new(from[line], to[line], self.step).write(first, &mut gains);
            }
            for (sound, gain) in sound.iter_mut().zip(gains) {
                *sound *= gain;
            }
        }
    }

    /// Takes away from each line what the sound loses in it.
    fn damp(&mut self, lines: &mut Lines<S>, first: usize, frames: usize) {
        let [from, to] = self.gains.each_ref().map(|gains| &gains.shelves);
        let mut shelves = *to;
        for frame in 0..frames {
            // Each sample depends on the one before, so the lines are computed side by side.
            let mut sound = std::array::from_fn(|line| lines[line][frame]);
            let share = S::from_f64(number(first + frame + 1) / number(self.step.samples()));
            let [low, high, high_again] = &mut self.states;
            if self.is_moving {
                for ((shelf, from), to) in shelves.iter_mut().zip(from).zip(to) {
                    shelf.go_between(from, to, share);
                }
            }
            shelves[0].process(low, &mut sound);
            shelves[1].process(high, &mut sound);
            shelves[1].process(high_again, &mut sound);
            for (line, sound) in lines.iter_mut().zip(sound) {
                line[frame] = sound;
            }
        }
    }

    /// Turns pairs of lines into each other.
    fn turn(&mut self, lines: &mut Lines<S>, first: usize) {
        let place = first % self.chunk;
        if place == 0 {
            let time = number(self.chunk) / f64::from(self.rate.hz());
            let speeds = self.speeds.get(self.movement, |movement| {
                std::array::from_fn(|pair| {
                    // No two of them are alike, and all are far slower than what is heard as a beat.
                    let speed = 0.25 + 0.4 * ((number(pair) + 0.5) * 0.618_034).fract();
                    let speed = if pair % 2 == 0 { speed } else { -speed };
                    direction(movement * speed * time)
                })
            });
            for ((angle, way), speed) in self.angles.iter_mut().zip(&mut self.ways).zip(speeds) {
                let ([x, y], [cos, sin]) = (*angle, speed);
                let (a, b) = (x * cos - y * sin, x * sin + y * cos);
                // Keeps the length at 1, from which rounding would lead away.
                let length = 0.5 * (3.0 - (a * a + b * b));
                *angle = [a * length, b * length];
                *way = [[x, y], *angle].map(|angle| angle.map(S::from_f64));
            }
        }
        let shares: [S; CHUNK] = std::array::from_fn(|frame| {
            S::from_f64(number(place + frame + 1) / number(self.chunk))
        });
        let (ones, others) = lines.split_at_mut(LINES / 2);
        for ((ones, others), [from, to]) in ones.iter_mut().zip(others).zip(&self.ways) {
            for ((one, other), share) in ones.iter_mut().zip(others).zip(shares) {
                // The straight line between two points of a circle lies within it, so nothing gets
                // louder.
                let cos = from[0] + (to[0] - from[0]) * share;
                let sin = from[1] + (to[1] - from[1]) * share;
                (*one, *other) = (*one * cos - *other * sin, *one * sin + *other * cos);
            }
        }
    }
}

/// Where each line has to be read.
fn places(lengths: Lengths, rate: SampleRate, chunk: usize) -> [[usize; LINES]; 3] {
    let scale = scale(lengths.size);
    let [entry, spread, round] = seconds();
    let place = |time: f64| samples(Seconds(time), rate);
    [
        entry.map(|time| place(lengths.pre_delay + scale * time)),
        spread.map(|time| place(scale * time)),
        // What goes round is read before it is written.
        round.map(|time| place(scale * time).max(chunk)),
    ]
}

/// Mixes all lines evenly, by a Hadamard matrix: each of them gets the sum of all, with other signs.
/// The caller has to divide by the square root of their number, which keeps the power.
fn scatter<S: Sample>(lines: &mut Lines<S>) {
    // Four lines at a time go to the memory and back less often than two.
    for quarter in [8, 2] {
        for group in lines.chunks_exact_mut(4 * quarter) {
            let (first, second) = group.split_at_mut(2 * quarter);
            let (a, b) = first.split_at_mut(quarter);
            let (c, d) = second.split_at_mut(quarter);
            for (((a, b), c), d) in a.iter_mut().zip(b).zip(c).zip(d) {
                scatter_four(a, b, c, d);
            }
        }
    }
    for pair in lines.chunks_exact_mut(2) {
        let (one, other) = pair.split_at_mut(1);
        for (one, other) in one
            .as_flattened_mut()
            .iter_mut()
            .zip(other.as_flattened_mut())
        {
            (*one, *other) = (*one + *other, *one - *other);
        }
    }
}

fn scatter_four<S: Sample>(
    a: &mut [S; CHUNK],
    b: &mut [S; CHUNK],
    c: &mut [S; CHUNK],
    d: &mut [S; CHUNK],
) {
    for frame in 0..CHUNK {
        let (sum, difference) = (a[frame] + b[frame], a[frame] - b[frame]);
        let (other_sum, other_difference) = (c[frame] + d[frame], c[frame] - d[frame]);
        a[frame] = sum + other_sum;
        b[frame] = difference + other_difference;
        c[frame] = sum - other_sum;
        d[frame] = difference - other_difference;
    }
}

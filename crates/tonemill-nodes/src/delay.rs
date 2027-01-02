//! An effect that repeats sound: echoes.
//!
//! Each parameter of a tap is there once for each of them. [`Key::at`] says for which one, counted
//! from 0. With [`PING_PONG`], one tap is enough for echoes that go from side to side, here every
//! dotted eighth:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{QuarterNotes, Ratio};
//! # use tonemill_nodes::delay;
//! let ping_pong = NodeSpec::new(delay::NAME)
//!     .with_value(delay::PING_PONG, true)
//!     .with_value(delay::TIME.at(0), QuarterNotes(0.75).into())
//!     .with_value(delay::FEEDBACK, Ratio(0.5));
//! ```

#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};
use std::iter;
use std::sync::Arc;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, DescriptionError, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Plain, QuarterNotes, Ratio, Seconds, Semitones, Time};
use tonemill_core::{
    Audio, AudioBuffer, AudioMut, ControlStep, Layout, Layouts, Line, Sample, math,
};

use crate::common::{
    Cut, Gliding, Library, NO_HIGH_CUT, NO_LOW_CUT, activity, count, fade, fade_all, hold, is,
    is_zero, line, mix, samples, steps_per_second,
};
pub use crate::common::{IN, OUT};
use crate::tools::{
    ChangeOversampler, DelayLine, Factor, FilterKind, Interpolator, Memory, Path, SoftSaturation,
    number, whole,
};

/// The name of the type.
pub const NAME: &str = "delay";
/// The setting for the number of taps, from 1 to 16. It begins at 1.
pub const TAPS: Key<u32> = Key::new("taps");
/// The setting for the layout of the output, which begins as [`OutputLayout::Input`].
pub const OUTPUT_LAYOUT: Key<OutputLayout> = Key::new("output layout");
/// The setting for the longest time, from 10 ms to 10 minutes. It begins at 5 seconds. A time that
/// goes beyond it, as when the tempo falls, is held there. 5 seconds have room for 10 quarter notes
/// at 120 per minute, and for a bar of four of them down to 48 per minute.
///
/// It decides how much memory the node takes: up to 2 MB for 5 seconds of stereo sound at 48 kHz in
/// `f32`.
pub const LONGEST: Key<Seconds> = Key::new("longest time");

/// Whether a tap is heard. It begins switched on. The loop goes on in the same rhythm without it.
pub const ON: Key<bool> = Key::new("on");
/// The time of a tap: from 1 ms to the [`LONGEST`], or from a 64th of a quarter note to 64 of them.
/// The taps begin half a quarter note apart. A dotted eighth is 0.75, and an eighth of a triplet is a
/// third.
///
/// In quarter notes it follows the tempo. It is never shorter than 1 ms, nor longer than the longest.
pub const TIME: Key<Time> = Key::new("time");
/// The level of a tap, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");
/// The place of a tap, from -1 at the left to 1 at the right. It begins in the centre, where the
/// sound keeps the places that it has.
///
/// On the way to a side, what is on the other one comes along. Sound from the centre keeps its power,
/// as in a [`pan`](crate::basic::pan) with its usual law. Sound that is on one side only is 3 dB
/// quieter when the tap is at a side, whichever it is. On the way to the other side it gets quieter than
/// that, by up to 4.2 dB. What differs between the sides gets lost: at a side, both are added up, and
/// sound that is opposite on them is gone.
///
/// In mono it does nothing.
pub const PAN: Key<Plain> = Key::new("pan");

/// The parameter for how much of the sound goes back into the line, from 0 to 1.25. It begins at 0.3.
///
/// All taps repeat together, after the longest of their times, whether that tap is on or not. At 1
/// nothing gets lost, and everything that comes in adds up. Above 1, repeats get louder until the loop
/// saturates, with peaks at about -6 dB, or lower with a [`FEEDBACK_DRIVE`]. A higher feedback gets
/// there sooner, but not louder.
///
/// While sound keeps coming in, the output is loudest with a feedback close to 1, where the curve
/// hardly bends. Drums with peaks at -6 dB reach 25 dB within a minute at 1, 12 dB at 1.01, 2 dB at
/// 1.1, and 0 dB at 1.25. With a drive of 6 dB, all of these stay below 0.
///
/// A loop that saturates cannot be as short as one that does not: see [`FEEDBACK_DRIVE`]. So a comb of
/// 1 ms falls in pitch as the feedback goes above 1.
pub const FEEDBACK: Key<Ratio> = Key::new("feedback");
/// The parameter that sends echoes from side to side, and begins switched off. What comes in goes to
/// the left only, as with a [`PAN`] of -1, and with each repeat left and right change places. So echoes
/// fall evenly to the left, to the right and so on. All taps go along, each from its own place.
///
/// In mono it does nothing.
pub const PING_PONG: Key<bool> = Key::new("ping-pong");
/// The parameter for how far a [`PING_PONG`] goes, from 0, where all echoes are in the middle, to 1 at
/// the very sides. It begins at 1.
///
/// Echoes that sound already move along, and each keeps its power, as in a [`pan`](crate::basic::pan)
/// with its usual law. So where both sides are added up to mono, echoes from the middle are 3 dB louder
/// than those from a side. The [`PAN`] of a tap moves both of its ends.
///
/// Echoes from before the ping-pong was switched on are still on both sides, which a narrow width adds
/// up: what is alike gets up to 3 dB louder, and what is opposite is lost.
///
/// Without a ping-pong it does nothing.
pub const PING_PONG_WIDTH: Key<Ratio> = Key::new("ping-pong width");
/// The parameter for the low cut in the loop, by 12 dB for each octave and with each repeat, from
/// 20 Hz to 2 kHz. It begins at 20 Hz, where it is off.
pub const FEEDBACK_LOW_CUT: Key<Hertz> = Key::new("feedback low cut");
/// The parameter for the high cut in the loop, from 200 Hz to 40 kHz. It begins at 40 kHz, where it is
/// off.
pub const FEEDBACK_HIGH_CUT: Key<Hertz> = Key::new("feedback high cut");
/// The parameter for how far the loop is driven into a soft curve, from 0 to 24 dB. It begins at 0,
/// where nothing is bent.
///
/// Quiet sound keeps its level, and with each repeat loud sound is pressed further below the level at
/// which the curve comes to rest: -12 dB with a drive of 12 dB.
///
/// It bends each channel alone, so on the louder side repeats are pressed down further, and the two
/// sides come closer to each other. It also takes away what lies below 2 Hz, which would add up.
///
/// The curve needs a while for each repeat. So with a drive, or with a feedback above 1, repeats are no
/// less than 2.5 ms apart at 48 kHz, 2.7 ms at 44.1 kHz, and 15 ms at 8 kHz. The first echo still comes
/// at its time, but a short comb gets a lower pitch: 1 ms sounds like 2.5. All that are further apart
/// come exactly at their time.
pub const FEEDBACK_DRIVE: Key<Decibels> = Key::new("feedback drive");
/// The parameter for what happens when a time changes, which begins as [`Change::Fade`].
pub const TIME_CHANGE: Key<Change> = Key::new("time change");
/// The parameter for how long a fade takes, from 1 ms to 2 seconds. It begins at 50 ms. One of a few
/// milliseconds ticks softly.
pub const FADE_TIME: Key<Seconds> = Key::new("fade time");
/// The parameter for the time in which a bend has gone 99% of its way, from 10 ms to 10 seconds. It
/// begins at 0.5 seconds. A long way takes longer, as the pitch has limits.
pub const BEND_TIME: Key<Seconds> = Key::new("bend time");
/// The parameter for how much of the result are echoes. The rest is the sound as it came. It begins at
/// 1, as in a send, where the original is heard beside it: only echoes.
///
/// Both together always make a whole, so in an insert the original gets quieter as echoes come in: by
/// 2.5 dB at a quarter, and by 6 dB at a half. In a send it keeps its level.
pub const MIX: Key<Ratio> = Key::new("mix");

/// The shortest time of a tap.
const SHORTEST: f64 = 0.001;
/// The least time in which a level, a mix, a place or a feedback goes from 0 to 1, and in which
/// something is switched on or off. A leap within a control step would tick.
const LEAP: f64 = 0.01;
/// The highest drive in decibels.
const HIGHEST_DRIVE: f64 = 24.0;
/// The frequency in hertz below which nothing comes back as far as the loop saturates. Higher up it
/// would shift the attack of bass a little with each repeat.
const LOWEST: f64 = 2.0;
/// The loudest sample that the curve gets, 60 dB above full level. The roundings of far louder ones
/// would be loud themselves, and take many repeats to go.
const LOUDEST: f64 = 1_000.0;
/// The highest feedback.
const HIGHEST_FEEDBACK: f64 = 1.25;
/// How far the curve is driven at least if only a feedback above 1 needs it.
///
/// At 1 it has no share, so nothing jumps there, and at the highest feedback it is all there is. What
/// the feedback has above 1 is a gain of the curve, which is the same for all of them then: quiet
/// sound gets exactly the feedback, and all repeats come to rest at the same level, which follows from
/// this drive. As both go through the oversampler, this also holds close to Nyquist, where it lets
/// only a quarter of the change through. Otherwise tones that nobody hears would grow there above all
/// others, and press them down.
const DRIVE_ABOVE_ONE: f64 = 1.637;

/// The least number of samples between the present and a place that moves. The interpolator looks 16
/// samples ahead, and in a loop a stretch has to fit in as well. A loop that saturates is no shorter
/// than this, beside the time that its curve needs.
const NEAREST_THAT_MOVES: usize = 32;
/// How many samples a place moves away in each sample at most, and how many it comes closer. So the
/// pitch goes no further than a twelfth, an octave and a fifth, in both directions. The interpolator
/// takes away what would fold back up to 3.7 times the speed.
const FASTEST: [f64; 2] = [2.0 / 3.0, -2.0];
/// How far a time may go for each sample that passes and still count as drifting, and not as a leap.
/// At this speed the pitch is off by 84 cents. A tempo that goes from 120 to 90 within 10 seconds
/// moves echoes of a dotted eighth by up to 1.7%.
const DRIFT: f64 = 0.05;
/// The seconds that count at most between two values of a time that drifts. A hand or a host sends one
/// at least as often, and what comes later is a leap from a time that stood still.
const LONGEST_PAUSE: f64 = 0.02;
/// The least time of a bend in seconds.
const SHORTEST_BEND: f64 = 0.01;
/// How fast a place may come close to the ends of the line, in parts of the way for each second.
const BRAKING: f64 = 200.0;

/// The layout in which a delay gives its echoes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutputLayout {
    /// That of its input: mono or stereo.
    #[default]
    Input,
    /// Always stereo, so echoes of mono sound can come from both sides. The delay works in stereo from
    /// the start, and keeps its echoes when stereo sound follows after mono sound.
    Stereo,
}

impl OutputLayout {
    fn layouts(self) -> Layouts {
        let stereo = Layout::stereo();
        match self {
            Self::Input => Layouts::only([Layout::mono(), stereo]),
            Self::Stereo => Layouts::only([stereo]),
        }
    }
}

impl Choice for OutputLayout {
    const ALL: &'static [Self] = &[Self::Input, Self::Stereo];

    fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Stereo => "stereo",
        }
    }
}

/// What happens when the time of a tap changes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Change {
    /// When the time leaps, the old place in the past fades into the new one, and the pitch stays. One
    /// fade runs at a time. The next one goes to the latest time.
    ///
    /// A time that only drifts, as with a tempo that gets slower or with gentle CV, is followed as in
    /// a bend that takes as long as a fade. While it does, the pitch is off by as much as the time
    /// moves: by 1.7% at most, or 29 cents, for a dotted eighth as the tempo falls from 120 to 90
    /// within 10 seconds. Many fades in a row would take highs away with every repeat. What moves by
    /// more than 5%, or by more than 1 ms at once, leaps.
    #[default]
    Fade,
    /// The place moves like the head of a tape machine, and the pitch slides, by no more than a twelfth:
    /// an octave and a fifth.
    ///
    /// Right behind the present there is no room for that, and the place fades: with less than 32
    /// samples, or 0.7 ms at 48 kHz.
    Bend,
}

impl Choice for Change {
    const ALL: &'static [Self] = &[Self::Fade, Self::Bend];

    fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Bend => "bend",
        }
    }
}

/// Repeats sound, with taps that each have a time, a level and a place, and a loop that repeats all
/// of them.
///
/// It is neutral with a [`MIX`] of 0: every bit passes, without a latency. Echoes come at whole
/// samples and are copies bit for bit. With a feedback of 1, both cuts off and no drive, so is every
/// repeat, for as long as nobody changes a time.
///
/// The loop saturates, then cuts lows and highs, and then adds what is left to what comes in. So the
/// first echo is the sound as it came.
///
/// While a time bends, highs above 0.8 of Nyquist get quieter, and false tones stay below -90 dB.
///
/// All delays that are made by one value of this type, or by its clones, share the table that
/// computes sound between samples.
#[derive(Debug, Default, Clone)]
pub struct Delay {
    interpolators: Library,
}

/// The settings of a [`Delay`].
#[derive(Debug, Clone)]
pub struct Settings {
    output: OutputLayout,
    taps: u32,
    longest: Seconds,
}

/// What each tap has.
fn of_taps(settings: &Settings) -> Result<[Description; 4], DescriptionError> {
    let taps = settings.taps;
    let first = |tap: u32| Time::QuarterNotes(0.5 * f64::from(tap));
    let seconds = Seconds(SHORTEST)..=settings.longest;
    let quarter_notes = QuarterNotes(1.0 / 64.0)..=QuarterNotes(64.0);
    let time = Description::time(
        TIME,
        "How long after the sound this echo comes.",
        seconds,
        quarter_notes,
        first(1),
    )?
    .logarithmic()?
    .in_steps_of(Seconds(0.001))?
    .repeated_with((1..=taps).map(first))?;
    let level = Decibels(f64::NEG_INFINITY)..=Decibels(12.0);
    Ok([
        Description::switch(
            ON,
            "When off, this echo is not heard, while the rhythm of the repeats stays.",
            true,
        )
        .repeated(taps),
        time,
        Description::number(
            LEVEL,
            "More makes this echo louder, and the lowest value is silence.",
            level,
            Decibels(0.0),
        )?
        .in_steps_of(Decibels(0.1))?
        .repeated(taps),
        Description::number(
            PAN,
            "Below 0 this echo moves to the left, and above 0 to the right.",
            Plain(-1.0)..=Plain(1.0),
            Plain(0.0),
        )?
        .in_steps_of(Plain(0.01))?
        .repeated(taps),
    ])
}

/// What all taps share.
fn of_all() -> Result<[Description; 10], DescriptionError> {
    let feedback = Ratio(0.0)..=Ratio(HIGHEST_FEEDBACK);
    let low_cut = Hertz(NO_LOW_CUT)..=Hertz(2_000.0);
    let high_cut = Hertz(200.0)..=Hertz(NO_HIGH_CUT);
    let drive = Decibels(0.0)..=Decibels(HIGHEST_DRIVE);
    let fade = Seconds(0.001)..=Seconds(2.0);
    let bend = Seconds(SHORTEST_BEND)..=Seconds(10.0);
    Ok([
        Description::number(
            FEEDBACK,
            "More makes the echoes repeat for longer, and above 1 they grow until they \
             distort.",
            feedback,
            Ratio(0.3),
        )?
        .in_steps_of(Ratio(0.01))?,
        Description::switch(
            PING_PONG,
            "When on, the echoes jump from side to side.",
            false,
        ),
        Description::number(
            PING_PONG_WIDTH,
            "More lets the ping-pong jump further, from the middle at 0 to the very sides at 1.",
            Ratio(0.0)..=Ratio(1.0),
            Ratio(1.0),
        )?
        .in_steps_of(Ratio(0.01))?,
        Description::number(
            FEEDBACK_LOW_CUT,
            "More takes bass away with each repeat, so that the echoes get thinner.",
            low_cut,
            Hertz(NO_LOW_CUT),
        )?
        .logarithmic()?
        .in_steps_of(Semitones(1.0))?,
        Description::number(
            FEEDBACK_HIGH_CUT,
            "Less takes highs away with each repeat, so that the echoes get darker.",
            high_cut,
            Hertz(NO_HIGH_CUT),
        )?
        .logarithmic()?
        .in_steps_of(Semitones(1.0))?,
        Description::number(
            FEEDBACK_DRIVE,
            "More makes loud repeats warmer, and then distorts them.",
            drive,
            Decibels(0.0),
        )?
        .in_steps_of(Decibels(0.1))?,
        Description::choice(
            TIME_CHANGE,
            "When the time of an echo changes, fade keeps the pitch, and bend slides it as a \
             tape machine does.",
            Change::default(),
        )?,
        Description::number(
            FADE_TIME,
            "How long the old time fades into the other one.",
            fade,
            Seconds(0.05),
        )?
        .logarithmic()?
        .in_steps_of(Seconds(0.001))?,
        Description::number(
            BEND_TIME,
            "How long the pitch slides until the other time is reached.",
            bend,
            Seconds(0.5),
        )?
        .logarithmic()?
        .in_steps_of(Seconds(0.01))?,
        Description::number(
            MIX,
            "More brings the echoes forward and the original back, until only echoes are left \
             at 1.",
            Ratio(0.0)..=Ratio(1.0),
            Ratio(1.0),
        )?
        .in_steps_of(Ratio(0.01))?,
    ])
}

impl NodeType for Delay {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Repeats sound as echoes."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Seconds(0.01)..=Seconds(600.0);
        let longest = Description::number(
            LONGEST,
            "How late an echo can come at most, where more takes more memory.",
            range,
            Seconds(5.0),
        )?
        .in_steps_of(Seconds(0.1))?;
        Ok(Descriptions::settings([
            Description::choice(
                OUTPUT_LAYOUT,
                "Stereo lets the echoes of mono sound come from both sides, and input keeps the \
                 layout that arrives.",
                OutputLayout::default(),
            )?,
            Description::whole(
                TAPS,
                "How many echoes there are before they all repeat, each with controls of its own.",
                1..=16,
                1,
            )?,
            longest.logarithmic()?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            output: settings.get(OUTPUT_LAYOUT)?,
            taps: settings.get(TAPS)?,
            longest: settings.get(LONGEST)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let parameters = of_taps(settings)?.into_iter().chain(of_all()?);
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to repeat.", Channels::OfNode)
            .with_audio_output(
                OUT,
                "The echoes, with as much of the original as the mix leaves.",
                Channels::OfNode,
            )
            .with_layouts(settings.output.layouts())
            .with_parameters(Descriptions::parameters(parameters)?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

impl<S: Sample> MakeNode<S> for Delay {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let step = session.step().samples();
        let channels = count(start, IN)?;
        let saturator = Saturator::new(start.place(FEEDBACK_DRIVE)?, channels, session)?;
        // The shortest repeat of a loop that saturates has to fit in as well.
        let longest =
            samples(settings.longest, session.rate()).max(saturator.latency + NEAREST_THAT_MOVES);
        let tap = |tap| -> Result<Tap, NodeError> {
            Ok(Tap {
                on: start.place(ON.at(tap))?,
                time: start.place(TIME.at(tap))?,
                level: start.place(LEVEL.at(tap))?,
                pan: start.place(PAN.at(tap))?,
                loudness: Gliding::default(),
                side: Gliding::default(),
                reader: Reader::new(step),
            })
        };
        let cut = |kind| Cut::new(kind, channels, session);
        let buffer = AudioBuffer::new(channels, step);
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            change: start.place(TIME_CHANGE)?,
            fade_time: start.place(FADE_TIME)?,
            bend_time: start.place(BEND_TIME)?,
            mix: start.place(MIX)?,
            ping_pong: start.place(PING_PONG)?,
            crossing: Gliding::default(),
            ping_pong_width: start.place(PING_PONG_WIDTH)?,
            closeness: Gliding::default(),
            is_stereo: channels == 2,
            taps: (0..settings.taps).map(tap).collect::<Result<_, _>>()?,
            repeats: Repeats {
                feedback: start.place(FEEDBACK)?,
                returned: Gliding::default(),
                reader: Reader::new(step),
                saturator,
                offset: cut(FilterKind::LowCut),
                low_cut: start.place(FEEDBACK_LOW_CUT)?,
                high_cut: start.place(FEEDBACK_HIGH_CUT)?,
                cuts: [cut(FilterKind::LowCut), cut(FilterKind::HighCut)],
            },
            wet: Gliding::default(),
            past: Past {
                lines: vec![DelayLine::new(longest, step); channels].into(),
                longest,
                interpolator: self.interpolators.get(session.rate(), Interpolator::new),
            },
            is_silent: true,
            is_input_zero: true,
            fed: buffer.clone(),
            memory: Scratch {
                sound: buffer.clone(),
                cut: buffer,
                other: vec![S::ZERO; step].into(),
                gains: vec![S::ZERO; step].into(),
                looped: Path::new(longest, step),
                path: Path::new(longest, step),
            },
        })
    }
}

/// A [`Delay`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    change: Place<Change>,
    fade_time: Place<Seconds>,
    bend_time: Place<Seconds>,
    mix: Place<Ratio>,
    ping_pong: Place<bool>,
    /// How much of left and right changes places in the loop.
    crossing: Gliding,
    ping_pong_width: Place<Ratio>,
    /// How far both sides come together where the taps read them, up to 1 in the middle. The loop knows
    /// nothing of it, so the repeats stay as they are.
    closeness: Gliding,
    is_stereo: bool,
    taps: Box<[Tap]>,
    repeats: Repeats<S>,
    /// The share of the echoes.
    wet: Gliding,
    past: Past<S>,
    /// Whether nothing of any sound is left, neither in the lines nor of one that passes them by.
    is_silent: bool,
    /// Whether only zeros came in so far in this control step.
    is_input_zero: bool,
    /// For a piece of a stretch: what goes into the lines.
    fed: AudioBuffer<S>,
    memory: Scratch<S>,
}

/// What was heard.
#[derive(Debug)]
struct Past<S> {
    /// One for each channel.
    lines: Box<[DelayLine<S>]>,
    /// In samples.
    longest: usize,
    interpolator: Arc<Interpolator<S>>,
}

/// Memory for a piece of a stretch, which means nothing afterwards.
#[derive(Debug)]
struct Scratch<S> {
    sound: AudioBuffer<S>,
    cut: AudioBuffer<S>,
    other: Box<[S]>,
    gains: Box<[S]>,
    /// Where the loop reads while its place moves.
    looped: Path<S>,
    /// The same for one tap after the other.
    path: Path<S>,
}

/// Samples that are computed in one go, a part of a stretch.
#[derive(Debug, Clone, Copy)]
struct Piece {
    /// The first one, counted from the start of the control step.
    first: usize,
    samples: usize,
    step: ControlStep,
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let session = controls.session();
        let rate = f64::from(session.rate().hz());
        let steps_per_second = steps_per_second(session);
        // Without any sound left, everything is at once where it is wanted. It also makes no
        // difference then whether the core left the node out while it was silent and a parameter or
        // the tempo moved.
        let most = (!self.is_silent).then_some(1.0 / (LEAP * steps_per_second));

        let delay = |tap: &Tap| controls.parameter(tap.time).now.0 * rate;
        let change = controls.parameter(self.change).now;
        let fade_time = controls.parameter(self.fade_time).now.0;
        let follow_time = match change {
            Change::Fade => math::max(fade_time, SHORTEST_BEND),
            Change::Bend => controls.parameter(self.bend_time).now.0,
        };
        let motion = Motion {
            step: rate / steps_per_second,
            change,
            fade: 1.0 / (fade_time * steps_per_second),
            // After so many times its time constant, 1% of the way is left.
            follow: 6.64 / (follow_time * rate),
            pause: LONGEST_PAUSE * rate,
            braking: BRAKING / rate,
            nearest: number(NEAREST_THAT_MOVES),
            farthest: number(self.past.longest),
        };

        let last = self.taps.iter().map(delay).fold(0.0, math::max);
        self.repeats.begin(controls, last, &motion, most);

        for tap in &mut self.taps {
            let wanted = delay(tap);
            // What was not heard until now can be anywhere.
            let is_free = most.is_none() || tap.loudness.value() == 0.0;
            let level = if controls.parameter(tap.on).now {
                math::db_to_gain(controls.parameter(tap.level).now.0)
            } else {
                0.0
            };
            tap.loudness.begin(level, most);
            let Plain(pan) = controls.parameter(tap.pan).now;
            let pan = if self.is_stereo { pan } else { 0.0 };
            tap.side.begin(pan, most.filter(|_| !is_free));
            tap.reader.begin(wanted, &motion, is_free);
        }
        let is_crossing = self.is_stereo && controls.parameter(self.ping_pong).now;
        let Ratio(width) = controls.parameter(self.ping_pong_width).now;
        let (crossing, closeness) = if is_crossing {
            (1.0, 1.0 - width)
        } else {
            (0.0, 0.0)
        };
        self.crossing.begin(crossing, most);
        self.closeness.begin(closeness, most);
        let Ratio(mix) = controls.parameter(self.mix).now;
        self.wet.begin(mix, most);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (first, frames) = (stretch.offset(), stretch.frames());
        let step = stretch.session().step();
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        output.silence();
        self.is_input_zero &= is_zero(input);

        // What the loop reads has to be written before.
        let taps = self.taps.iter().filter(|tap| !tap.loudness.stands_at(0.0));
        let most = taps.fold(self.repeats.room(), |most, tap| {
            most.min(tap.reader.room(0))
        });
        // Whatever happens, it has to get to the end.
        let most = most.max(1);
        let closer = self.closeness.ends().map(closer);
        let mut done = 0;
        while done < frames {
            let piece = Piece {
                first: first + done,
                samples: most.min(frames - done),
                step,
            };
            let part = done..done + piece.samples;
            done = part.end;

            let mut fed = self.fed.write(0..piece.samples);
            self.repeats
                .read(&self.past, piece, &mut fed, &mut self.memory);
            let Scratch { cut, gains, .. } = &mut self.memory;
            let gains = &mut gains[..piece.samples];
            let crossing = self.crossing.ends();
            if !self.crossing.stands_at(0.0) {
                let mut before = cut.write(0..piece.samples);
                line(crossing, step).write(piece.first, gains);
                for (before, fed) in before.channels_mut().zip(fed.channels_mut()) {
                    before.copy_from_slice(fed);
                }
                for (to, from) in [(0, 1), (1, 0)] {
                    if let (Some(to), Some(from)) = (fed.channel_mut(to), before.channel_mut(from))
                    {
                        fade(to, from, gains);
                    }
                }
            }
            let input = input.slice(part.clone());
            let shares = crossing.map(|share| Tap::shares(-share));
            add_shares(input, &mut fed, shares, piece, gains);
            for (line, fed) in self.past.lines.iter_mut().zip(fed.channels_mut()) {
                line.write(fed);
            }

            let mut output = output.slice_mut(part);
            let looped = self.repeats.reader_in_use();
            for tap in self.taps.iter().filter(|tap| !tap.loudness.stands_at(0.0)) {
                tap.add(
                    &self.past,
                    looped,
                    piece,
                    closer,
                    &mut output,
                    &mut self.memory,
                );
            }
            for line in &mut self.past.lines {
                line.advance(piece.samples);
            }
        }

        let shares = &mut self.memory.gains;
        mix(input, &mut output, self.wet, step, first, shares);
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        // Whatever the loop still holds soon comes into the lines, or is never heard.
        self.repeats.end_step();
        // Opposite sides can cancel on their way into the lines, but the mix lets them pass.
        let is_input_zero = std::mem::replace(&mut self.is_input_zero, true);
        self.is_silent = self.past.lines.end_step() && is_input_zero;
        activity(self.is_silent)
    }
}

/// How places in the past change in a control step.
#[derive(Debug, Clone, Copy)]
struct Motion {
    /// Its samples.
    step: f64,
    change: Change,
    /// The part of a fade that passes in it.
    fade: f64,
    /// How fast a place that moves follows its time, for each sample.
    follow: f64,
    /// [`LONGEST_PAUSE`] in samples.
    pause: f64,
    braking: f64,
    /// The ends of the line for places that move.
    nearest: f64,
    farthest: f64,
}

/// Reads the past at a place that can change.
///
/// While it stands still, that is a whole number of samples ago, so the sound stays bit for bit.
#[derive(Debug)]
struct Reader {
    /// Samples between the present and the place, at the end of the control step, and by how many
    /// samples that grows with each sample.
    at: f64,
    speed: f64,
    /// Where it goes.
    aim: f64,
    /// The time that was wanted last, in samples, and for how many samples it has been that.
    wanted: f64,
    waited: f64,
    /// Whether that time has leapt since the place last went for it.
    has_leapt: bool,
    /// While it moves: the place before the first sample of the control step, and that of each one.
    places: Box<[f64]>,
    is_moving: bool,
    /// The place to which it fades, and how much of that is heard.
    next: Option<(f64, Gliding)>,
}

impl Reader {
    fn new(step: usize) -> Self {
        Self {
            at: 0.0,
            speed: 0.0,
            aim: 0.0,
            wanted: 0.0,
            waited: 0.0,
            has_leapt: false,
            places: vec![0.0; step + 1].into(),
            is_moving: false,
            next: None,
        }
    }

    /// Begins a control step, with a time in samples. If it leaps, it is there at once, and knows
    /// nothing of any time before.
    fn begin(&mut self, wanted: f64, motion: &Motion, leaps: bool) {
        if leaps {
            self.stand(wanted.round());
            self.wanted = wanted;
            self.waited = 0.0;
            self.has_leapt = false;
            return;
        }
        self.waited += motion.step;
        let is_still = is(wanted, self.wanted);
        if !is_still {
            let reach = 1.0 + DRIFT * math::min(self.waited, motion.pause);
            self.has_leapt |= (wanted - self.wanted).abs() > reach;
            self.waited = 0.0;
        }
        self.wanted = wanted;
        let place = wanted.round();
        match self.next {
            Some((next, share)) if is(share.value(), 1.0) => self.stand(next),
            _ => {}
        }
        if let Some((_, share)) = &mut self.next {
            share.begin(1.0, Some(motion.fade));
            self.glide(self.aim, motion);
            return;
        }

        let can_move = math::min(wanted, self.at) >= motion.nearest;
        // A place that follows a time on its way goes between the samples. From one to the next, it
        // would wobble.
        let goal = if can_move && !is_still { wanted } else { place };
        let follows = motion.change == Change::Bend || !self.has_leapt;
        self.has_leapt = false;
        if (can_move && follows) || self.stands_at(goal) {
            self.glide(goal, motion);
        } else {
            let mut share = Gliding::default();
            share.begin(1.0, Some(motion.fade));
            self.next = Some((place, share));
            self.glide(self.aim, motion);
        }
    }

    fn stands_at(&self, place: f64) -> bool {
        self.speed == 0.0 && is(self.at, place) && is(self.aim, place)
    }

    /// Is at a place at once.
    fn stand(&mut self, place: f64) {
        self.at = place;
        self.speed = 0.0;
        self.aim = place;
        self.is_moving = false;
        self.next = None;
    }

    /// Goes on by a control step toward a place, which itself moves in a straight line from where it
    /// was to `goal`.
    ///
    /// It follows like a mass on a spring with just enough friction not to swing. So the pitch slides
    /// too, and never jumps.
    fn glide(&mut self, goal: f64, motion: &Motion) {
        self.is_moving = !self.stands_at(goal);
        if !self.is_moving {
            return;
        }
        let was_at_rest = is(self.aim, goal);
        let samples = self.places.len() - 1;
        self.places[0] = self.at;
        for sample in 1..=samples {
            let aim = self.aim + (goal - self.aim) * (number(sample) / number(samples));
            let pull = motion.follow * (aim - self.at) - 2.0 * self.speed;
            let speed = self.speed + motion.follow * pull;
            let [away, closer] = FASTEST;
            let fastest = math::min(away, motion.braking * (motion.farthest - self.at));
            let slowest = math::max(closer, motion.braking * (motion.nearest - self.at));
            self.speed = math::clamp(speed, slowest, fastest);
            self.at += self.speed;
            self.places[sample] = self.at;
        }
        self.aim = goal;
        // The last bit of the way, spread over the control step.
        let rest = (goal - self.at) / number(samples);
        if was_at_rest && rest.abs() < 0.0005 && self.speed.abs() < 0.0005 {
            for (sample, place) in self.places.iter_mut().enumerate() {
                *place += rest * number(sample);
            }
            self.places[samples] = goal;
            self.at = goal;
            self.speed = 0.0;
        }
    }

    /// How many samples can be read in this control step before the next ones are written, by one
    /// who reads `early` samples ahead of the place.
    fn room(&self, early: usize) -> usize {
        let head = if self.is_moving {
            let ways = self.places.windows(2).map(|pair| pair[0] - pair[1]);
            let speed = 1.0 + ways.fold(0.0, math::max);
            let nearest = self.places.iter().copied().fold(f64::INFINITY, math::min);
            // The interpolator looks further ahead for higher speeds.
            nearest - 16.0 * math::max(1.0, speed / 0.93)
        } else {
            self.at
        };
        let nearest = self.next.map_or(head, |(next, _)| math::min(next, head));
        whole(nearest).saturating_sub(early)
    }

    /// Lets a path follow it in a piece of the control step.
    fn lead<S: Sample>(&self, path: &mut Path<S>, past: &Past<S>, piece: Piece) {
        if self.is_moving {
            let places = &self.places[piece.first..=piece.first + piece.samples];
            path.follow(&past.interpolator, places);
        }
    }

    /// Whether it is at the same places as another one.
    fn goes_with(&self, other: &Self) -> bool {
        self.is_moving && other.is_moving && self.places == other.places
    }

    /// Reads all lines, for sound that comes out `early` samples too late. The rest is memory for as
    /// many samples.
    ///
    /// While it moves, `path` has to follow it.
    fn read<S: Sample>(
        &self,
        past: &Past<S>,
        path: &Path<S>,
        early: usize,
        piece: Piece,
        sound: &mut AudioMut<'_, S>,
        (other, shares): (&mut [S], &mut [S]),
    ) {
        if let Some((_, share)) = self.next {
            share.line(piece.step).write(piece.first, shares);
        }
        for (line, sound) in past.lines.iter().zip(sound.channels_mut()) {
            if self.is_moving {
                line.read_along(path, early, sound);
            } else {
                line.read(whole(self.at) - early, sound);
            }
            if let Some((next, _)) = self.next {
                line.read(whole(next) - early, other);
                fade(sound, other, shares);
            }
        }
    }
}

/// How much of the left and of the right goes to the left, and then to the right.
type Shares = [[f64; 2]; 2];

/// Brings both sides closer together, up to 1, where each is as loud on both. The power of each stays.
fn closer(closeness: f64) -> Shares {
    let angle = closeness * FRAC_PI_4;
    let (stays, goes) = (math::cos(angle), math::sin(angle));
    [[stays, goes], [goes, stays]]
}

/// Reads the lines for the output.
#[derive(Debug)]
struct Tap {
    on: Place<bool>,
    time: Place<Time>,
    level: Place<Decibels>,
    pan: Place<Plain>,
    /// The gain on its way, which is 0 while it is switched off.
    loudness: Gliding,
    /// The place between left and right on its way.
    side: Gliding,
    reader: Reader,
}

impl Tap {
    /// Where a place between -1 and 1 puts both sides.
    fn shares(pan: f64) -> Shares {
        if pan == 0.0 {
            return [[1.0, 0.0], [0.0, 1.0]];
        }
        let angle = pan.abs() * FRAC_PI_4;
        let (stays, comes) = (math::cos(angle), math::sin(angle));
        // Exactly 0 at the side.
        let left_over = math::sin(FRAC_PI_4 - angle) / FRAC_1_SQRT_2;
        if pan < 0.0 {
            [[stays, comes], [0.0, left_over]]
        } else {
            [[left_over, 0.0], [comes, stays]]
        }
    }

    /// Adds its sound to the output, with both sides brought `closer` before they get their places. Where
    /// the loop has read at the same places, it takes that path.
    fn add<S: Sample>(
        &self,
        past: &Past<S>,
        looped: Option<&Reader>,
        piece: Piece,
        closer: [Shares; 2],
        output: &mut AudioMut<'_, S>,
        memory: &mut Scratch<S>,
    ) {
        let path = if looped.is_some_and(|looped| self.reader.goes_with(looped)) {
            &memory.looped
        } else {
            self.reader.lead(&mut memory.path, past, piece);
            &memory.path
        };
        let gains = &mut memory.gains[..piece.samples];
        let mut sound = memory.sound.write(0..piece.samples);
        let other = &mut memory.other[..piece.samples];
        self.reader
            .read(past, path, 0, piece, &mut sound, (other, &mut *gains));
        let sound = memory.sound.read(0..piece.samples);
        let (side, loudness) = (self.side.ends(), self.loudness.ends());
        let shares = std::array::from_fn(|end| {
            let (panned, closer) = (Self::shares(side[end]), closer[end]);
            panned.map(|[left, right]| {
                [0, 1]
                    .map(|from| (left * closer[0][from] + right * closer[1][from]) * loudness[end])
            })
        });
        add_shares(sound, output, shares, piece, gains);
    }
}

/// Adds sound to another one, with the shares at the start and at the end of the control step. Of mono
/// sound only the first one counts. `gains` is memory for the piece.
fn add_shares<S: Sample>(
    sound: Audio<'_, S>,
    output: &mut AudioMut<'_, S>,
    [before, now]: [Shares; 2],
    piece: Piece,
    gains: &mut [S],
) {
    for (to, from) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let gain = line([before[to][from], now[to][from]], piece.step);
        if gain.is_still() && gain.end() == S::ZERO {
            continue;
        }
        let (Some(from), Some(to)) = (sound.channel(from), output.channel_mut(to)) else {
            continue;
        };
        gain.write(piece.first, gains);
        for ((to, from), gain) in to.iter_mut().zip(from).zip(&*gains) {
            *to += *from * *gain;
        }
    }
}

/// What leads sound back into the lines.
#[derive(Debug)]
struct Repeats<S> {
    feedback: Place<Ratio>,
    returned: Gliding,
    reader: Reader,
    saturator: Saturator<S>,
    /// Takes away what lies below all sound, as far as the curve bends. A feedback above 1 would raise
    /// an offset that nobody hears to full level.
    offset: Cut,
    low_cut: Place<Hertz>,
    high_cut: Place<Hertz>,
    cuts: [Cut; 2],
}

impl<S: Sample> Repeats<S> {
    /// Begins a control step. All taps repeat after `last` samples.
    fn begin(&mut self, controls: &Controls<'_, S>, last: f64, motion: &Motion, most: Option<f64>) {
        // What nobody heard until now can be anywhere.
        let is_free = most.is_none() || self.returned.value() == 0.0;
        let saturator = &mut self.saturator;
        if is_free {
            saturator.stop();
        }
        let Ratio(feedback) = controls.parameter(self.feedback).now;
        let Decibels(drive) = controls.parameter(saturator.drive).now;
        let is_wanted = feedback > 1.0 || (feedback > 0.0 && drive > 0.0);

        // The curve needs its time, also while it goes.
        let early = if is_wanted {
            saturator.latency
        } else {
            saturator.early()
        };
        let motion = Motion {
            nearest: motion.nearest + number(early),
            ..*motion
        };
        // One sample after the other would take far longer than the budget of many channels.
        let wanted = if early > 0 {
            math::max(last, motion.nearest)
        } else {
            last
        };
        self.reader.begin(wanted, &motion, is_free);

        let has_room = self.reader.room(saturator.latency) > 0;
        saturator.begin(is_wanted, has_room, most);
        // Before the curve is there, nothing may need it.
        let (feedback, drive) = if saturator.share.stands_at(1.0) {
            (feedback, drive)
        } else {
            (math::min(feedback, 1.0), 0.0)
        };
        self.returned.begin(feedback, most);
        saturator.bend(drive, self.returned, most);

        let most = most.filter(|_| !is_free);
        let bent = saturator.curve[2].end().into();
        self.offset.begin(Hertz(LOWEST), bent, most.map(|_| 1.0));
        for (cut, hertz) in self.cuts.iter_mut().zip([self.low_cut, self.high_cut]) {
            cut.begin_at(controls.parameter(hertz).now, most);
        }
    }

    /// How many samples can be read before the next ones are written.
    fn room(&self) -> usize {
        if self.returned.stands_at(0.0) {
            return usize::MAX;
        }
        self.reader.room(self.saturator.early())
    }

    /// What reads for the loop, unless nothing comes back.
    fn reader_in_use(&self) -> Option<&Reader> {
        (!self.returned.stands_at(0.0)).then_some(&self.reader)
    }

    /// Gives what comes back into the lines.
    fn read(
        &mut self,
        past: &Past<S>,
        piece: Piece,
        fed: &mut AudioMut<'_, S>,
        memory: &mut Scratch<S>,
    ) {
        if self.returned.stands_at(0.0) {
            fed.silence();
            return;
        }
        let Scratch {
            sound,
            cut,
            other,
            gains,
            looped,
            ..
        } = memory;
        let gains = &mut gains[..piece.samples];
        let other = &mut other[..piece.samples];
        let (reader, saturator) = (&self.reader, &mut self.saturator);
        reader.lead(looped, past, piece);
        if !saturator.share.stands_at(1.0) {
            reader.read(past, looped, 0, piece, fed, (&mut *other, &mut *gains));
        }
        if saturator.heard.is_some() {
            let mut bent = sound.write(0..piece.samples);
            let memory = (&mut *other, &mut *gains);
            reader.read(past, looped, saturator.latency, piece, &mut bent, memory);
            let loudest = S::from_f64(LOUDEST);
            for sample in bent.channels_mut().flatten() {
                *sample = math::clamp(*sample, -loudest, loudest);
            }
            // Before the curve, which also holds what this leaves of a loud sample.
            self.offset
                .process(&mut bent, piece.step, piece.first, cut, gains);
            saturator.process(piece, &mut bent);
            saturator
                .share
                .line(piece.step)
                .write(piece.first, &mut *gains);
            fade_all(fed, &mut bent, gains);
        }
        for one in &mut self.cuts {
            one.process(fed, piece.step, piece.first, cut, gains);
        }
        // The saturator sees to what is above 1.
        let way = self.returned.ends().map(|end| math::min(end, 1.0));
        line(way, piece.step).write(piece.first, gains);
        for fed in fed.channels_mut() {
            for (sample, gain) in fed.iter_mut().zip(&*gains) {
                *sample *= *gain;
            }
        }
    }

    /// Takes away numbers so small that some processors take many times longer for them. A long line
    /// can be silent for minutes before the node rests.
    fn end_step(&mut self) {
        self.saturator.channels.end_step();
        for cut in iter::once(&mut self.offset).chain(&mut self.cuts) {
            cut.end_step();
        }
    }
}

/// Bends the sound of the loop, and keeps it bounded with a feedback above 1.
///
/// It runs only when it is needed. As its sound comes later, it is read earlier. While it bends
/// nothing, that gives the same bits. So it first listens for as long as its filters reach, then takes
/// the place of the plain sound, and only then begins to bend.
#[derive(Debug)]
struct Saturator<S> {
    drive: Place<Decibels>,
    /// The drive on its way, in parts of the highest.
    driven: Gliding,
    /// One for each channel.
    channels: Box<[Bender<S>]>,
    latency: usize,
    factor: usize,
    /// The control step in raised samples.
    step: ControlStep,
    /// How many control steps it has heard, out of those that it needs. It runs only if there is a
    /// number.
    heard: Option<usize>,
    needed: usize,
    /// How much of its sound is in the place of the plain one.
    share: Gliding,
    /// How far the sound is driven, what brings quiet sound back to its level or above it, and how much
    /// of that is put into the place of the straight sound, in raised samples.
    curve: [Line<S>; 3],
    /// The last of these for each of them.
    shares: Box<[S]>,
}

#[derive(Debug, Clone)]
struct Bender<S> {
    oversampler: ChangeOversampler<S>,
    curve: SoftSaturation<S>,
}

impl<S: Sample> Memory for Bender<S> {
    fn reset(&mut self) {
        self.oversampler.reset();
        self.curve.reset();
    }

    fn end_step(&mut self) -> bool {
        self.oversampler.end_step() & self.curve.end_step()
    }
}

impl<S: Sample> Saturator<S> {
    fn new(drive: Place<Decibels>, channels: usize, session: &Session) -> Result<Self, NodeError> {
        let profile = session.profile();
        let factor = Factor::at_most(profile.oversampling());
        let late = SoftSaturation::<S>::LATE;
        let oversampler = ChangeOversampler::new(factor, profile.fidelity(), late);
        let step = factor.step(session.step());
        let step = step.ok_or_else(|| NodeError::Other("the control step is too long".into()))?;
        let latency = oversampler.latency();
        let bender = Bender {
            oversampler,
            curve: SoftSaturation::default(),
        };
        Ok(Self {
            drive,
            driven: Gliding::default(),
            channels: vec![bender; channels].into(),
            latency,
            factor: factor.get(),
            step,
            heard: None,
            needed: latency.div_ceil(session.step().samples()),
            share: Gliding::default(),
            curve: [Line::new(S::ZERO, S::ZERO, step); 3],
            shares: vec![S::ZERO; step.samples()].into(),
        })
    }

    fn stop(&mut self) {
        if self.heard.take().is_some() {
            self.channels.reset();
        }
        self.share = Gliding::default();
        self.driven = Gliding::default();
    }

    /// How many samples earlier it has to be read.
    fn early(&self) -> usize {
        self.heard.map_or(0, |_| self.latency)
    }

    /// Begins a control step. It can only start where there is room to read earlier.
    fn begin(&mut self, is_wanted: bool, has_room: bool, most: Option<f64>) {
        if is_wanted {
            self.heard = self.heard.or(has_room.then_some(0));
        } else if self.share.value() == 0.0 {
            self.stop();
        }
        // In silence there is nothing to listen to.
        if most.is_none() {
            self.heard = self.heard.map(|_| self.needed);
        }
        let is_ready = self.heard == Some(self.needed);
        let wanted = if is_wanted && is_ready { 1.0 } else { 0.0 };
        self.share.begin(wanted, most);
        self.heard = self.heard.map(|heard| self.needed.min(heard + 1));
    }

    /// Works out how it bends in this control step, for a drive in decibels and a feedback.
    fn bend(&mut self, drive: f64, feedback: Gliding, most: Option<f64>) {
        self.driven.begin(drive / HIGHEST_DRIVE, most);
        let (driven, feedback) = (self.driven.ends(), feedback.ends());
        let ends: [[f64; 3]; 2] = std::array::from_fn(|end| {
            let drive = math::db_to_gain(driven[end] * HIGHEST_DRIVE);
            // Nothing without a drive, as in the node that does only this.
            let of_drive = 1.0 - 1.0 / (drive * drive);
            let above_one = math::max(feedback[end] - 1.0, 0.0);
            let of_feedback = above_one / (HIGHEST_FEEDBACK - 1.0);
            let share = math::max(of_drive, of_feedback);
            if share == 0.0 {
                return [1.0, 1.0, 0.0];
            }
            let least = 1.0 + (DRIVE_ABOVE_ONE - 1.0) * of_feedback / share;
            let (drive, gain) = (math::max(drive, least), 1.0 + above_one / share);
            [drive, gain / drive, share]
        });
        self.curve = std::array::from_fn(|value| line(ends.map(|end| end[value]), self.step));
    }

    fn process(&mut self, piece: Piece, sound: &mut AudioMut<'_, S>) {
        let first = piece.first * self.factor;
        let [drive, level, share] = self.curve;
        let shares = &mut self.shares[..piece.samples * self.factor];
        share.write(first, shares);
        for (sound, channel) in sound.channels_mut().zip(&mut self.channels) {
            let Bender { oversampler, curve } = channel;
            oversampler.process(sound, |place, raised| {
                curve.change(raised, drive, level, first + place);
                for (sample, share) in raised.iter_mut().zip(&shares[place..]) {
                    *sample *= *share;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use tonemill_core::SampleRate;
    use tonemill_core::control::Core;
    use tonemill_core::graph::{Graph, NodeId, NodeSpec};
    use tonemill_core::registry::Registry;

    use super::*;

    /// The table takes longer to compute than all else that a delay needs, so it is there once for
    /// all of them.
    #[test]
    fn delays_share_the_table_of_their_interpolator() {
        let delay = Delay::default();
        let mut types = Registry::<f32>::new();
        types.insert(delay.clone()).expect("a new name");
        let mut graph = Graph::default();
        graph.nodes.insert(NodeId::new(1), NodeSpec::new(NAME));
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let _sides = Core::new(Session::new(rate), types).start(&graph);
        let is_there =
            || -> Interpolator<f32> { unreachable!("the delay in the graph has made it") };
        let _interpolator = delay.interpolators.get(rate, is_there);
    }
}

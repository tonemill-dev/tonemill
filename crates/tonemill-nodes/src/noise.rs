//! Noise that lasts: wind, surf, a waterfall, or the air of a room.
//!
//! No note starts it. It sounds as soon as it is in a graph, and [`LEVEL`] fades it in and out, by hand, by
//! a curve, or by an [envelope](crate::control::Envelope) that follows notes. Here is a wind far away:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Hertz, Ratio, Seconds};
//! # use tonemill_nodes::noise;
//! let wind = NodeSpec::new(noise::NAME)
//!     .with_value(noise::HIGH_CUT, Hertz(500.0))
//!     .with_value(noise::MOVEMENT, Ratio(0.8))
//!     .with_value(noise::MOVEMENT_TIME, Seconds(40.0));
//! ```

use tonemill_core::node::{
    AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Ratio, Seconds};
use tonemill_core::{Layout, Sample, math};

pub use crate::common::OUT;
use crate::common::{level, ratio, steps_per_second, toward_hertz};
use crate::tools::{MovingNoise, Swings, Tint};

/// The name of the type.
pub const NAME: &str = "noise";

/// The parameter for how much stronger each octave is than the one below, in each hertz, from -6 to 0 dB.
/// It begins at -4.5.
///
/// At 0 the noise is white, at -3 pink, and at -6 brown. The slope begins at 12 Hz.
pub const COLOUR: Key<Decibels> = Key::new("colour");
/// The parameter for the frequency below which the noise gets weaker, by 6 dB with each octave against what
/// its colour says, from 20 to 2,000 Hz. It begins at 40.
pub const LOW_CUT: Key<Hertz> = Key::new("low cut");
/// The parameter for the frequency above which the noise falls, by 6 dB with each octave more than its
/// colour says, from 100 to 40,000 Hz. It begins at 1,500. At the end it takes nothing away that is heard.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how much left and right differ, from 0 to 1, where it begins.
///
/// At 1 the highs of both sides have nothing in common. Below 200 Hz they have the more, the lower they
/// are, so that the lows are as strong in mono.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for how far the colour of each part of the noise moves by itself, from 0 to 1. It begins at
/// 0.3.
///
/// Eight parts, each with one and a half octaves, get darker and brighter at a pace of their own. At 1 the
/// [`COLOUR`] of each goes 3 dB down and up, but never beyond white and brown.
pub const MOVEMENT: Key<Ratio> = Key::new("movement");
/// The parameter for how long a part takes to get darker, brighter, and back, from 1 to 300 seconds. It
/// begins at 20. One part takes up to twice as long as another.
pub const MOVEMENT_TIME: Key<Seconds> = Key::new("movement time");
/// The parameter for the level, from silence to 12 dB. It begins at 0, where the noise is about as loud as a
/// note of an instrument.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The loudness at a [`LEVEL`] of 0 dB, against a sine of 1 kHz at full scale.
const LOUDNESS: Decibels = Decibels(-20.0);

/// Noise that lasts and slowly changes.
///
/// It is equally loud whatever its colour, its cuts, its width and its movement are, so each of them only
/// changes how it sounds, and nothing but [`LEVEL`] is a volume. Loudness is estimated as in ITU-R BS.1770,
/// up to 20 kHz.
/// The more of the noise is low, the higher are its peaks.
///
/// Two of them in a graph have nothing in common, and neither do two seeds.
///
/// It takes no input that could wake it, so it never rests. While its level is silence it hardly costs
/// anything.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Noise;

impl NodeType for Noise {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Makes noise that lasts, such as wind, surf or a waterfall, without any notes."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(
                OUT,
                "The noise, in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }
}

fn parameters() -> Result<[Description; 7], NodeError> {
    let colour = Description::number(
        COLOUR,
        "How much stronger each octave is than the one below: 0 hisses as white noise, -3 is pink, and -6 \
         rumbles as brown noise.",
        Decibels(-6.0)..=Decibels(0.0),
        Decibels(-4.5),
    )?;
    let cut = |key, text, [low, high]: [f64; 2], default| -> Result<Description, NodeError> {
        let cut = Description::number(key, text, Hertz(low)..=Hertz(high), Hertz(default))?;
        Ok(cut.logarithmic()?.in_steps_of(Hertz(1.0))?)
    };
    let time = Description::number(
        MOVEMENT_TIME,
        "How long a part of the noise takes to get darker, brighter and back.",
        Seconds(1.0)..=Seconds(300.0),
        Seconds(20.0),
    )?;
    Ok([
        colour.in_steps_of(Decibels(0.1))?,
        cut(
            LOW_CUT,
            "Below this frequency the noise gets softer, which takes away rumble.",
            [20.0, 2_000.0],
            40.0,
        )?,
        cut(
            HIGH_CUT,
            "Above this frequency the noise gets softer still, as if it came from further away.",
            [100.0, 40_000.0],
            1_500.0,
        )?,
        ratio(
            WIDTH,
            "How much the noise differs between left and right, from the middle to all around.",
            [0.0, 1.0],
            1.0,
        )?,
        ratio(
            MOVEMENT,
            "How far the noise gets darker and brighter by itself, a little for air and a lot for wind.",
            [0.0, 1.0],
            0.3,
        )?,
        time.logarithmic()?.in_steps_of(Seconds(0.1))?,
        level(
            LEVEL,
            "How loud the noise is, whatever its colour.",
            12.0,
            0.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Noise {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        Ok(Running {
            output: start.place(OUT)?,
            colour: start.place(COLOUR)?,
            cuts: [start.place(LOW_CUT)?, start.place(HIGH_CUT)?],
            cuts_at: [0.0; 2],
            width: start.place(WIDTH)?,
            movement: start.place(MOVEMENT)?,
            movement_time: start.place(MOVEMENT_TIME)?,
            level: start.place(LEVEL)?,
            step_seconds: 1.0 / steps_per_second(session),
            swings: Swings::default(),
            noise: MovingNoise::<S>::new(session.rate(), session.step()),
        })
    }
}

/// A [`Noise`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    colour: Place<Decibels>,
    cuts: [Place<Hertz>; 2],
    /// Where they are at the end of the control step, in hertz.
    cuts_at: [f64; 2],
    width: Place<Ratio>,
    movement: Place<Ratio>,
    movement_time: Place<Seconds>,
    level: Place<Decibels>,
    /// The length of a control step.
    step_seconds: f64,
    swings: Swings,
    noise: MovingNoise<S>,
}

/// How narrow a cut by 6 dB with each octave is.
const SOFT: f64 = 0.5;

/// What the chance of the node is for.
const NOISE: u64 = 0;
const SWINGS: u64 = 1;

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let time = controls.parameter(self.movement_time);
        self.swings
            .begin(time.map(|time| time.0), self.step_seconds);

        let level = controls.parameter(self.level);
        let gains = [level.before, level.now].map(|level| math::db_to_gain(level.0 + LOUDNESS.0));
        if gains.iter().all(|gain| *gain == 0.0) {
            self.noise.rest();
            return;
        }

        let fall = controls.parameter(self.colour).now.0 / -6.0;
        let movement = controls.parameter(self.movement).now.0;
        let chance = controls.chance().of(SWINGS);
        let falls = std::array::from_fn(|part| {
            let swing = 0.5 * movement * self.swings.value(part, chance);
            math::clamp(fall + swing, 0.0, 1.0)
        });
        // A cut that opened at once would let out much more until the gain has followed.
        let is_silent = self.noise.is_silent();
        for (cut, place) in self.cuts_at.iter_mut().zip(self.cuts) {
            let wanted = controls.parameter(place).now.0;
            *cut = if is_silent {
                wanted
            } else {
                toward_hertz(*cut, wanted, SOFT)
            };
        }
        let tint = Tint {
            falls,
            cuts: self.cuts_at,
            width: controls.parameter(self.width).now.0,
        };
        self.noise.begin(&tint, gains);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // An output that nobody asks for is silent.
        if self.noise.is_silent() {
            return;
        }
        let (chance, sample, first) = (
            stretch.chance().of(NOISE),
            stretch.sample(),
            stretch.offset(),
        );
        if let Some(sides) = stretch.output(self.output).channel_array_mut() {
            self.noise.process(chance, sample, first, sides);
        }
    }
}

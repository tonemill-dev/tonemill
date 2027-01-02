//! Running water: a small stream, a brook over stones, or water that is nearly calm.
//!
//! No note starts it. It sounds as soon as it is in a graph, and [`LEVEL`] fades it in and out, by hand, by
//! a curve, or by an [envelope](crate::control::Envelope) that follows notes. Here is a brook over stones:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::Ratio;
//! # use tonemill_nodes::stream;
//! let brook = NodeSpec::new(stream::NAME)
//!     .with_value(stream::FLOW, Ratio(0.8))
//!     .with_value(stream::SIZE, Ratio(0.35))
//!     .with_value(stream::CALM, Ratio(0.0));
//! ```
//!
//! Water sounds by the bubbles of air that it takes in, each of which rings for a moment. For a waterfall or
//! rain, in which nobody hears single bubbles, the node [`noise`](crate::noise) is the one to take.

mod bubbles;
mod gulp;
#[cfg(test)]
mod heard;
mod kind;
mod moment;
mod places;
#[cfg(feature = "presets")]
mod presets;

use tonemill_core::node::{
    AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Ratio};
use tonemill_core::{ControlStep, Layout, Line, Sample, math};

use self::bubbles::Bubbles;
use self::kind::{Kind, Wishes};
use self::moment::Moment;
use self::places::Places;
pub use crate::common::OUT;
use crate::common::{level, ratio};

/// The name of the type.
pub const NAME: &str = "stream";

/// The parameter for how much water flows, from 0 to 1. It begins at 0.43.
///
/// More water takes in air more often, and at more places. The bubbles that were there with less still come. It is
/// no volume: with more of them, each is softer.
pub const FLOW: Key<Ratio> = Key::new("flow");
/// The parameter for how fast the water goes, from 0.01 to 2. It begins at 0.7.
///
/// Slow water gulps less often, and what follows a gulp takes longer. The places take longer to get busy and calm
/// again as well. The tiny bubbles between them only get softer, so it is not merely sparser.
///
/// Below 0.2 a gulp stays as it is, and only the pauses grow. With the usual [`FLOW`] there are about 130 gulps in a
/// minute at 0.2, 30 at 0.05, and 7 at 0.01, where the water is still but for one now and then. With little
/// flow it is nearly empty there, with pauses that can last for minutes.
pub const SPEED: Key<Ratio> = Key::new("speed");
/// The parameter for how large the bubbles are, from 0 to 1. It begins at 0.63.
///
/// A typical one is a millimetre in radius at 0, where it rings at about 3 kHz, and 6 at 1, where it gurgles at
/// about 500 Hz.
pub const SIZE: Key<Ratio> = Key::new("size");
/// The parameter for how calm the water is, from 0 to 1. It begins at 0.25.
///
/// Lively water is full of tiny bubbles. In calm water they are hardly heard, there are fewer places, and these get
/// busy and calm by more, which leaves pauses.
pub const CALM: Key<Ratio> = Key::new("calm");
/// The parameter for how often a few small and bright bubbles come that stand out, from 0, where it begins, to 1.
/// Then they come about once in a second.
pub const SPARKLE: Key<Ratio> = Key::new("sparkle");
/// The parameter for how loud the trickle is, from silence to 12 dB. It begins at 0.
///
/// This is the crowd of tiny bubbles that come by themselves and fill the pauses between the gulps. Without it, there
/// is silence in them.
pub const TRICKLE: Key<Decibels> = Key::new("trickle");
/// The parameter for how far the places are apart between left and right, from 0 to 1. It begins at 0.4. At 0
/// everything is in the middle.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the level, from silence to 12 dB. It begins at 0, which leaves room for the loudest bubbles.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// Running water.
///
/// It is about equally loud whatever flows, and however large the bubbles are, so nothing but [`LEVEL`] is a
/// volume. Water in which little comes is a few decibels softer, and with a [`SPEED`] below 0.2 it is softer still, as
/// nothing makes up for the gulps that are missing. A bubble keeps what the parameters say when its gulp of air is
/// taken, as a note does. One of the trickle keeps what they say when it comes. Only [`LEVEL`] follows at once.
///
/// What is heard follows from the time on the clock, the seed and the parameters. So while these stand still, a jump
/// to a moment sounds like playing up to it, but what already rang there is missing. In very slow water, a gulp ends
/// after five seconds in both. Two of them in a graph have no bubble in common, and neither do two seeds.
///
/// It takes no input that could wake it, so it never rests. While its level is silence it hardly costs
/// anything.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stream;

impl NodeType for Stream {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Makes running water, from a brook over stones to calm water, without any notes."
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(
                OUT,
                "The water, in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }
}

fn parameters() -> Result<[Description; 8], NodeError> {
    Ok([
        ratio(
            FLOW,
            "How much water flows: more of it takes in air more often, and at more places.",
            [0.0, 1.0],
            0.43,
        )?,
        Description::number(
            SPEED,
            "How fast the water goes: slow water gulps less often and takes its time.",
            Ratio(0.01)..=Ratio(2.0),
            Ratio(0.7),
        )?
        .logarithmic()?
        .in_steps_of(Ratio(0.001))?,
        ratio(
            SIZE,
            "How large the bubbles are: large ones gurgle low, and small ones ring high.",
            [0.0, 1.0],
            0.63,
        )?,
        ratio(
            CALM,
            "How calm the water is, from tiny bubbles everywhere to single gulps with pauses between.",
            [0.0, 1.0],
            0.25,
        )?,
        ratio(
            SPARKLE,
            "How often a few small and bright bubbles come that stand out.",
            [0.0, 1.0],
            0.0,
        )?,
        level(
            TRICKLE,
            "How loud the tiny bubbles are that fill the pauses between the gulps.",
            12.0,
            0.0,
        )?,
        ratio(
            WIDTH,
            "How far the bubbles are apart between left and right, from the middle to all around.",
            [0.0, 1.0],
            0.4,
        )?,
        level(LEVEL, "How loud the water is, whatever flows.", 12.0, 0.0)?,
    ])
}

impl<S: Sample> MakeNode<S> for Stream {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let (rate, step) = (start.session().rate(), start.session().step());
        let part = step.min(ControlStep::for_rate(rate));
        Ok(Running {
            output: start.place(OUT)?,
            flow: start.place(FLOW)?,
            speed: start.place(SPEED)?,
            size: start.place(SIZE)?,
            calm: start.place(CALM)?,
            sparkle: start.place(SPARKLE)?,
            trickle: start.place(TRICKLE)?,
            width: start.place(WIDTH)?,
            level: start.place(LEVEL)?,
            kind: None,
            places: Places::new(),
            bubbles: Bubbles::new(rate, part),
            part: part.samples(),
            gains: Line::new(S::ZERO, S::ZERO, step),
            line: vec![S::ZERO; step.samples()].into(),
        })
    }
}

/// A [`Stream`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    flow: Place<Ratio>,
    speed: Place<Ratio>,
    size: Place<Ratio>,
    calm: Place<Ratio>,
    sparkle: Place<Ratio>,
    trickle: Place<Decibels>,
    width: Place<Ratio>,
    level: Place<Decibels>,
    /// What the water is like, as long as nothing moves it.
    kind: Option<Kind>,
    places: Places,
    bubbles: Bubbles,
    /// Samples for which bubbles begin at once. In a control step that is longer than usual there are several such
    /// parts, as there is only so much room for what begins in one, and bubbles bend and go from one to the next.
    part: usize,
    /// The gain of all through the control step, and memory for it.
    gains: Line<S>,
    line: Box<[S]>,
}

/// What the chance of the node is for.
const BUBBLES: u64 = 1;

impl<S: Sample> Running<S> {
    fn is_silent(&self) -> bool {
        self.gains.start() == S::ZERO && self.gains.end() == S::ZERO
    }

    fn kind(&self, controls: &Controls<'_, S>) -> Kind {
        let ratio = |place: Place<Ratio>| controls.parameter(place).now.0;
        Kind::new(&Wishes {
            flow: ratio(self.flow),
            size: ratio(self.size),
            calm: ratio(self.calm),
            speed: ratio(self.speed),
            sparkle: ratio(self.sparkle),
            width: ratio(self.width),
            trickle: math::db_to_gain(controls.parameter(self.trickle).now.0),
        })
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let session = controls.session();
        let gain = |level: Decibels| S::from_f64(math::db_to_gain(level.0));
        let level = controls.parameter(self.level);
        self.gains = Line::new(gain(level.before), gain(level.now), session.step());
        if !controls.are_still() {
            self.kind = None;
        }
        if self.is_silent() {
            self.places.rest();
            self.bubbles.rest();
            return;
        }

        if self.kind.is_none() {
            self.kind = Some(self.kind(controls));
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // An output that nobody asks for is silent.
        if self.is_silent() {
            return;
        }
        let Some(kind) = self.kind else {
            return;
        };
        let (first, start) = (stretch.offset(), stretch.sample());
        let hz = f64::from(stretch.session().rate().hz());
        let chance = stretch.chance().of(BUBBLES);
        let mut output = stretch.output(self.output);
        let Some([left, right]) = output.channel_array_mut() else {
            return;
        };
        // It still holds an earlier sound, and bubbles only add to it.
        left.fill(S::ZERO);
        right.fill(S::ZERO);
        let mut done = 0;
        while done < left.len() {
            let place = (first + done) % self.part;
            if place == 0 {
                let moment = Moment::new(start + done as u64, self.part, hz);
                self.bubbles.begin_step();
                self.places.begin(chance, &moment, &kind, &mut self.bubbles);
            }
            let end = left.len().min(done + self.part - place);
            let sides = [&mut left[done..end], &mut right[done..end]];
            self.bubbles.add_to(place, sides);
            done = end;
        }
        let line = &mut self.line[..left.len()];
        self.gains.write(first, line);
        for sound in [left, right] {
            for (sample, gain) in sound.iter_mut().zip(&*line) {
                *sample *= *gain;
            }
        }
    }
}

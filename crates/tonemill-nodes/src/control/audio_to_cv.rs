//! A node that lets sound move something.

use tonemill_core::node::{
    Activity, AudioInput, Channels, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType,
    Place, Session, Start, Stretch,
};
use tonemill_core::parameter::Values;
use tonemill_core::unit::Plain;
use tonemill_core::{Layout, Sample};

pub use super::OUT;
pub use crate::common::IN;
use crate::common::activity;

/// The name of the type.
pub const NAME: &str = "audio to cv";

/// Gives the last sample of each control step as CV.
///
/// This is for slow signals that come as sound. What moves faster than half as often as there are
/// control steps is folded down, as at Nyquist. For how loud sound is, there is a
/// [`Follower`](super::Follower). It takes mono sound, and a [`Convert`](crate::basic::Convert)
/// brings other sound there.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AudioToCv;

impl NodeType for AudioToCv {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Takes a slow signal that comes as sound, so that it can move what a knob would turn."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(
                IN,
                "The signal, as sound in mono.",
                Channels::Fixed(Layout::mono()),
            )
            .with_cv_output(OUT, "The signal at the end of each control step."))
    }
}

impl<S: Sample> MakeNode<S> for AudioToCv {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            is_zero: true,
        })
    }
}

/// An [`AudioToCv`] in a graph.
#[derive(Debug)]
struct Running {
    input: Place<AudioInput>,
    output: Place<CvOutput<Plain>>,
    /// Whether the latest value is the one that silence gives.
    is_zero: bool,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let sound = stretch.input(self.input).channel(0);
        let last = sound.and_then(<[S]>::last).copied().unwrap_or(S::ZERO);
        self.is_zero = last == S::ZERO;
        stretch.set_cv(self.output, Plain(last.into()));
    }

    fn end_step(&mut self) -> Activity {
        activity(self.is_zero)
    }
}

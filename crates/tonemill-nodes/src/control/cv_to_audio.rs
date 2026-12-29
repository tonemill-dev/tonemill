//! A node that gives CV as sound.

use tonemill_core::node::{
    AudioOutput, Channels, CvInput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Key, Values};
use tonemill_core::unit::Plain;
use tonemill_core::{Layout, Sample};

pub use crate::common::OUT;

/// The name of the type.
pub const NAME: &str = "cv to audio";
/// The value to give as sound.
pub const IN: Key<CvInput<Plain>> = Key::new("in");

/// Gives CV as sound in mono, in a straight line from one control step to the next.
///
/// This is for inputs that take sound, such as that of a [`Multiply`](crate::basic::Multiply), and to
/// look at CV as at any other sound.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CvToAudio;

impl NodeType for CvToAudio {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Gives a value that moves as sound, for inputs that take nothing else."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_cv_input(IN, "The value to give as sound.")
            .with_audio_output(
                OUT,
                "The value at each sample, in mono.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for CvToAudio {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
        })
    }
}

/// A [`CvToAudio`] in a graph.
#[derive(Debug)]
struct Running {
    input: Place<CvInput<Plain>>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let value = stretch.cv(self.input);
        if value.before == Plain(0.0) && value.now == Plain(0.0) {
            // An output that nobody asks for is silent.
            return;
        }
        let line = value.line::<S>(stretch.session().step());
        let offset = stretch.offset();
        for channel in stretch.output(self.output).channels_mut() {
            line.write(offset, channel);
        }
    }
}

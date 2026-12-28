//! A node that gives each channel an output of its own.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Descriptions, Name, Values};
use tonemill_core::{Layouts, Sample};

use super::parts::{self, Part, Way};
pub use super::parts::{LAYOUT, PAIRS, Settings};
pub use crate::common::IN;

/// The name of the type.
pub const NAME: &str = "split";

/// Gives each channel of a layout an output of its own in mono, named after the
/// [channel](tonemill_core::Channel::name), such as "rear left" or "centre".
///
/// With [`PAIRS`], the left and the right channel of a place share an output in stereo, which has the
/// name of the place, such as "rear". A [`combine`](crate::basic::combine) with the same settings is
/// the way back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Split;

impl NodeType for Split {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Gives each channel an output of its own, so that each can be treated alone."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        parts::settings()
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Settings::read(settings)
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let description = NodeDescription::new()
            .with_audio_input(IN, "The sound to take apart.", Channels::OfNode)
            .with_layouts(Layouts::only([settings.layout.clone()]));
        let parts = settings.parts().into_iter();
        Ok(parts.fold(description, |description, part| {
            let (text, layout) = (part.text(), part.layout());
            description.with_audio_output_named(Name(part.name), text, layout)
        }))
    }
}

impl<S: Sample> MakeNode<S> for Split {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let output = |part: Part| {
            Ok(Way {
                place: start.place_named(&part.name)?,
                channels: part.channels,
            })
        };
        let outputs = settings.parts().into_iter().map(output);
        Ok(Running {
            input: start.place(IN)?,
            outputs: outputs.collect::<Result<_, NodeError>>()?,
        })
    }
}

/// A [`Split`] in a graph.
#[derive(Debug)]
struct Running {
    input: Place<AudioInput>,
    outputs: Box<[Way<AudioOutput>]>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        for Way { place, channels } in &self.outputs {
            let mut output = stretch.output(*place);
            for (output, channel) in output.channels_mut().zip(channels) {
                output.copy_from_slice(input.channel(*channel).unwrap_or_default());
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        // It remembers nothing.
        Activity::Resting
    }
}

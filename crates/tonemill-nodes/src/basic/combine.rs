//! A node that puts channels together.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Descriptions, Name, Values};
use tonemill_core::{Layouts, Sample};

use super::parts::{self, Part, Way};
pub use super::parts::{LAYOUT, PAIRS, Settings};
pub use crate::common::OUT;

/// The name of the type.
pub const NAME: &str = "combine";

/// Puts the channels of a layout together, each from an input of its own in mono, named after the
/// [channel](tonemill_core::Channel::name). A channel to whose input nothing leads is silent.
///
/// With [`PAIRS`], the left and the right channel of a place share an input in stereo, which has the
/// name of the place. A [`split`](crate::basic::split) with the same settings is the way back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Combine;

impl NodeType for Combine {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Puts single channels together into one sound."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        parts::settings()
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Settings::read(settings)
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let layout = &settings.layout;
        let description = NodeDescription::new()
            .with_audio_output(
                OUT,
                "All channels as one sound.",
                Channels::Fixed(layout.clone()),
            )
            .with_layouts(Layouts::only([layout.clone()]));
        let parts = settings.parts().into_iter();
        Ok(parts.fold(description, |description, part| {
            let (text, layout) = (part.text(), part.layout());
            description.with_audio_input_named(Name(part.name), text, layout)
        }))
    }
}

impl<S: Sample> MakeNode<S> for Combine {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let input = |part: Part| {
            Ok(Way {
                place: start.place_named(&part.name)?,
                channels: part.channels,
            })
        };
        let inputs = settings.parts().into_iter().map(input);
        Ok(Running {
            inputs: inputs.collect::<Result<_, NodeError>>()?,
            output: start.place(OUT)?,
        })
    }
}

/// A [`Combine`] in a graph.
#[derive(Debug)]
struct Running {
    inputs: Box<[Way<AudioInput>]>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        for Way { place, channels } in &self.inputs {
            let input = stretch.input(*place);
            let mut output = stretch.output(self.output);
            for (input, channel) in input.channels().zip(channels) {
                if let Some(output) = output.channel_mut(*channel) {
                    output.copy_from_slice(input);
                }
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        // It remembers nothing.
        Activity::Resting
    }
}

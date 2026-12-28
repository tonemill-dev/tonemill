//! A node that adds up sound.

use tonemill_core::Sample;
use tonemill_core::node::{
    Activity, AudioInputs, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Descriptions, Key, Values};

pub use crate::common::{LAYOUT, OUT};
use crate::common::{describe_layout, hold};

/// The name of the type.
pub const NAME: &str = "mix";
/// The sounds that it adds up. There can be any number of them, each at a
/// [place](Key::at) of its own.
pub const IN: Key<AudioInputs> = Key::new("in");

/// Adds up its inputs, in the order of their numbers.
///
/// The level of each is the gain of the edge that leads to it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Mix;

/// The settings of a [`Mix`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
}

impl NodeType for Mix {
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
        Ok(NodeDescription::new()
            .with_audio_inputs(IN, settings.channels)
            .with_audio_output(OUT, settings.channels))
    }
}

impl<S: Sample> MakeNode<S> for Mix {
    fn make(&self, _: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            inputs: start.place(IN)?,
            output: start.place(OUT)?,
        })
    }
}

/// A [`Mix`] in a graph.
#[derive(Debug)]
struct Running {
    inputs: Place<AudioInputs>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut inputs = stretch.sounding(self.inputs);
        // The first one is copied and not added to zero, so a single one stays bit for bit.
        if let Some((_, first)) = inputs.next() {
            let mut output = stretch.output(self.output);
            for (output, input) in output.channels_mut().zip(first.channels()) {
                output.copy_from_slice(input);
            }
            for (_, input) in inputs {
                for (output, input) in output.channels_mut().zip(input.channels()) {
                    for (output, input) in output.iter_mut().zip(input) {
                        *output += *input;
                    }
                }
            }
            hold(&mut output);
        }
    }

    fn end_step(&mut self) -> Activity {
        // It remembers nothing.
        Activity::Resting
    }
}

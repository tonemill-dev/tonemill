//! A node through which sound enters the graph.

use crate::node::{AudioOutput, Channels, NodeDescription, NodeError, NodeType, Session};
use crate::parameter::{Description, Descriptions, Key, Values};

/// The name of the type.
pub const NAME: &str = "source";
/// The sound that the application brings.
pub const OUT: Key<AudioOutput> = Key::new("out");
/// The setting for its layout, which is that of the project unless a graph says otherwise.
pub const LAYOUT: Key<Channels> = Key::new("layout");

/// Sound from the application, such as from a microphone or a file.
///
/// The audio side asks for it with each call: see [`AudioIo`](crate::audio::AudioIo). It comes one
/// control step late, so that a call can have any length.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Source;

impl NodeType for Source {
    type Settings = Channels;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let layout = Description::choice(LAYOUT, "Layout", Channels::Project)?;
        Ok(Descriptions::settings([layout])?)
    }

    fn read(&self, settings: &Values) -> Result<Channels, NodeError> {
        Ok(settings.get(LAYOUT)?)
    }

    fn describe(
        &self,
        channels: &Channels,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(OUT, *channels)
            .with_latency(session.step().samples()))
    }
}

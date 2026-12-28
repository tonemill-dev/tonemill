//! A node through which sound leaves the graph.

use crate::node::{AudioInput, Channels, NodeDescription, NodeError, NodeType, Session};
use crate::parameter::{Description, Descriptions, Key, Values};

/// The name of the type.
pub const NAME: &str = "sink";
/// The sound that the application gets.
pub const IN: Key<AudioInput> = Key::new("in");
/// The setting for its layout, which is that of the project unless a graph says otherwise.
pub const LAYOUT: Key<Channels> = Key::new("layout");

/// Sound for the application, such as for the speakers or a file.
///
/// The audio side hands it over in each call: see [`AudioIo`](crate::audio::AudioIo).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sink;

impl NodeType for Sink {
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

    fn describe(&self, channels: &Channels, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new().with_audio_input(IN, *channels))
    }
}

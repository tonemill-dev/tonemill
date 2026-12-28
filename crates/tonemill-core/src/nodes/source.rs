//! A node through which sound enters the graph.

use crate::node::{AudioOutput, Channels, NodeDescription, NodeError, NodeType, Session};
use crate::parameter::{Description, Descriptions, Key, Values};
use crate::{Layout, Layouts};

/// The name of the type.
pub const NAME: &str = "source";
/// The sound that the application brings.
pub const OUT: Key<AudioOutput> = Key::new("out");
/// The setting for its layout.
pub const LAYOUT: Key<Layout> = Key::new("layout");

/// Sound from the application, such as from a microphone or a file.
///
/// The audio side asks for it with each call: see [`AudioIo`](crate::audio::AudioIo). It comes one
/// control step late, so that a call can have any length.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Source;

impl NodeType for Source {
    type Settings = Layout;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let layout = Description::layout(LAYOUT, "Layout", Layout::stereo());
        Ok(Descriptions::settings([layout])?)
    }

    fn read(&self, settings: &Values) -> Result<Layout, NodeError> {
        Ok(settings.get(LAYOUT)?)
    }

    fn describe(&self, layout: &Layout, session: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(OUT, Channels::Fixed(layout.clone()))
            .with_layouts(Layouts::only([layout.clone()]))
            .with_latency(session.step().samples()))
    }
}

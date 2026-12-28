//! A node through which sound leaves the graph.

use crate::node::{AudioInput, Channels, NodeDescription, NodeError, NodeType, Session};
use crate::parameter::{Description, Descriptions, Key, Values};
use crate::{Layout, Layouts};

/// The name of the type.
pub const NAME: &str = "sink";
/// The sound that the application gets.
pub const IN: Key<AudioInput> = Key::new("in");
/// The setting for its layout.
pub const LAYOUT: Key<Layout> = Key::new("layout");

/// Sound for the application, such as for the speakers or a file.
///
/// It takes what fits into its layout. The audio side hands it over in each call: see [`AudioIo`](crate::audio::AudioIo).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sink;

impl NodeType for Sink {
    type Settings = Layout;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Leads sound out of the graph, to the speakers or into a file."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let text = "The channels that go out, such as those of stereo or 5.1.";
        let layout = Description::layout(LAYOUT, text, Layout::stereo());
        Ok(Descriptions::settings([layout])?)
    }

    fn read(&self, settings: &Values) -> Result<Layout, NodeError> {
        Ok(settings.get(LAYOUT)?)
    }

    fn describe(&self, layout: &Layout, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to play or to record.", Channels::OfNode)
            .with_layouts(Layouts::only([layout.clone()])))
    }
}

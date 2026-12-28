//! Hides the latency of a node.
//!
//! The core refuses nodes with latency until it can line up paths. Once it does, this file can go:
//! then [`rig`](crate::rig) puts the node itself into its graph.

use tonemill_core::Sample;
use tonemill_core::node::{
    EndLayouts, MakeNode, Node, NodeDescription, NodeError, NodeType, Session, Start,
};
use tonemill_core::parameter::{Descriptions, Values};

/// The type of a node, which says that it has no latency and is otherwise the same.
#[derive(Debug)]
pub(crate) struct Hidden<T>(pub(crate) T);

impl<T: NodeType> NodeType for Hidden<T> {
    type Settings = T::Settings;

    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn text(&self) -> &'static str {
        self.0.text()
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        self.0.settings()
    }

    fn read(&self, settings: &Values) -> Result<T::Settings, NodeError> {
        self.0.read(settings)
    }

    fn check_layouts(
        &self,
        settings: &T::Settings,
        layouts: EndLayouts<'_>,
    ) -> Result<(), NodeError> {
        self.0.check_layouts(settings, layouts)
    }

    fn describe(
        &self,
        settings: &T::Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        Ok(self.0.describe(settings, session)?.with_latency(0))
    }
}

impl<S: Sample, T: MakeNode<S>> MakeNode<S> for Hidden<T> {
    fn make(&self, settings: &T::Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        self.0.make(settings, start)
    }
}

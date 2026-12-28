//! A node that brings sound into another layout.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::{Conversion, Layout, Layouts, Sample};

use crate::common::hold;
pub use crate::common::{IN, OUT};

/// The name of the type.
pub const NAME: &str = "convert";
/// The setting for the layout of the output, which begins at stereo.
pub const LAYOUT: Key<Layout> = Key::new("layout");

/// Brings sound into the layout that is set.
///
/// This is the only way from a larger layout into stereo or mono, with the shares of a
/// [`Conversion`]. Into a larger one it does what every edge does, and fixes the layout of what comes
/// after it, whatever arrives. It has no way between two different layouts that are both larger than
/// stereo: for that, a [`split`](crate::basic::split) and a [`combine`](crate::basic::combine) say
/// what goes where.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Convert;

impl NodeType for Convert {
    type Settings = Layout;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Brings sound into another layout, such as 5.1 into stereo."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let layout = Description::layout(
            LAYOUT,
            "The channels that come out, such as mono, stereo or 5.1.",
            Layout::stereo(),
        );
        Ok(Descriptions::settings([layout])?)
    }

    fn read(&self, settings: &Values) -> Result<Layout, NodeError> {
        Ok(settings.get(LAYOUT)?)
    }

    fn describe(&self, layout: &Layout, _: &Session) -> Result<NodeDescription, NodeError> {
        let (mono, stereo) = (Layout::mono(), Layout::stereo());
        let layouts = if *layout == mono || *layout == stereo {
            Layouts::every()
        } else {
            Layouts::only([mono, stereo, layout.clone()])
        };
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound in the layout that it has.", Channels::OfNode)
            .with_audio_output(
                OUT,
                "The same sound in the chosen layout.",
                Channels::Fixed(layout.clone()),
            )
            .with_layouts(layouts))
    }
}

impl<S: Sample> MakeNode<S> for Convert {
    fn make(&self, layout: &Layout, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let conversion = Conversion::new(start.layout(IN)?, layout);
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            conversion: conversion.expect("it supports only what has a way"),
        })
    }
}

/// A [`Convert`] in a graph.
#[derive(Debug)]
struct Running {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    conversion: Conversion,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        self.conversion.apply(input, &mut output);
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        // It remembers nothing.
        Activity::Resting
    }
}

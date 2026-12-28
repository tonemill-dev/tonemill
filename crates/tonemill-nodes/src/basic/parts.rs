//! The parts of a layout, which [`split`](super::split) and [`combine`](super::combine) share.

use tonemill_core::node::{Channels, NodeError, Place};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::{Layout, Side};

/// The setting for the layout that has the parts. It begins at stereo.
pub const LAYOUT: Key<Layout> = Key::new("layout");
/// The setting that keeps the left and the right channel of each place together, as one part in
/// stereo. It begins switched off.
pub const PAIRS: Key<bool> = Key::new("pairs");

/// The settings of a [`Split`](super::Split) or a [`Combine`](super::Combine).
#[derive(Debug, Clone)]
pub struct Settings {
    pub(super) layout: Layout,
    has_pairs: bool,
}

/// A channel, or two that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Part {
    /// The name of the channel, or of the place that both share.
    pub(super) name: String,
    /// The places of its channels in the layout, the left one first.
    pub(super) channels: Vec<usize>,
}

impl Part {
    /// What an input or an output for it is for, in a sentence for people.
    pub(super) fn text(&self) -> String {
        match self.channels.len() {
            1 => format!("The {} channel alone.", self.name),
            _ => format!("The {} channels, left and right together.", self.name),
        }
    }

    /// The layout in which it goes in or out: mono or stereo.
    pub(super) fn layout(&self) -> Channels {
        Channels::Fixed(match self.channels.len() {
            1 => Layout::mono(),
            _ => Layout::stereo(),
        })
    }
}

/// The input or the output of a part.
#[derive(Debug)]
pub(super) struct Way<T> {
    pub(super) place: Place<T>,
    /// As in the [`Part`].
    pub(super) channels: Vec<usize>,
}

pub(super) fn settings() -> Result<Descriptions, NodeError> {
    Ok(Descriptions::settings([
        Description::layout(
            LAYOUT,
            "The channels to take apart or to put together, such as those of 5.1.",
            Layout::stereo(),
        ),
        Description::switch(
            PAIRS,
            "When on, left and right of the same place stay together in stereo.",
            false,
        ),
    ])?)
}

impl Settings {
    pub(super) fn read(settings: &Values) -> Result<Self, NodeError> {
        Ok(Self {
            layout: settings.get(LAYOUT)?,
            has_pairs: settings.get(PAIRS)?,
        })
    }

    /// The parts in the order of their first channels.
    pub(super) fn parts(&self) -> Vec<Part> {
        let channels = self.layout.channels();
        let find = |place: &str, side| {
            let mut channels = channels.iter();
            channels.position(|one| one.place() == place && one.side() == side)
        };
        let mut parts: Vec<Part> = Vec::new();
        for (index, channel) in channels.iter().enumerate() {
            let place = channel.place();
            let pair = [Side::Left, Side::Right].map(|side| find(place, side));
            let is_paired = self.has_pairs && channel.side() != Side::Middle;
            let part = match pair {
                [Some(left), Some(right)] if is_paired => Part {
                    name: place.to_owned(),
                    channels: vec![left, right],
                },
                _ => Part {
                    name: channel.name(),
                    channels: vec![index],
                },
            };
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        parts
    }
}

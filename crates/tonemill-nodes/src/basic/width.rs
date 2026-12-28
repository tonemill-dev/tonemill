//! A node that makes the space between left and right narrower or wider.

use tonemill_core::Sample;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::Ratio;

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{describe_layout, hold, pair};

/// The name of the type.
pub const NAME: &str = "width";
/// The parameter for the difference between left and right, as a ratio: 0 is mono, 2 is twice the
/// difference. It is neutral at 1, where it begins.
pub const WIDTH: Key<Ratio> = Key::new("width");

/// Changes how much left and right differ, and keeps what they have in common.
///
/// In a larger layout all other channels pass unchanged. In mono nothing changes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Width;

/// The settings of a [`Width`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
}

impl NodeType for Width {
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
        let width = Description::number(WIDTH, "Width", Ratio(0.0)..=Ratio(2.0), Ratio(1.0))?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, settings.channels)
            .with_parameters(Descriptions::parameters([width])?))
    }
}

impl<S: Sample> MakeNode<S> for Width {
    type Node = Running<S>;

    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<Running<S>, NodeError> {
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            width: start.place(WIDTH)?,
            sides: pair(&settings.channels.layout(start.session())),
            widths: vec![S::ZERO; start.session().step().samples()].into(),
        })
    }
}

/// A [`Width`] in a graph.
#[derive(Debug)]
pub struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    width: Place<Ratio>,
    /// The places of left and right, if there are any.
    sides: Option<[usize; 2]>,
    /// One for each sample of a stretch.
    widths: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) -> Activity {
        if stretch.is_silent(self.input) {
            return Activity::Resting;
        }
        let width = stretch.parameter(self.width);
        stretch.write_line(width, &mut self.widths);
        let is_neutral = width.is_still() && width.now == Ratio(1.0);
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for (place, output) in output.channels_mut().enumerate() {
            let own = input.channel(place).unwrap_or_default();
            let other = match self.sides {
                Some([left, right]) if place == left => input.channel(right),
                Some([left, right]) if place == right => input.channel(left),
                _ => None,
            };
            match other {
                Some(other) if !is_neutral => {
                    let half = S::from_f64(0.5);
                    let samples = output.iter_mut().zip(own.iter().zip(other));
                    for ((output, (own, other)), width) in samples.zip(&self.widths) {
                        // At a width of 0 both sides compute exactly the same.
                        *output = *own * (half + half * *width) + *other * (half - half * *width);
                    }
                }
                _ => output.copy_from_slice(own),
            }
        }
        hold(&mut output);
        // It remembers nothing.
        Activity::Resting
    }
}

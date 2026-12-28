//! A node that makes sound louder or quieter.

use tonemill_core::Sample;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::Decibels;

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{describe_layout, hold, scale};

/// The name of the type.
pub const NAME: &str = "gain";
/// The parameter for the gain, from silence to 24 dB. It is neutral at 0 dB, where it begins.
pub const GAIN: Key<Decibels> = Key::new("gain");

/// Makes sound louder or quieter, down to silence.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Gain;

/// The settings of a [`Gain`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
}

impl NodeType for Gain {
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
        let range = Decibels(f64::NEG_INFINITY)..=Decibels(24.0);
        let gain = Description::number(GAIN, "Gain", range, Decibels(0.0))?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, settings.channels)
            .with_parameters(Descriptions::parameters([gain])?))
    }
}

impl<S: Sample> MakeNode<S> for Gain {
    type Node = Running<S>;

    fn make(&self, _: &Settings, start: &Start<'_>) -> Result<Running<S>, NodeError> {
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            gain: start.place(GAIN)?,
            gains: vec![S::ZERO; start.session().step().samples()].into(),
        })
    }
}

/// A [`Gain`] in a graph.
#[derive(Debug)]
pub struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    gain: Place<Decibels>,
    /// One for each sample of a stretch.
    gains: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) -> Activity {
        let gain = stretch.parameter(self.gain);
        let is_silence = gain.is_still() && gain.now == Decibels(f64::NEG_INFINITY);
        if !stretch.is_silent(self.input) && !is_silence {
            stretch.write_line(gain, &mut self.gains);
            let input = stretch.input(self.input);
            let mut output = stretch.output(self.output);
            for (output, input) in output.channels_mut().zip(input.channels()) {
                scale(output, input, &self.gains);
            }
            hold(&mut output);
        }
        // It remembers nothing, so without further sound it stays silent.
        Activity::Resting
    }
}

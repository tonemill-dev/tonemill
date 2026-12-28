//! A node that multiplies two sounds.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeLayouts, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Key, Values};
use tonemill_core::{Layout, Sample};

pub use crate::common::{IN, OUT};
use crate::common::{activity, count, hold};
use crate::tools::{Factor, Memory, Oversampler, PhaseResponse, Side};

/// The name of the type.
pub const NAME: &str = "multiply";
/// The sound by which the first one is multiplied. Sound at full scale is a factor of 1. In mono it
/// multiplies all channels, and otherwise it needs the layout of the first one.
pub const BY: Key<AudioInput> = Key::new("by");
/// A product has no frequency above the sum of the two highest, so this is enough.
const FACTOR: Factor = Factor::X2;

/// Multiplies one sound by another, for modulation that is too fast for CV.
///
/// What it makes above Nyquist does not fold back. For this it has the latency of the oversampler,
/// and takes highs away above 0.907 of Nyquist.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Multiply;

impl NodeType for Multiply {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), session: &Session) -> Result<NodeDescription, NodeError> {
        let latency =
            Oversampler::<f32>::new(FACTOR, session.profile().fidelity(), PhaseResponse::Linear)
                .latency();
        Ok(NodeDescription::new()
            .with_audio_input(IN, Channels::OfNode)
            .with_audio_input(BY, Channels::Own)
            .with_audio_output(OUT, Channels::OfNode)
            .with_latency(latency))
    }

    fn check_layouts(&self, (): &(), layouts: &NodeLayouts) -> Result<(), NodeError> {
        let by = layouts.input(BY);
        if by.is_none_or(|by| *by == Layout::mono() || *by == layouts.node) {
            return Ok(());
        }
        let reason = "the second sound has to be mono, or in the layout of the first";
        Err(NodeError::Other(reason.into()))
    }
}

impl<S: Sample> MakeNode<S> for Multiply {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let fidelity = session.profile().fidelity();
        let by = Raised {
            side: Side::new(FACTOR, fidelity, PhaseResponse::Linear),
            sound: vec![S::ZERO; session.step().samples() * FACTOR.get()].into(),
        };
        let by_channels = start
            .layouts()
            .input(BY)
            .map_or(1, |by| by.channels().len());
        Ok(Running {
            input: start.place(IN)?,
            by_input: start.place(BY)?,
            output: start.place(OUT)?,
            channels: vec![Oversampler::new(FACTOR, fidelity, PhaseResponse::Linear); count(start)]
                .into(),
            by: vec![by; by_channels].into(),
            is_silent: true,
        })
    }
}

/// A [`Multiply`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    by_input: Place<AudioInput>,
    output: Place<AudioOutput>,
    channels: Box<[Oversampler<S>]>,
    by: Box<[Raised<S>]>,
    is_silent: bool,
}

/// One channel of the second sound.
#[derive(Debug, Clone)]
struct Raised<S> {
    side: Side<S>,
    /// Its raised sound, for a stretch.
    sound: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let is_unheard = stretch.is_silent(self.input) && stretch.is_silent(self.by_input);
        if self.is_silent && is_unheard {
            return;
        }
        self.is_silent = false;
        let raised = stretch.frames() * FACTOR.get();
        for (by, sound) in self
            .by
            .iter_mut()
            .zip(stretch.input(self.by_input).channels())
        {
            by.side.process(sound, &mut by.sound[..raised]);
        }
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        let outputs = output.channels_mut().zip(input.channels());
        for (place, ((output, input), channel)) in outputs.zip(&mut self.channels).enumerate() {
            output.copy_from_slice(input);
            let by = &self.by[place.min(self.by.len() - 1)].sound;
            channel.process(output, |first, raised| {
                for (sample, by) in raised.iter_mut().zip(&by[first..]) {
                    *sample *= *by;
                }
            });
        }
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        if !self.is_silent {
            self.is_silent = self.channels.end_step();
            for by in &mut self.by {
                self.is_silent &= by.side.end_step();
            }
        }
        activity(self.is_silent)
    }
}

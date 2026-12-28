//! A node that multiplies two sounds.

use tonemill_core::Sample;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{count, describe_layout, ends_step, hold};
use crate::tools::{Factor, Memory, Oversampler, PhaseResponse, Side};

/// The name of the type.
pub const NAME: &str = "multiply";
/// The sound by which the first one is multiplied. Sound at full scale is a factor of 1.
pub const BY: Key<AudioInput> = Key::new("by");
/// The setting for the layout of that sound, which begins as [`ByLayout::Same`].
pub const BY_LAYOUT: Key<ByLayout> = Key::new("layout of by");

/// A product has no frequency above the sum of the two highest, so this is enough.
const FACTOR: Factor = Factor::X2;

/// How many channels the sound has by which another one is multiplied.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ByLayout {
    /// As many as the other one. Each channel is multiplied by its own.
    #[default]
    Same,
    /// A single one, which multiplies all channels.
    Mono,
}

impl Choice for ByLayout {
    const ALL: &'static [Self] = &[Self::Same, Self::Mono];

    fn name(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Mono => "mono",
        }
    }
}

/// Multiplies one sound by another, for modulation that is too fast for CV.
///
/// What it makes above Nyquist does not fold back. For this it has the latency of the oversampler,
/// and takes highs away above 0.907 of Nyquist.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Multiply;

/// The settings of a [`Multiply`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
    by: Channels,
}

impl NodeType for Multiply {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let by = Description::choice(BY_LAYOUT, "Layout of the second sound", ByLayout::default())?;
        Ok(Descriptions::settings([describe_layout()?, by])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let channels = settings.get(LAYOUT)?;
        let by = match settings.get(BY_LAYOUT)? {
            ByLayout::Same => channels,
            ByLayout::Mono => Channels::Mono,
        };
        Ok(Settings { channels, by })
    }

    fn describe(
        &self,
        settings: &Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        let latency =
            Oversampler::<f32>::new(FACTOR, session.profile().fidelity(), PhaseResponse::Linear)
                .latency();
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_input(BY, settings.by)
            .with_audio_output(OUT, settings.channels)
            .with_latency(latency))
    }
}

impl<S: Sample> MakeNode<S> for Multiply {
    type Node = Running<S>;

    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<Running<S>, NodeError> {
        let session = start.session();
        let fidelity = session.profile().fidelity();
        let by = Raised {
            side: Side::new(FACTOR, fidelity, PhaseResponse::Linear),
            sound: vec![S::ZERO; session.step().samples() * FACTOR.get()].into(),
        };
        let channels = count(settings.channels, session);
        Ok(Running {
            input: start.place(IN)?,
            by_input: start.place(BY)?,
            output: start.place(OUT)?,
            channels: vec![Oversampler::new(FACTOR, fidelity, PhaseResponse::Linear); channels]
                .into(),
            by: vec![by; count(settings.by, session)].into(),
            is_silent: true,
        })
    }
}

/// A [`Multiply`] in a graph.
#[derive(Debug)]
pub struct Running<S> {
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
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) -> Activity {
        let is_unheard = stretch.is_silent(self.input) && stretch.is_silent(self.by_input);
        if self.is_silent && is_unheard {
            return Activity::Resting;
        }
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
        if ends_step(stretch) {
            self.is_silent = self.channels.end_step();
            for by in &mut self.by {
                self.is_silent &= by.side.end_step();
            }
        }
        if self.is_silent {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}

//! A node that moves sound between left and right.

use std::f64::consts::FRAC_PI_4;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill_core::unit::Plain;
use tonemill_core::{Line, Sample, math};

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{Latest, describe_layout, hold, pair, scale};

/// The name of the type.
pub const NAME: &str = "pan";
/// The setting for how loud mono sound is on its way from side to side. It only matters where the
/// [`LAYOUT`] is mono: stereo sound gets a balance.
pub const LAW: Key<Law> = Key::new("law");
/// The parameter for the place, from -1 at the left to 1 at the right. It begins in the centre, where
/// it is neutral with the usual law.
pub const PAN: Key<Plain> = Key::new("pan");

/// How loud mono sound is in the centre, against its level at a side.
///
/// All but the last keep the power of the sound, or come close to that. They suit speakers in a
/// room. The last one keeps the sum of both sides, which suits a mix that is also played in mono.
///
/// The names are those of common workstations. One called `0 dB` changes no level there, neither in
/// the centre nor at a side, and none of these does that.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Law {
    /// Unchanged in the centre, and 3 dB louder at a side.
    #[default]
    Minus3Compensated,
    /// 3 dB quieter in the centre, and unchanged at a side.
    Minus3,
    /// 4.5 dB quieter in the centre, and unchanged at a side.
    Minus4_5,
    /// 6 dB quieter in the centre, and unchanged at a side.
    Minus6,
}

impl Choice for Law {
    const ALL: &'static [Self] = &[
        Self::Minus3Compensated,
        Self::Minus3,
        Self::Minus4_5,
        Self::Minus6,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Minus3Compensated => "-3 dB compensated",
            Self::Minus3 => "-3 dB",
            Self::Minus4_5 => "-4.5 dB",
            Self::Minus6 => "-6 dB",
        }
    }
}

impl Law {
    /// The gain of one side. `near` goes from 0, where the sound is at the other one, to 2, where it
    /// is at this one.
    fn gain(self, near: f64) -> f64 {
        let sine = math::sin(near * FRAC_PI_4);
        match self {
            Self::Minus3Compensated => sine / math::sin(FRAC_PI_4),
            Self::Minus3 => sine,
            Self::Minus4_5 => sine * sine.sqrt(),
            Self::Minus6 => sine * sine,
        }
    }

    /// The gains of left and right for mono sound, or for stereo sound, where nothing gets louder.
    fn gains(self, Plain(pan): Plain, is_mono: bool) -> [f64; 2] {
        let gains = [self.gain(1.0 - pan), self.gain(1.0 + pan)];
        let loudest = if is_mono {
            1.0
        } else {
            math::max(gains[0], gains[1])
        };
        gains.map(|gain| gain / loudest)
    }
}

/// Moves sound between left and right.
///
/// Mono sound becomes stereo, along a [`Law`]. Stereo sound gets a balance: the side that it moves
/// to stays unchanged, and the other one gets quieter, so that sound which is the same on both sides
/// is heard from the same place as mono sound would be. So mono sound that comes in a stereo layout
/// is 3 dB quieter at a side than it is through a pan whose [`LAYOUT`] is mono, and in the centre
/// all laws are the same. A track with mono sound needs that setting. In a larger layout this happens to left and
/// right, and all other channels pass unchanged. A project in mono has no sides, and nothing
/// changes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pan;

/// The settings of a [`Pan`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
    law: Law,
}

impl NodeType for Pan {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let law = Description::choice(LAW, "Pan law", Law::default())?;
        Ok(Descriptions::settings([describe_layout()?, law])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            channels: settings.get(LAYOUT)?,
            law: settings.get(LAW)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let pan = Description::number(PAN, "Pan", Plain(-1.0)..=Plain(1.0), Plain(0.0))?;
        let output = match settings.channels {
            Channels::Mono => Channels::Stereo,
            other => other,
        };
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, output)
            .with_parameters(Descriptions::parameters([pan])?))
    }
}

impl<S: Sample> MakeNode<S> for Pan {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let is_mono = settings.channels == Channels::Mono;
        let sides = if is_mono {
            Some([0, 1])
        } else {
            pair(&settings.channels.layout(session))
        };
        let gains = vec![S::ZERO; session.step().samples()].into_boxed_slice();
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            pan: start.place(PAN)?,
            is_mono,
            sides,
            law: settings.law,
            latest: Latest::new(Plain(0.0), |pan| settings.law.gains(pan, is_mono)),
            gains: [gains.clone(), gains],
        })
    }
}

/// A [`Pan`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    pan: Place<Plain>,
    is_mono: bool,
    /// The places of left and right in the output, if it has them.
    sides: Option<[usize; 2]>,
    law: Law,
    latest: Latest<Plain, [f64; 2]>,
    /// Those of the left and of the right side, for each sample of a stretch.
    gains: [Box<[S]>; 2],
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if stretch.is_silent(self.input) {
            return;
        }
        let (law, is_mono) = (self.law, self.is_mono);
        let pan = stretch.parameter(self.pan);
        let gains = pan.map(|pan| self.latest.get(pan, |pan| law.gains(pan, is_mono)));
        let input = stretch.input(self.input);
        for ((gains, before), now) in self.gains.iter_mut().zip(gains.before).zip(gains.now) {
            let line = Line::new(
                S::from_f64(before),
                S::from_f64(now),
                stretch.session().step(),
            );
            line.write(stretch.offset(), &mut gains[..input.frames()]);
        }
        let mut output = stretch.output(self.output);
        for (place, output) in output.channels_mut().enumerate() {
            let input = input.channel(if self.is_mono { 0 } else { place });
            let input = input.unwrap_or_default();
            let side = self
                .sides
                .and_then(|sides| sides.iter().position(|side| *side == place));
            match side {
                Some(side) => scale(output, input, &self.gains[side]),
                None => output.copy_from_slice(input),
            }
        }
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        // It remembers nothing.
        Activity::Resting
    }
}

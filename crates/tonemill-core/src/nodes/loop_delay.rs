//! Nodes through which sound or CV leads back into itself.
//!
//! Every loop in a graph needs one of them. A loop lasts as long as all its loop delays together, whatever
//! nodes are in it: the core takes the [latency](NodeDescription::with_latency) of these off what the
//! loop delays hold. So an echo comes at its time with any effect in its loop, in every
//! [profile](crate::profile::Profile), unless the loop delays are too short for that. The application
//! then [learns](crate::condition::Condition::LoopLengthened) by how much the loop is longer, which node
//! has the most latency, and the shortest time that it can offer.
//!
//! An echo leads from a mix through a loop delay back into the mix:
//!
//! ```
//! use tonemill_core::edit::{Change, Edit};
//! use tonemill_core::graph::{Edge, EdgeId, NodeId, NodeSpec};
//! use tonemill_core::node::{AudioInputs, AudioOutput};
//! use tonemill_core::nodes::loop_delay;
//! use tonemill_core::parameter::Key;
//! use tonemill_core::unit::Ratio;
//!
//! /// Repeats what a mix gives every 12,000 samples, each time at half the level.
//! fn echo(
//!     (mix, sound, inputs): (NodeId, Key<AudioOutput>, Key<AudioInputs>),
//!     (id, ways): (NodeId, [EdgeId; 2]),
//! ) -> Edit {
//!     let node = NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, 12_000);
//!     let into = Edge::new((mix, sound), (id, loop_delay::IN));
//!     // The first input is for what is repeated.
//!     let back = Edge::new((id, loop_delay::OUT), (mix, inputs.at(1))).with_gain(Ratio(0.5));
//!     Edit::new([
//!         Change::AddNode { id, node, group: None },
//!         Change::AddEdge { id: ways[0], edge: into, group: None },
//!         Change::AddEdge { id: ways[1], edge: back, group: None },
//!     ])
//! }
//! ```
//!
//! An edit that changes the length leaves alone what is in a loop delay. Everything comes out at the
//! time that was fixed when it went in, and the new length counts for what goes in from the edit on.

use crate::node::{
    AudioInput, AudioOutput, Channels, CvInput, CvOutput, NodeDescription, NodeError, NodeType,
    Session,
};
use crate::parameter::{Description, Descriptions, Key, Values};
use crate::unit::Unit;

/// The name of the type for sound.
pub const NAME: &str = "loop delay";
/// The name of the type for CV.
pub const CV_NAME: &str = "cv loop delay";
/// The sound that comes out later.
pub const IN: Key<AudioInput> = Key::new("in");
/// The sound that went in before.
pub const OUT: Key<AudioOutput> = Key::new("out");
/// The CV that comes out later.
pub const CV_IN: Key<CvInput<f64>> = Key::new("cv");
/// The CV that went in before.
pub const CV_OUT: Key<CvOutput<f64>> = Key::new("cv out");
/// The setting for how many samples later something comes out.
pub const LENGTH: Key<u32> = Key::new("length");
/// The setting for what the CV counts.
pub const UNIT: Key<Unit> = Key::new("unit");

/// Whether a node of the type with this name is a loop delay.
pub(crate) fn is_one(name: &str) -> bool {
    [NAME, CV_NAME].contains(&name)
}

/// The most samples, hours at any usual rate.
const LONGEST: u32 = i32::MAX as u32;

fn length() -> Result<Description, NodeError> {
    let text = "After how many samples what goes in comes out.";
    Ok(Description::whole(LENGTH, text, 1..=LONGEST, 1024)?)
}

/// Leads sound back into itself, so many samples later, from one on.
///
/// While a loop holds sound for less than a control step, its nodes are computed in stretches as short
/// as that, which costs more time. The application [learns](crate::condition::Condition::LoopInStretches) of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LoopDelay;

impl NodeType for LoopDelay {
    type Settings = u32;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Gives sound again a while later, so that it can lead back to where it came from."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([length()?])?)
    }

    fn read(&self, settings: &Values) -> Result<u32, NodeError> {
        Ok(settings.get(LENGTH)?)
    }

    fn describe(&self, _: &u32, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to hear again later.", Channels::OfNode)
            .with_audio_output(OUT, "The sound from before.", Channels::OfNode))
    }
}

/// Leads CV back into itself, so many samples later, from one control step on.
///
/// It gives 0 until something has come through.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CvLoopDelay;

impl NodeType for CvLoopDelay {
    type Settings = (u32, Unit);

    fn name(&self) -> &'static str {
        CV_NAME
    }

    fn text(&self) -> &'static str {
        "Gives CV again a while later, so that it can lead back to where it came from."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let unit = Description::choice(UNIT, "What the CV counts.", Unit::Plain)?;
        Ok(Descriptions::settings([length()?, unit])?)
    }

    fn read(&self, settings: &Values) -> Result<(u32, Unit), NodeError> {
        Ok((settings.get(LENGTH)?, settings.get(UNIT)?))
    }

    fn describe(
        &self,
        &(length, unit): &(u32, Unit),
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        let step = session.step().get();
        if length < step {
            let reason =
                format!("CV has one value for each control step, which has {step} samples");
            return Err(NodeError::refused(LENGTH, reason));
        }
        Ok(NodeDescription::new()
            .with_cv_input_in(unit, CV_IN, "The CV to hear again later.")
            .with_cv_output_in(unit, CV_OUT, "The CV from before."))
    }
}

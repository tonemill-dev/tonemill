//! Nodes that make CV or change it, to move the parameters of others.
//!
//! An edge leads from the output of one of them to a parameter of another node. It replaces the value
//! of the parameter, or moves around it by as much as the gain of the edge says:
//!
//! ```
//! use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
//! use tonemill_core::unit::{Plain, Rate};
//! use tonemill_nodes::basic::pan;
//! use tonemill_nodes::control::slow_oscillator;
//!
//! let (slow, place) = (NodeId::new(1), NodeId::new(2));
//! let mut graph = Graph::default();
//! graph.nodes.insert(place, NodeSpec::new(pan::NAME));
//! let swings = NodeSpec::new(slow_oscillator::NAME);
//! let swings = swings.with_value(slow_oscillator::RATE, Rate::Hertz(0.1));
//! graph.nodes.insert(slow, swings);
//!
//! // Half of the way to each side.
//! let to = Target::parameter(place, pan::PAN, CvAction::Moves);
//! let edge = Edge::new((slow, slow_oscillator::OUT), to).with_gain(Plain(0.5));
//! graph.edges.insert(EdgeId::new(3), edge);
//! ```

pub mod audio_to_cv;
pub mod constant;
pub mod convert;
pub mod cv_to_audio;
pub mod envelope;
pub mod follower;
pub mod mix;
pub mod slow_oscillator;
mod units;

pub use audio_to_cv::AudioToCv;
pub use constant::Constant;
pub use convert::ConvertCv;
pub use cv_to_audio::CvToAudio;
pub use envelope::Envelope;
pub use follower::Follower;
pub use mix::MixCv;
pub use slow_oscillator::SlowOscillator;

use tonemill_core::node::CvOutput;
use tonemill_core::parameter::Key;
use tonemill_core::unit::Plain;

/// The output of a node that gives plain numbers, which move a parameter by a depth.
pub const OUT: Key<CvOutput<Plain>> = Key::new("out");

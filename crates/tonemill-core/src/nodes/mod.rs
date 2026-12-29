//! The nodes that only the core can offer: where sound enters and leaves the graph, and where it leads
//! back into itself.

pub mod loop_delay;
pub mod sink;
pub mod source;

pub use loop_delay::{CvLoopDelay, LoopDelay};
pub use sink::Sink;
pub use source::Source;

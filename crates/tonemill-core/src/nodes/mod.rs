//! The nodes that only the core can offer: where sound enters and leaves the graph.

pub mod sink;
pub mod source;

pub use sink::Sink;
pub use source::Source;

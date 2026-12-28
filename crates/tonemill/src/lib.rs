#![doc = include_str!("../README.md")]

pub use tonemill_core::*;

/// The node types: source and sink, and with the feature `nodes` also effects and instruments.
pub mod nodes {
    pub use tonemill_core::nodes::*;
    #[cfg(feature = "nodes")]
    pub use tonemill_nodes::*;
}

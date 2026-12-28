//! What the nodes promise, measured through a graph.

mod basic;
mod chance;
mod compressor;
mod delay;
mod drums;
mod equalizer;
mod every_instrument;
mod every_node;
mod limiter;
mod measure;
mod names;
mod piano;
#[cfg(feature = "presets")]
mod presets;
mod resonators;
mod reverb;
mod rig;
mod saturation;
mod struck;
#[path = "../tools/support.rs"]
#[expect(dead_code, reason = "tools need more of it")]
mod support;
mod synthesizer;

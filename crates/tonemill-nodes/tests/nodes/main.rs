//! What the nodes promise, measured through a graph.

mod basic;
mod chance;
mod compressor;
mod delay;
mod equalizer;
mod every_node;
mod limiter;
mod measure;
mod names;
mod reverb;
mod rig;
mod saturation;
#[path = "../tools/support.rs"]
#[expect(dead_code, reason = "tools need more of it")]
mod support;
mod synthesizer;

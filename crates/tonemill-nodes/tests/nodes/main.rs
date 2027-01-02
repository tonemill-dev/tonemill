//! What the nodes promise, measured through a graph.

// For the part `sanitizer` of the checks, which a compiler of the night builds.
#![cfg_attr(tonemill_sanitizer, feature(sanitize))]

mod additive;
mod basic;
mod chance;
mod compressor;
mod control;
mod delay;
mod drums;
mod equalizer;
mod every_instrument;
mod every_node;
mod going_on;
mod limiter;
mod measure;
mod names;
mod noise;
mod piano;
#[cfg(feature = "presets")]
mod presets;
mod resonators;
mod reverb;
mod rig;
mod saturation;
mod stream;
mod struck;
#[path = "../tools/support.rs"]
mod support;
mod surf;
mod synthesizer;
mod tuned_noise;

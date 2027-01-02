//! What the core promises, tested from outside.

// For the part `sanitizer` of the checks, which a compiler of the night builds.
#![cfg_attr(tonemill_sanitizer, feature(sanitize))]

mod allocations;
mod chance;
mod control;
mod curve;
mod data;
mod difference;
mod edits;
mod errors;
mod graph;
mod latency;
mod layout;
mod live;
mod loops;
mod math;
mod meanwhile;
mod meter;
mod node;
mod note;
mod parameter;
mod preset;
mod profile;
mod random;
mod reference;
mod signal;
mod simple;
mod steps;
mod still;
mod tempo;
mod time;
mod time_and_rate;
mod transport;
mod unit;

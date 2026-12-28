#![doc = include_str!("../README.md")]
//!
//! Time and signals are at the root. Every other subject has a module of its own.

pub mod audio;
pub mod condition;
pub mod control;
pub mod curve;
pub mod data;
pub mod edit;
mod fade;
pub mod graph;
mod layout;
#[cfg_attr(not(test), expect(dead_code, reason = "no graph asks for them yet"))]
mod layouts;
pub mod live;
pub mod math;
mod meter;
pub mod node;
pub mod nodes;
mod note;
pub mod parameter;
pub mod profile;
mod queue;
pub mod registry;
mod sample;
mod schedule;
mod signal;
mod steps;
mod tempo;
mod time;
mod transport;
pub mod unit;

pub use layout::{Channel, Conversion, Direction, Layout, LayoutError, Side};
pub use layouts::Layouts;
pub use meter::{Bars, Beat, Meter, MeterError};
pub use note::{
    Amount, Chord, ChordError, Note, NoteAction, NoteBuffer, NoteChange, NoteEvent, NoteId,
    NoteOrigin, Pitch, PitchClass,
};
pub use sample::Sample;
pub use signal::{Audio, AudioBuffer, AudioMut, Line};
pub use steps::ControlStep;
pub use tempo::{Position, Tempo, TempoLine};
pub use time::{Flicks, SampleRate};
pub use transport::{Transport, TransportBuffer, TransportChange, Transports};

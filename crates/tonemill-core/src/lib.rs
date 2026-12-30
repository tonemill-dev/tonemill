#![doc = include_str!("../README.md")]
//!
//! Time and signals are at the root. Every other subject has a module of its own.

pub mod audio;
pub mod chance;
pub mod condition;
pub mod control;
mod crossing;
pub mod curve;
pub mod data;
mod difference;
pub mod edit;
mod exchange;
mod fade;
pub mod graph;
mod heard;
mod layout;
mod layouts;
pub mod live;
pub mod math;
mod meter;
pub mod node;
pub mod nodes;
mod note;
pub mod parameter;
mod parts;
mod past;
pub mod preset;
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

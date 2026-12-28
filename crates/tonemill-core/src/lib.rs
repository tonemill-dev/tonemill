#![doc = include_str!("../README.md")]
//!
//! Time and signals are at the root. Every other subject has a module of its own.

pub mod curve;
pub mod data;
mod layout;
pub mod live;
pub mod math;
mod meter;
mod note;
pub mod parameter;
mod sample;
mod signal;
mod steps;
mod tempo;
mod time;
mod transport;
pub mod unit;

pub use layout::{Channel, Conversion, Layout, LayoutError};
pub use meter::{Bars, Beat, Meter, MeterError};
pub use note::{
    Amount, Chord, ChordError, Note, NoteAction, NoteBuffer, NoteChange, NoteEvent, NoteId,
    NoteOrigin, Pitch, PitchClass,
};
pub use sample::Sample;
pub use signal::{Audio, AudioBuffer, AudioMut, CvBuffer, Line};
pub use steps::{Blocks, ControlStep, InputDelay, Part, Piece, pieces};
pub use tempo::{Position, Tempo, TempoLine};
pub use time::{Flicks, SampleRate};
pub use transport::{Transport, TransportBuffer, TransportChange, Transports};

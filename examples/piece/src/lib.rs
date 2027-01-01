#![doc = include_str!("../README.md")]

pub mod graph;
mod music;
mod plan;
mod player;
mod score;
pub mod sounds;
#[cfg(test)]
mod tests;

pub use plan::{Content, Message, Moved, Plan};
pub use player::Player;

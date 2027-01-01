//! What chance decides of this piano, so that no two keys are alike.
//!
//! Each of these belongs to a tone of the soundboard, to a string that rings along, or to a partial of a
//! key. Those of one kind have numbers of their own.

use tonemill_core::chance::Chance;

use super::numbers::Body;

pub(super) const BOARD_PITCH: u64 = 0;
pub(super) const BOARD_LEVEL: u64 = 1;
/// How easily the bridge moves the tone.
pub(super) const BOARD_STRENGTH: u64 = 2;
/// How far it is heard to the side.
pub(super) const BOARD_SIDE: u64 = 3;

/// On which side a string is heard that rings along, and how far.
pub(super) const ALONG_SIDE: u64 = 20;

/// The level and the pitch of the tone of a partial that lasts.
pub(super) const LASTING: u64 = 3;
pub(super) const LASTING_PITCH: u64 = 4;
/// How unequally the strings of a key are struck, and how far they are apart.
pub(super) const UNEQUAL: u64 = 5;
pub(super) const APART: u64 = 6;

/// What chance decides of something with a name, from -1 to 1 and always the same.
///
/// It follows from no seed of the session: one gets to know a piano, and it does not change with the
/// piece.
pub(super) fn by_chance(body: &Body, name: u64, what: u64) -> f64 {
    2.0 * Chance::new(body.seed).of(name).of(what).share() - 1.0
}

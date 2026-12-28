//! Chance that comes out the same each time.
//!
//! A node has no random numbers that run on from one to the next: they would depend on what was
//! computed before. It names what it needs a number for, and the number follows from the seed of the
//! core, the id of the node and that name. So the same seed, graph and messages give the same
//! numbers on every platform, for every block size, however a control step is cut, and in both
//! sample types.
//!
//! ```
//! use tonemill_core::node::Stretch;
//! use tonemill_core::{Note, Sample};
//!
//! /// Where in its cycle a tone starts, and how far to the right its note sits, both from 0 to 1.
//! fn begin<S: Sample>(stretch: &Stretch<'_, S>, note: &Note) -> (f64, f64) {
//!     let chance = stretch.chance().of_note(note);
//!     (chance.of(0).share(), chance.of(1).share())
//! }
//!
//! /// Noise from -1 to 1, another one in each channel.
//! fn hiss<S: Sample>(stretch: &Stretch<'_, S>, channel: u64, sound: &mut [S]) {
//!     let chance = stretch.chance().of(channel);
//!     for (sound, sample) in sound.iter_mut().zip(stretch.sample()..) {
//!         *sound = S::from_f64(2.0 * chance.of(sample).share() - 1.0);
//!     }
//! }
//! ```

use crate::Note;

/// Chance for one thing, from which come its number and the chances of all that belongs to it.
///
/// A node gets [its own](crate::node::Stretch::chance), and gives a name to each thing for which it
/// needs a number. Names can be next to each other, such as 0, 1 and 2, or samples: what comes of
/// them has nothing in common. The same names in another order are another thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chance(u64);

impl Chance {
    /// The chance that begins with a seed, for what runs without a graph. A node has one already.
    #[must_use]
    #[inline]
    pub const fn new(seed: u64) -> Self {
        Self(scatter(seed))
    }

    /// The chance of something that belongs to this one, by its name, such as a channel, a sample or
    /// what the number is for. For a note there is [`of_note`](Self::of_note).
    ///
    /// A sample as a name is that of the clock. So noise from it is another one when an edit changes the
    /// latency before the node, while the chance of a note stays the same.
    #[must_use]
    #[inline]
    pub const fn of(self, name: u64) -> Self {
        /// Odd, and without a pattern in its bits.
        const STRIDE: u64 = 0x9E37_79B9_7F4A_7C15;

        // The names from 0 on give the series of the generator `SplitMix64`.
        let place = name.wrapping_add(1).wrapping_mul(STRIDE);
        Self(scatter(self.0.wrapping_add(place)))
    }

    /// The chance of a note.
    ///
    /// It follows from the id of the note, from its [origin](crate::NoteOrigin) and from the sample
    /// at which it starts in the music. Where latency lets the node hear the music later, that is the
    /// sample at which it would start without any. The id alone would not do: the same one from two
    /// inputs names two notes, and a key can use its own again and again.
    #[must_use]
    pub fn of_note(self, note: &Note) -> Self {
        note.names().into_iter().fold(self, Self::of)
    }

    /// Its number: 64 bits, each of which is as likely to be 0 as 1.
    #[must_use]
    #[inline]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Its number as a share, from 0 up to, but not including, 1.
    ///
    /// It is one of 2^24 values, each as likely as any other. Both sample types hold them exactly, so
    /// it is below 1 in `f32` as well. It comes from the upper [`bits`](Self::bits), so a node takes
    /// one or the other of the same chance.
    #[must_use]
    #[inline]
    pub fn share(self) -> f64 {
        let [a, b, c, ..] = self.0.to_be_bytes();
        f64::from(u32::from_be_bytes([0, a, b, c])) / 16_777_216.0
    }
}

/// Spreads any change of a number over all of its bits, as `SplitMix64` does. Each result comes from
/// one number only.
///
/// The ids that follow from names rest on this and on [`Chance::of`], and graphs keep their ids. So
/// neither may ever change: something better would need a name of its own.
#[inline]
const fn scatter(number: u64) -> u64 {
    let number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    number ^ (number >> 31)
}

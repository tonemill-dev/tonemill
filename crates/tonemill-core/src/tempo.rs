//! Tempo, and distances in quarter notes.

use std::num::NonZeroU32;

use crate::Flicks;

/// The speed of the music, in thousandths of a quarter note per minute.
///
/// It counts quarter notes in every meter, as MIDI files do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tempo(NonZeroU32);

impl Tempo {
    /// A tempo in whole quarter notes per minute. `None` if it is 0 or above 4,294,967.
    #[must_use]
    pub const fn from_bpm(bpm: u32) -> Option<Self> {
        match bpm.checked_mul(1000) {
            Some(milli_bpm) => Self::from_milli_bpm(milli_bpm),
            None => None,
        }
    }

    /// A tempo in thousandths of a quarter note per minute. `None` if it is 0.
    #[must_use]
    pub const fn from_milli_bpm(milli_bpm: u32) -> Option<Self> {
        match NonZeroU32::new(milli_bpm) {
            Some(milli_bpm) => Some(Self(milli_bpm)),
            None => None,
        }
    }

    /// The tempo in thousandths of a quarter note per minute.
    #[must_use]
    pub const fn milli_bpm(self) -> u32 {
        self.0.get()
    }
}

/// A distance from the start of the music, measured in quarter notes, whatever the tempo.
///
/// It is kept in steps so small that every tempo moves by a whole number of them in each flick.
/// No rounding builds up, however long the music plays.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position(u128);

impl Position {
    /// Steps in a quarter note: flicks in a minute, times the thousandths in which tempo is given.
    pub(crate) const QUARTER: u128 = 60 * 1000 * Flicks::PER_SECOND as u128;

    /// The first distance out of range. The longest time at the fastest tempo stays below it.
    const END: u128 = 1 << 96;

    /// Whole quarter notes.
    #[must_use]
    pub fn from_quarter_notes(quarters: u32) -> Self {
        Self(u128::from(quarters) * Self::QUARTER)
    }

    /// Where the music is at a moment, if it has kept this tempo since the start.
    #[must_use]
    pub fn at(time: Flicks, tempo: Tempo) -> Self {
        Self(u128::from(time.get()) * u128::from(tempo.milli_bpm()))
    }

    /// The first moment at which the music has come this far, if it keeps this tempo from the
    /// start. `None` if that is too far away.
    #[must_use]
    pub fn time(self, tempo: Tempo) -> Option<Flicks> {
        u64::try_from(self.0.div_ceil(tempo.milli_bpm().into()))
            .ok()
            .map(Flicks::new)
    }

    pub(crate) fn from_steps(steps: u128) -> Option<Self> {
        (steps < Self::END).then_some(Self(steps))
    }

    pub(crate) const fn steps(self) -> u128 {
        self.0
    }
}

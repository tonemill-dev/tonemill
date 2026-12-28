//! Time on the clock, and its samples.

use std::ops::{Add, Sub};

/// A moment since the start of the session, or a duration, in flicks: 705,600,000ths of a second.
///
/// The sample rates 44.1, 48, 88.2, 96, 176.4 and 192 kHz all divide a second into a whole number
/// of flicks, so their samples have exact times.
///
/// The range is more than 800 years. Sums that leave it stop at its ends, 0 and [`MAX`](Self::MAX).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Flicks(u64);

impl Flicks {
    /// Flicks in one second.
    pub const PER_SECOND: u64 = 705_600_000;

    /// The start of the clock, or no time at all.
    pub const ZERO: Self = Self(0);

    /// The last moment that the clock can count.
    pub const MAX: Self = Self(u64::MAX);

    /// A number of flicks.
    #[must_use]
    pub const fn new(flicks: u64) -> Self {
        Self(flicks)
    }

    /// Whole seconds.
    #[must_use]
    pub const fn from_seconds(seconds: u64) -> Self {
        Self(seconds.saturating_mul(Self::PER_SECOND))
    }

    /// The number of flicks.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The flick in which a sample begins, counted from 0. For a sample beyond the range, it is
    /// [`MAX`](Self::MAX).
    #[must_use]
    pub fn from_sample(sample: u64, rate: SampleRate) -> Self {
        let flicks = u128::from(sample) * u128::from(Self::PER_SECOND) / u128::from(rate.hz());
        u64::try_from(flicks).map_or(Self::MAX, Self)
    }

    /// The sample at which something happens that has this time: the first one that does not begin
    /// before it.
    ///
    /// This and [`from_sample`](Self::from_sample) round in opposite directions, so a sample leads
    /// to its time and back at every rate. A sample begins at this moment or later exactly if it is
    /// this one or a later one.
    #[must_use]
    pub fn sample(self, rate: SampleRate) -> u64 {
        // The whole seconds and the rest apart, so that the products stay within 64 bits: the rate
        // is at most one sample for each flick.
        let (seconds, rest) = (self.0 / Self::PER_SECOND, self.0 % Self::PER_SECOND);
        let rate = u64::from(rate.hz());
        seconds * rate + (rest * rate).div_ceil(Self::PER_SECOND)
    }
}

impl Add for Flicks {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl Sub for Flicks {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

/// Samples in one second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleRate(u32);

impl SampleRate {
    /// The highest rate, with one sample in each flick.
    #[expect(clippy::cast_possible_truncation, reason = "it is below 2^32")]
    pub const MAX: Self = Self(Flicks::PER_SECOND as u32);

    /// A rate in hertz. `None` if it is 0 or above [`MAX`](Self::MAX).
    #[must_use]
    pub const fn new(hz: u32) -> Option<Self> {
        if hz == 0 || hz > Self::MAX.0 {
            None
        } else {
            Some(Self(hz))
        }
    }

    /// The rate in hertz.
    #[must_use]
    pub const fn hz(self) -> u32 {
        self.0
    }
}

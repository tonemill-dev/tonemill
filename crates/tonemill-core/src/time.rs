//! Time on the clock, and its samples.

/// A moment since the start, or a duration, in flicks: 705,600,000ths of a second.
///
/// The sample rates 44.1, 48, 88.2, 96, 176.4 and 192 kHz all divide a second into a whole number
/// of flicks, so their samples have exact times. The range is more than 800 years.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Flicks(u64);

impl Flicks {
    /// Flicks in one second.
    pub const PER_SECOND: u64 = 705_600_000;

    /// A number of flicks.
    #[must_use]
    pub const fn new(flicks: u64) -> Self {
        Self(flicks)
    }

    /// The number of flicks.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The first flick of a sample, counted from 0. `None` if it is too far away.
    #[must_use]
    pub fn from_sample(sample: u64, rate: SampleRate) -> Option<Self> {
        let flicks = u128::from(sample) * u128::from(Self::PER_SECOND);
        u64::try_from(flicks.div_ceil(rate.hz().into()))
            .ok()
            .map(Self)
    }

    /// The sample that sounds at this moment, counted from 0.
    ///
    /// A moment inside a sample gives that sample, which began a little earlier.
    #[must_use]
    pub fn sample(self, rate: SampleRate) -> u64 {
        // The whole seconds and the rest apart, so that the products stay within 64 bits.
        let (seconds, rest) = (self.0 / Self::PER_SECOND, self.0 % Self::PER_SECOND);
        let rate = u64::from(rate.hz());
        seconds * rate + rest * rate / Self::PER_SECOND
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

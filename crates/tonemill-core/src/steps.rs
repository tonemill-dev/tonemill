//! Control steps.

use crate::SampleRate;

/// The time between two values of a CV signal, a power of two in samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ControlStep(u32);

impl ControlStep {
    /// Values in a second that the step [`for_rate`](Self::for_rate) gives at least.
    const VALUES_PER_SECOND: u32 = 1000;

    /// A step of so many samples. `None` if that is not a power of two, or 2^32 and more.
    #[must_use]
    pub const fn new(samples: usize) -> Option<Self> {
        match samples.checked_ilog2() {
            Some(power) if power < u32::BITS && samples.is_power_of_two() => Some(Self(1 << power)),
            _ => None,
        }
    }

    /// The longest step that still gives 1,000 values a second, such as 32 samples at 48 kHz.
    ///
    /// Below 1,000 Hz it is one sample.
    #[must_use]
    pub const fn for_rate(rate: SampleRate) -> Self {
        match (rate.hz() / Self::VALUES_PER_SECOND).checked_ilog2() {
            Some(power) => Self(1 << power),
            None => Self(1),
        }
    }

    /// The length in samples.
    #[must_use]
    pub const fn samples(self) -> usize {
        self.0 as usize
    }

    pub(crate) const fn get(self) -> u32 {
        self.0
    }
}

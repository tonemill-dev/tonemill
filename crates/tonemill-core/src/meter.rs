//! Bars and beats.

use std::num::NonZeroU8;

use crate::Position;

/// A time signature, such as 4/4, 3/4 or 7/8.
///
/// Any numerator goes with any denominator, including those that are not powers of two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Meter {
    numerator: NonZeroU8,
    denominator: NonZeroU8,
}

impl Meter {
    /// So many beats in a bar, each as long as this fraction of a whole note. `None` if either
    /// is 0.
    #[must_use]
    pub const fn new(numerator: u8, denominator: u8) -> Option<Self> {
        match (NonZeroU8::new(numerator), NonZeroU8::new(denominator)) {
            (Some(numerator), Some(denominator)) => Some(Self {
                numerator,
                denominator,
            }),
            _ => None,
        }
    }

    /// Beats in a bar.
    #[must_use]
    pub const fn numerator(self) -> u8 {
        self.numerator.get()
    }

    /// Beats in a whole note.
    #[must_use]
    pub const fn denominator(self) -> u8 {
        self.denominator.get()
    }
}

/// A beat of a bar. Both are counted from 0.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Beat {
    /// Bars before this one.
    pub bar: u64,
    /// Beats before this one in its bar.
    pub beat: u8,
}

/// Steps in a whole note.
const WHOLE: u128 = 4 * Position::QUARTER;

impl Position {
    /// The start of a beat, if the music has kept this meter since the start. A beat that the
    /// meter does not have counts into the next bars. A start between two of the
    /// smallest steps is rounded up, by far less than a flick, and this never adds up. `None` if it is too far away.
    #[must_use]
    pub fn from_beat(beat: Beat, meter: Meter) -> Option<Self> {
        let beats = u128::from(beat.bar) * u128::from(meter.numerator()) + u128::from(beat.beat);
        Self::from_steps((beats * WHOLE).div_ceil(meter.denominator().into()))
    }

    /// The beat in progress here, if the music has kept this meter since the start.
    #[must_use]
    #[expect(clippy::missing_panics_doc, reason = "no position is large enough")]
    pub fn beat(self, meter: Meter) -> Beat {
        let beats = self.steps() * u128::from(meter.denominator()) / WHOLE;
        let numerator = u128::from(meter.numerator());
        Beat {
            bar: u64::try_from(beats / numerator).expect("positions stay below 2^96"),
            beat: u8::try_from(beats % numerator).expect("a remainder of 8 bits"),
        }
    }
}

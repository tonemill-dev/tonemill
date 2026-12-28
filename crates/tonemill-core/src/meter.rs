//! Meters, bars and beats.

use std::fmt;
use std::num::NonZeroU8;

use crate::Position;
use crate::tempo::div_ceil;

/// A time signature, such as 4/4, 3/4 or 7/8.
///
/// Any numerator goes with any denominator, including those that are not powers of two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Meter {
    numerator: NonZeroU8,
    denominator: NonZeroU8,
}

impl Meter {
    /// So many beats in a bar, each as long as this fraction of a whole note.
    ///
    /// # Errors
    ///
    /// If either is 0.
    pub const fn new(numerator: u8, denominator: u8) -> Result<Self, MeterError> {
        match (NonZeroU8::new(numerator), NonZeroU8::new(denominator)) {
            (Some(numerator), Some(denominator)) => Ok(Self {
                numerator,
                denominator,
            }),
            (None, _) => Err(MeterError::NoBeats),
            (_, None) => Err(MeterError::ZeroDenominator),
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

/// Why two numbers are no [`Meter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MeterError {
    /// The numerator is 0, so a bar has no beats.
    NoBeats,
    /// The denominator is 0, so a beat has no length.
    ZeroDenominator,
}

impl fmt::Display for MeterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoBeats => "the numerator of a meter is 0",
            Self::ZeroDenominator => "the denominator of a meter is 0",
        })
    }
}

impl std::error::Error for MeterError {}

/// A beat of a bar.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Beat {
    /// The number of the bar. It is negative in a count-in before bar 0.
    pub bar: i64,
    /// Beats before this one in its bar.
    pub beat: u8,
}

/// Where the bars are: a meter, and the position and number of one bar line.
///
/// All other bars follow from that one, in both directions. So a meter can change anywhere without
/// moving the bars before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bars {
    /// The meter of every bar.
    pub meter: Meter,
    /// The position of one bar line.
    pub line: Position,
    /// The number of the bar that begins there.
    pub number: i64,
}

/// Bar 0 begins at the start of the music.
impl From<Meter> for Bars {
    fn from(meter: Meter) -> Self {
        Self {
            meter,
            line: Position::ZERO,
            number: 0,
        }
    }
}

/// Steps in a whole note.
const WHOLE: i128 = 4 * Position::QUARTER;

impl Bars {
    /// The start of a beat. One that the meter does not have counts into the next bars. `None` if
    /// it is too far away.
    ///
    /// A start between two of the smallest steps is rounded up, by far less than a flick, and this
    /// never adds up.
    #[must_use]
    pub fn position(self, beat: Beat) -> Option<Position> {
        let bars = i128::from(beat.bar) - i128::from(self.number);
        self.start(bars * i128::from(self.meter.numerator()) + i128::from(beat.beat))
    }

    /// The beat in progress at a position.
    #[must_use]
    pub fn beat(self, position: Position) -> Beat {
        self.name(self.count(position))
    }

    /// The beats that begin at a position or after it, each with its start.
    ///
    /// They end only where positions do, so stop at the one that is far enough.
    ///
    /// ```
    /// use tonemill_core::{Bars, Meter, Position};
    ///
    /// let waltz = Bars::from(Meter::new(3, 4)?);
    /// let beats = waltz.beats_from(Position::from_quarter_notes(2)).take(3);
    /// let names: Vec<_> = beats.map(|(beat, _)| (beat.bar, beat.beat)).collect();
    /// assert_eq!(names, [(0, 2), (1, 0), (1, 1)]);
    /// # Ok::<_, tonemill_core::MeterError>(())
    /// ```
    pub fn beats_from(self, position: Position) -> impl Iterator<Item = (Beat, Position)> {
        let here = self.count(position);
        let begins_here = self.start(here) == Some(position);
        let first = if begins_here { here } else { here + 1 };
        (first..).map_while(move |beats| Some((self.name(beats), self.start(beats)?)))
    }

    /// Beats from the bar line to the one in progress at a position.
    fn count(self, position: Position) -> i128 {
        // At most 2^101 steps, so there are less than 2^61 beats.
        let distance = position.steps() - self.line.steps();
        (distance * i128::from(self.meter.denominator())).div_euclid(WHOLE)
    }

    /// The start of the beat that is so many beats after the bar line.
    fn start(self, beats: i128) -> Option<Position> {
        // At most 2^72 beats of 2^48.4 steps.
        let distance = div_ceil(beats * WHOLE, self.meter.denominator().into());
        Position::from_steps(self.line.steps() + distance)
    }

    /// The name of that beat.
    fn name(self, beats: i128) -> Beat {
        let numerator = i128::from(self.meter.numerator());
        let bars = i64::try_from(beats.div_euclid(numerator)).expect("bars fit into 61 bits");
        Beat {
            bar: self.number.saturating_add(bars),
            beat: u8::try_from(beats.rem_euclid(numerator)).expect("a remainder of 8 bits"),
        }
    }
}

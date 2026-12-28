//! Units of parameters and of CV, and numbers that carry one.
//!
//! [`Unit`] is a value, for programs that find out while they run what a node has. The other types
//! are numbers whose unit the compiler knows, so that hertz cannot be taken for decibels:
//!
//! ```compile_fail,E0308
//! use tonemill_core::unit::{Decibels, Hertz};
//!
//! fn boost(level: Decibels) {}
//! boost(Hertz(800.0));
//! ```
//!
//! ```
//! # use tonemill_core::unit::{Decibels, Hertz};
//! # fn boost(level: Decibels) {}
//! boost(Decibels(-6.0));
//! ```

use std::fmt;

use crate::math;
use crate::parameter::ParameterType;

/// What a number counts.
///
/// The list belongs to the core and can grow. A unit that is not in it is [`Plain`](Unit::Plain).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Unit {
    /// No unit. A signal without one usually goes from -1 to 1.
    #[default]
    Plain,
    /// A frequency.
    Hertz,
    /// A level. Minus infinity is silence.
    Decibels,
    /// A time on the clock.
    Seconds,
    /// A time in the music.
    QuarterNotes,
    /// An interval, a twelfth of an octave.
    Semitones,
    /// A doubling. Minus one is half.
    Octaves,
    /// A phase, 360 to a cycle.
    Degrees,
    /// How many times as much, such as a gain.
    Ratio,
}

impl Unit {
    /// The unit by which a number in this one is moved, unless its parameter says otherwise:
    /// semitones for a frequency, octaves for a time, and for all others the unit itself.
    #[must_use]
    pub const fn moved_by(self) -> Self {
        match self {
            Self::Hertz => Self::Semitones,
            Self::Seconds | Self::QuarterNotes => Self::Octaves,
            own => own,
        }
    }

    /// Whether a number in this unit can be moved by an amount in the other.
    ///
    /// ```
    /// use tonemill_core::unit::Unit;
    ///
    /// assert!(Unit::Hertz.can_be_moved_by(Unit::Octaves));
    /// // 500 Hz are nothing at the top and a siren at the bottom.
    /// assert!(!Unit::Hertz.can_be_moved_by(Unit::Hertz));
    /// ```
    #[must_use]
    pub const fn can_be_moved_by(self, by: Self) -> bool {
        self.movement(by).is_some()
    }

    /// Whether a value in this unit can be this number: a finite one, or the silence of a level.
    pub(crate) fn takes(self, number: f64) -> bool {
        number.is_finite() || (self == Self::Decibels && number == f64::NEG_INFINITY)
    }

    /// How an amount in the other unit moves a number in this one. `None` if it cannot.
    pub(crate) const fn movement(self, by: Self) -> Option<Movement> {
        match (self, by) {
            (Self::Hertz, Self::Semitones) => Some(Movement::Semitones),
            (Self::Hertz | Self::Seconds | Self::QuarterNotes, Self::Octaves) => {
                Some(Movement::Octaves)
            }
            (Self::Hertz | Self::Seconds | Self::QuarterNotes, _) => None,
            // The derived `==` cannot be used in a constant function.
            _ if self as u8 == by as u8 => Some(Movement::Sum),
            _ => None,
        }
    }
}

impl fmt::Display for Unit {
    /// The name in plain words, such as "quarter notes".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Plain => "plain number",
            Self::Hertz => "hertz",
            Self::Decibels => "decibels",
            Self::Seconds => "seconds",
            Self::QuarterNotes => "quarter notes",
            Self::Semitones => "semitones",
            Self::Octaves => "octaves",
            Self::Degrees => "degrees",
            Self::Ratio => "ratio",
        })
    }
}

/// How an amount moves a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Movement {
    Sum,
    Semitones,
    Octaves,
}

impl Movement {
    /// The number after the movement. An amount of zero gives it back bit for bit. It stays where
    /// it is if there is no result, as for an amount that is not a number.
    pub(crate) fn apply(self, number: f64, amount: f64) -> f64 {
        let moved = match self {
            Self::Sum => number + amount,
            Self::Semitones => number * math::semitones_to_ratio(amount),
            Self::Octaves => number * math::exp2(amount),
        };
        if moved.is_nan() { number } else { moved }
    }
}

/// A number whose unit the compiler knows, such as [`Hertz`].
///
/// The core implements it for each [`Unit`], and nobody else can.
pub trait Quantity: AnyQuantity + ParameterType {
    /// The unit of the number.
    const UNIT: Unit;
}

/// A [`Quantity`], or an `f64` for a number whose unit is found out while the program runs, as when
/// a setting decides it.
pub trait AnyQuantity:
    sealed::AnyQuantity + Copy + fmt::Debug + PartialOrd + Send + Sync + 'static + From<f64> + Into<f64>
{
}

mod sealed {
    use super::Unit;

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait AnyQuantity {
        /// Whether it counts this.
        fn counts(unit: Unit) -> bool;

        /// The number as it moves in a straight line: a level as a ratio, all others as they are.
        fn on_line(self) -> f64;
    }
}

impl AnyQuantity for f64 {}

impl sealed::AnyQuantity for f64 {
    fn counts(_: Unit) -> bool {
        true
    }

    fn on_line(self) -> f64 {
        self
    }
}

macro_rules! quantities {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Default, Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(pub f64);

        impl Quantity for $name {
            const UNIT: Unit = Unit::$name;
        }

        impl AnyQuantity for $name {}

        impl From<f64> for $name {
            fn from(number: f64) -> Self {
                Self(number)
            }
        }

        impl From<$name> for f64 {
            fn from(quantity: $name) -> Self {
                quantity.0
            }
        }
    )*};
}

macro_rules! straight {
    ($($name:ident)*) => {$(
        impl sealed::AnyQuantity for $name {
            fn counts(unit: Unit) -> bool {
                unit == Self::UNIT
            }

            fn on_line(self) -> f64 {
                self.0
            }
        }
    )*};
}

straight! { Plain Hertz Seconds QuarterNotes Semitones Octaves Degrees Ratio }

impl sealed::AnyQuantity for Decibels {
    fn counts(unit: Unit) -> bool {
        unit == Self::UNIT
    }

    fn on_line(self) -> f64 {
        math::db_to_gain(self.0)
    }
}

quantities! {
    /// A number without a unit.
    Plain;
    /// A frequency.
    Hertz;
    /// A level. Minus infinity is silence.
    Decibels;
    /// A time on the clock.
    Seconds;
    /// A time in the music.
    QuarterNotes;
    /// An interval, a twelfth of an octave.
    Semitones;
    /// A doubling. Minus one is half.
    Octaves;
    /// A phase, 360 to a cycle.
    Degrees;
    /// How many times as much, such as a gain.
    Ratio;
}

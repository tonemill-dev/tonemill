//! What `f32` and `f64` have in common.

use std::fmt::Debug;
use std::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

/// The type of a sample: `f32` or `f64`, and no other.
///
/// It has the arithmetic that is exact to the last bit on every platform. Whatever else a node
/// computes is in [`math`](crate::math). `Into<f64>` leads back to a number that is no longer
/// generic.
pub trait Sample:
    sealed::Precision
    + Copy
    + Debug
    + Default
    + PartialOrd
    + Send
    + Sync
    + 'static
    + Into<f64>
    + Neg<Output = Self>
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + AddAssign
    + SubAssign
    + MulAssign
    + DivAssign
{
    /// Silence.
    const ZERO: Self;
    /// Full scale, and a gain that changes nothing.
    const ONE: Self;
    /// Half a turn in radians.
    const PI: Self;
    /// A whole turn in radians.
    const TAU: Self;
    /// The largest number that is not infinite.
    const MAX: Self;

    /// The nearest value of this type.
    #[must_use]
    fn from_f64(value: f64) -> Self;

    /// The nearest value of this type to a whole number, such as the place of a sample. It is the same
    /// as by way of an `f64`, in one step.
    #[must_use]
    fn from_u32(value: u32) -> Self;

    /// The value without its sign.
    #[must_use]
    fn abs(self) -> Self;

    /// The largest whole number that is not above the value.
    #[must_use]
    fn floor(self) -> Self;

    /// The square root. Not a number for values below zero.
    #[must_use]
    fn sqrt(self) -> Self;
}

impl Sample for f32 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const PI: Self = std::f32::consts::PI;
    const TAU: Self = std::f32::consts::TAU;
    const MAX: Self = Self::MAX;

    #[inline]
    #[expect(clippy::cast_possible_truncation, reason = "it rounds to the nearest")]
    fn from_f64(value: f64) -> Self {
        value as Self
    }

    #[inline]
    #[expect(clippy::cast_precision_loss, reason = "it rounds to the nearest")]
    fn from_u32(value: u32) -> Self {
        value as Self
    }

    #[inline]
    fn abs(self) -> Self {
        self.abs()
    }

    #[inline]
    fn floor(self) -> Self {
        self.floor()
    }

    #[inline]
    fn sqrt(self) -> Self {
        self.sqrt()
    }
}

impl Sample for f64 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const PI: Self = std::f64::consts::PI;
    const TAU: Self = std::f64::consts::TAU;
    const MAX: Self = Self::MAX;

    #[inline]
    fn from_f64(value: f64) -> Self {
        value
    }

    #[inline]
    fn from_u32(value: u32) -> Self {
        value.into()
    }

    #[inline]
    fn abs(self) -> Self {
        self.abs()
    }

    #[inline]
    fn floor(self) -> Self {
        self.floor()
    }

    #[inline]
    fn sqrt(self) -> Self {
        self.sqrt()
    }
}

mod sealed {
    /// Keeps other types from being samples, and picks the function that fits the type.
    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait Precision: Sized {
        fn unary(self, single: fn(f32) -> f32, double: fn(f64) -> f64) -> Self;

        fn binary(
            self,
            other: Self,
            single: fn(f32, f32) -> f32,
            double: fn(f64, f64) -> f64,
        ) -> Self;
    }

    impl Precision for f32 {
        #[inline]
        fn unary(self, single: fn(f32) -> f32, _: fn(f64) -> f64) -> Self {
            single(self)
        }

        #[inline]
        fn binary(self, other: Self, single: fn(f32, f32) -> f32, _: fn(f64, f64) -> f64) -> Self {
            single(self, other)
        }
    }

    impl Precision for f64 {
        #[inline]
        fn unary(self, _: fn(f32) -> f32, double: fn(f64) -> f64) -> Self {
            double(self)
        }

        #[inline]
        fn binary(self, other: Self, _: fn(f32, f32) -> f32, double: fn(f64, f64) -> f64) -> Self {
            double(self, other)
        }
    }
}

//! Mathematics that gives the same bits on every platform.
//!
//! The functions of the standard library with the same names do not: Rust leaves open how exact
//! they are, and some systems bring their own. Even [`f32::max`] may answer `0.0` or `-0.0` when
//! it compares the two. So a node uses the functions here, and from the standard library only what
//! is exact: basic arithmetic, square roots, rounding and absolute values.
//!
//! They are functions and not methods, because `x.sin()` on an `f32` would always be the one of
//! the standard library.
//!
//! The results are off by less than two units in the last place. [`db_to_gain`] and
//! [`semitones_to_ratio`] round their input as well, which in `f32` shifts a level or an interval
//! by less than a hundred-thousandth of a decibel or semitone. A result that is not a number has
//! no fixed bits.
//!
//! ```
//! use tonemill_core::{Sample, math};
//!
//! /// One sample of a sine that is `semitones` above 440 Hz.
//! fn sine<S: Sample>(seconds: S, semitones: S) -> S {
//!     let hertz = S::from_f64(440.0) * math::semitones_to_ratio(semitones);
//!     math::sin(S::TAU * hertz * seconds)
//! }
//!
//! assert_eq!(sine(0.0_f32, 12.0), 0.0);
//! ```

use crate::Sample;

/// The sine of an angle in radians.
#[must_use]
pub fn sin<S: Sample>(x: S) -> S {
    x.unary(libm::sinf, libm::sin)
}

/// The cosine of an angle in radians.
#[must_use]
pub fn cos<S: Sample>(x: S) -> S {
    x.unary(libm::cosf, libm::cos)
}

/// The tangent of an angle in radians.
#[must_use]
pub fn tan<S: Sample>(x: S) -> S {
    x.unary(libm::tanf, libm::tan)
}

/// The hyperbolic tangent, a curve that bends smoothly towards -1 and 1.
#[must_use]
pub fn tanh<S: Sample>(x: S) -> S {
    x.unary(libm::tanhf, libm::tanh)
}

/// *e* to the power of `x`.
#[must_use]
pub fn exp<S: Sample>(x: S) -> S {
    x.unary(libm::expf, libm::exp)
}

/// 2 to the power of `x`.
#[must_use]
pub fn exp2<S: Sample>(x: S) -> S {
    x.unary(libm::exp2f, libm::exp2)
}

/// The natural logarithm. Minus infinity at zero, and not a number below.
#[must_use]
pub fn ln<S: Sample>(x: S) -> S {
    x.unary(libm::logf, libm::log)
}

/// The logarithm to base 2. Minus infinity at zero, and not a number below.
#[must_use]
pub fn log2<S: Sample>(x: S) -> S {
    x.unary(libm::log2f, libm::log2)
}

/// The logarithm to base 10. Minus infinity at zero, and not a number below.
#[must_use]
pub fn log10<S: Sample>(x: S) -> S {
    x.unary(libm::log10f, libm::log10)
}

/// `base` to the power of `exponent`. Not a number if the base is below zero and the exponent is
/// not whole.
///
/// It takes more than ten times as long as [`exp2`], which does the same for a base that never changes:
/// multiply the exponent by the [`log2`] of the base.
#[must_use]
pub fn powf<S: Sample>(base: S, exponent: S) -> S {
    base.binary(exponent, libm::powf, libm::pow)
}

/// The smaller of two values. If they are equal or one is not a number, it is the second.
#[must_use]
pub fn min<S: Sample>(a: S, b: S) -> S {
    if a < b { a } else { b }
}

/// The larger of two values. If they are equal or one is not a number, it is the second.
#[must_use]
pub fn max<S: Sample>(a: S, b: S) -> S {
    if a > b { a } else { b }
}

/// The nearest value from `low` to `high`. What is not a number stays so.
///
/// It never panics. If `low` is above `high`, the result is one of the two.
#[must_use]
pub fn clamp<S: Sample>(x: S, low: S, high: S) -> S {
    if x < low {
        low
    } else if x > high {
        high
    } else {
        x
    }
}

/// The gain of a level in decibels: 1 at 0 dB, 10 at 20 dB, 0 at minus infinity.
#[must_use]
pub fn db_to_gain<S: Sample>(decibels: S) -> S {
    (decibels / S::from_f64(20.0)).unary(libm::exp10f, libm::exp10)
}

/// The level of a gain in decibels. Minus infinity at zero, and not a number below.
#[must_use]
pub fn gain_to_db<S: Sample>(gain: S) -> S {
    S::from_f64(20.0) * log10(gain)
}

/// The ratio of two frequencies that are so many semitones apart: 2 for 12, 0.5 for -12.
#[must_use]
pub fn semitones_to_ratio<S: Sample>(semitones: S) -> S {
    exp2(semitones / S::from_f64(12.0))
}

/// The semitones between two frequencies of this ratio. Minus infinity at zero, and not a number
/// below.
#[must_use]
pub fn ratio_to_semitones<S: Sample>(ratio: S) -> S {
    S::from_f64(12.0) * log2(ratio)
}

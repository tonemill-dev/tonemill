//! Four numbers that a processor computes at once.

use std::array::from_fn;
use std::ops::{Add, AddAssign, Mul, Sub};

use tonemill_core::Sample;

/// Four numbers side by side.
///
/// Loops over tones are written with these, as a compiler finds its way from loops over single numbers
/// to the instructions of a processor in some places and not in others, least of all in a browser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Four<S>(pub(super) [S; 4]);

impl<S: Sample> Four<S> {
    pub(super) const ZERO: Self = Self([S::ZERO; 4]);

    #[inline]
    pub(super) fn all(one: S) -> Self {
        Self([one; 4])
    }

    #[inline]
    pub(super) fn sum(self) -> S {
        let [one, two, three, four] = self.0;
        (one + three) + (two + four)
    }
}

impl<S: Sample> Add for Four<S> {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self(from_fn(|lane| self.0[lane] + other.0[lane]))
    }
}

impl<S: Sample> Sub for Four<S> {
    type Output = Self;

    #[inline]
    fn sub(self, other: Self) -> Self {
        Self(from_fn(|lane| self.0[lane] - other.0[lane]))
    }
}

impl<S: Sample> Mul for Four<S> {
    type Output = Self;

    #[inline]
    fn mul(self, other: Self) -> Self {
        Self(from_fn(|lane| self.0[lane] * other.0[lane]))
    }
}

impl<S: Sample> AddAssign for Four<S> {
    #[inline]
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

/// Four places on circles, or four turns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Points<S> {
    pub(super) across: Four<S>,
    /// The part that is heard.
    pub(super) up: Four<S>,
}

impl<S: Sample> Points<S> {
    pub(super) const ZERO: Self = Self {
        across: Four::ZERO,
        up: Four::ZERO,
    };

    /// These after a turn.
    #[inline]
    pub(super) fn by(self, turn: Self) -> Self {
        Self {
            across: self.across * turn.across - self.up * turn.up,
            up: self.up_after(turn),
        }
    }

    /// What is up of these after a turn.
    #[inline]
    pub(super) fn up_after(self, turn: Self) -> Four<S> {
        self.across * turn.up + self.up * turn.across
    }

    #[inline]
    pub(super) fn power(self) -> Four<S> {
        self.across * self.across + self.up * self.up
    }

    /// Sets one of them.
    pub(super) fn set(&mut self, lane: usize, point: super::point::Point) {
        self.across.0[lane] = S::from_f64(point.across);
        self.up.0[lane] = S::from_f64(point.up);
    }
}

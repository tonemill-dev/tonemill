//! Four numbers that a processor computes at once.

use std::array::from_fn;
use std::ops::{Add, AddAssign, Mul, Sub};

use tonemill_core::Sample;

use crate::tools::{Point, QUIETEST, settle};

/// Tones that are computed side by side, in fours. With fewer the processor waits for the last sample of
/// each.
pub(super) const LANES: usize = 4 * FOURS;
pub(super) const FOURS: usize = 4;
/// Samples that they compute at a time.
pub(super) const BLOCK: usize = 32;

/// Four numbers side by side.
///
/// Loops over tones are written with these, as a compiler finds its way from loops over single numbers
/// to the instructions of a processor in some places and not in others, least of all in a browser.
///
/// They are aligned, as memory that lies across two lines of the cache takes longer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(align(16))]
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

    /// Sets one of them.
    pub(super) fn set(&mut self, lane: usize, point: Point) {
        self.across.0[lane] = S::from_f64(point.across);
        self.up.0[lane] = S::from_f64(point.up);
    }

    /// Sets what is next to nothing to 0, as processors take long for it.
    pub(super) fn settle(&mut self) {
        settle(&mut self.across.0, QUIETEST);
        settle(&mut self.up.0, QUIETEST);
    }

    /// Them one by one.
    pub(super) fn each(self) -> [Point; 4] {
        from_fn(|lane| Point {
            across: self.across.0[lane].into(),
            up: self.up.0[lane].into(),
        })
    }

    /// These after a turn.
    #[inline]
    pub(super) fn by(self, turn: Self) -> Self {
        Self {
            across: self.across * turn.across - self.up * turn.up,
            up: self.up_after(turn),
        }
    }

    /// These after a turn, given as what is different from no turn.
    #[inline]
    pub(super) fn moved(self, by: Self) -> Self {
        Self {
            across: self.across + (self.across * by.across - self.up * by.up),
            up: self.up + self.up_after(by),
        }
    }

    /// What is up of these after a turn.
    #[inline]
    pub(super) fn up_after(self, turn: Self) -> Four<S> {
        self.across * turn.up + self.up * turn.across
    }
}

/// As many places or turns as are computed side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Lanes<S>(pub(super) [Points<S>; FOURS]);

impl<S: Sample> Lanes<S> {
    pub(super) const ZERO: Self = Self([Points::ZERO; FOURS]);

    /// Sets one of them.
    pub(super) fn set(&mut self, lane: usize, point: Point) {
        self.0[lane / 4].set(lane % 4, point);
    }

    /// These after a turn.
    #[inline]
    pub(super) fn by(&self, turns: &Self) -> Self {
        Self(from_fn(|four| self.0[four].by(turns.0[four])))
    }

    /// These after a turn, given as what is different from no turn.
    ///
    /// Tones that turn many thousand times go on this way. What a tone loses with each sample is so small
    /// that a number close to 1 holds it only roughly in `f32`, the more so the higher the rate is. Then
    /// notes would fade and beat in another way.
    #[inline]
    pub(super) fn moved(&self, by: &Self) -> Self {
        Self(from_fn(|four| self.0[four].moved(by.0[four])))
    }

    /// The sum of the squares of all levels.
    pub(super) fn power(&self) -> f64 {
        let powers = self
            .0
            .iter()
            .map(|place| place.across * place.across + place.up * place.up);
        powers.fold(Four::ZERO, Four::add).sum().into()
    }
}

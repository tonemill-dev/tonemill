//! Points, as levels with a phase.

use std::ops::{Add, Mul, Sub};

use tonemill_core::math;

/// A level and a phase as a point: how far it is to the right and up. It also says how to turn and
/// shrink another one.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub(crate) across: f64,
    pub(crate) up: f64,
}

impl Point {
    pub(crate) const ZERO: Self = Self {
        across: 0.0,
        up: 0.0,
    };
    /// The one that leaves a point where it is.
    pub(crate) const ONE: Self = Self {
        across: 1.0,
        up: 0.0,
    };

    /// A level at an angle.
    pub(crate) fn at(level: f64, angle: f64) -> Self {
        Self {
            across: level * math::cos(angle),
            up: level * math::sin(angle),
        }
    }

    /// Both levels multiplied and both phases added.
    #[inline]
    pub(crate) fn by(self, other: Self) -> Self {
        Self {
            across: self.across * other.across - self.up * other.up,
            up: self.across * other.up + self.up * other.across,
        }
    }

    /// The opposite of [`by`](Self::by).
    pub(crate) fn over(self, other: Self) -> Self {
        self.by(other.mirrored()) * (1.0 / other.power())
    }

    /// With the opposite phase.
    pub(crate) fn mirrored(self) -> Self {
        Self {
            across: self.across,
            up: -self.up,
        }
    }

    /// The square of the level.
    #[inline]
    pub(crate) fn power(self) -> f64 {
        self.across * self.across + self.up * self.up
    }

    pub(crate) fn level(self) -> f64 {
        self.power().sqrt()
    }

    /// The point that gives this one [by](Self::by) itself, on the right.
    pub(crate) fn root(self) -> Self {
        let level = self.level();
        let up = (math::max(level - self.across, 0.0) / 2.0).sqrt();
        Self {
            across: (math::max(level + self.across, 0.0) / 2.0).sqrt(),
            up: if self.up < 0.0 { -up } else { up },
        }
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            across: self.across + other.across,
            up: self.up + other.up,
        }
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            across: self.across - other.across,
            up: self.up - other.up,
        }
    }
}

impl Mul<f64> for Point {
    type Output = Self;

    fn mul(self, gain: f64) -> Self {
        Self {
            across: self.across * gain,
            up: self.up * gain,
        }
    }
}

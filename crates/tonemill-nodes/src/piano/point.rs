//! Points, as levels with a phase.

use std::f64::consts::TAU;

use tonemill_core::math;

/// A level and a phase as a point: how far it is to the right and up.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Point {
    pub(super) across: f64,
    pub(super) up: f64,
}

impl Point {
    pub(super) const ONE: Self = Self {
        across: 1.0,
        up: 0.0,
    };

    /// A level at a phase in cycles.
    pub(super) fn at(level: f64, phase: f64) -> Self {
        Self {
            across: level * math::cos(TAU * phase),
            up: level * math::sin(TAU * phase),
        }
    }

    pub(super) const fn plus(self, other: Self) -> Self {
        Self {
            across: self.across + other.across,
            up: self.up + other.up,
        }
    }

    pub(super) const fn minus(self, other: Self) -> Self {
        self.plus(other.times(-1.0))
    }

    pub(super) const fn times(self, gain: f64) -> Self {
        Self {
            across: self.across * gain,
            up: self.up * gain,
        }
    }

    /// Both levels multiplied and both phases added.
    pub(super) const fn by(self, other: Self) -> Self {
        Self {
            across: self.across * other.across - self.up * other.up,
            up: self.across * other.up + self.up * other.across,
        }
    }

    /// The opposite of [`by`](Self::by).
    pub(super) const fn over(self, other: Self) -> Self {
        let square = other.across * other.across + other.up * other.up;
        self.by(other.mirrored()).times(1.0 / square)
    }

    /// With the opposite phase.
    pub(super) const fn mirrored(self) -> Self {
        Self {
            across: self.across,
            up: -self.up,
        }
    }

    pub(super) fn level(self) -> f64 {
        (self.across * self.across + self.up * self.up).sqrt()
    }

    /// The point that gives this one [by](Self::by) itself, on the right.
    pub(super) fn root(self) -> Self {
        let level = self.level();
        let up = (math::max(level - self.across, 0.0) / 2.0).sqrt();
        Self {
            across: (math::max(level + self.across, 0.0) / 2.0).sqrt(),
            up: if self.up < 0.0 { -up } else { up },
        }
    }
}

//! How a gain follows a level. The compressor and the bands of the equalizer share it.

use tonemill_core::math;
use tonemill_core::unit::Decibels;

use crate::tools::Memory;

/// The time in which a mean level is found, in seconds.
pub(crate) const MEAN_TIME: f64 = 0.005;

/// How close to nothing a reduction gets before it is gone. Dropping what is left moves the gain by
/// less than -138 dB.
const NOTHING: f64 = 1e-6;

/// More than this is never too loud, in decibels. It keeps bad samples finite.
const MOST: f64 = 400.0;

/// The point from which on a level counts as too loud.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Threshold {
    /// In decibels, where a sine at full scale has 0.
    pub(crate) level: f64,
    /// The width in decibels of the bend around it.
    pub(crate) knee: f64,
}

impl Threshold {
    /// The part of the way from this threshold to another one.
    pub(crate) fn toward(self, other: Self, share: f64) -> Self {
        Self {
            level: self.level + (other.level - self.level) * share,
            knee: self.knee + (other.knee - self.knee) * share,
        }
    }

    /// The highest power that is not too loud at all.
    pub(crate) fn quiet(self) -> f64 {
        0.5 * math::db_to_gain(2.0 * (self.level - 0.5 * self.knee))
    }

    /// By how many decibels a power is too loud.
    pub(crate) fn excess(self, power: f64) -> f64 {
        let over = math::min(decibels(power).0 - self.level, MOST);
        let half = 0.5 * self.knee;
        if over <= -half {
            0.0
        } else if over < half {
            let into = over + half;
            into * into / (2.0 * self.knee)
        } else {
            over
        }
    }
}

/// A power as the level of a sine that has it.
pub(crate) fn decibels(power: f64) -> Decibels {
    Decibels(10.0 * math::log10(2.0 * power))
}

/// How much is left of a distance of which 63% is gone after some seconds, `rate` times a second.
pub(crate) fn kept(seconds: f64, rate: f64) -> f64 {
    math::exp(-1.0 / (seconds * rate))
}

/// How fast a [`Follower`] moves: what it keeps of a distance each time.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Pace {
    pub(crate) attack: f64,
    pub(crate) release: f64,
    /// On the way up and down of the slow stage, if there is one.
    pub(crate) slow: Option<[f64; 2]>,
}

/// Follows by how much sound is too loud, in decibels.
///
/// A sudden sound is let go with the release. The slow stage takes over what a lasting sound asks
/// for, and leaves only the rest to the release. So the gain recovers quickly after a stroke, and
/// slowly after a loud passage. All of it follows with the attack in the end, which leaves no
/// corners.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Follower {
    /// What the slow stage has taken over.
    lasting: f64,
    /// What was asked for beyond that. It rises at once.
    held: f64,
    /// What comes out.
    heard: f64,
}

impl Follower {
    pub(crate) fn follow(&mut self, excess: f64, pace: &Pace) -> f64 {
        if let Some([up, down]) = pace.slow {
            let kept = if excess > self.lasting { up } else { down };
            let before = self.lasting;
            self.lasting = excess + (before - excess) * kept;
            // What it takes over is not held a second time.
            self.held -= math::max(self.lasting - before, 0.0);
        } else {
            // Without a slow stage, the release lets go of what was left there.
            self.held += self.lasting;
            self.lasting = 0.0;
        }
        let rest = math::max(excess - self.lasting, 0.0);
        self.held = rest + math::max(self.held - rest, 0.0) * pace.release;
        let wanted = self.lasting + self.held;
        self.heard = wanted + (self.heard - wanted) * pace.attack;
        self.heard
    }

    /// What came out last, or nothing if so little is left that it is forgotten with the control step.
    pub(crate) fn heard(&self) -> f64 {
        if self.is_over() { 0.0 } else { self.heard }
    }

    fn is_over(&self) -> bool {
        [self.lasting, self.held, self.heard]
            .iter()
            .all(|part| *part < NOTHING)
    }
}

impl Memory for Follower {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn end_step(&mut self) -> bool {
        let is_over = self.is_over();
        if is_over {
            self.reset();
        }
        is_over
    }
}

//! How a gain follows a level. The compressor and the bands of the equalizer share it.

use std::f64::consts::{FRAC_1_SQRT_2, LN_2, LOG2_10, LOG2_E, LOG10_2};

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
    #[inline]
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
    #[inline]
    pub(crate) fn excess(self, power: f64) -> f64 {
        let over = math::min(level(power).0 - self.level, MOST);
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

/// The same as [`decibels`], to within a billionth of a decibel. Nothing at all becomes a very low
/// level, and what is no number a very high one.
///
/// It has no branches and calls nothing, so that the compiler computes several at once in a loop.
#[inline]
fn level(power: f64) -> Decibels {
    const ROOT_OF_HALF: u64 = FRAC_1_SQRT_2.to_bits();
    /// Added to the bits of a number, it doubles that number.
    const DOUBLE: u64 = 1 << 52;
    /// Added to an exponent, it keeps that positive.
    const RAISED: u64 = 1_024;
    /// Its last bit stands for 1, so a small whole number can be added to its bits.
    const WHOLE: f64 = 4_503_599_627_370_496.0;
    /// 1, 1/3, 1/5 and so on: the logarithm of `(1 + x) / (1 - x)` in odd powers of `x`.
    const SERIES: [f64; 7] = [
        1.0,
        1.0 / 3.0,
        1.0 / 5.0,
        1.0 / 7.0,
        1.0 / 9.0,
        1.0 / 11.0,
        1.0 / 13.0,
    ];

    // The power is 2^exponent times a rest between the roots of a half and of 2.
    let bits = power.abs().to_bits() + RAISED * DOUBLE;
    let exponent = (bits - ROOT_OF_HALF) / DOUBLE;
    let rest = f64::from_bits(bits - exponent * DOUBLE);
    let whole = |number: u64| f64::from_bits(WHOLE.to_bits() + number);
    let exponent = whole(exponent) - whole(RAISED);

    let x = (rest - 1.0) / (rest + 1.0);
    let square = x * x;
    let sum = SERIES
        .iter()
        .rev()
        .fold(0.0, |sum, part| sum * square + part);
    // It starts at 1, as the level of a sine is that of twice its power.
    Decibels(10.0 * LOG10_2 * (1.0 + exponent + 2.0 * LOG2_E * x * sum))
}

/// The gain of a level, as [`math::db_to_gain`] gives it, to within a billionth of itself and for
/// levels that a reduction can have. It is exactly 1 for 0 dB. It is made like [`level`].
#[inline]
pub(crate) fn gain(Decibels(level): Decibels) -> f64 {
    /// Its last bit stands for 1, so what is added to it is rounded to a whole number.
    const WHOLE: f64 = 6_755_399_441_055_744.0;
    /// The powers of the logarithm of 2, each divided by all numbers up to its own.
    const SERIES: [f64; 11] = {
        let mut series = [1.0; 11];
        let mut index = 1;
        let mut number = 1.0;
        while index < series.len() {
            series[index] = series[index - 1] * LN_2 / number;
            index += 1;
            number += 1.0;
        }
        series
    };

    // 2 to the power of the whole number, which goes to the exponent, times that of the rest.
    let power = level * (LOG2_10 / 20.0);
    let raised = power + WHOLE;
    let rest = power - (raised - WHOLE);
    let gain = SERIES.iter().rev().fold(0.0, |sum, part| sum * rest + part);
    f64::from_bits(gain.to_bits().wrapping_add(raised.to_bits() << 52))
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

    /// Takes over what another one holds, if that is more. The stages share it, so it is that of one of
    /// both.
    pub(crate) fn go_on_from(&mut self, old: &Self) {
        if old.lasting + old.held > self.lasting + self.held {
            (self.lasting, self.held) = (old.lasting, old.held);
        }
        self.heard = math::max(self.heard, old.heard);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_those_of_the_logarithm() {
        for step in -600..=200 {
            let power = math::exp2(f64::from(step) * 0.1);
            let [Decibels(expected), Decibels(level)] = [decibels(power), level(power)];
            assert!((level - expected).abs() < 1e-9, "{level} for {expected} dB");
        }
        assert!(level(0.0).0 < -1_000.0);
        for wrong in [f64::NAN, -f64::NAN, f64::INFINITY] {
            assert!(level(wrong).0 > 1_000.0, "{wrong} counts as too loud");
        }
    }

    #[test]
    fn gains_are_those_of_the_exponential() {
        for step in 0..=4_000 {
            let level = f64::from(step) * -0.1;
            let (expected, gain) = (math::db_to_gain(level), gain(Decibels(level)));
            assert!(
                (gain / expected - 1.0).abs() < 1e-9,
                "{gain} at {level} dB, instead of {expected}"
            );
        }
        for nothing in [0.0, -0.0] {
            assert_eq!(gain(Decibels(nothing)).to_bits(), 1.0_f64.to_bits());
        }
    }

    /// One that is handed over again and again stays with what the other holds, although both have
    /// divided it between their stages in another way.
    #[test]
    fn what_is_handed_over_counts_only_once() {
        let slow = |up| Pace {
            attack: 0.0,
            release: 0.9999,
            slow: Some([up, 0.9999]),
        };
        let (mut old, mut own) = (Follower::default(), Follower::default());
        for _ in 0..200 {
            old.follow(10.0, &slow(0.9));
            own.follow(9.0, &slow(0.999));
            own.go_on_from(&old);
            let held = own.lasting + own.held;
            assert!((9.0..=10.0 + 1e-9).contains(&held), "{own:?} from {old:?}");
        }
    }
}

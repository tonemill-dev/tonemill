//! Analog filters by the formulas of textbooks, to compare with.
//!
//! None of this comes from the nodes. A curve that agrees with it was found in two ways.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use tonemill_core::math;

use crate::signal::Complex;

/// A filter with two poles, as the quotient of `n[0] + n[1] s + n[2] s²` and the same with `d`,
/// where `s` is 1 at its frequency.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Section {
    above: [f64; 3],
    below: [f64; 3],
}

/// Some sections in a row, all at one frequency.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Analog {
    hertz: f64,
    sections: Vec<Section>,
}

fn at([one, first, second]: [f64; 3], s: Complex) -> Complex {
    Complex::new(one, 0.0) + s * (Complex::new(first, 0.0) + s.times(second))
}

/// The derivative.
fn slope([_, first, second]: [f64; 3], s: Complex) -> Complex {
    Complex::new(first, 0.0) + s.times(2.0 * second)
}

impl Analog {
    fn one(hertz: f64, above: [f64; 3], below: [f64; 3]) -> Self {
        let sections = vec![Section { above, below }];
        Self { hertz, sections }
    }

    pub(crate) fn bell(hertz: f64, q: f64, gain: f64) -> Self {
        let root = math::db_to_gain(0.5 * gain);
        Self::one(hertz, [1.0, root / q, 1.0], [1.0, 1.0 / (root * q), 1.0])
    }

    /// Reaches half of its decibels at its frequency.
    pub(crate) fn low_shelf(hertz: f64, q: f64, gain: f64) -> Self {
        let root = math::db_to_gain(0.5 * gain);
        let middle = root.sqrt() / q;
        Self::one(
            hertz,
            [root * root, root * middle, root],
            [1.0, middle, root],
        )
    }

    pub(crate) fn high_shelf(hertz: f64, q: f64, gain: f64) -> Self {
        let root = math::db_to_gain(0.5 * gain);
        let middle = root.sqrt() / q;
        Self::one(
            hertz,
            [root, root * middle, root * root],
            [root, middle, 1.0],
        )
    }

    /// Of 12 dB for each octave.
    pub(crate) fn low_cut(hertz: f64, q: f64) -> Self {
        Self::one(hertz, [0.0, 0.0, 1.0], [1.0, 1.0 / q, 1.0])
    }

    /// Of 12 dB for each octave.
    pub(crate) fn high_cut(hertz: f64, q: f64) -> Self {
        Self::one(hertz, [1.0, 0.0, 0.0], [1.0, 1.0 / q, 1.0])
    }

    /// Two cuts whose product is a Butterworth filter of fourth order where `q` is the square root
    /// of a half. Any other `q` goes to both alike, so the level at the frequency is that of `q`.
    pub(crate) fn steep(cut: fn(f64, f64) -> Self, hertz: f64, q: f64) -> Self {
        let eighth = TAU / 16.0;
        let more = (q / FRAC_1_SQRT_2).sqrt();
        let sections = [eighth, 3.0 * eighth].map(|angle| {
            let q = more / (2.0 * math::cos(angle));
            cut(hertz, q).sections[0]
        });
        Self {
            hertz,
            sections: sections.to_vec(),
        }
    }

    /// Its gain and phase at a frequency.
    pub(crate) fn response(&self, hertz: f64) -> Complex {
        let s = Complex::new(0.0, hertz / self.hertz);
        let sections = self.sections.iter();
        sections.fold(Complex::ONE, |all, section| {
            all * at(section.above, s) / at(section.below, s)
        })
    }

    pub(crate) fn level(&self, hertz: f64) -> f64 {
        self.response(hertz).level()
    }

    /// How late the envelope of a tone comes out, in seconds.
    pub(crate) fn group_delay(&self, hertz: f64) -> f64 {
        let s = Complex::new(0.0, hertz / self.hertz);
        let parts = self.sections.iter().map(|section| {
            let above = slope(section.above, s) / at(section.above, s);
            let below = slope(section.below, s) / at(section.below, s);
            below.real - above.real
        });
        parts.sum::<f64>() / (TAU * self.hertz)
    }

    /// What comes out some seconds after a step from 0 to 1, by partial fractions.
    pub(crate) fn step_response(&self, seconds: f64) -> f64 {
        // Two equal poles would need another formula, so they are moved apart by a little.
        const APART: f64 = 1.0 + 1e-6;
        let time = TAU * self.hertz * seconds;
        let poles: Vec<_> = self
            .sections
            .iter()
            .flat_map(|section| {
                let [one, first, second] = section.below;
                let middle = -0.5 * first * APART / second;
                let square = middle * middle - one / second;
                let half = if square < 0.0 {
                    Complex::new(0.0, (-square).sqrt())
                } else {
                    Complex::new(square.sqrt(), 0.0)
                };
                let middle = Complex::new(middle, 0.0);
                [middle + half, middle - half]
            })
            .collect();
        let end: f64 = self
            .sections
            .iter()
            .map(|section| section.above[0] / section.below[0])
            .product();
        let parts = poles.iter().enumerate().map(|(index, pole)| {
            let above = self.sections.iter().fold(Complex::ONE, |all, section| {
                all * at(section.above, *pole).times(1.0 / section.below[2])
            });
            let others = poles.iter().enumerate();
            let below = others.fold(*pole, |all, (other, value)| {
                if other == index {
                    all
                } else {
                    all * (*pole - *value)
                }
            });
            let falling = math::exp(pole.real * time);
            let ringing = Complex::turn(pole.imaginary * time).times(falling);
            (above / below * ringing).real
        });
        end + parts.sum::<f64>()
    }
}

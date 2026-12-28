//! The poles and zeros of a filter, found in what comes out of it.
//!
//! No node tells its coefficients, and it needs not. A filter with two poles answers a single sample
//! with a sound in which each sample follows from the two before, always by the same two numbers.
//! Those two are the coefficients of the poles, and the first three samples then give the zeros. So
//! this finds what the node really does, and it does for any filter of this kind.

use crate::report::{Curve, Ink, Place};
use crate::signal::{Complex, highest};

/// A filter with two poles and two zeros. All of them are given as distances from 1, because those
/// of a low frequency lie so close to it that a few digits would not tell them apart.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Section {
    first: f64,
    poles: Vec<Complex>,
    zeros: Vec<Complex>,
}

/// The two values of `z - 1` for which `(1 - z)² - sum * (1 - z) + product` is 0.
fn roots(sum: f64, product: f64) -> Vec<Complex> {
    let half = 0.5 * sum;
    let square = half * half - product;
    if square < 0.0 {
        let up = (-square).sqrt();
        return vec![Complex::new(-half, up), Complex::new(-half, -up)];
    }
    // The larger one loses no digits, and the other one follows from it.
    let large = if half < 0.0 {
        half - square.sqrt()
    } else {
        half + square.sqrt()
    };
    let small = if large == 0.0 { 0.0 } else { product / large };
    vec![Complex::new(-large, 0.0), Complex::new(-small, 0.0)]
}

impl Section {
    /// Finds them in the answer to one sample at full scale, as
    /// [`impulse_response`](crate::rig::Rig::impulse_response) gives it. It has to come from a single
    /// filter with two poles. Filters in a row have to be looked at one by one.
    pub(crate) fn of(answer: &[f64]) -> Self {
        let at = |place: usize| answer.get(place).copied().unwrap_or(0.0);
        let first = at(0);
        let rest = highest(answer.iter().skip(1).map(|sample| sample.abs()));
        if answer.len() < 4 || rest == 0.0 {
            return Self {
                first,
                poles: Vec::new(),
                zeros: Vec::new(),
            };
        }
        // How the slope changes from sample to sample, by the sample before and its slope: the method
        // of least squares over the whole answer.
        let parts = || {
            answer[1..].windows(3).map(|samples| {
                let [before, now, after] = samples else {
                    unreachable!("a window of three")
                };
                (*now, now - before, (after - now) - (now - before))
            })
        };
        let sum = |part: fn((f64, f64, f64)) -> f64| parts().map(part).sum::<f64>();
        let (values, slopes) = (sum(|(u, _, _)| u * u), sum(|(_, v, _)| v * v));
        let both = sum(|(u, v, _)| u * v);
        let (of_value, of_slope) = (sum(|(u, _, w)| u * w), sum(|(_, v, w)| v * w));
        let size = values * slopes - both * both;
        // `a` is 1 + a1 + a2 of the usual coefficients, and `b` is 1 - a2.
        let a = (both * of_slope - slopes * of_value) / size;
        let b = (both * of_value - values * of_slope) / size;
        let missed = highest(parts().map(|(u, v, w)| (w + a * u + b * v).abs()));
        assert!(
            missed < 1e-9 * (first.abs() + rest),
            "this is no single filter with two poles: it misses by {missed}"
        );
        let product = first * a + at(1) * (a + b) + (at(2) - at(1));
        let sum = first * (a + b) + at(1);
        Self {
            first,
            poles: roots(a + b, a),
            zeros: roots(sum / first, product / first),
        }
    }

    /// What such a filter does with a frequency, in cycles for each sample.
    #[cfg(test)]
    pub(crate) fn response(&self, turn: f64) -> Complex {
        let half = Complex::turn(std::f64::consts::PI * turn);
        // The distance of a point on the circle from 1, without taking 1 away from it.
        let place = Complex::new(0.0, 2.0 * half.imaginary) * half;
        let away = |points: &[Complex]| {
            let points = points.iter();
            points.fold(Complex::ONE, |all, point| all * (place - *point))
        };
        (away(&self.zeros) / away(&self.poles)).times(self.first)
    }

    /// The points for the plane beside a graph.
    pub(crate) fn curves(sections: &[Self]) -> [Curve; 2] {
        let points = |name, place, of: fn(&Self) -> &Vec<Complex>| {
            let points = sections.iter().flat_map(of);
            let points = points.map(|point| (point.real, point.imaginary));
            Curve::new(name, Ink::Kind(0), points).at(place)
        };
        [
            points("Poles", Place::Poles, |section| &section.poles),
            points("Zeros", Place::Zeros, |section| &section.zeros),
        ]
    }
}

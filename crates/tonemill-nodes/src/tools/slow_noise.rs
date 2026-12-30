//! Noise that is slow enough to move the level and the phase of a sine, which makes a band of noise.

use std::f64::consts::PI;

use tonemill_core::chance::Chance;
use tonemill_core::math;

use super::carriers::Gains;

/// Bands of noise side by side, as gains of [`Carriers`](super::Carriers), with nothing in common.
///
/// A sine whose level and phase move at random is noise around its pitch. Two simple low-passes in a row
/// make the noise that moves them, so each band falls by 12 dB with each doubling of the distance from its
/// middle. It takes one value in a millisecond or so where a filter would need every sample.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SlowNoise<const LANES: usize> {
    /// Behind the first low-pass, and behind both. Each has a mean power of 1.
    states: [Gains<LANES>; 2],
}

/// How wide the bands are.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spreads<const LANES: usize> {
    /// What each low-pass keeps from one value to the next, and what both take in.
    keeps: [f64; LANES],
    takes: [[f64; LANES]; 2],
    /// What a value has in common with that of the first low-pass.
    common: [f64; LANES],
    /// Behind both, a band with a gain of 1 is as strong as a sine.
    gains: [f64; LANES],
}

impl<const LANES: usize> Spreads<LANES> {
    /// For so many hertz from end to end, where a band has lost 6 dB, at so many values in a second.
    pub(crate) fn new(hertz: [f64; LANES], values: f64) -> Self {
        let keeps = hertz.map(|hertz| math::exp(-PI * hertz / values));
        let common = keeps.map(|keeps| 1.0 / (1.0 + keeps * keeps).sqrt());
        let left = keeps.map(|keeps| 1.0 - keeps * keeps);
        Self {
            keeps,
            takes: [
                left.map(f64::sqrt),
                std::array::from_fn(|lane| left[lane] * common[lane]),
            ],
            common,
            gains: keeps.map(|keeps| {
                // A line from one value to the next has less power than its ends, and the less they have in
                // common.
                let alike = 2.0 * keeps / (1.0 + keeps * keeps);
                (1.5 / (2.0 + alike)).sqrt()
            }),
        }
    }
}

impl<const LANES: usize> SlowNoise<LANES> {
    pub(crate) const SILENT: Self = Self {
        states: [[[0.0; LANES]; 4]; 2],
    };

    /// Noise as if it had begun long ago.
    pub(crate) fn new(chance: Chance, spreads: &Spreads<LANES>) -> Self {
        let [near, own] = [0, 1].map(|part| whites(chance.of(part)));
        let far = |row: usize, lane: usize| {
            let common = spreads.common[lane];
            near[row][lane] * common + own[row][lane] * (1.0 - common * common).sqrt()
        };
        let far = std::array::from_fn(|row| std::array::from_fn(|lane| far(row, lane)));
        Self {
            states: [near, far],
        }
    }

    /// Goes on by one value, with [`whites`].
    pub(crate) fn step(&mut self, whites: &Gains<LANES>, spreads: &Spreads<LANES>) {
        let Spreads { keeps, takes, .. } = spreads;
        let [near, far] = &mut self.states;
        for ((near, far), whites) in near.iter_mut().zip(far).zip(whites) {
            *near = std::array::from_fn(|lane| {
                near[lane] * keeps[lane] + whites[lane] * takes[0][lane]
            });
            *far =
                std::array::from_fn(|lane| far[lane] * keeps[lane] + near[lane] * takes[1][lane]);
        }
    }

    /// Adds the present value of each band to the gains, as strong as a sine with its level.
    pub(crate) fn add_to(
        &self,
        gains: &mut Gains<LANES>,
        levels: &[f64; LANES],
        spreads: &Spreads<LANES>,
    ) {
        for (gains, values) in gains.iter_mut().zip(&self.states[1]) {
            for lane in 0..LANES {
                gains[lane] += values[lane] * (levels[lane] * spreads.gains[lane]);
            }
        }
    }
}

/// Numbers by chance with a mean power of 1, which have nothing in common.
pub(crate) fn whites<const LANES: usize>(chance: Chance) -> Gains<LANES> {
    /// Even from -1 to 1, they would have a power of a third.
    const LEVEL: f64 = 1.732_050_807_568_877_2 / 32_768.0;

    /// Two bytes each are enough for a noise that far below everything.
    const AT_ONCE: usize = 4;

    let mut gains = [[0.0; LANES]; 4];
    for (row, gains) in (0..).zip(&mut gains) {
        let chance = chance.of(row);
        for (part, gains) in (0..).zip(gains.chunks_mut(AT_ONCE)) {
            let bytes = chance.of(part).bits().to_be_bytes();
            for (gain, bytes) in gains.iter_mut().zip(bytes.chunks_exact(2)) {
                // Between two steps, so that both ends are equally far away.
                *gain = (f64::from(i16::from_be_bytes([bytes[0], bytes[1]])) + 0.5) * LEVEL;
            }
        }
    }
    gains
}

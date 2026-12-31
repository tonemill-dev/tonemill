//! The noise of which all of a surf is made.

use std::f64::consts::{PI, TAU};

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use crate::tools::{number, white};

/// The parts of the noise, each a little more than an octave wide, from the lowest to the highest.
pub(super) const BANDS: usize = 7;
/// The low-passes between which they lie, the lowest one in hertz, and how many octaves they are apart.
const EDGES: usize = BANDS + 1;
const LOWEST: f64 = 40.0;
const OCTAVES: f64 = 1.1;
/// Simple filters before all others, in hertz. They give the noise about the slope of a surf, so that little
/// of a strong band reaches into its weak neighbours.
const HIGH_CUTS: [f64; 2] = [1_250.0, 14_000.0];
const LOW_CUT: f64 = 230.0;
/// What the gain of each band has to be so that a smooth spectrum comes out as strong as it is wanted in the
/// middle of the band. A fit found them, for crashes near and far, the wash, and the surf in the distance.
/// A crash 30 metres away and the surf in the distance come within about 2 dB of it from 60 Hz to 8 kHz. One
/// that is further away has up to 4 dB more of the highs, and the wash has more below 1 kHz, where the others
/// cover it.
const WEIGHTS: [f64; BANDS] = [7.33, 1.20, 2.11, 1.12, 2.37, 0.51, 10.2];
/// Below this frequency, in hertz, left and right have more and more in common.
const COMMON: f64 = 200.0;

/// The middle of each band, in hertz.
pub(super) fn middles() -> [f64; BANDS] {
    std::array::from_fn(|band| LOWEST * math::exp2(OCTAVES * (number(band) + 0.5)))
}

/// The power in each hertz in the middle of each band. In all, it is the mean of the squares of the samples.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Powers {
    /// All that is heard on the left and on the right.
    pub(super) sides: [[f64; BANDS]; 2],
    /// The part of it on each side that sets both sides apart.
    pub(super) apart: [f64; BANDS],
}

/// Two noises that all waves share, and one row of filters for each.
///
/// Many independent noises with the same spectrum add up to one noise whose power is the sum of theirs. So
/// it takes one row of filters, however many waves there are, and only the gains behind it move. Nothing can
/// leap or ring.
#[derive(Debug, Clone)]
pub(super) struct Bands<S> {
    step: ControlStep,
    /// The gain of each band for a power of 1 in each hertz.
    weights: [f64; BANDS],
    /// How much of what sets the sides apart is left in each band.
    apart: [f64; BANDS],
    /// How far each filter follows with a sample.
    follows: [S; EDGES],
    cuts: [S; 3],
    /// The gains behind the filters at both ends of the control step: those of the noise that both sides
    /// share, on the left and on the right, and those of the one that sets them apart.
    ends: [[[S; EDGES]; 3]; 2],
    /// For each noise.
    states: [States<S>; 2],
    /// Memory for how far each sample is on the way through the control step.
    places: Box<[S]>,
}

/// What the filters of one noise hold.
#[derive(Debug, Clone, Copy)]
struct States<S> {
    cuts: [S; 3],
    /// Each band has two simple low-passes in a row on both sides.
    first: [S; EDGES],
    second: [S; EDGES],
}

impl<S: Sample> States<S> {
    const REST: Self = Self {
        cuts: [S::ZERO; 3],
        first: [S::ZERO; EDGES],
        second: [S::ZERO; EDGES],
    };

    #[inline]
    fn next(&mut self, white: S, cuts: &[S; 3], follows: &[S; EDGES]) -> [S; EDGES] {
        let [dark, darker, rumble] = &mut self.cuts;
        *dark += (white - *dark) * cuts[0];
        *darker += (*dark - *darker) * cuts[1];
        *rumble += (*darker - *rumble) * cuts[2];
        let sound = *darker - *rumble;
        self.first = std::array::from_fn(|edge| {
            self.first[edge] + (sound - self.first[edge]) * follows[edge]
        });
        self.second = std::array::from_fn(|edge| {
            self.second[edge] + (self.first[edge] - self.second[edge]) * follows[edge]
        });
        self.second
    }
}

impl<S: Sample> Bands<S> {
    pub(super) fn new(rate: SampleRate, step: ControlStep) -> Self {
        let hz = f64::from(rate.hz());
        // How far a simple low-pass follows with a sample if it leaves half of the power at its frequency, as
        // an analog one does, or at half the rate if that is lower.
        let follows = |hertz: f64| {
            let turn = 1.0 - math::cos(math::min(TAU * hertz / hz, PI));
            S::from_f64((turn * turn + 2.0 * turn).sqrt() - turn)
        };
        // White noise that is even from -1 to 1 has a power of a third, up to half the rate.
        let even = (1.5 * hz).sqrt();
        Self {
            step,
            weights: WEIGHTS.map(|weight| weight * even),
            apart: middles().map(|hertz| hertz * hertz / (hertz * hertz + COMMON * COMMON)),
            follows: std::array::from_fn(|edge| {
                follows(LOWEST * math::exp2(OCTAVES * number(edge)))
            }),
            cuts: [HIGH_CUTS[0], HIGH_CUTS[1], LOW_CUT].map(follows),
            ends: [[[S::ZERO; EDGES]; 3]; 2],
            states: [States::REST; 2],
            places: vec![S::ZERO; step.samples()].into(),
        }
    }

    /// Begins a control step that leads to these powers behind a gain. `width` says how much of what sets the
    /// sides apart is heard, from 0 to 1. Each side stays as loud.
    pub(super) fn begin(&mut self, powers: &Powers, gain: f64, width: f64) {
        let apart: [f64; BANDS] =
            std::array::from_fn(|band| powers.apart[band] * self.apart[band] * width * width);
        let gains = |power: &dyn Fn(usize) -> f64| {
            let gains: [f64; BANDS] =
                std::array::from_fn(|band| gain * self.weights[band] * power(band).sqrt());
            // A band is what one filter lets pass and the one below it does not.
            std::array::from_fn(|edge| {
                let below = if edge > 0 { gains[edge - 1] } else { 0.0 };
                let above = if edge < BANDS { gains[edge] } else { 0.0 };
                S::from_f64(below - above)
            })
        };
        let [left, right] = powers.sides;
        let now = [
            gains(&|band| left[band] - apart[band]),
            gains(&|band| right[band] - apart[band]),
            gains(&|band| apart[band]),
        ];
        self.ends = [self.ends[1], now];
        if self.is_silent() {
            // Nothing after a silence tells what was heard before.
            self.states = [States::REST; 2];
        }
    }

    /// Whether nothing is heard in this control step.
    pub(super) fn is_silent(&self) -> bool {
        self.ends == [[[S::ZERO; EDGES]; 3]; 2]
    }

    /// Writes a stretch that begins at sample `first` of the control step. The noise follows from the chance
    /// and from `sample`, which is the number of the first one from the start.
    pub(super) fn process(
        &mut self,
        chance: Chance,
        sample: u64,
        first: usize,
        [left, right]: [&mut [S]; 2],
    ) {
        let [from, to] = &self.ends;
        let way: [[S; EDGES]; 3] = std::array::from_fn(|part| {
            std::array::from_fn(|edge| to[part][edge] - from[part][edge])
        });
        let places = &mut self.places[..left.len()];
        Line::new(S::ZERO, S::ONE, self.step).write(first, places);
        let sounds = left.iter_mut().zip(right).zip(&*places).zip(sample..);
        for (((left, right), place), sample) in sounds {
            let whites = white(chance.of(sample)).map(S::from_f64);
            let [common, own] = &mut self.states;
            let common = common.next(whites[0], &self.cuts, &self.follows);
            let own = own.next(whites[1], &self.cuts, &self.follows);
            let sum = |part: usize, noise: &[S; EDGES]| {
                let heard: [S; EDGES] = std::array::from_fn(|edge| {
                    (from[part][edge] + way[part][edge] * *place) * noise[edge]
                });
                let halves: [S; EDGES / 2] =
                    std::array::from_fn(|edge| heard[edge] + heard[edge + EDGES / 2]);
                (halves[0] + halves[1]) + (halves[2] + halves[3])
            };
            let apart = sum(2, &own);
            *left = sum(0, &common) + apart;
            *right = sum(1, &common) - apart;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_spectrum_comes_out_as_it_is_wanted() {
        const HZ: u32 = 48_000;

        let rate = SampleRate::new(HZ).expect("a valid rate");
        let mut bands = Bands::<f64>::new(rate, ControlStep::for_rate(rate));
        // 3 dB less in each hertz with every octave, on the left alone.
        let wanted = middles().map(|hertz| 1.0 / hertz);
        let powers = Powers {
            sides: [wanted, [0.0; BANDS]],
            apart: [0.0; BANDS],
        };
        bands.begin(&powers, 1.0, 1.0);
        let [_, [levels, right, apart]] = bands.ends;
        assert_eq!([right, apart], [[0.0; EDGES]; 2]);
        // What comes of a single sample shows what the filters do with each frequency.
        let mut states = States::REST;
        let sounds: Vec<f64> = (0..1 << 14)
            .map(|sample| {
                let one = if sample == 0 { 1.0 } else { 0.0 };
                let heard = states.next(one, &bands.cuts, &bands.follows);
                heard
                    .iter()
                    .zip(levels)
                    .map(|(heard, level)| heard * level)
                    .sum()
            })
            .collect();
        for (hertz, wanted) in middles().into_iter().zip(wanted) {
            let turn = TAU * hertz / f64::from(HZ);
            let part = |wave: fn(f64) -> f64| {
                let sounds = sounds.iter().enumerate();
                sounds
                    .map(|(place, sound)| sound * wave(turn * number(place)))
                    .sum::<f64>()
            };
            let (real, imaginary) = (part(math::cos), part(math::sin));
            let power = (real * real + imaginary * imaginary) / (1.5 * f64::from(HZ));
            let away = 10.0 * math::log10(power / wanted);
            assert!(away.abs() < 2.5, "{hertz} Hz: {away} dB");
        }
    }
}

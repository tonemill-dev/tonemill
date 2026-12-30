//! The tables of the waves, which all synthesizers share.

use std::f64::consts::TAU;
use std::sync::Arc;

use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use super::Waveform;
use crate::tools::{Factor, Harmonic, TableChoice, Wave, number};

/// The harmonics that are known of each wave, from the first one on.
const KNOWN: usize = 32;

/// A wave, as tables and as what they are made of.
#[derive(Debug)]
pub(super) struct Cycle<S> {
    pub(super) tables: Wave<S>,
    harmonics: Harmonics,
}

/// What is known of a wave without its tables.
#[derive(Debug, Clone, Copy)]
pub(super) struct Harmonics {
    first: [Harmonic; KNOWN],
    /// The mean of the squares, with all harmonics.
    power: f64,
}

impl Harmonics {
    fn new(harmonics: impl Iterator<Item = Harmonic>) -> Self {
        let mut first = [Harmonic::default(); KNOWN];
        let mut power = 0.0;
        for (place, harmonic) in harmonics.enumerate() {
            let Harmonic { cosine, sine } = harmonic;
            power += f64::midpoint(cosine * cosine, sine * sine);
            if let Some(first) = first.get_mut(place) {
                *first = harmonic;
            }
        }
        Self { first, power }
    }

    /// Those of a pulse with this width, from those of a saw.
    fn pulse(&self, width: f64) -> Self {
        let (sine, cosine) = (math::sin(TAU * width), math::cos(TAU * width));
        // By how much the saw that is taken away is turned.
        let (mut up, mut across) = (0.0, 1.0);
        let first = self.first.map(|Harmonic { sine: level, .. }| {
            (up, across) = (up * cosine + across * sine, across * cosine - up * sine);
            Harmonic {
                cosine: level * up,
                sine: level * (1.0 - across),
            }
        });
        Self {
            first,
            power: 4.0 * width * (1.0 - width),
        }
    }

    /// Both of these, each with its share.
    pub(super) fn mixed([one, other]: [Self; 2], shares: [f64; 2]) -> Self {
        let of = |one: f64, other: f64| shares[0] * one + shares[1] * other;
        Self {
            first: std::array::from_fn(|place| {
                let (one, other) = (one.first[place], other.first[place]);
                Harmonic {
                    cosine: of(one.cosine, other.cosine),
                    sine: of(one.sine, other.sine),
                }
            }),
            ..one
        }
    }

    /// What the wave adds up to until a phase, in cycles.
    pub(super) fn sum(&self, phase: f64) -> f64 {
        let parts = self.first.iter().zip(1_u8..).map(|(harmonic, n)| {
            let turn = TAU * f64::from(n);
            let (sine, cosine) = (math::sin(turn * phase), math::cos(turn * phase));
            (harmonic.cosine * sine - harmonic.sine * cosine) / turn
        });
        parts.sum()
    }

    /// How alike two waves are, from 0 to 1. Those that would take away from each other count as
    /// waves that have nothing in common.
    fn likeness(&self, other: &Self) -> f64 {
        let shared = |one: &Self, other: &Self| -> f64 {
            let pairs = one.first.iter().zip(&other.first);
            pairs
                .map(|(one, other)| one.cosine * other.cosine + one.sine * other.sine)
                .sum()
        };
        // Against the harmonics that are known, so that the same wave twice is alike.
        let whole = (shared(self, self) * shared(other, other)).sqrt();
        if whole == 0.0 {
            return 0.0;
        }
        math::max(shared(self, other) / whole, 0.0)
    }
}

/// How much of each of the two waves an oscillator plays at a position between them.
///
/// The harmonics of one go over into those of the other in lines. All together stay as strong as
/// those of the wave that is its `own`.
pub(super) fn mix(waves: &[Harmonics; 2], own: usize, position: f64) -> [f64; 2] {
    let ways = [1.0 - position, position];
    let likeness = waves[0].likeness(&waves[1]);
    // Of two waves that are equally strong.
    let power = ways[0] * ways[0] + ways[1] * ways[1] + 2.0 * ways[0] * ways[1] * likeness;
    [0, 1].map(|wave: usize| ways[wave] * (waves[own].power / (waves[wave].power * power)).sqrt())
}

/// The waves that oscillators can play as their own.
pub(super) type OwnWaves<S> = [Option<Arc<Cycle<S>>>; 2];

/// The built-in waves for one sample rate. A pulse is read from those of the saw.
#[derive(Debug)]
pub(super) struct Waves<S> {
    saw: Cycle<S>,
    triangle: Cycle<S>,
    sine: Cycle<S>,
}

impl<S: Sample> Waves<S> {
    fn new(rate: SampleRate) -> Self {
        /// More of them add nothing to the power.
        const MANY: usize = 4_096;

        let cycle = |tables, harmonic: fn(usize) -> Harmonic, count| Cycle {
            tables,
            harmonics: Harmonics::new((1..=count).map(harmonic)),
        };
        let sine = |_| Harmonic {
            cosine: 0.0,
            sine: 1.0,
        };
        Self {
            saw: cycle(Wave::saw(rate), Harmonic::of_saw, MANY),
            triangle: cycle(Wave::triangle(rate), Harmonic::of_triangle, MANY),
            sine: cycle(Wave::sine(rate), sine, 1),
        }
    }

    /// The tables of a waveform, and what is in them. An own one that is missing is a sine.
    pub(super) fn of<'a>(&'a self, waveform: Waveform, own: Option<&'a Cycle<S>>) -> &'a Cycle<S> {
        match waveform {
            Waveform::Saw | Waveform::Pulse => &self.saw,
            Waveform::Triangle => &self.triangle,
            Waveform::Sine => &self.sine,
            Waveform::Own => own.unwrap_or(&self.sine),
        }
    }

    /// The harmonics of a waveform, for a pulse at this width.
    pub(super) fn harmonics(
        &self,
        waveform: Waveform,
        own: Option<&Cycle<S>>,
        width: f64,
    ) -> Harmonics {
        let harmonics = self.of(waveform, own).harmonics;
        if waveform == Waveform::Pulse {
            harmonics.pulse(width)
        } else {
            harmonics
        }
    }
}

/// The waves of all rates and sample types in use.
#[derive(Debug, Default, Clone)]
pub(super) struct Library(crate::common::Library);

impl Library {
    pub(super) fn waves<S: Sample>(&self, rate: SampleRate) -> Arc<Waves<S>> {
        self.0.get(rate, || Waves::new(rate))
    }
}

/// The wave with harmonics of these levels, whose highest point is as high as that of the others.
///
/// # Errors
///
/// What is wrong with the levels.
pub(super) fn own<S: Sample>(levels: &[f64], rate: SampleRate) -> Result<Cycle<S>, String> {
    const POINTS: u16 = 4_096;

    if let Some(index) = levels.iter().position(|level| !level.is_finite()) {
        let level = levels[index];
        return Err(format!("harmonic {} has the level {level}", index + 1));
    }
    let largest = levels
        .iter()
        .fold(0.0, |most, level| math::max(most, level.abs()));
    if largest == 0.0 {
        return Err("no harmonic has a level".to_owned());
    }
    let harmonics = |scale: f64| -> Vec<_> {
        let harmonic = |level: &f64| Harmonic {
            cosine: 0.0,
            sine: level * scale,
        };
        levels.iter().map(harmonic).collect()
    };
    let wave = |scale: f64| {
        Wave::<S>::from_harmonics(&harmonics(scale), rate)
            .ok_or("the levels are too small to be scaled up")
    };
    let scale = 1.0 / largest / number(levels.len());
    let first = wave(scale)?;
    // With all of its harmonics.
    let step = ControlStep::for_rate(rate);
    let lowest = 1.0 / f64::from(rate.hz());
    let line = TableChoice::new(Factor::X2, rate, step).follow(Line::new(lowest, lowest, step));
    let phases: Vec<u32> = (0..POINTS).map(|point| u32::from(point) << 20).collect();
    let mut points = vec![S::ZERO; phases.len()];
    first.read(line, 0, &phases, &mut points);
    let peak = points
        .iter()
        .fold(0.0, |peak, point| math::max(peak, (*point).into().abs()));
    if peak == 0.0 {
        return Err("no harmonic is low enough to be heard".to_owned());
    }
    let scale = scale / peak;
    Ok(Cycle {
        tables: wave(scale)?,
        harmonics: Harmonics::new(harmonics(scale).into_iter()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waves take a while to compute and megabytes to hold, so there is one copy for all synthesizers,
    /// also for one that comes back after the last one has gone.
    #[test]
    fn the_waves_stay_for_as_long_as_the_node_type() {
        let library = Library::default();
        let [one, other] = [44_100, 48_000].map(|hz| SampleRate::new(hz).expect("a valid rate"));
        let first = library.waves::<f32>(one);
        assert!(Arc::ptr_eq(&first, &library.clone().waves(one)));
        assert!(!Arc::ptr_eq(&first, &library.waves(other)));
        let waves = Arc::downgrade(&first);
        drop(first);
        assert!(waves.upgrade().is_some());
        drop(library);
        assert!(waves.upgrade().is_none());
    }
}

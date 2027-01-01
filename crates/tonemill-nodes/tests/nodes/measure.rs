//! Measuring what only nodes do to a sound.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use tonemill_core::{ControlStep, math};
use tonemill_nodes::tools::{Band, Filter, FilterKind, MovingBand};

use crate::support::{db, number, rate, spectrum};

/// The strongest tone more than 1 kHz away from the one in this bin, in decibels against it, in a
/// part of a sound that may begin and end anywhere. What is closer belongs to the movement of a
/// gain or a filter.
pub(crate) fn far_tones(sound: &[f64], hz: u32, tone: usize) -> f64 {
    let samples = number(sound.len());
    let windowed = sound.iter().enumerate().map(|(place, sample)| {
        let turn = |times: f64| math::cos(times * TAU * (number(place) + 0.5) / samples);
        // Blackman and Harris.
        sample * (0.358_75 - 0.488_29 * turn(1.0) + 0.141_28 * turn(2.0) - 0.011_68 * turn(3.0))
    });
    let spectrum = spectrum(&windowed.collect::<Vec<_>>());
    let near = 1_000.0 / f64::from(hz) * samples;
    let far = spectrum.iter().enumerate().take(sound.len() * 9 / 20);
    let far = far.filter(|(bin, _)| number(bin.abs_diff(tone)) > near);
    db(far.map(|(_, level)| *level).fold(0.0, math::max) / spectrum[tone])
}

/// A soft low sound: 110 and 331 Hz, with a peak of -4.5 dB.
pub(crate) fn pad(hz: u32, samples: usize) -> Vec<f64> {
    let wave = |hertz: f64, phase: f64, place: usize| {
        math::sin(TAU * hertz * number(place) / f64::from(hz) + phase)
    };
    let sound =
        (0..samples).map(|place| 0.4 * wave(110.0, 0.0, place) + 0.2 * wave(331.0, 1.0, place));
    sound.collect()
}

/// The highest peak above 4 kHz from a sample on, in decibels. In the [`pad`] there is nothing, so
/// it is what is heard of a step: a tick.
pub(crate) fn tick(sound: &[f64], hz: u32, from: usize) -> f64 {
    let mut highs = sound.to_vec();
    // The poles of a Butterworth filter of sixth order.
    for q in [0.517_638, FRAC_1_SQRT_2, 1.931_852] {
        let band = Band {
            kind: FilterKind::LowCut,
            hertz: 4_000.0,
            q,
            gain: 0.0,
        };
        let band = MovingBand::new(band, rate(hz), ControlStep::for_rate(rate(hz)));
        Filter::new(1).process(band.line(), 0, [&mut highs[..]]);
    }
    let highest = highs[from..].iter().map(|one| one.abs());
    db(highest.fold(0.0, math::max))
}

/// The power of each line between two pitches in hertz, in the first part of a sound that has a power of two
/// samples.
pub(crate) fn lines(sound: &[f64], hz: u32, [low, high]: [f64; 2]) -> Vec<f64> {
    let sound = &sound[..1 << sound.len().ilog2()];
    let samples = number(sound.len());
    let windowed = sound.iter().enumerate().map(|(place, sample)| {
        let window = 0.5 - 0.5 * math::cos(TAU * (number(place) + 0.5) / samples);
        sample * window
    });
    let levels = spectrum(&windowed.collect::<Vec<_>>());
    let hertz = f64::from(hz) / samples;
    let within = (0..).zip(levels).filter(|(bin, _)| {
        let here = f64::from(*bin) * hertz;
        (low..high).contains(&here)
    });
    within.map(|(_, level)| level * level).collect()
}

/// How the power of a sound is spread over the pitches.
pub(crate) struct Powers {
    /// The power around each multiple of `apart`, in hertz.
    lines: Vec<f64>,
    apart: f64,
}

impl Powers {
    const LENGTH: usize = 1 << 14;

    pub(crate) fn new(sound: &[f64], hz: u32) -> Self {
        Self::of(sound.chunks_exact(Self::LENGTH), hz)
    }

    /// For sound with rare loud moments: the stretches overlap, so that each moment counts as much, wherever it falls.
    pub(crate) fn overlapping(sound: &[f64], hz: u32) -> Self {
        let parts = sound.windows(Self::LENGTH);
        Self::of(parts.step_by(Self::LENGTH / 4), hz)
    }

    fn of<'a>(parts: impl ExactSizeIterator<Item = &'a [f64]>, hz: u32) -> Self {
        const LENGTH: usize = Powers::LENGTH;

        // The window leaves 3/8 of the power, and a line stands for that of a sine.
        let share = 1.0 / (0.75 * number(parts.len()));
        let mut powers = vec![0.0; LENGTH / 2 + 1];
        for part in parts {
            // It keeps strong lows out of the highs.
            let window = part.iter().enumerate().map(|(place, sample)| {
                let sine = math::sin(PI * number(place) / number(LENGTH));
                sample * sine * sine
            });
            let lines = spectrum(&window.collect::<Vec<_>>());
            for (power, line) in powers.iter_mut().zip(lines) {
                *power += share * line * line;
            }
        }
        Self {
            lines: powers,
            apart: f64::from(hz) / number(LENGTH),
        }
    }

    /// The power between two pitches in hertz, and the width in hertz of the lines that hold it.
    pub(crate) fn between(&self, [low, high]: [f64; 2]) -> (f64, f64) {
        let lines = self.lines.iter().enumerate();
        let lines = lines.filter(|(line, _)| (low..high).contains(&(number(*line) * self.apart)));
        let powers: Vec<_> = lines.map(|(_, power)| power).collect();
        assert!(!powers.is_empty(), "no line from {low} to {high} Hz");
        // Each stands for the hertz around it, and a narrow band has one more or one less than fit into it.
        let hertz = number(powers.len()) * self.apart;
        (powers.into_iter().sum(), hertz)
    }

    /// The mean power of a hertz between two pitches, in decibels.
    pub(crate) fn density(&self, ends: [f64; 2]) -> f64 {
        let (power, hertz) = self.between(ends);
        0.5 * db(power / hertz)
    }
}

/// The loudness of a channel by ITU-R BS.1770, but without its gate, against a sine of 1 kHz at full scale.
pub(crate) fn loudness(sound: &[f64], hz: u32) -> f64 {
    // It gives its two filters as numbers for 48 kHz. These are the analog ones behind them.
    let filter = |hertz: f64, q: f64, zeros: fn(f64, f64) -> [f64; 3]| {
        let tangent = math::tan(PI * hertz / f64::from(hz));
        let square = tangent * tangent;
        let whole = 1.0 + tangent / q + square;
        let poles = [2.0 * (square - 1.0), 1.0 - tangent / q + square];
        let zeros = zeros(tangent / q, square).map(|zero| zero / whole);
        (zeros, poles.map(|pole| pole / whole))
    };
    let shelf = filter(1_681.974, 0.707_175, |tangent, square| {
        // It lifts the highs by 4 dB, and in its middle by nearly half of that.
        let (high, middle) = (1.584_865, 1.258_721);
        let around = middle * tangent;
        [
            high + around + square,
            2.0 * (square - high),
            high - around + square,
        ]
    });
    let cut = filter(38.135, 0.500_327, |tangent, square| {
        // At the 48 kHz of the recommendation it is not brought down to 1.
        let whole = 1.0 + tangent + square;
        [whole, -2.0 * whole, whole]
    });
    let filters = [shelf, cut];
    let mut sound = sound.to_vec();
    for (zeros, poles) in filters {
        let (mut came, mut went) = ([0.0; 2], [0.0; 2]);
        for sample in &mut sound {
            let passed = zeros[0] * *sample + zeros[1] * came[0] + zeros[2] * came[1]
                - poles[0] * went[0]
                - poles[1] * went[1];
            came = [*sample, came[0]];
            went = [passed, went[0]];
            *sample = passed;
        }
    }
    let power = sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len());
    // At 1 kHz these filters give 0.691 dB, and a sine has half the power of its peak.
    0.5 * db(2.0 * power) - 0.691
}

/// How much of one sound is in another, from -1 to 1.
pub(crate) fn likeness(one: &[f64], other: &[f64]) -> f64 {
    let product = |one: &[f64], other: &[f64]| -> f64 {
        one.iter().zip(other).map(|(one, other)| one * other).sum()
    };
    product(one, other) / (product(one, one) * product(other, other)).sqrt()
}

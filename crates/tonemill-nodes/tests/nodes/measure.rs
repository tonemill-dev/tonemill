//! Measuring what only nodes do to a sound.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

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

//! Test sounds, and measuring what became of them.

use std::f64::consts::TAU;

use tonemill_core::{ControlStep, Sample, SampleRate, math};

pub(crate) const STEP: usize = 32;

pub(crate) fn step() -> ControlStep {
    ControlStep::new(STEP).expect("a power of two")
}

pub(crate) fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).expect("a valid rate")
}

pub(crate) fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).expect("a small number"))
}

/// The bin of a spectrum over so many samples that lies closest to a part of the sample rate. It is
/// odd, so that harmonics that fold back land beside the true ones.
pub(crate) fn bin(part: f64, samples: usize) -> usize {
    (0..samples / 2)
        .filter(|bin| bin % 2 == 1)
        .min_by(|a, b| {
            let distance = |bin: usize| (number(bin) / number(samples) - part).abs();
            distance(*a).total_cmp(&distance(*b))
        })
        .expect("a bin")
}

/// A sine that has whole cycles in so many samples.
pub(crate) fn sine(bin: usize, samples: usize, place: usize) -> f64 {
    math::sin(TAU * number(bin * place % samples) / number(samples))
}

/// Noise at up to full scale, always the same.
pub(crate) fn noise<S: Sample>(samples: usize) -> Vec<S> {
    let mut state = 1_u32;
    let next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        S::from_f64(f64::from(state) / f64::from(u32::MAX) * 2.0 - 1.0)
    };
    std::iter::repeat_with(next).take(samples).collect()
}

/// A level in decibels.
pub(crate) fn db(gain: f64) -> f64 {
    // It would count as silence.
    assert!(!gain.is_nan(), "a level that is no number");
    math::gain_to_db(math::max(gain, 1e-15))
}

/// The peaks of the sines that add up to this sound, as many of them as fit into half of its
/// length, which has to be a power of two.
pub(crate) fn spectrum(sound: &[f64]) -> Vec<f64> {
    assert!(sound.len().is_power_of_two(), "{} samples", sound.len());
    let scale = 2.0 / number(sound.len());
    let waves = transform(sound.iter().map(|sample| (*sample, 0.0)).collect());
    let half = waves.into_iter().take(sound.len() / 2);
    half.map(|(real, imaginary)| (real * real + imaginary * imaginary).sqrt() * scale)
        .collect()
}

/// A Fourier transform of a power of two.
fn transform(sound: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let samples = sound.len();
    if samples == 1 {
        return sound;
    }
    let half = |offset| transform(sound.iter().skip(offset).step_by(2).copied().collect());
    let (even, odd) = (half(0), half(1));
    let mut waves = vec![(0.0, 0.0); samples];
    for (place, (even, odd)) in even.into_iter().zip(odd).enumerate() {
        let angle = -TAU * number(place) / number(samples);
        let (cos, sin) = (math::cos(angle), math::sin(angle));
        let turned = (odd.0 * cos - odd.1 * sin, odd.0 * sin + odd.1 * cos);
        waves[place] = (even.0 + turned.0, even.1 + turned.1);
        waves[place + samples / 2] = (even.0 - turned.0, even.1 - turned.1);
    }
    waves
}

/// The strongest false tone below 0.9 of Nyquist against the tone in this bin, in decibels. True
/// are only its harmonics, as long as they lie below Nyquist.
pub(crate) fn false_tones(sound: &[f64], tone: usize) -> f64 {
    false_tones_beside(sound, tone, tone)
}

/// The same for several tones, of which this one is the strongest. True are all multiples of the
/// highest bin of which they are multiples themselves.
pub(crate) fn false_tones_beside(sound: &[f64], tone: usize, common: usize) -> f64 {
    let spectrum = spectrum(sound);
    let highest = spectrum
        .iter()
        .enumerate()
        .take(sound.len() * 9 / 20)
        .filter(|(bin, _)| *bin > 0 && bin % common != 0)
        .fold(0.0, |highest, (_, level)| math::max(*level, highest));
    db(highest / spectrum[tone])
}

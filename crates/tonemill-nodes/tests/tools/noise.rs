//! How strong noise is, and what it has in common with other noise.

use std::f64::consts::PI;

use tonemill_core::chance::Chance;
use tonemill_core::{Sample, math};
use tonemill_nodes::tools::{Noise, NoiseColour};

use crate::support::{db, number, rate, spectrum};

fn sound<S: Sample>(seed: u64, colour: NoiseColour, hz: u32, samples: usize) -> Vec<S> {
    let mut sound = vec![S::ZERO; samples];
    Noise::new(Chance::new(seed), colour, rate(hz)).process(&mut sound);
    sound
}

/// The peaks of the sines in about a second of noise, under a window that keeps strong lows out of
/// the highs, and the pitch of each in hertz.
fn lines(colour: NoiseColour, hz: u32) -> Vec<(f64, f64)> {
    let samples = (hz as usize).next_power_of_two();
    // The first samples begin from silence.
    let sound = sound::<f64>(7, colour, hz, 2 * samples);
    let window = sound[samples..].iter().enumerate().map(|(place, sample)| {
        let sine = math::sin(PI * number(place) / number(samples));
        sample * sine * sine
    });
    let lines = spectrum(&window.collect::<Vec<_>>());
    let hertz = |bin| number(bin) * f64::from(hz) / number(samples);
    let lines = lines.into_iter().enumerate();
    lines.map(|(bin, line)| (hertz(bin), line)).collect()
}

/// Adds up the power from one pitch to another.
fn power(lines: &[(f64, f64)], from: f64, to: f64, weight: impl Fn(f64) -> f64) -> f64 {
    let lines = lines.iter().filter(|(hertz, _)| (from..to).contains(hertz));
    lines
        .map(|(hertz, line)| line * line * weight(*hertz))
        .sum()
}

#[test]
fn an_octave_is_as_strong_at_every_rate() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        let white = lines(NoiseColour::White, hz);
        let nyquist = f64::from(hz) / 2.0;
        for part in [1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0] {
            let (from, to) = (part * nyquist, 2.0 * part * nyquist);
            // The window leaves 3/8 of the power, and a sine has half of the square of its peak.
            let found = power(&white, from, to, |_| 0.5 * 8.0 / 3.0);
            // At 48 kHz it is even from -1 to 1. This has a power of 1/3, up to 24 kHz.
            let change = 0.5 * db(found / (from / 24_000.0 / 3.0));
            assert!(change.abs() < 0.5, "white at {hz}, {from} Hz: {change} dB");
        }

        // Of the same chance, which is in both. It falls by 3 dB in each octave from 20 Hz on, and
        // is as strong as white noise at 1 kHz.
        let pink = lines(NoiseColour::default(), hz);
        let mut from = 20.0;
        while from < 0.75 * nyquist {
            let to = 1.2 * from;
            let wanted = power(&white, from, to, |hertz| 1_000.0 / hertz);
            let change = 0.5 * db(power(&pink, from, to, |_| 1.0) / wanted);
            assert!(change.abs() < 0.3, "pink at {hz}, {from} Hz: {change} dB");
            from = to;
        }
        // Below that it becomes even, so that it takes little of the room of what is heard. Without
        // an end, the slope would give 400 here.
        let part = power(&pink, 1.0, 5.0, |_| 1.0) / power(&white, 1.0, 5.0, |_| 1.0);
        assert!((80.0..160.0).contains(&part), "pink at {hz}: {part}");

        // The same with 6 dB in each octave, where most of the power is around 40 Hz.
        let brown = lines(NoiseColour::Brown, hz);
        let mut from = 90.0;
        while from < 0.75 * nyquist {
            let to = 1.2 * from;
            let wanted = power(&white, from, to, |hertz| {
                (1_000.0 / hertz) * (1_000.0 / hertz)
            });
            let change = 0.5 * db(power(&brown, from, to, |_| 1.0) / wanted);
            assert!(change.abs() < 1.0, "brown at {hz}, {from} Hz: {change} dB");
            from = to;
        }
        let rumble = power(&brown, 0.0, 15.0, |_| 1.0) / power(&brown, 0.0, nyquist, |_| 1.0);
        assert!(rumble < 0.1, "brown at {hz}: {rumble}");
    }
}

/// How much of one sound is in another, from -1 to 1.
fn likeness(one: &[f64], other: &[f64]) -> f64 {
    let product = |one: &[f64], other: &[f64]| -> f64 {
        one.iter().zip(other).map(|(one, other)| one * other).sum()
    };
    product(one, other) / (product(one, one) * product(other, other)).sqrt()
}

#[test]
fn chance_is_all_that_noise_depends_on() {
    const SAMPLES: usize = 1 << 14;
    for colour in [NoiseColour::White, NoiseColour::Pink, NoiseColour::Brown] {
        let whole = sound::<f64>(5, colour, 48_000, 100);
        assert_eq!(whole, sound::<f64>(5, colour, 48_000, 100));
        for (double, single) in whole.iter().zip(sound::<f32>(5, colour, 48_000, 100)) {
            assert_eq!(f32::from_f64(*double).to_bits(), single.to_bits());
        }
    }
    // Neither neighbours among the seeds nor among the samples have anything in common.
    let white = |seed| sound::<f64>(seed, NoiseColour::White, 48_000, SAMPLES);
    let first = white(0);
    for seed in [1, 2, 3, 1 << 32, 1 << 63, u64::MAX, 0x9E37_79B9_7F4A_7C15] {
        let other = white(seed);
        // A seed may also give the same as another one a sample later.
        for (one, other) in [(0, 0), (0, 1), (1, 0)].map(|(a, b)| (&first[a..], &other[b..])) {
            let like = likeness(one, other);
            assert!(like.abs() < 0.03, "seed {seed}: {like}");
        }
    }
    for later in 1..64 {
        let like = likeness(&first[later..], &first);
        assert!(like.abs() < 0.035, "{later} samples later: {like}");
    }
    // Even from -1 to 1.
    for tenth in 0..10 {
        let from = number(tenth) / 5.0 - 1.0;
        let inside = first
            .iter()
            .filter(|sample| (from..from + 0.2).contains(*sample));
        let share = number(inside.count()) / number(SAMPLES);
        assert!((share - 0.1).abs() < 0.01, "{share} above {from}");
    }
}

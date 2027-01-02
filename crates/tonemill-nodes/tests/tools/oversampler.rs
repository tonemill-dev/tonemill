//! The oversampler alone, and with the curve that bends sound.

use std::f64::consts::TAU;

use tonemill_core::profile::Fidelity;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};
use tonemill_nodes::tools::{
    Bending, ChangeOversampler, Factor, Lowerer, Oversampler, PhaseResponse, Raiser, Side,
    SoftSaturation,
};

use crate::support::{STEP, bin, db, false_tones, noise, number, rate, sine, spectrum, step};

/// Every factor in both qualities, with its latency.
const ALL: [(Factor, Fidelity, usize); 10] = [
    (Factor::X2, Fidelity::Full, 79),
    (Factor::X4, Fidelity::Full, 86),
    (Factor::X8, Fidelity::Full, 88),
    (Factor::X16, Fidelity::Full, 88),
    (Factor::X32, Fidelity::Full, 89),
    (Factor::X2, Fidelity::Reduced, 63),
    (Factor::X4, Fidelity::Reduced, 69),
    (Factor::X8, Fidelity::Reduced, 71),
    (Factor::X16, Fidelity::Reduced, 71),
    (Factor::X32, Fidelity::Reduced, 72),
];

/// How far the level may be off, in decibels.
fn flatness(fidelity: Fidelity) -> f64 {
    match fidelity {
        Fidelity::Full => 0.0001,
        Fidelity::Reduced => 0.0005,
    }
}

/// Checks the answer to a single sample of 1: its delay, the same for every frequency because it is
/// the same forwards and backwards, and its level up to 20 kHz at 44.1 kHz.
fn check_answer(answer: &[f64], delay: usize, factor: usize, fidelity: Fidelity, what: &str) {
    for distance in 1..=delay {
        let (before, after) = (answer[delay - distance], answer[delay + distance]);
        assert!((before - after).abs() < 1e-12, "{what}: {distance} beside");
        assert!(before.abs() < answer[delay], "{what}: {distance} beside");
    }
    check_level(answer, factor, fidelity, what);
}

/// Checks the level of the answer to a single sample of 1 up to 20 kHz at 44.1 kHz.
fn check_level(answer: &[f64], factor: usize, fidelity: Fidelity, what: &str) {
    let highest = answer.len() * 200 / 441 / factor;
    for (bin, level) in spectrum(answer)
        .into_iter()
        .enumerate()
        .take(highest)
        .skip(1)
    {
        let level = db(level * number(answer.len()) / 2.0);
        assert!(
            level.abs() < flatness(fidelity),
            "{what}: {level} dB in {bin}"
        );
    }
}

#[test]
fn it_delays_by_whole_samples_and_changes_no_level() {
    for (factor, fidelity, latency) in ALL {
        let mut oversampler = Oversampler::<f64>::new(factor, fidelity, PhaseResponse::Linear);
        assert_eq!(oversampler.latency(), latency);
        for phase in [PhaseResponse::Linear, PhaseResponse::Minimum] {
            let oversampler = Oversampler::<f64>::new(factor, fidelity, phase);
            let without_one = Oversampler::<f64>::latency_with(factor, fidelity, phase);
            assert_eq!(without_one, oversampler.latency());
        }
        let mut sound = [0.0; 1024];
        sound[0] = 1.0;
        oversampler.process(&mut sound, |_, _| {});
        let what = format!("{factor:?} {fidelity:?}");
        check_answer(&sound, latency, 1, fidelity, &what);
    }
}

#[test]
fn each_way_alone_delays_by_whole_samples_too() {
    for (factor, fidelity, _) in ALL.into_iter().filter(|(factor, ..)| factor.get() <= 8) {
        let what = format!("{factor:?} {fidelity:?}");
        let times = factor.get();

        let mut raiser = Raiser::<f64>::new(factor, fidelity, PhaseResponse::Linear);
        let mut sound = [0.0; 512];
        sound[0] = 1.0;
        let mut higher = vec![0.0; sound.len() * times];
        raiser.process(&sound, &mut higher);
        // Raised sound has as many times more samples, and the same level.
        let answer: Vec<f64> = higher.iter().map(|sample| sample / number(times)).collect();
        check_answer(&answer, raiser.latency() * times, times, fidelity, &what);

        // The answer to a single raised sample appears in as many parts as there are places for it
        // in a sample of the lower rate.
        let mut answer = vec![0.0; higher.len()];
        let mut latency = 0;
        for offset in 0..times {
            let mut lowerer = Lowerer::<f64>::new(factor, fidelity, PhaseResponse::Linear);
            latency = lowerer.latency();
            higher.fill(0.0);
            higher[times - 1 - offset] = 1.0;
            lowerer.process(&higher, &mut sound);
            for (place, sample) in sound.iter().enumerate() {
                answer[place * times + offset] = *sample;
            }
        }
        // It is as if all of the raised samples had come later by one less than the factor.
        check_answer(&answer, latency * times + times - 1, times, fidelity, &what);
    }
}

/// How much later a frequency comes than it went in, from the answer to a single sample of 1. The
/// frequency is in parts of the rate, and the result in samples.
fn delay_at(answer: &[f64], frequency: f64) -> f64 {
    let (mut wave, mut slope) = ([0.0; 2], [0.0; 2]);
    for (place, sample) in answer.iter().enumerate() {
        let angle = TAU * frequency * number(place);
        for (part, turn) in [math::cos(angle), math::sin(angle)].into_iter().enumerate() {
            wave[part] += sample * turn;
            slope[part] += sample * turn * number(place);
        }
    }
    let power = wave[0] * wave[0] + wave[1] * wave[1];
    (wave[0] * slope[0] + wave[1] * slope[1]) / power
}

#[test]
fn minimum_phase_changes_no_level_and_hardly_delays() {
    for (factor, fidelity, _) in ALL {
        let times = factor.get();
        let what = format!("{factor:?} {fidelity:?}");
        let mut raiser = Raiser::<f64>::new(factor, fidelity, PhaseResponse::Minimum);
        let mut lowerer = Lowerer::<f64>::new(factor, fidelity, PhaseResponse::Minimum);
        let mut whole = Oversampler::<f64>::new(factor, fidelity, PhaseResponse::Minimum);
        let latencies = [raiser.latency(), lowerer.latency(), whole.latency()];
        assert_eq!(latencies, [0; 3], "{what}");

        let mut sound = [0.0; 1024];
        sound[0] = 1.0;
        let mut higher = vec![0.0; sound.len() * times];
        raiser.process(&sound, &mut higher);
        let mut answer = sound;
        whole.process(&mut answer, |_, _| {});
        lowerer.process(&higher, &mut sound);
        // With no delay to make up for, both ways alone are the same as both together.
        assert_eq!(sound, answer, "{what}");
        check_level(&answer, 1, fidelity, &what);
        for sample in &mut higher {
            *sample /= number(times);
        }
        check_level(&higher, times, fidelity, &what);

        // In samples: 0.05, 0.07 and 0.16 ms at 48 kHz.
        for (hertz, samples) in [(100.0, 2.55), (10_000.0, 3.2), (20_000.0, 7.6)] {
            let part = hertz / 48_000.0;
            let up = delay_at(&higher, part / number(times)) / number(times);
            let down = delay_at(&answer, part) - up;
            assert!(
                (0.0..samples).contains(&down),
                "{what}: {hertz} Hz {down} samples late on the way down"
            );
            assert!(
                (0.0..samples + 1.0).contains(&up),
                "{what}: {hertz} Hz {up} samples late on the way up"
            );
        }
    }
}

#[test]
fn with_minimum_phase_nothing_sounds_before_its_sample() {
    for (factor, fidelity, _) in ALL {
        const START: usize = 40;
        let mut raised = [0.0_f32; 64 * 32];
        let raised = &mut raised[..64 * factor.get()];
        raised[START * factor.get()..].fill(1.0);
        let mut sound = [0.0; 64];
        Lowerer::new(factor, fidelity, PhaseResponse::Minimum).process(raised, &mut sound);
        assert_eq!(sound[..START], [0.0; START], "{factor:?}");
        assert!(sound[START] > 0.0, "{factor:?}");
    }
}

#[test]
fn sound_close_to_the_largest_number_stays_finite_with_minimum_phase() {
    // Its first edge overshoots by almost a quarter.
    let loud = 0.75 * f32::MAX;
    for (factor, fidelity, _) in ALL {
        let raised = vec![loud; 512 * factor.get()];
        let mut sound = [0.0; 512];
        Lowerer::new(factor, fidelity, PhaseResponse::Minimum).process(&raised, &mut sound);
        assert!(sound.iter().all(|sample| sample.is_finite()), "{factor:?}");
        assert!((sound[511] / loud - 1.0).abs() < 1e-6, "{factor:?}");
    }
}

#[test]
fn raising_with_minimum_phase_leaves_no_mirror_images() {
    const SAMPLES: usize = 512;
    for (fidelity, limit) in [(Fidelity::Full, -124.0), (Fidelity::Reduced, -98.0)] {
        // Up to 20 kHz at 44.1 kHz.
        for part in [0.05, 0.25, 0.45] {
            let tone = bin(part, SAMPLES);
            let sound: Vec<f64> = (0..2 * SAMPLES)
                .map(|place| sine(tone, SAMPLES, place))
                .collect();
            let mut raised = vec![0.0; sound.len() * 32];
            Raiser::new(Factor::X32, fidelity, PhaseResponse::Minimum).process(&sound, &mut raised);
            let mut lines = spectrum(&raised[SAMPLES * 32..]);
            lines[tone] = 0.0;
            let level = db(lines.into_iter().fold(0.0, math::max));
            assert!(level < limit, "{fidelity:?} {part}: {level} dB");
        }
    }
}

#[test]
fn lowering_takes_away_what_would_fold_below_20_khz() {
    use PhaseResponse::{Linear, Minimum};
    for (factor, fidelity, phase, limit) in [
        (Factor::X8, Fidelity::Full, Linear, -118.0),
        (Factor::X4, Fidelity::Reduced, Linear, -97.0),
        (Factor::X2, Fidelity::Full, Minimum, -129.0),
        (Factor::X8, Fidelity::Full, Minimum, -124.0),
        (Factor::X8, Fidelity::Reduced, Minimum, -98.0),
    ] {
        const SAMPLES: usize = 512;
        let times = factor.get();
        // From 24.1 kHz at 44.1 kHz up to the Nyquist frequency of the raised rate.
        for part in [0.5468, 0.6, 0.77, 1.0, 1.3, 1.51, 1.9] {
            let tone = bin(part / number(times), SAMPLES * times);
            let raised: Vec<f64> = (0..2 * SAMPLES * times)
                .map(|place| sine(tone, SAMPLES * times, place))
                .collect();
            let mut sound = [0.0; 2 * SAMPLES];
            Lowerer::new(factor, fidelity, phase).process(&raised, &mut sound);
            let below = spectrum(&sound[SAMPLES..]);
            let highest = below
                .iter()
                .take(SAMPLES * 200 / 441)
                .copied()
                .fold(0.0, math::max);
            assert!(
                db(highest) < limit,
                "{factor:?} {phase:?} {part}: {} dB",
                db(highest)
            );
        }
    }
}

#[test]
fn a_second_sound_lines_up_with_the_raised_one() {
    let sound = noise::<f64>(300);
    for (factor, fidelity, _) in ALL {
        for phase in [PhaseResponse::Linear, PhaseResponse::Minimum] {
            let mut oversampler = Oversampler::new(factor, fidelity, phase);
            let mut side = Side::new(factor, fidelity, phase);
            let mut raised_side = vec![0.0; sound.len() * factor.get()];
            side.process(&sound, &mut raised_side);
            oversampler.process(&mut sound.clone(), |place, raised| {
                assert_eq!(*raised, raised_side[place..place + raised.len()]);
            });
        }
    }
}

/// Bends sound with a drive and a level that stand still.
fn saturate<S: Sample>(
    sound: &mut [S],
    factor: Factor,
    fidelity: Fidelity,
    drive: f64,
    level: f64,
) {
    let step = ControlStep::new(32).expect("a power of two");
    let still = |value: f64| Line::new(S::from_f64(value), S::from_f64(value), step);
    let mut saturation = SoftSaturation::default();
    ChangeOversampler::new(factor, fidelity, SoftSaturation::<S>::LATE).process(
        sound,
        |place, raised| {
            saturation.change(raised, still(drive), still(level), place);
        },
    );
}

/// The spectrum of a sine at full scale that was bent, and the place of the sine in it.
fn bent_sine<S: Sample>(
    factor: Factor,
    fidelity: Fidelity,
    drive: f64,
    part: f64,
) -> (Vec<f64>, usize) {
    const SAMPLES: usize = 4096;
    let tone = bin(part, SAMPLES);
    let mut sound: Vec<S> = (0..SAMPLES + 256)
        .map(|place| S::from_f64(sine(tone, SAMPLES, place)))
        .collect();
    saturate(&mut sound, factor, fidelity, drive, 1.0);
    let sound = sound[256..].iter().map(|sample| (*sample).into()).collect();
    (sound, tone)
}

/// Sines in hertz, up to 20 kHz. The worst ones for each drive are among them.
const TONES: [f64; 5] = [2_500.0, 8_975.0, 14_949.0, 19_384.0, 19_630.0];

#[test]
fn saturation_leaves_no_false_tones() {
    let level = |(sound, tone): (Vec<f64>, usize)| false_tones(&sound, tone);
    for rate in [44_100.0, 48_000.0] {
        for tone in TONES {
            for drive in [1.0, 16.0] {
                let level = level(bent_sine::<f32>(
                    Factor::X32,
                    Fidelity::Full,
                    drive,
                    tone / rate,
                ));
                assert!(level < -100.0, "{tone} Hz driven {drive} times: {level} dB");
            }
            let level = level(bent_sine::<f32>(
                Factor::X4,
                Fidelity::Reduced,
                1.0,
                tone / rate,
            ));
            assert!(level < -88.0, "{tone} Hz in draft: {level} dB");
        }
    }
    let level = level(bent_sine::<f64>(
        Factor::X32,
        Fidelity::Full,
        4.0,
        19_384.0 / 44_100.0,
    ));
    assert!(level < -120.0, "in f64: {level} dB");
}

#[test]
fn a_bent_sine_has_the_level_that_the_curve_gives() {
    for (factor, fidelity, limit) in [
        (Factor::X32, Fidelity::Full, 0.02),
        (Factor::X4, Fidelity::Reduced, 0.6),
    ] {
        for drive in [1.0, 4.0, 16.0] {
            // The first harmonic of the curve, as the mean over one cycle.
            let places = 1000;
            let expected = (0..places)
                .map(|place| {
                    let wave = sine(1, places, place);
                    let driven = drive * wave;
                    2.0 * wave * driven / (1.0 + driven * driven).sqrt() / number(places)
                })
                .sum::<f64>();
            for tone in [1_000.0, 10_000.0, 20_000.0] {
                let (sound, tone) = bent_sine::<f64>(factor, fidelity, drive, tone / 44_100.0);
                let error = db(spectrum(&sound)[tone] / expected);
                assert!(
                    error.abs() < limit,
                    "{factor:?} {tone} driven {drive} times: {error} dB"
                );
            }
        }
    }
}

#[test]
fn drive_raises_nothing_above_the_range_of_the_filters() {
    for (factor, fidelity) in [
        (Factor::X32, Fidelity::Full),
        (Factor::X4, Fidelity::Reduced),
    ] {
        for part in [0.46, 0.47, 0.48, 0.49, 0.4999] {
            let (sound, tone) = bent_sine::<f64>(factor, fidelity, 16.0, part);
            let level = db(spectrum(&sound)[tone]);
            // It came at 0 dB, and the curve gives 2 dB.
            assert!(
                (-0.1..2.7).contains(&level),
                "{factor:?} {part}: {level} dB"
            );
        }
    }
}

#[test]
fn saturation_bends_along_its_curve() {
    // Steady sound is the same at every rate.
    for sound in [-20.0, -1.0, 0.001, 0.5, 3.0] {
        for (drive, level) in [(1.0, 1.0), (5.0, 0.5)] {
            let mut bent = [sound; 512];
            saturate(&mut bent, Factor::X2, Fidelity::Full, drive, level);
            let expected = level * drive * sound / (1.0 + drive * drive * sound * sound).sqrt();
            assert!(
                (bent[511] - expected).abs() < 1e-6 * (1.0 + sound.abs()),
                "{sound}: {} and not {expected}",
                bent[511]
            );
        }
    }
}

#[test]
fn quiet_sound_passes_a_saturation_bit_for_bit() {
    // Too quiet for the curve to bend it.
    let quiet: Vec<f32> = noise::<f32>(1024)
        .iter()
        .map(|sample| sample * 1e-4)
        .collect();
    let mut sound = quiet.clone();
    saturate(&mut sound, Factor::X32, Fidelity::Full, 1.0, 1.0);
    assert_eq!(sound[89..], quiet[..1024 - 89]);
}

#[test]
fn drive_and_level_move_without_steps() {
    // Both rise within one stretch and then stay. Steady sound shows them, as it is too quiet for
    // the curve to bend it.
    let step = ControlStep::new(256 * 32).expect("a power of two");
    let mut sound = [0.001_f64; 1024];
    let mut saturation = SoftSaturation::default();
    let mut oversampler = ChangeOversampler::new(Factor::X32, Fidelity::Full, 1);
    let ways = [
        ((1.0, 1.0), (1.0, 1.0)),
        ((1.0, 2.0), (1.0, 3.0)),
        ((2.0, 2.0), (3.0, 3.0)),
    ];
    for (sound, (drive, level)) in sound.chunks_mut(256).zip(ways) {
        let (drive, level) = (
            Line::new(drive.0, drive.1, step),
            Line::new(level.0, level.1, step),
        );
        oversampler.process(sound, |place, raised| {
            saturation.change(raised, drive, level, place);
        });
    }
    for (place, sample) in sound[..768].iter().enumerate().skip(200) {
        // The raised sound is late by half of the latency when the lines meet it.
        let share = math::clamp((number(place) - 256.0 - 44.5) / 256.0, 0.0, 1.0);
        let expected = 0.001 * (1.0 + share) * (1.0 + 2.0 * share);
        assert!(
            (sample - expected).abs() < 2e-5,
            "{sample}, not {expected} at {place}"
        );
    }
}

#[test]
fn what_is_not_changed_passes_bit_for_bit() {
    fn check<S: Sample>() {
        for (factor, fidelity, latency) in ALL {
            let mut sound = noise::<S>(1024);
            sound[3] = -S::ZERO;
            let original = sound.clone();
            let mut oversampler = ChangeOversampler::new(factor, fidelity, 0);
            assert_eq!(oversampler.latency(), latency);
            for late in [0, 1, 100] {
                let oversampler = ChangeOversampler::<S>::new(factor, fidelity, late);
                let without_one = ChangeOversampler::<S>::latency_with(factor, fidelity, late);
                assert_eq!(without_one, oversampler.latency());
            }
            oversampler.process(&mut sound, |_, raised| raised.fill(S::ZERO));
            let bits = |sound: &[S]| -> Vec<u64> {
                sound
                    .iter()
                    .map(|sample| (*sample).into().to_bits())
                    .collect()
            };
            assert_eq!(bits(&sound[latency..]), bits(&original[..1024 - latency]));
        }
    }
    check::<f32>();
    check::<f64>();
}

#[test]
fn a_change_that_comes_late_still_meets_its_sound() {
    // Taking away all of the sound, by as many raised samples too late as the oversampler is told.
    for (factor, late) in [(Factor::X2, 1), (Factor::X32, 1), (Factor::X4, 5)] {
        let mut oversampler = ChangeOversampler::new(factor, Fidelity::Full, late);
        let mut waiting = vec![0.0; late];
        let tone = bin(0.2, 512);
        let mut sound: Vec<f64> = (0..1024).map(|place| sine(tone, 512, place)).collect();
        oversampler.process(&mut sound, |_, raised| {
            for sample in raised {
                waiting.push(-*sample);
                *sample = waiting.remove(0);
            }
        });
        let left = sound[512..]
            .iter()
            .copied()
            .map(f64::abs)
            .fold(0.0, math::max);
        assert!(db(left) < -90.0, "{factor:?}: {} dB", db(left));
    }
}

#[test]
#[should_panic(expected = "samples of raised sound")]
fn raised_sound_that_does_not_fit_is_noticed() {
    Raiser::new(Factor::X2, Fidelity::Reduced, PhaseResponse::Linear)
        .process(&[0.0_f32; 8], &mut [0.0; 17]);
}

#[test]
#[should_panic(expected = "samples of raised sound")]
fn a_side_that_does_not_fit_is_noticed() {
    Side::new(Factor::X2, Fidelity::Reduced, PhaseResponse::Linear)
        .process(&[0.0_f32; 8], &mut [0.0; 15]);
}

#[test]
#[should_panic(expected = "samples of raised sound")]
fn lowered_sound_that_does_not_fit_is_noticed() {
    Lowerer::new(Factor::X2, Fidelity::Reduced, PhaseResponse::Linear)
        .process(&[0.0_f32; 16], &mut [0.0; 9]);
}

#[test]
fn a_factor_stays_within_what_a_profile_allows() {
    for (allowed, factor) in [
        (0, Factor::X2),
        (3, Factor::X2),
        (4, Factor::X4),
        (7, Factor::X4),
        (8, Factor::X8),
        (15, Factor::X8),
        (16, Factor::X16),
        (31, Factor::X16),
        (32, Factor::X32),
        (u32::MAX, Factor::X32),
    ] {
        assert_eq!(Factor::at_most(allowed), factor, "{allowed}");
    }
}

#[test]
fn a_factor_raises_rates_and_control_steps() {
    let raised = Factor::X8.rate(rate(48_000)).map(SampleRate::hz);
    assert_eq!(raised, Some(384_000));
    let raised = Factor::X8.step(step()).map(ControlStep::samples);
    assert_eq!(raised, Some(8 * STEP));
    // At the ends of their ranges.
    assert_eq!(Factor::X2.rate(SampleRate::MAX), None);
    assert_eq!(Factor::X32.rate(rate(1 << 27)), None);
    let longest = ControlStep::new(1 << 31).expect("a power of two");
    assert_eq!(Factor::X2.step(longest), None);
}

#[test]
fn a_share_of_the_sound_is_bent_and_the_rest_stays_one_sample_late() {
    let still = |value: f64| Line::new(value, value, step());
    let bending = |level: f64, share: f64| Bending {
        drive: still(3.0),
        level: still(level),
        share: still(share),
    };
    let sound = noise::<f64>(200);
    let bent = |level: f64, share: f64| {
        let mut bent = sound.clone();
        SoftSaturation::default().bend(&mut bent, bending(level, share), 0);
        bent
    };
    let straight = bent(2.0, 0.0);
    assert_eq!((straight[0], &straight[1..]), (0.0, &sound[..199]));

    // Half of it is the mean of both.
    let (whole, half) = (bent(2.0, 1.0), bent(2.0, 0.5));
    for ((half, whole), straight) in half.iter().zip(&whole).zip(&straight) {
        assert!((half - 0.5 * (whole + straight)).abs() < 1e-12);
    }
    // All of it goes along the curve, here for sound that stands still.
    let mut constant = [0.5; 8];
    SoftSaturation::default().bend(&mut constant, bending(2.0, 1.0), 0);
    assert!((constant[7] - 3.0 / 3.25_f64.sqrt()).abs() < 1e-12);
}

#[test]
fn sound_up_to_a_tenth_of_the_largest_number_stays_finite_with_linear_phase() {
    for (factor, fidelity, _) in ALL {
        let sign = |sample: f32| if sample < 0.0 { -1.0 } else { 1.0 };
        let sound = noise::<f32>(512).into_iter();
        let sound: Vec<_> = sound.map(|sample| 0.1 * f32::MAX * sign(sample)).collect();
        let mut raised = vec![0.0; 512 * factor.get()];
        Raiser::new(factor, fidelity, PhaseResponse::Linear).process(&sound, &mut raised);
        assert!(raised.iter().all(|one| one.is_finite()), "{factor:?}");
        let mut lowered = [0.0; 512];
        for raised in &mut raised {
            *raised = 0.1 * f32::MAX * sign(*raised);
        }
        Lowerer::new(factor, fidelity, PhaseResponse::Linear).process(&raised, &mut lowered);
        assert!(lowered.iter().all(|one| one.is_finite()), "{factor:?}");
    }
}

#[test]
fn sound_that_is_driven_as_far_as_the_type_allows_comes_to_rest_at_full_scale() {
    let still = |value: f32| Line::new(value, value, step());
    let bending = Bending {
        drive: still(1e19),
        level: still(1.0),
        share: still(1.0),
    };
    let mut sound = [1.0_f32; STEP];
    SoftSaturation::default().bend(&mut sound, bending, 0);
    assert!((sound[STEP - 1] - 1.0).abs() < 1e-6, "{sound:?}");
}

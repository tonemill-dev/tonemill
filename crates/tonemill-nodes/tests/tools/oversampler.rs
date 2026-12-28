//! The oversampler alone, and with the curve that bends sound.

use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};
use tonemill_nodes::tools::{
    ChangeOversampler, Factor, Lowerer, Oversampler, Quality, Raiser, Side, SoftSaturation,
};

use crate::support::{STEP, bin, db, false_tones, noise, number, rate, sine, spectrum, step};

/// Every factor in both qualities, with its latency.
const ALL: [(Factor, Quality, usize); 10] = [
    (Factor::X2, Quality::Render, 79),
    (Factor::X4, Quality::Render, 86),
    (Factor::X8, Quality::Render, 88),
    (Factor::X16, Quality::Render, 88),
    (Factor::X32, Quality::Render, 89),
    (Factor::X2, Quality::Draft, 63),
    (Factor::X4, Quality::Draft, 69),
    (Factor::X8, Quality::Draft, 71),
    (Factor::X16, Quality::Draft, 71),
    (Factor::X32, Quality::Draft, 72),
];

/// How far the level may be off, in decibels.
fn flatness(quality: Quality) -> f64 {
    match quality {
        Quality::Render => 0.0001,
        Quality::Draft => 0.0005,
    }
}

/// Checks the answer to a single sample of 1: its delay, the same for every frequency because it is
/// the same forwards and backwards, and its level up to 20 kHz at 44.1 kHz.
fn check_answer(answer: &[f64], delay: usize, factor: usize, quality: Quality, what: &str) {
    for distance in 1..=delay {
        let (before, after) = (answer[delay - distance], answer[delay + distance]);
        assert!((before - after).abs() < 1e-12, "{what}: {distance} beside");
        assert!(before.abs() < answer[delay], "{what}: {distance} beside");
    }
    let highest = answer.len() * 200 / 441 / factor;
    for (bin, level) in spectrum(answer)
        .into_iter()
        .enumerate()
        .take(highest)
        .skip(1)
    {
        let level = db(level * number(answer.len()) / 2.0);
        assert!(
            level.abs() < flatness(quality),
            "{what}: {level} dB in {bin}"
        );
    }
}

#[test]
fn it_delays_by_whole_samples_and_changes_no_level() {
    for (factor, quality, latency) in ALL {
        let mut oversampler = Oversampler::<f64>::new(factor, quality);
        assert_eq!(oversampler.latency(), latency);
        let mut sound = [0.0; 1024];
        sound[0] = 1.0;
        oversampler.process(&mut sound, |_, _| {});
        let what = format!("{factor:?} {quality:?}");
        check_answer(&sound, latency, 1, quality, &what);
    }
}

#[test]
fn each_way_alone_delays_by_whole_samples_too() {
    for (factor, quality, _) in ALL.into_iter().filter(|(factor, ..)| factor.get() <= 8) {
        let what = format!("{factor:?} {quality:?}");
        let times = factor.get();

        let mut raiser = Raiser::<f64>::new(factor, quality);
        let mut sound = [0.0; 512];
        sound[0] = 1.0;
        let mut higher = vec![0.0; sound.len() * times];
        raiser.process(&sound, &mut higher);
        // Raised sound has as many times more samples, and the same level.
        let answer: Vec<f64> = higher.iter().map(|sample| sample / number(times)).collect();
        check_answer(&answer, raiser.latency() * times, times, quality, &what);

        // The answer to a single raised sample appears in as many parts as there are places for it
        // in a sample of the lower rate.
        let mut answer = vec![0.0; higher.len()];
        let mut latency = 0;
        for offset in 0..times {
            let mut lowerer = Lowerer::<f64>::new(factor, quality);
            latency = lowerer.latency();
            higher.fill(0.0);
            higher[times - 1 - offset] = 1.0;
            lowerer.process(&higher, &mut sound);
            for (place, sample) in sound.iter().enumerate() {
                answer[place * times + offset] = *sample;
            }
        }
        // It is as if all of the raised samples had come later by one less than the factor.
        check_answer(&answer, latency * times + times - 1, times, quality, &what);
    }
}

#[test]
fn lowering_takes_away_what_would_fold_below_20_khz() {
    for (factor, quality, limit) in [
        (Factor::X8, Quality::Render, -118.0),
        (Factor::X4, Quality::Draft, -97.0),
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
            Lowerer::new(factor, quality).process(&raised, &mut sound);
            let below = spectrum(&sound[SAMPLES..]);
            let highest = below
                .iter()
                .take(SAMPLES * 200 / 441)
                .copied()
                .fold(0.0, math::max);
            assert!(db(highest) < limit, "{factor:?} {part}: {} dB", db(highest));
        }
    }
}

#[test]
fn a_second_sound_lines_up_with_the_raised_one() {
    let sound = noise::<f64>(300);
    for (factor, quality, _) in ALL {
        let mut oversampler = Oversampler::new(factor, quality);
        let mut side = Side::new(factor, quality);
        let mut raised_side = vec![0.0; sound.len() * factor.get()];
        side.process(&sound, &mut raised_side);
        oversampler.process(&mut sound.clone(), |place, raised| {
            assert_eq!(*raised, raised_side[place..place + raised.len()]);
        });
    }
}

/// Bends sound with a drive and a level that stand still.
fn saturate<S: Sample>(sound: &mut [S], factor: Factor, quality: Quality, drive: f64, level: f64) {
    let step = ControlStep::new(32).expect("a power of two");
    let still = |value: f64| Line::new(S::from_f64(value), S::from_f64(value), step);
    let mut saturation = SoftSaturation::default();
    ChangeOversampler::new(factor, quality, SoftSaturation::<S>::LATE).process(
        sound,
        |place, raised| {
            saturation.change(raised, still(drive), still(level), place);
        },
    );
}

/// The spectrum of a sine at full scale that was bent, and the place of the sine in it.
fn bent_sine<S: Sample>(
    factor: Factor,
    quality: Quality,
    drive: f64,
    part: f64,
) -> (Vec<f64>, usize) {
    const SAMPLES: usize = 4096;
    let tone = bin(part, SAMPLES);
    let mut sound: Vec<S> = (0..SAMPLES + 256)
        .map(|place| S::from_f64(sine(tone, SAMPLES, place)))
        .collect();
    saturate(&mut sound, factor, quality, drive, 1.0);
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
                    Quality::Render,
                    drive,
                    tone / rate,
                ));
                assert!(level < -100.0, "{tone} Hz driven {drive} times: {level} dB");
            }
            let level = level(bent_sine::<f32>(
                Factor::X4,
                Quality::Draft,
                1.0,
                tone / rate,
            ));
            assert!(level < -88.0, "{tone} Hz in draft: {level} dB");
        }
    }
    let level = level(bent_sine::<f64>(
        Factor::X32,
        Quality::Render,
        4.0,
        19_384.0 / 44_100.0,
    ));
    assert!(level < -120.0, "in f64: {level} dB");
}

#[test]
fn a_bent_sine_has_the_level_that_the_curve_gives() {
    for (factor, quality, limit) in [
        (Factor::X32, Quality::Render, 0.02),
        (Factor::X4, Quality::Draft, 0.6),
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
                let (sound, tone) = bent_sine::<f64>(factor, quality, drive, tone / 44_100.0);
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
    for (factor, quality) in [(Factor::X32, Quality::Render), (Factor::X4, Quality::Draft)] {
        for part in [0.46, 0.47, 0.48, 0.49, 0.4999] {
            let (sound, tone) = bent_sine::<f64>(factor, quality, 16.0, part);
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
            saturate(&mut bent, Factor::X2, Quality::Render, drive, level);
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
    saturate(&mut sound, Factor::X32, Quality::Render, 1.0, 1.0);
    assert_eq!(sound[89..], quiet[..1024 - 89]);
}

#[test]
fn drive_and_level_move_without_steps() {
    // Both rise within one stretch and then stay. Steady sound shows them, as it is too quiet for
    // the curve to bend it.
    let step = ControlStep::new(256 * 32).expect("a power of two");
    let mut sound = [0.001_f64; 1024];
    let mut saturation = SoftSaturation::default();
    let mut oversampler = ChangeOversampler::new(Factor::X32, Quality::Render, 1);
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
        for (factor, quality, latency) in ALL {
            let mut sound = noise::<S>(1024);
            sound[3] = -S::ZERO;
            let original = sound.clone();
            let mut oversampler = ChangeOversampler::new(factor, quality, 0);
            assert_eq!(oversampler.latency(), latency);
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
        let mut oversampler = ChangeOversampler::new(factor, Quality::Render, late);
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
    Raiser::new(Factor::X2, Quality::Draft).process(&[0.0_f32; 8], &mut [0.0; 17]);
}

#[test]
#[should_panic(expected = "samples of raised sound")]
fn a_side_that_does_not_fit_is_noticed() {
    Side::new(Factor::X2, Quality::Draft).process(&[0.0_f32; 8], &mut [0.0; 15]);
}

#[test]
#[should_panic(expected = "samples of raised sound")]
fn lowered_sound_that_does_not_fit_is_noticed() {
    Lowerer::new(Factor::X2, Quality::Draft).process(&[0.0_f32; 16], &mut [0.0; 9]);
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

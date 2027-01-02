//! Levels of sounds that are known.

use std::f64::consts::TAU;

use tonemill_core::profile::Fidelity;
use tonemill_core::{Sample, math};
use tonemill_nodes::tools::{MeanLevel, Memory, PeakLevel, TruePeak};

use crate::support::{STEP, db, noise, number, rate, sine};

const RATES: [u32; 4] = [8_000, 44_100, 48_000, 192_000];

/// The second half of a second of a sine at full scale, as `measure` sees it.
fn of_a_tone(hz: u32, tone: f64, mut measure: impl FnMut(&[f64], &mut Vec<f64>)) -> Vec<f64> {
    let mut levels = Vec::new();
    let samples = usize::try_from(hz).expect("a small number") / 2;
    for start in (0..samples).step_by(STEP) {
        let sound: [f64; STEP] = std::array::from_fn(|place| {
            math::sin(TAU * tone * number(start + place) / f64::from(hz))
        });
        measure(&sound, &mut levels);
    }
    levels.split_off(levels.len() / 2)
}

/// The lowest and the highest of some values.
fn range(values: &[f64]) -> (f64, f64) {
    values
        .iter()
        .fold((f64::INFINITY, 0.0), |(low, high), value| {
            (math::min(*value, low), math::max(*value, high))
        })
}

fn power_db(power: f64) -> f64 {
    db(power) / 2.0
}

#[test]
fn the_mean_level_of_a_steady_tone_stands_still() {
    for hz in RATES {
        let below_nyquist = f64::from(hz) / 2.0 - 30.0;
        let tones = [30.0, 50.0, 1_000.0, 19_990.0, below_nyquist];
        let tones = tones.map(|tone| (tone, 30.0));
        for (tone, lowest) in tones.into_iter().chain([(20.0, 20.0)]) {
            if tone > below_nyquist {
                continue;
            }
            let mut mean = MeanLevel::new(1, rate(hz), 0.005, lowest);
            let levels = of_a_tone(hz, tone, |sound, levels| {
                let mut stretch = [0.0; STEP];
                mean.process([sound], &mut stretch);
                levels.extend(stretch);
            });
            // Half of the square of a peak of 1.
            let (low, high) = range(&levels);
            let error = math::max(power_db(2.0 * low).abs(), power_db(2.0 * high).abs());
            assert!(error < 0.02, "{tone} Hz at {hz} Hz: {error} dB");
        }
    }
}

#[test]
fn a_mean_level_goes_on_alike_in_every_channel() {
    let process = |mean: &mut MeanLevel, sound: &[&[f64]]| {
        let mut levels = [0.0; STEP];
        mean.process(sound.iter().copied(), &mut levels);
        levels
    };
    let tone = |from: usize| -> [f64; STEP] {
        std::array::from_fn(|place| math::sin(TAU * number(from + place) / 48.0))
    };
    let mut old = MeanLevel::new(1, rate(48_000), 0.005, 30.0);
    let steps = (0..100).map(|step| process(&mut old, &[&tone(step * STEP)]));
    let [.., before] = steps.last().expect("some");
    let next = [0, 1, 2, 3].map(|channel| {
        let mut new = MeanLevel::new(4, rate(48_000), 0.005, 30.0);
        new.go_on_from(&old);
        let sound = tone(100 * STEP);
        let mut channels = [&[0.0; STEP][..]; 4];
        channels[channel] = &sound;
        process(&mut new, &channels)
    });
    let bits = next.map(|levels| levels.map(f64::to_bits));
    assert!(bits.iter().all(|levels| *levels == bits[0]), "{next:?}");
    let [first, ..] = next[0];
    assert!((power_db(first) - power_db(before)).abs() < 0.1);
}

#[test]
fn the_mean_level_is_that_of_the_loudest_channel() {
    // Three times the same noise, with another gain each.
    let sound = noise::<f64>(640);
    let level = |gains: &[f64]| {
        let sound = gains.iter().map(|gain| {
            let channel = sound.iter().map(|sample| gain * sample);
            channel.collect::<Vec<_>>()
        });
        let sound: Vec<_> = sound.collect();
        let mut levels = vec![0.0; 640];
        MeanLevel::new(gains.len(), rate(48_000), 0.005, 30.0)
            .process(sound.iter().map(|channel| &channel[..]), &mut levels);
        levels[639]
    };
    let one = level(&[1.0]);
    for gains in [
        &[1.0, 1.0][..],
        &[0.5, 1.0],
        &[1.0, 0.5, 0.9],
        &[0.2, 0.3, 1.0],
    ] {
        assert_eq!(level(gains), one, "{gains:?}");
    }
}

#[test]
fn a_new_mean_level_is_reached_in_its_time() {
    // At most so many milliseconds until 63%.
    for (tone, limit) in [(1_000.0, 5.6), (30.0, 9.0), (60.0, 7.0), (100.0, 9.5)] {
        for hz in [8_000, 48_000, 192_000] {
            let mut mean = MeanLevel::new(1, rate(hz), 0.005, 30.0);
            let sound: Vec<f64> = (0..hz / 10)
                .map(|place| math::sin(TAU * tone * f64::from(place) / f64::from(hz)))
                .collect();
            let mut levels = vec![0.0; sound.len()];
            mean.process([&sound[..]], &mut levels);
            let reached = levels.iter().position(|level| *level > 0.63 * 0.5).unwrap();
            let milliseconds = number(reached) * 1_000.0 / f64::from(hz);
            assert!(
                milliseconds > 4.0 && milliseconds < limit,
                "{tone} Hz at {hz} Hz: {milliseconds} ms"
            );
        }
    }
}

#[test]
fn the_steady_level_holds_for_any_smoothing() {
    // From almost none, where the squares alone would swing between nothing and twice the mean.
    for seconds in [0.0001, 0.001, 0.02] {
        for tone in [30.0, 200.0] {
            let mut mean = MeanLevel::new(1, rate(48_000), seconds, 30.0);
            let levels = of_a_tone(48_000, tone, |sound, levels| {
                let mut stretch = [0.0; STEP];
                mean.process([sound], &mut stretch);
                levels.extend(stretch);
            });
            let (low, high) = range(&levels);
            assert!(
                power_db(high / low) < 0.02,
                "{tone} Hz, {seconds} s: {low} to {high}"
            );
        }
    }
}

#[test]
#[should_panic(expected = "a channel is missing")]
fn a_missing_channel_of_a_mean_level_is_noticed() {
    let sound = [0.0_f32; 8];
    MeanLevel::new(2, rate(48_000), 0.005, 30.0).process([&sound[..]], &mut [0.0; 8]);
}

#[test]
#[should_panic(expected = "too many channels")]
fn a_channel_too_many_for_a_peak_level_is_noticed() {
    let sound = [0.0_f32; 8];
    PeakLevel::new(1, rate(48_000), Fidelity::Reduced).process([&sound[..]; 2], &mut [0.0; 16]);
}

#[test]
#[should_panic(expected = "samples in a channel")]
fn a_channel_that_does_not_fit_true_peaks_is_noticed() {
    TruePeak::new(1, Fidelity::Reduced).process([&[0.0_f32; 9][..]], &mut [0.0; 8]);
}

#[test]
fn the_peak_level_of_a_steady_tone_stands_still_at_its_peak() {
    for fidelity in [Fidelity::Full, Fidelity::Reduced] {
        for (hz, tone) in [
            (8_000, 3_500.0),
            (44_100, 30.0),
            (44_100, 19_990.0),
            (192_000, 1_000.0),
        ] {
            // The peak of the second and louder channel, among three.
            let mut peak = PeakLevel::new(3, rate(hz), fidelity);
            let levels = of_a_tone(hz, tone, |sound, levels| {
                let quiet: Vec<f64> = sound.iter().map(|sample| 0.4 * sample).collect();
                let mut stretch = [0.0; 2 * STEP];
                peak.process([&quiet[..], sound, &quiet[..]], &mut stretch);
                levels.extend(stretch);
            });
            let (low, high) = range(&levels);
            assert!(
                db(low) > -0.03 && db(high) < 0.03,
                "{tone} Hz at {hz} Hz: {low} to {high}"
            );
        }
    }
}

#[test]
fn the_peak_level_comes_with_its_latency() {
    let mut peak = PeakLevel::<f64>::new(1, rate(48_000), Fidelity::Full);
    let mut levels = vec![0.0; 512];
    let mut sound = vec![0.0; 256];
    sound[60] = 1.0;
    peak.process([&sound[..]], &mut levels);
    let highest = levels.iter().copied().fold(0.0, math::max);
    let place = levels.iter().position(|level| *level >= highest).unwrap();
    // The filters that turn the sound spread what is so short a little.
    assert!((place / 2).abs_diff(60 + peak.latency()) <= 3, "{place}");
    for fidelity in [Fidelity::Full, Fidelity::Reduced] {
        let peak = PeakLevel::<f64>::new(1, rate(48_000), fidelity);
        assert_eq!(PeakLevel::<f64>::latency_with(fidelity), peak.latency());
    }
}

#[test]
fn true_peaks_between_samples_are_found() {
    for (fidelity, limit) in [(Fidelity::Full, 0.01), (Fidelity::Reduced, 0.075)] {
        // In parts of Nyquist. Half, two thirds and 0.8 of it repeat after a few samples, so that a
        // crest can lie as far as possible from all points that are computed.
        for tone in [0.02, 0.5, 2.0 / 3.0, 0.8, 0.9] {
            for phase in 0..16 {
                let phase = TAU * number(phase) / 160.0;
                let sound: Vec<f32> = (0..400)
                    .map(|place| math::sin(TAU * tone / 2.0 * number(place) + phase))
                    .map(Sample::from_f64)
                    .collect();
                let mut meter = TruePeak::new(1, fidelity);
                let mut peaks = vec![0.0; 400];
                meter.process([&sound[..]], &mut peaks);
                let highest = peaks[2 * meter.latency()..]
                    .iter()
                    .copied()
                    .fold(0.0, math::max);
                let error = db(f64::from(highest));
                assert!(
                    (-limit..0.001).contains(&error),
                    "{tone} of Nyquist, {fidelity:?}: {error} dB"
                );
            }
        }
    }
}

#[test]
fn a_true_peak_comes_with_its_latency_from_any_channel() {
    for fidelity in [Fidelity::Full, Fidelity::Reduced] {
        let mut meter = TruePeak::<f64>::new(2, fidelity);
        let silence = [0.0; 200];
        let mut sound = [0.0; 200];
        sound[60] = -1.0;
        let mut peaks = [0.0; 200];
        meter.process([&silence[..], &sound[..]], &mut peaks);
        let highest = peaks.into_iter().fold(0.0, math::max);
        assert!(highest > 0.99, "{fidelity:?}: {highest}");
        assert_eq!(TruePeak::<f64>::latency_with(fidelity), meter.latency());
        // It lies on the border between two samples.
        let place = peaks.iter().position(|peak| *peak >= highest).unwrap();
        assert!(
            place.abs_diff(60 + meter.latency()) <= 1,
            "{fidelity:?}: {place}"
        );
    }
}

#[test]
fn a_level_is_a_number_even_where_the_sound_is_none() {
    let mut sound = noise::<f64>(256);
    sound[100] = f64::NAN;
    let mut levels = [0.0; 512];
    MeanLevel::new(2, rate(48_000), 0.005, 30.0).process([&sound[..]; 2], &mut levels[..256]);
    assert!(levels[..256].iter().all(|level| !level.is_nan()), "mean");
    for fidelity in [Fidelity::Full, Fidelity::Reduced] {
        PeakLevel::new(2, rate(48_000), fidelity).process([&sound[..]; 2], &mut levels);
        assert!(levels.iter().all(|level| !level.is_nan()), "peaks");
        TruePeak::new(2, fidelity).process([&sound[..]; 2], &mut levels[..256]);
        assert!(
            levels[..256].iter().all(|level| !level.is_nan()),
            "true peaks"
        );
    }
}

#[test]
fn the_loudest_sound_that_they_promise_to_measure_has_a_level() {
    let rate = rate(48_000);
    let constant = |loud: f64| {
        let mut levels = [0.0; 960];
        let sound = [loud; 960];
        MeanLevel::new(1, rate, 0.005, 30.0).process([&sound[..]], &mut levels);
        levels[959].sqrt() / loud
    };
    assert!((constant(1e153) - constant(1.0)).abs() < 1e-9);
    let peak = |loud: f64| {
        let mut levels = [0.0; 1_920];
        PeakLevel::new(1, rate, Fidelity::Full).process([&[loud; 960][..]], &mut levels);
        levels[1_919] / loud
    };
    assert!((peak(1e153) - peak(1.0)).abs() < 1e-9);
    let mut levels = [0.0; 1_920];
    let loud = 0.1 * f32::MAX;
    PeakLevel::new(1, rate, Fidelity::Full).process([&[loud; 960][..]], &mut levels);
    assert!((f64::from(levels[1_919] / loud) - peak(1.0)).abs() < 1e-5);
}

/// It forgets what lies below -300 dB, and nothing above it. A bass shows that, as its level comes from
/// other states at first than later.
#[test]
fn a_faint_sound_is_measured_as_a_loud_one_is() {
    let levels = |loud: f64| {
        let mut mean = MeanLevel::new(1, rate(48_000), 0.005, 30.0);
        let steps = (0..60).flat_map(|step| {
            let sound: [f64; STEP] = std::array::from_fn(|place| {
                loud * math::sin(TAU * 60.0 * number(step * STEP + place) / 48_000.0)
            });
            let mut levels = [0.0; STEP];
            mean.process([&sound[..]], &mut levels);
            mean.end_step();
            levels.map(|level| level / (loud * loud))
        });
        steps.collect::<Vec<_>>()
    };
    for (place, (loud, faint)) in levels(1.0).into_iter().zip(levels(1e-9)).enumerate() {
        assert!((loud - faint).abs() < 1e-5, "{place}: {loud}, {faint}");
    }
}

#[test]
fn the_crest_of_the_loudest_sound_has_a_level() {
    let peak = |loud: f32| {
        let sound: [f32; 256] =
            std::array::from_fn(|place| loud * f32::from_f64(sine(21, 256, place)));
        let mut levels = [0.0; 256];
        TruePeak::new(1, Fidelity::Full).process([&sound[..]], &mut levels);
        f64::from(levels.into_iter().fold(0.0, math::max) / loud)
    };
    let usual = peak(1.0);
    for loud in [1e19, 1e30, 0.1 * f32::MAX] {
        assert!((peak(loud) - usual).abs() < 1e-5, "{loud}: {}", peak(loud));
    }
}

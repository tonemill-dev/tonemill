//! Levels of sounds that are known.

use std::f64::consts::TAU;

use tonemill_core::math;
use tonemill_nodes::tools::{MeanLevel, PeakLevel, Quality, TruePeak};

use crate::support::{STEP, db, noise, number, rate};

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
        for tone in [30.0, 50.0, 1_000.0, 19_990.0, below_nyquist] {
            if tone > below_nyquist {
                continue;
            }
            let mut mean = MeanLevel::new(1, rate(hz), 0.005, Quality::Render);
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
fn the_faster_mean_level_is_right_and_swings_only_in_the_bass() {
    for (tone, swing) in [(100.0, 0.5), (1_000.0, 0.01), (19_990.0, 0.01)] {
        let mut mean = MeanLevel::new(1, rate(48_000), 0.005, Quality::Draft);
        let levels = of_a_tone(48_000, tone, |sound, levels| {
            let mut stretch = [0.0; STEP];
            mean.process([sound], &mut stretch);
            levels.extend(stretch);
        });
        let (low, high) = range(&levels);
        assert!(power_db(2.0 * low) > -swing, "{tone} Hz: {low}");
        assert!(power_db(2.0 * high) < swing, "{tone} Hz: {high}");
    }
}

#[test]
fn the_mean_level_hears_all_channels() {
    // The same noise, one, two and three times as loud.
    let sound = [1.0, 2.0, 3.0].map(|gain| {
        noise::<f32>(640)
            .iter()
            .map(|sample| gain * sample)
            .collect::<Vec<_>>()
    });
    for quality in [Quality::Render, Quality::Draft] {
        let level = |channels: usize| {
            let mut levels = vec![0.0; 640];
            let sound = sound.iter().take(channels).map(|sound| &sound[..]);
            MeanLevel::new(channels, rate(48_000), 0.005, quality).process(sound, &mut levels);
            levels[639]
        };
        let one = level(1);
        assert!((level(2) / one - 5.0).abs() < 1e-6);
        assert!((level(3) / one - 14.0).abs() < 1e-6);
    }
}

#[test]
fn a_new_mean_level_is_reached_in_its_time() {
    // At most so many milliseconds until 63%.
    for (tone, quality, limit) in [
        (1_000.0, Quality::Render, 5.6),
        (1_000.0, Quality::Draft, 5.6),
        (30.0, Quality::Render, 9.0),
        (60.0, Quality::Render, 7.0),
        (100.0, Quality::Render, 9.5),
        (30.0, Quality::Draft, 7.5),
        (100.0, Quality::Draft, 4.7),
    ] {
        for hz in [8_000, 48_000, 192_000] {
            let mut mean = MeanLevel::new(1, rate(hz), 0.005, quality);
            let sound: Vec<f64> = (0..hz / 10)
                .map(|place| math::sin(TAU * tone * f64::from(place) / f64::from(hz)))
                .collect();
            let mut levels = vec![0.0; sound.len()];
            mean.process([&sound[..]], &mut levels);
            let reached = levels.iter().position(|level| *level > 0.63 * 0.5).unwrap();
            let milliseconds = number(reached) * 1_000.0 / f64::from(hz);
            assert!(
                milliseconds > 4.0 && milliseconds < limit,
                "{tone} Hz at {hz} Hz, {quality:?}: {milliseconds} ms"
            );
        }
    }
}

#[test]
fn the_steady_level_holds_for_any_smoothing() {
    // From almost none, where the squares alone would swing between nothing and twice the mean.
    for seconds in [0.0001, 0.001, 0.02] {
        for tone in [30.0, 200.0] {
            let mut mean = MeanLevel::new(1, rate(48_000), seconds, Quality::Render);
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
    MeanLevel::new(2, rate(48_000), 0.005, Quality::Draft).process([&sound[..]], &mut [0.0; 8]);
}

#[test]
#[should_panic(expected = "too many channels")]
fn a_channel_too_many_for_a_peak_level_is_noticed() {
    let sound = [0.0_f32; 8];
    PeakLevel::new(1, rate(48_000), Quality::Draft).process([&sound[..]; 2], &mut [0.0; 16]);
}

#[test]
#[should_panic(expected = "samples in a channel")]
fn a_channel_that_does_not_fit_true_peaks_is_noticed() {
    TruePeak::new(1, Quality::Draft).process([&[0.0_f32; 9][..]], &mut [0.0; 8]);
}

#[test]
fn the_peak_level_of_a_steady_tone_stands_still_at_its_peak() {
    for quality in [Quality::Render, Quality::Draft] {
        for (hz, tone) in [
            (8_000, 3_500.0),
            (44_100, 30.0),
            (44_100, 19_990.0),
            (192_000, 1_000.0),
        ] {
            // The peak of the second and louder channel, among three.
            let mut peak = PeakLevel::new(3, rate(hz), quality);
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
    let mut peak = PeakLevel::<f64>::new(1, rate(48_000), Quality::Render);
    let mut levels = vec![0.0; 512];
    let mut sound = vec![0.0; 256];
    sound[60] = 1.0;
    peak.process([&sound[..]], &mut levels);
    let highest = levels.iter().copied().fold(0.0, math::max);
    let place = levels.iter().position(|level| *level >= highest).unwrap();
    // The filters that turn the sound spread what is so short a little.
    assert!((place / 2).abs_diff(60 + peak.latency()) <= 3, "{place}");
}

#[test]
fn true_peaks_between_samples_are_found() {
    for (quality, limit) in [(Quality::Render, 0.01), (Quality::Draft, 0.075)] {
        // In parts of Nyquist. Half, two thirds and 0.8 of it repeat after a few samples, so that a
        // crest can lie as far as possible from all points that are computed.
        for tone in [0.02, 0.5, 2.0 / 3.0, 0.8, 0.9] {
            for phase in 0..16 {
                let phase = TAU * number(phase) / 160.0;
                let sound: Vec<f32> = (0..400)
                    .map(|place| math::sin(TAU * tone / 2.0 * number(place) + phase))
                    .map(tonemill_core::Sample::from_f64)
                    .collect();
                let mut meter = TruePeak::new(1, quality);
                let mut peaks = vec![0.0; 400];
                meter.process([&sound[..]], &mut peaks);
                let highest = peaks[2 * meter.latency()..]
                    .iter()
                    .copied()
                    .fold(0.0, math::max);
                let error = db(f64::from(highest));
                assert!(
                    (-limit..0.001).contains(&error),
                    "{tone} of Nyquist, {quality:?}: {error} dB"
                );
            }
        }
    }
}

#[test]
fn a_true_peak_comes_with_its_latency_from_any_channel() {
    for quality in [Quality::Render, Quality::Draft] {
        let mut meter = TruePeak::<f64>::new(2, quality);
        let silence = [0.0; 200];
        let mut sound = [0.0; 200];
        sound[60] = -1.0;
        let mut peaks = [0.0; 200];
        meter.process([&silence[..], &sound[..]], &mut peaks);
        let highest = peaks.into_iter().fold(0.0, math::max);
        assert!(highest > 0.99, "{quality:?}: {highest}");
        // It lies on the border between two samples.
        let place = peaks.iter().position(|peak| *peak >= highest).unwrap();
        assert!(
            place.abs_diff(60 + meter.latency()) <= 1,
            "{quality:?}: {place}"
        );
    }
}

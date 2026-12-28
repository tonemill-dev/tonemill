//! Filters against their analog models, still and moving.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use tonemill_core::{ControlStep, Sample, math};
use tonemill_nodes::tools::{Band, Filter, FilterKind, MovingBand, Response, ResponseLine};

use crate::support::{STEP, bin, db, noise, number, rate, sine, spectrum, step};

const KINDS: [FilterKind; 5] = [
    FilterKind::LowCut,
    FilterKind::HighCut,
    FilterKind::Bell,
    FilterKind::LowShelf,
    FilterKind::HighShelf,
];

fn is_cut(kind: FilterKind) -> bool {
    matches!(kind, FilterKind::LowCut | FilterKind::HighCut)
}

fn still(response: Response) -> ResponseLine {
    ResponseLine::new(response, response, step())
}

/// The level of a filter at some frequencies in hertz, from its answer to a single sample.
fn levels(band: &Band, hz: u32, frequencies: &[f64]) -> Vec<f64> {
    // Long enough for the slowest filter here.
    let mut answer = vec![0.0_f64; usize::try_from(hz / 16).expect("a small number")];
    answer[0] = 1.0;
    let response = band.response(rate(hz));
    Filter::new(1).process(&still(response), 0, [&mut answer[..]]);
    let level = |frequency: &f64| {
        let angle = TAU * frequency / f64::from(hz);
        // A wave that turns by this angle with each sample.
        let (turn_real, turn_imaginary) = (math::cos(angle), math::sin(angle));
        let (mut real, mut imaginary) = (1.0, 0.0);
        let mut sum = (0.0, 0.0);
        for sample in &answer {
            sum = (sum.0 + sample * real, sum.1 + sample * imaginary);
            (real, imaginary) = (
                real * turn_real - imaginary * turn_imaginary,
                real * turn_imaginary + imaginary * turn_real,
            );
        }
        db((sum.0 * sum.0 + sum.1 * sum.1).sqrt())
    };
    frequencies.iter().map(level).collect()
}

/// The level of an analog filter, by the formulas that are usual for them. With `f` for the frequency
/// in parts of that of the filter, and `a` for the gain of half the decibels, they are quotients of
/// polynomials in `i f`.
fn analog(band: &Band, frequency: f64) -> f64 {
    let f = frequency / band.hertz;
    let a = math::db_to_gain(band.gain / 2.0);
    let width = 1.0 / band.q;
    let root = a.sqrt() * width;
    // The factors of 1, `i f` and its square, above and below the line.
    let (above, below) = match band.kind {
        FilterKind::LowCut => ([0.0, 0.0, 1.0], [1.0, width, 1.0]),
        FilterKind::HighCut => ([1.0, 0.0, 0.0], [1.0, width, 1.0]),
        FilterKind::Bell => ([1.0, width * a, 1.0], [1.0, width / a, 1.0]),
        FilterKind::LowShelf => ([a * a, a * root, a], [1.0, root, a]),
        FilterKind::HighShelf => ([a, a * root, a * a], [a, root, 1.0]),
        kind => panic!("{kind:?} has no formula here"),
    };
    let size = |[one, first, second]: [f64; 3]| {
        let (real, imaginary) = (one - second * f * f, first * f);
        (real * real + imaginary * imaginary).sqrt()
    };
    db(size(above) / size(below))
}

#[test]
fn a_band_tells_the_level_of_its_analog_model() {
    for kind in KINDS {
        for (q, gain) in [(0.5, 12.0), (2.0, -7.0)] {
            let band = Band {
                kind,
                hertz: 900.0,
                q,
                gain,
            };
            for frequency in [30.0, 700.0, 900.0, 1_300.0, 15_000.0] {
                let (level, analog) = (band.level(frequency), analog(&band, frequency));
                assert!(
                    (level - analog).abs() < 1e-9,
                    "{band:?}: {level}, not {analog}"
                );
            }
        }
    }
}

/// The largest difference from the analog curve, in decibels, where that is above -24 dB.
fn error(band: &Band, hz: u32, frequencies: &[f64]) -> f64 {
    let levels = levels(band, hz, frequencies);
    frequencies
        .iter()
        .zip(levels)
        .filter(|(frequency, _)| analog(band, **frequency) > -24.0)
        .map(|(frequency, level)| (level - analog(band, *frequency)).abs())
        .fold(0.0, math::max)
}

#[test]
fn curves_are_those_of_analog_filters_up_to_20_khz() {
    let frequencies = [20.0, 500.0, 1_200.0, 5_000.0, 12_000.0, 17_000.0, 20_000.0];
    for hz in [44_100, 48_000, 96_000, 192_000] {
        for kind in KINDS {
            let gains: &[f64] = if is_cut(kind) {
                &[0.0]
            } else {
                &[-18.0, 6.0, 18.0]
            };
            for hertz in [400.0, 2_518.0, 7_678.0, 18_529.0, 37_300.0, 70_000.0] {
                for q in [0.3, FRAC_1_SQRT_2, 2.0] {
                    for &gain in gains {
                        let band = Band {
                            kind,
                            hertz,
                            q,
                            gain,
                        };
                        let error = error(&band, hz, &frequencies);
                        assert!(error < 0.4, "{band:?} at {hz} Hz misses by {error} dB");
                    }
                }
            }
        }
    }
}

#[test]
fn very_wide_and_very_narrow_bands_are_almost_as_exact() {
    let frequencies = [
        100.0, 1_000.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0, 20_000.0,
    ];
    for (kind, hertz, q, gain, limit) in [
        (FilterKind::HighCut, 1_000.0, 0.1, 0.0, 0.07),
        (FilterKind::Bell, 3_000.0, 0.1, 18.0, 0.22),
        (FilterKind::Bell, 12_000.0, 10.0, 18.0, 0.07),
        (FilterKind::Bell, 26_000.0, 10.0, 18.0, 0.07),
        (FilterKind::HighCut, 26_000.0, 10.0, 0.0, 0.07),
        (FilterKind::HighCut, 50_000.0, 10.0, 0.0, 0.07),
    ] {
        let band = Band {
            kind,
            hertz,
            q,
            gain,
        };
        let error = error(&band, 44_100, &frequencies);
        assert!(error < limit, "{band:?} misses by {error} dB");
    }
}

#[test]
fn no_curve_goes_beyond_its_analog_model_up_to_nyquist() {
    for hz in [44_100, 88_200] {
        let nyquist = f64::from(hz) / 2.0;
        for (kind, hertz, q, gain) in [
            (FilterKind::LowCut, 19_477.0, 2.0, 0.0),
            (FilterKind::LowCut, 30_360.0, 2.0, 0.0),
            (FilterKind::HighCut, 17_337.0, 2.0, 0.0),
            (FilterKind::Bell, 16_222.0, 2.0, 18.0),
            (FilterKind::Bell, 33_152.0, 2.0, -18.0),
            (FilterKind::LowShelf, 3_093.0, 0.5, -1.0),
            (FilterKind::LowShelf, 11_442.0, 2.0, 18.0),
            (FilterKind::LowShelf, 29_699.0, 2.0, -12.0),
            (FilterKind::HighShelf, 12_354.0, 0.5, 12.0),
            (FilterKind::HighShelf, 34_800.0, 2.0, -12.0),
        ] {
            let band = Band {
                kind,
                hertz,
                q,
                gain,
            };
            let frequencies: Vec<f64> = (1..200)
                .map(|place| nyquist * (number(place) / 200.0).sqrt())
                .collect();
            let analog = frequencies.iter().map(|hertz| analog(&band, *hertz));
            let (lowest, highest) = analog.fold((f64::INFINITY, -200.0), |(low, high), level| {
                (math::min(level, low), math::max(level, high))
            });
            for (level, hertz) in levels(&band, hz, &frequencies).iter().zip(&frequencies) {
                let is_within = *level < highest + 0.5 && *level > lowest - 0.5;
                assert!(is_within, "{band:?} at {hz} Hz: {level} dB at {hertz} Hz");
            }
        }
    }
}

/// In a loop, the smallest rise would grow without end.
#[test]
fn a_high_cut_without_a_bump_rises_nowhere_above_1() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        for part in 1..40 {
            let band = Band {
                kind: FilterKind::HighCut,
                hertz: 1_000.0 * math::exp2(number(part) / 7.0),
                q: FRAC_1_SQRT_2,
                gain: 0.0,
            };
            let frequencies: Vec<f64> = (0..200)
                .map(|place| f64::from(hz) * number(place) / 400.0)
                .collect();
            for (level, hertz) in levels(&band, hz, &frequencies).iter().zip(&frequencies) {
                assert!(*level < 1e-9, "{band:?}: {level} dB at {hertz} Hz of {hz}");
            }
        }
    }
}

#[test]
fn a_filter_that_changes_nothing_passes_every_bit() {
    fn check<S: Sample>() {
        for kind in [
            FilterKind::Bell,
            FilterKind::LowShelf,
            FilterKind::HighShelf,
        ] {
            let band = Band {
                kind,
                hertz: 3_000.0,
                q: 1.0,
                gain: 0.0,
            };
            let mut sound = noise::<S>(256);
            sound[9] = -S::ZERO;
            let original = sound.clone();
            let response = band.response(rate(48_000));
            Filter::new(1).process(&still(response), 0, [&mut sound[..]]);
            for (sample, original) in sound.into_iter().zip(original) {
                assert_eq!(sample.into().to_bits(), original.into().to_bits());
            }
        }
    }
    check::<f32>();
    check::<f64>();
}

#[test]
fn a_long_way_between_far_filters_stays_between_them() {
    // So slow that the states follow, and all of it in one step.
    const LONG: usize = 1 << 17;
    let band = |kind, hertz, q, gain| Band {
        kind,
        hertz,
        q,
        gain,
    };
    let low_cut = band(FilterKind::LowCut, 300.0, 4.0, 0.0);
    let bell = band(FilterKind::Bell, 6_000.0, 5.0, 18.0);
    let dip = band(FilterKind::Bell, 500.0, 0.5, -18.0);
    let shelf = band(FilterKind::LowShelf, 8_000.0, 0.5, 12.0);
    for (from, to) in [(low_cut, bell), (bell, dip), (dip, shelf)] {
        // Whole cycles in each window.
        for tone in [250.0, 1_500.0, 6_000.0] {
            let ends = [from, to].map(|band| levels(&band, 48_000, &[tone])[0]);
            let (low, high) = (math::min(ends[0], ends[1]), math::max(ends[0], ends[1]));
            let mut sound: Vec<f64> = (0..LONG)
                .map(|place| math::sin(TAU * tone / 48_000.0 * number(place)))
                .collect();
            let line = ResponseLine::new(
                from.response(rate(48_000)),
                to.response(rate(48_000)),
                ControlStep::new(LONG).expect("a power of two"),
            );
            Filter::new(1).process(&line, 0, [&mut sound[..]]);
            for sound in sound.chunks_exact(960).skip(3) {
                let power: f64 = sound.iter().map(|sample| sample * sample).sum();
                let level = db((power / 480.0).sqrt());
                assert!(
                    level > low - 0.02 && level < high + 0.02,
                    "{from:?} to {to:?} at {tone} Hz: {level} dB, not {ends:?}"
                );
            }
        }
    }
}

#[test]
fn a_moving_band_goes_where_it_is_told() {
    let bell = |gain| Band {
        kind: FilterKind::Bell,
        hertz: 1_000.0,
        q: 1.0,
        gain,
    };
    let line = |from: f64, to: f64| {
        let [from, to] = [from, to].map(|gain| bell(gain).response(rate(48_000)));
        ResponseLine::new(from, to, step())
    };
    let mut band = MovingBand::new(bell(3.0), rate(48_000), step());
    assert_eq!(*band.line(), line(3.0, 3.0));
    // On from the last value, back to an earlier one, by a leap, and still.
    for (from, to) in [(3.0, 6.0), (6.0, 3.0), (-9.0, 12.0), (12.0, 12.0)] {
        band.begin(bell(from), bell(to));
        assert_eq!(*band.line(), line(from, to), "{from} to {to}");
    }
}

#[test]
fn half_of_a_way_is_the_same_in_a_step_of_any_length() {
    let band = |gain| Band {
        kind: FilterKind::Bell,
        hertz: 1_000.0,
        q: 1.0,
        gain,
    };
    let (from, to) = (
        band(-12.0).response(rate(48_000)),
        band(12.0).response(rate(48_000)),
    );
    // The first of two samples lies halfway, as the second one of four does.
    let first_sample = |samples: usize, first: usize| {
        let step = ControlStep::new(samples).expect("a power of two");
        let mut sound = [1.0_f64];
        Filter::new(1).process(&ResponseLine::new(from, to, step), first, [&mut sound[..]]);
        sound[0].to_bits()
    };
    assert_eq!(first_sample(2, 0), first_sample(4, 1));
    assert_eq!(first_sample(2, 1), first_sample(1, 0));
}

#[test]
fn a_band_that_changes_nothing_goes_on_listening() {
    // Turned up from 0 dB, it sounds as if it had been turned up by a hair before.
    for kind in [
        FilterKind::Bell,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
    ] {
        let turned_up_from = |gain: f64| {
            let mut sound = noise::<f64>(64 * STEP);
            move_through(&mut sound, 48_000, |step| Band {
                kind,
                hertz: 200.0,
                q: 3.0,
                gain: if step < 32 { gain } else { 12.0 },
            });
            sound
        };
        for (one, other) in turned_up_from(0.0).iter().zip(turned_up_from(1e-9)) {
            assert!((one - other).abs() < 1e-6, "{kind:?}: {one} and {other}");
        }
    }
}

#[test]
fn every_channel_is_filtered_on_its_own() {
    let band = Band {
        kind: FilterKind::HighCut,
        hertz: 3_000.0,
        q: 0.7,
        gain: 0.0,
    };
    let line = still(band.response(rate(48_000)));
    let sound = noise::<f32>(5 * 256);
    for channels in 1..=5 {
        let mut together: Vec<f32> = sound[..channels * 256].to_vec();
        Filter::new(channels).process(&line, 0, together.chunks_mut(256));
        for (channel, sound) in together.chunks(256).zip(sound.chunks(256)) {
            let mut alone = sound.to_vec();
            Filter::new(1).process(&line, 0, [&mut alone[..]]);
            assert_eq!(channel, alone);
        }
    }
}

/// Filters channels of these lengths with a filter for three.
fn filter_three(lengths: &[usize]) {
    let band = Band {
        kind: FilterKind::Bell,
        hertz: 1_000.0,
        q: 1.0,
        gain: 6.0,
    };
    let mut sound = [0.0_f32; 4 * STEP];
    let channels = sound.chunks_mut(STEP).zip(lengths);
    let channels = channels.map(|(sound, length)| &mut sound[..*length]);
    Filter::new(3).process(&still(band.response(rate(48_000))), 0, channels);
}

#[test]
#[should_panic(expected = "a channel is missing")]
fn a_missing_channel_is_noticed() {
    filter_three(&[8, 8]);
}

#[test]
#[should_panic(expected = "too many channels")]
fn a_channel_too_many_is_noticed() {
    filter_three(&[8, 8, 8, 8]);
}

#[test]
#[should_panic(expected = "samples in a channel")]
fn a_channel_of_another_length_is_noticed() {
    filter_three(&[8, 8, 9]);
}

/// Lets a band move from step to step while it filters.
fn move_through(sound: &mut [f64], hz: u32, band: impl Fn(usize) -> Band) {
    let response = |step| band(step).response(rate(hz));
    let mut filter = Filter::new(1);
    for (place, sound) in sound.chunks_mut(STEP).enumerate() {
        let line = ResponseLine::new(response(place), response(place + 1), step());
        filter.process(&line, 0, [sound]);
    }
}

#[test]
fn moving_adds_no_steps_to_the_sound() {
    // Six swings a second at 48 kHz.
    const SAMPLES: usize = 8192;
    for (hz, hertz, q) in [
        (48_000, 1_000.0, 0.8),
        (44_100, 13_200.0, 0.5),
        (96_000, 28_000.0, 1.0),
    ] {
        // A bell that moves gets a little wider within each step, as it stays between the two ends.
        for (kind, limits) in [
            (FilterKind::LowCut, [-102.0, -95.0, -95.0]),
            (FilterKind::Bell, [-82.0, -95.0, -86.0]),
            (FilterKind::HighShelf, [-94.0, -93.0, -90.0]),
        ] {
            // What moves: the frequency by an octave both ways, the gain by 12 dB, or `q` by 2.5.
            for (moving, limit) in limits.into_iter().enumerate() {
                for tone in [1_000.0, 19_000.0] {
                    let tone = bin(tone / f64::from(hz), SAMPLES);
                    let mut sound: Vec<f64> = (0..2 * SAMPLES)
                        .map(|place| sine(tone, SAMPLES, place))
                        .collect();
                    move_through(&mut sound, hz, |step| {
                        let swing = sine(1, SAMPLES / STEP, step);
                        let along = |parameter| if parameter == moving { swing } else { 0.0 };
                        Band {
                            kind,
                            hertz: hertz * math::exp2(along(0)),
                            q: q * math::powf(2.5, along(2)),
                            gain: if moving == 1 { 12.0 * swing } else { 12.0 },
                        }
                    });
                    // Close to the tone is what the movement itself does.
                    let near = bin(1_000.0 / f64::from(hz), SAMPLES);
                    let far = spectrum(&sound[SAMPLES..])
                        .into_iter()
                        .enumerate()
                        .filter(|(bin, _)| bin.abs_diff(tone) > near)
                        .fold(0.0, |highest, (_, level)| math::max(level, highest));
                    let far = db(far);
                    assert!(far < limit, "{kind:?} {hertz} Hz, {moving} moves: {far} dB");
                }
            }
        }
    }
}

#[test]
fn a_moving_filter_stays_between_its_two_ends() {
    // From one hertz, `q` and gain to others, and a tone.
    for (hz, kind, from, to, tone) in [
        (
            48_000,
            FilterKind::HighShelf,
            (18_000.0, 0.5, 18.0),
            (19_000.0, 0.5, 18.0),
            10_000.0,
        ),
        (
            48_000,
            FilterKind::HighShelf,
            (16_000.0, 0.5, 0.0),
            (16_000.0, 0.5, 18.0),
            14_000.0,
        ),
        (
            48_000,
            FilterKind::LowShelf,
            (12_000.0, 0.5, 0.0),
            (12_000.0, 0.5, -12.0),
            15_000.0,
        ),
        (
            44_100,
            FilterKind::HighShelf,
            (12_000.0, 0.5, 6.0),
            (12_000.0, 0.5, 18.0),
            18_000.0,
        ),
        (
            44_100,
            FilterKind::HighCut,
            (11_000.0, 0.5, 0.0),
            (12_000.0, 0.5, 0.0),
            15_000.0,
        ),
        (
            48_000,
            FilterKind::HighShelf,
            (15_000.0, 0.3, 12.0),
            (15_000.0, 0.8, 12.0),
            19_000.0,
        ),
    ] {
        // Short enough to see a detour within one step, with whole cycles of each tone.
        let window = usize::try_from(hz / 1_000).expect("a small number");
        let window = if hz == 44_100 { 147 } else { window };
        let steps = 750;
        let mut sound: Vec<f64> = (0..steps * STEP)
            .map(|place| math::sin(TAU * tone / f64::from(hz) * number(place)))
            .collect();
        let band = |step: usize| {
            let share = math::min(number(step) / number(steps), 1.0);
            let way = |from: f64, to: f64| from + (to - from) * share;
            Band {
                kind,
                hertz: way(from.0, to.0),
                q: way(from.1, to.1),
                gain: way(from.2, to.2),
            }
        };
        move_through(&mut sound, hz, band);
        let ends = [
            levels(&band(0), hz, &[tone])[0],
            levels(&band(steps), hz, &[tone])[0],
        ];
        let (lowest, highest) = (math::min(ends[0], ends[1]), math::max(ends[0], ends[1]));
        for sound in sound.chunks_exact(window).skip(20) {
            let power: f64 = sound.iter().map(|sample| sample * sample).sum();
            let level = db((2.0 * power / number(window)).sqrt());
            let is_between = level > lowest - 0.05 && level < highest + 0.05;
            assert!(
                is_between,
                "{kind:?} from {from:?} to {to:?}: {level} dB, not {ends:?}"
            );
        }
    }
}

#[test]
fn a_filter_stays_bounded_whatever_it_does() {
    let mut chance = noise::<f64>(20_000).into_iter();
    let mut between = |low: f64, high: f64| {
        let share = f64::midpoint(chance.next().unwrap(), 1.0);
        low * math::powf(high / low, share)
    };
    for hz in [8_000, 44_100, 192_000] {
        let mut filter = Filter::new(1);
        let mut response = None;
        for (place, mut sound) in noise::<f64>(1_000 * STEP)
            .chunks(STEP)
            .map(<[f64]>::to_vec)
            .enumerate()
        {
            // Everything jumps in each step, to anywhere.
            let band = Band {
                kind: KINDS[place % KINDS.len()],
                hertz: between(10.0, 40_000.0),
                q: between(0.1, 40.0),
                gain: db(between(0.05, 20.0)),
            };
            let next = band.response(rate(hz));
            let line = ResponseLine::new(response.unwrap_or(next), next, step());
            response = Some(next);
            filter.process(&line, 0, [&mut sound[..]]);
            // 26 dB of gain and as much from a high `q`, for noise at full scale. This also finds what
            // is not a number.
            let is_bounded = sound.iter().all(|sample| sample.abs() < 1_000.0);
            assert!(is_bounded, "{band:?} at {hz} Hz: {sound:?}");
        }
    }
}

#[test]
fn low_frequencies_at_high_rates_need_no_f64() {
    let band = Band {
        kind: FilterKind::Bell,
        hertz: 20.0,
        q: 10.0,
        gain: 18.0,
    };
    let line = still(band.response(rate(192_000)));
    let mut single = noise::<f32>(100_000);
    let mut double: Vec<f64> = single.iter().map(|sample| f64::from(*sample)).collect();
    Filter::new(1).process(&line, 0, [&mut single[..]]);
    Filter::new(1).process(&line, 0, [&mut double[..]]);
    let highest = single
        .iter()
        .zip(double)
        .fold(0.0, |highest, (single, double)| {
            math::max((f64::from(*single) - double).abs(), highest)
        });
    // One rounding at the end, and no more.
    assert!(db(highest) < -138.0, "{} dB", db(highest));
}

#[test]
fn no_value_of_a_band_breaks_a_filter() {
    for value in [0.0, -1.0, 1e-300, 1e300, f64::INFINITY, f64::NAN] {
        for kind in KINDS {
            for (hertz, q, gain) in [
                (value, 1.0, 6.0),
                (1_000.0, value, 6.0),
                (1_000.0, 1.0, value),
            ] {
                let band = Band {
                    kind,
                    hertz,
                    q,
                    gain,
                };
                let line = still(band.response(rate(48_000)));
                let mut sound = [0.5_f32; STEP];
                Filter::new(1).process(&line, 0, [&mut sound[..]]);
                assert!(
                    sound.iter().all(|sample| sample.abs() < 1e7),
                    "{band:?}: {sound:?}"
                );
            }
        }
    }
}

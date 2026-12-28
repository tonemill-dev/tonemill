//! Lines that delay, read at whole places and between them.

use std::f64::consts::TAU;

use tonemill_core::{Line, math};
use tonemill_nodes::tools::{DelayLine, Interpolator, Memory};

use crate::support::{STEP, db, noise, number, spectrum, step};

#[test]
fn whole_delays_give_back_every_bit() {
    const LONGEST: usize = 100;
    let sound = noise::<f32>(32 * STEP);
    let interpolator = Interpolator::new();
    for delay in [0, 1, 16, 31, 32, 99, LONGEST, LONGEST + 1, 5_000] {
        let mut line = DelayLine::new(LONGEST, STEP);
        let still = Line::new(number(delay), number(delay), step());
        let (mut read, mut between) = (Vec::new(), Vec::new());
        for sound in sound.chunks(STEP) {
            let mut stretch = [0.0; STEP];
            line.write(sound);
            line.read(delay, &mut stretch);
            read.extend(stretch);
            line.read_between(&interpolator, still, 0, &mut stretch);
            between.extend(stretch);
            line.advance(STEP);
        }
        let late = |delay: usize| {
            let mut late = vec![0.0; delay];
            late.extend(&sound[..sound.len() - delay]);
            late
        };
        assert_eq!(read, late(delay.min(LONGEST)), "delay {delay}");
        // Between places it has to see 16 samples ahead.
        assert_eq!(between, late(delay.clamp(16, LONGEST)), "delay {delay}");
    }
}

#[test]
fn a_loop_repeats_every_bit() {
    // It reads before it writes, with the shortest delay that this allows.
    let mut line = DelayLine::new(STEP, STEP);
    let first = noise::<f64>(STEP);
    line.write(&first);
    line.advance(STEP);
    for _ in 0..50 {
        let mut echo = [0.0; STEP];
        line.read(STEP, &mut echo);
        assert_eq!(echo, first[..]);
        line.write(&echo);
        line.advance(STEP);
    }
}

#[test]
fn between_the_samples_a_sine_stays_a_sine() {
    let interpolator = Interpolator::new();
    // In parts of Nyquist: 9.6 and 19.2 kHz at 48 kHz.
    for (tone, limit) in [(0.05, -98.0), (0.4, -98.0), (0.8, -85.0)] {
        let wave = |place: f64| math::sin(TAU * tone / 2.0 * place);
        for part in [0.001, 0.25, 0.5, 0.77] {
            let delay = 40.0 + part;
            let mut line = DelayLine::new(41, STEP);
            for start in (0..10 * STEP).step_by(STEP) {
                let sound: [f64; STEP] = std::array::from_fn(|place| wave(number(start + place)));
                line.write(&sound);
                let mut read = [0.0; STEP];
                line.read_between(&interpolator, Line::new(delay, delay, step()), 0, &mut read);
                line.advance(STEP);
                for (place, sample) in read.iter().enumerate().filter(|_| start > 3 * STEP) {
                    let error = (sample - wave(number(start + place) - delay)).abs();
                    assert!(db(error) < limit, "{tone} at {delay}: {} dB", db(error));
                }
            }
        }
    }
}

/// Reads a sine at a steady `speed`. The results are the largest error, and the level of the
/// strongest false tone below 0.9 of Nyquist. The tone is in parts of the sample rate, before it
/// bends.
fn bend(interpolator: &Interpolator<f64>, tone: f64, speed: f64) -> (f64, f64) {
    const SAMPLES: usize = 2048;
    // The bent tone gets a bin of its own.
    let bent = (tone * speed * number(SAMPLES)).round();
    let turn = TAU * bent / (number(SAMPLES) * speed);
    let away = 1.0 - speed;
    let longest = number(SAMPLES) * away.abs() + 200.0;
    let start = if away < 0.0 { longest } else { 100.0 };

    let mut line = DelayLine::new(20_000, STEP);
    let mut read = Vec::new();
    let mut error = 0.0;
    let warm = 10_000 / STEP * STEP;
    for place in (0..warm + SAMPLES).step_by(STEP) {
        let sound: [f64; STEP] = std::array::from_fn(|n| math::sin(turn * number(place + n)));
        line.write(&sound);
        if let Some(moved) = place.checked_sub(warm) {
            let delay = |place: usize| start + away * number(place);
            let line_of_delays = Line::new(delay(moved), delay(moved + STEP), step());
            let mut stretch = [0.0; STEP];
            line.read_between(interpolator, line_of_delays, 0, &mut stretch);
            for (n, sample) in stretch.iter().enumerate() {
                let exact = math::sin(turn * (number(place + n) - delay(moved + n + 1)));
                error = math::max((sample - exact).abs(), error);
            }
            read.extend(stretch);
        }
        line.advance(STEP);
    }

    let spectrum = spectrum(&read);
    let tone = (0..SAMPLES / 2).find(|bin| (number(*bin) - bent.abs()).abs() < 0.5);
    let rest = spectrum.iter().enumerate().take(SAMPLES * 9 / 20);
    let highest = rest
        .filter(|(bin, _)| Some(*bin) != tone)
        .fold(0.0, |highest, (_, level)| math::max(*level, highest));
    (db(error), db(highest))
}

#[test]
fn bending_leaves_no_false_tones() {
    let interpolator = Interpolator::new();
    for rate in [44_100.0, 48_000.0] {
        for tone in [1_000.0, 10_000.0, 18_000.0] {
            for speed in [-2.2, -0.5, 0.5, 0.97, 1.04, 1.09, 1.5, 2.2, 3.0, 3.7] {
                let (error, highest) = bend(&interpolator, tone / rate, speed);
                assert!(highest < -90.0, "{tone} Hz, {speed} times: {highest} dB");
                // What stays far enough below Nyquist is exact.
                if tone * speed.abs() < 0.7 * rate / 2.0 {
                    assert!(error < -80.0, "{tone} Hz, {speed} times: {error} dB");
                }
            }
        }
    }
}

#[test]
fn a_place_that_moves_beyond_the_ends_is_held_there() {
    let interpolator = Interpolator::new();
    let sound = noise::<f64>(10 * STEP);
    let mut line = DelayLine::new(100, STEP);
    for sound in sound.chunks(STEP) {
        line.write(sound);
        line.advance(STEP);
    }
    line.write(&[0.0; STEP]);
    // Slow enough that nothing has to be filtered out.
    for (from, to, held) in [(120.0, 119.0, 100), (3.0, 2.0, 16), (-5.0, -6.0, 16)] {
        let (mut moving, mut standing) = ([0.0; STEP], [0.0; STEP]);
        line.read_between(&interpolator, Line::new(from, to, step()), 0, &mut moving);
        line.read(held, &mut standing);
        assert_eq!(moving, standing, "from {from} to {to}");
    }
    // Neither can anything else make it reach further.
    for (from, to) in [(f64::NAN, 50.0), (50.0, f64::INFINITY), (1e300, -1e300)] {
        let mut read = [0.0; STEP];
        line.read_between(&interpolator, Line::new(from, to, step()), 0, &mut read);
    }
}

#[test]
fn a_slight_bend_keeps_the_highs() {
    let interpolator = Interpolator::new();
    for speed in [0.96, 0.99, 1.02, 1.04] {
        let (error, _) = bend(&interpolator, 18_000.0 / 48_000.0, speed);
        assert!(error < -85.0, "{speed} times: {error} dB");
    }
}

#[test]
fn a_bend_a_little_faster_folds_nothing_back() {
    let interpolator = Interpolator::new();
    for speed in [1.12, 1.2, 1.3] {
        let (_, highest) = bend(&interpolator, 23_000.0 / 48_000.0, speed);
        assert!(highest < -90.0, "{speed} times: {highest} dB");
    }
}

#[test]
fn a_fast_bend_up_to_the_latest_sample_keeps_the_level() {
    let interpolator = Interpolator::new();
    // Too short to fill the line, so that there is silence ahead of it.
    let mut line = DelayLine::new(100, STEP);
    let mut read = [0.0_f64; STEP];
    for _ in 0..7 {
        line.write(&[1.0; STEP]);
        line.read_between(&interpolator, Line::new(64.0, 0.0, step()), 0, &mut read);
        line.advance(STEP);
    }
    for sample in read {
        assert!((sample - 1.0).abs() < 1e-4, "{sample}");
    }
}

#[test]
fn a_line_is_silent_once_nothing_can_be_read_any_more() {
    // No part of the ring, so that some of them lie across its end.
    const STEP: usize = 27;
    let interpolator = Interpolator::new();
    let mut line = DelayLine::new(300, STEP);
    let is_heard = |line: &DelayLine<f32>| {
        // The longest delay, and the highest speed that looks furthest back.
        [(300.0, 300.0), (300.0, 180.0)]
            .into_iter()
            .any(|(from, to)| {
                let mut read = [0.0; STEP];
                line.read_between(&interpolator, Line::new(from, to, step()), 0, &mut read);
                read.iter().any(|sample| *sample != 0.0)
            })
    };
    // Often enough to come around.
    for _ in 0..4 {
        line.write(&[1.0; STEP]);
        line.advance(STEP);
        // Quieter than -300 dB, which is silence.
        let mut quiet = [1e-20; STEP];
        let mut steps = 0;
        while !line.end_step() {
            steps += 1;
            assert!(steps < 20);
            line.write(&quiet);
            line.advance(STEP);
            quiet = [0.0; STEP];
        }
        assert!(steps * STEP > 300);
        line.write(&[0.0; STEP]);
        assert!(!is_heard(&line));
    }
}

#[test]
#[should_panic(expected = "the stretch is too long")]
fn a_stretch_that_would_overwrite_the_past_is_noticed() {
    DelayLine::new(1_000, STEP).write(&[0.0_f32; STEP + 1]);
}

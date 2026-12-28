//! When a burst of noise is heard, and how loud.

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, SampleRate, math};
use tonemill_nodes::tools::{Blow, Burst, Memory, Strokes};

use crate::support::{db, number, rate, spectrum};

const BLOW: Blow = Blow {
    band: [1_000.0, 4_000.0],
    rise: 0.0,
    fall: 1.0,
    level: 0.1,
    strokes: Strokes::NONE,
};

fn burst(rate: SampleRate) -> Burst {
    Burst::new(rate, ControlStep::for_rate(rate))
}

/// The mean levels in decibels of each 5 ms.
fn levels(burst: &mut Burst, hz: u32, parts: usize) -> Vec<f64> {
    let samples = hz as usize / 200;
    let level = |_| {
        let mut sound = vec![0.0_f64; samples];
        burst.add_to(&mut sound);
        let power: f64 = sound.iter().map(|sample| sample * sample).sum();
        db((power / number(samples)).sqrt())
    };
    (0..parts).map(level).collect()
}

#[test]
fn it_is_as_loud_as_told_and_falls_in_its_time_at_every_rate() {
    for hz in [44_100, 48_000, 192_000] {
        // Many of them, as the level of noise varies.
        let mut mean = vec![0.0; 100];
        for key in 0..200 {
            let mut burst = burst(rate(hz));
            burst.strike(Chance::new(key), &BLOW, BLOW.band);
            for (mean, level) in mean.iter_mut().zip(levels(&mut burst, hz, 100)) {
                *mean += math::db_to_gain(2.0 * level) / 200.0;
            }
        }
        for (part, power) in mean.iter().enumerate().skip(1) {
            let wanted = -20.0 - 60.0 * 0.005 * (number(part) + 0.5);
            let found = 0.5 * db(*power);
            assert!((found - wanted).abs() < 0.8, "{hz} Hz, {part}: {found}");
        }
    }
}

#[test]
fn it_stays_in_its_band() {
    let blow = Blow {
        fall: f64::INFINITY,
        ..BLOW
    };
    let mut burst = burst(rate(48_000));
    let mut power = [0.0; 3];
    for key in 0..20 {
        burst.strike(Chance::new(key), &blow, blow.band);
        let mut sound = vec![0.0; 4_096];
        burst.add_to(&mut sound);
        for (bin, line) in spectrum(&sound).into_iter().enumerate() {
            let hertz = number(bin) * 48_000.0 / 4_096.0;
            let bands = [0.0..250.0, 1_000.0..4_000.0, 16_000.0..24_000.0];
            if let Some(band) = bands.iter().position(|band| band.contains(&hertz)) {
                power[band] += line * line / (bands[band].end - bands[band].start);
            }
        }
    }
    let [low, within, high] = power.map(|power| 0.5 * db(power));
    assert!(low < within - 24.0 && high < within - 24.0, "{power:?}");
}

#[test]
fn each_stroke_is_heard_by_itself() {
    let strokes = Strokes {
        count: 2,
        apart: 0.05,
        fall: 0.03,
        together: f64::INFINITY,
    };
    let blow = Blow {
        strokes,
        fall: 0.2,
        ..BLOW
    };
    let mut burst = burst(rate(48_000));
    burst.strike(Chance::new(1), &blow, blow.band);
    let levels = levels(&mut burst, 48_000, 100);
    for start in [0, 10, 20] {
        assert!(levels[start] > -30.0, "{levels:?}");
    }
    for end in [9, 19] {
        assert!(levels[end] < levels[end + 1] - 40.0, "{levels:?}");
    }
    // The last one falls more slowly.
    assert!(levels[29] > levels[20] - 25.0, "{levels:?}");
}

#[test]
fn it_is_damped_and_ends() {
    let steps = |decay: f64, damped: f64| {
        let mut burst = burst(rate(48_000));
        burst.strike(Chance::new(1), &BLOW, BLOW.band);
        burst.go_to(BLOW.band, decay, damped);
        let mut sound = [0.0_f32; 32];
        let mut is_over = |burst: &mut Burst| {
            burst.add_to(&mut sound);
            burst.end_step()
        };
        let steps = (0..10_000).position(|_| is_over(&mut burst));
        assert!(burst.is_over() && burst.level() == 0.0);
        steps.expect("an end")
    };
    // To -180 dB, of which 60 take a second.
    assert!((4_400..4_600).contains(&steps(1.0, 0.0)));
    assert!((2_200..2_300).contains(&steps(0.5, 0.0)));
    assert!((400..450).contains(&steps(1.0, 9.5)));
}

/// Numbers next to 0 make some processors many times slower.
#[test]
fn it_keeps_no_number_next_to_nothing() {
    let blow = Blow {
        rise: 0.000_1,
        fall: 4.0,
        ..BLOW
    };
    let mut burst = burst(rate(48_000));
    burst.strike(Chance::new(1), &blow, blow.band);
    for _ in 0..1_500 {
        burst.add_to(&mut [0.0_f64; 32]);
        burst.end_step();
    }
    let state = format!("{burst:?}");
    let numbers = state.split(|sign: char| !(sign.is_ascii_digit() || ".e-".contains(sign)));
    let is_tiny = |number: &f64| *number != 0.0 && number.abs() < 1e-30;
    let tiny: Vec<_> = (numbers.filter_map(|number| number.parse().ok()))
        .filter(is_tiny)
        .collect();
    assert!(tiny.is_empty() && !burst.is_over(), "{tiny:?}");
}

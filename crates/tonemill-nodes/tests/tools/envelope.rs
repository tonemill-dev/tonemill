//! Envelopes from the start of a note to its end.

use tonemill_core::{Line, math};
use tonemill_nodes::tools::{Envelope, EnvelopeTimes, Memory};

use crate::support::{STEP, db, number, rate, step};

/// At 48 kHz: 480, 960 and 1,920 samples.
const TIMES: EnvelopeTimes = EnvelopeTimes {
    attack: 0.01,
    decay: 0.02,
    release: 0.04,
};

/// The next levels, with a sustain that stands still, and whether nothing is left then.
fn levels(
    envelope: &mut Envelope,
    times: EnvelopeTimes,
    sustain: f64,
    steps: usize,
) -> (Vec<f64>, bool) {
    let rates = times.rates(rate(48_000));
    let mut levels = vec![0.0; steps * STEP];
    let mut is_silent = false;
    for levels in levels.chunks_mut(STEP) {
        envelope.process(&rates, Line::new(sustain, sustain, step()), 0, levels);
        is_silent = envelope.end_step();
    }
    (levels, is_silent)
}

fn started() -> Envelope {
    let mut envelope = Envelope::default();
    envelope.start();
    envelope
}

fn near(found: f64, wanted: f64) {
    assert!((found - wanted).abs() < 1e-9, "{found} is not {wanted}");
}

#[test]
fn every_part_takes_its_time_and_has_its_shape() {
    let mut envelope = started();
    let (attack, _) = levels(&mut envelope, TIMES, 0.25, 15);
    assert_eq!(attack.iter().position(|level| *level >= 1.0), Some(479));
    // It rises all the time, and ever more slowly: by about 4.5 times.
    let rises: Vec<f64> = attack.windows(2).map(|two| two[1] - two[0]).collect();
    assert!(rises.windows(2).all(|two| two[0] > two[1] && two[1] > 0.0));
    near(attack[0] / rises[478], math::exp(1.5 * 479.0 / 480.0));

    let (decay, _) = levels(&mut envelope, TIMES, 0.25, 31);
    near(decay[959], 0.25);
    assert!(decay[958] > 0.25);
    assert_eq!(decay[960..], [0.25; 32]);
    // The same number of decibels in each moment, which would be 60 at the end.
    for (part, sample) in [(0.25, 239), (0.5, 479), (0.75, 719)] {
        let left = db((decay[sample] - 0.25) / 0.75);
        assert!((left + 60.0 * part).abs() < 1.8, "{left} dB after {part}");
    }

    envelope.release();
    let (release, is_silent) = levels(&mut envelope, TIMES, 0.25, 60);
    assert!(release[1_918] > 0.0 && is_silent);
    near(release[1_919], 0.0);
    let left = db(release[959] / 0.25);
    assert!(
        (left + 30.0).abs() < 0.3,
        "{left} dB after half of the release"
    );
}

#[test]
fn a_note_can_end_in_every_part() {
    for steps in 0..60 {
        for is_fade in [false, true] {
            let mut envelope = started();
            let (before, _) = levels(&mut envelope, TIMES, 0.25, steps);
            let last = before.last().copied().unwrap_or(0.0);
            near(envelope.level(), last);
            let samples: usize = if is_fade {
                envelope.fade();
                240
            } else {
                envelope.release();
                1_920
            };
            // A second end changes nothing, and in a fade neither end does.
            let mut other = envelope;
            other.release();
            if is_fade {
                other.fade();
            }
            assert_eq!(other, envelope);

            let (after, is_silent) = levels(&mut envelope, TIMES, 0.25, samples.div_ceil(STEP));
            assert!(is_silent && envelope.is_over(), "after {steps} steps");
            assert_eq!(envelope, Envelope::default());
            let steepest = if is_fade { 1.51 / 240.0 } else { 7.0 / 1_920.0 };
            let mut before = last;
            for (sample, level) in after.into_iter().enumerate() {
                let fall = before - level;
                assert!(fall >= 0.0 && fall <= last * steepest, "{sample}: {fall}");
                assert!(
                    last == 0.0 || (level > 0.0) == (sample + 1 < samples),
                    "{sample}"
                );
                before = level;
            }
        }
    }
    // Nothing starts by itself.
    let mut envelope = Envelope::default();
    envelope.release();
    envelope.fade();
    assert!(envelope.end_step());
}

#[test]
fn a_fade_begins_and_ends_softly() {
    let mut envelope = started();
    levels(&mut envelope, TIMES, 1.0, 100);
    envelope.fade();
    // Another release does not matter to it.
    let (fade, _) = levels(&mut envelope, EnvelopeTimes::default(), 1.0, 8);
    for (sample, level) in fade.iter().enumerate().take(240) {
        let left = 1.0 - number(sample + 1) / 240.0;
        let soft = left * left * (3.0 - 2.0 * left);
        assert!((level - soft).abs() < 0.003, "{sample}: {level}, {soft}");
    }

    // Sound without an envelope fades in the same way.
    let mut fading = Envelope::fading();
    assert_eq!(fading.level().to_bits(), 1.0_f64.to_bits());
    let (other, _) = levels(&mut fading, EnvelopeTimes::default(), 1.0, 8);
    assert_eq!(other, fade);
    assert!(fading.is_over());
}

#[test]
fn it_follows_its_times_and_its_sustain_while_they_move() {
    // Half of the attack in 480 samples, and the rest as if it took 4,800.
    let mut envelope = started();
    let (fast, _) = levels(&mut envelope, TIMES, 0.5, 5);
    let slower = EnvelopeTimes {
        attack: 0.1,
        ..TIMES
    };
    let (slow, _) = levels(&mut envelope, slower, 0.5, 200);
    let place = slow.iter().position(|level| *level >= 1.0).expect("an end");
    assert_eq!(place + 1, (480 - 160) * 10);
    let steps = (fast[159] - fast[158]) / (slow[0] - fast[159]);
    assert!((steps - 10.0).abs() < 0.1, "{steps} times as fast");

    // Both the decay and what follows lead to where the sustain is.
    let rates = EnvelopeTimes {
        attack: 0.0,
        decay: 0.001,
        release: 1.0,
    }
    .rates(rate(48_000));
    let mut envelope = started();
    let sustain = |step: usize| number(step % 5) / 5.0;
    for index in 0..20 {
        let line = Line::new(sustain(index), sustain(index + 1), step());
        let (mut levels, mut wanted) = ([0.0; STEP], [0.0; STEP]);
        envelope.process(&rates, line, 0, &mut levels);
        line.write(0, &mut wanted);
        if index == 0 {
            near(levels[0], 1.0);
        } else if index > 1 {
            assert_eq!(levels, wanted);
        }
    }
}

#[test]
fn the_rate_only_says_how_many_samples_there_are() {
    let mut envelope = started();
    let mut levels = [0.0; 1_024];
    let sustain = Line::new(0.5, 0.5, step());
    envelope.process(&TIMES.rates(rate(96_000)), sustain, 0, &mut levels);
    assert_eq!(levels.iter().position(|level| *level >= 1.0), Some(959));
}

/// The largest change from one level to the next, the first one from `before`.
fn steepest(before: f64, levels: &[f64]) -> f64 {
    let all: Vec<f64> = std::iter::once(before)
        .chain(levels.iter().copied())
        .collect();
    let changes = all.windows(2).map(|two| (two[1] - two[0]).abs());
    changes.fold(0.0, math::max)
}

#[test]
fn nothing_jumps_when_times_change_or_a_note_starts_again() {
    /// What 60 dB in 1 ms take away in the first sample.
    const FASTEST: f64 = 0.14;
    let none = EnvelopeTimes::default();
    for shorter in [
        none,
        EnvelopeTimes {
            attack: 1e-4,
            decay: 1e-4,
            release: 1e-4,
        },
    ] {
        // In the attack, in the decay and in the release.
        for (steps, is_released) in [(5, false), (20, false), (5, true), (100, true)] {
            let mut envelope = started();
            levels(&mut envelope, TIMES, 0.5, steps);
            if is_released {
                envelope.release();
                levels(&mut envelope, TIMES, 0.5, 1);
            }
            let before = envelope.level();
            let (after, _) = levels(&mut envelope, shorter, 0.5, 4);
            let change = steepest(before, &after);
            assert!(
                change < FASTEST,
                "{shorter:?} after {steps} steps: {change}"
            );
            // It has arrived in 1 ms.
            let end = if is_released { 0.0 } else { 0.5 };
            near(after[4 * STEP - 1], end);
        }

        // A note that starts again begins where the one before stands, whatever the attack is.
        let mut envelope = started();
        levels(&mut envelope, TIMES, 0.5, 100);
        envelope.release();
        levels(&mut envelope, TIMES, 0.5, 10);
        let before = envelope.level();
        assert!((0.1..0.4).contains(&before));
        envelope.start();
        let (after, _) = levels(&mut envelope, shorter, 0.5, 4);
        let change = steepest(before, &after);
        assert!(change < FASTEST, "{shorter:?}: {change} at another start");
    }

    // An attack that was short from the start keeps its time.
    let short = EnvelopeTimes {
        attack: 0.000_5,
        ..TIMES
    };
    let (attack, _) = levels(&mut started(), short, 0.5, 1);
    assert_eq!(attack.iter().position(|level| *level >= 1.0), Some(23));
}

#[test]
fn without_an_attack_it_is_there_at_once() {
    for none in [0.0, -1.0, f64::NAN, 1e-9] {
        let times = EnvelopeTimes {
            attack: none,
            decay: none,
            release: none,
        };
        let mut envelope = started();
        let (held, is_silent) = levels(&mut envelope, times, 1.0, 1);
        assert_eq!((held, is_silent), (vec![1.0; STEP], false));
        // A release takes 1 ms, which is 48 samples.
        envelope.release();
        let (released, is_silent) = levels(&mut envelope, times, 1.0, 2);
        assert!(
            released[46] > 0.0 && steepest(1.0, &released) < 0.14,
            "{released:?}"
        );
        assert_eq!((released[47..].to_vec(), is_silent), (vec![0.0; 17], true));
    }
    let endless = EnvelopeTimes {
        attack: f64::INFINITY,
        ..TIMES
    };
    let (levels, is_silent) = levels(&mut started(), endless, 0.5, 10);
    assert_eq!((levels, is_silent), (vec![0.0; 10 * STEP], false));
}

#[test]
fn a_held_note_waits_for_its_sustain() {
    let mut envelope = started();
    levels(&mut envelope, TIMES, 0.7, 100);
    for _ in 0..3 {
        // Silent, but not over.
        let (silence, is_silent) = levels(&mut envelope, TIMES, 0.0, 1);
        assert_eq!((silence, is_silent), (vec![0.0; STEP], true));
        assert!(!envelope.is_over());
        let (back, is_silent) = levels(&mut envelope, TIMES, 0.7, 1);
        assert_eq!((back, is_silent), (vec![0.7; STEP], false));
    }
    // Its end is also an end if nothing sounds then.
    levels(&mut envelope, TIMES, 0.0, 1);
    envelope.release();
    let (_, is_silent) = levels(&mut envelope, TIMES, 0.7, 1);
    assert!(is_silent && envelope.is_over());
}

#[test]
fn a_bad_sustain_is_gone_after_its_step() {
    for bad in [f64::NAN, f64::INFINITY] {
        // In the decay, and later.
        for steps in [20, 100] {
            let mut envelope = started();
            levels(&mut envelope, TIMES, 0.5, steps);
            let mut good = envelope;
            levels(&mut envelope, TIMES, bad, 1);
            levels(&mut good, TIMES, 0.5, 1);
            assert_eq!(
                levels(&mut envelope, TIMES, 0.5, 1),
                levels(&mut good, TIMES, 0.5, 1)
            );

            // Or a note ends with it.
            levels(&mut envelope, TIMES, bad, 1);
            envelope.release();
            assert_eq!(
                levels(&mut envelope, TIMES, 0.5, 1),
                (vec![0.0; STEP], true)
            );
        }
    }
}

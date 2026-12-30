//! Sines that decay, against their formula.

use std::any::type_name;
use std::f64::consts::TAU;

use tonemill_core::unit::Decibels;
use tonemill_core::{Sample, math};
use tonemill_nodes::tools::{Memory, Partial, Partials, Restrike, Tone};

use crate::support::{STEP, number, rate, step};

fn partial(hertz: f64, seconds: f64, level: f64, phase: f64) -> Partial {
    Partial {
        tone: Tone::new(hertz, seconds),
        level,
        phase,
    }
}

/// What such a partial is after so many samples.
fn exact(partial: &Partial, hz: u32, samples: usize) -> f64 {
    let seconds = number(samples) / f64::from(hz);
    // Whole cycles are taken away first, as the sine of a large number is less exact.
    let cycles = partial.tone.hertz * seconds + partial.phase;
    let level =
        partial.level * partial.tone.gain * math::powf(10.0, -3.0 * seconds / partial.tone.seconds);
    level * math::sin(TAU * (cycles - cycles.floor()))
}

fn check_minute<S: Sample>(hz: u32) {
    let partials = [
        partial(27.5, 60.0, 0.4, 0.0),
        partial(1_234.5, 45.0, 0.2, 0.1),
        partial(0.37 * f64::from(hz), 30.0, 0.1, 0.7),
    ];
    let mut tool = Partials::<S>::new(3, rate(hz), step());
    tool.strike(partials);
    let precision = if type_name::<S>() == "f32" {
        3e-7
    } else {
        1e-9
    };
    let steps = 60 * hz as usize / STEP;
    for index in 0..steps {
        let mut sound = [S::ZERO; STEP];
        tool.add_to(&mut sound);
        // A look at a few of them.
        if index % 9_973 != 0 && index != steps - 1 {
            continue;
        }
        let level = math::powf(10.0, -3.0 * number(index * STEP) / f64::from(hz) / 60.0);
        for (place, sample) in sound.into_iter().enumerate() {
            let wanted: f64 = (partials.iter())
                .map(|partial| exact(partial, hz, index * STEP + place))
                .sum();
            let wrong = (sample.into() - wanted).abs();
            assert!(
                wrong < precision * level,
                "{} at {hz}, step {index}: {wrong} of {level}",
                type_name::<S>()
            );
        }
    }
}

#[test]
fn pitch_and_decay_are_right_for_a_minute() {
    check_minute::<f32>(192_000);
    check_minute::<f64>(192_000);
}

/// Many partials, as a struck sound has.
fn many(ratio: f64) -> impl Iterator<Item = Partial> {
    (0..40).map(move |index| {
        let hertz = ratio * 90.0 * number(index + 1);
        partial(hertz, 2.0 / number(index + 1), 0.05, 0.07 * number(index))
    })
}

#[test]
fn tones_move_in_lines_and_nothing_jumps() {
    // The pitch and the gain swing, and in the middle a hand damps the sound.
    let tones = |step: usize| {
        let ratio = 1.0 + 0.3 * math::sin(TAU * number(step) / 40.0);
        let shorter = if step < 60 { 1.0 } else { 10.0 };
        many(ratio).map(move |Partial { tone, .. }| {
            Tone::new(tone.hertz, tone.seconds / shorter).with_gain(ratio)
        })
    };
    let mut tool = Partials::<f64>::new(40, rate(48_000), step());
    let mut single = Partials::<f32>::new(40, rate(48_000), step());
    tool.strike(many(1.0));
    single.strike(many(1.0));
    // Cycles and decibels that each partial has passed.
    let mut passed: Vec<_> = many(1.0).map(|partial| (partial.phase, 0.0)).collect();
    for index in 0..100 {
        // Some steps have no change.
        let (from, to) = (tones(index / 3 * 3), tones((index + 1) / 3 * 3));
        let ways: Vec<_> = from.zip(to).collect();
        tool.go_to(ways.iter().map(|way| way.1));
        single.go_to(ways.iter().map(|way| way.1));
        let (mut sound, mut single_sound) = ([0.0; STEP], [0.0; STEP]);
        tool.add_to(&mut sound);
        single.add_to(&mut single_sound);
        for (place, (sample, single)) in sound.into_iter().zip(single_sound).enumerate() {
            let mut wanted = 0.0;
            for ((cycles, decibels), (from, to)) in passed.iter_mut().zip(&ways) {
                let part = number(place + 1) / number(STEP);
                let between = |from: f64, to: f64| from + (to - from) * part;
                let gain = between(from.gain, to.gain);
                wanted += 0.05 * gain * math::db_to_gain(*decibels) * math::sin(TAU * *cycles);
                *cycles += between(from.hertz, to.hertz) / 48_000.0;
                let fall = |tone: &Tone| -60.0 / tone.seconds / 48_000.0;
                *decibels += between(fall(from), fall(to));
            }
            assert!(
                (sample - wanted).abs() < 1e-10,
                "{index}, {place}: {sample}, {wanted}"
            );
            assert!(
                (f64::from(single) - wanted).abs() < 1e-6,
                "{index}, {place}: {single}"
            );
        }
    }
}

#[test]
fn another_way_begins_where_the_last_one_stands() {
    let mut tool = Partials::<f64>::new(1, rate(48_000), step());
    // The tone of the strike, and those to which it goes, in hertz and seconds.
    let stands = [(1_000.0, 0.01), (3_000.0, 0.002), (500.0, 0.02)];
    let tone = |(hertz, seconds)| Tone::new(hertz, seconds);
    tool.strike([partial(1_000.0, 0.01, 1.0, 0.0)]);
    let mut sound = [0.0; 100];
    // Eleven samples on the first way, and then all of the second.
    tool.go_to([tone(stands[1])]);
    tool.add_to(&mut sound[..11]);
    tool.go_to([tone(stands[2])]);
    tool.add_to(&mut sound[11..]);

    let fall = |seconds: f64| -60.0 / seconds / 48_000.0;
    let mut at = (stands[0].0, fall(stands[0].1));
    let (mut from, mut cycles, mut decibels) = (at, 0.0, 0.0);
    for (sample, found) in sound.into_iter().enumerate() {
        let wanted = math::db_to_gain(decibels) * math::sin(TAU * cycles);
        assert!(
            (found - wanted).abs() < 1e-10,
            "{sample}: {found}, {wanted}"
        );
        let (to, passed) = if sample < 11 {
            (stands[1], sample + 1)
        } else {
            (stands[2], (sample - 10).min(STEP))
        };
        if sample == 11 {
            from = at;
        }
        let part = number(passed) / number(STEP);
        at.0 = from.0 + (to.0 - from.0) * part;
        at.1 = from.1 + (fall(to.1) - from.1) * part;
        cycles += at.0 / 48_000.0;
        decibels += at.1;
    }
}

#[test]
fn strikes_and_changes_can_come_at_any_sample() {
    // All that happens, with the sample at which it does.
    let play = |cut: usize| {
        let mut tool = Partials::<f32>::new(50, rate(48_000), step());
        let mut sound = Vec::new();
        let mut until = |tool: &mut Partials<f32>, end: usize| {
            while sound.len() < end {
                let mut stretch = vec![0.0; cut.min(end - sound.len())];
                tool.add_to(&mut stretch);
                sound.extend(stretch);
            }
        };
        let tones = |ratio: f64| many(ratio).map(|partial| partial.tone);
        until(&mut tool, 7);
        tool.strike(many(1.0));
        until(&mut tool, 40);
        tool.go_to(tones(1.1));
        // In the middle of the way, and then back at its end.
        until(&mut tool, 57);
        tool.go_to(tones(0.9));
        until(&mut tool, 57 + STEP);
        tool.go_to(tones(0.9));
        until(&mut tool, 140);
        // One tone only: the others stay as they are.
        tool.go_to(tones(1.0).take(1));
        until(&mut tool, 300);
        tool.strike(many(2.0).take(3));
        until(&mut tool, 400);
        (sound, tool)
    };
    let (whole, tool) = play(1_000);
    for cut in [1, 3, 16, 17] {
        assert_eq!(play(cut), (whole.clone(), tool.clone()), "cut into {cut}");
    }
    assert_eq!(whole[..7], [0.0; 7]);
    // Nothing is left of the first strike.
    let mut fresh = Partials::<f32>::new(50, rate(48_000), step());
    fresh.strike(many(2.0).take(3));
    let mut sound = [0.0; 100];
    fresh.add_to(&mut sound);
    assert_eq!(whole[300..], sound);
}

#[test]
fn nothing_folds_back() {
    let tone = |hertz| Tone::new(hertz, f64::INFINITY);
    let mut tool = Partials::<f64>::new(1, rate(48_000), step());
    tool.strike([Partial {
        tone: tone(1_000.0),
        level: 1.0,
        phase: 0.0,
    }]);
    // After the way there, for long enough to meet a peak.
    let mut highest = |hertz: f64| {
        tool.go_to([tone(hertz)]);
        let mut sound = vec![0.0; 100 * STEP];
        tool.add_to(&mut sound);
        sound[STEP..]
            .iter()
            .fold(0.0, |peak, sample| math::max(sample.abs(), peak))
    };
    assert!((highest(22_000.0) - 1.0).abs() < 0.01);
    assert!((0.3..0.7).contains(&highest(23_400.0)));
    for hertz in [24_000.0, 25_000.0, 1e300, f64::INFINITY, f64::NAN] {
        assert!(highest(hertz) < 1e-12, "{hertz}");
    }
    // Back from there it is as loud as before.
    assert!((highest(1_000.0) - 1.0).abs() < 0.01);
    // Below 0 a pitch stands still.
    assert!(highest(-100.0) <= 1.0);
}

/// Until then nothing is different.
#[test]
fn a_rest_level_ends_a_partial_once_it_is_below_it() {
    let samples = |level: Option<Decibels>| {
        let new = Partials::<f64>::new(2, rate(48_000), step());
        let mut tool = match level {
            Some(level) => new.with_rest_level(level),
            None => new,
        };
        // A gain below 1 does not count, as it can come back.
        let quiet = Tone::new(700.0, 0.6).with_gain(1e-6);
        tool.strike([
            partial(500.0, 0.3, 1.0, 0.0),
            Partial {
                tone: quiet,
                ..partial(0.0, 0.0, 1.0, 0.0)
            },
        ]);
        let mut sound = Vec::new();
        loop {
            let start = sound.len();
            sound.resize(start + STEP, 0.0);
            tool.add_to(&mut sound[start..]);
            if tool.end_step() {
                return sound;
            }
        }
    };
    let seconds = |sound: &[f64]| number(sound.len()) / 48_000.0;
    let whole = samples(None);
    let short = samples(Some(Decibels(-100.0)));
    // At 60 dB in 0.6 seconds.
    assert!((seconds(&short) - 1.0).abs() < 0.01, "{}", seconds(&short));
    assert!((seconds(&whole) - 3.0).abs() < 0.01, "{}", seconds(&whole));
    // The louder one is over after half a second.
    assert_eq!(short[..23_900], whole[..23_900]);
    let differences = short
        .iter()
        .zip(&whole)
        .map(|(one, other)| (one - other).abs());
    assert!(differences.fold(0.0, math::max) < 1.1e-5);
    assert_eq!(samples(Some(Decibels(f64::NEG_INFINITY))), whole);
}

/// What makes a partial louder than its level lets it be heard for longer.
#[test]
fn a_gain_above_one_counts_at_the_rest_level() {
    let samples = |gain: f64| {
        let new = Partials::<f64>::new(1, rate(48_000), step());
        let mut tool = new.with_rest_level(Decibels(-100.0));
        let tone = Tone::new(500.0, 0.6).with_gain(gain);
        tool.strike([Partial {
            tone,
            ..partial(0.0, 0.0, 1.0, 0.0)
        }]);
        let mut sound = [0.0; STEP];
        let steps = (1..10_000).find(|_| {
            tool.add_to(&mut sound);
            tool.end_step()
        });
        number(steps.expect("an end") * STEP)
    };
    let later = |gain| (samples(gain) - samples(1.0)) / 48_000.0;
    assert_eq!(later(0.1), 0.0);
    // 20 dB more take a third of the time in which it falls by 60.
    assert!((later(10.0) - 0.2).abs() < 0.01, "{}", later(10.0));
}

#[test]
fn partials_end_and_no_value_is_too_strange() {
    let silence = [0.0_f32; STEP];
    let new = || Partials::<f32>::new(3, rate(48_000), step());
    let steps_until_silence = |tool: &mut Partials<f32>| {
        (1..10_000).find(|_| {
            let mut sound = silence;
            tool.add_to(&mut sound);
            assert!(sound.iter().all(|sample| sample.abs() <= 2.0), "{sound:?}");
            tool.end_step()
        })
    };

    // Down to -300 dB, five times as far as 60 dB. The last one decides.
    let mut tool = new();
    assert!(tool.end_step());
    tool.strike([
        partial(500.0, 0.1, 1.0, 0.0),
        partial(700.0, 0.01, 1.0, 0.0),
    ]);
    let steps = steps_until_silence(&mut tool).expect("an end");
    assert_eq!(steps, 5 * 4_800 / STEP + 1);
    // Also if it comes after others that are over.
    tool.strike([
        partial(700.0, 0.01, 1.0, 0.0),
        partial(700.0, 1.0, 0.0, 0.0),
        partial(500.0, 0.1, 1.0, 0.0),
    ]);
    assert_eq!(steps_until_silence(&mut tool), Some(steps));
    let mut sound = silence;
    tool.add_to(&mut sound);
    assert_eq!(sound, silence);
    // The next strike finds nothing of the last one.
    let strike = |mut tool: Partials<f32>| {
        let mut sound = silence;
        tool.strike([partial(300.0, 0.1, 1.0, 0.1)]);
        tool.add_to(&mut sound);
        sound
    };
    assert_eq!(strike(tool), strike(new()));

    for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY] {
        let mut tool = new();
        tool.strike([partial(500.0, 1.0, bad, 0.0), partial(500.0, 1.0, 1.0, bad)]);
        assert_eq!(tool, new(), "{bad}");
    }
    // More than a single number can hold.
    let mut tool = new();
    tool.strike([partial(500.0, 1.0, -1e39, 0.0)]);
    assert_eq!(tool, new());
    for seconds in [f64::NAN, 0.0, -1.0, -f64::INFINITY] {
        let mut tool = new();
        tool.strike([partial(500.0, seconds, 1.0, 0.25)]);
        assert_eq!(steps_until_silence(&mut tool), Some(1), "{seconds}");
        // It can also be damped at once.
        tool.strike([partial(500.0, 1_000.0, 1.0, 0.25)]);
        tool.add_to(&mut sound);
        assert!(!tool.end_step());
        tool.go_to([Tone::new(500.0, seconds)]);
        assert_eq!(steps_until_silence(&mut tool), Some(1), "{seconds}");
    }
}

/// Each stroke takes a share of what rings and adds a sine of its own, also to a partial that is silent
/// by then.
#[test]
fn further_strokes_add_to_what_rings() {
    const LATER: usize = 1_000;
    let partials = [
        partial(700.0, 0.5, 0.4, 0.0),
        partial(1_900.0, 0.001, 0.4, 0.0),
    ];
    let strokes = [(0.5, 0.3), (1.0, -0.2)];
    let mut tool = Partials::<f64>::new(2, rate(48_000), step());
    tool.strike(partials);
    let mut sound = [0.0; 2 * LATER];
    let (before, after) = sound.split_at_mut(LATER);
    for part in before.chunks_mut(STEP) {
        tool.add_to(part);
        tool.end_step();
    }
    tool.restrike(strokes.map(|(stays, level)| Restrike { stays, level }));
    tool.add_to(after);
    for (sample, found) in after.iter().enumerate() {
        let sines = partials.iter().zip(strokes).map(|(first, (stays, level))| {
            let next = Partial { level, ..*first };
            stays * exact(first, 48_000, LATER + sample) + exact(&next, 48_000, sample)
        });
        let wanted: f64 = sines.sum();
        assert!((found - wanted).abs() < 1e-9, "{sample}: {found}, {wanted}");
    }
}

#[test]
fn a_partial_that_is_turned_down_rings_on_and_the_level_says_how_loud_all_are() {
    let mut tool = Partials::<f64>::new(2, rate(48_000), step());
    let tones = |gain| {
        [(1_000.0, 0.3), (1_700.0, 0.4)].map(|(hertz, level)| Partial {
            tone: Tone::new(hertz, 1.0).with_gain(gain),
            level,
            phase: 0.0,
        })
    };
    let go_to = |tool: &mut Partials<f64>, gain: f64| {
        tool.go_to(tones(gain).map(|partial| partial.tone));
        let mut sound = [0.0; STEP];
        tool.add_to(&mut sound);
        tool.add_to(&mut sound);
        tool.end_step();
        tool.level()
    };
    tool.strike(tones(1.0));
    assert!((tool.level() - 0.5).abs() < 1e-12);
    // It has decayed by the same time in each case.
    let fall = |steps: usize| math::powf(10.0, -3.0 * number(2 * STEP * steps) / 48_000.0);
    for (step, gain) in [
        (1, 2.0),
        (2, 0.0),
        (3, f64::NAN),
        (4, f64::INFINITY),
        (5, 1.0),
    ] {
        let wanted = if gain.is_finite() {
            0.5 * gain * fall(step)
        } else {
            0.0
        };
        let found = go_to(&mut tool, gain);
        assert!((found - wanted).abs() < 1e-9, "{gain}: {found}, {wanted}");
    }
}

#[test]
#[should_panic(expected = "room for each partial")]
fn more_partials_than_there_is_room_for_are_a_mistake() {
    Partials::<f32>::new(39, rate(48_000), step()).strike(many(1.0));
}

#[test]
#[should_panic(expected = "room for each tone")]
fn more_tones_than_there_is_room_for_are_a_mistake() {
    let mut tool = Partials::<f32>::new(39, rate(48_000), step());
    tool.go_to(many(1.0).map(|partial| partial.tone));
}

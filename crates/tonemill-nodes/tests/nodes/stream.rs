//! Running water: that it is as loud whatever flows, what each parameter does to it, and that it neither clicks
//! nor rumbles.

use tonemill_core::control::{ControlSide, SendError};
use tonemill_core::node::Session;
use tonemill_core::unit::{Decibels, Ratio};
use tonemill_core::{ControlStep, Flicks, Layout, math};
use tonemill_nodes::stream::{CALM, FLOW, LEVEL, SIZE, SPARKLE, SPEED, Stream, TRICKLE, WIDTH};

use crate::measure::{Powers, likeness, lines, loudness};
use crate::rig::{NODE, Rig};
use crate::support::{db, number, rate};

const HZ: u32 = 48_000;
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

fn usual(hz: u32) -> Rig<f64> {
    Rig::new::<Stream>(hz, Layout::stereo())
}

/// Left and right for so many seconds.
fn heard(rig: Rig<f64>, seconds: usize) -> [Vec<f64>; 2] {
    let steps = (seconds * rig.hz() as usize).div_ceil(rig.step());
    let sound = rig.steps(steps).run(&[]).sound;
    sound.try_into().expect("stereo")
}

fn power(sound: &[f64]) -> f64 {
    sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len())
}

/// The highest one of all.
fn most(values: impl IntoIterator<Item = f64>) -> f64 {
    values.into_iter().fold(0.0, math::max)
}

/// How loud both sides are together, in decibels.
fn loud([left, right]: &[Vec<f64>; 2]) -> f64 {
    let [left, right] = [left, right].map(|side| math::db_to_gain(loudness(side, HZ)));
    db(f64::midpoint(left * left, right * right).sqrt())
}

/// The pitch in hertz with as much power below as above.
fn middle(sound: &[f64]) -> f64 {
    let powers = Powers::new(sound, HZ);
    let bands = (0..80).map(|band| 100.0 * math::exp2(f64::from(band) / 12.0));
    let bands = bands.map(|low| {
        let high = low * math::exp2(1.0 / 12.0);
        let (power, _) = powers.between([low, high]);
        (low, power)
    });
    let bands: Vec<_> = bands.collect();
    let whole: f64 = bands.iter().map(|(_, power)| power).sum();
    let mut sum = 0.0;
    let middle = bands.iter().find(|(_, power)| {
        sum += power;
        sum >= 0.5 * whole
    });
    middle.expect("a middle").0
}

/// How far the power of the parts of a sound goes up and down, in decibels: from the softest tenth of them to
/// the loudest.
fn swings(sound: &[f64], samples: usize) -> f64 {
    let parts = sound
        .chunks_exact(samples)
        .map(|part| 0.5 * db(power(part)));
    let mut parts: Vec<_> = parts.collect();
    parts.sort_by(f64::total_cmp);
    parts[parts.len() * 9 / 10] - parts[parts.len() / 10]
}

/// How far single bubbles stand out. It is 3 for noise, and more for a few loud ones with pauses between.
fn sparse(sound: &[f64]) -> f64 {
    let squares: Vec<_> = sound.iter().map(|one| one * one).collect();
    power(&squares) / (power(sound) * power(sound))
}

/// The middle and all corners of the parameters that say what the water is like: flow, size and calm.
fn kinds() -> Vec<[f64; 3]> {
    let mut kinds = vec![[0.5; 3]];
    for flow in [0.0, 1.0] {
        for size in [0.0, 1.0] {
            kinds.extend([0.0, 1.0].map(|calm| [flow, size, calm]));
        }
    }
    kinds
}

fn of_kind([flow, size, calm]: [f64; 3]) -> Rig<f64> {
    usual(HZ)
        .with(FLOW, Ratio(flow))
        .with(SIZE, Ratio(size))
        .with(CALM, Ratio(calm))
}

/// A piece is mixed with the level that its water has. So each kind keeps its own, and all of them are about equally
/// loud, or every change of the water would be one of the volume. Where little comes, single bubbles would have to get
/// too loud for that, so such water is a little softer.
///
/// By chance, the mean of a few minutes differs by far less than the limit.
#[test]
fn each_kind_of_water_keeps_its_level() {
    // Flow, size and calm.
    for (kind, expected) in [
        ([0.5, 0.5, 0.5], -24.0),
        ([0.0, 0.0, 0.0], -24.0),
        ([0.0, 0.0, 1.0], -26.8),
        ([0.0, 1.0, 0.0], -23.9),
        ([0.0, 1.0, 1.0], -25.6),
        ([1.0, 0.0, 0.0], -22.3),
        ([1.0, 0.0, 1.0], -23.0),
        ([1.0, 1.0, 0.0], -22.9),
        ([1.0, 1.0, 1.0], -23.4),
    ] {
        let levels = [0, 1, 2].map(|seed| loud(&heard(of_kind(kind).seed(seed), 100)));
        let level = levels.iter().sum::<f64>() / number(levels.len());
        assert!((level - expected).abs() < 1.0, "{kind:?}: {level} dB");
    }
}

/// Nothing but the level is a volume.
#[test]
fn it_is_as_loud_whatever_else_changes() {
    let expected = loud(&heard(usual(HZ), 200));
    let check = |name: &str, rig: Rig<f64>| {
        let louder = loud(&heard(rig, 200)) - expected;
        assert!((-4.0..2.0).contains(&louder), "{name}: {louder} dB");
    };
    check("slow", usual(HZ).with(SPEED, Ratio(0.2)));
    check("fast", usual(HZ).with(SPEED, Ratio(2.0)));
    // Nothing makes up for the gulps that are missing in water that hardly moves. But it is no silence.
    let still = loud(&heard(usual(HZ).with(SPEED, Ratio(0.01)), 200)) - expected;
    assert!((-11.0..-6.0).contains(&still), "{still} dB");
    check("sparkling", usual(HZ).with(SPARKLE, Ratio(1.0)));
    let little = of_kind([0.0, 0.0, 1.0]).with(SPEED, Ratio(0.2));
    check("sparkling most of all", little.with(SPARKLE, Ratio(1.0)));
    check("gulps alone", usual(HZ).with(TRICKLE, SILENCE));
    check("trickling", usual(HZ).with(TRICKLE, Decibels(12.0)));
    check("narrow", usual(HZ).with(WIDTH, Ratio(0.0)));
    check("wide", usual(HZ).with(WIDTH, Ratio(1.0)));
}

/// The fewest gulps are the loudest. Below a speed of 0.2 they are as loud as there. With the last seed, two of them
/// meet.
#[test]
fn the_loudest_bubbles_stay_below_full_scale() {
    for kind in kinds() {
        for (speed, seconds) in [(0.2, 180), (0.7, 60)] {
            for seed in [0, 1, 12_001] {
                let rig = of_kind(kind).with(SPEED, Ratio(speed));
                let sound = heard(rig.seed(seed).with(WIDTH, Ratio(1.0)), seconds);
                let peak = db(most(sound.iter().flatten().map(|one| one.abs())));
                assert!(peak < 0.0, "{kind:?}, {speed}, {seed}: {peak} dB");
            }
        }
    }
}

#[test]
fn large_bubbles_are_lower() {
    let [small, usual, large] = [0.0, 0.5, 1.0].map(|size| {
        let [left, _] = heard(usual(HZ).with(SIZE, Ratio(size)), 60);
        middle(&left)
    });
    let is_lower = small > 1.4 * usual && usual > 1.4 * large;
    assert!(is_lower, "{small}, {usual}, {large}");
}

#[test]
fn more_flow_fills_the_pauses() {
    let [little, usual, much] = [0.0, 0.5, 1.0].map(|flow| {
        let rig = usual(HZ).with(FLOW, Ratio(flow)).with(CALM, Ratio(1.0));
        let [left, _] = heard(rig, 120);
        sparse(&left)
    });
    let is_filled = little > 1.3 * usual && usual > 1.3 * much;
    assert!(is_filled, "{little}, {usual}, {much}");
}

#[test]
fn calm_water_has_fewer_tiny_bubbles_and_more_pauses() {
    let [lively, usual, calm] = [0.0, 0.5, 1.0].map(|calm| {
        let [left, _] = heard(usual(HZ).with(CALM, Ratio(calm)), 60);
        let powers = Powers::new(&left, HZ);
        let highs = powers.density([5_000.0, 9_000.0]) - powers.density([400.0, 1_600.0]);
        (highs, swings(&left, HZ as usize / 20))
    });
    for (one, calmer) in [(lively, usual), (usual, calm)] {
        assert!(calmer.0 < one.0 - 1.0, "{lively:?}, {usual:?}, {calm:?}");
        assert!(calmer.1 > one.1 + 0.5, "{lively:?}, {usual:?}, {calm:?}");
    }
}

#[test]
fn slow_water_gulps_less_often() {
    let [slow, usual, fast] = [0.2, 0.7, 2.0].map(|speed| {
        let rig = usual(HZ).with(SPEED, Ratio(speed)).with(CALM, Ratio(1.0));
        let [left, _] = heard(rig, 300);
        sparse(&left)
    });
    let is_rarer = slow > usual && usual > fast;
    assert!(is_rarer, "{slow}, {usual}, {fast}");
}

#[test]
fn sparkle_adds_bright_bubbles_to_the_same_water() {
    let sound = |sparkle| {
        let [left, _] = heard(usual(HZ).with(SPARKLE, Ratio(sparkle)), 60);
        left
    };
    let [none, all] = [sound(0.0), sound(1.0)];
    let added = all.iter().zip(&none).map(|(all, none)| all - none);
    let added: Vec<_> = added.collect();
    // The others are as before, so most of the time there is nothing more.
    let same = added.iter().filter(|added| added.abs() < 1e-9).count();
    assert!(2 * same > added.len(), "{same}");
    let [added, none] = [&added, &none].map(|sound| middle(sound));
    assert!(added > 1.5 * none, "{added}, {none}");
}

#[test]
fn the_trickle_fills_the_pauses_between_the_gulps() {
    let pauses = |level| {
        let [left, _] = heard(usual(HZ).with(TRICKLE, level), 60);
        let mut parts: Vec<_> = left.chunks_exact(HZ as usize / 20).map(power).collect();
        parts.sort_by(f64::total_cmp);
        0.5 * db(parts[parts.len() / 20])
    };
    let [silent, usual, loud] = [SILENCE, Decibels(0.0), Decibels(12.0)].map(pauses);
    let is_louder = silent + 20.0 < usual && usual + 2.0 < loud;
    assert!(is_louder, "{silent}, {usual}, {loud}");
}

#[test]
fn the_width_leaves_each_side_as_loud() {
    let sounds = [0.0, 0.4, 1.0].map(|width| heard(usual(HZ).with(WIDTH, Ratio(width)), 120));
    let alike = sounds.each_ref().map(|[left, right]| likeness(left, right));
    let is_wider = alike[0] > alike[1] + 0.05 && alike[1] > alike[2] + 0.1;
    assert!(is_wider, "{alike:?}");
    for [left, right] in &sounds {
        let louder = 0.5 * db(power(left) / power(right));
        assert!(louder.abs() < 1.5, "{louder} dB");
    }
}

/// A low rate has no room for the highest bubbles and leaves them out.
#[test]
fn it_is_as_bright_and_as_loud_at_every_rate() {
    let powers = |hz: u32| {
        let [left, _] = heard(usual(hz), 60);
        Powers::overlapping(&left, hz)
    };
    let expected = powers(HZ);
    for hz in [8_000, 32_000, 44_100, 96_000, 192_000] {
        let powers = powers(hz);
        for low in [250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0] {
            let part = [low, 2.0 * low];
            if part[1] > 0.4 * f64::from(hz) {
                break;
            }
            let away = powers.density(part) - expected.density(part);
            assert!(away.abs() < 1.5, "{hz}, {part:?}: {away} dB");
        }
    }
}

/// Unrest between 10 and 40 Hz sounds like an overdriven microphone, and a sound that breaks off clicks.
#[test]
fn it_has_no_lows_and_no_clicks() {
    for kind in kinds() {
        let [left, _] = heard(of_kind(kind), 60);
        let powers = Powers::new(&left, HZ);
        let against = |part| powers.density(part) - powers.density([500.0, 3_000.0]);
        let lows = against([10.0, 40.0]);
        assert!(lows < -18.0, "{kind:?}: {lows} dB");
        // No bubble rings there.
        let highs = against([18_000.0, 22_000.0]);
        assert!(highs < -15.0, "{kind:?}: {highs} dB");
    }
}

#[test]
fn the_seed_chooses_the_bubbles_and_the_noise() {
    let sound = |seed| heard(usual(HZ).seed(seed), 60);
    let [one, same, other] = [sound(1), sound(1), sound(2)];
    assert_eq!(one, same);
    for (one, other) in one.iter().zip(&other) {
        assert!(likeness(one, other).abs() < 0.03);
    }
}

type Leap = fn(&mut ControlSide<f64>, Flicks) -> Result<(), SendError>;

/// So a value that leaps does not tear one that rings.
#[test]
fn a_bubble_keeps_what_it_began_with() {
    const LEAPS: usize = 3_000;

    let sound = |leap: Leap| {
        let rig = usual(HZ).steps(2 * LEAPS);
        let heard = rig.run_with(&[], |step, time, control| {
            if step == LEAPS {
                leap(control, time).expect("room");
            }
        });
        heard.sound.into_iter().next().expect("the left")
    };
    let usual = sound(|_, _| Ok(()));
    let leaps: [(&str, Leap); 5] = [
        ("flow", |control, time| {
            control.send_value(NODE, FLOW, time, Ratio(0.0))
        }),
        ("size", |control, time| {
            control.send_value(NODE, SIZE, time, Ratio(0.0))
        }),
        ("calm", |control, time| {
            control.send_value(NODE, CALM, time, Ratio(1.0))
        }),
        ("speed", |control, time| {
            control.send_value(NODE, SPEED, time, Ratio(0.2))
        }),
        ("width", |control, time| {
            control.send_value(NODE, WIDTH, time, Ratio(1.0))
        }),
    ];
    for (name, leap) in leaps {
        let sound = sound(leap);
        let change = sound
            .iter()
            .zip(&usual)
            .map(|(one, usual)| (one - usual).abs());
        let change: Vec<_> = change.collect();
        let first = change.iter().position(|one| *one > 0.0);
        let first = first.expect("it is heard");
        assert!(first >= (LEAPS - 1) * 32, "{name}: {first}");
        // A bubble that leapt would differ by much of its level at once. Others begin with nothing.
        let begin = most(change[first..first + 2].iter().copied());
        assert!(begin < 0.002, "{name}: {begin}");
    }
}

/// A sound that was cut off instead would click.
#[test]
fn it_fades_when_its_level_goes_to_silence() {
    const GOES: usize = 500;

    let expected = usual(HZ).steps(600).run(&[]).sound;
    let sound = usual(HZ).steps(600).run_with(&[], |step, time, control| {
        if step == GOES {
            let sent = control.send_value(NODE, LEVEL, time, SILENCE);
            sent.expect("room");
        }
    });
    for (sound, expected) in sound.sound.iter().zip(&expected) {
        let first = sound
            .iter()
            .zip(expected)
            .position(|(one, other)| (one - other).abs() > 0.0);
        let first = first.expect("it fades") / 32 * 32;
        for (place, sample) in (first..first + 200).enumerate() {
            let left = math::max(1.0 - number(place + 1) / 32.0, 0.0);
            assert!(
                (sound[sample] - left * expected[sample]).abs() < 1e-12,
                "{place}"
            );
        }
    }
}

#[test]
fn after_silence_it_goes_on_as_if_it_had_been_heard_all_the_time() {
    const GOES: usize = 8_000;
    const COMES: usize = 9_000;

    let silent = heard(usual(HZ).with(LEVEL, SILENCE), 2);
    assert!(silent.iter().flatten().all(|one| *one == 0.0));

    for (flow, speed) in [(0.0, 0.2), (0.43, 0.7), (1.0, 0.7), (1.0, 2.0)] {
        let rig = || {
            let rig = usual(HZ).with(FLOW, Ratio(flow)).with(SPEED, Ratio(speed));
            rig.steps(COMES + 3_000)
        };
        let expected = rig().run(&[]).sound;
        let [back, late] = [GOES, 0].map(|goes| {
            rig().run_with(&[], |step, time, control| {
                let level = match step {
                    COMES => Decibels(0.0),
                    _ if step == goes => SILENCE,
                    _ => return,
                };
                control.send_value(NODE, LEVEL, time, level).expect("room");
            })
        });
        let pause = 32 * (GOES + 100)..32 * (COMES - 100);
        assert!(back.sound[0][pause.clone()].iter().all(|one| *one == 0.0));
        // Nothing is left of what was heard before the pause.
        assert_eq!(back.sound[0][pause.end..], late.sound[0][pause.end..]);
        // By then, the bubbles that had begun in the pause have faded. Gulps that began in it still go on.
        for from in [COMES + 450, COMES + 900, COMES + 1_500] {
            let part = 32 * from..32 * (from + 450);
            let (back, expected) = (&back.sound[0][part.clone()], &expected[0][part]);
            let apart: Vec<_> = back
                .iter()
                .zip(expected)
                .map(|(one, other)| one - other)
                .collect();
            let apart = 0.5 * db(power(&apart) / power(expected));
            assert!(apart < -40.0, "{flow}, {speed}, {from}: {apart} dB");
        }
    }
}

fn in_steps(hz: u32, step: usize) -> Rig<f64> {
    let step = ControlStep::new(step).expect("a power of two");
    Rig::in_session::<Stream>(Session::new(rate(hz)).with_step(step), Layout::stereo())
}

/// So no bubble gets lost where many begin in one step.
#[test]
fn a_long_control_step_leaves_the_same_water() {
    let busy = |step| {
        let rig = in_steps(HZ, step).with(SPEED, Ratio(2.0));
        let rig = rig.with(CALM, Ratio(0.0)).with(SIZE, Ratio(0.0));
        heard(rig, 4)
    };
    // Each begins after as many control steps, so the same sound comes at another place.
    let [[long, _], [usual, _]] = [busy(2_048), busy(32)];
    let long = &long[48_000..96_000];
    let mut places = (48_000 - 8_192..48_000 + 8_192).step_by(32);
    assert!(places.any(|place| usual[place..].starts_with(long)));
}

/// The softest one goes when there is little room, and a tone that broke off would be heard far above all
/// bubbles.
#[test]
fn bubbles_go_as_softly_in_a_short_control_step() {
    let highs = |step| {
        let rig = in_steps(96_000, step).with(SPEED, Ratio(2.0));
        let rig = rig.with(FLOW, Ratio(1.0)).with(CALM, Ratio(0.0));
        let [left, _] = heard(rig.with(SIZE, Ratio(1.0)), 2);
        let all: f64 = lines(&left, 96_000, [34_000.0, 44_000.0]).iter().sum();
        10.0 * math::log10(all)
    };
    let [usual, short] = [64, 4].map(highs);
    assert!((short - usual).abs() < 3.0, "{usual} and {short} dB");
}

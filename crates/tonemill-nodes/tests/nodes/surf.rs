//! Surf: when its waves come, how each breaks, comes closer and fades, and that nothing ticks or crackles.

use tonemill_core::control::{ControlSide, SendError};
use tonemill_core::unit::{Decibels, Ratio, Seconds};
use tonemill_core::{Flicks, Layout, math};
use tonemill_nodes::surf::{
    CRASH_TIME, DISTANCE, DISTANCE_MOVEMENT, FAR_SURF, LEVEL, SIDE_MOVEMENT, SIZE, Surf, WASH,
    WAVE_TIME, WIDTH,
};

use crate::measure::{Powers, likeness};
use crate::rig::{NODE, Rig};
use crate::support::{db, number};

const HZ: u32 = 48_000;
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

fn usual(hz: u32) -> Rig<f64> {
    Rig::new::<Surf>(hz, Layout::stereo())
}

/// Crashes alone, without the wash and the surf in the distance.
fn crashes() -> Rig<f64> {
    usual(HZ).with(WASH, SILENCE).with(FAR_SURF, SILENCE)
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

/// The power of each twentieth of a second.
fn course(sound: &[f64]) -> Vec<f64> {
    sound.chunks_exact(HZ as usize / 20).map(power).collect()
}

/// Each crash of a sound that has nothing else, as the power of its twentieths of a second.
fn waves(sound: &[f64]) -> Vec<Vec<f64>> {
    let course = course(sound);
    let loudest = course.iter().copied().fold(0.0, math::max);
    let parts = course.split(|power| *power < 1e-4 * loudest);
    // What the start or the end of the sound cuts off is no whole wave.
    let is_whole = |part: &&[f64]| part.len() > 20;
    let mut waves: Vec<_> = parts.filter(is_whole).map(<[f64]>::to_vec).collect();
    waves.pop();
    waves.remove(0);
    waves
}

/// When a share of the power of a wave is over, in seconds.
fn after(wave: &[f64], share: f64) -> f64 {
    let whole: f64 = wave.iter().sum();
    let mut sum = 0.0;
    let place = wave.iter().position(|power| {
        sum += power;
        sum >= share * whole
    });
    number(place.expect("a part of it")) / 20.0
}

fn mean(values: impl IntoIterator<Item = f64>) -> f64 {
    let values: Vec<_> = values.into_iter().collect();
    values.iter().sum::<f64>() / number(values.len())
}

/// From the tenth part that is lowest to the tenth that is highest.
fn tenths(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values: Vec<_> = values.into_iter().collect();
    values.sort_by(f64::total_cmp);
    values[values.len() * 9 / 10] - values[values.len() / 10]
}

/// How much stronger the highs are than the lows, in decibels.
fn brightness(sound: &[f64]) -> f64 {
    let powers = Powers::new(sound, HZ);
    powers.density([2_000.0, 6_000.0]) - powers.density([60.0, 200.0])
}

#[test]
fn a_wave_comes_as_often_as_the_time_says_and_never_like_a_clock() {
    let [left, _] = heard(crashes().with(WAVE_TIME, Seconds(15.0)), 900);
    let course = course(&left);
    let loudest = course.iter().copied().fold(0.0, math::max);
    // Heard after half a second in which nothing was.
    let is_heard: Vec<_> = course.iter().map(|power| *power > 1e-4 * loudest).collect();
    let begins = is_heard.windows(11).enumerate();
    let begins = begins.filter(|(_, part)| part[10] && !part[..10].contains(&true));
    let begins: Vec<_> = begins.map(|(place, _)| number(place) / 20.0).collect();
    assert!((55..=62).contains(&begins.len()), "{}", begins.len());
    let ways: Vec<_> = begins.windows(2).map(|two| two[1] - two[0]).collect();
    assert!(tenths(ways.iter().copied()) > 2.0, "{ways:?}");
    assert!(
        ways.iter().all(|way| (10.0..20.0).contains(way)),
        "{ways:?}"
    );
}

#[test]
fn a_crash_is_spread_over_its_time() {
    let [short, one, two, long] = [0.5, 1.0, 2.0, 3.0].map(|seconds| {
        let rig = crashes()
            .with(WAVE_TIME, Seconds(20.0))
            .with(CRASH_TIME, Seconds(seconds));
        let [left, _] = heard(rig, 600);
        // The middle of its power, as the end fades alike whatever the time is.
        mean(waves(&left).iter().map(|wave| after(wave, 0.5)))
    });
    // About half of what the time is longer by, as the pieces are spread evenly.
    for (one, other, by) in [(short, two, 1.5), (one, long, 2.0)] {
        let later = other - one;
        assert!((0.3..0.7).contains(&(later / by)), "{later} s for {by} s");
    }
    assert!(short < one && one < two && two < long);
}

/// It neither bangs nor comes unheard.
#[test]
fn a_wave_rises_within_a_second_or_so() {
    for seed in 0..3 {
        let [left, _] = heard(usual(HZ).seed(seed), 300);
        let course: Vec<_> = course(&left).into_iter().map(|one| 0.5 * db(one)).collect();
        let most = |places: usize| {
            let rises = course.windows(places + 1);
            rises
                .map(|part| part[places] - part[0])
                .fold(0.0, math::max)
        };
        let [fifth, second] = [most(4), most(20)];
        assert!(fifth < 18.0, "{fifth} dB in a fifth of a second");
        assert!((12.0..25.0).contains(&second), "{second} dB in a second");
    }
}

#[test]
fn large_waves_are_darker_and_longer_but_about_as_loud() {
    let [small, usual, large] = [0.0, 0.5, 1.0].map(|size| {
        let rig = crashes()
            .with(SIZE, Ratio(size))
            .with(WAVE_TIME, Seconds(25.0));
        let [left, _] = heard(rig, 600);
        let lasts = mean(waves(&left).iter().map(|wave| after(wave, 0.95)));
        (brightness(&left), lasts, 0.5 * db(power(&left)))
    });
    for (one, larger) in [(small, usual), (usual, large)] {
        assert!(larger.0 < one.0 - 4.0, "{small:?}, {usual:?}, {large:?}");
        assert!(larger.1 > 1.1 * one.1, "{small:?}, {usual:?}, {large:?}");
        let louder = larger.2 - one.2;
        assert!(louder.abs() < 2.5, "{small:?}, {usual:?}, {large:?}");
    }
}

#[test]
fn from_further_away_a_crash_is_duller_and_comes_from_all_around() {
    let [near, usual, far] = [0.0, 0.5, 1.0].map(|distance| {
        let rig = crashes().with(DISTANCE, Ratio(distance));
        let [left, right] = heard(rig, 120);
        (brightness(&left), likeness(&left, &right))
    });
    assert!(near.0 > usual.0 + 1.0, "{near:?}, {usual:?}");
    assert!(usual.0 > far.0 + 2.0, "{usual:?}, {far:?}");
    assert!(near.1 > usual.1 + 0.05, "{near:?}, {usual:?}");
    assert!(usual.1 > far.1 + 0.05, "{usual:?}, {far:?}");
}

/// One that comes closer gets louder until its last piece breaks, and one that goes away is loudest at once.
#[test]
fn some_waves_come_closer_and_others_go_away() {
    let turns = |movement: f64| {
        let rig = crashes()
            .with(WAVE_TIME, Seconds(20.0))
            .with(CRASH_TIME, Seconds(3.0))
            .with(DISTANCE_MOVEMENT, Ratio(movement));
        let [left, _] = heard(rig, 900);
        tenths(waves(&left).iter().map(|wave| after(wave, 0.4)))
    };
    let [still, some, all] = [0.0, 0.5, 1.0].map(turns);
    assert!(some > 1.2 * still, "{still}, {some}, {all}");
    assert!(all > 1.2 * some, "{still}, {some}, {all}");
    assert!(all > 1.2, "{still}, {some}, {all}");
}

#[test]
fn waves_stay_in_the_middle_unless_they_are_told_to_move() {
    // How much louder the left is than the right in the first and in the second half of each wave.
    let turns = |movement: f64| -> Vec<f64> {
        let rig = crashes()
            .with(WAVE_TIME, Seconds(20.0))
            .with(CRASH_TIME, Seconds(3.0))
            .with(DISTANCE_MOVEMENT, Ratio(0.0))
            .with(DISTANCE, Ratio(0.0))
            .with(SIDE_MOVEMENT, Ratio(movement));
        let sides = heard(rig, 600).map(|side| course(&side));
        let both: Vec<_> = sides[0].iter().zip(&sides[1]).collect();
        let loudest = both.iter().map(|(left, _)| **left).fold(0.0, math::max);
        let waves = both.split(|(left, right)| **left + **right < 1e-3 * loudest);
        let waves = waves.filter(|wave| wave.len() > 60);
        let left = |part: &[(&f64, &f64)]| {
            let [left, right] = [0, 1].map(|side| {
                let sum = part.iter().map(|both| [both.0, both.1][side]);
                sum.sum::<f64>()
            });
            0.5 * db(left / right)
        };
        let turns = waves.map(|wave| left(&wave[..20]) - left(&wave[50..60]));
        turns.collect()
    };
    let still = turns(0.0);
    assert!(still.iter().all(|turn| turn.abs() < 1.5), "{still:?}");
    let moved = turns(1.0);
    assert!(moved.iter().all(|turn| turn.abs() > 4.0), "{moved:?}");
    let to_the_right = moved.iter().filter(|turn| **turn > 0.0).count();
    let share = number(to_the_right) / number(moved.len());
    assert!((0.2..0.8).contains(&share), "{moved:?}");
}

#[test]
fn the_wash_follows_the_crash_and_the_far_surf_never_pauses() {
    let sound = |wash, far| {
        let rig = usual(HZ).with(WAVE_TIME, Seconds(20.0));
        let [left, _] = heard(rig.with(WASH, wash).with(FAR_SURF, far), 300);
        left
    };
    // Between two waves that have nothing else, there is not a sound.
    let alone = sound(SILENCE, SILENCE);
    let silent = alone.iter().filter(|one| **one == 0.0).count();
    assert!(silent > alone.len() / 5, "{silent} of {}", alone.len());
    // The wash is what is left when the crash has faded.
    let washed = waves(&sound(Decibels(0.0), SILENCE));
    let bare = waves(&alone);
    let lasts = |waves: &[Vec<f64>]| mean(waves.iter().map(|wave| number(wave.len()) / 20.0));
    let [washed, bare] = [washed, bare].map(|waves| lasts(&waves));
    assert!(washed > bare + 2.0, "{washed} s, {bare} s");
    let far = course(&sound(SILENCE, Decibels(0.0)));
    let softest = far[1..].iter().copied().fold(f64::INFINITY, math::min);
    let softest = 0.5 * db(softest);
    assert!((-52.0..-37.0).contains(&softest), "{softest} dB");
}

/// Noise that is shaped slowly has the peaks of plain noise. Whatever crackles stands out of it.
#[test]
fn it_neither_crackles_nor_trembles() {
    let rig = usual(HZ).with(CRASH_TIME, Seconds(2.0));
    let [left, _] = heard(rig, 300);
    // The highs, by a difference taken twice.
    let highs: Vec<_> = left
        .windows(3)
        .map(|three| three[0] - 2.0 * three[1] + three[2])
        .collect();
    let parts = highs.chunks_exact(HZ as usize / 50).map(|part| {
        let power = power(part);
        let fourth = part.iter().map(|one| one * one * one * one).sum::<f64>();
        fourth / number(part.len()) / (power * power)
    });
    // It is 3 for plain noise, and a little less in such short parts.
    let parts: Vec<_> = parts.collect();
    let most = parts.iter().copied().fold(0.0, math::max);
    let usual = mean(parts);
    assert!((2.5..3.0).contains(&usual), "{usual}");
    assert!(most < 6.0, "{most}");
    // From one hundredth of a second to the next, the highs are as even as plain noise of their width.
    let levels: Vec<_> = highs.chunks_exact(HZ as usize / 100).map(power).collect();
    let steps = levels.windows(2).map(|two| {
        let away = (two[1] - two[0]) / (two[1] + two[0]);
        away * away
    });
    let steps = mean(steps).sqrt();
    assert!(steps < 0.07, "{steps}");
}

#[test]
fn the_width_leaves_each_side_as_loud_and_the_lows_in_common() {
    let sound = |width| heard(usual(HZ).with(WIDTH, Ratio(width)), 60);
    let [narrow, wide] = [sound(0.0), sound(1.0)];
    assert_eq!(narrow[0], narrow[1]);
    for (narrow, wide) in narrow.iter().zip(&wide) {
        let louder = 0.5 * db(power(wide) / power(narrow));
        assert!(louder.abs() < 0.5, "{louder} dB");
    }
    // Half of the width leaves half of the level at which the sides differ.
    let apart = |[left, right]: &[Vec<f64>; 2]| {
        let apart = left.iter().zip(right).map(|(left, right)| left - right);
        0.5 * db(power(&apart.collect::<Vec<_>>()))
    };
    let half = apart(&wide) - apart(&sound(0.5));
    assert!((half - 6.02).abs() < 0.2, "{half} dB");
    // What a mono speaker loses of each octave, where half of the power would be 3 dB.
    let mono: Vec<_> = wide[0]
        .iter()
        .zip(&wide[1])
        .map(|(left, right)| 0.5 * (left + right))
        .collect();
    let [mono, one] = [&mono, &wide[0]].map(|sound| Powers::new(sound, HZ));
    let lost = |part| one.density(part) - mono.density(part);
    let [lows, highs] = [lost([50.0, 100.0]), lost([2_000.0, 4_000.0])];
    assert!(lows < 0.5, "{lows} dB");
    assert!(highs > lows + 0.5, "{highs} dB, {lows} dB");
}

#[test]
fn it_is_as_bright_and_as_loud_at_every_rate() {
    let powers = |hz: u32| {
        let rig = usual(hz).with(WAVE_TIME, Seconds(5.0));
        let [left, _] = heard(rig, 120);
        Powers::new(&left, hz)
    };
    let expected = powers(HZ);
    for hz in [8_000, 44_100, 96_000, 192_000] {
        let powers = powers(hz);
        // Near half of a low rate, the filters let pass more than those of an analog device do.
        let highest = if hz == 8_000 { 0.3 } else { 0.4 };
        // Below, the spectrum has too few lines at the highest rate.
        for octave in 0..7 {
            let low = 125.0 * math::exp2(f64::from(octave));
            if 1.5 * low > highest * f64::from(hz) {
                break;
            }
            let part = [low, 1.5 * low];
            // Slow noise is never quite as loud twice, and a low rate has no room for the highest band of the wash.
            let is_apart = octave == 0 || hz == 8_000;
            let most = if is_apart { 1.5 } else { 1.0 };
            let away = powers.density(part) - expected.density(part);
            assert!(away.abs() < most, "{hz}, {part:?}: {away} dB");
        }
    }
}

#[test]
fn the_seed_chooses_the_waves_and_the_noise() {
    let sound = |seed| heard(usual(HZ).seed(seed), 60);
    let [one, same, other] = [sound(1), sound(1), sound(2)];
    assert_eq!(one, same);
    let [one, other] = [one, other].map(|sound| sound.map(|side| (course(&side), side)));
    for ((one, noise), (other, other_noise)) in one.iter().zip(&other) {
        assert!(likeness(noise, other_noise).abs() < 0.03);
        assert!(likeness(one, other) < 0.9);
    }
}

/// What comes out, with a parameter that `leap` sends.
fn leaping(
    rig: impl Fn() -> Rig<f64>,
    leap: impl Fn(&mut ControlSide<f64>, Flicks, usize) -> Result<(), SendError>,
) -> [Vec<f64>; 2] {
    let heard = rig().steps(15_000).run_with(&[], |step, time, control| {
        leap(control, time, step).expect("room");
    });
    heard.sound.try_into().expect("stereo")
}

type Leap = fn(&mut ControlSide<f64>, Flicks) -> Result<(), SendError>;

/// What a leap changes begins with nothing and grows through the control step. Otherwise it would tick.
#[test]
fn a_leap_of_a_parameter_goes_in_a_line() {
    let rig = || usual(HZ);
    let step = rig().step();
    let [usual, _] = leaping(rig, |_, _, _| Ok(()));
    let leaps: [(&str, Leap); 3] = [
        ("level", |control, time| {
            control.send_value(NODE, LEVEL, time, SILENCE)
        }),
        ("width", |control, time| {
            control.send_value(NODE, WIDTH, time, Ratio(0.0))
        }),
        ("far surf", |control, time| {
            control.send_value(NODE, FAR_SURF, time, Decibels(12.0))
        }),
    ];
    for (name, leap) in leaps {
        // The middle one of many, as a few samples of noise say little.
        let shares = (1..=21).map(|which| {
            let [sound, _] = leaping(rig, |control, time, step| {
                if step == 700 * which {
                    leap(control, time)
                } else {
                    Ok(())
                }
            });
            let change = sound.iter().zip(&usual).map(|(one, usual)| one - usual);
            let change: Vec<_> = change.collect();
            let first = change.iter().position(|one| *one != 0.0);
            let first = first.expect("it is heard");
            let (begin, rest) = change[first / step * step..][..step].split_at(step / 8);
            power(begin) / power(rest)
        });
        let mut shares: Vec<_> = shares.collect();
        shares.sort_by(f64::total_cmp);
        let share = shares[10].sqrt();
        // It would be 0.12 without the noise, and 1 for a step.
        assert!(share < 0.3, "{name}: {share}");
    }
}

/// So a value that leaps in the middle of a wave does not tear it.
#[test]
fn a_wave_keeps_what_it_began_with() {
    let rig = || crashes().with(WAVE_TIME, Seconds(4.0));
    let [usual, _] = leaping(rig, |_, _, _| Ok(()));
    let leaps: [(&str, Leap); 4] = [
        ("size", |control, time| {
            control.send_value(NODE, SIZE, time, Ratio(1.0))
        }),
        ("crash time", |control, time| {
            control.send_value(NODE, CRASH_TIME, time, Seconds(3.0))
        }),
        ("distance", |control, time| {
            control.send_value(NODE, DISTANCE, time, Ratio(1.0))
        }),
        ("wash", |control, time| {
            control.send_value(NODE, WASH, time, Decibels(0.0))
        }),
    ];
    let step = rig().step();
    for (name, leap) in leaps {
        // Each comes at another moment of a wave, and is heard no later than with the wash of the next wave.
        for at in [1_000, 2_500, 4_000] {
            let [sound, _] = leaping(rig, |control, time, step| {
                if step == at {
                    leap(control, time)
                } else {
                    Ok(())
                }
            });
            let first = sound
                .iter()
                .zip(&usual)
                .position(|(one, usual)| one.to_bits() != usual.to_bits());
            let first = first.expect("it is heard") / step;
            assert!((at..at + 10_000).contains(&first), "{name}: {at}, {first}");
            let change = |place: usize| {
                let part = first * step + place * step..first * step + (place + 1) * step;
                power(
                    &sound[part.clone()]
                        .iter()
                        .zip(&usual[part])
                        .map(|(one, usual)| one - usual)
                        .collect::<Vec<_>>(),
                )
            };
            // It comes in with the wave, which begins softly.
            let loudest = usual.chunks(step).map(power).fold(0.0, math::max);
            assert!(change(0) < 1e-4 * loudest, "{name} at {at}");
        }
    }
}

/// It ends with exact zeros, and what was heard before them has no part in what follows.
#[test]
fn at_a_level_of_silence_there_is_nothing() {
    let step = usual(HZ).step();
    let play = |before: Decibels| {
        let rig = || usual(HZ).with(LEVEL, before);
        leaping(rig, |control, time, step| match step {
            3_000 => control.send_value(NODE, LEVEL, time, SILENCE),
            6_000 => control.send_value(NODE, LEVEL, time, Decibels(0.0)),
            _ => Ok(()),
        })
    };
    let sounds = [play(Decibels(0.0)), play(SILENCE)];
    for [loud, silent] in [0, 1].map(|side| sounds.each_ref().map(|sound| &sound[side])) {
        assert!(loud[..3_000 * step].iter().any(|one| one.abs() > 0.001));
        // The sends arrive one step later, and the way there takes one more.
        let quiet = 3_002 * step..6_000 * step;
        assert!(loud[quiet].iter().all(|one| *one == 0.0));
        assert!(silent[..6_000 * step].iter().all(|one| *one == 0.0));
        assert!(silent[6_003 * step..].iter().any(|one| one.abs() > 0.001));
        assert_eq!(loud[6_000 * step..], silent[6_000 * step..]);
    }
}

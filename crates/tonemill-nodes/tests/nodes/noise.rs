//! Noise that lasts: how it is spread over the pitches and the sides, that it stays as loud, and that
//! nothing ticks.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use tonemill_core::control::{ControlSide, SendError};
use tonemill_core::parameter::Key;
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Seconds};
use tonemill_core::{Flicks, Layout, math};
use tonemill_nodes::noise::{
    COLOUR, GUST_DEPTH, GUST_TIME, GUST_WIDTH, GUSTS_TO_HIGH_CUT, HIGH_CUT, LEVEL, LOW_CUT,
    MOVEMENT, MOVEMENT_TIME, Noise, SUDDEN_GUSTS, WAVES, WIDTH,
};

use crate::measure::{Powers, likeness, tick};
use crate::rig::{NODE, Rig};
use crate::support::{db, number};

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

/// White noise that stands still, with as little cut as can be.
fn plain(hz: u32) -> Rig<f64> {
    Rig::new::<Noise>(hz, Layout::stereo())
        .with(COLOUR, Decibels(0.0))
        .with(LOW_CUT, Hertz(20.0))
        .with(HIGH_CUT, Hertz(40_000.0))
        .with(MOVEMENT, Ratio(0.0))
}

/// Left and right for so many samples, after half a second in which the lows begin.
fn heard(rig: Rig<f64>, samples: usize) -> [Vec<f64>; 2] {
    let first = rig.hz() as usize / 2;
    let steps = (first + samples).div_ceil(rig.step());
    let sound = rig.steps(steps).run(&[]).sound;
    let sound = sound.into_iter();
    let sides = sound.map(|channel| channel[first..first + samples].to_vec());
    let sides = sides.collect::<Vec<_>>().try_into();
    sides.expect("stereo")
}

/// Pitches an octave apart that a rate can hold with room to spare.
fn octaves(hz: u32) -> impl Iterator<Item = [f64; 2]> {
    let lows = (0..9).map(|octave| 62.5 * math::exp2(f64::from(octave)));
    lows.map(|low| [low, 1.25 * low])
        .take_while(move |[_, high]| *high < 0.35 * f64::from(hz))
}

#[test]
fn each_octave_is_weaker_as_the_colour_says_at_every_rate() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        for colour in [0.0, -1.5, -3.0, -4.5, -6.0] {
            let [sound, _] = heard(plain(hz).with(COLOUR, Decibels(colour)), 1 << 20);
            let powers = Powers::new(&sound, hz);
            let middle = powers.density([1_000.0, 1_250.0]);
            for part in octaves(hz) {
                let octaves = math::log2(part[0] / 1_000.0);
                // What the cuts take away.
                let (low, high) = (20.0 / (1.118 * part[0]), 1.118 * part[0] / 40_000.0);
                let cuts = -0.5 * db((1.0 + low * low) * (1.0 + high * high));
                let expected = colour * octaves + cuts;
                let away = powers.density(part) - middle - expected;
                // Near half of a low rate, there is no room for all of the slope.
                let most = if hz == 8_000 { 2.0 } else { 1.0 };
                assert!(away.abs() < most, "{colour} at {hz}, {part:?}: {away} dB");
            }
        }
    }
}

/// The cuts are those of an analog filter.
#[test]
fn cuts_fall_by_six_decibels_with_each_octave() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        let [whole, _] = heard(plain(hz), 1 << 20);
        let cut = plain(hz)
            .with(LOW_CUT, Hertz(500.0))
            .with(HIGH_CUT, Hertz(2_000.0));
        let [cut, _] = heard(cut, 1 << 20);
        let expected = |hertz: f64| {
            let (low, high) = (500.0 / hertz, hertz / 2_000.0);
            -0.5 * db((1.0 + low * low) * (1.0 + high * high))
        };
        let [cut, whole] = [cut, whole].map(|sound| Powers::new(&sound, hz));
        let away = |part| cut.density(part) - whole.density(part);
        let middle = away([1_000.0, 1_250.0]) - expected(1_118.0);
        for part in octaves(hz) {
            let wrong = away(part) - middle - expected(1.118 * part[0]);
            assert!(wrong.abs() < 1.0, "{hz}, {part:?}: {wrong} dB");
        }
    }
}

/// The loudness of a channel by ITU-R BS.1770, but without its gate, against a sine of 1 kHz at full scale.
fn loudness(sound: &[f64], hz: u32) -> f64 {
    // It gives its two filters as numbers for 48 kHz. These are the analog ones behind them.
    let filter = |hertz: f64, q: f64, zeros: fn(f64, f64) -> [f64; 3]| {
        let tangent = math::tan(PI * hertz / f64::from(hz));
        let square = tangent * tangent;
        let whole = 1.0 + tangent / q + square;
        let poles = [2.0 * (square - 1.0), 1.0 - tangent / q + square];
        let zeros = zeros(tangent / q, square).map(|zero| zero / whole);
        (zeros, poles.map(|pole| pole / whole))
    };
    let shelf = filter(1_681.974, 0.707_175, |tangent, square| {
        // It lifts the highs by 4 dB, and in its middle by nearly half of that.
        let (high, middle) = (1.584_865, 1.258_721);
        let around = middle * tangent;
        [
            high + around + square,
            2.0 * (square - high),
            high - around + square,
        ]
    });
    let cut = filter(38.135, 0.500_327, |tangent, square| {
        // At the 48 kHz of the recommendation it is not brought down to 1.
        let whole = 1.0 + tangent + square;
        [whole, -2.0 * whole, whole]
    });
    let filters = [shelf, cut];
    let mut sound = sound.to_vec();
    for (zeros, poles) in filters {
        let (mut came, mut went) = ([0.0; 2], [0.0; 2]);
        for sample in &mut sound {
            let passed = zeros[0] * *sample + zeros[1] * came[0] + zeros[2] * came[1]
                - poles[0] * went[0]
                - poles[1] * went[1];
            came = [*sample, came[0]];
            went = [passed, went[0]];
            *sample = passed;
        }
    }
    let power = sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len());
    // At 1 kHz these filters give 0.691 dB, and a sine has half the power of its peak.
    0.5 * db(2.0 * power) - 0.691
}

#[test]
fn only_the_level_changes_how_loud_it_is() {
    let cuts = [
        (20.0, 40_000.0),
        (20.0, 200.0),
        (2_000.0, 40_000.0),
        (300.0, 600.0),
    ];
    for (hz, colour) in [8_000, 32_000, 48_000]
        .into_iter()
        .flat_map(|hz| [0.0, -3.0, -6.0].map(|colour| (hz, colour)))
    {
        for (low, high) in cuts {
            for (movement, width) in [(0.0, 1.0), (1.0, 0.0)] {
                let rig = plain(hz)
                    .with(COLOUR, Decibels(colour))
                    .with(LOW_CUT, Hertz(low))
                    .with(HIGH_CUT, Hertz(high))
                    .with(MOVEMENT, Ratio(movement))
                    .with(WIDTH, Ratio(width));
                for sound in heard(rig, 40 * hz as usize) {
                    let loudness = loudness(&sound, hz);
                    let what = format!("{hz}: {colour}, {low} to {high} Hz, {movement}, {width}");
                    assert!((loudness + 20.0).abs() < 1.0, "{what}: {loudness} dB");
                }
            }
        }
    }
    let level = |level| {
        let [sound, _] = heard(plain(48_000).with(LEVEL, level), 48_000);
        sound
    };
    let (usual, softer) = (level(Decibels(0.0)), level(Decibels(-20.0)));
    for (usual, softer) in usual.iter().zip(&softer) {
        assert!((0.1 * usual - softer).abs() < 1e-12);
    }
}

#[test]
fn the_width_sets_the_highs_apart_and_leaves_the_lows() {
    let like = |colour, high, width| {
        let rig = plain(48_000)
            .with(COLOUR, Decibels(colour))
            .with(HIGH_CUT, Hertz(high))
            .with(WIDTH, Ratio(width));
        let [left, right] = heard(rig, 1 << 19);
        likeness(&left, &right)
    };
    assert_eq!(like(-4.5, 1_000.0, 0.0), 1.0);
    // White noise is nearly all highs, and this brown noise nearly all lows.
    let white = like(0.0, 40_000.0, 1.0);
    assert!(white.abs() < 0.05, "{white}");
    let half = like(0.0, 40_000.0, 0.5);
    assert!((half - FRAC_1_SQRT_2).abs() < 0.03, "{half}");
    let brown = like(-6.0, 100.0, 1.0);
    assert!(brown > 0.9, "{brown}");
}

/// How much stronger the lows are than the highs in each second, in decibels.
fn colours(rig: Rig<f64>, seconds: usize) -> Vec<f64> {
    let [sound, _] = heard(rig, 48_000 * seconds);
    let parts = sound.chunks_exact(48_000);
    let colour = |part: &[f64]| {
        let powers = Powers::new(part, 48_000);
        powers.density([100.0, 400.0]) - powers.density([1_500.0, 6_000.0])
    };
    parts.map(colour).collect()
}

fn range(values: &[f64]) -> f64 {
    let highest = values.iter().copied().fold(f64::NEG_INFINITY, math::max);
    highest - values.iter().copied().fold(f64::INFINITY, math::min)
}

#[test]
fn movement_makes_it_darker_and_brighter_at_its_pace() {
    let moved = |movement, seconds| {
        plain(48_000)
            .with(COLOUR, Decibels(-3.0))
            .with(MOVEMENT, Ratio(movement))
            .with(MOVEMENT_TIME, Seconds(seconds))
    };
    let of = |rig| range(&colours(rig, 40));
    // The colour of one second of noise is never exactly that of the next one.
    let still = of(moved(0.0, 10.0));
    let [some, all] = [0.3, 1.0].map(|movement| of(moved(movement, 10.0)));
    let slow = of(moved(1.0, 300.0));
    assert!(still < 3.0, "{still}");
    assert!(some > still + 3.0, "{some} after {still}");
    assert!(all > some + 8.0, "{all} after {some}");
    assert!(slow < 0.3 * all, "{slow} beside {all}");
    // White and brown noise move as well, though only in one direction.
    for colour in [0.0, -6.0] {
        let end = of(moved(1.0, 10.0).with(COLOUR, Decibels(colour)));
        assert!(end > still + 5.0, "{colour}: {end}");
    }
}

#[test]
fn the_seed_chooses_the_noise() {
    let sound = |seed| heard(plain(48_000).seed(seed), 1 << 14);
    let [one, same, other] = [sound(1), sound(1), sound(2)];
    assert_eq!(one, same);
    for (one, other) in one.iter().zip(&other) {
        assert!(likeness(one, other).abs() < 0.03);
    }
}

/// It ends with exact zeros, and what was heard before them has no part in what follows.
#[test]
fn at_a_level_of_silence_there_is_nothing() {
    for depth in [0.0, 30.0] {
        silence_of_noise(depth);
    }
}

/// Nothing is heard in it, and nothing after it tells what was before.
fn silence_of_noise(depth: f64) {
    let step = plain(48_000).step();
    let play = |before: Decibels| {
        let rig = plain(48_000)
            .with(COLOUR, Decibels(-6.0))
            .with(GUST_DEPTH, Decibels(depth))
            .with(LEVEL, before);
        let heard = rig.steps(300).run_with(&[], |step, time, control| {
            let level = match step {
                100 => SILENCE,
                200 => Decibels(0.0),
                _ => return,
            };
            control.send_value(NODE, LEVEL, time, level).expect("room");
        });
        heard.sound
    };
    let sounds = [play(Decibels(0.0)), play(SILENCE)];
    for [loud, silent] in [0, 1].map(|side| sounds.each_ref().map(|sound| &sound[side])) {
        assert!(loud[..100 * step].iter().any(|one| one.abs() > 0.001));
        // The sends arrive one step later, and the way there takes one more.
        let quiet = 102 * step..200 * step;
        assert!(loud[quiet].iter().all(|one| *one == 0.0));
        assert!(silent[..200 * step].iter().all(|one| *one == 0.0));
        assert!(silent[203 * step..].iter().any(|one| one.abs() > 0.001));
        assert_eq!(loud[200 * step..], silent[200 * step..]);
    }
}

/// What comes out, with a parameter that leaps where `leap` sends something.
fn leaping(
    rig: impl Fn() -> Rig<f64>,
    leap: impl Fn(&mut ControlSide<f64>, Flicks, usize) -> Result<(), SendError>,
) -> Vec<f64> {
    let mut heard = rig().steps(6_000).run_with(&[], |step, time, control| {
        leap(control, time, step).expect("room");
    });
    heard.sound.swap_remove(0)
}

type Leap = fn(&mut ControlSide<f64>, Flicks) -> Result<(), SendError>;

/// What a leap changes begins with nothing and grows through the control step. Otherwise it would tick.
#[test]
fn a_leap_of_a_parameter_goes_in_a_line() {
    let rig = || plain(48_000).with(COLOUR, Decibels(-3.0));
    let step = rig().step();
    let usual = leaping(rig, |_, _, _| Ok(()));
    let leaps: [(&str, Leap); 3] = [
        ("level", |control, time| {
            control.send_value(NODE, LEVEL, time, SILENCE)
        }),
        ("width", |control, time| {
            control.send_value(NODE, WIDTH, time, Ratio(0.0))
        }),
        ("colour", |control, time| {
            control.send_value(NODE, COLOUR, time, Decibels(-6.0))
        }),
    ];
    for (name, leap) in leaps {
        let sound = leaping(rig, |control, time, step| {
            if step == 1_000 {
                leap(control, time)
            } else {
                Ok(())
            }
        });
        let change = sound.iter().zip(&usual).map(|(one, usual)| one - usual);
        let change: Vec<_> = change.collect();
        let first = change
            .iter()
            .position(|one| *one != 0.0)
            .expect("it is heard");
        let (begin, rest) = change[first / step * step..][..step].split_at(step / 8);
        let power = |part: &[f64]| {
            let power = part.iter().map(|one| one * one).sum::<f64>();
            (power / number(part.len())).sqrt()
        };
        let share = power(begin) / power(rest);
        assert!(share < 0.35, "{name}: {share}");
    }
}

/// How loud the highest octaves are at most in a short part, while a parameter leaps again and again.
fn highs(rig: impl Fn() -> Rig<f64>, key: Key<Hertz>, ends: [f64; 2]) -> f64 {
    let sound = leaping(rig, |control, time, step| {
        if step < 300 || step % 50 != 0 {
            return Ok(());
        }
        control.send_value(NODE, key, time, Hertz(ends[step / 50 % 2]))
    });
    tick(&sound, 48_000, 12_000)
}

/// Dark noise is smooth, so a tick would stand out.
#[test]
fn a_low_cut_that_leaps_does_not_tick() {
    let dark = || {
        plain(48_000)
            .with(COLOUR, Decibels(-6.0))
            .with(HIGH_CUT, Hertz(100.0))
    };
    let usual = highs(dark, LOW_CUT, [2_000.0; 2]);
    let leaps = highs(dark, LOW_CUT, [2_000.0, 20.0]);
    assert!(leaps < usual + 3.0, "{leaps} dB after {usual} dB");
}

/// A high cut takes most of the power of white noise. If it opened at once, all of that would come out for a
/// moment as loud as what was left before.
#[test]
fn a_cut_that_opens_lets_out_no_burst() {
    let white = || plain(48_000);
    let usual = highs(white, HIGH_CUT, [40_000.0; 2]);
    let leaps = highs(white, HIGH_CUT, [40_000.0, 100.0]);
    assert!(leaps < usual + 3.0, "{leaps} dB after {usual} dB");
}

/// The mean levels of parts of a sound that are half a second long, in decibels.
fn course(sound: &[f64]) -> Vec<f64> {
    let level = |part: &[f64]| part.iter().map(|one| one * one).sum::<f64>() / number(part.len());
    let parts = sound.chunks_exact(24_000);
    parts.map(|part| 0.5 * db(level(part))).collect()
}

/// Noise with gusts of ten seconds for ten minutes: how loud it is, and its courses on both sides.
fn blown(depth: f64, waves: f64, apart: f64) -> (f64, [Vec<f64>; 2]) {
    let rig = plain(48_000)
        .with(GUST_DEPTH, Decibels(depth))
        .with(GUST_TIME, Seconds(10.0))
        .with(GUST_WIDTH, Ratio(apart))
        .with(GUSTS_TO_HIGH_CUT, Octaves(0.0))
        .with(WAVES, Ratio(waves));
    let sides = heard(rig, 600 * 48_000);
    let power = sides.iter().flatten().map(|one| one * one).sum::<f64>();
    let loud = 0.5 * db(power / number(2 * sides[0].len()));
    (loud, sides.map(|side| course(&side)))
}

/// From the tenth part that is softest to the tenth that is loudest.
fn tenths(course: &[f64]) -> f64 {
    let mut sorted = course.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() * 9 / 10] - sorted[sorted.len() / 10]
}

#[test]
fn gusts_make_it_louder_and_softer_and_in_the_mean_as_loud() {
    let (still, _) = blown(0.0, 0.0, 0.0);
    for waves in [0.0, 0.5, 1.0] {
        for depth in [8.0, 20.0, 40.0] {
            let (loud, [left, _]) = blown(depth, waves, 1.0);
            assert!(
                (loud - still).abs() < 2.0,
                "{depth}, {waves}: {loud}, {still}"
            );
            let range = tenths(&left);
            assert!(
                (0.4..0.85).contains(&(range / depth)),
                "{depth}, {waves}: {range}"
            );
        }
    }
}

#[test]
fn gusts_come_everywhere_at_once_unless_they_are_wide() {
    for waves in [0.0, 1.0] {
        // How far the sides differ in half a second at most, and the steady noise by itself.
        let apart = |depth: f64, width: f64| {
            let (_, [left, right]) = blown(depth, waves, width);
            let apart = left.iter().zip(&right);
            let apart = apart.map(|(left, right)| (left - right).abs());
            apart.fold(0.0, math::max)
        };
        let still = apart(0.0, 1.0);
        let [narrow, half, wide] = [0.0, 0.5, 1.0].map(|width| apart(20.0, width));
        assert!(narrow < still + 0.5, "{waves}: {narrow}, {still}");
        assert!(half > still + 1.0, "{waves}: {half}, {still}");
        assert!(wide > half, "{waves}: {wide}, {half}");
    }
}

#[test]
fn waves_come_fast_and_go_slowly_and_gusts_do_neither() {
    let rising = |waves| {
        let (_, [left, _]) = blown(20.0, waves, 0.0);
        let ways = left.windows(2).filter(|two| two[1] > two[0]).count();
        number(ways) / number(left.len())
    };
    let [gusts, waves] = [0.0, 1.0].map(rising);
    assert!((gusts - 0.5).abs() < 0.08, "{gusts}");
    assert!(waves < 0.35, "{waves}");
}

#[test]
fn some_gusts_come_at_once_and_none_goes_so_fast() {
    // The most that it gets louder and softer by within a second.
    let ways = |sudden: f64| {
        let rig = plain(48_000)
            .with(GUST_DEPTH, Decibels(20.0))
            .with(GUSTS_TO_HIGH_CUT, Octaves(0.0))
            .with(SUDDEN_GUSTS, Ratio(sudden));
        let [left, _] = heard(rig, 600 * 48_000);
        let course = course(&left);
        let ways = course.windows(3).map(|three| three[2] - three[0]);
        ways.fold([0.0; 2], |[up, down], way| {
            [math::max(up, way), math::max(down, -way)]
        })
    };
    let [[usual, _], [up, down]] = [0.0, 0.5].map(ways);
    assert!(up > usual + 4.0, "{up} dB, {usual}");
    assert!(up > down + 4.0, "{up} dB, {down}");
}

/// Wind that comes up out of still air does not change its colour all at once.
#[test]
fn hardly_any_gusts_are_as_good_as_none() {
    let sound = |depth: f64| {
        let rig = plain(48_000)
            .with(HIGH_CUT, Hertz(1_000.0))
            .with(GUST_DEPTH, Decibels(depth))
            .with(GUSTS_TO_HIGH_CUT, Octaves(6.0));
        let [left, _] = heard(rig, 60 * 48_000);
        left
    };
    let still = sound(0.0);
    let power = |sound: &[f64]| sound.iter().map(|one| one * one).sum::<f64>();
    // The noise is the same one, so what is left of the difference is what the gusts did.
    let left = |depth: f64| {
        let differs: Vec<_> = sound(depth)
            .iter()
            .zip(&still)
            .map(|(one, other)| one - other)
            .collect();
        db(power(&differs) / power(&still)) * 0.5
    };
    let [hardly, little] = [0.02, 2.0].map(left);
    assert!(hardly < -30.0, "{hardly} dB");
    assert!(little > -15.0, "{little} dB");
}

/// The highs may rise with the level, but not by a step of it.
#[test]
fn gusts_do_not_tick_when_their_parameters_leap() {
    let dark = || {
        plain(48_000)
            .with(COLOUR, Decibels(-6.0))
            .with(HIGH_CUT, Hertz(100.0))
            .with(GUST_DEPTH, Decibels(20.0))
            .with(GUSTS_TO_HIGH_CUT, Octaves(0.0))
            .with(GUST_TIME, Seconds(30.0))
    };
    let highs = |leap: fn(&mut ControlSide<f64>, Flicks, bool) -> Result<(), SendError>| {
        let sound = leaping(dark, |control, time, step| {
            if step < 300 || step % 50 != 0 {
                return Ok(());
            }
            leap(control, time, step % 100 == 0)
        });
        tick(&sound, 48_000, 12_000)
    };
    let usual = highs(|_, _, _| Ok(()));
    let time = highs(|control, time, is_first| {
        control.send_value(
            NODE,
            GUST_TIME,
            time,
            Seconds(if is_first { 2.0 } else { 30.0 }),
        )
    });
    let waves = highs(|control, time, is_first| {
        control.send_value(NODE, WAVES, time, Ratio(if is_first { 1.0 } else { 0.0 }))
    });
    for leaps in [time, waves] {
        assert!(leaps < usual + 15.0, "{leaps} dB after {usual} dB");
    }
}

#[test]
fn a_strong_gust_opens_the_high_cut() {
    // The levels of a low and of a high part of the noise, second by second. The gusts are the same ones.
    let parts = |opens: f64| -> Vec<[f64; 2]> {
        let rig = plain(48_000)
            .with(HIGH_CUT, Hertz(1_000.0))
            .with(GUST_DEPTH, Decibels(20.0))
            .with(GUSTS_TO_HIGH_CUT, Octaves(opens));
        let [left, _] = heard(rig, 300 * 48_000);
        let powers = left
            .chunks_exact(48_000)
            .map(|part| Powers::new(part, 48_000));
        let bands = [[200.0, 400.0], [8_000.0, 12_000.0]];
        powers
            .map(|powers| bands.map(|band| powers.density(band)))
            .collect()
    };
    let still = parts(0.0);
    let mut order: Vec<usize> = (0..still.len()).collect();
    order.sort_by(|one, other| still[*one][0].total_cmp(&still[*other][0]));
    let brighter = |parts: &[[f64; 2]]| {
        let mean = |chosen: &[usize]| {
            let highs = chosen.iter().map(|part| parts[*part][1] - parts[*part][0]);
            highs.sum::<f64>() / number(chosen.len())
        };
        mean(&order[270..]) - mean(&order[..30])
    };
    assert!(brighter(&still).abs() < 1.5);
    let opened = brighter(&parts(4.0));
    assert!((10.0..25.0).contains(&opened), "{opened}");
}

/// What two waves that are as loud as each other differ by in their highs.
#[test]
fn some_waves_break_brighter_than_others_that_are_as_loud() {
    let rig = plain(48_000)
        .with(HIGH_CUT, Hertz(1_000.0))
        .with(GUST_DEPTH, Decibels(20.0))
        .with(GUST_TIME, Seconds(10.0))
        .with(GUSTS_TO_HIGH_CUT, Octaves(3.0))
        .with(WAVES, Ratio(1.0));
    let [left, _] = heard(rig, 900 * 48_000);
    let parts = left.chunks_exact(24_000).map(|part| {
        let powers = Powers::new(part, 48_000);
        [[200.0, 400.0], [4_000.0, 8_000.0]].map(|band| powers.density(band))
    });
    let parts: Vec<_> = parts.collect();
    let most = |parts: &[[f64; 2]], which: usize| {
        let levels = parts.iter().map(|part| part[which]);
        levels.fold(f64::NEG_INFINITY, math::max)
    };
    // A crest is the loudest moment within 4.5 s before and after, and the highs follow it.
    let crests = (9..parts.len() - 9).filter_map(|place| {
        let around = &parts[place - 9..place + 10];
        let is_crest = parts[place][0] >= most(around, 0);
        is_crest.then(|| [parts[place][0], most(&parts[place..place + 5], 1)])
    });
    let mut crests: Vec<_> = crests.collect();
    // One in ten seconds.
    assert!((80..=100).contains(&crests.len()), "{}", crests.len());
    crests.sort_by(|one, other| one[0].total_cmp(&other[0]));
    let differ = crests.windows(2).map(|two| (two[1][1] - two[0][1]).abs());
    let mean = differ.sum::<f64>() / number(crests.len() - 1);
    assert!(mean > 1.8, "{mean} dB");
}

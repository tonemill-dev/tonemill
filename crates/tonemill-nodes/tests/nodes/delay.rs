//! The delay: when, where and how loud echoes come, and what the loop does to them.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};

use tonemill_core::control::ControlSide;
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::unit::{Decibels, Hertz, Plain, QuarterNotes, Ratio, Seconds, Time};
use tonemill_core::{
    Bars, Flicks, Layout, Meter, Sample, SampleRate, Tempo, TempoLine, Transport, math,
};
use tonemill_nodes::basic::{Pan, pan};
use tonemill_nodes::delay::{self, Change, Delay};

use crate::measure::{pad, tick};
use crate::rig::{NODE, Rig, Way};
use crate::support::{db, noise, number, sine, spectrum};

/// Only echoes.
fn wet<S: Sample>(hz: u32, layout: Layout) -> Rig<S> {
    Rig::new::<Delay>(hz, layout).set(delay::LONGEST, Seconds(1.0))
}

fn mono() -> Rig<f64> {
    wet(48_000, Layout::mono())
}

fn run(rig: &Rig<f64>, sound: Vec<f64>) -> Vec<f64> {
    rig.run(&[&[sound]]).sound.remove(0)
}

/// Runs a rig in mono and calls `send` before each control step, with its number.
fn run_with(
    rig: &Rig<f64>,
    sound: Vec<f64>,
    send: impl FnMut(usize, Flicks, &mut ControlSide<f64>),
) -> Vec<f64> {
    rig.run_with(&[&[sound]], send).sound.remove(0)
}

/// One sample at full scale, and silence.
fn click(samples: usize) -> Vec<f64> {
    let mut sound = vec![0.0; samples];
    sound[0] = 1.0;
    sound
}

fn peak(sound: &[f64]) -> f64 {
    sound.iter().map(|one| one.abs()).fold(0.0, math::max)
}

/// The place and the level of everything that is not silent.
fn echoes(sound: &[f64]) -> Vec<(usize, f64)> {
    let all = sound.iter().copied().enumerate();
    all.filter(|(_, level)| level.abs() > 1e-9).collect()
}

/// What comes out of a line that hears how much time has passed: the places that are read, in
/// samples before the present.
fn places(
    rig: &Rig<f64>,
    samples: usize,
    send: impl FnMut(usize, Flicks, &mut ControlSide<f64>),
) -> Vec<f64> {
    let heard = run_with(rig, (0..samples).map(number).collect(), send);
    let heard = heard.into_iter().enumerate();
    heard.map(|(place, heard)| number(place) - heard).collect()
}

#[test]
fn a_hundred_repeats_are_the_same_to_the_bit_at_every_rate() {
    for (hz, layout) in [
        (8_000, Layout::stereo()),
        (44_100, Layout::stereo()),
        (192_000, Layout::mono()),
    ] {
        let channels = layout.channels().len();
        let rig = wet::<f32>(hz, layout)
            .with(delay::TIME, Seconds(0.0123))
            .with(delay::FEEDBACK, Ratio(1.0));
        let time = Seconds(0.0123 * f64::from(hz)).0.round();
        let time = (0..5_000)
            .find(|samples| number(*samples) >= time)
            .expect("a time");
        let all = noise::<f32>(channels * time);
        let sounds: Vec<Vec<f32>> = all
            .chunks(time)
            .map(|sound| [sound, &vec![0.0; 101 * time][..]].concat())
            .collect();
        for (heard, sound) in rig.run(&[&sounds]).sound.iter().zip(&sounds) {
            assert!(heard[..time].iter().all(|sample| *sample == 0.0));
            for (number, repeat) in heard.chunks_exact(time).enumerate().skip(1).take(101) {
                assert_eq!(repeat, &sound[..time], "{hz} Hz, repeat {number}");
            }
        }
    }
}

#[test]
fn without_echoes_in_the_mix_every_bit_passes_whatever_the_loop_does() {
    let mut sound = noise::<f32>(200 * 32);
    sound[77] = -0.0;
    let rig = wet::<f32>(48_000, Layout::mono())
        .with(delay::MIX, Ratio(0.0))
        .with(delay::TIME, Seconds(0.003))
        .with(delay::FEEDBACK, Ratio(1.25))
        .with(delay::FEEDBACK_DRIVE, Decibels(12.0));
    let heard = rig.run(&[std::slice::from_ref(&sound)]).sound.remove(0);
    let bits = |sound: &[f32]| sound.iter().map(|one| one.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&heard), bits(&sound));
}

#[test]
fn a_mix_has_a_share_of_both() {
    let rig = mono()
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FEEDBACK, Ratio(0.5))
        .with(delay::MIX, Ratio(0.25));
    let heard = echoes(&run(&rig, click(1_000)));
    assert_eq!(heard, [(0, 0.75), (480, 0.25), (960, 0.125)]);
}

#[test]
fn taps_on_both_sides_take_turns() {
    let rig = |layout| {
        wet::<f64>(48_000, layout)
            .set(delay::TAPS, 2)
            .with(delay::TIME.at(0), Seconds(0.01))
            .with(delay::PAN.at(0), Plain(-1.0))
            .with(delay::TIME.at(1), Seconds(0.02))
            .with(delay::PAN.at(1), Plain(1.0))
            .with(delay::LEVEL.at(1), Decibels(-6.0))
            .with(delay::FEEDBACK, Ratio(0.5))
    };
    let half = math::db_to_gain(-6.0);
    // Also of sound that is on one side only, which is 3 dB quieter then.
    for (level, sound) in [(2.0, [1.0, 1.0]), (1.0, [0.0, 1.0]), (1.0, [1.0, 0.0])] {
        let sounds = sound.map(|level| {
            let sound = click(2_000).into_iter();
            sound.map(|one| one * level).collect::<Vec<_>>()
        });
        let level = level * FRAC_1_SQRT_2;
        let heard = rig(Layout::stereo()).run(&[&sounds]).sound;
        let close = |heard: &[f64], wanted: [(usize, f64); 2]| {
            let heard = echoes(heard);
            assert_eq!(heard.len(), 2, "{heard:?}");
            for ((place, level), (wanted_place, wanted)) in heard.into_iter().zip(wanted) {
                assert_eq!(place, wanted_place);
                assert!((level - wanted).abs() < 1e-9, "{level}, {wanted}");
            }
        };
        close(&heard[0], [(480, level), (1_440, 0.5 * level)]);
        close(
            &heard[1],
            [(960, half * level), (1_920, 0.5 * half * level)],
        );
    }
    // Mono has no sides, unless the output is stereo. Then a tap is as loud there as a pan makes it.
    let heard = rig(Layout::mono()).run(&[&[click(1_000)]]).sound;
    assert_eq!(heard.len(), 1);
    assert_eq!(echoes(&heard[0]), [(480, 1.0), (960, half)]);
    let rig = rig(Layout::mono()).set(delay::OUTPUT_LAYOUT, delay::OutputLayout::Stereo);
    let heard = rig.run(&[&[click(1_000)]]).sound;
    assert_eq!(heard.len(), 2);
    for (heard, (place, level)) in heard.iter().zip([(480, 1.0), (960, half)]) {
        let heard = echoes(heard);
        assert_eq!((heard.len(), heard[0].0), (1, place));
        assert!((heard[0].1 - level * 2.0 * FRAC_1_SQRT_2).abs() < 1e-9);
    }
}

/// So an engineer finds the places where a pan would put them.
#[test]
fn a_tap_places_centred_sound_as_a_pan_does() {
    let sound = click(1_000);
    for place in [-1.0, -0.3, 0.0, 0.6, 1.0] {
        let tap = wet::<f64>(48_000, Layout::stereo())
            .with(delay::TIME, Seconds(0.01))
            .with(delay::PAN, Plain(place));
        let tap = tap.run(&[&[sound.clone(), sound.clone()]]).sound;
        let node = Rig::<f64>::new::<Pan>(48_000, Layout::mono()).with(pan::PAN, Plain(place));
        let node = node.run(&[std::slice::from_ref(&sound)]).sound;
        for (tap, node) in tap.iter().zip(&node) {
            assert!((tap[480] - node[0]).abs() < 1e-9, "at {place}");
        }
    }
}

/// Sound on one side gets quieter toward the other one, and part of it goes there.
#[test]
fn a_tap_moves_sound_from_one_side_toward_the_other() {
    let tap = wet::<f64>(48_000, Layout::stereo())
        .with(delay::TIME, Seconds(0.01))
        .with(delay::PAN, Plain(0.6));
    let heard = tap.run(&[&[click(960), vec![0.0; 960]]]).sound;
    for (heard, wanted) in heard.iter().zip([0.437, 0.454]) {
        assert!((heard[480] - wanted).abs() < 5e-4, "{}", heard[480]);
    }
}

/// As the documentation of the place says.
#[test]
fn sound_on_one_side_gets_a_little_quieter_still_on_its_way_to_the_other_one() {
    let level = |place: f64| {
        let tap = wet::<f64>(48_000, Layout::stereo())
            .with(delay::TIME, Seconds(0.01))
            .with(delay::PAN, Plain(place));
        let heard = tap.run(&[&[click(960), vec![0.0; 960]]]).sound;
        let [left, right] = [0, 1].map(|side| heard[side][480]);
        db((left * left + right * right).sqrt())
    };
    let levels = [-1.0, 0.0, 1.0].map(level);
    for (level, wanted) in levels.into_iter().zip([-3.01, 0.0, -3.01]) {
        assert!((level - wanted).abs() < 0.01, "{levels:?}");
    }
    let quietest = (1..20).map(|place| level(0.05 * f64::from(place)));
    let quietest = quietest.fold(0.0, math::min);
    assert!((-4.2..-4.1).contains(&quietest), "{quietest} dB");
}

/// With one tap and the loop alone, evenly, and to the bit.
#[test]
fn a_ping_pong_goes_from_side_to_side() {
    let rig = |layout| {
        wet::<f64>(48_000, layout)
            .with(delay::TIME, Seconds(0.01))
            .with(delay::PING_PONG, true)
            .with(delay::FEEDBACK, Ratio(0.5))
    };
    // What is on both sides or on one of them all begins on the left.
    for sound in [[1.0, 1.0], [0.0, 1.0], [1.0, 0.0]] {
        let sounds = sound.map(|level| {
            click(2_000)
                .iter()
                .map(|one| one * level)
                .collect::<Vec<_>>()
        });
        let heard = rig(Layout::stereo()).run(&[&sounds]).sound;
        let level = (sound[0] + sound[1]) * FRAC_1_SQRT_2;
        for (heard, first) in heard.iter().zip([1, 2]) {
            let heard = echoes(heard);
            assert_eq!(heard.len(), 2, "{heard:?}");
            for ((place, heard), repeat) in heard.into_iter().zip([first, first + 2]) {
                assert_eq!(place, 480 * repeat);
                let wanted = level / number(1 << (repeat - 1));
                assert!((heard - wanted).abs() < 1e-9, "{heard}, {wanted}");
            }
        }
    }
    // Mono has no sides.
    let heard = rig(Layout::mono()).run(&[&[click(1_000)]]).sound;
    assert_eq!(echoes(&heard[0]), [(480, 1.0), (960, 0.5)]);
}

/// The echoes come closer together, still take turns and keep their power, whatever side the sound is on.
/// A sum of both sides loses nothing.
#[test]
fn a_ping_pong_goes_as_far_as_its_width() {
    let heard = |layout: Layout, output, width: f64, pan: f64, sound: &[Vec<f64>]| {
        let rig = wet::<f64>(48_000, layout)
            .set(delay::OUTPUT_LAYOUT, output)
            .with(delay::TIME, Seconds(0.01))
            .with(delay::PING_PONG, true)
            .with(delay::PING_PONG_WIDTH, Ratio(width))
            .with(delay::PAN, Plain(pan))
            .with(delay::FEEDBACK, Ratio(1.0));
        let heard = rig.run(&[sound]).sound;
        [1, 2, 3, 4].map(|repeat| [heard[0][480 * repeat], heard[1][480 * repeat]])
    };
    let sound = |[left, right]: [f64; 2]| {
        [left, right].map(|level| {
            click(2_000)
                .iter()
                .map(|one| level * one)
                .collect::<Vec<_>>()
        })
    };
    let input = delay::OutputLayout::Input;
    for sides in [[1.0, 1.0], [1.0, 0.0], [0.0, 1.0]] {
        let level = (sides[0] + sides[1]) * FRAC_1_SQRT_2;
        // How far the quieter side is below the louder one.
        for (width, share) in [(1.0, 0.0), (0.5, 0.414_213_562), (0.0, 1.0)] {
            let echoes = heard(Layout::stereo(), input, width, 0.0, &sound(sides));
            for (repeat, [left, right]) in echoes.into_iter().enumerate() {
                let what = format!("{sides:?}, {width}, {repeat}: {left}, {right}");
                let [near, far] = if repeat % 2 == 0 {
                    [left, right]
                } else {
                    [right, left]
                };
                assert!((far - share * near).abs() < 1e-9, "{what}");
                let power = left * left + right * right;
                assert!((power - level * level).abs() < 1e-9, "{what}");
                assert!(left + right > level - 1e-9, "{what}");
            }
        }
    }
    // Exactly opposite sides cancel at every width, as the ping-pong adds them up.
    for width in [0.0, 1.0] {
        let echoes = heard(Layout::stereo(), input, width, 0.0, &sound([1.0, -1.0]));
        assert!(
            echoes.iter().flatten().all(|one| one.abs() < 1e-12),
            "{echoes:?}"
        );
    }
    // Mono sound is on both sides, and does the same. From the middle, a tap still gets to its place.
    let mono = [click(2_000)];
    let stereo = delay::OutputLayout::Stereo;
    for (pan, wanted) in [(0.0, [1.0; 2]), (-1.0, [SQRT_2, 0.0])] {
        for echo in heard(Layout::mono(), stereo, 0.0, pan, &mono) {
            let is_there = echo
                .iter()
                .zip(wanted)
                .all(|(one, wanted)| (one - wanted).abs() < 1e-9);
            assert!(is_there, "{pan}: {echo:?}");
        }
    }
}

#[test]
fn a_width_does_nothing_without_a_ping_pong() {
    let sounds = [noise::<f64>(2_000), click(2_000)];
    let heard = [0.0, 1.0].map(|width| {
        let rig = wet::<f64>(48_000, Layout::stereo())
            .with(delay::TIME, Seconds(0.01))
            .with(delay::PING_PONG_WIDTH, Ratio(width));
        rig.run(&[&sounds]).sound
    });
    assert_eq!(heard[0], heard[1]);
}

/// Echoes that sound already go to where the width puts them, and stay as loud on their way.
#[test]
fn a_width_that_moves_leaves_the_echoes_as_loud() {
    let burst = noise::<f64>(4_800);
    let sound = [burst.clone(), vec![0.0; 4_800 * 9]].concat();
    let rig = wet::<f64>(48_000, Layout::stereo())
        .with(delay::TIME, Seconds(0.1))
        .with(delay::PING_PONG, true)
        .with(delay::FEEDBACK, Ratio(1.0));
    let heard = rig.run_with(&[&[sound.clone(), sound]], |step, at, control| {
        if step % 100 == 99 {
            let width = if step % 200 == 99 { 0.0 } else { 1.0 };
            let sent = control.send_value(NODE, delay::PING_PONG_WIDTH, at, Ratio(width));
            sent.expect("it fits");
        }
    });
    let parts = heard.sound[0].chunks(480).zip(heard.sound[1].chunks(480));
    for (place, (left, right)) in parts.enumerate().skip(10) {
        let power = |sound: &[f64]| sound.iter().map(|one| one * one).sum::<f64>();
        let source = &burst[480 * (place % 10)..][..480];
        let change = 0.5 * db((power(left) + power(right)) / (2.0 * power(source)));
        assert!(change.abs() < 0.05, "{place}: {change} dB");

        // The control steps since the width became narrow, and wide again after a hundred. Each part has
        // 15 of them.
        let since = (15 * place + 100) % 200;
        if (16..80).contains(&(since % 100)) {
            let is_there = left.iter().zip(right).all(|(left, right)| {
                let rest = if since < 100 {
                    left - right
                } else {
                    left * right
                };
                rest.abs() < 1e-9
            });
            assert!(is_there, "{place}: not where the width puts them");
        }
    }
}

/// For ever, without a loss, and without a tick when a hand switches it.
#[test]
fn a_ping_pong_comes_and_goes_while_it_repeats() {
    let rig = wet::<f64>(48_000, Layout::stereo())
        .with(delay::TIME, Seconds(0.02))
        .with(delay::PING_PONG, true)
        .with(delay::FEEDBACK, Ratio(1.0));
    let first = noise::<f64>(960);
    let sound = [first.clone(), vec![0.0; 960 * 101]].concat();
    let silence = vec![0.0; sound.len()];
    let heard = rig.run(&[&[sound, silence]]).sound;
    for repeat in 1..100 {
        let [here, there] = if repeat % 2 == 1 { [0, 1] } else { [1, 0] };
        let part = 960 * repeat..960 * (repeat + 1);
        let once = &heard[0][960..1_920];
        assert_eq!(&heard[here][part.clone()], once, "{repeat}");
        assert!(heard[there][part].iter().all(|sample| *sample == 0.0));
    }

    let sound: Vec<_> = (0..48_000)
        .map(|place| 0.1 * math::min(number(place) / 9_600.0, 1.0) * sine(1, 960, place))
        .collect();
    let rig = rig.with(delay::FEEDBACK, Ratio(0.5));
    let heard = rig.run_with(&[&[sound.clone(), sound]], |step, at, control| {
        if step % 200 == 199 {
            let sent = control.send_value(NODE, delay::PING_PONG, at, step % 400 == 199);
            sent.expect("it fits");
        }
    });
    for heard in heard.sound {
        let steps = heard.windows(2).map(|two| (two[1] - two[0]).abs());
        assert!(steps.fold(0.0, math::max) < 0.01);
    }
}

/// Also after one that is switched off. So a hand that mutes taps never changes the rhythm.
#[test]
fn all_taps_repeat_after_the_longest_time() {
    let places = |on: [bool; 3], switch: Option<bool>| -> Vec<usize> {
        let taps = (0..3).zip([0.003, 0.01, 0.007]).zip(on);
        let rig = taps.fold(
            mono().set(delay::TAPS, 3).with(delay::FEEDBACK, Ratio(0.5)),
            |rig, ((tap, time), on)| {
                rig.with(delay::TIME.at(tap), Seconds(time))
                    .with(delay::ON.at(tap), on)
            },
        );
        let heard = run_with(&rig, click(1_400), |step, time, control| {
            if let Some(is_on) = switch.filter(|_| step == 20) {
                let sent = control.send_value(NODE, delay::ON.at(1), time, is_on);
                sent.expect("it fits");
            }
        });
        let heard = echoes(&heard);
        heard.into_iter().map(|(place, _)| place).collect()
    };
    let with_all = [144, 336, 480, 624, 816, 960, 1_104, 1_296];
    assert_eq!(places([true; 3], None), with_all);
    let without_last = [144, 336, 624, 816, 1_104, 1_296];
    assert_eq!(places([true, false, true], None), without_last);
    // With none, they go on unheard, and are there for the next one that is switched on.
    assert_eq!(places([false; 3], Some(true)), [960]);
}

#[test]
fn a_tap_that_nobody_hears_goes_to_its_time_at_once() {
    let rig = mono()
        .set(delay::TAPS, 2)
        .with(delay::FEEDBACK, Ratio(0.0))
        .with(delay::TIME_CHANGE, Change::Bend)
        .with(delay::ON.at(1), false)
        .with(delay::TIME.at(0), Seconds(0.01))
        .with(delay::TIME.at(1), Seconds(0.5));
    let sound = noise::<f64>(200 * 32);
    let heard = run_with(&rig, sound.clone(), |step, at, control| {
        if step == 100 {
            let sent = control.send_value(NODE, delay::TIME.at(1), at, Seconds(0.02).into());
            sent.expect("it fits");
            let sent = control.send_value(NODE, delay::ON.at(1), at, true);
            sent.expect("it fits");
        }
    });
    // It comes in within 10 ms, already at its place.
    for place in 100 * 32..heard.len() {
        let share = math::min(number(place + 1 - 100 * 32) / 480.0, 1.0);
        let wanted = sound[place - 480] + sound[place - 960] * share;
        assert!((heard[place] - wanted).abs() < 1e-9, "at {place}");
    }
}

/// It is a change of the time like any other one.
#[test]
fn a_time_goes_from_one_unit_to_the_other() {
    let rig = mono()
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FADE_TIME, Seconds(0.02))
        .with(delay::FEEDBACK, Ratio(0.0));
    let places = places(&rig, 300 * 32, |step, at, control| {
        let time: Time = match step {
            100 => QuarterNotes(0.05).into(),
            200 => Seconds(0.01).into(),
            _ => return,
        };
        let sent = control.send_value(NODE, delay::TIME, at, time);
        sent.expect("it fits");
    });
    // 0.025 seconds at 120 quarter notes per minute.
    for (step, samples) in [(99, 480.0), (100 + 15, 840.0), (199, 1_200.0), (299, 480.0)] {
        let place = places[step * 32 - 1];
        assert!((place - samples).abs() < 1e-6, "step {step}: {place}");
    }
}

/// Music in 7/8 at a tempo in quarter notes per minute.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a tempo is a small number above zero"
)]
fn music(tempo: f64) -> Transport {
    let bars = Bars::from(Meter::new(7, 8).expect("a meter"));
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let tempo = Tempo::from_milli_bpm((tempo * 1_000.0).round() as u32);
    Transport::new(rate, tempo.expect("a tempo"), bars)
}

#[test]
fn a_time_in_quarter_notes_follows_the_tempo() {
    let rig = mono()
        .with(delay::TIME, QuarterNotes(0.75))
        .with(delay::FEEDBACK, Ratio(0.0));
    let samples = 200 * 1_024;
    // A dotted eighth lasts 0.375 seconds at 120, 0.0375 at 1,200, and 4.5 at 10, which is more than
    // the longest. Whatever the tempo, no time is below 1 ms.
    for (tempo, wanted) in [
        (120.0, 18_000.0),
        (1_200.0, 1_800.0),
        (10.0, 48_000.0),
        (4_000_000.0, 48.0),
    ] {
        let places = places(&rig, samples, |step, time, control| {
            if step == 1_000 {
                let sent = control.send_transport(music(tempo).started(time));
                sent.expect("it fits");
            }
        });
        // As soon as the fade is over, and the line is full. To slide there would take longer.
        let from = [32 * 1_000 + 2_400 + 32, 48_000][usize::from(wanted > 32_000.0)];
        for place in &places[from..] {
            assert!((place - wanted).abs() < 1e-9, "at {tempo}: {place}");
        }
    }
}

/// One fade after the other would mix two places that lie a few samples apart, which takes highs away,
/// and each repeat would go through that again.
#[test]
fn repeats_keep_their_highs_while_a_time_drifts() {
    const BURST: usize = 8_192;
    let mut sound = noise::<f64>(BURST);
    sound.resize(560_000, 0.0);
    // Between 2 and 18 kHz.
    let power = |sound: &[f64]| {
        let parts = sound.chunks(BURST).map(|part| {
            let levels = spectrum(&[part, &vec![0.0; BURST - part.len()]].concat());
            let levels = &levels[BURST / 24..BURST * 3 / 8];
            levels.iter().map(|level| level * level).sum::<f64>()
        });
        10.0 * math::log10(parts.sum::<f64>())
    };
    // By a tempo that goes evenly within 10 seconds, or by a hand or CV that swings. The application
    // can send such a tempo as one line, or one after the other.
    for (tempo, is_line) in [
        (Some(121.0), false),
        (Some(90.0), false),
        (Some(90.0), true),
        (None, false),
    ] {
        let rig = mono()
            .with(delay::FEEDBACK, Ratio(1.0))
            .with(delay::TIME, QuarterNotes(0.75));
        let heard = run_with(&rig, sound.clone(), |step, at, control| {
            // A hand or a host sends less often than a tempo is read.
            if tempo.is_none() && step % 16 != 0 {
                return;
            }
            let seconds = number(step) / 1_500.0;
            let sent = if let Some(to) = tempo.filter(|_| is_line) {
                if step > 0 {
                    return;
                }
                let [from, to] = [120.0, to].map(|bpm| music(bpm).tempo(at));
                let over = Flicks::from_seconds(10);
                let line = TempoLine { from, to, over };
                control.send_transport(music(120.0).with_tempo(at, line).started(at))
            } else if let Some(tempo) = tempo {
                let bpm = 120.0 + (tempo - 120.0) * math::min(seconds / 10.0, 1.0);
                control.send_transport(music(bpm).started(at))
            } else {
                let time = 0.375 * (1.0 + 0.01 * math::sin(TAU * 0.5 * seconds));
                control.send_value(NODE, delay::TIME, at, Seconds(time).into())
            };
            sent.expect("it fits");
        });
        // As long as one repeat after the other.
        let loop_at_end = if tempo == Some(90.0) { 24_000 } else { 18_000 };
        let first = power(&heard[17_900..35_900]);
        let last = power(&heard[heard.len() - loop_at_end..]);
        // At 90, all get lower and longer, and highs from above come in.
        let change = last - first;
        assert!((-1.0..3.0).contains(&change), "to {tempo:?}: {change} dB");
    }
}

/// A step of up to 1 ms after a while could be the next value of a time that drifts.
#[test]
fn only_a_leap_fades() {
    for (samples, fades) in [(43.0, false), (72.0, true)] {
        let rig = mono()
            .with(delay::FEEDBACK, Ratio(0.0))
            .with(delay::TIME, Seconds(0.02))
            .with(delay::FADE_TIME, Seconds(0.05));
        let places = places(&rig, 12_800, |step, at, control| {
            if step == 200 {
                let time = Seconds((960.0 + samples) / 48_000.0);
                let sent = control.send_value(NODE, delay::TIME, at, time.into());
                sent.expect("it fits");
            }
        });
        // After a quarter of the time a fade has a quarter of the new place. What glides has gone
        // half of the way.
        let part = (places[200 * 32 + 600] - 960.0) / samples;
        let wanted = if fades { 0.25 } else { 0.5 };
        assert!((part - wanted).abs() < 0.02, "{samples}: {part}");
        assert!((places[12_799] - 960.0 - samples).abs() < 1e-6);
    }
}

#[test]
fn a_fade_goes_from_one_time_to_another_and_the_next_one_waits() {
    for hz in [48_000, 96_000] {
        let sound = noise::<f64>(9_600 * 2);
        let time = |samples: usize| Seconds(number(samples) / f64::from(hz));
        let rig = wet::<f64>(hz, Layout::mono())
            .with(delay::FEEDBACK, Ratio(0.0))
            .with(delay::TIME, time(1_000))
            .with(delay::FADE_TIME, Seconds(0.02));
        let step = rig.step();
        let heard = run_with(&rig, sound.clone(), |number, at, control| {
            let samples = match number {
                100 => 3_000,
                // While that fades.
                110 => 2_000,
                120 => 500,
                _ => return,
            };
            let sent = control.send_value(NODE, delay::TIME, at, time(samples).into());
            sent.expect("it fits");
        });
        let is_from =
            |samples: usize, place: usize| (heard[place] - sound[place - samples]).abs() < 1e-12;
        let (start, fade) = (100 * step, 30 * step);
        assert!((1_000..start).all(|place| is_from(1_000, place)));
        // A share of a half belongs to the last sample of a step.
        let middle = start + fade / 2 - 1;
        let half = f64::midpoint(sound[middle - 1_000], sound[middle - 3_000]);
        assert!((heard[middle] - half).abs() < 1e-9);
        assert!(!is_from(3_000, start + fade - 2));
        assert!(is_from(3_000, start + fade - 1));
        // Straight to the latest one. It can wait for the next control step.
        for place in middle + fade..middle + fade + 100 {
            let (old, new) = (sound[place - 3_000], sound[place - 500]);
            let share = 0.5 + number(place - middle - fade) / number(fade);
            let error = heard[place] - old - (new - old) * share;
            assert!(error.abs() < 0.04 * (new - old).abs() + 1e-9);
        }
        let end = start + 2 * fade + step - 1;
        assert!((end..sound.len()).all(|place| is_from(500, place)));
    }
}

/// Bends from one time to another, both in seconds, and gives the places after that.
///
/// They are found in the phase of a tone, as the level of a sound that hears time pass says it less
/// exactly between samples.
#[expect(
    clippy::disallowed_methods,
    reason = "this measures, and the last bits do not matter"
)]
fn bend(hz: u32, bend_time: f64, from: f64, to: f64) -> Vec<f64> {
    const PERIOD: usize = 48;
    let rig = wet::<f64>(hz, Layout::stereo())
        .with(delay::FEEDBACK, Ratio(0.0))
        .with(delay::TIME_CHANGE, Change::Bend)
        .with(delay::BEND_TIME, Seconds(bend_time))
        .with(delay::TIME, Seconds(from));
    let step = rig.step();
    // More than the longest time, which has to be full.
    let start = (2 * usize::try_from(hz).expect("a small number")).next_multiple_of(step);
    let turn = |place: usize| TAU * number(place % PERIOD) / number(PERIOD);
    let tone = |of: fn(f64) -> f64| (0..3 * start).map(|place| of(turn(place))).collect();
    let sounds: [Vec<f64>; 2] = [tone(math::sin), tone(math::cos)];
    let heard = rig.run_with(&[&sounds], |number, time, control| {
        if number * step == start {
            let sent = control.send_value(NODE, delay::TIME, time, Seconds(to).into());
            sent.expect("it fits");
        }
    });
    let mut before = from * f64::from(hz);
    let phases = heard.sound[0].iter().zip(&heard.sound[1]).enumerate();
    let places = phases.skip(start - 1).map(|(place, (sin, cos))| {
        let place = (turn(place) - sin.atan2(*cos)) / TAU * number(PERIOD);
        // Whole turns are missing. It never goes far in one sample.
        before += (place - before + 24.0).rem_euclid(number(PERIOD)) - 24.0;
        before
    });
    places.collect()
}

#[test]
fn a_bend_slides_to_its_time_and_arrives_at_a_whole_sample() {
    for (hz, from, to) in [
        (48_000, 0.2, 0.15),
        (48_000, 0.15, 0.2),
        (96_000, 0.2, 0.15),
    ] {
        let rate = f64::from(hz);
        let places = bend(hz, 0.4, from, to);
        let way = |part: f64| (from + part * (to - from)) * rate;
        assert!((places[0] - way(0.0)).abs() < 1e-6);
        // 99% of it in this time.
        let after = |seconds: f64| {
            let place = (0..places.len())
                .find(|place| number(*place) >= seconds * rate)
                .expect("in range");
            (places[place] - way(0.0)) / (way(1.0) - way(0.0))
        };
        assert!((after(0.4) - 0.99).abs() < 0.001, "{}", after(0.4));
        assert!((0.3..0.6).contains(&after(0.12)), "{}", after(0.12));
        let end = places.len() - 1;
        assert!((places[end] - way(1.0).round()).abs() < 1e-9);

        // It never turns back, and its speed changes without a leap.
        let speeds: Vec<_> = places.windows(2).map(|two| two[1] - two[0]).collect();
        let direction = (to - from).signum();
        assert!(speeds.iter().all(|speed| speed * direction > -1e-6));
        let leap = speeds.windows(2).map(|two| (two[1] - two[0]).abs());
        assert!(leap.fold(0.0, math::max) < 1e-3);
    }
}

/// So they are after a fade, and after a change by a single sample.
#[test]
fn after_a_bend_echoes_are_the_same_to_the_bit_again() {
    // Neither of the new times is a whole number of samples.
    for (from, to) in [(480.0, 700.4), (700.0, 480.6), (480.0, 480.6)] {
        for change in [Change::Fade, Change::Bend] {
            let rig = wet::<f64>(48_000, Layout::mono())
                .with(delay::FEEDBACK, Ratio(0.0))
                .with(delay::TIME_CHANGE, change)
                .with(delay::BEND_TIME, Seconds(0.05))
                .with(delay::TIME, Seconds(from / 48_000.0));
            let sound = noise::<f64>(500 * 32);
            let heard = run_with(&rig, sound.clone(), |step, at, control| {
                if step == 100 {
                    let sent =
                        control.send_value(NODE, delay::TIME, at, Seconds(to / 48_000.0).into());
                    sent.expect("it fits");
                }
            });
            // 0.1 seconds later.
            let samples = if to > 700.0 { 700 } else { 481 };
            let echoes = sound[250 * 32 - samples..].iter();
            assert!(heard[250 * 32..].iter().eq(echoes.take(250 * 32)));
        }
    }
}

#[test]
fn a_bend_goes_no_further_than_an_octave_and_a_fifth() {
    for (from, to, limit) in [(0.05, 0.9, 1.0 / 3.0), (0.9, 0.05, 3.0)] {
        let places = bend(48_000, 0.01, from, to);
        let pitches = places.windows(2).map(|two| 1.0 - (two[1] - two[0]));
        let farthest = if limit > 1.0 {
            pitches.fold(1.0, math::max)
        } else {
            pitches.fold(1.0, math::min)
        };
        assert!((farthest / limit - 1.0).abs() < 1e-3, "{farthest}");
    }
}

/// Right behind the present there is nothing yet, and beyond the longest time nothing any more.
#[test]
fn a_bend_to_the_ends_of_the_line_arrives_there() {
    // 1 ms has 32 samples at 32 kHz, which is as close as a place can come that moves.
    for (hz, from, to) in [
        (48_000, 0.9, 0.001),
        (32_000, 0.9, 0.001),
        (48_000, 0.3, 1.0),
    ] {
        let places = bend(hz, 0.01, from, to);
        let end = places[places.len() - 1];
        assert!((end - to * f64::from(hz)).abs() < 1e-6, "{end}");
        let speeds = places.windows(2).map(|two| (two[1] - two[0]).abs());
        assert!(speeds.fold(0.0, math::max) < 2.001);
    }
    // There are only 8 samples in 1 ms, which is too close for a place that moves.
    let rig = wet::<f64>(8_000, Layout::mono())
        .with(delay::FEEDBACK, Ratio(0.0))
        .with(delay::TIME_CHANGE, Change::Bend)
        .with(delay::TIME, Seconds(0.01));
    let places = places(&rig, 3_200, |step, time, control| {
        if step == 100 {
            let sent = control.send_value(NODE, delay::TIME, time, Seconds(0.001).into());
            sent.expect("it fits");
        }
    });
    assert!((places[3_199] - 8.0).abs() < 1e-9);
}

#[test]
fn a_bend_leaves_no_false_tones() {
    const SAMPLES: usize = 8_192;
    for (hz, speed) in [(44_100, 1.5), (48_000, 0.6), (48_000, 1.08), (96_000, 2.5)] {
        // A steady bend: the time follows a straight line.
        let rate = f64::from(hz);
        let rig = wet::<f64>(hz, Layout::mono())
            .set(delay::LONGEST, Seconds(4.0))
            .with(delay::FEEDBACK, Ratio(0.0))
            .with(delay::TIME_CHANGE, Change::Bend)
            .with(delay::BEND_TIME, Seconds(0.05))
            .with(delay::TIME, Seconds(2.0));
        let bent = (10_000.0 * speed / rate * number(SAMPLES)).round();
        let turn = TAU * bent / number(SAMPLES) / speed;
        let step = rig.step();
        let start = 2 * usize::try_from(hz).expect("a small number") / step;
        let from = (start + start / 4) * step;
        let sound = (0..from + SAMPLES).map(|place| math::sin(turn * number(place)));
        let heard = run_with(&rig, sound.collect(), |number_of_step, at, control| {
            if let Some(passed) = number_of_step.checked_sub(start) {
                let time = 2.0 + (1.0 - speed) * number(passed * step) / rate;
                let sent = control.send_value(NODE, delay::TIME, at, Seconds(time).into());
                sent.expect("it fits");
            }
        });
        let spectrum = spectrum(&heard[from..from + SAMPLES]);
        let below = spectrum.iter().enumerate().take(SAMPLES * 9 / 20);
        let rest = below
            .filter(|(bin, _)| (number(*bin) - bent).abs() > 0.5)
            .map(|(_, level)| *level);
        let highest = db(rest.fold(0.0, math::max));
        assert!(highest < -90.0, "{hz} Hz, {speed} times: {highest} dB");
    }
}

/// A burst of a tone, and what the loop makes of it later on.
fn after_a_burst(rig: &Rig<f64>, hertz: f64, level: f64, samples: usize) -> Vec<f64> {
    let tone = |place: usize| level * math::sin(TAU * hertz / 48_000.0 * number(place));
    let sound = (0..samples).map(|place| if place < 4_800 { tone(place) } else { 0.0 });
    let mut heard = run(rig, sound.collect());
    heard.split_off(samples - 4_800)
}

/// To the same level from below and from above, whatever the feedback. A pitch near Nyquist, where
/// the curve has less of a hold, would grow above all others and press them down.
#[test]
fn repeats_above_one_grow_until_they_saturate() {
    for (feedback, hertz) in [
        (1.01, 100.0),
        (1.05, 5_000.0),
        (1.25, 100.0),
        (1.25, 5_000.0),
    ] {
        let rig = mono()
            .with(delay::TIME, Seconds(0.01))
            .with(delay::FEEDBACK, Ratio(feedback));
        for level in [0.001, 0.3] {
            let heard = db(peak(&after_a_burst(&rig, hertz, level, 960_000)));
            let what = format!("{feedback}, {hertz} Hz from {level}: {heard} dB");
            assert!((-6.7..-5.0).contains(&heard), "{what}");
        }
    }
}

#[test]
fn repeats_above_one_stay_lower_with_a_drive() {
    let level = |drive| {
        let rig = mono()
            .with(delay::TIME, Seconds(0.01))
            .with(delay::FEEDBACK, Ratio(1.1))
            .with(delay::FEEDBACK_DRIVE, Decibels(drive));
        db(peak(&after_a_burst(&rig, 1_000.0, 0.1, 480_000)))
    };
    let levels = [0.0, 6.0, 12.0, 24.0].map(level);
    for (level, wanted) in levels.into_iter().zip([-5.8, -10.5, -18.2, -30.4]) {
        assert!((level - wanted).abs() < 0.5, "{levels:?}");
    }
}

/// From -60 dB, where nobody hears it, it would eat all the room within a hundred repeats.
#[test]
fn an_offset_does_not_grow_with_the_repeats() {
    for feedback in [1.01, 1.1, 1.25] {
        let rig = mono()
            .with(delay::TIME, Seconds(0.05))
            .with(delay::FEEDBACK, Ratio(feedback));
        let sound = (0..720_000).map(|place| {
            let offset = if place < 24_000 { 0.001 } else { 0.0 };
            offset + 0.001 * sine(5, 2_400, place)
        });
        let heard = run(&rig, sound.collect());
        let end = &heard[heard.len() - 2_400..];
        let offset = end.iter().sum::<f64>() / 2_400.0;
        assert!(offset.abs() < 1e-3, "{feedback}: {offset}");
        // What is heard does grow.
        assert!(peak(end) > 0.02, "{feedback}: {}", peak(end));
    }
}

#[test]
fn a_feedback_above_one_stays_bounded_whatever_comes_in() {
    type Sound = fn(usize) -> f64;
    let samples = 240_000;
    let sounds: [(&str, Sound); 4] = [
        ("constant", |_| 1.0),
        ("nyquist", |place| if place % 2 == 0 { 1.0 } else { -1.0 }),
        ("bass", |place| sine(1, 480, place)),
        ("a loud sample", |place| if place == 0 { 1e30 } else { 0.0 }),
    ];
    for (what, sound) in sounds {
        for high_cut in [40_000.0, 15_000.0] {
            let rig = wet::<f32>(48_000, Layout::mono())
                .with(delay::TIME, Seconds(0.005))
                .with(delay::FEEDBACK, Ratio(1.25))
                .with(delay::FEEDBACK_HIGH_CUT, Hertz(high_cut));
            let sound: Vec<_> = (0..samples)
                .map(|place| f32::from_f64(sound(place)))
                .collect();
            let heard = rig.run(&[&[sound]]).sound.remove(0);
            let end = heard[samples / 2..].iter().map(|one| f64::from(one.abs()));
            let end = end.fold(0.0, math::max);
            assert!((0.1..4.0).contains(&end), "{what}, {high_cut} Hz: {end}");
        }
    }
}

/// Neither itself nor what the filters around the curve make of it.
#[test]
fn the_loudest_sample_does_not_stay_in_the_loop() {
    let rig = wet::<f32>(48_000, Layout::mono())
        .with(delay::TIME, Seconds(0.005))
        .with(delay::FEEDBACK, Ratio(1.25));
    let mut sound = vec![0.0; 240_000];
    sound[100] = f32::MAX;
    let heard = rig.run(&[&[sound]]).sound.remove(0);
    assert!(heard[192_000..].iter().all(|sample| sample.abs() < 1.0));
}

/// The curve of the filter must not rise above 1 anywhere. It is steepest at a low rate, where the cut
/// lies close to Nyquist.
#[test]
fn a_high_cut_does_not_let_a_feedback_of_one_grow() {
    let rig = wet::<f64>(8_000, Layout::mono())
        .with(delay::TIME, Seconds(0.002))
        .with(delay::FEEDBACK, Ratio(1.0))
        .with(delay::FEEDBACK_HIGH_CUT, Hertz(5_700.0));
    let sound = (0..400_000).map(|place| {
        if place < 800 {
            0.01 * math::sin(TAU * 1_280.0 / 8_000.0 * number(place))
        } else {
            0.0
        }
    });
    let heard = run(&rig, sound.collect());
    let [soon, late] = [8_000, 400_000].map(|end| peak(&heard[end - 800..end]));
    assert!(late < soon, "from {soon} to {late}");
}

/// Hundreds of repeats, and what lies far below the cut is still as loud.
#[test]
fn a_high_cut_takes_nothing_from_what_lies_far_below_it() {
    let rig = mono()
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FEEDBACK, Ratio(1.0))
        .with(delay::FEEDBACK_HIGH_CUT, Hertz(19_000.0));
    let [soon, late] = [9_600, 480_000].map(|samples| {
        let heard = after_a_burst(&rig, 400.0, 0.01, samples);
        db(peak(&heard))
    });
    assert!((late - soon).abs() < 0.2, "from {soon} to {late} dB");
}

#[test]
fn while_the_loop_saturates_repeats_come_at_their_time() {
    for hz in [44_100, 96_000] {
        let rig = wet::<f64>(hz, Layout::mono())
            .with(delay::TIME, Seconds(0.01))
            .with(delay::FEEDBACK, Ratio(0.9))
            .with(delay::FEEDBACK_DRIVE, Decibels(12.0));
        // Quiet enough to keep its shape and its level.
        let sound: Vec<_> = click(20_000).iter().map(|one| one * 1e-3).collect();
        let heard = run(&rig, sound);
        let time = Seconds(0.01 * f64::from(hz)).0;
        for repeat in 0..15_u8 {
            let place = (f64::from(repeat) + 1.0) * time;
            let at = (0..heard.len())
                .find(|at| number(*at) >= place)
                .expect("in range");
            let level = 1e-3 * math::powf(0.9, f64::from(repeat));
            assert!((heard[at] / level - 1.0).abs() < 1e-2, "{hz} Hz, {repeat}");
        }
    }
}

#[test]
fn a_drive_presses_loud_repeats_below_its_level() {
    let rig = |drive| {
        mono()
            .with(delay::TIME, Seconds(0.1))
            .with(delay::FEEDBACK, Ratio(1.0))
            .with(delay::FEEDBACK_DRIVE, Decibels(drive))
    };
    // The first echo and the second one, which has gone through the curve once.
    let sound: Vec<_> = (0..14_400)
        .map(|place| {
            if place < 4_800 {
                0.5 * sine(20, 4_800, place)
            } else {
                0.0
            }
        })
        .collect();
    for drive in [6.0, 12.0] {
        let heard = run(&rig(drive), sound.clone());
        assert!((peak(&heard[4_800..9_600]) - 0.5).abs() < 1e-3);
        let gain = math::db_to_gain(drive);
        let bent = 0.5 / (1.0 + 0.25 * gain * gain).sqrt();
        let wanted = 0.5 / (gain * gain) + bent * (1.0 - 1.0 / (gain * gain));
        let second = peak(&heard[9_800..14_200]);
        assert!(
            (second - wanted).abs() < 5e-3,
            "{drive} dB: {second}, {wanted}"
        );
    }
}

/// The curve comes in and goes without a trace: before and after, repeats are the same to the bit.
#[test]
fn a_loop_that_saturated_repeats_every_bit_again() {
    let time = 960;
    let rig = wet::<f32>(48_000, Layout::stereo())
        .with(delay::TIME, Seconds(0.02))
        .with(delay::FEEDBACK, Ratio(1.0));
    let sounds: Vec<_> = noise::<f32>(2 * time)
        .chunks(time)
        .map(|sound| [sound, &vec![0.0; 40 * time][..]].concat())
        .collect();
    let send = |drive: f64| {
        let rig = &rig;
        let sounds = &sounds;
        rig.run_with(&[sounds], move |step, at, control| {
            let drive = match step {
                300 => drive,
                600 => 0.0,
                _ => return,
            };
            let sent = control.send_value(NODE, delay::FEEDBACK_DRIVE, at, Decibels(drive));
            sent.expect("it fits");
        })
        .sound
    };
    // So little that it only has to be there. Its change is far below the last bit.
    for (heard, sound) in send(1e-9).iter().zip(&sounds) {
        for repeat in heard.chunks_exact(time).skip(1) {
            assert_eq!(repeat, &sound[..time]);
        }
    }
    for heard in send(12.0) {
        let repeats: Vec<_> = heard.chunks_exact(time).collect();
        assert_eq!(repeats[1], repeats[9]);
        assert_ne!(repeats[1], repeats[25]);
        // The last one that was bent is over.
        assert_eq!(repeats[25], repeats[40]);
    }
}

/// 121 samples are as close as a place can come in a loop that saturates.
#[test]
fn a_bend_in_a_short_loop_that_saturates_does_not_tick() {
    for samples in [122.0, 96.0] {
        let rig = mono()
            .with(delay::TIME, Seconds(0.02))
            .with(delay::FEEDBACK, Ratio(0.3))
            .with(delay::TIME_CHANGE, Change::Bend)
            .with(delay::BEND_TIME, Seconds(0.01))
            .with(delay::FEEDBACK_DRIVE, Decibels(0.1));
        let sound = (0..48_000).map(|place| {
            let part = math::min(number(place) / 9_600.0, 1.0);
            0.01 * part * part * (3.0 - 2.0 * part) * sine(1, 960, place)
        });
        let heard = run_with(&rig, sound.collect(), |step, at, control| {
            if step == 750 {
                let time = Seconds(samples / 48_000.0);
                let sent = control.send_value(NODE, delay::TIME, at, time.into());
                sent.expect("it fits");
            }
        });
        let tick = tick(&heard, 48_000, 23_000);
        assert!(tick < -100.0, "to {samples}: {tick} dB");
    }
}

/// Where a place is too close to move, a time that goes from one part of a sample to another one must
/// not make it move either: the interpolator has nothing to read there.
#[test]
fn a_time_too_short_to_bend_can_move_by_a_part_of_a_sample() {
    // In a tap, and in the loop.
    for (hz, from, to, feedback) in [(8_000, 8.0, 8.32, 0.0), (22_050, 23.0, 23.3, 0.7)] {
        let rig = wet::<f64>(hz, Layout::mono())
            .with(delay::TIME, Seconds(from / f64::from(hz)))
            .with(delay::FEEDBACK, Ratio(feedback))
            .with(delay::TIME_CHANGE, Change::Bend);
        let samples = usize::try_from(hz).expect("a small number") * 2;
        let sound = pad(hz, samples).into_iter().enumerate();
        let sound = sound.map(|(place, sample)| {
            0.1 * sample * math::min(number(place) / f64::from(hz) * 2.0, 1.0)
        });
        let half = samples / 2 / rig.step();
        let heard = run_with(&rig, sound.collect(), |step, at, control| {
            if step == half {
                let time = Seconds(to / f64::from(hz));
                let sent = control.send_value(NODE, delay::TIME, at, time.into());
                sent.expect("it fits");
            }
        });
        // Highs are above 4 kHz, or whatever a low cut leaves close to that.
        let steps = heard.windows(3).skip(samples / 4);
        let steps = steps.map(|three| (three[0] - 2.0 * three[1] + three[2]).abs());
        let most = db(steps.fold(0.0, math::max));
        let still = db(0.1 * math::powf(TAU * 331.0 / f64::from(hz), 2.0) * 4.0);
        assert!(most < still, "{hz} Hz: {most} dB, {still} dB");
    }
}

/// What the cuts and the filters around the curve still hold when the loop ends must not come with
/// its next sound.
#[test]
fn a_loop_that_comes_back_has_forgotten_what_it_heard() {
    let rig = mono()
        .set(delay::LONGEST, Seconds(0.01))
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FEEDBACK, Ratio(0.5))
        .with(delay::FEEDBACK_LOW_CUT, Hertz(500.0))
        .with(delay::FEEDBACK_DRIVE, Decibels(12.0));
    let after = |first: Vec<f64>| {
        let sound = [first, vec![0.0; 60_800], noise(3_200)].concat();
        let mut heard = run_with(&rig, sound, |step, at, control| {
            let feedback = match step {
                // At once, in the middle of the sound.
                90 => 0.0,
                1_950 => 0.9,
                _ => return,
            };
            let sent = control.send_value(NODE, delay::FEEDBACK, at, Ratio(feedback));
            sent.expect("it fits");
        });
        heard.split_off(1_900 * 32)
    };
    assert_eq!(after(noise(3_200)), after(vec![0.0; 3_200]));
}

#[test]
fn a_loop_with_everything_in_it_rests_after_its_last_echo() {
    let rig = mono()
        .set(delay::LONGEST, Seconds(0.01))
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FEEDBACK, Ratio(0.01))
        .with(delay::FEEDBACK_LOW_CUT, Hertz(500.0))
        .with(delay::FEEDBACK_HIGH_CUT, Hertz(5_000.0))
        .with(delay::FEEDBACK_DRIVE, Decibels(12.0));
    let heard = rig.run(&[&[click(480_000)]]);
    // What takes the offset out rings the longest. Silence begins at -300 dB.
    assert!(
        (480 * 5..48_000 * 5).contains(&heard.awake),
        "{}",
        heard.awake
    );
}

/// Also if they were on before.
#[test]
fn a_loop_rests_whether_its_cuts_are_on_or_off() {
    let rig = mono()
        .set(delay::LONGEST, Seconds(0.01))
        .with(delay::TIME, Seconds(0.01))
        .with(delay::FEEDBACK, Ratio(0.01))
        .with(delay::FEEDBACK_LOW_CUT, Hertz(20.5))
        .with(delay::FEEDBACK_HIGH_CUT, Hertz(5_000.0));
    let awake = |switches_off: bool| {
        let heard = rig.run_with(&[&[click(480_000)]], |step, at, control| {
            if switches_off && step == 5 {
                for (key, hertz) in [
                    (delay::FEEDBACK_LOW_CUT, 20.0),
                    (delay::FEEDBACK_HIGH_CUT, 40_000.0),
                ] {
                    let sent = control.send_value(NODE, key, at, Hertz(hertz));
                    sent.expect("it fits");
                }
            }
        });
        heard.awake
    };
    // A repeat is 40 dB quieter than the one before, and silence begins at -300 dB.
    assert!((480 * 5..480 * 14).contains(&awake(true)));
    assert!((480 * 5..48_000).contains(&awake(false)));
}

/// Neither the sum of what comes in and what comes back nor a filter may keep what is no number any
/// more.
#[test]
fn sound_beyond_the_largest_number_fades_away() {
    fn check<S: Sample>(largest: S) {
        for [low_cut, high_cut] in [[20.0, 40_000.0], [500.0, 5_000.0]] {
            let rig = wet::<S>(48_000, Layout::mono())
                .with(delay::TIME, Seconds(0.003))
                .with(delay::FEEDBACK, Ratio(0.02))
                .with(delay::FEEDBACK_LOW_CUT, Hertz(low_cut))
                .with(delay::FEEDBACK_HIGH_CUT, Hertz(high_cut));
            let sound = (0..80_000).map(|place| match place {
                0..2_000 if place % 100 < 50 => largest,
                0..2_000 => -largest,
                48_500 => S::ONE,
                _ => S::ZERO,
            });
            let heard = rig.run(&[&[sound.collect::<Vec<_>>()]]).sound.remove(0);
            let end = heard[70_000..].iter().map(|sample| {
                let sample: f64 = (*sample).into();
                sample.abs()
            });
            assert!(end.fold(0.0, math::max) < 1e-3, "{high_cut} Hz");
            // What comes later has its repeats again, before the node has rested.
            let repeat: f64 = heard[48_788].into();
            assert!(repeat > 0.002, "{high_cut} Hz: {repeat}");
        }
    }
    check(f32::MAX);
    check(f64::MAX);
}

#[test]
fn the_longest_time_there_is_lasts_ten_minutes() {
    let rig = wet::<f32>(8_000, Layout::mono())
        .set(delay::LONGEST, Seconds(600.0))
        .with(delay::TIME, Seconds(600.0));
    let mut sound = vec![0.0; 4_801_000];
    sound[100] = 1.0;
    let heard = rig.run(&[&[sound]]).sound.remove(0);
    let first = heard.iter().position(|sample| *sample != 0.0);
    assert_eq!(first, Some(4_800_100));
}

/// A control with a logarithmic scale can miss its end by the last bits.
#[test]
fn a_cut_is_off_right_at_its_end() {
    let sound = [noise::<f64>(480), vec![0.0; 9_600]].concat();
    let stays = |low, high| {
        let rig = mono()
            .with(delay::TIME, Seconds(0.01))
            .with(delay::FEEDBACK, Ratio(1.0))
            .with(delay::FEEDBACK_LOW_CUT, Hertz(low))
            .with(delay::FEEDBACK_HIGH_CUT, Hertz(high));
        run(&rig, sound.clone())[9_600..10_080] == sound[..480]
    };
    assert!(stays(20.000_001, 39_999.999));
    assert!(!stays(20.5, 40_000.0));
    assert!(!stays(20.0, 39_000.0));
}

#[test]
fn a_loop_that_saturates_needs_time_for_a_repeat() {
    let rig = |drive| {
        mono()
            .with(delay::TIME, Seconds(0.001))
            .with(delay::FEEDBACK, Ratio(0.5))
            .with(delay::FEEDBACK_DRIVE, Decibels(drive))
    };
    let quiet: Vec<_> = click(200).iter().map(|one| one * 1e-3).collect();
    let loudest = |drive| -> Vec<usize> {
        let heard = run(&rig(drive), quiet.clone()).into_iter().enumerate();
        let loud = heard.filter(|(_, level)| *level > 2e-4);
        loud.map(|(place, _)| place).collect()
    };
    assert_eq!(loudest(0.0), [48, 96, 144]);
    // At 1 it does not saturate either.
    let heard = run(&rig(0.0).with(delay::FEEDBACK, Ratio(1.0)), quiet.clone());
    assert_eq!(echoes(&heard).len(), 4);
    // The tap keeps its time, and repeats follow after 89 samples for the curve and 32 more.
    assert_eq!(loudest(6.0), [48, 169]);
    // 1 ms has 44 samples at 44.1 kHz.
    let rig = wet::<f64>(44_100, Layout::mono())
        .with(delay::TIME, Seconds(0.001))
        .with(delay::FEEDBACK, Ratio(1.01));
    let heard = run(&rig, quiet);
    let loud: Vec<_> = (0..200).filter(|place| heard[*place] > 2e-4).collect();
    assert_eq!(loud, [44, 165]);
}

#[test]
fn cuts_act_on_each_repeat_but_not_on_the_first_echo() {
    const SAMPLES: usize = 4_800;
    let level = |rig: &Rig<f64>, hertz: f64, repeat: usize| {
        let tone = |place: usize| math::sin(TAU * hertz / 48_000.0 * number(place));
        let sound = (0..4 * SAMPLES).map(|place| if place < SAMPLES { tone(place) } else { 0.0 });
        let heard = run(rig, sound.collect());
        // Its ends ring. In between are whole periods.
        let from = repeat * SAMPLES + 2_400;
        let power: f64 = heard[from..from + 1_920].iter().map(|one| one * one).sum();
        db((power / 960.0).sqrt())
    };
    let rig = |low: f64, high: f64| {
        mono()
            .with(delay::TIME, Seconds(0.1))
            .with(delay::FEEDBACK, Ratio(1.0))
            .with(delay::FEEDBACK_LOW_CUT, Hertz(low))
            .with(delay::FEEDBACK_HIGH_CUT, Hertz(high))
    };
    for (low, high, hertz) in [(500.0, 40_000.0, 500.0), (20.0, 2_000.0, 2_000.0)] {
        let rig = rig(low, high);
        assert!(level(&rig, hertz, 1).abs() < 0.02);
        assert!((level(&rig, hertz, 2) + 3.0).abs() < 0.1);
        assert!((level(&rig, hertz, 3) + 6.0).abs() < 0.2);
    }
    // 12 dB for each octave.
    assert!((level(&rig(1_000.0, 40_000.0), 250.0, 2) + 24.0).abs() < 0.3);
    assert!((level(&rig(20.0, 1_000.0), 4_000.0, 2) + 24.0).abs() < 0.3);
}

/// Two taps with a pad in a loop, while something changes at step 1,500 and again at step 1,800.
fn check_ticks(what: &str, mut send: impl FnMut(bool, Flicks, &mut ControlSide<f64>)) {
    // It comes in softly, as the loop repeats how it begins.
    let pad = pad(48_000, 96_000).into_iter().enumerate();
    let sound = pad.map(|(place, sample)| {
        let part = math::min(number(place) / 9_600.0, 1.0);
        0.5 * sample * part * part * (3.0 - 2.0 * part)
    });
    let sound: Vec<_> = sound.collect();
    let rig = wet::<f64>(48_000, Layout::stereo())
        .set(delay::TAPS, 2)
        .with(delay::TIME.at(0), Seconds(0.1))
        .with(delay::TIME.at(1), Seconds(0.2))
        .with(delay::FEEDBACK, Ratio(0.5));
    let heard = rig.run_with(&[&[sound.clone(), sound]], |step, time, control| {
        if [1_500, 1_800].contains(&step) {
            send(step == 1_500, time, control);
        }
    });
    for sound in heard.sound {
        let tick = tick(&sound, 48_000, 24_000);
        assert!(tick < -60.0, "{what}: {tick} dB");
    }
}

fn check_leaps<T: ParameterType>(key: Key<T>, first: T, second: T) {
    let name = format!("{} {}", key.name(), key.place());
    check_ticks(&name, |is_first, time, control| {
        let value = if is_first { first } else { second };
        let sent = control.send_value(NODE, key, time, value);
        sent.expect("it fits");
    });
}

#[test]
fn no_leap_of_a_parameter_ticks() {
    let silent = Decibels(f64::NEG_INFINITY);
    check_leaps(delay::FEEDBACK, Ratio(0.0), Ratio(0.6));
    check_leaps(delay::FEEDBACK, Ratio(1.25), Ratio(0.5));
    check_leaps(delay::FEEDBACK_DRIVE, Decibels(24.0), Decibels(0.0));
    check_leaps(delay::ON.at(0), false, true);
    // The loop gets shorter and longer again.
    check_leaps(delay::ON.at(1), false, true);
    check_leaps(delay::LEVEL.at(0), silent, Decibels(12.0));
    check_leaps(delay::PAN.at(1), Plain(1.0), Plain(-1.0));
    check_leaps(delay::FEEDBACK_LOW_CUT, Hertz(2_000.0), Hertz(20.0));
    check_leaps(delay::FEEDBACK_HIGH_CUT, Hertz(200.0), Hertz(40_000.0));
    check_leaps(delay::FEEDBACK_HIGH_CUT, Hertz(15_000.0), Hertz(300.0));
    check_leaps(delay::MIX, Ratio(0.0), Ratio(1.0));
    for ends in [[0.0, 1.0], [1.0, 0.0]] {
        check_ticks("ping-pong width", |is_first, time, control| {
            let width = if is_first { ends[0] } else { ends[1] };
            let sent = control.send_value(NODE, delay::PING_PONG, time, true);
            sent.expect("it fits");
            let sent = control.send_value(NODE, delay::PING_PONG_WIDTH, time, Ratio(width));
            sent.expect("it fits");
        });
    }
    check_leaps(
        delay::TIME.at(1),
        Seconds(0.33).into(),
        Seconds(0.003).into(),
    );
}

/// With *ping-pong*, exactly opposite sides cancel on their way into the lines. They stay silent
/// then, and the sound that passes them by still must not leap.
#[test]
fn a_mix_goes_evenly_while_opposite_sides_cancel() {
    let at = 4_800;
    let sound = [1.0, -1.0].map(|side| vec![side; 9_600]);
    for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
        let rig = wet::<f64>(48_000, Layout::stereo())
            .with(delay::PING_PONG, true)
            .with(delay::MIX, Ratio(from));
        let heard = rig.run_with(&[&sound], |number, time, control| {
            if number == at / rig.step() {
                let sent = control.send_value(NODE, delay::MIX, time, Ratio(to));
                sent.expect("it fits");
            }
        });
        for (heard, side) in heard.sound.iter().zip([1.0, -1.0]) {
            let steps = heard[at - 1..].windows(2);
            let largest = steps.map(|pair| (pair[1] - pair[0]).abs());
            let largest = largest.fold(0.0, math::max);
            assert!(largest < 0.01, "{from} to {to}: {largest}");
            let last = heard[heard.len() - 1];
            assert!((last - side * (1.0 - to)).abs() < 1e-9, "{last}");
        }
    }
}

#[test]
fn no_change_between_bends_and_fades_ticks() {
    check_leaps(delay::TIME_CHANGE, Change::Bend, Change::Fade);
    // The curve has the sound of both places earlier.
    check_ticks(
        "a fade in a loop that saturates",
        |is_first, at, control| {
            let sent = if is_first {
                control.send_value(NODE, delay::FEEDBACK_DRIVE, at, Decibels(6.0))
            } else {
                control.send_value(NODE, delay::TIME.at(1), at, Seconds(0.13).into())
            };
            sent.expect("it fits");
        },
    );
    check_ticks("a fade during a bend", |is_first, at, control| {
        let (change, time) = if is_first {
            (Change::Bend, 0.3)
        } else {
            (Change::Fade, 0.1)
        };
        let sent = control.send_value(NODE, delay::TIME_CHANGE, at, change);
        sent.expect("it fits");
        let sent = control.send_value(NODE, delay::TIME.at(1), at, Seconds(time).into());
        sent.expect("it fits");
    });
}

#[test]
fn taps_begin_at_eighth_notes() {
    let rig = mono().set(delay::TAPS, 3).with(delay::FEEDBACK, Ratio(0.0));
    // At 120 quarter notes per minute, the tempo at the start.
    let heard = echoes(&run(&rig, click(48_000)));
    assert_eq!(heard, [(12_000, 1.0), (24_000, 1.0), (36_000, 1.0)]);
}

#[test]
fn the_longest_time_and_the_defaults_fit_each_other() {
    // Sixteen taps begin further apart than so short a line allows.
    let rig = Rig::<f64>::new::<Delay>(8_000, Layout::mono())
        .set(delay::LONGEST, Seconds(0.01))
        .set(delay::TAPS, 16)
        .with(delay::MIX, Ratio(1.0))
        .with(delay::FEEDBACK_DRIVE, Decibels(3.0))
        .with(delay::FEEDBACK, Ratio(0.5));
    let heard = run(&rig, click(400).iter().map(|one| 1e-3 * one).collect());
    // All of them after 10 ms, and the next repeat as soon as the curve is ready.
    let loud: Vec<_> = echoes(&heard)
        .into_iter()
        .filter(|(_, level)| *level > 5e-3)
        .collect();
    assert_eq!(loud[0].0, 80);
    assert_eq!(loud[1].0, 80 + 121);
}

/// Leaps from one end to the other, several at once and at any moment, in loops as short as can be.
#[test]
fn whatever_moves_it_stays_bounded_and_the_same_however_it_is_cut() {
    for (hz, layout, in_notes) in [
        (8_000, Layout::stereo(), true),
        (48_000, Layout::stereo(), false),
        (192_000, Layout::mono(), false),
    ] {
        let channels = layout.channels().len();
        let sounds: Vec<_> = noise::<f32>(channels * 64_000)
            .chunks(64_000)
            .map(<[f32]>::to_vec)
            .collect();
        let heard = [Way::Whole, Way::CutAndSkipped].map(|way| {
            let rig = wet::<f32>(hz, layout.clone())
                .set(delay::TAPS, 3)
                // At 8 kHz it is shorter than the shortest repeat of a loop that saturates.
                .set(delay::LONGEST, Seconds(0.01))
                .with(delay::PING_PONG, in_notes)
                .way(way);
            let mut random = 1_u32;
            let heard = rig.run_with(&[&sounds], |_, at, control| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let [what, tap, much, when] = random.to_be_bytes();
                if when > 40 {
                    return;
                }
                // The ends more often than what lies between them.
                let part = math::clamp(f64::from(much) / 128.0 - 0.5, 0.0, 1.0);
                let tap = u32::from(tap % 3);
                let between = |from: f64, to: f64| from * math::powf(to / from, part);
                let sent = match what % 13 {
                    0 => control.send_value(NODE, delay::ON.at(tap), at, part < 0.7),
                    1 | 2 => {
                        let time = if in_notes {
                            QuarterNotes(between(1.0 / 64.0, 0.1)).into()
                        } else {
                            Seconds(between(0.001, 0.01)).into()
                        };
                        control.send_value(NODE, delay::TIME.at(tap), at, time)
                    }
                    3 => control.send_value(NODE, delay::PAN.at(tap), at, Plain(2.0 * part - 1.0)),
                    4 => control.send_value(NODE, delay::FEEDBACK, at, Ratio(1.25 * part)),
                    5 => {
                        let cut = Hertz(between(20.0, 2_000.0));
                        control.send_value(NODE, delay::FEEDBACK_LOW_CUT, at, cut)
                    }
                    6 => {
                        let cut = Hertz(between(200.0, 40_000.0));
                        control.send_value(NODE, delay::FEEDBACK_HIGH_CUT, at, cut)
                    }
                    7 => control.send_value(NODE, delay::FEEDBACK_DRIVE, at, Decibels(24.0 * part)),
                    8 => {
                        let change = if part < 0.5 {
                            Change::Fade
                        } else {
                            Change::Bend
                        };
                        control.send_value(NODE, delay::TIME_CHANGE, at, change)
                    }
                    9 => {
                        let time = Seconds(between(0.001, 0.1));
                        control.send_value(NODE, delay::FADE_TIME, at, time)
                    }
                    10 => {
                        let time = Seconds(between(0.01, 0.1));
                        control.send_value(NODE, delay::BEND_TIME, at, time)
                    }
                    11 => control.send_value(NODE, delay::PING_PONG_WIDTH, at, Ratio(part)),
                    _ => control.send_value(NODE, delay::MIX, at, Ratio(part)),
                };
                sent.expect("it fits");
            });
            let loudest = heard.sound.iter().flatten().map(|one| one.abs());
            let loudest = loudest.fold(0.0, math::max);
            assert!((0.5..60.0).contains(&loudest), "{hz} Hz: {loudest}");
            heard.sound
        });
        assert!(heard[0] == heard[1], "{hz} Hz: cuts change the sound");
    }
}

/// The time goes to where it no longer is a whole number of samples, while the delay rests or hears
/// zeros that nobody announces.
#[test]
fn what_moves_in_silence_is_the_same_whether_it_rests_or_not() {
    let mut sound = noise::<f64>(6_000);
    sound[1_000..5_000].fill(0.0);
    let heard = [Way::Awake, Way::Whole].map(|way| {
        let rig = mono()
            // It rests once so much is silent.
            .set(delay::LONGEST, Seconds(0.02))
            .with(delay::TIME, Seconds(0.001))
            .way(way);
        run_with(&rig, sound.clone(), |step, at, control| {
            if (50..140).contains(&step) {
                let time = Seconds(0.001 + 2e-7 * number(step));
                control
                    .send_value(NODE, delay::TIME, at, time.into())
                    .expect("room");
            }
        })
    });
    assert!(heard[0] == heard[1], "something is left of the rest");
}

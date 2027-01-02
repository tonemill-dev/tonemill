//! The reverb: how its sound falls, how even it is, and what movement does to it.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::fmt::Debug;

use tonemill_core::node::Session;
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Hertz, QuarterNotes, Ratio, Seconds, Time};
use tonemill_core::{Channel, ControlStep, Direction, Layout, Sample, math};
use tonemill_nodes::reverb::{self, EchoLines, Reverb};
use tonemill_nodes::tools::{Band, Filter, FilterKind, MovingBand};

use crate::measure::{far_tones, pad, tick};
use crate::rig::{NODE, Rig, Way, chance};
use crate::support::{bin, db, noise, number, rate, sine, spectrum};

/// A room without pre-delay, in which all pitches last equally long and enter.
fn room(hz: u32, layout: Layout, size: f64, decay: f64) -> Rig<f64> {
    plain(Rig::new::<Reverb>(hz, layout), size, decay)
}

/// The same with another number of lines.
fn room_of(lines: EchoLines, hz: u32, layout: Layout, size: f64, decay: f64) -> Rig<f64> {
    room(hz, layout, size, decay).set(reverb::ECHO_LINES, lines)
}

/// What a render has, and all others. Fewer lines leave more to chance, so tests allow 16 a little
/// more.
const LINES: [EchoLines; 3] = [
    EchoLines::ThirtyTwo,
    EchoLines::Sixteen,
    EchoLines::SixtyFour,
];

fn plain(rig: Rig<f64>, size: f64, decay: f64) -> Rig<f64> {
    rig.with(reverb::SIZE, Ratio(size))
        .with(reverb::DECAY, Seconds(decay))
        .with(reverb::HIGH_DECAY_RATIO, Ratio(1.0))
        .with(reverb::HIGH_CUT, Hertz(40_000.0))
        .with(reverb::PRE_DELAY, Seconds(0.0))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small number above zero"
)]
fn samples(hz: u32, seconds: f64) -> usize {
    (f64::from(hz) * seconds).round() as usize
}

/// What follows a click in the first channel.
fn click(rig: &Rig<f64>, samples: usize) -> Vec<Vec<f64>> {
    click_in(rig, 0, samples)
}

fn click_in(rig: &Rig<f64>, channel: usize, samples: usize) -> Vec<Vec<f64>> {
    let mut sound = vec![vec![0.0; samples]; rig.inputs()[0]];
    sound[channel][0] = 1.0;
    rig.run(&[&sound]).sound
}

fn energy(sound: &[f64]) -> f64 {
    sound.iter().map(|sample| sample * sample).sum()
}

/// The mean level of a sound.
fn level(sound: &[f64]) -> f64 {
    db((energy(sound) / number(sound.len())).sqrt())
}

/// How alike two sounds are, from -1 to 1.
fn likeness(one: &[f64], other: &[f64]) -> f64 {
    let common = one.iter().zip(other).map(|(a, b)| a * b).sum::<f64>();
    common / (energy(one) * energy(other)).sqrt()
}

/// What lies between two frequencies, but for slopes of 24 dB for each octave.
fn band(sound: &[f64], hz: u32, low: f64, high: f64) -> Vec<f64> {
    let mut sound = sound.to_vec();
    for (kind, hertz) in [(FilterKind::LowCut, low), (FilterKind::HighCut, high)] {
        for _ in 0..2 {
            let band = Band {
                kind,
                hertz,
                q: FRAC_1_SQRT_2,
                gain: 0.0,
            };
            let band = MovingBand::new(band, rate(hz), ControlStep::for_rate(rate(hz)));
            Filter::new(1).process(band.line(), 0, [&mut sound[..]]);
        }
    }
    sound
}

/// The time in which a sound falls by 60 dB, from the way between -5 and -30 dB of what is still to
/// come.
fn decay(sound: &[f64], hz: u32) -> f64 {
    let mut left = energy(sound);
    let [high, low] = [-5.0, -30.0].map(|level| left * math::db_to_gain(2.0 * level));
    let mut places = [0, 0];
    for (place, sample) in sound.iter().enumerate() {
        left -= sample * sample;
        places[0] += usize::from(left > high);
        places[1] += usize::from(left > low);
        assert!(place < sound.len() - 1 || left < low, "it is too short");
    }
    number(places[1] - places[0]) / f64::from(hz) * 60.0 / 25.0
}

/// Makes up for a decay, so that what is left should be even.
fn flat(sound: &[f64], hz: u32, decay: f64) -> Vec<f64> {
    let rise = 60.0 / (decay * f64::from(hz));
    let sound = sound.iter().enumerate();
    sound
        .map(|(place, sample)| sample * math::db_to_gain(rise * number(place)))
        .collect()
}

fn check_neutral<S: Sample + Debug>(layout: Layout) {
    let rig = Rig::<S>::new::<Reverb>(44_100, layout).with(reverb::MIX, Ratio(0.0));
    let (step, channels) = (rig.step(), rig.inputs()[0]);
    let mut sound = noise::<S>(channels * 200 * step);
    sound[5] = -S::ZERO;
    let sound: Vec<_> = sound.chunks(200 * step).map(<[S]>::to_vec).collect();
    let heard = rig.run_with(&[&sound], |number, time, control| {
        let mix = match number {
            50 => 0.5,
            100 => 0.0,
            _ => return,
        };
        let sent = control.send_value(NODE, reverb::MIX, time, Ratio(mix));
        sent.expect("it fits");
    });
    let bits = |sound: &[S]| {
        sound
            .iter()
            .map(|one| (*one).into().to_bits())
            .collect::<Vec<_>>()
    };
    for (heard, sound) in heard.sound.iter().zip(&sound) {
        // It takes its time for each way.
        for same in [0..50 * step, 130 * step..200 * step] {
            assert_eq!(bits(&heard[same.clone()]), bits(&sound[same]));
        }
        assert_ne!(heard[90 * step], sound[90 * step]);
    }
}

#[test]
fn a_mix_of_only_the_original_passes_every_bit() {
    check_neutral::<f32>(Layout::surround_5_1());
    check_neutral::<f32>(Layout::mono());
    check_neutral::<f64>(Layout::stereo());
}

/// A mix that leaps goes there in a straight line, in 20 ms from one end to the other.
#[test]
fn a_mix_goes_evenly_to_another_one() {
    let sound = vec![noise::<f64>(9_600)];
    let rig = room(48_000, Layout::mono(), 0.5, 0.5);
    let alone = rig.run(&[&sound]).sound.remove(0);
    let (step, at) = (rig.step(), 4_800);
    for (from, to) in [(0.0, 1.0), (1.0, 0.0), (0.8, 0.2), (0.9, 1.0), (0.1, 0.0)] {
        let rig = room(48_000, Layout::mono(), 0.5, 0.5).with(reverb::MIX, Ratio(from));
        let heard = rig.run_with(&[&sound], |number, time, control| {
            if number == at / step {
                let sent = control.send_value(NODE, reverb::MIX, time, Ratio(to));
                sent.expect("it fits");
            }
        });
        for (place, heard) in heard.sound[0].iter().enumerate() {
            let way = number((place + 1).saturating_sub(at)) / 960.0;
            let mix = math::clamp(to, from - way, from + way);
            let wanted = sound[0][place] * (1.0 - mix) + alone[place] * mix;
            assert!((heard - wanted).abs() < 1e-12, "{from} to {to}, {place}");
        }
    }
}

/// The mids fall in the time that is asked for, and lows and highs in their parts of it.
fn check_decay(rig: Rig<f64>, hz: u32, time: f64, low: f64, high: f64) {
    check_decay_within(0.06, rig, hz, time, low, high);
}

fn check_decay_within(tolerance: f64, rig: Rig<f64>, hz: u32, time: f64, low: f64, high: f64) {
    let what = format!("{hz} Hz, {time} s, {low}, {high}");
    let rig = rig
        .with(reverb::LOW_DECAY_RATIO, Ratio(low))
        .with(reverb::HIGH_DECAY_RATIO, Ratio(high));
    let heard = click(&rig, samples(hz, 0.7 * time * math::max(low, 1.0) + 0.3));
    // Very short highs still reach a little into this band.
    let of_mids = if high < 0.2 { 0.1 } else { tolerance };
    let bands = [
        (50.0, 100.0, time * low, 0.15),
        (800.0, 1_600.0, time, of_mids),
        (13_000.0, 18_000.0, time * high, tolerance),
    ];
    for (from, to, wanted, tolerance) in bands {
        if to < 0.5 * f64::from(hz) {
            let of = |sound: &Vec<f64>| decay(&band(sound, hz, from, to), hz);
            let found = heard.iter().map(of).sum::<f64>() / number(heard.len());
            let miss = (found / wanted - 1.0).abs();
            assert!(miss < tolerance, "{what}, {from} Hz: {found}, not {wanted}");
        }
    }
}

#[test]
fn each_band_falls_in_its_time_at_every_size_and_rate() {
    for size in [0.0, 1.0] {
        for (hz, time, low, high) in [
            (8_000, 1.0, 1.0, 1.0),
            (44_100, 1.0, 2.0, 0.5),
            (44_100, 4.0, 0.5, 0.2),
            (48_000, 2.0, 0.5, 0.1),
            (48_000, 20.0, 0.25, 0.1),
            (192_000, 1.0, 1.5, 0.4),
        ] {
            for (lines, tolerance) in LINES.into_iter().zip([0.06, 0.07, 0.06]) {
                let rig = room_of(lines, hz, Layout::stereo(), size, time);
                check_decay_within(tolerance, rig, hz, time, low, high);
            }
        }
    }
}

/// So long a control step does not keep pairs of lines from turning evenly.
#[test]
fn a_long_control_step_changes_no_decay() {
    let rig = plain(in_long_steps(48_000, 4_096), 0.5, 4.0);
    check_decay(
        rig.with(reverb::MOVEMENT, Ratio(1.0)),
        48_000,
        4.0,
        1.0,
        1.0,
    );
}

fn in_long_steps(hz: u32, step: usize) -> Rig<f64> {
    let session = Session::new(rate(hz));
    let step = ControlStep::new(step).expect("a power of two");
    Rig::in_session::<Reverb>(session.with_step(step), Layout::stereo())
}

/// Many chunks fit into so long a step, and a part of it may end within one. The size leaps once, so
/// that lines fade and come to rest within a step.
#[test]
fn it_makes_no_difference_how_a_long_control_step_is_cut() {
    fn check(rig: Rig<f64>) {
        let sound = [noise::<f64>(65_536), noise(65_536)];
        let run = |rig: &Rig<f64>| {
            rig.run_with(&[&sound], |number, time, control| {
                if number == 3 {
                    let sent = control.send_value(NODE, reverb::SIZE, time, Ratio(0.0));
                    sent.expect("it fits");
                }
            })
            .sound
        };
        let rig = rig.way(Way::Whole);
        let whole = run(&rig);
        assert_eq!(whole, run(&rig.way(Way::CutAndSkipped)));
    }
    check(in_long_steps(48_000, 4_096));
    check(in_long_steps(48_000, 4_096).moved());
}

/// In a longer step more samples are computed at once, but lines turn and fade at the same pace. Only
/// the pre-delay leaps, as a step sets the pace of the others.
#[test]
fn a_room_is_the_same_in_short_and_long_control_steps() {
    const LEAP: usize = 16_384;
    let sound = [noise::<f64>(65_536), noise(65_536)];
    let heard = |step: usize| {
        let rig = in_long_steps(48_000, step).with(reverb::MOVEMENT, Ratio(1.0));
        rig.run_with(&[&sound], |number, time, control| {
            if number * step == LEAP {
                let sent = control.send_value(NODE, reverb::PRE_DELAY, time, Seconds(0.05).into());
                sent.expect("it fits");
            }
        })
        .sound
    };
    let short = heard(32);
    for step in [64, 128, 4_096] {
        assert_eq!(short, heard(step), "steps of {step}");
    }
}

/// Lows last for four minutes here.
#[test]
fn the_longest_decay_is_true_too() {
    let rig = room(8_000, Layout::stereo(), 0.5, 60.0);
    check_decay(rig, 8_000, 60.0, 4.0, 1.0);
}

/// Very short highs take as little from the mids in a large room as in a small one.
#[test]
fn a_size_changes_nothing_around_the_crossover() {
    let of = |size: f64, hertz: f64| {
        let rig =
            room(48_000, Layout::stereo(), size, 2.0).with(reverb::HIGH_DECAY_RATIO, Ratio(0.1));
        let heard = click(&rig, 96_000);
        let of = |sound: &Vec<f64>| decay(&band(sound, 48_000, 0.9 * hertz, 1.1 * hertz), 48_000);
        heard.iter().map(of).sum::<f64>() / number(heard.len())
    };
    for (hertz, most) in [(1_000.0, 1.08), (2_000.0, 1.12), (8_000.0, 1.25)] {
        let [small, large] = [0.0, 1.0].map(|size| of(size, hertz));
        let change = math::max(small / large, large / small);
        assert!(change < most, "{hertz} Hz: {small} and {large} s");
    }
}

/// The shortest decay is over before the longest lines have given anything.
#[test]
fn the_shortest_decay_is_true_too() {
    for size in [0.0, 1.0] {
        let heard = click(&room(48_000, Layout::stereo(), size, 0.1), 24_000);
        let found = decay(&band(&heard[0], 48_000, 800.0, 10_000.0), 48_000);
        assert!((0.09..0.11).contains(&found), "{size}: {found}");
    }
}

#[test]
fn crossovers_say_where_lows_and_highs_begin() {
    let of = |low: f64, high: f64, hertz: f64| {
        let rig = room(48_000, Layout::stereo(), 0.5, 1.0)
            .with(reverb::LOW_DECAY_RATIO, Ratio(0.25))
            .with(reverb::HIGH_DECAY_RATIO, Ratio(0.25))
            .with(reverb::LOW_CROSSOVER, Hertz(low))
            .with(reverb::HIGH_CROSSOVER, Hertz(high));
        let heard = click(&rig, 48_000);
        decay(&band(&heard[0], 48_000, 0.8 * hertz, 1.25 * hertz), 48_000)
    };
    // Two octaves away from each of them.
    assert!(of(50.0, 16_000.0, 200.0) > 0.85);
    assert!(of(1_000.0, 16_000.0, 200.0) < 0.3);
    assert!(of(50.0, 16_000.0, 4_000.0) > 0.85);
    assert!(of(50.0, 1_000.0, 4_000.0) < 0.3);
    // Half of the decibels at the crossover itself, which is 0.4 s, and a little more in a band.
    for at_crossover in [of(500.0, 16_000.0, 500.0), of(50.0, 4_000.0, 4_000.0)] {
        assert!((0.4..0.72).contains(&at_crossover), "{at_crossover}");
    }
}

/// Lets a part of a sound begin and end softly, so that its spectrum shows no edges.
fn windowed(sound: &[f64]) -> Vec<f64> {
    let turn = TAU / number(sound.len());
    let sound = sound.iter().enumerate();
    sound
        .map(|(place, sample)| sample * (1.0 - math::cos(turn * number(place))))
        .collect()
}

/// The share of samples beyond the mean level, against that of noise: near 0 for a few echoes, and
/// 1 for so many that nobody hears a single one.
fn density(sound: &[f64]) -> f64 {
    let mean = energy(sound) / number(sound.len());
    let beyond = sound.iter().filter(|sample| *sample * *sample > mean);
    number(beyond.count()) / number(sound.len()) / 0.317_3
}

/// From soon after the click on, it is noise: no single echoes, no gaps and no swelling.
fn check_echoes(lines: EchoLines, hz: u32, size: f64, start: f64) {
    let rig = room_of(lines, hz, Layout::stereo(), size, 1.0);
    for channel in &click(&rig, samples(hz, 0.6)) {
        let mut channel = flat(channel, hz, 1.0);
        if hz > 48_000 {
            // Nobody hears whether echoes leave gaps that are shorter than a cycle of 20 kHz.
            channel = band(&channel, hz, 20.0, 20_000.0);
        }
        let sound = &channel[samples(hz, start)..];
        for part in sound.chunks_exact(samples(hz, 0.05)) {
            let (density, level) = (density(part), level(part) - level(sound));
            let what = format!("{lines:?}, {size} at {hz} Hz: {density}, {level} dB");
            assert!((0.8..1.2).contains(&density), "{what}");
            assert!(level.abs() < 2.0, "{what}");
        }
    }
}

#[test]
fn echoes_soon_are_as_dense_and_even_as_noise() {
    for lines in LINES {
        for hz in [8_000, 48_000, 192_000] {
            for (size, start) in [(0.0, 0.01), (0.5, 0.02), (1.0, 0.05)] {
                check_echoes(lines, hz, size, start);
            }
        }
    }
}

/// How far the strongest pitch of a sound stands out in its sixth of an octave, at most, and how
/// unevenly power is spread: 1 for noise.
fn unevenness(sound: &[f64], hz: u32) -> (f64, f64) {
    let spectrum = spectrum(&windowed(sound));
    let (mut highest, mut spread, mut from) = (0.0, 0.0, 200.0);
    let parts = 30;
    for _ in 0..parts {
        let to = from * math::exp2(1.0 / 6.0);
        let [first, last] = [from, to].map(|hertz| {
            samples(
                hz,
                hertz / f64::from(hz) * number(sound.len()) / f64::from(hz),
            )
        });
        let powers = spectrum[first..last].iter().map(|level| level * level);
        let mean = powers.clone().sum::<f64>() / number(last - first);
        highest = math::max(powers.clone().fold(0.0, math::max) / mean, highest);
        let squares = powers.map(|power| (power / mean - 1.0) * (power / mean - 1.0));
        spread += squares.sum::<f64>() / number(last - first) / number(parts);
        from = to;
    }
    (highest, spread)
}

#[test]
fn no_pitch_rings_on_above_the_others() {
    let bounds = [
        [(0.0, 24.0, 1.7), (0.5, 24.0, 1.4), (1.0, 16.0, 1.3)],
        [(0.0, 36.0, 1.9), (0.5, 24.0, 1.6), (1.0, 18.0, 1.4)],
        [(0.0, 18.0, 1.35), (0.5, 16.0, 1.3), (1.0, 16.0, 1.3)],
    ];
    for (lines, bounds) in LINES.into_iter().zip(bounds) {
        for (size, highest, spread) in bounds {
            for movement in [0.0, 0.35, 1.0] {
                let rig = room_of(lines, 48_000, Layout::stereo(), size, 3.0);
                let heard = click(&rig.with(reverb::MOVEMENT, Ratio(movement)), 96_000);
                for channel in &heard {
                    let tail = &flat(channel, 48_000, 3.0)[96_000 - 32_768..];
                    let found = unevenness(tail, 48_000);
                    let what = format!("{lines:?}, size {size}, movement {movement}: {found:?}");
                    assert!(found.0 < highest && found.1 < spread, "{what}");
                }
            }
        }
    }
}

/// Without this, a click is followed by a pitch: that of a line which hears itself.
#[test]
fn no_echo_comes_back_as_a_pitch() {
    for (lines, most) in LINES.into_iter().zip([0.1, 0.12, 0.05]) {
        let rig = room_of(lines, 48_000, Layout::stereo(), 0.0, 1.0);
        let heard = click(&rig.with(reverb::MOVEMENT, Ratio(0.0)), 48_000);
        let tail = flat(&heard[0], 48_000, 1.0);
        let highest = (100..3_600).map(|lag| {
            let part = 40_000;
            likeness(&tail[4_800..part], &tail[4_800 + lag..part + lag]).abs()
        });
        let highest = highest.fold(0.0, math::max);
        assert!(highest < most, "{lines:?}: {highest}");
    }
}

/// What is set by ear in a draft has to hold in the render: how loud the room is, and how long lows,
/// mids and highs last in it.
#[test]
fn a_room_is_as_loud_and_as_long_with_any_number_of_lines() {
    let hz = 48_000;
    for (size, time, low, high) in [
        (0.15, 0.6, 0.8, 0.6),
        (0.4, 1.5, 1.0, 0.5),
        (0.8, 3.2, 1.3, 0.4),
    ] {
        let [render, others @ ..] = LINES.map(|lines| {
            let rig = room_of(lines, hz, Layout::stereo(), size, time)
                .with(reverb::LOW_DECAY_RATIO, Ratio(low))
                .with(reverb::HIGH_DECAY_RATIO, Ratio(high));
            // It has the same power everywhere, so what follows it tells how loud all sounds are.
            click(&rig, samples(hz, time * math::max(low, 1.0) + 0.3))
        });
        for (other, lines) in others.iter().zip(&LINES[1..]) {
            let levels = [&render, other].map(|heard| level(&heard.concat()));
            let what = format!("{lines:?}, size {size}: {levels:?} dB");
            assert!((levels[0] - levels[1]).abs() < 0.5, "{what}");
            for (from, to) in [(50.0, 200.0), (500.0, 2_000.0), (6_000.0, 16_000.0)] {
                let of = |heard: &[Vec<f64>]| {
                    let bands = heard.iter().map(|sound| band(sound, hz, from, to));
                    let bands: Vec<_> = bands.collect();
                    let times = bands.iter().map(|sound| decay(sound, hz));
                    (level(&bands.concat()), times.sum::<f64>() / 2.0)
                };
                let [(wanted, long), (found, time)] = [of(&render), of(other)];
                let what =
                    format!("{what}, {from} Hz: {found}, not {wanted} dB; {time}, not {long} s");
                // A small room rings at few pitches in the lows, and each has a level of its own.
                assert!((found - wanted).abs() < 2.0, "{what}");
                assert!((time / long - 1.0).abs() < 0.1, "{what}");
            }
        }
    }
}

/// A draft can have the room of the render, and a render that of the draft.
#[test]
fn the_quality_decides_how_many_lines_there_are_unless_the_setting_does() {
    let heard = |profile: Profile, lines: EchoLines| {
        let session = Session::new(rate(48_000)).with_profile(profile);
        let rig = Rig::<f64>::in_session::<Reverb>(session, Layout::stereo());
        let sound = [noise(4_800), noise(4_800)];
        rig.set(reverb::ECHO_LINES, lines).run(&[&sound]).sound
    };
    let render = |lines| heard(Profile::render(), lines);
    let draft = |lines| heard(Profile::draft(), lines);
    let of_render = render(EchoLines::ByQuality);
    let of_draft = draft(EchoLines::ByQuality);
    assert_eq!(of_render, render(EchoLines::ThirtyTwo));
    assert_eq!(of_draft, draft(EchoLines::Sixteen));
    assert_ne!(of_render, of_draft);
    for lines in LINES {
        assert_eq!(render(lines), draft(lines), "{lines:?}");
    }
}

/// A room that stands still answers a second click as the first one. With movement, the pitches that
/// it favours are other ones by then, and the more so the more movement there is.
#[test]
fn movement_changes_the_room_all_the_time() {
    let gap = 24_000;
    let [none, some, most] = [0.0, 0.35, 1.0].map(|movement| {
        let rig = room(48_000, Layout::mono(), 0.5, 0.3).with(reverb::MOVEMENT, Ratio(movement));
        let mut sound = vec![0.0; 2 * gap];
        sound[0] = 1.0;
        sound[gap] = 1.0;
        let heard = rig.run(&[&[sound]]).sound.remove(0);
        likeness(&heard[..gap / 2], &heard[gap..gap + gap / 2])
    });
    assert!(none > 0.999, "{none}");
    assert!(some < 0.9 && most < some - 0.2, "{some}, {most}");
}

/// Movement turns one line into another, and the lengths stay. So the pitch of what sounds stays.
#[test]
fn movement_bends_no_pitch() {
    let hz = 48_000;
    // As a piano: it begins at once, falls, and is damped after a second.
    let tone = |hertz: f64| {
        let sample = |place| {
            let time = number(place) / f64::from(hz);
            let end = math::min(1.0 - 20.0 * (time - 1.0), 1.0);
            let falling = math::max(end, 0.0) * math::exp(-time) * math::min(200.0 * time, 1.0);
            0.5 * falling * math::sin(TAU * hertz * time)
        };
        (0..2 * 48_000).map(sample).collect::<Vec<_>>()
    };
    for (hertz, movement, most) in [(440.0, 0.35, 8.0), (440.0, 1.0, 16.0), (1_760.0, 1.0, 4.0)] {
        let rig = room(hz, Layout::mono(), 0.5, 3.0).with(reverb::MOVEMENT, Ratio(movement));
        let heard = rig.run(&[&[tone(hertz)]]).sound.remove(0);
        let (mean, around) = pitch(&heard[52_800..], hz, hertz, 0.01);
        let what = format!("{hertz} Hz, movement {movement}: {mean}, {around} cents");
        assert!(mean.abs() < 0.5 * most && around < most, "{what}");
    }
}

/// How far the pitch of a sound is from that of a tone, in cents: in the mean, and how far it goes
/// around it. It is measured from one part to the next, and each has whole cycles of the tone.
fn pitch(sound: &[f64], hz: u32, hertz: f64, part: f64) -> (f64, f64) {
    let length = samples(hz, part);
    let turn = |place: usize| TAU * hertz * number(place) / f64::from(hz);
    // Its phase against a tone that stands still.
    let phases = sound.chunks_exact(length).enumerate().map(|(part, sound)| {
        let sum = |wave: fn(f64) -> f64| {
            let sound = sound.iter().zip(length * part..);
            sound
                .map(|(sample, place)| sample * wave(turn(place)))
                .sum::<f64>()
        };
        (sum(math::cos), sum(math::sin))
    });
    let phases: Vec<_> = phases.collect();
    let (mut power, mut sum, mut squares) = (0.0, 0.0, 0.0);
    for pair in phases.windows(2) {
        let ((a, b), (c, d)) = (pair[0], pair[1]);
        let size = a * a + b * b;
        // For so small an angle the sine is the angle.
        let angle = (a * d - b * c) / (size * (c * c + d * d)).sqrt();
        let cents = 100.0 * math::ratio_to_semitones(1.0 - angle / (TAU * part * hertz));
        power += size;
        sum += size * cents;
        squares += size * cents * cents;
    }
    (sum / power, (squares / power).sqrt())
}

/// Each round turns the sound a little further, so a held note could become a band of noise in time.
/// A bass note shows it first. It is livelier with more movement, and about as lively in every room.
#[test]
fn a_note_stays_a_note_until_the_end_of_a_long_decay() {
    let (hz, part) = (8_000, 32_768);
    let note = |place| {
        let time = number(place) / f64::from(hz);
        let level = math::clamp(math::min(10.0 * time, 10.0 * (2.0 - time)), 0.0, 1.0);
        level * math::sin(TAU * 55.0 * time)
    };
    let end = samples(hz, 22.0);
    let sound: Vec<_> = (0..end).map(note).collect();
    for size in [0.0, 0.5, 1.0] {
        for (movement, widths) in [(0.35, 0.6..2.0), (1.0, 2.0..3.5)] {
            let rig = room(hz, Layout::stereo(), size, 60.0);
            let rig = rig.with(reverb::MOVEMENT, Ratio(movement));
            let heard = rig.run(&[&[sound.clone(), sound.clone()]]).sound;
            // How far its frequencies lie from their middle, 10 to 20 s after the note.
            let parts = [end - 2 * part, end - part].map(|from| from..from + part);
            let parts = heard
                .iter()
                .flat_map(|one| parts.clone().map(|part| &one[part]));
            let found = parts.map(|sound| {
                let bins = number(part) / f64::from(hz);
                let spectrum = spectrum(&windowed(sound));
                let near = bin(35.0 / f64::from(hz), part)..bin(75.0 / f64::from(hz), part);
                let powers = near.map(|bin| (number(bin) / bins, spectrum[bin] * spectrum[bin]));
                let powers: Vec<_> = powers.collect();
                let all = powers.iter().map(|(_, power)| power).sum::<f64>();
                let middle = powers.iter().map(|(at, power)| at * power).sum::<f64>() / all;
                let away = powers
                    .iter()
                    .map(|(at, power)| (at - middle) * (at - middle) * power);
                away.sum::<f64>() / all
            });
            let width = (found.sum::<f64>() / 4.0).sqrt();
            let what = format!("size {size}, movement {movement}: {width} Hz");
            assert!(widths.contains(&width), "{what}");
        }
    }
}

/// The room gives back the power that goes in, so that no parameter for its size or its decay is a
/// parameter for its level.
#[test]
fn every_room_is_equally_loud() {
    for (size, time, most) in [
        // Few echoes make up all of so short a sound, so chance has a say.
        (0.0, 0.1, 1.5),
        (1.0, 0.1, 1.5),
        (1.0, 0.5, 0.5),
        (0.5, 2.0, 0.2),
        (0.0, 10.0, 0.2),
        (1.0, 10.0, 0.2),
    ] {
        for (lines, more) in LINES.into_iter().zip([1.0, 1.5, 1.0]) {
            for layout in [Layout::mono(), Layout::stereo(), Layout::surround_5_1()] {
                let rig = room_of(lines, 48_000, layout, size, time);
                let heard = click(&rig, samples(48_000, time + 0.3));
                // One for low effects has no part in it.
                let heard: Vec<_> = heard.into_iter().filter(|one| energy(one) > 0.0).collect();
                let count = heard.len();
                for channel in &heard {
                    let level = db((energy(channel) * number(count)).sqrt());
                    let what = format!("{lines:?}, {size}, {time} s, {count}: {level} dB");
                    assert!(level.abs() < more * most, "{what}");
                }
            }
        }
    }
}

/// A layout with stereo and any number of channels behind.
fn around(count: usize) -> Layout {
    let place = |azimuth| Direction::new(azimuth, 0.0);
    let pair = [30.0, -30.0].map(|azimuth| Channel::front(place(azimuth)));
    let others = (2..count).map(|index| Channel::at(index.to_string(), place(180.0)));
    Layout::new(pair.into_iter().chain(others).collect::<Vec<_>>()).expect("different names")
}

/// No channel is louder than others, and none is like another, however many there are.
#[test]
fn every_channel_gets_a_mixture_of_its_own() {
    let bounds = [(31, 0.25, 1.0), (15, 0.4, 2.0), (63, 0.25, 1.0)];
    for (lines, (mixtures, alike, loud)) in LINES.into_iter().zip(bounds) {
        for count in [2, 6, 7, 8, 12, 15, 16, 24, 64] {
            let rig = room_of(lines, 48_000, around(count), 0.5, 1.0);
            let heard = click(&rig, 48_000);
            // With more channels than mixtures, two of them can have a half in common.
            let most = if count > mixtures { 0.8 } else { alike };
            for (index, channel) in heard.iter().enumerate() {
                let what = format!("{lines:?}, {index} of {count}");
                let level = db((energy(channel) * number(count)).sqrt());
                assert!(level.abs() < loud, "{what}: {level} dB");
                for (other, sound) in heard[..index].iter().enumerate() {
                    let likeness = likeness(channel, sound);
                    assert!(likeness.abs() < most, "{what}, {other}: {likeness}");
                }
            }
        }
    }
}

/// Wherever a sound comes from, the room gives back all of its power.
#[test]
fn every_channel_goes_into_the_room() {
    for lines in LINES {
        for count in [5, 64] {
            let rig = room_of(lines, 48_000, around(count), 0.5, 1.0);
            for channel in [0, 1, 2, 3, 4, 15, 16, 31, 32, 40, 63] {
                if channel < count {
                    let heard = click_in(&rig, channel, 48_000);
                    let level = db(heard.iter().map(|one| energy(one)).sum::<f64>().sqrt());
                    let what = format!("{lines:?}, {channel} of {count}: {level} dB");
                    assert!(level.abs() < 0.5, "{what}");
                }
            }
        }
    }
}

/// Players make this channel 10 dB louder, and a room in it would only boom.
#[test]
fn low_effects_stay_out_of_the_room() {
    const LOW_EFFECTS: usize = 3;
    let rig = room(48_000, Layout::surround_5_1(), 0.5, 0.5);
    let heard = click_in(&rig, LOW_EFFECTS, 9_600);
    assert!(heard.iter().flatten().all(|one| *one == 0.0));

    let sound: Vec<_> = noise::<f64>(6 * 9_600)
        .chunks(9_600)
        .map(<[_]>::to_vec)
        .collect();
    let heard = rig.with(reverb::MIX, Ratio(0.25)).run(&[&sound]).sound;
    for (heard, sound) in heard[LOW_EFFECTS].iter().zip(&sound[LOW_EFFECTS]) {
        assert_eq!(*heard, 0.75 * sound);
    }
}

/// The room is silent then, and the sound that passes it by still must not leap.
#[test]
fn a_mix_goes_evenly_while_only_low_effects_sound() {
    const LOW_EFFECTS: usize = 3;
    let at = 4_800;
    let mut sound = vec![vec![0.0; 9_600]; 6];
    sound[LOW_EFFECTS].fill(1.0);
    for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
        let rig = room(48_000, Layout::surround_5_1(), 0.5, 0.5).with(reverb::MIX, Ratio(from));
        let heard = rig.run_with(&[&sound], |number, time, control| {
            if number == at / rig.step() {
                let sent = control.send_value(NODE, reverb::MIX, time, Ratio(to));
                sent.expect("it fits");
            }
        });
        for (place, heard) in heard.sound[LOW_EFFECTS].iter().enumerate() {
            let way = number((place + 1).saturating_sub(at)) / 960.0;
            let wanted = 1.0 - math::clamp(to, from - way, from + way);
            assert!((heard - wanted).abs() < 1e-12, "{from} to {to}, {place}");
        }
    }
}

/// Neither the same sound on both sides nor its opposite loses anything, in the room or in mono.
#[test]
fn nothing_cancels() {
    let sound = noise::<f64>(96_000);
    for side in [1.0, -1.0] {
        for width in [0.0, 0.5, 1.0] {
            let other: Vec<_> = sound.iter().map(|sample| side * sample).collect();
            let rig = room(48_000, Layout::stereo(), 0.5, 1.0).with(reverb::WIDTH, Ratio(width));
            let heard = rig.run(&[&[sound.clone(), other]]).sound;
            let mono = heard[0].iter().zip(&heard[1]).map(|(a, b)| 0.5 * (a + b));
            let mono: Vec<_> = mono.collect();
            let levels = [&sound, &heard[0], &heard[1], &mono].map(|sound| level(&sound[48_000..]));
            // The mean of two sounds that have nothing in common is 3 dB quieter than each.
            let of_mono = 10.0 * math::log10(1.0 - 0.5 * width * width);
            for (level, wanted) in levels[1..].iter().zip([0.0, 0.0, of_mono]) {
                let miss = level - levels[0] - wanted;
                assert!(miss.abs() < 0.7, "{side}, width {width}: {levels:?}");
            }
        }
    }
}

#[test]
fn width_goes_from_the_same_to_nothing_in_common() {
    for (width, wanted) in [(0.0, 1.0), (0.5, 0.75), (1.0, 0.0)] {
        let rig = room(48_000, Layout::stereo(), 0.5, 1.0).with(reverb::WIDTH, Ratio(width));
        let heard = click(&rig, 48_000);
        let found = likeness(&heard[0], &heard[1]);
        assert!((found - wanted).abs() < 0.06, "{width}: {found}");
        assert_eq!(heard[0] == heard[1], width == 0.0);
    }
}

/// The room is the same at every rate, and not only its decay: below 1 kHz, where parts of a sample
/// make no difference, the first echoes are the same sound.
#[test]
fn every_rate_has_the_same_room() {
    let of = |hz: u32| {
        let rig = room(hz, Layout::stereo(), 0.5, 1.0);
        let heard = click(&rig, samples(hz, 0.15));
        let heard = band(&heard[0], hz, 100.0, 1_000.0);
        let every = usize::try_from(hz / 48_000).expect("a small number");
        heard
            .into_iter()
            .step_by(every)
            .map(|one| one * number(every))
            .collect::<Vec<_>>()
    };
    let [one, other] = [48_000, 192_000].map(of);
    let likeness = likeness(&one, &other);
    assert!(likeness > 0.95, "{likeness}");
}

#[test]
fn a_pre_delay_makes_the_room_answer_later() {
    for hz in [44_100, 96_000] {
        let of = |time: Time| {
            let rig = room(hz, Layout::stereo(), 0.5, 0.5).with(reverb::MOVEMENT, Ratio(0.0));
            let rig = rig.with(reverb::PRE_DELAY, time);
            click(&rig, samples(hz, 0.7)).remove(0)
        };
        let at_once = of(Seconds(0.0).into());
        // At 120 per minute.
        let same = of(QuarterNotes(1.0).into()) == of(Seconds(0.5).into());
        assert!(same, "a quarter note is not half a second");
        for (seconds, late) in [(0.01, hz / 100), (0.5, hz / 2)] {
            let late = usize::try_from(late).expect("a small number");
            let later = of(Seconds(seconds).into());
            let end = later.len() - late;
            assert!(later[..late].iter().all(|sample| *sample == 0.0));
            let miss = later[late..]
                .iter()
                .zip(&at_once[..end])
                .map(|(a, b)| (a - b).abs());
            let miss = miss.fold(0.0, math::max);
            assert!(miss < 1e-12, "{hz} Hz, {seconds} s: {miss}");
        }
    }
}

/// A bigger room takes longer for each echo, and so for the first ones.
#[test]
fn a_bigger_room_answers_later() {
    // 16 lines answer a tenth later, and 64 a fifth sooner.
    for (lines, later) in LINES.into_iter().zip([1.0, 1.1, 0.82]) {
        for (size, milliseconds) in [(0.0, 5.5), (0.5, 9.0), (1.0, 14.0)] {
            let milliseconds = later * milliseconds;
            let heard = click(&room_of(lines, 48_000, Layout::stereo(), size, 1.0), 4_800);
            let highest = heard[0].iter().map(|one| one.abs()).fold(0.0, math::max);
            let first = heard[0].iter().position(|one| one.abs() > 0.05 * highest);
            let found = number(first.expect("an echo")) / 48.0;
            let what = format!("{lines:?}, {size}: {found}, not {milliseconds} ms");
            assert!((found - milliseconds).abs() < 0.7, "{what}");
        }
    }
}

/// What the cuts take away does not come out of the room at all.
#[test]
fn cuts_keep_sound_out_of_the_room() {
    let of = |low, high| {
        let rig = room(48_000, Layout::mono(), 0.5, 0.3).with(reverb::MOVEMENT, Ratio(0.0));
        let rig = rig
            .with(reverb::LOW_CUT, Hertz(low))
            .with(reverb::HIGH_CUT, Hertz(high));
        spectrum(&click(&rig, 32_768)[0])
    };
    let open = of(20.0, 40_000.0);
    let cut = of(400.0, 4_000.0);
    for (hertz, wanted) in [
        (100.0, -24.1),
        (400.0, -3.0),
        (1_500.0, 0.0),
        (4_000.0, -3.0),
        (16_000.0, -24.1),
    ] {
        let bin = bin(hertz / 48_000.0, 32_768);
        let found = db(cut[bin] / open[bin]);
        assert!((found - wanted).abs() < 0.5, "{hertz} Hz: {found} dB");
    }
}

/// Off, a cut takes nothing away, not even far beyond where it would begin. A control with a
/// logarithmic scale may miss its end a little.
#[test]
fn cuts_are_off_at_their_open_ends() {
    let (hz, samples) = (192_000, 65_536);
    let of = |low, high| {
        let rig = room(hz, Layout::mono(), 0.5, 0.05).with(reverb::MOVEMENT, Ratio(0.0));
        let rig = rig
            .with(reverb::DECAY, Seconds(0.1))
            .with(reverb::LOW_CUT, Hertz(low))
            .with(reverb::HIGH_CUT, Hertz(high));
        click(&rig, samples).remove(0)
    };
    let open = of(20.0, 40_000.0);
    assert_eq!(open, of(20.001, 39_999.0));
    // An octave beyond, those that are hardly on take 12 dB away.
    let [open, cut] = [open, of(20.5, 39_000.0)].map(|sound| spectrum(&sound));
    for hertz in [10.0, 78_000.0] {
        let bin = bin(hertz / f64::from(hz), samples);
        let found = db(cut[bin] / open[bin]);
        assert!(found < -10.0, "{hertz} Hz: {found} dB");
    }
}

/// A cut that was off for a while begins anew, and not with what it heard before.
#[test]
fn a_cut_that_comes_back_has_forgotten_the_past() {
    let rig = room(48_000, Layout::mono(), 0.0, 0.1).with(reverb::LOW_CUT, Hertz(100.0));
    let (off, quiet, on) = (4_800, 9_600, 57_600);
    // Something has to sound all the time, or the room would rest and begin anew by itself.
    let level = |place| if place < quiet { 1.0 } else { 1e-9 };
    let sound = (0..67_200).map(|place| level(place) * sine(60, 48_000, place));
    let heard = rig.run_with(&[&[sound.collect()]], |step, time, control| {
        for (place, hertz) in [(off, 20.0), (on, 100.0)] {
            if step == place / rig.step() {
                let sent = control.send_value(NODE, reverb::LOW_CUT, time, Hertz(hertz));
                sent.expect("it fits");
            }
        }
    });
    let loudest = heard.sound[0][on..].iter().map(|one| one.abs());
    let loudest = loudest.fold(0.0, math::max);
    assert!(loudest > 1e-11 && loudest < 1e-8, "{loudest}");
}

/// The loudest tick in a [`pad`] when one value changes, in decibels.
fn tick_of<T: ParameterType + Copy>(rig: &Rig<f64>, key: Key<T>, value: T) -> f64 {
    let hz = 48_000;
    let sound = pad(hz, 72_000);
    let at = 48_000 / rig.step();
    let heard = rig.run_with(&[&[sound.clone(), sound]], |number, time, control| {
        if number == at {
            let sent = control.send_value(NODE, key, time, value);
            sent.expect("it fits");
        }
    });
    let ticks = heard.sound.iter().map(|sound| tick(sound, hz, 46_000));
    ticks.fold(f64::NEG_INFINITY, math::max)
}

#[test]
fn nothing_ticks_when_a_parameter_leaps() {
    fn check<T: ParameterType + Copy + Debug>(key: Key<T>, low: T, high: T, most: f64) {
        for (from, to) in [(low, high), (high, low)] {
            // The pad is loudest in a short decay, which leaves nothing of its own beginning.
            let rig = room(48_000, Layout::stereo(), 0.5, 0.5)
                .with(reverb::LOW_DECAY_RATIO, Ratio(0.5))
                .with(reverb::HIGH_DECAY_RATIO, Ratio(0.5))
                .with(key, from);
            let level = tick_of(&rig, key, to);
            assert!(
                level < most,
                "{} from {from:?} to {to:?}: {level} dB",
                key.name()
            );
        }
    }
    check(reverb::SIZE, Ratio(0.0), Ratio(1.0), -70.0);
    check(reverb::DECAY, Seconds(0.1), Seconds(1.0), -75.0);
    check(reverb::LOW_DECAY_RATIO, Ratio(0.2), Ratio(2.0), -80.0);
    check(reverb::HIGH_DECAY_RATIO, Ratio(0.1), Ratio(1.0), -95.0);
    check(reverb::LOW_CROSSOVER, Hertz(50.0), Hertz(1_000.0), -110.0);
    check(
        reverb::HIGH_CROSSOVER,
        Hertz(1_000.0),
        Hertz(16_000.0),
        -110.0,
    );
    check(
        reverb::PRE_DELAY,
        Seconds(0.0).into(),
        Seconds(0.3).into(),
        -90.0,
    );
    check(reverb::LOW_CUT, Hertz(20.0), Hertz(1_000.0), -90.0);
    check(reverb::HIGH_CUT, Hertz(1_000.0), Hertz(40_000.0), -90.0);
    check(reverb::MOVEMENT, Ratio(0.0), Ratio(1.0), -90.0);
    check(reverb::WIDTH, Ratio(0.0), Ratio(1.0), -68.0);
    check(reverb::MIX, Ratio(0.0), Ratio(1.0), -68.0);
}

/// The level of noise in the room, in parts of 50 ms, while the size moves. The noise ends after
/// two seconds.
fn levels(rig: &Rig<f64>, size: impl Fn(f64) -> Option<f64>) -> Vec<f64> {
    let mut sound = noise::<f64>(4 * 48_000);
    sound[2 * 48_000..].fill(0.0);
    let heard = rig.run_with(&[&[sound]], |step, time, control| {
        if let Some(size) = size(number(step * rig.step()) / 48_000.0) {
            let sent = control.send_value(NODE, reverb::SIZE, time, Ratio(size));
            sent.expect("it fits");
        }
    });
    heard.sound[0].chunks(2_400).map(level).collect()
}

/// A line that goes to another place could play loud sound again and again, and get louder.
#[test]
fn a_size_that_swings_makes_nothing_louder() {
    for time in [2.0, 60.0] {
        let rig = room(48_000, Layout::mono(), 0.5, time);
        let still = levels(&rig, |_| None);
        for hertz in [0.3, 2.0, 7.0] {
            let swing = |time| Some(0.5 + 0.5 * math::sin(TAU * hertz * time));
            let swinging = levels(&rig, swing);
            for (part, (swinging, still)) in swinging.iter().zip(&still).enumerate().skip(4) {
                let more = swinging - still;
                assert!(more < 3.0, "{time} s, {hertz} Hz, {part}: {more} dB");
            }
        }
    }
}

/// While the size swings, a low sound gets no more noise than in a room that stands still.
#[test]
fn a_size_that_swings_adds_no_noise() {
    let sound = [vec![pad(48_000, 3 * 48_000)]];
    let rig = room(48_000, Layout::mono(), 0.5, 2.0);
    // The highest tone of the pad has 331 Hz, which is far enough below.
    let noise = |swing: f64| {
        let heard = rig.run_with(&[&sound[0]], |step, time, control| {
            let size = 0.5 + swing * math::sin(TAU * number(step) / 1_500.0);
            let sent = control.send_value(NODE, reverb::SIZE, time, Ratio(size));
            sent.expect("it fits");
        });
        let highs = band(&heard.sound[0], 48_000, 3_000.0, 20_000.0);
        level(&highs[48_000..]) - level(&heard.sound[0][48_000..])
    };
    let [still, swinging] = [0.0, 0.5].map(noise);
    assert!(
        still < -75.0 && swinging < still + 3.0,
        "{swinging}, {still} dB"
    );
}

/// Lines that go to another place fade slowly enough for a held tone to stay smooth.
#[test]
fn a_size_or_pre_delay_that_swings_is_not_rough() {
    fn beyond<T: ParameterType + Copy>(key: Key<T>, value: impl Fn(f64) -> T) -> f64 {
        let (hz, part) = (48_000, 131_072);
        let rig = room(hz, Layout::mono(), 0.5, 2.0);
        let tone = bin(440.0 / f64::from(hz), part);
        let sound = (0..2 * part).map(|place| 0.5 * sine(tone, part, place));
        let heard = rig.run_with(&[&[sound.collect()]], |step, time, control| {
            let value = value(number(step * rig.step()) / f64::from(hz));
            let sent = control.send_value(NODE, key, time, value);
            sent.expect("it fits");
        });
        let spectrum = spectrum(&windowed(&heard.sound[0][part..]));
        // What is further than 15 Hz away.
        let near = tone - 41..=tone + 41;
        let far = spectrum.iter().enumerate();
        let far = far.filter(|(bin, _)| !near.contains(bin));
        let far = far.map(|(_, level)| level * level).sum::<f64>();
        db((far / energy(&spectrum)).sqrt())
    }
    let swing = |hertz: f64, time: f64| math::sin(TAU * hertz * time);
    let levels = [
        beyond(reverb::SIZE, |time| Ratio(0.5 + 0.1 * swing(1.0, time))),
        beyond(reverb::SIZE, |time| Ratio(0.5 + 0.01 * swing(0.5, time))),
        beyond(reverb::PRE_DELAY, |time| {
            Seconds(0.02 + 0.02 * swing(0.3, time)).into()
        }),
    ];
    assert!(levels[0] < -25.0, "{levels:?} dB");
    assert!(
        levels[1..].iter().all(|level| *level < -35.0),
        "{levels:?} dB"
    );
}

/// What sounds already gets no louder when the decay leaps. It only lasts longer.
#[test]
fn a_decay_that_leaps_bursts_nowhere() {
    let sound = |length: usize| {
        let mut sound = noise::<f64>(96_000);
        sound[length..].fill(0.0);
        sound
    };
    let rig = room(48_000, Layout::mono(), 1.0, 0.1);
    let run = |sound: Vec<f64>| {
        let heard = rig.run_with(&[&[sound]], |step, time, control| {
            if step == 1_000 {
                let sent = control.send_value(NODE, reverb::DECAY, time, Seconds(60.0));
                sent.expect("it fits");
            }
        });
        heard.sound[0].chunks(2_400).map(level).collect::<Vec<_>>()
    };
    for length in [32_000, 96_000] {
        let levels = run(sound(length));
        let before = levels[8..13]
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, math::max);
        let after = levels[13..]
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, math::max);
        assert!(after < before + 1.0, "{length}: {after} after {before} dB");
    }
}

/// Within 0.4 s of a leap, at every rate, the room is the same as one that always had this value. If
/// a control step is longer than that, it is so by its end.
#[test]
fn a_leap_soon_arrives() {
    fn check<T: ParameterType + Copy + Debug>(key: Key<T>, from: T, to: T) {
        for (hz, step) in [
            (44_100, 32),
            (192_000, 128),
            (48_000, 8_192),
            (8_000, 8_192),
        ] {
            let room = plain(in_long_steps(hz, step), 0.5, 0.3)
                .with(reverb::MOVEMENT, Ratio(0.0))
                .with(reverb::LOW_DECAY_RATIO, Ratio(0.5))
                .with(reverb::HIGH_DECAY_RATIO, Ratio(0.5));
            // Between the moments at which a fade would end.
            let leap = samples(hz, 0.15).next_multiple_of(step);
            let start = (leap + samples(hz, 0.4)).next_multiple_of(step);
            let mut sound = vec![vec![0.0; (start + samples(hz, 0.2)).next_multiple_of(step)]; 2];
            // Something has to sound, or there would be a leap and no way.
            for channel in &mut sound {
                channel[..start].fill(1e-9);
                channel[start] = 1.0;
            }
            let room = room.with(key, from);
            let heard = room.run_with(&[&sound], |number, time, control| {
                if number == leap / step {
                    let sent = control.send_value(NODE, key, time, to);
                    sent.expect("it fits");
                }
            });
            let sound = sound.iter().map(|sound| sound[start..].to_vec());
            let wanted = room.with(key, to).run(&[&sound.collect::<Vec<_>>()]).sound;
            for (heard, wanted) in heard.sound.iter().zip(&wanted) {
                let miss = heard[start..].iter().zip(wanted).map(|(a, b)| a - b);
                let miss = db((energy(&miss.collect::<Vec<_>>()) / energy(wanted)).sqrt());
                let what = format!("{} from {from:?} to {to:?} at {hz} Hz", key.name());
                assert!(miss < -80.0, "{what}, steps of {step}: {miss} dB");
            }
        }
    }
    check(reverb::SIZE, Ratio(1.0), Ratio(0.0));
    check(reverb::DECAY, Seconds(0.1), Seconds(60.0));
    check(reverb::LOW_DECAY_RATIO, Ratio(0.2), Ratio(4.0));
    check(reverb::HIGH_DECAY_RATIO, Ratio(1.0), Ratio(0.1));
    check(reverb::LOW_CROSSOVER, Hertz(50.0), Hertz(1_000.0));
    check(reverb::HIGH_CROSSOVER, Hertz(16_000.0), Hertz(1_000.0));
    check(reverb::PRE_DELAY, Seconds(0.05).into(), Seconds(0.0).into());
    check(reverb::LOW_CUT, Hertz(20.0), Hertz(1_000.0));
    check(reverb::HIGH_CUT, Hertz(40_000.0), Hertz(1_000.0));
    check(reverb::WIDTH, Ratio(1.0), Ratio(0.0));
}

/// Silence begins at -300 dB, five times as far down as the decay counts.
#[test]
fn a_room_rests_after_its_decay() {
    let rig = room(48_000, Layout::stereo(), 0.0, 0.2);
    let rig = rig
        .with(reverb::LOW_CUT, Hertz(100.0))
        .with(reverb::HIGH_CUT, Hertz(5_000.0));
    let mut sound = vec![vec![0.0; 96_000]; 2];
    sound[0][0] = 1.0;
    let awake = rig.run(&[&sound]).awake;
    assert!((48_000..64_000).contains(&awake), "{awake}");
}

/// The core leaves out a room that rests, and calls it again with the part of a control step in which
/// sound begins. Nobody may hear how sound is cut into parts, so the room has to be as far as if it had
/// computed all of the step.
#[test]
fn a_room_wakes_within_a_step_as_if_it_had_never_rested() {
    for case in 0..18 {
        let hz = [8_000, 48_000][case % 2];
        let step = [32, 256, 4_096][case / 2 % 3];
        let lines = [
            EchoLines::Sixteen,
            EchoLines::ThirtyTwo,
            EchoLines::SixtyFour,
        ][case / 6];
        let rig = |way| {
            plain(in_long_steps(hz, step), 0.2, 0.1)
                .set(reverb::ECHO_LINES, lines)
                .way(way)
        };
        let pause = samples(hz, 2.0 + 0.2 * chance(case, 0));
        let mut sound = noise::<f64>((pause + samples(hz, 0.2)).next_multiple_of(step));
        sound[samples(hz, 0.05)..pause].fill(0.0);

        let before = sound[..pause / step * step].to_vec();
        let rests = rig(Way::Whole).run(&[&[before.clone(), before]]).awake;
        assert!(rests + step < pause, "case {case} does not rest");
        let sound = [sound.clone(), sound];
        let [awake, rested] =
            [Way::Awake, Way::CutAndSkipped].map(|way| rig(way).run(&[&sound]).sound);
        let differs = awake.iter().zip(&rested).any(|(one, other)| one != other);
        assert!(!differs, "case {case}: {hz} Hz, steps of {step}, {lines:?}");
    }
}

/// Once a room rests, nothing is left of what sounded before, however loud it was. And no sound is so
/// loud that the room would hear nothing afterwards.
fn check_after<S: Sample + Debug>(largest: S) {
    let quiet = |sample: S| sample * S::from_f64(1e-9);
    let sound = noise::<S>(9_600);
    for loud in [S::ONE, largest] {
        // A click so loud that it overflows in the cuts and in the room.
        let rig = Rig::<S>::new::<Reverb>(48_000, Layout::stereo())
            .with(reverb::SIZE, Ratio(0.0))
            .with(reverb::DECAY, Seconds(0.1))
            .with(reverb::LOW_DECAY_RATIO, Ratio(0.2))
            .with(reverb::LOW_CROSSOVER, Hertz(50.0))
            .with(reverb::LOW_CUT, Hertz(100.0));
        let run = |sound: Vec<S>| rig.run(&[&[sound.clone(), sound]]).sound;
        let second: Vec<_> = sound.iter().copied().map(quiet).collect();
        let mut first: Vec<_> = sound.iter().map(|one| *one * loud).collect();
        first[0] = loud;
        let pause = vec![S::ZERO; 192_000];
        let after = run([first.clone(), pause.clone(), second.clone()].concat());
        let new = run([pause, second.clone()].concat());
        for (after, new) in after.iter().zip(&new) {
            let end = new.len() - 9_600;
            assert_eq!(after[after.len() - 9_600..], new[end..], "{loud:?}");
        }
        // Without a pause, it is soon as loud as after silence.
        let latest = |sound: &[S]| {
            let sound = sound[sound.len() - 9_600..].iter().map(|one| (*one).into());
            level(&sound.collect::<Vec<f64>>())
        };
        let second = second.repeat(20);
        let after = run([vec![loud], vec![-loud], second.clone()].concat());
        let new = run([vec![S::ZERO; 2], second].concat());
        for (after, new) in after.iter().zip(&new) {
            let miss = latest(after) - latest(new);
            assert!(miss.abs() < 0.1, "{loud:?}: {miss} dB");
        }
    }
}

#[test]
fn a_room_forgets_what_was_far_too_loud() {
    check_after::<f32>(f32::MAX);
    // The largest one takes half a minute to fall by 6,000 dB.
    check_after::<f64>(1e40);
}

/// The room holds this tone, but the mixture for a channel overflows. The rig looks whether all that
/// comes out is a number.
#[test]
fn a_mixture_that_overflows_is_a_number() {
    let tone = (0..32_768).map(|place| f32::from_f64(0.5 * sine(300, 32_768, place)) * f32::MAX);
    let sound: Vec<_> = tone.collect();
    let rig = Rig::<f32>::new::<Reverb>(48_000, Layout::stereo());
    let rig = rig.with(reverb::HIGH_CUT, Hertz(40_000.0));
    let heard = rig.run(&[&[sound.clone(), sound]]).sound;
    let loudest = heard.iter().flatten().filter(|one| one.abs() >= f32::MAX);
    assert!(loudest.count() > 100);
}

/// Every number is `f32`, as in most sessions, and all of the room moves.
#[test]
fn a_loud_tone_leaves_no_false_tones() {
    for (hz, hertz) in [(44_100, 60.0), (44_100, 10_000.0), (48_000, 1_000.0)] {
        let rig = Rig::<f32>::new::<Reverb>(hz, Layout::mono())
            .with(reverb::DECAY, Seconds(1.0))
            .with(reverb::MOVEMENT, Ratio(1.0));
        let part = 32_768;
        let tone = bin(hertz / f64::from(hz), part);
        let sound = (0..3 * part).map(|place| f32::from_f64(sine(tone, part, place)));
        let heard = rig.run(&[&[sound.collect()]]).sound.remove(0);
        let heard: Vec<_> = heard[2 * part..]
            .iter()
            .map(|one| f64::from(*one))
            .collect();
        let level = far_tones(&heard, hz, tone);
        assert!(level < -110.0, "{hertz} Hz at {hz} Hz: {level} dB");
    }
}

/// Highs that stop lasting short at once: on the way there, nothing that goes round grows.
#[test]
fn a_room_grows_in_no_control_step_when_its_highs_leap() {
    const LEAP: usize = 8_192;
    let sound = (0..32_768).map(|place| 0.1 * sine(1_485, 4_096, place));
    let sound = [sound.collect::<Vec<f64>>()];
    let peak = |step: usize| {
        let session = Session::new(rate(8_000));
        let step = ControlStep::new(step).expect("a power of two");
        let rig = Rig::<f64>::in_session::<Reverb>(session.with_step(step), Layout::mono());
        let rig = plain(rig, 0.0, 0.5)
            .with(reverb::HIGH_CROSSOVER, Hertz(2_200.0))
            .with(reverb::HIGH_DECAY_RATIO, Ratio(0.1));
        let heard = rig.run_with(&[&sound], |number, time, control| {
            if number * rig.step() == LEAP {
                let sent = control.send_value(NODE, reverb::HIGH_CROSSOVER, time, Hertz(16_000.0));
                sent.expect("it fits");
                let sent = control.send_value(NODE, reverb::HIGH_DECAY_RATIO, time, Ratio(1.0));
                sent.expect("it fits");
            }
        });
        let sound = heard.sound[0][LEAP..].iter();
        sound.fold(0.0, |peak, one| math::max(peak, one.abs()))
    };
    let usual = peak(8);
    for step in [1, 64, 1_024, 8_192] {
        let peak = peak(step);
        assert!(peak < 1.1 * usual, "steps of {step}: {peak}, not {usual}");
    }
}

//! The piano: what makes one know it from a bell, a harp or an electric piano, and each parameter.

use std::ops::Range;
use std::sync::LazyLock;

use tonemill_core::graph::NodeSpec;
use tonemill_core::node::Session;
use tonemill_core::profile::{Fidelity, Profile};
use tonemill_core::unit::{Decibels, Degrees, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{Layout, NoteAction, NoteChange, Pitch, Sample, SampleRate, math};
use tonemill_nodes::control::slow_oscillator;
use tonemill_nodes::piano::{self, ComputingRate, Kind, Microphone, Panels, Piano};
use tonemill_nodes::tools::{Factor, FilterKind, PhaseResponse, Raiser};

use crate::every_instrument::{amount, at, change, end, start};
use crate::every_node::{bits, differs};
use crate::rig::{NODE, Rig, Way};
use crate::struck::{brightness, cut, level_at, mean, mono, part, play, sides};
use crate::support::{db, number};

const HZ: u32 = 48_000;
/// Control steps in a second.
const SECOND: usize = 1_500;

/// A piano whose hammers arrive at the samples of their notes.
fn with_knock() -> Rig<f64> {
    at_rate(HZ)
}

fn at_rate<S: Sample>(hz: u32) -> Rig<S> {
    in_session(session(hz))
}

fn session(hz: u32) -> Session {
    Session::new(SampleRate::new(hz).expect("a valid rate"))
}

fn in_session<S: Sample>(session: Session) -> Rig<S> {
    /// All tests play one piano, as it takes a while to make one.
    static PIANO: LazyLock<Piano> = LazyLock::new(Piano::default);
    let rig = Rig::in_session::<Piano>(session, Layout::stereo()).sharing(&*PIANO);
    rig.with(piano::LOOSE_TIMING, Seconds(0.0))
}

/// Without the knock of the hammer, so that only strings are heard.
fn rig() -> Rig<f64> {
    with_knock().with(piano::NOISE, Decibels(f64::NEG_INFINITY))
}

const KINDS: [Kind; 3] = [Kind::Grand, Kind::TallUpright, Kind::SmallUpright];

/// A kind of piano, without the knock.
fn of(kind: Kind) -> Rig<f64> {
    rig().set(piano::KIND, kind)
}

/// With two omnis in one place, for tests of the strings, so that both sides are the same.
fn in_one_place(rig: Rig<f64>) -> Rig<f64> {
    omnis(rig, 0.0)
}

/// With two omnis that are some way apart, so that a key arrives sooner at one of them.
fn omnis(rig: Rig<f64>, spread: f64) -> Rig<f64> {
    rig.with(piano::PATTERN, Ratio(0.0))
        .with(piano::SPREAD, Plain(spread))
}

/// What both microphones hear together.
fn both([left, right]: &[Vec<f64>; 2]) -> Vec<f64> {
    let pairs = left.iter().zip(right);
    pairs
        .map(|(left, right)| f64::midpoint(left * left, right * right).sqrt())
        .collect()
}

/// A note that is held.
fn ring(rig: Rig<f64>, seconds: f64, pitch: f64, velocity: f64) -> Vec<f64> {
    play(rig, seconds, &[(0, start(1, pitch, velocity))])
}

/// What is heard in mono while the pedal is moved, each time at the beginning of a control step.
fn play_with_pedal(
    rig: Rig<f64>,
    seconds: f64,
    notes: &[(usize, NoteAction)],
    pedal: &[(usize, f64)],
) -> Vec<f64> {
    let rig = rig.steps(whole(seconds * number(SECOND)));
    let heard = rig.run_with(&[], |step, time, control| {
        for (_, to) in pedal.iter().filter(|(at, _)| *at == step) {
            let sent = control.send_value(NODE, piano::SUSTAIN_PEDAL, time, Ratio(*to));
            sent.expect("room");
        }
        for (_, action) in notes.iter().filter(|(at, _)| *at == step) {
            control.send_note(NODE, time, *action).expect("room");
        }
    });
    mono(&heard.sound)
}

/// The control steps after the end of a key in which it fades, before [`each_key`] strikes the next one.
const PAUSE: usize = SECOND / 2;

/// What is heard on both sides of each key in turn, from the lowest one on, while it is held for some
/// control steps and in the [`PAUSE`] after it.
fn each_key(velocity: f64, steps: usize) -> Vec<(u8, [Vec<f64>; 2])> {
    let every = steps + PAUSE;
    let events: Vec<_> = (0..)
        .zip(21_u8..=108)
        .flat_map(|(place, key)| {
            let id = place as u64;
            let from = place * every;
            [
                (from, start(id, key.into(), velocity)),
                (from + steps, end(id)),
            ]
        })
        .collect();
    let rig = with_knock().with(piano::DAMPING, Ratio(1.0));
    let seconds = |steps: usize| number(steps) / number(SECOND);
    let sound = sides(rig, seconds(88 * every), &events);
    let cut = |place: usize| {
        let from = seconds(place * every);
        sound
            .each_ref()
            .map(|side| part(side, from, seconds(every)).to_vec())
    };
    (21..=108).zip((0..).map(cut)).collect()
}

/// The pitch of a partial in hertz, on a string without stiffness.
fn hertz(pitch: f64, partial: usize) -> f64 {
    number(partial) * Pitch::new(pitch).expect("in range").hertz()
}

/// The levels of the first partials in a part of a sound.
fn partials(sound: &[f64], pitch: f64, count: usize) -> Vec<f64> {
    partials_at(HZ, sound, pitch, count)
}

fn partials_at(hz: u32, sound: &[f64], pitch: f64, count: usize) -> Vec<f64> {
    let level = |partial| {
        // They are up to some hertz too high.
        let here = hertz(pitch, partial);
        let near = (0..12).map(|step| level_at(sound, hz, here * (1.0 + 0.001 * f64::from(step))));
        near.fold(-300.0, math::max)
    };
    (1..=count).map(level).collect()
}

/// How far a partial is above where it would be on a string without stiffness.
fn cents(sound: &[f64], pitch: f64, partial: usize) -> i32 {
    let level = |cents: i32| {
        let ratio = math::exp2(f64::from(cents) / 1_200.0);
        level_at(sound, HZ, ratio * hertz(pitch, partial))
    };
    (-40..=60)
        .max_by(|one, other| level(*one).total_cmp(&level(*other)))
        .expect("some")
}

/// The mean size of numbers.
fn size(numbers: impl Iterator<Item = f64>) -> f64 {
    let sizes: Vec<_> = numbers.map(f64::abs).collect();
    sizes.iter().sum::<f64>() / number(sizes.len())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small count"
)]
fn whole(number: f64) -> usize {
    number.round() as usize
}

fn within(range: Range<f64>, found: f64, what: &str) {
    assert!(
        range.contains(&found),
        "{what}: {found} is not in {range:?}"
    );
}

/// The strings of a key first pull at the bridge together, and then sing. High notes are shorter.
#[test]
fn a_note_falls_fast_at_first_and_then_sings() {
    // The high one is soft, as a tone that is taken for silence too soon would be missed there first.
    let notes = [(36.0, 0.7), (60.0, 0.7), (84.0, 0.3)];
    let mut last = 0.0;
    for (kind, (pitch, velocity)) in KINDS
        .into_iter()
        .flat_map(|kind| notes.map(|note| (kind, note)))
    {
        if pitch < 40.0 {
            last = 0.0;
        }
        let sound = ring(of(kind), 6.0, pitch, velocity);
        let level = |from| mean(part(&sound, from, 0.2));
        let early = (level(0.0) - level(0.4)) / 0.4;
        let late = (level(2.5) - level(5.5)) / 3.0;
        assert!(early > 1.8 * late, "{pitch}: {early}, {late}");
        // On real grands low notes sing on for a long time, and in the highest octaves what is left of one
        // fades within some seconds.
        within(
            0.5..11.0,
            late,
            "the end of a note, in decibels in a second",
        );
        assert!(early > last, "{pitch}: {early}, {last}");
        last = early;
    }
}

/// If all partials fell alike, or all keys had one color, it would be an electric piano.
#[test]
fn no_two_partials_and_no_two_keys_are_alike() {
    let sound = |pitch| ring(rig(), 2.2, pitch, 0.8);
    for pitch in [40.0, 52.0, 64.0] {
        let sound = sound(pitch);
        let levels = |from| partials(part(&sound, from, 0.4), pitch, 8);
        let lost = levels(0.0).into_iter().zip(levels(1.6));
        let lost: Vec<_> = lost.map(|(early, late)| early - late).collect();
        let mean = lost.iter().sum::<f64>() / number(lost.len());
        within(
            1.5..14.0,
            size(lost.iter().map(|one| one - mean)),
            "how unlike partials fall",
        );
    }
    // With less than this they would all have the same color. On real grands it is more.
    let keys = (48..=60).map(f64::from);
    let keys: Vec<_> = keys
        .map(|pitch| partials(part(&sound(pitch), 0.0, 0.2), pitch, 10))
        .collect();
    let differ = keys.windows(2).map(|keys| {
        let [one, next] = keys else {
            unreachable!("there are two")
        };
        size(one.iter().zip(next).map(|(one, next)| one - next))
    });
    within(
        1.4..8.0,
        size(differ),
        "how unlike keys next to each other are",
    );
}

/// One gets to know a piano: a key sounds the same whatever was played before, and in each session.
#[test]
fn a_key_sounds_the_same_each_time() {
    let events = [
        (0, start(1, 62.0, 0.6)),
        (100, end(1)),
        (4 * SECOND, start(2, 50.0, 0.8)),
    ];
    let later = play(rig().seed(1), 4.5, &events);
    let first = ring(rig().seed(2), 0.5, 50.0, 0.8);
    for (one, other) in first.iter().zip(part(&later, 4.0, 0.5)) {
        // Of the other note, nobody hears anything any more.
        assert!((one - other).abs() < 1e-5, "{one}, {other}");
    }
}

#[test]
fn hard_strikes_are_louder_and_brighter() {
    let sound = |velocity| ring(rig(), 0.3, 48.0, velocity);
    let sounds = [0.2, 0.5, 1.0].map(sound);
    let [soft, middle, hard] = sounds.each_ref().map(|sound| brightness(sound));
    assert!(
        1.2 * soft < middle && 1.2 * middle < hard,
        "{soft}, {middle}, {hard}"
    );
    // What a player gets out of a grand between a whisper and all strength.
    let range = mean(&sounds[2]) - mean(&sound(0.08));
    within(19.0..28.0, range, "from the softest to the hardest");

    // With less of it, only the color differs less.
    let alike = |share: f64| {
        let rig = || in_one_place(rig()).with(piano::VELOCITY_TO_BRIGHTNESS, Ratio(share));
        let [soft, hard] = [0.2, 1.0].map(|velocity| ring(rig(), 0.3, 48.0, velocity));
        let brighter = math::log2(brightness(&hard) / brightness(&soft));
        (brighter, mean(&hard) - mean(&soft))
    };
    let [(none, range), (half, _), (all, usual)] = [0.0, 0.5, 1.0].map(alike);
    assert!(none.abs() < 0.02, "{none}");
    within(0.3..0.7, half / all, "how much of the difference is left");
    assert!((range - usual).abs() < 1.5, "{range}, {usual}");

    let even = || rig().with(piano::VELOCITY, Ratio(0.0));
    assert_eq!(ring(even(), 0.1, 48.0, 0.1), ring(even(), 0.1, 48.0, 1.0));
    let felt = |hardness| {
        let rig = rig().with(piano::HARDNESS, Ratio(hardness));
        brightness(&ring(rig, 0.3, 48.0, 0.6))
    };
    assert!(1.2 * felt(0.0) < felt(0.5) && 1.2 * felt(0.5) < felt(1.0));
}

/// There is no velocity below which all strikes have one color, and none at which it leaps.
#[test]
fn soft_strikes_get_darker_step_by_step() {
    for pitch in [48.0, 60.0, 76.0] {
        // How strong the third partial is against the first one.
        let color = |velocity: i32, hardness| {
            let rig = rig().with(piano::HARDNESS, Ratio(hardness));
            let sound = ring(rig, 0.3, pitch, f64::from(velocity) / 127.0);
            let levels = partials(&sound, pitch, 3);
            levels[2] - levels[0]
        };
        let colors: Vec<_> = (6..64).step_by(3).map(|one| color(one, 0.5)).collect();
        for near in colors.windows(2) {
            within(
                -0.1..7.0,
                near[1] - near[0],
                "how much brighter the next one is",
            );
        }
        assert!(color(16, 0.5) < color(28, 0.5) - 1.0);
        assert!(color(28, 0.0) < color(28, 0.5) - 1.0, "{pitch}: felt");
        // A soft note is dark, but its upper partials are there.
        assert!(color(16, 0.5) > -60.0);
    }
}

/// Stiff strings have partials that are too high, and octaves are wide so that these meet.
#[test]
fn partials_are_too_high_and_octaves_are_wide() {
    let cents = |rig, pitch, partial| cents(&ring(rig, 0.8, pitch, 1.0), pitch, partial);
    assert!((8..=40).contains(&cents(rig(), 60.0, 8)));
    let wide = |stretch, pitch| {
        let rig = rig().with(piano::STRETCH, Semitones(stretch));
        cents(rig, pitch, 1)
    };
    for (pitch, usual) in [(28.0, -25..=-3), (69.0, -2..=2), (103.0, 3..=30)] {
        let here = wide(0.0, pitch);
        assert!(usual.contains(&here), "{pitch}: {here}");
    }
    let wider = wide(0.1, 93.0) - wide(0.0, 93.0);
    assert!((18..=22).contains(&wider), "{wider}");
}

/// What is left of a sound without another one.
fn without(sound: &[f64], other: &[f64]) -> Vec<f64> {
    let both = sound.iter().zip(other);
    both.map(|(one, other)| one - other).collect()
}

/// A short and dull knock.
#[test]
fn the_hammer_knocks() {
    let knock = |knocks: Rig<f64>, pitch| {
        let strings = ring(rig(), 0.7, pitch, 0.7);
        without(&ring(knocks, 0.7, pitch, 0.7), &strings)
    };
    let usual = knock(with_knock(), 60.0);
    assert!(brightness(&usual) < 1_500.0, "{}", brightness(&usual));
    let falls = mean(part(&usual, 0.0, 0.05)) - mean(part(&usual, 0.5, 0.05));
    within(
        40.0..90.0,
        falls,
        "how much the knock falls in half a second",
    );
    let louder = knock(with_knock().with(piano::NOISE, Decibels(6.0)), 60.0);
    within(5.9..6.1, mean(&louder) - mean(&usual), "a louder knock");
}

/// What one knows them by: a tall one has less of the lowest tones, the thick strings of a small one have
/// partials that do not fit and more of the knock with them, and the dampers of both are slower.
#[test]
fn an_upright_is_no_small_grand() {
    let measured = KINDS.map(|kind| {
        let low = ring(of(kind), 0.8, 26.0, 0.8);
        let levels = partials(&low, 26.0, 8);
        let deep = levels[0] - levels[3..].iter().copied().fold(-300.0, math::max);
        let too_high = cents(&low, 26.0, 9) - cents(&low, 26.0, 2);
        let ended = [(0, start(1, 50.0, 0.7)), (SECOND / 2, end(1))];
        let sound = play(of(kind), 1.2, &ended);
        let damped = mean(part(&sound, 0.55, 0.1)) - mean(part(&sound, 0.8, 0.1));
        let strings = ring(of(kind), 0.3, 24.0, 0.7);
        let note = ring(of(kind).with(piano::NOISE, Decibels(0.0)), 0.3, 24.0, 0.7);
        let knock = mean(&without(&note, &strings)) - mean(&strings);
        (deep, too_high, damped, knock)
    });
    let [grand, tall, small] = measured;
    assert!(grand.0 > tall.0 + 3.0, "{measured:?}");
    assert!(small.1 > tall.1 && tall.1 > grand.1, "{measured:?}");
    assert!(small.3 > grand.3 + 3.0, "{measured:?}");
    assert!(
        grand.2 > tall.2 + 3.0 && tall.2 > small.2 + 2.0,
        "{measured:?}"
    );
}

/// A strip of felt between hammers and strings makes notes darker and quieter, step by step.
#[test]
fn felt_makes_notes_darker_and_quieter() {
    for kind in KINDS {
        for pitch in [40.0, 60.0, 76.0] {
            let steps = [0.0, 0.25, 0.5, 0.75, 1.0].map(|strip| {
                let sound = ring(of(kind).with(piano::FELT, Ratio(strip)), 0.5, pitch, 0.6);
                let mut highs = sound.clone();
                cut(&mut highs, FilterKind::LowCut, 1_500.0);
                (mean(&sound), mean(&highs) - mean(&sound))
            });
            let which = format!("{kind:?}, {pitch}: {steps:?}");
            for near in steps.windows(2) {
                let quieter = near[0].0 - near[1].0;
                assert!((2.0..7.0).contains(&quieter), "{which}");
                assert!(near[1].1 < near[0].1, "{which}");
            }
            // Half is the strip of an upright, which nobody takes for a change of level alone. High notes have
            // few partials that it could take.
            let darker = if pitch < 70.0 { 2.0 } else { 0.8 };
            assert!(steps[2].1 < steps[0].1 - darker, "{which}");
        }
    }
}

/// While a hammer leans on a high string, it pushes the soundboard as well as the string. If that were more under some
/// keys than under others, soft notes there would be a thump that sticks out at one ear.
#[test]
fn soft_high_notes_are_even() {
    const EVERY: usize = SECOND / 4;
    for kind in KINDS {
        for (velocity, strip) in [(0.05, 0.0), (0.3, 0.5)] {
            let strikes = (0_u8..33).map(|key| {
                let from = EVERY * usize::from(key);
                (from, start(key.into(), f64::from(76 + key), velocity))
            });
            let rig = of(kind).with(piano::FELT, Ratio(strip));
            let sound = sides(rig, 8.5, &strikes.collect::<Vec<_>>());
            for side in &sound {
                // What comes before is hardly there any more.
                let level = |key: u8| mean(part(side, 0.25 * f64::from(key), 0.15));
                let levels: Vec<_> = (0..33).map(level).collect();
                let sticks_out = levels.windows(3);
                let sticks_out = sticks_out.map(|near| near[1] - f64::midpoint(near[0], near[2]));
                let most = sticks_out.fold(0.0, math::max);
                // The highest keys of a small upright are more thump than tone, also on a real one.
                let limit = if kind == Kind::SmallUpright {
                    6.7
                } else {
                    1.35
                };
                assert!(most < limit, "{kind:?}, {velocity}: {most}");
            }
        }
    }
}

/// The knock is a part of the note, up to the highest key. Where it comes close to the strings, one hears
/// two things. Only soft strikes at the top may have more of it, as those strings hardly sound then, on a
/// real grand as well.
#[test]
fn the_knock_stays_with_the_note() {
    for (kind, strip) in [
        (Kind::Grand, 0.0),
        (Kind::Grand, 1.0),
        (Kind::TallUpright, 0.0),
        (Kind::SmallUpright, 0.0),
        (Kind::SmallUpright, 0.5),
    ] {
        let rig = |rig: Rig<f64>| rig.set(piano::KIND, kind).with(piano::FELT, Ratio(strip));
        for velocity in [0.3, 0.6, 0.9] {
            for key in (60..=108).step_by(4) {
                let pitch = f64::from(key);
                let strings = ring(rig(self::rig()), 0.1, pitch, velocity);
                let knock = without(&ring(rig(with_knock()), 0.1, pitch, velocity), &strings);
                let behind = mean(&strings) - mean(&knock);
                let least = if velocity < 0.5 { 5.0 } else { 16.0 };
                let which = format!("{kind:?}, {strip}, key {key} at {velocity}: {behind}");
                assert!(behind > least, "{which}");
                // One would miss it. The strings of uprights and those behind felt are softer at first.
                let most = if kind == Kind::Grand && strip == 0.0 {
                    36.0
                } else {
                    40.0
                };
                assert!(behind < most, "{which}");
            }
        }
    }
}

/// A key has no strings above the highest pitch of the piano. Then nothing is heard but the knock, and not how the strings
/// of another pitch would begin.
#[test]
fn a_note_that_is_too_high_has_no_tone() {
    let loudest = |rig: Rig<f64>| {
        let rig = rig.with(piano::TUNING, Semitones(24.0));
        let sound = ring(rig, 0.2, 108.0, 1.0);
        sound
            .iter()
            .fold(0.0, |most, one| math::max(most, one.abs()))
    };
    assert_eq!(loudest(rig()), 0.0);
    assert!(loudest(with_knock()) > 0.0);
}

/// What is left after a key is let go, against the same note held.
#[test]
fn dampers_stop_a_note_unless_the_pedal_is_down() {
    let lost = |rig: fn() -> Rig<f64>, pitch: f64| {
        let ended = [(0, start(1, pitch, 0.7)), (SECOND / 2, end(1))];
        let after = |events| mean(part(&play(rig(), 1.2, events), 1.0, 0.1));
        after(&ended[..1]) - after(&ended)
    };
    within(25.0..90.0, lost(rig, 60.0), "after half a second");
    assert!(lost(rig, 33.0) < lost(rig, 72.0));
    let [down, half] = [
        lost(|| rig().with(piano::SUSTAIN_PEDAL, Ratio(1.0)), 60.0),
        lost(|| rig().with(piano::SUSTAIN_PEDAL, Ratio(0.5)), 60.0),
    ];
    assert!(down.abs() < 1e-9, "{down}");
    assert!((3.0..0.6 * lost(rig, 60.0)).contains(&half), "{half}");
    // The highest strings have no dampers.
    assert!(lost(rig, 96.0).abs() < 1e-9);
    assert!(lost(|| rig().with(piano::DAMPING, Ratio(0.0)), 60.0).abs() < 1e-9);
    // At the end of a staccato note only the strings without dampers are left.
    let soon = |damping: f64| {
        let rig = rig().with(piano::DAMPING, Ratio(damping));
        let ended = [(0, start(1, 60.0, 0.7)), (SECOND / 2, end(1))];
        let sound = play(rig, 0.7, &ended);
        mean(part(&sound, 0.45, 0.05)) - mean(part(&sound, 0.6, 0.05))
    };
    let [usual, firm] = [0.5, 1.0].map(soon);
    assert!(firm > usual + 12.0, "{usual}, {firm}");
    within(26.0..90.0, firm, "what a firm damper takes away at once");
}

/// Dampers are of felt, which stops short waves sooner than long ones. The highest strings have none.
#[test]
fn dampers_take_the_highs_first_and_leave_out_the_top() {
    // Beside some partials a tone of the soundboard rings on, so more than one key counts.
    const KEYS: [f64; 5] = [57.0, 64.0, 69.0, 72.0, 76.0];
    let lost = KEYS.map(|key| {
        let strike = start(1, key, 0.8);
        let ended = play(rig(), 0.6, &[(0, strike), (SECOND / 4, end(1))]);
        let held = ring(rig(), 0.6, key, 0.8);
        let [held, ended] = [held, ended].map(|sound| partials(part(&sound, 0.33, 0.06), key, 5));
        [0, 4].map(|partial| held[partial] - ended[partial])
    });
    let [first, fifth] = [0, 1].map(|which| lost.iter().map(|lost| lost[which]).sum::<f64>());
    assert!(fifth > 1.3 * first, "{lost:?}");

    // On a grand they end somewhere between the F and the A of the third octave above the one in the
    // middle. How much less is left of a key soon after it was let go than of the same one held:
    let taken = |key: f64| {
        let left = |events| {
            let rig = rig().with(piano::DAMPING, Ratio(1.0));
            mean(part(&play(rig, 0.4, events), 0.35, 0.05))
        };
        let ended = [(0, start(1, key, 0.7)), (SECOND / 5, end(1))];
        left(&ended[..1]) - left(&ended)
    };
    for key in [21.0, 48.0, 72.0, 88.0] {
        let taken = taken(key);
        assert!(taken > 10.0, "key {key}: {taken}");
    }
    for key in [94.0, 108.0] {
        let taken = taken(key);
        assert!(taken.abs() < 1e-9, "key {key}: {taken}");
    }
}

/// The usual way to use the pedal is after a note has begun, and often after its key is let go.
#[test]
fn the_pedal_can_move_while_a_note_rings() {
    let second = |seconds: f64| whole(seconds * number(SECOND));
    let ended = [(0, start(1, 48.0, 0.7)), (second(0.3), end(1))];
    let later = |pedal: &[(usize, f64)]| {
        let sound = play_with_pedal(with_knock(), 1.5, &ended, pedal);
        mean(part(&sound, 1.2, 0.3))
    };
    let never = later(&[]);
    let caught = later(&[(second(0.35), 1.0)]);
    let let_go = later(&[(second(0.2), 1.0), (second(0.7), 0.0)]);
    assert!(caught > never + 20.0, "{never}, {caught}");
    assert!(caught > let_go + 15.0, "{let_go}, {caught}");

    // The other strings stop when the pedal goes up, while the note that is held goes on.
    let held = [(0, start(1, 48.0, 0.7))];
    let others = |damping: f64, pedal: &[(usize, f64)]| {
        let sound = |pedal| {
            let rig = with_knock().with(piano::DAMPING, Ratio(damping));
            play_with_pedal(rig, 1.4, &held, pedal)
        };
        mean(part(&without(&sound(pedal), &sound(&[])), 1.0, 0.4))
    };
    let down = others(0.5, &[(0, 1.0)]);
    let [none, usual, firm] =
        [0.0, 0.5, 1.0].map(|damping| others(damping, &[(0, 1.0), (second(0.8), 0.0)]));
    // They have the same dampers as the strings that are struck.
    assert!(none > down - 6.0, "{down}, {none}");
    assert!(usual < down - 20.0 && firm < usual - 6.0, "{usual}, {firm}");
}

/// Three seconds of a rig while the pedal goes to some places at some control steps.
fn change_pedal(
    rig: fn() -> Rig<f64>,
    is_whole: bool,
    notes: &[(usize, NoteAction)],
    pedal: &[(usize, f64)],
) -> Vec<f64> {
    let rig = rig().with(piano::WHOLE_PEDAL_CHANGES, is_whole);
    play_with_pedal(rig, 3.0, notes, pedal)
}

/// Notation programs and switches let the pedal up for some hundredths of a second, in which dampers
/// hardly begin.
#[test]
fn a_change_of_pedal_ends_what_only_the_pedal_held() {
    // The dampers of an upright are slower. Under a grand's, the strings above its dampers ring along, and nothing else.
    let grand: (fn() -> Rig<f64>, f64) = (|| in_one_place(with_knock()), 48.0);
    let small = || in_one_place(with_knock()).set(piano::KIND, Kind::SmallUpright);
    let keys = [29.0, 48.0, 72.0];
    let each = [grand, (small, 35.0)].into_iter();
    for (rig, least, key) in each.flat_map(|(rig, least)| keys.map(|key| (rig, least, key))) {
        let notes = [(0, start(1, key, 0.7)), (SECOND / 5, end(1))];
        let left = |is_whole, pedal: &[(usize, f64)]| {
            let sound = change_pedal(rig, is_whole, &notes, pedal);
            mean(part(&sound, 2.3, 0.2))
        };
        let never = left(true, &[(0, 1.0)]);
        // With 10 and 60 ms, and a pedal that does not get to its ends.
        for (lift, [down, up]) in [(15, [1.0, 0.0]), (90, [1.0, 0.0]), (15, [0.92, 0.05])] {
            let pedal = [(0, down), (SECOND, up), (SECOND + lift, down)];
            let changed = left(true, &pedal);
            assert!(
                changed < never - least,
                "key {key}, {lift}: {never}, {changed}"
            );
            // Without the parameter, a short lift only thins the sound.
            let followed = left(false, &pedal);
            assert!(
                followed > never - 14.0,
                "key {key}, {lift}: {never}, {followed}"
            );
        }
    }
}

/// Neither the strings of a note nor those that ring along are heard for longer than with a pedal that
/// stays up.
#[test]
fn after_a_change_the_old_notes_do_not_hear_the_pedal() {
    let rigs: [fn() -> Rig<f64>; 4] = [
        with_knock,
        || with_knock().with(piano::DAMPING, Ratio(1.0)),
        || with_knock().set(piano::COMPUTING_RATE, ComputingRate::Half),
        || {
            let slow = NodeSpec::new(slow_oscillator::NAME);
            with_knock()
                .way(Way::CutAndSkipped)
                .swing(slow, piano::TUNING, Semitones(1.0))
        },
    ];
    let jump = [(0, 1.0), (SECOND, 0.0)];
    // Behind another node with latency, a jump can take two control steps.
    let slower = [(0, 1.0), (SECOND, 0.4), (SECOND + 1, 0.0)];
    for (which, rig) in rigs.into_iter().enumerate() {
        // Some keys go up long before the change, and others in the lift.
        for (up, lift, down) in [(3, 5, 1.0), (3, 15, 0.5), (80, 90, 1.0)] {
            let up = SECOND + up;
            let notes = [
                (0, start(1, 36.0, 0.8)),
                (0, start(2, 55.0, 0.8)),
                (0, start(3, 84.0, 0.8)),
                (SECOND / 2, end(1)),
                (up, end(2)),
                (up, end(3)),
            ];
            let sound = |pedal: &[(usize, f64)]| change_pedal(rig, true, &notes, pedal);
            let press = (SECOND + lift, down);
            // Another change finds what still fades from the first one.
            let again = [press, (SECOND + 150, 0.0), (SECOND + 165, 1.0)];
            for (way, then) in [
                (&jump[..], &[press][..]),
                (&slower, &[press]),
                (&jump, &again),
            ] {
                let differs = without(&sound(&[way, then].concat()), &sound(way));
                let differs = mean(&differs);
                assert!(differs < -200.0, "{which}, {up}, {lift}, {down}: {differs}");
            }
        }
    }
}

/// Only the strings that are struck.
fn no_others() -> Rig<f64> {
    rig().with(piano::RINGING_ALONG, Decibels(f64::NEG_INFINITY))
}

/// It is the business of each note, and not of the pedal alone.
#[test]
fn a_change_of_pedal_leaves_what_a_key_holds() {
    let change = [(0, 1.0), (SECOND, 0.0), (SECOND + 15, 1.0)];
    let struck = (0, start(1, 48.0, 0.7));
    let sound = |is_whole, notes: &[(usize, NoteAction)], pedal: &[(usize, f64)]| {
        change_pedal(no_others, is_whole, notes, pedal)
    };
    let held = sound(true, &[struck], &change);
    // The key goes up with the pedal, or within the lift.
    for step in [SECOND, SECOND + 8] {
        let left = sound(true, &[struck, (step, end(1))], &change);
        let lost = mean(part(&held, 2.0, 0.3)) - mean(part(&left, 2.0, 0.3));
        assert!(lost > 40.0, "{step}: {lost}");
    }
    // It goes up when the pedal is down again, at once or later.
    for step in [SECOND + 15, SECOND + 20, 2 * SECOND] {
        let caught = sound(true, &[struck, (step, end(1))], &change);
        assert!(caught == held, "{step}");
    }
    // A note that begins in the lift is new, however short it is.
    let short = [(SECOND + 2, start(1, 48.0, 0.7)), (SECOND + 10, end(1))];
    let [whole, followed] = [true, false].map(|is_whole| sound(is_whole, &short, &change));
    assert!(whole == followed, "a new note");
    // A key that goes up when dampers would have finished has nothing to do with the change.
    for (damping, after) in [(0.5, SECOND), (1.0, SECOND / 4)] {
        let notes = [struck, (SECOND + after, end(1))];
        let pedal = [(0, 1.0), (SECOND, 0.0), (SECOND + after + 15, 1.0)];
        let [whole, followed] = [true, false].map(|is_whole| {
            let rig = no_others()
                .with(piano::DAMPING, Ratio(damping))
                .with(piano::WHOLE_PEDAL_CHANGES, is_whole);
            play_with_pedal(rig, 2.5, &notes, &pedal)
        });
        assert!(whole == followed, "a key that goes up late, {damping}");
    }
    // A note that comes later, in the place of one that a change has ended.
    let later = 2 * SECOND + SECOND / 2;
    let new = [(later, start(2, 84.0, 0.7)), (later + SECOND / 10, end(2))];
    let old = [(0, start(1, 84.0, 0.7)), (SECOND / 2, end(1))];
    let [after, alone] = [&[old, new].concat()[..], &new].map(|notes| {
        let sound = sound(true, notes, &change);
        mean(part(&sound, 2.8, 0.2))
    });
    assert!((after - alone).abs() < 0.5, "{after}, {alone}");
}

/// What comes after a change does not hear the old notes, and they do not hear it.
#[test]
fn after_a_change_of_pedal_the_old_harmony_is_gone() {
    let old = [40.0, 47.0, 56.0].into_iter().zip(1..);
    let old = old.flat_map(|(key, id)| [(0, start(id, key, 0.8)), (SECOND / 2, end(id))]);
    let old: Vec<_> = old.collect();
    // Its key is down over the second change.
    let new = [(SECOND + 25, start(9, 57.0, 0.5)), (SECOND + 200, end(9))];
    let once = [(0, 1.0), (SECOND, 0.0), (SECOND + 15, 1.0)];
    let twice = [&once[..], &[(SECOND + 60, 0.0), (SECOND + 75, 1.0)]].concat();
    let stays = change_pedal(with_knock, true, &old, &once[..2]);
    for pedal in [&once[..], &twice] {
        let both = [&old[..], &new].concat();
        let [whole, followed] = [true, false].map(|is_whole| {
            let [both, new] =
                [&both, &new[..]].map(|notes| change_pedal(with_knock, is_whole, notes, pedal));
            without(&both, &new)
        });
        let differs = mean(&without(&whole, &stays));
        // Alone, what fades is forgotten a little earlier, when nobody hears it any more.
        assert!(differs < -120.0, "{differs}");
        let [whole, followed] = [whole, followed].map(|sound| mean(part(&sound, 2.4, 0.6)));
        assert!(whole < followed - 40.0, "{whole}, {followed}");
    }
}

/// A note that a change ends can have to give way meanwhile. Neither its fade nor an end that is computed at once sets
/// the strings in motion that ring for the new harmony.
#[test]
fn old_notes_that_give_way_do_not_ring_with_the_new_harmony() {
    // With more notes than voices and places to fade in, some of the old ones end at once.
    for more in [1, 7] {
        let sound = |pedal: &[(usize, f64)]| {
            let old = [(1, 45.0), (2, 52.0)];
            let old = old.map(|(id, key)| [(0, start(id, key, 1.0)), (SECOND / 5, end(id))]);
            let silent = (10..10 + more).map(|id| (SECOND + 30, start(id, 72.0, 0.0)));
            let notes: Vec<_> = old.into_iter().flatten().chain(silent).collect();
            play_with_pedal(rig().set(piano::VOICES, 2), 2.5, &notes, pedal)
        };
        let change = [(0, 1.0), (SECOND, 0.0), (SECOND + 15, 1.0)];
        let differs = mean(&without(&sound(&change), &sound(&change[..2])));
        assert!(differs < -200.0, "{more}: {differs}");
    }
}

/// Pianists lift the pedal a little or slowly to thin a sound, and that is followed as it is.
#[test]
fn only_a_jump_from_down_to_up_changes_the_pedal() {
    let notes = [
        (0, start(1, 41.0, 0.7)),
        (SECOND / 2, end(1)),
        (SECOND + 40, start(2, 60.0, 0.6)),
        (2 * SECOND, end(2)),
    ];
    // A foot goes up and down, and its pedal tells some of 128 places.
    let foot = |every: usize, by: usize| {
        let up = (0..=127_u8).rev().step_by(by);
        let way: Vec<_> = up.clone().chain(up.rev()).collect();
        let places = (SECOND..).step_by(every).zip(way);
        let places = places.map(|(step, place)| (step, f64::from(place) / 127.0));
        std::iter::once((0, 1.0)).chain(places).collect::<Vec<_>>()
    };
    let to = |from: f64, up: f64, down: f64| vec![(0, from), (SECOND, up), (SECOND + 15, down)];
    for (name, pedal) in [
        ("down, half, down", to(1.0, 0.5, 1.0)),
        ("half, up, half", to(0.5, 0.0, 0.5)),
        ("half, up, down", to(0.5, 0.0, 1.0)),
        ("not quite down", to(0.85, 0.0, 0.85)),
        ("not quite up", to(1.0, 0.15, 1.0)),
        ("a foot in a third of a second", foot(4, 1)),
        ("a foot in 20 ms, told every 2 ms", foot(3, 12)),
    ] {
        let [whole, followed] =
            [true, false].map(|is_whole| change_pedal(with_knock, is_whole, &notes, &pedal));
        assert!(whole == followed, "{name}");
    }
}

/// The old notes go, and later ones are held as far as the pedal says.
#[test]
fn after_a_change_the_pedal_can_be_down_by_half() {
    let to = |down: f64| [(0, 1.0), (SECOND, 0.0), (SECOND + 15, down)];
    let left = |notes: &[(usize, NoteAction)], pedal: &[(usize, f64)]| {
        mean(part(&change_pedal(rig, true, notes, pedal), 2.3, 0.2))
    };
    let old = [(0, start(1, 41.0, 0.7)), (SECOND / 2, end(1))];
    let gone = left(&old, &to(0.5));

    let new = [(SECOND + 40, start(1, 41.0, 0.7)), (SECOND + 400, end(1))];
    let always = left(&new, &[(0, 0.5)]);
    let after = left(&new, &to(0.5));
    assert!((always - after).abs() < 0.1, "{always}, {after}");
    let down = left(&new, &to(1.0));
    assert!(
        always < down - 6.0 && always > gone + 12.0,
        "{gone}, {always}, {down}"
    );
}

/// The hammer damps the strings for as long as it touches them, and no longer.
#[test]
fn a_soft_strike_does_not_silence_a_loud_note() {
    let down = || with_knock().with(piano::SUSTAIN_PEDAL, Ratio(1.0));
    let loud = (0, start(1, 48.0, 0.9));
    let level = |sound: &[f64]| mean(part(sound, 1.3, 0.3));
    let alone = level(&play(down(), 1.7, &[loud]));
    let both = level(&play(down(), 1.7, &[loud, (SECOND, start(2, 48.0, 0.05))]));
    within(-9.0..-3.0, both - alone, "a loud note after a soft one");

    // Many strikes do not pile up.
    let strikes: Vec<(usize, NoteAction)> = (0..12)
        .map(|id| (id * SECOND / 4, start(id as u64, 45.0, 0.7)))
        .collect();
    let level = |sound: &[f64], from| mean(part(sound, from, 0.2));
    let many = level(&play(down(), 3.2, &strikes), 2.8);
    let one = level(&ring(down(), 0.4, 45.0, 0.7), 0.05);
    assert!((many - one).abs() < 4.0, "{many}, {one}");
}

/// Hammers of a chord arrive one by one, none too early or too late, and in the same way each time, also at half
/// the rate. At 0 they arrive with their notes.
#[test]
fn hammers_can_be_late_by_chance() {
    const LATE: f64 = 0.02;
    let arrives = |late: f64, rate: ComputingRate| {
        (0..10_u8)
            .map(|note| {
                let rig = with_knock().with(piano::LOOSE_TIMING, Seconds(late));
                let rig = rig.set(piano::COMPUTING_RATE, rate);
                let start = start(note.into(), 40.0 + 5.0 * f64::from(note), 0.8);
                let sound = play(rig, 0.1, &[(SECOND / 50, start)]);
                let first = sound.iter().position(|one| *one != 0.0);
                number(first.expect("a sound")) / f64::from(HZ)
            })
            .collect::<Vec<_>>()
    };
    let [exact, once, again] =
        [0.0, LATE, LATE].map(|late| arrives(late, ComputingRate::ByQuality));
    assert_eq!(once, again);
    let half = arrives(LATE, ComputingRate::Half);
    let differs = |(full, half): (&f64, &f64)| (full - half).abs();
    assert!(
        once.iter().zip(&half).map(differs).all(|by| by < 0.0002),
        "{half:?}"
    );
    let late: Vec<_> = once
        .iter()
        .zip(exact)
        .map(|(late, exact)| late - exact)
        .collect();
    assert!(
        late.iter().all(|late| (0.0..=LATE).contains(late)),
        "{late:?}"
    );
    let first = late.iter().copied().fold(LATE, math::min);
    let last = late.iter().copied().fold(0.0, math::max);
    assert!(last - first > 0.5 * LATE, "{late:?}");
}

/// A key that is struck again while its strings ring is damped by the hammer, and so not before that arrives. Until then
/// the hammer of a strike shortly before stays there.
#[test]
fn a_late_hammer_leaves_the_strings_alone_until_it_arrives() {
    const LAST: usize = SECOND / 2;
    let rig = |rate| {
        let rig = with_knock().with(piano::LOOSE_TIMING, Seconds(0.02));
        rig.set(piano::COMPUTING_RATE, rate)
    };
    let strike = |step, id| (step, start(id, 60.0, 0.8));
    let first = strike(0, 1);
    for rate in [ComputingRate::Whole, ComputingRate::Half] {
        for id in 2..8 {
            let last = strike(LAST, id);
            let sound = |events: &[_]| play(rig(rate), 0.6, events);
            let alone = sound(&[last]);
            let arrives = alone.iter().position(|sample| *sample != 0.0);
            let arrives = arrives.expect("a sound");
            for before in [&[first][..], &[first, strike(LAST - SECOND / 60, id + 10)]] {
                let without = sound(before);
                let with = sound(&[before, &[last]].concat());
                let mut pairs = without.iter().zip(&with);
                let differs = pairs.position(|(one, other)| (one - other).abs() > 0.0);
                let differs = differs.expect("a strike");
                // The strings follow in control steps.
                let step = 32;
                assert!(
                    differs + step > arrives,
                    "{rate:?}, {} before: {differs}, {arrives}",
                    before.len()
                );
            }
        }
    }
}

/// Notes that are played alike differ in strength, by no more than is asked, soft ones too. The strongest get no
/// stronger.
#[test]
fn notes_can_be_uneven_by_chance() {
    let levels = |off: f64, velocity: f64| {
        (0..12)
            .map(|id| {
                let rig = with_knock().with(piano::LOOSE_STRENGTH, Ratio(off));
                mean(&play(rig, 0.3, &[(0, start(id, 60.0, velocity))]))
            })
            .collect::<Vec<_>>()
    };
    for velocity in [0.05, 0.5, 1.0] {
        let exact = levels(0.0, velocity)[0];
        let [weakest, strongest] =
            [0.8, 1.2].map(|by| levels(0.0, math::min(by * velocity, 1.0))[0]);
        let uneven = levels(0.2, velocity);
        let is_within = |level: &f64| (weakest - 0.01..=strongest + 0.01).contains(level);
        assert!(uneven.iter().all(is_within), "{velocity}: {uneven:?}");
        let lowest = uneven.iter().copied().fold(exact, math::min);
        let highest = uneven.iter().copied().fold(exact, math::max);
        assert!(
            exact - lowest > 0.5 * (exact - weakest)
                && highest - exact >= 0.5 * (strongest - exact),
            "{velocity}: {uneven:?}"
        );
    }
    // Also where velocity counts for nothing.
    let even = |id| {
        let rig = with_knock().with(piano::VELOCITY, Ratio(0.0));
        let rig = rig.with(piano::LOOSE_STRENGTH, Ratio(0.3));
        mean(&play(rig, 0.3, &[(0, start(id, 60.0, 0.5))]))
    };
    assert!((even(1) - even(2)).abs() > 0.1);
}

/// A key that is up again before its hammer has arrived gives a short note, as with any quick touch, and
/// nothing of it stays.
#[test]
fn a_key_can_be_up_before_its_hammer_arrives() {
    let sound = |late: f64| {
        let rig = with_knock().with(piano::LOOSE_TIMING, Seconds(late));
        let events = (0..10_u8).flat_map(|note| {
            let (id, pitch) = (note.into(), 40.0 + 4.0 * f64::from(note));
            [(0, start(id, pitch, 0.8)), (1, end(id))]
        });
        play(rig, 4.0, &events.collect::<Vec<_>>())
    };
    let [exact, late] = [0.0, 0.02].map(sound);
    let level = |sound: &[f64], from| mean(part(sound, from, 0.1));
    assert!((level(&late, 0.03) - level(&exact, 0.03)).abs() < 3.0);
    assert!(level(&late, 1.0) < level(&late, 0.03) - 30.0);
    assert!(level(&late, 3.8) < -100.0);
}

/// Only the hammer is late. Dampers move as soon as a key or the pedal does.
#[test]
fn dampers_do_not_wait_for_a_late_hammer() {
    const UP: usize = SECOND / 4;
    let begins_to_fade = |late: f64, id: u64, by_pedal: bool| {
        let sound = |is_up: bool| {
            let rig = with_knock().with(piano::LOOSE_TIMING, Seconds(late));
            let mut notes = vec![(0, start(id, 60.0, 0.8))];
            let mut pedal = vec![(0, 0.0)];
            if by_pedal {
                notes.push((UP / 2, end(id)));
                pedal[0].1 = 1.0;
            }
            match (is_up, by_pedal) {
                (true, true) => pedal.push((UP, 0.0)),
                (true, false) => notes.push((UP, end(id))),
                (false, _) => {}
            }
            play_with_pedal(rig, 0.5, &notes, &pedal)
        };
        let [held, ended] = [false, true].map(sound);
        let mut pairs = held.iter().zip(&ended);
        let differs = pairs.position(|(one, other)| (one - other).abs() > 0.0);
        differs.expect("a damper")
    };
    for by_pedal in [false, true] {
        let exact = begins_to_fade(0.0, 1, by_pedal);
        for id in 1..6 {
            let late = begins_to_fade(0.02, id, by_pedal);
            assert!(late.abs_diff(exact) <= 32, "{by_pedal}: {late}, {exact}");
        }
    }
}

/// The first partials of the upper note of some octaves, as powers, when the lower note of them is struck, the upper one or
/// both. Each octave is held for some control steps, and the numbers of the notes begin at one of these.
struct Octaves {
    kind: Kind,
    lows: Vec<u8>,
    held: usize,
    pause: usize,
    count: usize,
}

impl Octaves {
    fn powers(&self, has: [bool; 2], late: f64, first: usize) -> Vec<Vec<f64>> {
        let every = self.held + self.pause;
        let seconds = |steps: usize| number(steps) / number(SECOND);
        let mut notes = Vec::new();
        for (place, low) in (0..).zip(self.lows.iter().copied()) {
            let from = place * every;
            for (which, note) in [low, low + 12].into_iter().enumerate() {
                if has[which] {
                    let id = (first + 2 * place + which) as u64;
                    notes.push((from, start(id, note.into(), 0.6)));
                    notes.push((from + self.held, end(id)));
                }
            }
        }
        let rig = of(self.kind)
            .with(piano::DAMPING, Ratio(1.0))
            .with(piano::LOOSE_TIMING, Seconds(late));
        let sound = sides(rig, seconds(every * self.lows.len()), &notes);
        let power = |(place, low): (usize, &u8)| {
            let levels = sound.each_ref().map(|side| {
                let long = seconds(self.held) - 0.03;
                let heard = part(side, seconds(place * every) + 0.03, math::min(long, 0.25));
                partials(heard, f64::from(*low) + 12.0, self.count)
            });
            let sum = |partial: usize| -> f64 {
                let gains = levels.iter().map(|side| math::db_to_gain(side[partial]));
                gains.map(|gain| gain * gain).sum()
            };
            (0..self.count).map(sum).collect()
        };
        self.lows.iter().enumerate().map(power).collect()
    }

    /// How loud each partial is against what both notes give by themselves, for some times that both are struck.
    fn colors(&self, late: f64, strikes: usize) -> Vec<Vec<f64>> {
        let [lower, upper] = [[true, false], [false, true]].map(|has| self.powers(has, 0.0, 0));
        let strike = |strike: usize| {
            let both = self.powers([true, true], late, 1_000 * strike);
            let alone = lower.iter().zip(&upper);
            let colors = both.iter().zip(alone).map(|(both, (lower, upper))| {
                let partials = both.iter().zip(lower.iter().zip(upper));
                partials
                    .map(|(both, (lower, upper))| 10.0 * math::log10(both / (lower + upper)))
                    .collect()
            });
            colors.collect::<Vec<_>>()
        };
        (0..strikes).flat_map(strike).collect()
    }
}

/// Notes that are struck together share partials, and the lower one must not take them from the upper one.
/// One hears that most where octaves come back at an even pace with the pedal down: as a flanger.
#[test]
fn a_lower_note_leaves_the_upper_one_its_partials() {
    const PACE: usize = SECOND / 5;
    // The interval, the partial of the upper note, how little of it is allowed, and the lower keys. Twelfths
    // lose some, and single fifths above these keys most of this partial, which is the price for the octaves.
    let octaves = [36.0, 40.0, 43.0, 47.0, 50.0, 54.0, 57.0];
    for (interval, partial, least, lows) in [
        (12.0, 1, 0.0, &octaves[..]),
        (7.0, 2, -5.0, &octaves[..4]),
        (19.0, 1, -5.0, &octaves[..]),
    ] {
        let strikes = || (0_usize..).zip(lows.iter().cycle().take(2 * lows.len()));
        let sound = |has_lower: bool| {
            let mut notes = Vec::new();
            for ((strike, low), id) in strikes().zip((1..).step_by(2)) {
                notes.push((strike * PACE, start(id, low + interval, 0.45)));
                if has_lower {
                    notes.push((strike * PACE, start(id + 1, *low, 0.45)));
                }
            }
            play_with_pedal(rig(), 3.0, &notes, &[(0, 1.0)])
        };
        let [alone, both] = [false, true].map(sound);
        for (strike, low) in strikes() {
            let level = |sound: &[f64]| {
                let from = number(strike * PACE) / number(SECOND);
                partials(part(sound, from, 0.2), low + interval, partial)[partial - 1]
            };
            let more = level(&both) - level(&alone);
            let what = format!("strike {strike}, {interval} semitones above {low}");
            within(least..10.0, more, &what);
        }
    }
}

/// With hammers as late as they usually can be, each strike has a color of its own, and it is by chance whether the upper
/// note keeps its first partial. It rarely loses most of it.
#[test]
fn late_hammers_rarely_take_the_upper_note_of_an_octave() {
    const USUAL: f64 = 0.000_5;
    for kind in KINDS {
        let octaves = Octaves {
            kind,
            lows: (31..80).step_by(2).collect(),
            held: SECOND / 5,
            pause: SECOND / 10,
            count: 1,
        };
        let colors = octaves.colors(USUAL, 6);
        let firsts = || colors.iter().map(|color| color[0]);
        let gone = firsts().filter(|level| *level < -6.0).count();
        let gone = number(gone) / number(colors.len());
        let weakest = firsts().fold(0.0, math::min);
        assert!(gone < 0.03 && weakest > -9.0, "{kind:?}: {gone}, {weakest}");
    }
}

/// The strings beside those that are struck stay as they are.
#[test]
fn a_held_neighbour_rings_on() {
    let held = (0, start(1, 60.0, 0.8));
    let level = |events: &[(usize, NoteAction)]| {
        let sound = play(rig(), 1.2, events);
        level_at(part(&sound, 0.8, 0.4), HZ, hertz(60.0, 1))
    };
    let alone = level(&[held]);
    let beside = level(&[held, (SECOND / 2, start(2, 61.0, 0.1))]);
    assert!((alone - beside).abs() < 1.0, "{alone}, {beside}");
}

/// With the pedal down, the other strings take over some of a note and keep it for longer than its own.
#[test]
fn other_strings_ring_along_with_the_pedal() {
    let sound = |pedal: f64| {
        let rig = with_knock().with(piano::SUSTAIN_PEDAL, Ratio(pedal));
        play(rig, 3.0, &[(0, start(1, 64.0, 0.8))])
    };
    let [alone, with] = [0.0, 1.0].map(sound);
    let others = without(&with, &alone);
    // How far they are behind the note itself. They swing against it as well as with it, so the sum of
    // both can be louder or not.
    let behind = |from| mean(part(&alone, from, 0.4)) - mean(part(&others, from, 0.4));
    within(10.0..32.0, behind(0.1), "the other strings at first");
    assert!(
        behind(2.5) < behind(0.1) - 6.0,
        "{}, {}",
        behind(0.1),
        behind(2.5)
    );
}

/// They are strings of the same piano, so they are tuned with it and ring for as long as its notes do.
#[test]
fn the_other_strings_go_with_the_piano() {
    // How loud they are against the note itself, at first and later.
    let others = |set: fn(Rig<f64>) -> Rig<f64>| {
        let [alone, with] = [0.0, 1.0].map(|pedal| {
            let rig = set(in_one_place(rig()).with(piano::SUSTAIN_PEDAL, Ratio(pedal)));
            ring(rig, 1.5, 84.0, 0.8)
        });
        let others = without(&with, &alone);
        [0.1, 1.1].map(|from| mean(part(&others, from, 0.4)) - mean(part(&alone, from, 0.4)))
    };
    let [usual, _] = others(|rig| rig);
    let [tuned, _] = others(|rig| rig.with(piano::TUNING, Semitones(0.4)));
    let [wide, _] = others(|rig| rig.with(piano::STRETCH, Semitones(0.3)));
    for other in [tuned, wide] {
        assert!((other - usual).abs() < 2.0, "{usual}, {other}");
    }
    let [_, later] = others(|rig| rig.with(piano::DECAY, Plain(0.2)));
    assert!(later < -10.0, "{later}");
}

/// Strings that ring along have no place above half the sample rate. There they would sound at another pitch.
#[test]
fn strings_beyond_the_sample_rate_do_not_ring_along() {
    let left = |hz: u32, key| {
        let rig = at_rate::<f64>(hz)
            .with(piano::TUNING, Semitones(24.0))
            .with(piano::DAMPING, Ratio(1.0));
        let at = |seconds: f64| whole(seconds * f64::from(hz));
        let steps = at(1.0) / rig.step();
        let notes = [(0, start(1, key, 0.8)), (at(0.1), end(1))];
        let heard = rig.steps(steps).play(notes).run(&[]);
        mean(&heard.sound[0][at(0.6)..at(0.9)])
    };
    for key in [43.5, 44.33, 45.5] {
        let [low, usual] = [8_000, HZ].map(|hz| left(hz, key));
        assert!(low < usual + 6.0, "{key}: {low}, {usual}");
    }
}

/// One can turn them up and down alone, also while they ring, and down to nothing.
#[test]
fn the_other_strings_have_a_level() {
    let held = [(0, start(1, 64.0, 0.8))];
    let sound = |level: f64| {
        let rig = with_knock()
            .with(piano::SUSTAIN_PEDAL, Ratio(1.0))
            .with(piano::RINGING_ALONG, Decibels(level));
        play(rig, 1.0, &held)
    };
    let none = sound(f64::NEG_INFINITY);
    let [usual, more] = [0.0, 13.0].map(|level| mean(&without(&sound(level), &none)));
    within(12.9..13.1, more - usual, "how much louder they are");

    let rig = with_knock().with(piano::SUSTAIN_PEDAL, Ratio(1.0));
    let turned = rig.steps(SECOND).run_with(&[], |step, time, control| {
        if step == 0 {
            control.send_note(NODE, time, held[0].1).expect("room");
        } else if step == SECOND / 2 {
            let nothing = Decibels(f64::NEG_INFINITY);
            let sent = control.send_value(NODE, piano::RINGING_ALONG, time, nothing);
            sent.expect("room");
        }
    });
    let left = without(&mono(&turned.sound), &none);
    let level = |from| mean(part(&left, from, 0.1));
    let (before, after) = (level(0.4), level(0.8));
    assert!(before > -60.0 && after < -100.0, "{before}, {after}");
}

/// When there are too many notes, one hardly hears which one is gone.
#[test]
fn the_quietest_note_gives_way() {
    let rig = rig()
        .set(piano::VOICES, 2_u32)
        .with(piano::SUSTAIN_PEDAL, Ratio(1.0));
    let events = [
        (0, start(1, 60.0, 0.9)),
        (0, start(2, 67.0, 0.1)),
        (SECOND / 4, end(1)),
        (SECOND / 4, end(2)),
        (SECOND / 2, start(3, 41.0, 0.1)),
    ];
    let sound = play(rig, 1.5, &events);
    let level = |pitch| level_at(part(&sound, 0.9, 0.5), HZ, hertz(pitch, 1));
    assert!(level(60.0) > level(67.0) + 25.0);
}

/// When there are too many notes, the end of the quietest one that fades is computed at once. Its timbre may be on its way
/// then, and its partials must not grow beyond where that leads.
#[test]
fn a_note_that_is_cut_short_does_not_grow() {
    // The timbre moves for some milliseconds from here on.
    const MOVES: usize = 1_280;
    const FLOOD: usize = MOVES + 160;
    let loudest = |silent: usize| {
        let timbre = |id, to| change(id, NoteChange::Timbre(amount(to)));
        let low = (1..=5).flat_map(|id| {
            [
                (0, start(id, 21.0, 1.0)),
                (0, timbre(id, 0.0)),
                (MOVES, timbre(id, 1.0)),
            ]
        });
        // They cannot be heard themselves. Five of them leave the others time to fade.
        let silent =
            (0..silent).map(|place| (FLOOD + place / 5, start(10 + place as u64, 12.0, 0.0)));
        let mut notes: Vec<_> = low.chain(silent).collect();
        notes.sort_by_key(|(sample, _)| *sample);
        let rig = with_knock().set(piano::VOICES, 5).steps(60);
        let heard = rig.play(notes).run(&[]);
        let after = heard.sound[0][FLOOD..].iter();
        after.fold(0.0, |most, one| math::max(most, one.abs()))
    };
    let [fading, flooded] = [5, 10].map(loudest);
    assert!(
        fading > 0.0 && flooded < 1.01 * fading,
        "{fading}, {flooded}"
    );
}

/// No key sticks out, and two full hands do not clip.
#[test]
fn keys_are_even_and_chords_leave_room() {
    let keys = each_key(0.8, SECOND / 5);
    let levels: Vec<_> = keys
        .iter()
        .map(|(_, sound)| mean(part(&both(sound), 0.0, 0.2)))
        .collect();
    for near in levels.windows(3) {
        let usual = f64::midpoint(near[0], near[2]);
        assert!((near[1] - usual).abs() < 3.0, "{levels:?}");
    }
    let chord = [36.0, 43.0, 48.0, 52.0, 55.0, 60.0, 64.0, 67.0, 72.0, 76.0];
    let chord: Vec<_> = (0..)
        .zip(chord)
        .map(|(id, pitch)| (0, start(id, pitch, 0.9)))
        .collect();
    let peak = sides(with_knock(), 0.3, &chord)
        .iter()
        .flatten()
        .fold(0.0, |peak, one| math::max(peak, one.abs()));
    within(-14.0..0.0, db(peak), "the peak of two full hands");
}

const PLACES: [Microphone; 6] = [
    Microphone::Hammers,
    Microphone::Strings,
    Microphone::Player,
    Microphone::Crook,
    Microphone::Behind,
    Microphone::Front,
];

/// Each place at each kind of piano.
fn everywhere() -> impl Iterator<Item = (Kind, Microphone)> {
    let kinds = KINDS.into_iter();
    kinds.flat_map(|kind| PLACES.map(|place| (kind, place)))
}

/// Keys in turn, from one on, as loud as each is at each ear against those beside it, in decibels.
fn stick_out(rig: Rig<f64>, first: u8, count: u8, velocity: f64) -> Vec<(u8, f64)> {
    const HELD: usize = SECOND / 5;
    const EVERY: usize = SECOND / 4;
    let notes = (0..count).flat_map(|index| {
        let from = EVERY * usize::from(index);
        let id = index.into();
        [
            (from, start(id, f64::from(first + index), velocity)),
            (from + HELD, end(id)),
        ]
    });
    let rig = rig.with(piano::DAMPING, Ratio(1.0));
    let long = 0.25 * f64::from(count);
    let sound = sides(rig, long, &notes.collect::<Vec<_>>());
    let side = |side: &Vec<f64>| {
        let level = |index: u8| mean(part(side, 0.25 * f64::from(index), 0.2));
        let levels: Vec<_> = (0..count).map(level).collect();
        let near = levels.windows(3);
        let sticks_out = near.map(|near| near[1] - f64::midpoint(near[0], near[2]));
        (first + 1..).zip(sticks_out).collect::<Vec<_>>()
    };
    sound.iter().flat_map(side).collect()
}

/// High keys have few partials. One of them that a place hears badly must not make its key much softer than those beside
/// it, nor one that it hears well much louder. Soft notes have few partials as well, further down.
#[test]
fn keys_are_even_in_every_place() {
    for (kind, place) in everywhere() {
        let rig = || of(kind).with(piano::MICROPHONES, place);
        let high = |rig| stick_out(rig, 60, 48, 0.6);
        let eights = rig()
            .with(piano::PATTERN, Ratio(1.0))
            .with(piano::ANGLE, Degrees(90.0));
        let mut cases = vec![
            ("soft", 2.6, stick_out(rig(), 48, 48, 0.05)),
            ("figures of eight", 2.0, high(eights)),
        ];
        // What distance and omnis do hardly depends on the place.
        let only = match kind {
            Kind::Grand => Microphone::Strings,
            Kind::TallUpright => Microphone::Crook,
            _ => Microphone::Player,
        };
        if place == only {
            let away = |distance| high(rig().with(piano::DISTANCE, Plain(distance)));
            cases.push(("close", 2.0, away(0.8)));
            cases.push(("far", 2.0, away(4.0)));
            cases.push(("omnis", 2.0, high(omnis(rig(), 1.0))));
        }
        for (what, most, keys) in cases {
            for (key, sticks_out) in keys {
                assert!(
                    sticks_out.abs() < most,
                    "{kind:?}, {place:?}, {what}, key {key}: {sticks_out}"
                );
            }
        }
    }
}

/// A melody that leaps by octaves over slow chords, with the pedal down all the time, so that all of it rings on. Somebody
/// who listens with headphones hears each side alone, and none of them may swallow notes or shout them.
#[test]
fn a_melody_with_pedal_is_even_at_each_ear() {
    const LOWER: [u8; 14] = [62, 65, 69, 67, 65, 64, 62, 69, 70, 67, 64, 65, 61, 62];
    const CHORDS: [[u8; 3]; 4] = [[38, 45, 50], [43, 50, 55], [45, 49, 52], [38, 45, 53]];
    const EVERY: usize = SECOND / 4;
    let melody: Vec<u8> = LOWER.into_iter().flat_map(|key| [key, key + 12]).collect();
    let chords = (0..).zip(CHORDS).flat_map(|(place, chord)| {
        chord.map(|key| {
            (
                8 * EVERY * place,
                start(u64::from(key) + 1_000, key.into(), 0.4),
            )
        })
    });
    let notes = (0..).zip(&melody).flat_map(|(place, key)| {
        let (from, id) = (EVERY * place, place as u64);
        [
            (from, start(id, f64::from(*key), 0.6)),
            (from + EVERY * 9 / 10, end(id)),
        ]
    });
    let notes: Vec<_> = chords.chain(notes).collect();
    for kind in KINDS {
        for (pair, rig) in [("crossed", of(kind)), ("wide", omnis(of(kind), 1.0))] {
            let rig = rig.with(piano::SUSTAIN_PEDAL, Ratio(1.0));
            let sound = sides(rig, number(melody.len()) / 4.0, &notes);
            for (side, sound) in ["left", "right"].into_iter().zip(&sound) {
                let level = |(place, key): (usize, &u8)| {
                    let note = part(sound, number(place) / 4.0 + 0.01, 0.18);
                    let partials = partials(note, f64::from(*key), 6);
                    let power = partials.iter().map(|level| math::db_to_gain(2.0 * level));
                    (*key, 10.0 * math::log10(power.sum::<f64>()))
                };
                let levels: Vec<_> = melody.iter().enumerate().map(level).collect();
                let uneven = from_a_line(&levels);
                assert!(
                    uneven < 1.5,
                    "{kind:?}, {pair}, {side}: {uneven} dB, {levels:?}"
                );
            }
        }
    }
}

/// How far levels of keys lie from a straight line over the keyboard, as a standard deviation.
fn from_a_line(levels: &[(u8, f64)]) -> f64 {
    let count = number(levels.len());
    let points = || levels.iter().map(|(key, level)| (f64::from(*key), *level));
    let middle = points().map(|(key, _)| key).sum::<f64>() / count;
    let mean = points().map(|(_, level)| level).sum::<f64>() / count;
    let rises = points()
        .map(|(key, level)| (key - middle) * (level - mean))
        .sum::<f64>()
        / points()
            .map(|(key, _)| (key - middle) * (key - middle))
            .sum::<f64>();
    let off = points().map(|(key, level)| level - mean - rises * (key - middle));
    (off.map(|off| off * off).sum::<f64>() / count).sqrt()
}

/// How much each key, or each second one, loses in mono against the power of both sides, in decibels, the most first.
fn lost_in_mono(rig: Rig<f64>, step: usize) -> Vec<f64> {
    const EVERY: usize = SECOND / 4;
    let keys = 76 / step;
    let notes = (0..keys).flat_map(|index| {
        let (from, id) = (EVERY * index, index as u64);
        [
            (from, start(id, 28.0 + number(step * index), 0.6)),
            (from + EVERY * 4 / 5, end(id)),
        ]
    });
    let rig = rig.with(piano::DAMPING, Ratio(1.0));
    let sound = sides(rig, number(keys) / 4.0, &notes.collect::<Vec<_>>());
    let lost = (0..keys).map(|index| {
        let note = sound
            .each_ref()
            .map(|side| part(side, number(index) / 4.0, 0.2).to_vec());
        mean(&both(&note)) - mean(&mono(&note))
    });
    let mut lost: Vec<_> = lost.collect();
    lost.sort_by(|one, other| other.total_cmp(one));
    lost
}

/// Two crossed microphones are in one point, so nothing of a key cancels where both sides are added up.
#[test]
fn a_crossed_pair_keeps_every_key_in_mono() {
    for (kind, place) in everywhere() {
        let lost = lost_in_mono(of(kind).with(piano::MICROPHONES, place), 2);
        let (most, one_in_ten) = (lost[0], lost[lost.len() / 10]);
        assert!(
            most < 3.0 && one_in_ten < 1.0,
            "{kind:?}, {place:?}: {most}, {one_in_ten}"
        );
    }
}

/// Between two microphones that are apart, sound takes time, so a wide pair loses something in mono, as real ones do. But
/// few keys lose much of it, and none is gone.
#[test]
fn a_wide_pair_loses_little_of_most_keys_in_mono() {
    for kind in KINDS {
        let lost = lost_in_mono(omnis(of(kind), 1.0), 1);
        let (most, typical) = (lost[0], lost[lost.len() / 2]);
        let one_in_ten = lost[lost.len() / 10];
        assert!(
            most < 15.0 && one_in_ten < 9.0 && typical < 2.5,
            "{kind:?}: {most}, {one_in_ten}, {typical}"
        );
    }
}

/// A piano that is tuned to another pitch is still an even one. Its soundboard goes along.
#[test]
fn keys_stay_even_in_another_tuning() {
    for kind in KINDS {
        for tuning in [-0.49, -0.32, 0.2] {
            let rig = of(kind).with(piano::TUNING, Semitones(tuning));
            for (key, sticks_out) in stick_out(rig, 60, 48, 0.6) {
                assert!(
                    sticks_out.abs() < 5.0,
                    "{kind:?}, {tuning}, key {key}: {sticks_out}"
                );
            }
        }
    }
}

/// A held note in a piano whose tuning moves at some steps.
fn while_tuning(kind: Kind, key: f64, from: f64, moves: &[(usize, f64)]) -> Vec<f64> {
    let rig = of(kind).with(piano::TUNING, Semitones(from));
    let rig = rig.with(piano::DECAY, Plain(4.0));
    let heard = rig.steps(3 * SECOND).run_with(&[], |step, time, control| {
        if step == 0 {
            let sent = control.send_note(NODE, time, start(1, key, 0.8));
            sent.expect("room");
        }
        for (_, to) in moves.iter().filter(|(at, _)| *at == step) {
            let sent = control.send_value(NODE, piano::TUNING, time, Semitones(*to));
            sent.expect("room");
        }
    });
    both(&heard.sound.try_into().expect("stereo"))
}

/// Notes that ring keep their level while the tuning moves, also where it gets closer to the next key than to theirs.
#[test]
fn ringing_notes_go_along_with_the_tuning() {
    let step = [(SECOND / 2, 0.51)];
    let glide: Vec<_> = (0..=2 * SECOND)
        .map(|at| (SECOND / 2 + at, number(at) / number(SECOND)))
        .collect();
    // High notes swell and fade, and on a long way the pace of that goes along with their pitch.
    let cases = [
        (0.49, &step[..], &[54.0, 69.0, 84.0, 96.0, 102.0][..], 1.0),
        (0.0, &glide[..], &[54.0, 69.0][..], 3.0),
    ];
    for (kind, (from, moves, keys, most)) in KINDS
        .into_iter()
        .flat_map(|kind| cases.map(|case| (kind, case)))
    {
        for key in keys {
            let [stays, goes] = [&[][..], moves].map(|moves| while_tuning(kind, *key, from, moves));
            for from in (5..28).map(|tenth| 0.1 * f64::from(tenth)) {
                let [stays, goes] = [&stays, &goes].map(|sound| mean(part(sound, from, 0.1)));
                assert!(
                    (goes - stays).abs() < most,
                    "{kind:?}, key {key} from {from}: {stays}, {goes}"
                );
            }
        }
    }
}

/// A note is struck after the tuning has gone far away. If the piano has been silent, or if the tuning has jumped there by
/// whole keys, it sounds as if it had always been tuned like that. If notes ring all the way, nothing runs away.
#[test]
fn a_piano_can_be_tuned_far_away() {
    const ARRIVES: usize = 2 * SECOND;
    const AGAIN: usize = 4 * SECOND;
    let play = |from: f64, to: f64, glides: bool, rings_on: bool| {
        let rig = rig().with(piano::TUNING, Semitones(from));
        let rig = rig.with(piano::DAMPING, Ratio(1.0));
        let heard = rig.steps(5 * SECOND).run_with(&[], |step, time, control| {
            let notes = [
                (0, start(1, 60.0, 0.8)),
                (if rings_on { AGAIN } else { ARRIVES }, end(1)),
                (AGAIN, start(2, 67.0, 0.8)),
            ];
            for (_, action) in notes.into_iter().filter(|(at, _)| *at == step) {
                control.send_note(NODE, time, action).expect("room");
            }
            if step == ARRIVES || (glides && step < ARRIVES) {
                let tuning = from + (to - from) * number(step) / number(ARRIVES);
                let sent = control.send_value(NODE, piano::TUNING, time, Semitones(tuning));
                sent.expect("room");
            }
        });
        both(&heard.sound.try_into().expect("stereo"))
    };
    let again = |sound: &[f64]| mean(part(sound, 4.0, 0.5));
    for to in [12.0, 24.0] {
        let there = again(&play(to, to, false, false));
        for (glides, rings_on) in [(true, false), (false, false), (false, true)] {
            let differs = again(&play(0.0, to, glides, rings_on)) - there;
            assert!(differs.abs() < 0.1, "{to}, {glides}, {rings_on}: {differs}");
        }
    }
    let loudest = |sound: &[f64]| sound.iter().copied().fold(0.0, math::max);
    let usual = loudest(&play(0.0, 0.0, false, true));
    for to in [-24.0, 24.0] {
        let glides = loudest(&play(0.0, to, true, true));
        assert!(glides < 1.5 * usual, "{to}: {glides}, {usual}");
    }
}

/// A note that begins right after microphones have jumped is as loud as the soundboard is heard by then, which is still
/// much as it was before.
#[test]
fn a_note_after_a_jump_of_the_microphones_is_as_loud_as_before() {
    let level = |key: f64, jumps: bool| {
        let rig = of(Kind::SmallUpright).with(piano::MICROPHONES, Microphone::Front);
        let heard = rig.steps(SECOND / 3).run_with(&[], |step, time, control| {
            // Another note keeps the piano awake. If it rests, microphones are there at once.
            let sent = match step {
                0 => control.send_note(NODE, time, start(1, 21.0, 0.05)),
                100 if jumps => {
                    control.send_value(NODE, piano::MICROPHONES, time, Microphone::Hammers)
                }
                115 => control.send_note(NODE, time, start(2, key, 0.7)),
                _ => return,
            };
            sent.expect("room");
        });
        let sound = both(&heard.sound.try_into().expect("stereo"));
        mean(part(&sound, 0.077, 0.05))
    };
    for key in [60.0, 72.0, 84.0, 91.0, 94.0, 98.0, 102.0] {
        let [stays, jumps] = [false, true].map(|jumps| level(key, jumps));
        assert!((stays - jumps).abs() < 2.0, "key {key}: {stays}, {jumps}");
    }
}

/// What is heard of a note goes along with the microphones, without a leap, until it is as if they had always been there.
#[test]
fn a_held_note_follows_the_microphones() {
    for key in [48.0, 67.0, 88.0] {
        let [stays, moves, there] = [
            [Microphone::Strings, Microphone::Strings],
            [Microphone::Strings, Microphone::Crook],
            [Microphone::Crook, Microphone::Crook],
        ]
        .map(|[begin, end]| {
            let rig = omnis(of(Kind::Grand), 1.0).with(piano::MICROPHONES, begin);
            let rig = rig.with(piano::DECAY, Plain(4.0));
            let heard = rig.steps(4 * SECOND).run_with(&[], |step, time, control| {
                let sent = match step {
                    0 => control.send_note(NODE, time, start(1, key, 0.7)),
                    100 => control.send_value(NODE, piano::MICROPHONES, time, end),
                    _ => return,
                };
                sent.expect("room");
            });
            heard.sound
        });
        for side in [0, 1] {
            // How far it is from another sound, which includes how late it is.
            let from = |other: &[Vec<f64>], begin, long| {
                let [moves, other] = [&moves, other].map(|sound| part(&sound[side], begin, long));
                mean(&without(moves, other)) - mean(other)
            };
            let begins = from(&stays, 0.067, 0.01);
            assert!(begins < -40.0, "key {key}, it leaps: {begins}");
            let ends = from(&there, 3.7, 0.3);
            assert!(ends < -40.0, "key {key}, in the end: {ends}");
        }
    }
}

/// Every third key at once, as a pair of microphones hears it somewhere.
fn many_keys(rig: Rig<f64>, place: Microphone) -> [Vec<f64>; 2] {
    let keys = (0_u8..29).map(|place| (0, start(place.into(), f64::from(24 + 3 * place), 0.6)));
    let rig = rig.with(piano::MICROPHONES, place);
    sides(rig, 0.6, &keys.collect::<Vec<_>>())
}

/// Two sounds that have nothing to do with each other lose 3 dB in mono. Microphones that stand apart lose more in some
/// regions, but none is gone, as it would be if both heard all tones of it against each other.
#[test]
fn no_region_is_lost_in_mono() {
    for (kind, place) in everywhere() {
        let sound = many_keys(omnis(with_knock(), 1.0).set(piano::KIND, kind), place);
        for hertz in (0..26).map(|third| 90.0 * math::exp2(f64::from(third) / 4.0)) {
            let band = |mut sound: Vec<f64>| {
                for _ in 0..3 {
                    cut(&mut sound, FilterKind::LowCut, hertz / math::exp2(0.125));
                    cut(&mut sound, FilterKind::HighCut, hertz * math::exp2(0.125));
                }
                sound
            };
            let sides = sound.clone().map(band);
            let lost = mean(&both(&sides)) - mean(&mono(&sides));
            assert!(lost < 8.5, "{kind:?}, {place:?} around {hertz} Hz: {lost}");
        }
    }
}

/// As a whole the piano leans to no side, wherever the microphones are, and nor does the octave in its middle.
#[test]
fn the_piano_stands_in_the_middle() {
    let keys = (54_u8..66).map(|key| (0, start(key.into(), key.into(), 0.6)));
    let sound = sides(with_knock(), 0.6, &keys.collect::<Vec<_>>());
    let [left, right] = sound.map(|side| mean(&side));
    // So few keys lean a little more than all of them, by which tones of the soundboard are beside their partials.
    assert!(
        (left - right).abs() < 1.5,
        "around middle C: {left}, {right}"
    );
    for (kind, place) in everywhere() {
        let [left, right] =
            many_keys(with_knock().set(piano::KIND, kind), place).map(|side| mean(&side));
        let is_usual = kind == Kind::Grand && place == Microphone::Strings;
        let most = if is_usual { 1.5 } else { 2.0 };
        assert!(
            (left - right).abs() < most,
            "{kind:?}, {place:?}: {left}, {right}"
        );
    }
}

/// What comes from the strings themselves is there before the soundboard answers, and gives the attack its edge from
/// close by.
#[test]
fn the_strings_are_heard_beside_the_soundboard() {
    let first = |place, distance| {
        let rig = in_one_place(with_knock()).with(piano::MICROPHONES, place);
        let sound = ring(rig.with(piano::DISTANCE, Plain(distance)), 0.3, 84.0, 0.6);
        mean(part(&sound, 0.0, 0.000_15)) - mean(&sound)
    };
    let near = first(Microphone::Hammers, 0.5);
    let usual = first(Microphone::Hammers, 2.0);
    let far = first(Microphone::Front, 1.0);
    assert!(
        near > usual + 5.0 && usual > far + 4.0,
        "{near}, {usual}, {far}"
    );
}

/// Without its panels, an upright is brighter for whoever is in front of it, and no louder in the lows. Behind it nothing
/// changes and over its top next to nothing, and a grand has no panels.
#[test]
fn an_upright_without_panels_is_brighter() {
    let chord = [40.0, 52.0, 59.0, 64.0, 67.0, 76.0].into_iter().zip(1..);
    let notes: Vec<_> = chord.map(|(key, id)| (0, start(id, key, 0.8))).collect();
    let heard = |kind, place, panels| {
        let rig = with_knock()
            .set(piano::KIND, kind)
            .set(piano::PANELS, panels);
        sides(rig.with(piano::MICROPHONES, place), 0.6, &notes)
    };
    let bands = |sound: &[Vec<f64>; 2]| {
        [FilterKind::HighCut, FilterKind::LowCut].map(|kind| {
            let mut sound = both(sound);
            for _ in 0..3 {
                cut(
                    &mut sound,
                    kind,
                    if kind == FilterKind::LowCut {
                        2_000.0
                    } else {
                        300.0
                    },
                );
            }
            mean(&sound)
        })
    };
    for kind in [Kind::TallUpright, Kind::SmallUpright] {
        let at = |place| [Panels::On, Panels::Off].map(|panels| heard(kind, place, panels));
        for place in [Microphone::Player, Microphone::Strings] {
            let [closed, open] = at(place).map(|sound| bands(&sound));
            let [lows, highs] = [open[0] - closed[0], open[1] - closed[1]];
            assert!(
                lows.abs() < 1.5 && highs > 2.0,
                "{kind:?}, {place:?}: {lows}, {highs}"
            );
        }
        let [closed, open] = at(Microphone::Hammers).map(|sound| bands(&sound));
        within(-0.5..1.0, open[1] - closed[1], "over the top");
        let [closed, open] = at(Microphone::Behind);
        assert_eq!(closed, open);
    }
    let [closed, open] =
        [Panels::On, Panels::Off].map(|panels| heard(Kind::Grand, Microphone::Player, panels));
    assert_eq!(closed, open);
}

/// How much brighter it is can be chosen, down to as dark as with panels. A note that rings goes along without a leap, until
/// it is as if that had always been so.
#[test]
fn brightness_without_panels_can_move() {
    let off = |kind, place| {
        let rig = of(kind).set(piano::PANELS, Panels::Off);
        rig.with(piano::MICROPHONES, place)
    };
    let heard = |rig: Rig<f64>, [begin, end]: [f64; 2], key| {
        let rig = rig
            .with(piano::BRIGHTNESS_WITHOUT_PANELS, Decibels(begin))
            .with(piano::DECAY, Plain(4.0));
        let heard = rig.steps(3 * SECOND).run_with(&[], |step, time, control| {
            let sent = match step {
                0 => control.send_note(NODE, time, start(1, key, 0.7)),
                100 => {
                    control.send_value(NODE, piano::BRIGHTNESS_WITHOUT_PANELS, time, Decibels(end))
                }
                _ => return,
            };
            sent.expect("room");
        });
        heard.sound
    };
    for key in [48.0, 67.0, 88.0] {
        let player = |strengths| heard(off(Kind::SmallUpright, Microphone::Player), strengths, key);
        let [dark, moves, bright] = [[0.0, 0.0], [0.0, 12.0], [12.0, 12.0]].map(player);
        for side in [0, 1] {
            let from = |other: &[Vec<f64>], begin, long| {
                let [moves, other] = [&moves, other].map(|sound| part(&sound[side], begin, long));
                mean(&without(moves, other)) - mean(other)
            };
            let begins = from(&dark, 0.067, 0.01);
            assert!(begins < -40.0, "key {key}, it leaps: {begins}");
            let ends = from(&bright, 2.7, 0.3);
            assert!(ends < -40.0, "key {key}, in the end: {ends}");
        }
        let highs = [dark, player([6.0, 6.0]), bright].map(|sound| {
            let mut sound = both(&sound.try_into().expect("stereo"));
            cut(&mut sound, FilterKind::LowCut, 2_000.0);
            mean(&sound)
        });
        assert!(
            highs[0] + 1.0 < highs[1] && highs[1] + 1.0 < highs[2],
            "key {key}: {highs:?}"
        );
    }
    let with_panels = of(Kind::SmallUpright).with(piano::MICROPHONES, Microphone::Player);
    let notes = [(0, start(1, 67.0, 0.7))];
    let none = off(Kind::SmallUpright, Microphone::Player)
        .with(piano::BRIGHTNESS_WITHOUT_PANELS, Decibels(0.0));
    assert_eq!(sides(with_panels, 0.5, &notes), sides(none, 0.5, &notes));
    let behind = |strengths| heard(off(Kind::SmallUpright, Microphone::Behind), strengths, 67.0);
    assert_eq!(behind([0.0, 0.0]), behind([0.0, 12.0]));
}

/// Microphones that are further apart hear more of a difference, in every place.
#[test]
fn more_spread_is_wider() {
    let chord = [40.0, 52.0, 59.0, 64.0, 67.0, 76.0].into_iter().zip(1..);
    let notes: Vec<_> = chord.map(|(key, id)| (0, start(id, key, 0.8))).collect();
    let wide = |place, spread| {
        let rig = with_knock().with(piano::MICROPHONES, place);
        let [left, right] = sides(omnis(rig, spread), 0.6, &notes);
        let differs = left.iter().zip(&right).map(|(left, right)| left - right);
        mean(&differs.collect::<Vec<_>>()) - mean(&both(&[left, right]))
    };
    for place in PLACES {
        let [close, usual, far] = [0.1, 0.5, 2.0].map(|spread| wide(place, spread));
        assert!(
            usual > close + 4.0 && far > usual,
            "{place:?}: {close}, {usual}, {far}"
        );
    }
}

/// Highs come from the place of a key, so they are louder where the microphones are closer to it.
#[test]
fn microphones_favor_the_keys_that_they_are_moved_to() {
    let highs = |key: f64, moved: [f64; 2]| {
        let [across, along] = moved.map(Plain);
        let rig = with_knock()
            .with(piano::TO_THE_TREBLE, across)
            .with(piano::ALONG_THE_STRINGS, along);
        let mut sound = both(&sides(rig, 0.3, &[(0, start(1, key, 0.7))]));
        for _ in 0..2 {
            cut(&mut sound, FilterKind::LowCut, 2_000.0);
        }
        mean(&sound)
    };
    // How much more there is of a key against another one.
    let favors = |[one, other]: [f64; 2], moved| highs(one, moved) - highs(other, moved);
    let treble = [96.0, 41.0];
    let [left, right] = [-0.9, 0.9].map(|across| favors(treble, [across, 0.0]));
    assert!(right > left + 2.0, "to the treble: {left}, {right}");
    // The long strings of low keys pull at the bridge far from the hammers.
    let bass = [24.0, 84.0];
    let [here, there] = [-0.4, 0.8].map(|along| favors(bass, [0.0, along]));
    assert!(there > here + 3.0, "along the strings: {here}, {there}");
}

/// A second pair hears the piano as it would alone, only later than the closer one. The first one stays as it is.
#[test]
fn a_second_pair_has_its_own_place_and_output() {
    let run = |rig: Rig<f64>| {
        rig.steps(SECOND / 2)
            .play([(0, start(1, 57.0, 0.7))])
            .run(&[])
            .sound
    };
    let both = run(with_knock()
        .set(piano::PAIRS, 2)
        .with(piano::LINED_UP, false)
        .with(piano::TO_THE_TREBLE.at(1), Plain(0.2))
        .with(piano::ALONG_THE_STRINGS.at(1), Plain(-0.3))
        .with(piano::DISTANCE.at(1), Plain(0.8))
        .with(piano::SPREAD.at(1), Plain(1.4)));
    let near = run(with_knock());
    let far = run(with_knock()
        .with(piano::MICROPHONES, Microphone::Front)
        .with(piano::TO_THE_TREBLE, Plain(0.2))
        .with(piano::ALONG_THE_STRINGS, Plain(-0.3))
        .with(piano::DISTANCE, Plain(0.8))
        .with(piano::SPREAD, Plain(1.4)));
    assert_eq!(both[..2], near[..]);
    let begins = |sound: &[f64]| sound.iter().position(|one| *one != 0.0).expect("a sound");
    let later = begins(&both[2]) - begins(&far[0]);
    // It is about three meters further away.
    within(
        0.005..0.011,
        number(later) / f64::from(HZ),
        "how much later",
    );
    for (both, far) in both[2..].iter().zip(&far) {
        assert_eq!(both[later..], far[..far.len() - later]);
    }
}

/// A delay that turns back on its way stands still for a moment, between two samples. A leap to the next one is a crack.
#[test]
fn a_pair_that_turns_back_does_not_crack() {
    let highs = |back: usize| {
        let rig = with_knock().set(piano::PAIRS, 2).steps(SECOND);
        let heard = rig.run_with(&[], |step, time, control| {
            if step == 0 {
                let note = start(1, 72.0, 0.7);
                control.send_note(NODE, time, note).expect("room");
            }
            for (at, is_lined_up) in [(SECOND / 2, false), (SECOND / 2 + back, true)] {
                if step == at {
                    let sent = control.send_value(NODE, piano::LINED_UP, time, is_lined_up);
                    sent.expect("room");
                }
            }
        });
        let mut late = part(&heard.sound[2], 0.4, 0.6).to_vec();
        for _ in 0..4 {
            cut(&mut late, FilterKind::LowCut, 12_000.0);
        }
        let late = &late[4_800..];
        db(late
            .iter()
            .fold(0.0, |peak, one| math::max(peak, one.abs())))
    };
    for back in [20, 60, 317] {
        let highs = highs(back);
        assert!(highs < -110.0, "{back}: {highs}");
    }
}

/// Of two sounds of which one is a little later, the sum has holes at the same pitches in all notes. Lined up, the second
/// pair takes nothing from the first one, wherever it is, in stereo or in mono.
#[test]
fn two_pairs_mix_without_holes() {
    /// Some keys are enough to fill each band.
    const NOTES: usize = 16;
    /// The samples of each.
    const LONG: usize = 24_000;
    // Above these, a band is a partial or two of a single key.
    let bands = (0..10).map(|third| 100.0 * math::exp2(f64::from(third) / 3.0));
    let bands: Vec<_> = bands.collect();
    // Of each note in each band.
    let powers = |sound: &[f64]| -> Vec<Vec<f64>> {
        let band = |from: &f64| {
            let mut band = sound.to_vec();
            for _ in 0..4 {
                cut(&mut band, FilterKind::LowCut, *from);
                cut(&mut band, FilterKind::HighCut, from * math::exp2(1.0 / 3.0));
            }
            let notes = band.chunks(LONG);
            notes
                .map(|note| note.iter().map(|one| one * one).sum())
                .collect()
        };
        bands.iter().map(band).collect()
    };
    let deepest = |kind, place, is_lined_up| {
        let notes = (0..NOTES).flat_map(|note| {
            let (from, id) = (note * LONG, note as u64);
            let key = 24.0 + 5.0 * number(note);
            [(from, start(id, key, 0.6)), (from + LONG * 4 / 5, end(id))]
        });
        let rig = with_knock()
            .set(piano::KIND, kind)
            .set(piano::PAIRS, 2)
            .with(piano::LINED_UP, is_lined_up)
            .with(piano::DAMPING, Ratio(1.0))
            .with(piano::MICROPHONES.at(1), place);
        let sound = rig.steps(NOTES * SECOND / 2).play(notes).run(&[]).sound;
        let near = mono(&sound[..2]);
        let far = mono(&sound[2..]);
        // As loud as each other, where they can take most.
        let gain = math::db_to_gain(mean(&near) - mean(&far));
        let far: Vec<_> = far.iter().map(|one| gain * one).collect();
        let sum: Vec<_> = near
            .iter()
            .zip(&far)
            .map(|(one, other)| one + other)
            .collect();
        let [near, far, sum] = [near, far, sum].map(|sound| powers(&sound));
        // Each note counts as much as the others.
        let whole = |note: usize| -> f64 {
            let bands = near.iter().zip(&far);
            bands.map(|(near, far)| near[note] + far[note]).sum()
        };
        let whole: Vec<_> = (0..NOTES).map(whole).collect();
        let all = |band: &[f64]| -> f64 {
            band.iter()
                .zip(&whole)
                .map(|(note, whole)| note / whole)
                .sum()
        };
        let left = near.iter().zip(&far).zip(&sum);
        let left = left.map(|((near, far), sum)| all(sum) / (all(near) + all(far)));
        10.0 * math::log10(left.fold(1.0, math::min))
    };
    // Over the hammers of an upright, notes are heard as soon as over its strings.
    for (kind, places) in [
        (
            Kind::Grand,
            &[Microphone::Hammers, Microphone::Player, Microphone::Crook][..],
        ),
        (
            Kind::SmallUpright,
            &[Microphone::Player, Microphone::Crook][..],
        ),
    ] {
        for &place in places {
            let [lined_up, later] = [true, false].map(|is| deepest(kind, place, is));
            let which = format!("{kind:?}, {place:?}: {lined_up}, {later}");
            assert!(lined_up > -1.0 && later < -1.5, "{which}");
        }
    }
    // The usual place of a second pair is so far away that its holes are narrow.
    let front = deepest(Kind::Grand, Microphone::Front, true);
    assert!(front > -1.0, "{front}");
}

/// Two omnis in one place hear the same, wherever that is: every string, with those that ring along, and hammers that knock
/// and are late.
#[test]
fn omnis_without_a_spread_are_mono() {
    let keys = [(1, 33.0), (2, 50.0), (3, 76.0), (4, 98.0)];
    let notes = keys.map(|(id, key)| (0, start(id, key, 0.7)));
    for (kind, place) in everywhere() {
        let rig = in_one_place(with_knock()).set(piano::KIND, kind);
        let rig = rig
            .with(piano::MICROPHONES, place)
            .with(piano::SUSTAIN_PEDAL, Ratio(1.0))
            .with(piano::LOOSE_TIMING, Seconds(0.02))
            .with(piano::LOOSE_STRENGTH, Ratio(0.3));
        let [left, right] = sides(rig, 0.4, &notes);
        assert_eq!(left, right, "{kind:?}, {place:?}");
    }
}

/// The usual pair hears low keys on the left and high ones on the right. The further its microphones face away from each
/// other, the wider, and where they face the same way, it is mono.
#[test]
fn a_crossed_pair_hears_low_keys_on_the_left() {
    for kind in KINDS {
        let heard = |rig: Rig<f64>| {
            // A single key can lean by which tones of the soundboard are beside its partials.
            let low = [31.0, 34.0, 38.0].map(|key| (0, key));
            let high = [90.0, 94.0, 99.0].map(|key| (SECOND / 2, key));
            let notes = low.into_iter().chain(high).zip(0..);
            let notes = notes.map(|((from, key), id)| (from, start(id, key, 0.7)));
            let rig = rig.with(piano::DECAY, Plain(0.2));
            sides(rig, 0.8, &notes.collect::<Vec<_>>())
        };
        let leans = |sound: &[Vec<f64>; 2], from| {
            let [left, right] = sound.each_ref().map(|side| mean(part(side, from, 0.25)));
            left - right
        };
        let usual = heard(of(kind));
        let [low, high] = [0.0, 0.5].map(|from| leans(&usual, from));
        assert!(low > 1.0 && high < -0.5, "{kind:?}: {low}, {high}");
        let facing = |angle| heard(of(kind).with(piano::ANGLE, Degrees(angle)));
        let width = |[left, right]: &[Vec<f64>; 2]| {
            let differs = left.iter().zip(right).map(|(left, right)| left - right);
            mean(&differs.collect::<Vec<_>>()) - mean(&mono(&[left.clone(), right.clone()]))
        };
        let [narrow, wide] = [90.0, 180.0].map(|angle| width(&facing(angle)));
        assert!(wide > narrow + 2.0, "{kind:?}: {narrow}, {wide}");
        let [left, right] = facing(0.0);
        assert_eq!(left, right);
    }
}

/// Low keys are heard first at the left microphone, and high ones at the right one.
#[test]
fn a_key_is_heard_first_where_it_is() {
    let first = |sound: &[f64]| {
        let highest = sound
            .iter()
            .fold(0.0, |most, one| math::max(most, one.abs()));
        sound
            .iter()
            .position(|one| one.abs() > 0.02 * highest)
            .expect("a sound")
    };
    // The lowest keys of an upright have a bridge of their own, further to the right.
    for (kind, low) in [
        (Kind::Grand, 45.0),
        (Kind::TallUpright, 52.0),
        (Kind::SmallUpright, 52.0),
    ] {
        for (pitch, is_left) in [(low, true), (100.0, false)] {
            let rig = omnis(with_knock(), 1.0)
                .set(piano::KIND, kind)
                .with(piano::MICROPHONES, Microphone::Hammers);
            let sound = sides(rig, 0.3, &[(0, start(1, pitch, 0.7))]);
            let [left, right] = sound.map(|side| first(&side));
            assert_eq!(left < right, is_left, "{kind:?}, {pitch}: {left}, {right}");
        }
    }
}

/// How far the level comes back after it has fallen, at most, in the first seconds of a note.
fn comes_back(sound: &[f64], pitch: f64, seconds: f64) -> f64 {
    // About two of its waves, as less than that is no level.
    let window = math::max(0.012, 2.0 / hertz(pitch, 1));
    let levels: Vec<_> = (2..200)
        .map(|place| 0.005 * f64::from(place))
        .take_while(|from| *from < seconds)
        .map(|from| mean(part(sound, from, window)))
        .collect();
    let mut lowest = f64::INFINITY;
    let mut most = 0.0;
    let highest = levels.iter().copied().fold(-300.0, math::max);
    // Further down nobody hears it as a second strike.
    let levels = levels
        .into_iter()
        .map(|level| math::max(level, highest - 25.0));
    for level in levels
        .into_iter()
        .skip_while(|level| *level < highest - 3.0)
    {
        lowest = math::min(lowest, level);
        most = math::max(most, level - lowest);
    }
    most
}

/// A soft note has few partials. If a tone of the soundboard rings on beside one of them, the note fades
/// and comes back, as if struck twice.
#[test]
fn soft_notes_do_not_come_back() {
    for velocity in [0.15, 0.3] {
        for (key, sound) in each_key(velocity, 3 * SECOND / 5) {
            // The strings of a high key swing against each other so soon that this belongs to its
            // sound.
            let (seconds, allowed) = if key <= 72 { (0.5, 3.0) } else { (0.15, 3.5) };
            let most = comes_back(&both(&sound), key.into(), seconds);
            assert!(most < allowed, "key {key} at {velocity}: {most}");
        }
    }
}

/// The end of a single partial swells and falls, as strings that are not quite in tune do. On real grands
/// nearly all of them come back by some decibels.
#[test]
fn single_partials_beat() {
    let back = |sound: &[f64], pitch: f64, partial: usize| {
        let level = |place: i32| {
            let from = 0.4 + 0.2 * f64::from(place);
            level_at(part(sound, from, 0.4), HZ, hertz(pitch, partial))
        };
        let (mut lowest, mut most) = (f64::INFINITY, 0.0);
        for level in (0..24).map(level) {
            lowest = math::min(lowest, level);
            most = math::max(most, level - lowest);
        }
        most
    };
    let mut all = Vec::new();
    for pitch in [45.0, 52.0, 57.0, 60.0, 64.0, 69.0] {
        let sound = ring(rig(), 6.0, pitch, 0.7);
        all.extend([1, 2, 3, 4].map(|partial| back(&sound, pitch, partial)));
    }
    let beating = all.iter().filter(|most| **most > 3.0).count();
    assert!(3 * beating > 2 * all.len(), "{all:?}");
}

/// The strings of a key take the sound from each other and keep it, so its upper partials do not just
/// die away. A single string would be dull after two seconds.
#[test]
fn upper_partials_sing_on() {
    let falls = [60.0, 64.0, 66.0, 69.0, 72.0].map(|pitch| {
        let sound = ring(rig(), 2.8, pitch, 0.7);
        let levels = |from| partials(part(&sound, from, 0.4), pitch, 6);
        let falls = levels(0.0).into_iter().zip(levels(2.4)).skip(4);
        falls.map(|(early, late)| early - late).sum::<f64>() / 2.0
    });
    let mean = falls.iter().sum::<f64>() / number(falls.len());
    within(18.0..33.0, mean, "how far they fall in that time");
}

/// The lowest notes growl with partials up to three kilohertz, and are muffled without the last of them.
/// The wire around their strings rubs, so the growl is gone long before the note, or it would buzz.
#[test]
fn the_growl_of_the_lowest_notes_fades_first() {
    let pitches = [21.0, 24.0];
    let each = KINDS
        .into_iter()
        .flat_map(|kind| pitches.map(|pitch| (kind, pitch)));
    for (kind, pitch) in each {
        // The softer hammers of a small upright bring them out with the hardest strikes.
        let velocity = if kind == Kind::SmallUpright { 1.0 } else { 0.8 };
        let sound = ring(in_one_place(of(kind)), 1.5, pitch, velocity);
        let mut highs = sound.clone();
        for _ in 0..8 {
            cut(&mut highs, FilterKind::LowCut, 2_500.0);
        }
        let level = |sound: &[f64], from| mean(part(sound, from, 0.5));
        let growl = level(&highs, 0.0) - level(&sound, 0.0);
        let falls = level(&highs, 0.0) - level(&highs, 1.0);
        within(-46.0..-28.0, growl, "how loud the growl is");
        // That of a tall upright does so a little faster, also on a real one.
        let most = if kind == Kind::TallUpright {
            48.0
        } else {
            45.0
        };
        within(18.0..most, falls, "how far it falls in a second");
    }
}

/// The hammer needs a moment to press the string, whatever comes after. A click would be there at once.
#[test]
fn notes_begin_without_a_click() {
    for pitch in [28.0, 48.0, 60.0, 72.0] {
        let begin = |decay: f64| {
            let sound = ring(
                with_knock().with(piano::DECAY, Plain(decay)),
                0.4,
                pitch,
                0.9,
            );
            let peak = |sound: &[f64]| {
                let peak = sound
                    .iter()
                    .fold(0.0, |peak, one| math::max(peak, one.abs()));
                db(peak)
            };
            let whole = peak(&sound);
            let first = peak(part(&sound, 0.0, 0.000_3));
            assert!(first < whole - 14.0, "{pitch}: {first}, {whole}");
            part(&sound, 0.0, 0.01).to_vec()
        };
        // How long notes ring does not change how they begin.
        let [short, long] = [0.1, 4.0].map(|decay| mean(&begin(decay)));
        assert!((short - long).abs() < 1.5, "{pitch}: {short}, {long}");
    }
}

/// Each change leads to where it says, however soon after the strike or after another one it comes. If
/// some of the way got lost, a change back would lead too far, and a few of them would make a note as
/// loud as nothing should be.
#[test]
fn no_change_of_a_note_gets_lost() {
    const STEP: usize = 32;
    let sound = |changes: &[(usize, NoteChange)]| {
        let changes = changes.iter().map(|(sample, to)| (*sample, change(1, *to)));
        let events = [(0, start(1, 60.0, 0.7))].into_iter().chain(changes);
        let heard = rig().steps(6 * SECOND / 5).play(events).run(&[]);
        partials(part(&heard.sound[0], 0.8, 0.4), 60.0, 8)
    };
    let timbre = |share| NoteChange::Timbre(amount(share));
    let press = NoteChange::Pressure(amount(0.3));
    let [usual, bright] = [sound(&[]), sound(&[(300 * STEP, timbre(1.0))])];
    let there_and_back = (0..6).flat_map(|time| {
        let from = (100 + 40 * time) * STEP;
        [
            (from, timbre(1.0)),
            (from + 20 * STEP, timbre(0.5)),
            (from + 20 * STEP + 1, press),
        ]
    });
    let cases = [
        ("during the onset", vec![(3 * STEP, timbre(1.0))], &bright),
        (
            "before another change",
            vec![(300 * STEP, timbre(1.0)), (300 * STEP + 1, press)],
            &bright,
        ),
        ("there and back", there_and_back.collect(), &usual),
    ];
    for (when, changes, wanted) in cases {
        for (level, wanted) in sound(&changes).iter().zip(wanted) {
            assert!((level - wanted).abs() < 0.3, "{when}: {level}, {wanted}");
        }
    }
}

/// The onset is the same for each timbre, so the tones have to find their way from it without a crack. So
/// they have to when a knob or a pad jumps while a note rings, also just before a control step ends.
#[test]
fn timbre_never_cracks() {
    let whole_step = SECOND / 5 * 32;
    let timbre = |share| change(1, NoteChange::Timbre(amount(share)));
    let cases = [
        ("dark from the start", vec![(0, timbre(0.0))]),
        ("bright from the start", vec![(0, timbre(1.0))]),
        (
            "a jump",
            vec![(0, timbre(1.0)), (whole_step + 30, timbre(0.0))],
        ),
    ];
    for (what, changes) in cases {
        for key in [24.0, 36.0] {
            let events = [(0, start(1, key, 0.7))].into_iter().chain(changes.clone());
            let heard = with_knock().steps(SECOND / 4).play(events).run(&[]);
            let mut sound = heard.sound[0].clone();
            let peak = |sound: &[f64]| {
                let sizes = sound.iter().map(|one| one.abs());
                db(sizes.fold(0.0, math::max))
            };
            let whole = peak(&sound);
            // The note has nothing up there.
            for _ in 0..4 {
                cut(&mut sound, FilterKind::LowCut, 9_000.0);
            }
            let crack = peak(&sound);
            assert!(crack < whole - 62.0, "{what}: {crack}, {whole}");
        }
    }
}

/// The sample rate decides nothing about the piano: the strings, the knock, the soundboard, the way
/// across it and the strings that ring along are the same.
#[test]
fn a_note_is_the_same_at_every_rate() {
    for (pitch, velocity) in [(28.0, 0.7), (60.0, 0.7), (96.0, 0.5), (108.0, 0.3)] {
        let sound = |hz: u32, pedal: f64, noise: f64| {
            let rig = in_one_place(at_rate(hz))
                .with(piano::SUSTAIN_PEDAL, Ratio(pedal))
                .with(piano::TUNING, Semitones(0.1))
                .with(piano::NOISE, Decibels(noise));
            ring(rig, 0.4, pitch, velocity)
        };
        let levels = |hz: u32| {
            let strings = sound(hz, 0.0, f64::NEG_INFINITY);
            let whole_note = sound(hz, 1.0, 0.0);
            let knock = without(&sound(hz, 0.0, 0.0), &strings);
            let others = without(&sound(hz, 1.0, f64::NEG_INFINITY), &strings);
            let damped = without(&sound(hz, 0.5, f64::NEG_INFINITY), &strings);
            let level = |sound: &[f64], from: f64, to: f64| {
                let place = |seconds: f64| whole(seconds * f64::from(hz));
                // Of what nobody hears, only little may be there.
                math::max(mean(&sound[place(from)..place(to)]), -110.0)
            };
            [
                ("the strings", level(&strings, 0.05, 0.4)),
                ("the knock", level(&knock, 0.0, 0.1)),
                ("the other strings", level(&others, 0.1, 0.4)),
                ("those half damped", level(&damped, 0.1, 0.4)),
                ("the beginning", level(&whole_note, 0.0, 0.004)),
                ("what follows", level(&whole_note, 0.004, 0.012)),
            ]
        };
        let known = levels(HZ);
        for hz in [44_100, 96_000, 192_000] {
            for ((what, level), (_, known)) in levels(hz).into_iter().zip(known) {
                // The knock has the most highs, which the filters of the microphones hold back a little differently.
                let most = if what == "the knock" { 0.6 } else { 0.5 };
                let same = (level - known).abs() < most;
                assert!(same, "{what} of {pitch} at {hz}: {level}, {known}");
            }
        }
    }
}

/// What a real key cannot do.
#[test]
fn notes_bend_and_pressure_and_timbre_change_them() {
    let later = |rig: Rig<f64>, to: Option<NoteChange>| {
        let mut events = vec![(0, start(1, 60.0, 0.7))];
        events.extend(to.map(|to| (150, change(1, to))));
        play(rig, 0.6, &events)
    };
    let level = |sound: &[f64], pitch| level_at(part(sound, 0.2, 0.4), HZ, hertz(pitch, 1));
    let bent = later(
        in_one_place(rig()),
        Some(NoteChange::Pitch(Pitch::new(62.0).expect("in range"))),
    );
    assert!(level(&bent, 62.0) > level(&bent, 60.0) + 30.0);
    let struck = ring(in_one_place(rig()), 0.6, 62.0, 0.7);
    let cents = |sound: &[f64]| cents(part(sound, 0.2, 0.4), 62.0, 1);
    assert!((cents(&bent) - cents(&struck)).abs() <= 2);
    // The tuning chooses the strings, so it does not turn one key into another one.
    let up = later(
        in_one_place(rig()).with(piano::TUNING, Semitones(12.0)),
        None,
    );
    let above = ring(in_one_place(rig()), 0.6, 72.0, 0.7);
    // There is next to nothing of the sixth partial.
    for (up, above) in partials(&up, 72.0, 5).iter().zip(partials(&above, 72.0, 5)) {
        assert!((up - above).abs() < 0.5, "{up}, {above}");
    }

    let end = |sound: &[f64]| part(sound, 0.4, 0.2).to_vec();
    let usual = end(&later(in_one_place(rig()), None));
    let bright = end(&later(
        in_one_place(rig()),
        Some(NoteChange::Timbre(amount(1.0))),
    ));
    assert!(brightness(&bright) > 1.2 * brightness(&usual));
    let press = || Some(NoteChange::Pressure(amount(1.0)));
    assert_eq!(end(&later(in_one_place(rig()), press())), usual);
    let pressed = |share| {
        let press = Some(NoteChange::Pressure(amount(share)));
        mean(&end(&later(
            in_one_place(rig()).with(piano::PRESSURE, Ratio(1.0)),
            press,
        )))
    };
    assert!(pressed(0.4) < pressed(0.2) - 5.0 && pressed(0.2) < mean(&usual) - 5.0);
    let long = end(&later(
        in_one_place(rig()).with(piano::DECAY, Plain(4.0)),
        None,
    ));
    assert!(mean(&long) > mean(&usual) + 2.0);
}

/// In `f32` a note fades and beats as in `f64`, also at the highest rate, where each sample takes the least
/// from a tone. What is left of a difference is too far below the note to be heard.
#[test]
fn notes_ring_as_exactly_in_f32() {
    fn late<S: Sample>(rig: Rig<S>, hz: u32, pitch: f64) -> Vec<f64> {
        // The other strings at their loudest, so that they count as well.
        let rig = rig
            .with(piano::SUSTAIN_PEDAL, Ratio(1.0))
            .with(piano::RINGING_ALONG, Decibels(18.0));
        let steps = whole(2.0 * f64::from(hz)) / rig.step();
        let rig = rig.steps(steps).play([(0, start(1, pitch, 0.7))]);
        let left = rig.run(&[]).sound.swap_remove(0);
        let sound = left.into_iter().map(Into::into);
        sound.skip(whole(1.5 * f64::from(hz))).collect()
    }
    let hz = 192_000;
    for pitch in [45.0, 72.0] {
        let exact = late(at_rate::<f64>(hz), hz, pitch);
        let sound = late(at_rate::<f32>(hz), hz, pitch);
        let differs = mean(&without(&sound, &exact)) - mean(&exact);
        assert!(differs < -68.0, "key {pitch}: {differs}");
    }
}

/// The levels of the first partials of a plain string, looked for where its stiffness puts them.
fn stiff_partials(hz: u32, sound: &[f64], pitch: f64, count: usize) -> Vec<f64> {
    let stiffness = 3.2e-4 * math::exp2(1.6 * (pitch - 60.0) / 12.0);
    let level = |partial| {
        let square = number(partial * partial);
        let ratio = ((1.0 + stiffness * square) / (1.0 + stiffness)).sqrt();
        let near = (-3..=3).map(|step| 1.0 + 0.001 * f64::from(step));
        near.map(|near| level_at(sound, hz, near * ratio * hertz(pitch, partial)))
            .fold(-300.0, math::max)
    };
    (1..=count).map(level).collect()
}

/// At half the rate, the piano is that of a session with half the rate behind a filter, whatever moves it.
/// Against the whole rate, the partials of a chord are as loud, and it comes a few samples later.
#[test]
fn half_the_rate_sounds_alike_and_hardly_later() {
    const CHORD: [f64; 4] = [36.0, 55.0, 64.0, 84.0];

    // With four voices, a note of the chord gives way to the fifth one.
    for (hz, fidelity, voices) in [
        (44_100, Fidelity::Full, 32),
        (48_000, Fidelity::Reduced, 4),
        (96_000, Fidelity::Full, 32),
    ] {
        let what = format!("{hz} Hz, {fidelity:?}");
        let rig = |hz: u32, rate| {
            let profile = Profile::render().with_fidelity(fidelity);
            let rig = in_session::<f64>(session(hz).with_profile(profile));
            let rig = rig.set(piano::COMPUTING_RATE, rate);
            rig.set(piano::VOICES, voices).steps(SECOND)
        };
        let heard = |rig: &Rig<f64>| {
            let rate = session(rig.hz()).rate();
            let samples = rig.step();
            let heard = rig.run_with(&[], |step, time, control| {
                let mut play = |sample, action| {
                    let sent = control.send_note(NODE, at(time, sample, rate), action);
                    sent.expect("room");
                };
                match step {
                    0 => {
                        for (pitch, id) in CHORD.into_iter().zip(1..) {
                            play(0, start(id, pitch, 0.8));
                        }
                    }
                    // Within a control step, and while that key rings, so that the hammer touches it.
                    500 => play(samples / 4, start(9, CHORD[1], 0.8)),
                    700 => play(samples / 4, change(2, NoteChange::Timbre(amount(1.0)))),
                    1_250 => play(samples / 4, end(3)),
                    _ => {}
                }
                let sent = match step {
                    600 => control.send_value(NODE, piano::SUSTAIN_PEDAL, time, Ratio(1.0)),
                    800 => control.send_value(NODE, piano::DISTANCE, time, Plain(2.0)),
                    900 => control.send_value(NODE, piano::SPREAD, time, Plain(0.4)),
                    1_000 => control.send_value(NODE, piano::LEVEL, time, Decibels(-9.0)),
                    1_100 => control.send_value(NODE, piano::RINGING_ALONG, time, Decibels(12.0)),
                    1_200 => control.send_value(NODE, piano::STRETCH, time, Semitones(0.3)),
                    1_300 => control.send_value(NODE, piano::SUSTAIN_PEDAL, time, Ratio(0.0)),
                    _ => return,
                };
                sent.expect("room");
            });
            heard.sound
        };
        let half = heard(&rig(hz, ComputingRate::Half));
        let lower = heard(&rig(hz / 2, ComputingRate::Whole));
        let usual = heard(&rig(hz, ComputingRate::Whole));
        let partials_of = |sound: &[Vec<f64>], pitch| -> Vec<f64> {
            // One microphone alone can be where a partial is hardly heard, and there a little changes it much.
            let sides = [0, 1].map(|side| stiff_partials(hz, &sound[side], pitch, 7));
            let power = |level: &f64| math::db_to_gain(2.0 * level);
            let both = sides[0].iter().zip(&sides[1]);
            both.map(|(left, right)| 10.0 * math::log10(f64::midpoint(power(left), power(right))))
                .collect()
        };
        let mut raised = vec![0.0; half[0].len()];
        Raiser::new(Factor::X2, fidelity, PhaseResponse::Minimum).process(&lower[0], &mut raised);
        let differs = mean(&without(&half[0], &raised)) - mean(&half[0]);
        assert!(differs < -200.0, "{what}: {differs}");

        let alike = |late: usize| -> f64 {
            let pairs = half[0][late..].iter().zip(&usual[0]);
            pairs.map(|(half, usual)| half * usual).sum()
        };
        let late = (0..50).max_by(|one, other| alike(*one).total_cmp(&alike(*other)));
        let late = late.expect("there are some");
        assert!((3..=6).contains(&late), "{what}: {late} samples later");

        for pitch in CHORD {
            let levels = [&half, &usual].map(|sound| partials_of(sound, pitch));
            for (number, (half, usual)) in (1..).zip(levels[0].iter().zip(&levels[1])) {
                let differs = half - usual;
                // The chord moves the whole time, and its notes share partials that take from each other.
                assert!(
                    differs.abs() < 2.0,
                    "{what}, key {pitch}, partial {number}: {differs}"
                );
            }
        }
    }
}

/// Nobody listens at such sample rates, but nothing may explode or break there. At the lowest ones there is no tone of the
/// soundboard, or only a few.
#[test]
fn the_lowest_sample_rates_do_no_harm() {
    let rates = [62, 100, 150, 800, 900, 1_000, 2_000];
    for (hz, key) in rates
        .into_iter()
        .flat_map(|hz| [21.0, 33.0].map(|key| (hz, key)))
    {
        let sound = ring(at_rate(hz), 1.0, key, 0.8);
        let peak = sound
            .iter()
            .fold(0.0, |peak, one| math::max(peak, one.abs()));
        let is_finite = sound.iter().all(|sample| sample.is_finite());
        assert!(is_finite && peak < 1.0, "{hz} Hz, {key}: {peak}");
    }
}

/// At half the rate, a piano that has come to rest can wake between two samples that it computes. Nothing
/// of what it played before is left then.
#[test]
fn half_the_rate_wakes_at_any_sample() {
    const LATER: usize = 3 * SECOND;

    let heard = |way| {
        let rig = in_session::<f64>(session(HZ))
            .set(piano::COMPUTING_RATE, ComputingRate::Half)
            .with(piano::DECAY, Plain(0.1))
            .with(piano::DAMPING, Ratio(1.0))
            .way(way)
            .steps(4 * SECOND);
        let rate = session(HZ).rate();
        let heard = rig.run_with(&[], |step, time, control| {
            let (sample, action) = match step {
                0 => (0, start(1, 60.0, 0.8)),
                100 => (0, end(1)),
                // Long after the end of the first one, when nothing is left of it.
                LATER => (17, start(2, 72.0, 0.8)),
                _ => return,
            };
            let sent = control.send_note(NODE, at(time, sample, rate), action);
            sent.expect("room");
        });
        let before = &heard.sound[0][..LATER * rig.step()];
        assert_eq!(before.last(), Some(&0.0), "it rests");
        assert!(heard.awake > before.len(), "it wakes again");
        bits(&heard)
    };
    let first = differs(&heard(Way::Whole), &heard(Way::CutAndSkipped));
    assert_eq!(first, None, "the first sample that differs");
}

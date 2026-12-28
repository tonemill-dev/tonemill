//! The piano: what makes one know it from a bell, a harp or an electric piano, and each parameter.

use std::ops::Range;

use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{Layout, NoteAction, NoteChange, Pitch, math};
use tonemill_nodes::piano::{self, Piano, Seat};

use crate::every_instrument::{amount, change, end, start};
use crate::rig::Rig;
use crate::struck::{brightness, level_at, mean, part, play, sides};
use crate::support::{db, number};

const HZ: u32 = 48_000;
/// Control steps in a second.
const SECOND: usize = 1_500;

fn with_knock() -> Rig<f64> {
    Rig::new::<Piano>(HZ, Layout::stereo())
}

/// Without the knock of the hammer, so that only strings are heard, and in the tuning of all others.
fn rig() -> Rig<f64> {
    with_knock().with(piano::NOISE, Decibels(f64::NEG_INFINITY))
}

/// A note that is held.
fn ring(rig: Rig<f64>, seconds: f64, pitch: f64, velocity: f64) -> Vec<f64> {
    play(rig, seconds, &[(0, start(1, pitch, velocity))])
}

/// What is heard on both sides of each key in turn, from the lowest one on, for some control steps.
///
/// They are all played on one piano, as it takes a while to make one.
fn each_key(velocity: f64, steps: usize) -> Vec<(u8, [Vec<f64>; 2])> {
    /// So that nothing is left of one key when the next one is struck.
    const PAUSE: usize = SECOND / 2;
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
            .map(|side| part(side, from, seconds(steps)).to_vec())
    };
    (21..=108).zip((0..).map(cut)).collect()
}

/// The pitch of a partial in hertz, on a string without stiffness.
fn hertz(pitch: f64, partial: usize) -> f64 {
    number(partial) * Pitch::new(pitch).expect("in range").hertz()
}

/// The levels of the first partials in a part of a sound.
fn partials(sound: &[f64], pitch: f64, count: usize) -> Vec<f64> {
    let level = |partial| {
        // They are up to some hertz too high.
        let here = hertz(pitch, partial);
        let near = (0..12).map(|step| level_at(sound, HZ, here * (1.0 + 0.001 * f64::from(step))));
        near.fold(-300.0, math::max)
    };
    (1..=count).map(level).collect()
}

/// The mean size of numbers.
fn size(numbers: impl Iterator<Item = f64>) -> f64 {
    let sizes: Vec<_> = numbers.map(f64::abs).collect();
    sizes.iter().sum::<f64>() / number(sizes.len())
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
    let mut last = 0.0;
    // The high one is soft, as a tone that is taken for silence too soon would be missed there first.
    for (pitch, velocity) in [(36.0, 0.7), (60.0, 0.7), (84.0, 0.3)] {
        let sound = ring(rig(), 6.0, pitch, velocity);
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
        assert!((one - other).abs() < 1e-6, "{one}, {other}");
    }
}

#[test]
fn hard_strikes_are_louder_and_much_brighter() {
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

    let even = || rig().with(piano::VELOCITY, Ratio(0.0));
    assert_eq!(ring(even(), 0.1, 48.0, 0.1), ring(even(), 0.1, 48.0, 1.0));
    let felt = |hardness| {
        let rig = rig().with(piano::HARDNESS, Ratio(hardness));
        brightness(&ring(rig, 0.3, 48.0, 0.6))
    };
    assert!(1.2 * felt(0.0) < felt(0.5) && 1.2 * felt(0.5) < felt(1.0));
}

/// Stiff strings have partials that are too high, and octaves are wide so that these meet.
#[test]
fn partials_are_too_high_and_octaves_are_wide() {
    let cents = |rig: Rig<f64>, pitch, partial| {
        let sound = ring(rig, 0.8, pitch, 1.0);
        let level = |cents: i32| {
            let ratio = math::exp2(f64::from(cents) / 1_200.0);
            level_at(&sound, HZ, ratio * hertz(pitch, partial))
        };
        (-40..=60)
            .max_by(|one, other| level(*one).total_cmp(&level(*other)))
            .expect("some")
    };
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

/// A short and dull knock, which is much of what one hears of the highest keys.
#[test]
fn the_hammer_knocks() {
    let knock = |rig: Rig<f64>, pitch| -> Vec<f64> {
        let silent = with_knock().with(piano::NOISE, Decibels(f64::NEG_INFINITY));
        let strings = ring(silent, 0.7, pitch, 0.7);
        let all = ring(rig, 0.7, pitch, 0.7);
        all.iter()
            .zip(strings)
            .map(|(all, one)| all - one)
            .collect()
    };
    let behind = |pitch| {
        let note = mean(part(&ring(rig(), 0.1, pitch, 0.7), 0.0, 0.1));
        note - mean(part(&knock(with_knock(), pitch), 0.0, 0.1))
    };
    within(10.0..26.0, behind(60.0), "the knock in the middle");
    within(-4.0..10.0, behind(108.0), "the knock at the top");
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
        lost(|| rig().with(piano::PEDAL, Ratio(1.0)), 60.0),
        lost(|| rig().with(piano::PEDAL, Ratio(0.5)), 60.0),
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

/// The hammer damps the strings for as long as it touches them, and no longer.
#[test]
fn a_soft_strike_does_not_silence_a_loud_note() {
    let down = || with_knock().with(piano::PEDAL, Ratio(1.0));
    let loud = (0, start(1, 48.0, 0.9));
    let level = |sound: &[f64]| mean(part(sound, 1.3, 0.3));
    let alone = level(&play(down(), 1.7, &[loud]));
    let both = level(&play(down(), 1.7, &[loud, (SECOND, start(2, 48.0, 0.05))]));
    within(-9.0..1.0, both - alone, "a loud note after a soft one");

    // Many strikes do not pile up.
    let strikes: Vec<(usize, NoteAction)> = (0..12)
        .map(|id| (id * SECOND / 4, start(id as u64, 45.0, 0.7)))
        .collect();
    let level = |sound: &[f64], from| mean(part(sound, from, 0.2));
    let many = level(&play(down(), 3.2, &strikes), 2.8);
    let one = level(&ring(down(), 0.4, 45.0, 0.7), 0.05);
    assert!((many - one).abs() < 4.0, "{many}, {one}");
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
        let rig = with_knock().with(piano::PEDAL, Ratio(pedal));
        play(rig, 3.0, &[(0, start(1, 64.0, 0.8))])
    };
    let [without, with] = [0.0, 1.0].map(sound);
    let others: Vec<_> = with
        .iter()
        .zip(&without)
        .map(|(with, without)| with - without)
        .collect();
    // How far they are behind the note itself. They swing against it as well as with it, so the sum of
    // both can be louder or not.
    let behind = |from| mean(part(&without, from, 0.4)) - mean(part(&others, from, 0.4));
    within(10.0..32.0, behind(0.1), "the other strings at first");
    assert!(
        behind(2.5) < behind(0.1) - 6.0,
        "{}, {}",
        behind(0.1),
        behind(2.5)
    );
}

/// When there are too many notes, one hardly hears which one is gone.
#[test]
fn the_quietest_note_gives_way() {
    let rig = rig()
        .set(piano::VOICES, 2_u32)
        .with(piano::PEDAL, Ratio(1.0));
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

/// No key sticks out, and two full hands do not clip.
#[test]
fn keys_are_even_and_chords_leave_room() {
    let keys = each_key(0.8, SECOND / 5);
    let levels: Vec<_> = keys.iter().map(|(_, [left, _])| mean(left)).collect();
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

/// Each partial has another place, but in mono everything is there as without any width.
#[test]
fn it_is_wide_and_stays_whole_in_mono() {
    let play = |width: f64, pitch| {
        let rig = with_knock().with(piano::WIDTH, Ratio(width));
        sides(rig, 0.4, &[(0, start(1, pitch, 0.7))])
    };
    let differs = |[left, right]: &[Vec<f64>; 2]| {
        let differs = left.iter().zip(right).map(|(left, right)| left - right);
        mean(&differs.collect::<Vec<_>>()) - mean(left)
    };
    let [left, right] = play(0.0, 60.0);
    assert_eq!(left, right);
    let wide = play(1.0, 60.0);
    within(-6.0..8.0, differs(&wide), "how far apart the sides are");
    assert!(differs(&play(0.3, 60.0)) < differs(&wide) - 5.0);
    for (narrow, (one, other)) in left.iter().zip(wide[0].iter().zip(&wide[1])) {
        assert!((f64::midpoint(*one, *other) - narrow).abs() < 1e-12);
    }
}

/// How much louder the left side is, in decibels.
fn leans([left, right]: &[Vec<f64>; 2], from: f64, seconds: f64) -> f64 {
    mean(part(left, from, seconds)) - mean(part(right, from, seconds))
}

/// The C in the middle is in the middle, and the keyboard spreads out from there.
#[test]
fn keys_have_their_place() {
    let sound = |seat, pitch| {
        let rig = with_knock().with(piano::SEAT, seat);
        sides(rig, 0.6, &[(0, start(1, pitch, 0.6))])
    };
    let middle = sound(Seat::Player, 60.0);
    for (from, seconds) in [(0.0, 0.06), (0.1, 0.5)] {
        let here = leans(&middle, from, seconds);
        assert!(here.abs() < 0.5, "from {from}: {here}");
    }
    for (seat, way) in [(Seat::Player, 1.0), (Seat::Front, -1.0)] {
        let low = way * leans(&sound(seat, 28.0), 0.0, 0.6);
        let high = way * leans(&sound(seat, 96.0), 0.0, 0.6);
        within(0.3..5.0, low, "a low key");
        within(-5.0..-0.3, high, "a high key");
    }
}

/// All keys together are balanced, and so is a piece for both hands.
#[test]
fn the_piano_stands_in_the_middle() {
    let keys = each_key(0.6, SECOND / 3);
    let all: Vec<_> = keys
        .iter()
        .map(|(_, sound)| leans(sound, 0.0, 0.3))
        .collect();
    let lean = all.iter().sum::<f64>() / number(all.len());
    assert!(lean.abs() < 0.7, "{lean}");

    let hands = [
        43.0, 74.0, 50.0, 58.0, 72.0, 62.0, 39.0, 70.0, 46.0, 55.0, 67.0, 75.0,
    ];
    let piece: Vec<_> = (0..)
        .zip(hands)
        .map(|(id, pitch)| (id * SECOND / 4, start(id as u64, pitch, 0.6)))
        .collect();
    let lean = leans(&sides(with_knock(), 3.5, &piece), 0.0, 3.5);
    assert!(lean.abs() < 1.0, "{lean}");
}

/// From further away it is narrower and darker, and one hears less of the hammer.
#[test]
fn the_piano_can_be_heard_from_far_away() {
    let sound = |distance| {
        let rig = with_knock().with(piano::DISTANCE, Ratio(distance));
        sides(rig, 0.5, &[(0, start(1, 64.0, 0.8))])
    };
    let [near, far] = [0.0, 1.0].map(sound);
    let width = |[left, right]: &[Vec<f64>; 2]| {
        let differs = left.iter().zip(right).map(|(left, right)| left - right);
        mean(&differs.collect::<Vec<_>>()) - mean(left)
    };
    assert!(width(&far) < width(&near) - 4.0);
    let highs = |[left, _]: &[Vec<f64>; 2]| {
        let highs = (7..=12).map(|partial| level_at(left, HZ, 1.01 * hertz(64.0, partial)));
        highs.sum::<f64>() / 6.0 - level_at(left, HZ, hertz(64.0, 1))
    };
    let darker = highs(&near) - highs(&far);
    within(4.0..12.0, darker, "how much darker it is");
    let louder = mean(&near[0]) - mean(&far[0]);
    assert!((0.0..6.0).contains(&louder), "{louder}");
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
        for (key, [sound, _]) in each_key(velocity, 3 * SECOND / 5) {
            // The strings of a high key swing against each other so soon that this belongs to its
            // sound.
            let (seconds, allowed) = if key <= 72 { (0.5, 3.0) } else { (0.15, 3.5) };
            let most = comes_back(&sound, key.into(), seconds);
            assert!(most < allowed, "key {key} at {velocity}: {most}");
        }
    }
}

/// The end of a single partial swells and falls, as strings that are not quite in tune do.
#[test]
fn single_partials_beat() {
    let back = |pitch: f64, partial: usize| {
        let sound = ring(rig(), 8.0, pitch, 0.7);
        let level = |place: i32| {
            let from = 0.4 + 0.2 * f64::from(place);
            level_at(part(&sound, from, 0.4), HZ, hertz(pitch, partial))
        };
        let (mut lowest, mut most) = (f64::INFINITY, 0.0);
        for level in (0..34).map(level) {
            lowest = math::min(lowest, level);
            most = math::max(most, level - lowest);
        }
        most
    };
    let all: Vec<_> = [45.0, 52.0, 57.0, 60.0, 64.0, 69.0]
        .into_iter()
        .flat_map(|pitch| [1, 2].map(|partial| back(pitch, partial)))
        .collect();
    let beating = all.iter().filter(|most| **most > 1.0).count();
    assert!(beating >= 3, "{all:?}");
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
        rig(),
        Some(NoteChange::Pitch(Pitch::new(62.0).expect("in range"))),
    );
    assert!(level(&bent, 62.0) > level(&bent, 60.0) + 30.0);
    let up = later(rig().with(piano::TUNING, Semitones(12.0)), None);
    assert!(level(&up, 72.0) > level(&up, 60.0) + 30.0);

    let end = |sound: &[f64]| part(sound, 0.4, 0.2).to_vec();
    let usual = end(&later(rig(), None));
    let bright = end(&later(rig(), Some(NoteChange::Timbre(amount(1.0)))));
    assert!(brightness(&bright) > 1.2 * brightness(&usual));
    let press = || Some(NoteChange::Pressure(amount(1.0)));
    assert_eq!(end(&later(rig(), press())), usual);
    let pressed = end(&later(rig().with(piano::PRESSURE, Ratio(1.0)), press()));
    assert!(mean(&pressed) < mean(&usual) - 10.0);
    let long = end(&later(rig().with(piano::DECAY, Plain(4.0)), None));
    assert!(mean(&long) > mean(&usual) + 2.0);
}

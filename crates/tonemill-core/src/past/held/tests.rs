//! What is stored is there at its time, and never at another one, whatever memory comes in between.

use std::collections::BTreeMap;

use proptest::collection::vec;
use proptest::prelude::*;

use super::*;
use crate::ControlStep;

const STEP: usize = 4;

/// Everything that was stored for one control step.
#[derive(Debug, Default, PartialEq)]
struct All(Vec<u32>);

impl Store for All {
    fn clear(all: &mut [Self]) {
        for own in all {
            own.0.clear();
        }
    }
}

/// What happens in one control step: other memory comes, with room to hold everything for so many
/// steps, and then something is stored for so many steps later.
type Next = (Option<u64>, Vec<u64>);

proptest! {
    #[test]
    fn everything_is_there_at_its_time(all in vec((prop::option::weighted(0.2, 1..9u64), vec(0..9u64, 0..3)), 1..60), each in 1..4usize) {
        let all: Vec<Next> = all;
        let mut held = Held::<All>::default();
        let mut expected = BTreeMap::<u64, Vec<u32>>::new();
        let mut comes_back = Vec::new();
        let (mut room, mut stored) = (0, 0);
        for ((other, later), number) in all.into_iter().zip(1u64..) {
            comes_back.retain_mut(|(memory, until): &mut (Held<All>, u64)| {
                if *until > number {
                    return true;
                }
                held.release(memory, number);
                false
            });
            if let Some(steps) = other {
                let mut memory = Held::new(steps, each, All::default);
                let until = memory.take_place(&mut held, number);
                prop_assert!(until <= number + 9);
                comes_back.push((memory, until));
                room = steps;
            }
            for later in later.into_iter().filter(|later| *later < room) {
                stored += 1;
                let there = held.store(number + later).expect("there is room");
                prop_assert_eq!(there.len(), each);
                there[stored as usize % each].0.push(stored);
                expected.entry(number + later).or_default().push(stored);
            }
            let there = held.get(number).unwrap_or_default().iter();
            let mut there: Vec<_> = there.flat_map(|all| &all.0).copied().collect();
            there.sort_unstable();
            prop_assert_eq!(&there, expected.entry(number).or_default());
        }
        // Nothing of the memory that came before others stays there for good.
        if comes_back.is_empty() {
            prop_assert!(held.before.is_none_or(|before| before.is_empty()));
        }
    }

    #[test]
    fn there_is_room_for_all_that_is_held_so_long(samples in 1..5000u64, step in 0..8u32) {
        let step = 1 << step;
        let steps = steps_to_hold(samples, step);
        // What the last sample of a control step stores.
        prop_assert!(samples.div_ceil(step) < steps);
        prop_assert!(steps <= 2 * samples.div_ceil(step) + 1);
    }
}

#[test]
fn sounds_add_up_across_control_steps() {
    let step = ControlStep::new(4).expect("a power of two");
    assert_eq!(step.samples(), STEP);
    let taken = || Taken {
        // Something is left over from before.
        sound: AudioBuffer::new(1, STEP),
        is_silent: true,
    };
    let mut held = Held::new(4, 1, taken);
    let mut sound = AudioBuffer::<f32>::new(1, STEP);
    for channel in sound.write(0..STEP).channels_mut() {
        channel.copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
    }
    held.add(6, sound.read(0..STEP), STEP);
    held.add(5, sound.read(0..2), STEP);
    let heard = |number| {
        let taken = held.get(number)?.first()?;
        let mut buffer = AudioBuffer::new(1, STEP);
        taken.copy_to(0..STEP, &mut buffer);
        let channel = buffer.read(0..STEP).channels().next()?.to_vec();
        (!taken.is_silent).then_some(channel)
    };
    assert_eq!(heard(1), None);
    assert_eq!(heard(2), Some(vec![0.0, 1.0, 3.0, 2.0]));
    assert_eq!(heard(3), Some(vec![3.0, 4.0, 0.0, 0.0]));
}

#[test]
fn hardly_anything_is_silence() {
    let taken = || Taken {
        sound: AudioBuffer::new(1, STEP),
        is_silent: true,
    };
    let mut held = Held::new(4, 1, taken);
    let mut sound = AudioBuffer::<f32>::new(1, STEP);
    let mut store = |held: &mut Held<_>, samples: [f32; STEP]| {
        for channel in sound.write(0..STEP).channels_mut() {
            channel.copy_from_slice(&samples);
        }
        held.add(4, sound.read(0..STEP), STEP);
    };
    let tiny = f32::from_bits(1);
    store(&mut held, [tiny, -tiny, 0.0, tiny]);
    assert!(held.get(2).is_none_or(|taken| taken[0].is_silent));
    // Together with other sound or without it, so that it does not matter how that is cut.
    store(&mut held, [tiny, 1.0, -tiny, f32::MIN_POSITIVE]);
    store(&mut held, [1.0, 0.0, 0.0, tiny]);
    let taken = &held.get(2).expect("it was stored")[0];
    assert!(!taken.is_silent);
    let mut buffer = AudioBuffer::new(1, STEP);
    taken.copy_to(0..STEP, &mut buffer);
    let heard = buffer
        .read(0..STEP)
        .channels()
        .next()
        .expect("mono")
        .to_vec();
    assert_eq!(heard, [1.0, 1.0, 0.0, f32::MIN_POSITIVE]);
}

/// Stores these for one control step where so many edits can overlap, and says what comes out if it was this before.
fn after<S: Sample>(before: S, edits: usize, all: impl IntoIterator<Item = (u64, S, S)>) -> S {
    let mut held = Held::for_values(3, edits);
    // Something is left over from the control step that had this place before.
    for number in [9, 8, 7] {
        let own = StoredValue {
            number,
            value: S::ONE,
            share: S::ONE,
        };
        held.add_value(1, own);
    }
    for (number, value, share) in all {
        let own = StoredValue {
            number,
            value,
            share,
        };
        held.add_value(4, own);
    }
    held.value(4, before)
}

#[test]
fn a_later_value_takes_the_place_of_earlier_ones_whenever_it_is_stored() {
    let values = [(3, 5.0_f32, 0.5), (1, 2.0, 1.0), (2, 4.0, 0.5)];
    let expected = 2.0_f32.midpoint(4.0).midpoint(5.0);
    for first in 0..3 {
        let all = (0..3).map(|at| values[(first + at) % 3]);
        assert_eq!(after(9.0, 16, all).to_bits(), expected.to_bits());
    }
    assert_eq!(after(3.0_f32, 16, []).to_bits(), 3.0_f32.to_bits());
}

/// How many edits can overlap, mostly few of them.
fn room() -> impl Strategy<Value = usize> {
    prop_oneof![3 => 1..5usize, 1 => 5..20usize]
}

fn share() -> impl Strategy<Value = f64> {
    prop_oneof![4 => 0.0..1.0f64, 1 => Just(1.0), 1 => Just(0.0)]
}

proptest! {
    /// Halves of a loop delay that hold everything for different times store out of turn. Besides one value for each
    /// edit there is that of the half from before all of them, for which there is no room. It can still find its place.
    #[test]
    fn it_does_not_matter_in_which_order_values_are_stored(
        edits in room(),
        all in vec((-1.0..1.0f64, 0.0..1.0f64, any::<u32>()), 20),
    ) {
        let all = &all[..=edits];
        let in_turn: Vec<_> = (1..).zip(all).map(|(number, (value, share, _))| (number, *value, *share)).collect();
        let mut mixed: Vec<_> = in_turn.iter().copied().zip(all).collect();
        mixed.sort_by_key(|(_, (.., order))| *order);
        let mixed = after(9.0, edits, mixed.into_iter().map(|(own, _)| own));
        prop_assert_eq!(mixed.to_bits(), after(9.0, edits, in_turn).to_bits());
    }

    #[test]
    fn many_values_are_like_one_after_the_other(
        edits in room(),
        all in vec((-1.0..1.0f64, share()), 1..50),
        goes_down in any::<bool>(),
    ) {
        let expected = all.iter().fold(9.0, |before, (value, share)| before + (value - before) * share);
        let mut numbered: Vec<_> = (1..).zip(all).map(|(number, (value, share))| (number, value, share)).collect();
        if goes_down {
            numbered.reverse();
        }
        prop_assert!((after(9.0, edits, numbered) - expected).abs() < 1e-9);
    }

    /// Too many of them that come out of turn give something between the values and never anything else.
    #[test]
    fn more_values_than_there_is_room_for_do_no_harm(
        edits in room(),
        all in vec((1..60u64, -1.0..1.0f64, share()), 1..60),
    ) {
        let value = after(0.5, edits, all);
        prop_assert!((-1.0..=1.0).contains(&value), "{value}");
    }
}

/// The first two have become one when the last comes, which is from between them.
#[test]
fn a_value_from_between_two_that_became_one_is_older_than_both() {
    let [first, between, second, third] = [(1.0, 0.5), (8.0, 0.75), (3.0, 0.25), (5.0, 0.5)];
    let numbered =
        |all: [(u64, (f64, f64)); 4]| all.map(|(number, (value, share))| (number, value, share));
    let late = after(
        9.0,
        2,
        numbered([(1, first), (4, second), (5, third), (2, between)]),
    );
    let older = after(
        9.0,
        16,
        numbered([(1, between), (2, first), (4, second), (5, third)]),
    );
    assert!((late - older).abs() < 1e-12, "{late}, not {older}");
}

#[test]
fn a_level_fades_from_silence() {
    let half = crate::math::gain_to_db(0.5);
    let level = after(f64::NEG_INFINITY, 1, [(1, 0.0, 0.5)]);
    assert!((level - half).abs() < 1e-9);
}

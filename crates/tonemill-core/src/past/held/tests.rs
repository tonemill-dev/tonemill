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
    fn clear(&mut self) {
        self.0.clear();
    }
}

/// What happens in one control step: other memory comes, with room to hold everything for so many
/// steps, and then something is stored for so many steps later.
type Next = (Option<u64>, Vec<u64>);

proptest! {
    #[test]
    fn everything_is_there_at_its_time(all in vec((prop::option::weighted(0.2, 1..9u64), vec(0..9u64, 0..3)), 1..60)) {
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
                let mut memory = Held::new(steps, All::default);
                let until = memory.take_place(&mut held, number);
                prop_assert!(until <= number + 9);
                comes_back.push((memory, until));
                room = steps;
            }
            for later in later.into_iter().filter(|later| *later < room) {
                stored += 1;
                let there = held.store(number + later).expect("there is room");
                there.0.push(stored);
                expected.entry(number + later).or_default().push(stored);
            }
            let there = held.get(number).map(|all| &all.0);
            prop_assert_eq!(there.filter(|all| !all.is_empty()), expected.get(&number));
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
    let mut held = Held::new(4, taken);
    let mut sound = AudioBuffer::<f32>::new(1, STEP);
    for channel in sound.write(0..STEP).channels_mut() {
        channel.copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
    }
    held.add(6, sound.read(0..STEP), STEP);
    held.add(5, sound.read(0..2), STEP);
    let heard = |number| {
        let taken = held.get(number)?;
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
    let mut held = Held::new(4, taken);
    let mut sound = AudioBuffer::<f32>::new(1, STEP);
    let mut store = |held: &mut Held<_>, samples: [f32; STEP]| {
        for channel in sound.write(0..STEP).channels_mut() {
            channel.copy_from_slice(&samples);
        }
        held.add(4, sound.read(0..STEP), STEP);
    };
    let tiny = f32::from_bits(1);
    store(&mut held, [tiny, -tiny, 0.0, tiny]);
    assert!(held.get(2).is_none_or(|taken| taken.is_silent));
    // Together with other sound or without it, so that it does not matter how that is cut.
    store(&mut held, [tiny, 1.0, -tiny, f32::MIN_POSITIVE]);
    store(&mut held, [1.0, 0.0, 0.0, tiny]);
    let taken = held.get(2).expect("it was stored");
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

#[test]
fn a_later_value_takes_the_place_of_earlier_ones_whenever_it_is_stored() {
    let values = [(3, 5.0, 0.5), (1, 2.0, 1.0), (2, 4.0, 0.5)];
    let expected = 2.0_f32.midpoint(4.0).midpoint(5.0);
    for first in 0..3 {
        let mut stored = StoredValues::<f32>::default();
        for at in 0..3 {
            let (number, value, share) = values[(first + at) % 3];
            stored.add(number, value, share);
        }
        assert_eq!(stored.after(9.0).to_bits(), expected.to_bits());
    }
    let nothing = StoredValues::<f32>::default();
    assert_eq!(nothing.after(3.0).to_bits(), 3.0_f32.to_bits());
}

proptest! {
    /// Halves of a loop delay that hold everything for different times store out of turn. The last one can still find its
    /// place where there is no room for it. So there is one more here than there is room for, and their number is
    /// written out on purpose: taken from the room, it would follow any mistake in that.
    #[test]
    fn it_does_not_matter_in_which_order_values_are_stored(
        all in vec((-1.0..1.0f64, 0.0..1.0f64), 17),
        order in vec(any::<u32>(), 17),
    ) {
        let in_turn = |all: &mut dyn Iterator<Item = (u64, &(f64, f64))>| {
            let mut stored = StoredValues::<f64>::default();
            all.for_each(|(number, (value, share))| stored.add(number, *value, *share));
            stored.after(9.0)
        };
        let mut mixed: Vec<_> = (1..).zip(&all).zip(&order).collect();
        mixed.sort_by_key(|(_, order)| **order);
        let mixed = in_turn(&mut mixed.into_iter().map(|(value, _)| value));
        prop_assert_eq!(mixed.to_bits(), in_turn(&mut (1..).zip(&all)).to_bits());
    }

    #[test]
    fn many_values_are_like_one_after_the_other(
        all in vec((-1.0..1.0f64, prop_oneof![4 => 0.0..1.0f64, 1 => Just(1.0), 1 => Just(0.0)]), 1..3 * MOST_VALUES),
        goes_down in any::<bool>(),
    ) {
        let expected = all.iter().fold(9.0, |before, (value, share)| before + (value - before) * share);
        let mut stored = StoredValues::<f64>::default();
        let mut numbered: Vec<_> = (1..).zip(&all).collect();
        if goes_down {
            numbered.reverse();
        }
        for (number, (value, share)) in numbered {
            stored.add(number, *value, *share);
        }
        prop_assert!((stored.after(9.0) - expected).abs() < 1e-9);
    }
}

#[test]
fn a_level_fades_from_silence() {
    let mut stored = StoredValues::<f64>::default();
    stored.add(1, 0.0, 0.5);
    let half = crate::math::gain_to_db(0.5);
    assert!((stored.after(f64::NEG_INFINITY) - half).abs() < 1e-9);
}

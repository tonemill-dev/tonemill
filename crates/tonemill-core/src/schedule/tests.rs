#[cfg(all(debug_assertions, panic = "unwind"))]
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;

/// Places in which there is nothing yet.
fn places(room: &mut Room) -> Places<u32> {
    let mut places = Places::new();
    let segments = room.grown().into_iter().map(Segment::new);
    places.grow(&mut segments.collect());
    places
}

#[test]
fn whoever_has_a_place_finds_what_is_in_it() {
    let mut room = Room::default();
    let own = room.take(2);
    let mut places = places(&mut room);
    places.exchange(&mut [(own.at(0), 5), (own.at(1), 6)]);
    assert_eq!(places.all(own), [5, 6]);
    // It stays its own while nothing is in it.
    places.exchange(&mut [(own.at(1), 0)]);
    assert_eq!([places[own.at(0)], places[own.at(1)]], [5, 0]);
}

#[test]
fn what_is_left_where_too_many_come_for_it_stays_free() {
    let mut room = Room::default();
    // So many never fit twice.
    let count = Room::LEAST as usize / 2 + 1;
    let both = [room.take(count), room.take(count)];
    assert_eq!(room.used(), 2 * count);
    for slots in both {
        room.give(slots);
    }
    assert_eq!(room.used(), 0);
}

#[test]
#[cfg(all(debug_assertions, panic = "unwind"))]
fn whoever_looks_for_somebody_else_in_a_place_panics() {
    let mut room = Room::default();
    let before = room.take_one();
    let mut places = places(&mut room);
    room.give(before.into());
    let next = room.take_one();
    assert_eq!(next, before, "it is the same place");
    places.exchange(&mut [(next, 6)]);
    assert_eq!(places[places.present(before)], 6);
    let mut by_slot = BySlot::default();
    by_slot.insert(before, 5);
    by_slot.insert(next, 6);

    let look = |name: &str, look: &mut dyn FnMut()| {
        let looked = catch_unwind(AssertUnwindSafe(look));
        let said = looked.err().and_then(|said| said.downcast::<String>().ok());
        let said = said.unwrap_or_else(|| panic!("{name} finds something"));
        assert!(
            said.starts_with("somebody else has this place"),
            "{name}: {said}"
        );
    };
    look("index", &mut || _ = places[before]);
    look("index_mut", &mut || places[before] = 0);
    look("all", &mut || _ = places.all(before.into()));
    look("get", &mut || _ = by_slot.get(before));
    look("get_mut", &mut || _ = by_slot.get_mut(before));
    look("insert", &mut || by_slot.insert(before, 0));
    look("remove", &mut || by_slot.remove(before));
    assert_eq!((places[next], by_slot[next]), (6, 6));
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "somebody else has this place")]
fn nobody_clears_a_place_that_somebody_else_has() {
    let mut room = Room::default();
    let before = room.take_one();
    let mut places = places(&mut room);
    room.give(before.into());
    places.exchange(&mut [(room.take_one(), 6)]);
    places.exchange(&mut [(before, 0)]);
}

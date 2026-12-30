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
#[cfg(debug_assertions)]
#[should_panic(expected = "somebody else has this place")]
fn nobody_finds_what_somebody_else_has_in_a_place() {
    let mut room = Room::default();
    let before = room.take_one();
    let mut places = places(&mut room);
    places.exchange(&mut [(before, 5)]);
    room.give(before.into());
    let next = room.take_one();
    assert_eq!(next, before, "it is the same place");
    places.exchange(&mut [(next, 6)]);
    assert_eq!(places[places.present(before)], 6);
    let _ = places[before];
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

use super::*;

/// The places that take their turns in this control step, each of which rests after it if it may.
fn turns(awake: &mut Awake, number: u64) -> Vec<usize> {
    awake.begin_step(number);
    let (mut next, mut taken) = (0, Vec::new());
    while let Some(place) = awake.next(next) {
        next = place + 1;
        taken.push(place);
        awake.rest(place);
    }
    taken
}

#[test]
fn every_place_that_is_awake_takes_its_turn_and_no_other() {
    let places = [1, 2, 63, 64, 130, 199];
    let mut awake = Awake::new(200, 0);
    for place in places {
        awake.wake(place);
    }
    assert_eq!(turns(&mut awake, 0), places);
    assert_eq!(turns(&mut awake, 1), [0; 0]);
}

#[test]
fn a_place_takes_its_turns_for_as_long_as_something_can_be_on_its_way_to_it() {
    let mut awake = Awake::new(3, 2);
    awake.begin_step(5);
    awake.wake(0);
    awake.hold(1, 5);
    // That is over, and so this one stays as it is.
    awake.hold(2, 4);
    assert_eq!(turns(&mut awake, 5), [0, 1]);
    assert_eq!(turns(&mut awake, 6), [0]);
    // The later of two counts.
    awake.hold(0, 9);
    awake.wake(0);
    for number in 7..=9 {
        assert_eq!(turns(&mut awake, number), [0], "{number}");
    }
    assert_eq!(turns(&mut awake, 10), [0; 0]);
}

#[test]
fn a_place_takes_its_turns_until_the_last_that_gives_something_has_stopped() {
    let mut awake = Awake::new(3, 2);
    awake.begin_step(5);
    assert!(awake.turns_to(1, true));
    assert!(!awake.turns_to(1, true));
    awake.begin(0);
    awake.begin(0);
    assert_eq!(turns(&mut awake, 5), [0]);
    assert_eq!(turns(&mut awake, 6), [0]);
    // What it gave in step 6 is on its way for 2 more.
    awake.begin_step(7);
    awake.stop(0, None);
    assert_eq!(awake.until(0), 8);
    for number in 7..=20 {
        assert_eq!(turns(&mut awake, number), [0], "{number}");
    }
    // This one looks back for 3 steps.
    awake.begin_step(21);
    awake.stop(0, Some(3));
    for number in 21..=23 {
        assert_eq!(turns(&mut awake, number), [0], "{number}");
    }
    assert_eq!(turns(&mut awake, 24), [0; 0]);
    assert!(awake.gives(1));
    assert!(awake.turns_to(1, false));
    assert!(!awake.gives(1));
}

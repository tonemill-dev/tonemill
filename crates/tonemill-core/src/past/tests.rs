use super::*;
use crate::{Amount, NoteId, Pitch};

const STEP: u64 = 32;

fn step() -> ControlStep {
    ControlStep::new(32).expect("a valid step")
}

#[test]
fn a_reader_finds_every_step_in_which_its_samples_lie() {
    for delay in [1, 31, 32, 33, 64, 100] {
        let mut past = Past::new(steps_for(delay, STEP), || 0_u64);
        for number in 1..=20 {
            past.keep(number, number);
        }
        let oldest = (20 * STEP - STEP + 1 - delay).div_ceil(STEP) - 1;
        assert_eq!(past.at(oldest), Some(oldest), "with {delay}");
    }
}

#[test]
fn a_value_stands_where_it_was_before_and_after_what_is_kept() {
    let mut past = Past::new(4, || 0);
    assert_eq!(past.at(3), None);
    past.keep(5, 50);
    past.keep(6, 60);
    assert_eq!(
        [0, 4, 5, 6, 9].map(|number| past.at(number)),
        [50, 50, 50, 60, 60].map(Some)
    );
    assert_eq!(
        [4, 5, 6, 7].map(|number| past.exactly(number).copied()),
        [None, Some(50), Some(60), None]
    );
    // Nobody has kept it for a while, in which it stood still.
    past.keep(9, 90);
    assert_eq!(
        [7, 8, 9].map(|number| past.at(number)),
        [60, 60, 90].map(Some)
    );
    // The oldest go.
    (10..13).for_each(|number| past.keep(number, 10 * number));
    assert_eq!(
        [8, 9, 12].map(|number| past.at(number)),
        [90, 90, 120].map(Some)
    );

    // Without room it keeps nothing.
    let mut none = Past::<i32>::default();
    none.keep(1, 1);
    assert!(none.is_empty() && none.at(1).is_none());
}

#[test]
fn a_value_is_still_when_nobody_can_find_another_one() {
    let mut past = Past::new(3, || 0);
    past.keep(1, 7);
    for (number, is_still) in [(2, false), (3, false), (4, true)] {
        past.keep(number, 7);
        assert_eq!(past.is_still(), is_still, "in {number}");
    }
    past.keep(5, 8);
    assert!(!past.is_still());
}

#[test]
fn what_is_missing_counts_as_what_was_kept_in_its_place_before() {
    let mut past = Past::new(3, || 0);
    let missing = |past: &Past<i32>, number| past.missing(number).copied().collect::<Vec<_>>();
    // Nothing was kept yet, so nothing is missing.
    assert_eq!(missing(&past, 9), [0; 0]);
    for number in 1..=4 {
        *past.next(number).expect("there is room") = i32::try_from(number).expect("small");
        assert_eq!(missing(&past, number), [0; 0]);
    }
    assert_eq!(missing(&past, 5), [0; 0]);
    assert_eq!(missing(&past, 6), [2]);
    // Nobody can look back to step 5 from there.
    assert_eq!(missing(&past, 8), [3, 4]);
}

#[test]
fn another_memory_goes_on_with_what_there_was() {
    let value = |number: u64| 10 * number;
    for (length, oldest) in [(9, 3), (4, 4), (2, 6), (1, 7)] {
        let mut there = Past::new(4, || 0);
        (1..=6).for_each(|number| there.keep(number, value(number)));
        let mut other = Past::new(length, || 0);
        other.take_place(&mut there);
        assert!(other.is_empty(), "it has taken the place");
        for last in 6..=20 {
            if last > 6 {
                there.keep(last, value(last));
            }
            for number in oldest.max((last + 1).saturating_sub(length))..=last {
                assert_eq!(there.exactly(number), Some(&value(number)), "of {length}");
                assert_eq!(there.at(number), Some(value(number)), "of {length}");
            }
            // The one before goes when nobody can look back to it, and not earlier.
            there.release(&mut other);
            let has_gone = other
                .before
                .as_ref()
                .is_some_and(|before| before.knows_any());
            assert_eq!(has_gone, last >= 6 + length, "of {length} in {last}");
        }
    }

    // Where nobody looks back any more, all comes back at once.
    let mut there = Past::new(4, || 0);
    there.keep(1, 10);
    let mut none = Past::default();
    none.take_place(&mut there);
    assert!(there.is_empty() && !there.knows_any());
    assert_eq!(none.at(1), Some(10));
}

/// Each of these comes long before the one before it is full.
#[test]
fn memories_can_come_one_right_after_the_other() {
    let mut there = Past::new(20, || 0);
    let mut given = 0;
    let mut keep = |there: &mut Past<u64>, count: u64| {
        for _ in 0..count {
            given += 1;
            there.keep(given, 10 * given);
        }
        given
    };
    keep(&mut there, 30);
    let mut others = [25, 22, 21, 23].map(|length| Past::new(length, || 0));
    for (other, count) in others.iter_mut().zip([3, 0, 2, 1]) {
        other.take_place(&mut there);
        keep(&mut there, count);
    }
    let last = keep(&mut there, 0);
    for number in last - 19..=last {
        assert_eq!(there.at(number), Some(10 * number));
        assert_eq!(there.exactly(number), Some(&(10 * number)));
    }
    keep(&mut there, 22);
    for other in &mut others {
        there.release(other);
    }
    assert!(there.before.is_none(), "somebody has taken what is left");
}

/// Once a value has stood still for long enough, nobody keeps it any more. The memory before it goes at
/// once then, as nothing is left in there.
#[test]
fn a_value_that_moves_again_has_stood_until_then() {
    let mut there = Past::new(4, || 0);
    (1..=6).for_each(|number| there.keep(number, number));
    let mut other = Past::new(3, || 0);
    other.take_place(&mut there);
    (7..=8).for_each(|number| there.keep(number, 7));
    there.release(&mut other);
    assert!(other.before.is_none(), "somebody can still look back to it");
    (9..=10).for_each(|number| there.keep(number, 7));
    assert!(there.is_still());
    there.keep(20, 8);
    assert_eq!(
        [17, 18, 19, 20].map(|number| there.at(number)),
        [7, 7, 7, 8].map(Some)
    );
    there.release(&mut other);
    assert_eq!(other.before.map(|before| before.steps()), Some(4));
    assert!(there.before.is_none());
}

/// Somebody who hears a signal later hears the same straight lines, seen at the ends of its own steps.
#[test]
fn the_line_behind_a_delay_goes_through_the_ends_of_the_reader() {
    let mut past = Past::new(8, || 0.0_f64);
    let value = |number: u64| {
        [0.0, 32.0, 96.0, 64.0, 64.0, 0.0, 320.0][usize::try_from(number).expect("small")]
    };
    (0..=6).for_each(|number| past.keep(number, value(number)));
    // At a sample, counted from the start of the clock, of which the value 0 is the one before.
    let at = |sample: u64| {
        let (number, more) = (sample / STEP, sample % STEP);
        let share = f64::from(u32::try_from(more).expect("small")) / 32.0;
        if more == 0 {
            value(number)
        } else {
            value(number) + (value(number + 1) - value(number)) * share
        }
    };
    for delay in 0..=100 {
        let line = past.line(6, delay, 0, step()).expect("it is kept");
        let ends = [5, 6].map(|number| at(number * STEP - delay));
        assert_eq!([line.start(), line.end()], ends, "behind {delay}");
    }
    // What was before a step counts as if it had stood where it was then.
    let line = past.line(6, 64, 5, step()).expect("it is kept");
    assert_eq!([line.start(), line.end()], [0.0, 0.0]);
    // Before the clock nothing moved.
    let line = past.line(1, 100, 0, step()).expect("it is kept");
    assert_eq!([line.start(), line.end()], [0.0, 0.0]);
}

fn start(sample: u64, id: u64) -> NoteEvent {
    let pitch = Pitch::new(60.0).expect("in range");
    let (id, velocity) = (NoteId(id), Amount::ONE);
    NoteEvent::new(
        sample,
        NoteAction::Start {
            id,
            pitch,
            velocity,
        },
    )
}

fn end(sample: u64, id: u64) -> NoteEvent {
    let (id, velocity) = (NoteId(id), Amount::ONE);
    NoteEvent::new(sample, NoteAction::End { id, velocity })
}

/// The samples at which events arrive, and those at which they were given.
fn arriving(past: &NotePast, until: &mut u64, delay: u64, samples: Range<u64>) -> Vec<(u64, u64)> {
    let mut heard = Vec::new();
    arrive(
        past.from(*until),
        until,
        delay,
        samples,
        |sample, (_, event)| {
            heard.push((sample, event.sample));
        },
    );
    heard
}

#[test]
fn each_event_arrives_once_also_when_the_delay_changes() {
    let mut past = NotePast::new(100, 100);
    for sample in [3, 40, 41, 70, 100, 130] {
        assert!(past.push(&start(sample, sample)));
    }
    let mut until = 0;
    assert_eq!(arriving(&past, &mut until, 50, 32..64), [(53, 3)]);
    assert_eq!(
        arriving(&past, &mut until, 50, 64..96),
        [(90, 40), (91, 41)]
    );
    // What a shorter delay would leave behind comes together at its first sample.
    assert_eq!(
        arriving(&past, &mut until, 10, 100..128),
        [(100, 70), (110, 100)]
    );
    // A longer one lets nothing come again.
    assert_eq!(arriving(&past, &mut until, 50, 128..180), []);
    assert_eq!(arriving(&past, &mut until, 50, 180..181), [(180, 130)]);
    // Where nothing is heard, nobody has heard anything.
    let before = until;
    assert_eq!(arriving(&past, &mut until, 0, 200..200), []);
    assert_eq!(until, before);
}

#[test]
fn events_lie_in_the_order_of_time_and_go_when_nobody_looks_back_to_them() {
    let mut past = NotePast::new(3, 50);
    for sample in [10, 30, 20] {
        assert!(past.push(&start(sample, 0)));
    }
    assert_eq!(
        arriving(&past, &mut 0, 0, 0..90),
        [(10, 10), (20, 20), (30, 30)]
    );
    // Somebody can still look back to the first one from here.
    assert!(!past.push(&start(60, 0)));
    assert!(past.push(&start(61, 0)));
    assert_eq!(
        arriving(&past, &mut 0, 0, 0..90),
        [(20, 20), (30, 30), (61, 61)]
    );
}

#[test]
fn where_there_is_no_room_no_note_goes_on_for_ever() {
    let mut past = NotePast::new(2, 1000);
    past.push(&start(1, 1));
    past.push(&start(2, 2));
    assert!(!past.push(&start(3, 3)));
    // An end that finds no room ends all notes, in the place that is left for that.
    assert!(!past.push(&end(4, 1)) && !past.push(&end(5, 2)));
    let events: Vec<_> = (0..4).filter_map(|place| past.event(place)).collect();
    assert_eq!(events.len(), 3);
    assert_eq!(
        (events[2].sample, events[2].action),
        (5, NoteAction::AllEnd)
    );

    // A longer memory has room again.
    let mut longer = NotePast::new(8, 1000);
    longer.take_place(&mut past);
    assert!(past.push(&start(6, 3)));
    assert_eq!(arriving(&past, &mut 0, 0, 0..9).len(), 4);

    // One with as much room can let others look back further.
    let mut deeper = NotePast::new(8, 2000);
    deeper.take_place(&mut past);
    assert_eq!(past.depth, 2000);
    assert_eq!(arriving(&past, &mut 0, 0, 0..9).len(), 4);

    // Without any memory it is as if there were nothing to keep.
    let mut none = NotePast::default();
    assert!(none.is_empty() && none.push(&start(1, 1)));
    assert_eq!(none.event(0), None);
}

#[test]
fn a_full_memory_has_room_again_once_nobody_looks_back() {
    let mut past = NotePast::new(2, 1000);
    past.push(&start(1, 1));
    past.push(&start(2, 2));
    assert!(!past.push(&end(3, 1)));
    // The end of all notes has taken the spare place, so two have to go before there is room.
    assert!(past.push(&start(9000, 3)));
    assert_eq!(arriving(&past, &mut 4, 0, 0..9001), [(9000, 9000)]);
}

#[test]
fn a_sound_is_heard_at_once_after_a_step_of_silence() {
    // Of nothing, nothing is cut off.
    let mut onset = Onset::default();
    assert_eq!(onset.silent_from(7, 32, STEP), Some(7));
    onset.go_on(Some([10, 31]), STEP);
    assert_eq!(onset.silent_from(7, 32, STEP), Some(7));
    assert_eq!(onset.silent_from(10, 32, STEP), Some(10));
    assert_eq!(onset.silent_from(11, 32, STEP), None);
    // A gap that is shorter than a step is none.
    onset.go_on(Some([63, 63]), STEP);
    assert_eq!(onset.silent_from(40, 64, STEP), None);
    // While it lasts, nobody knows how long it is going to be.
    onset.go_on(None, STEP);
    assert_eq!(onset.silent_from(40, 96, STEP), None);
    assert_eq!(onset.silent_from(40, 97, STEP), Some(96));
    onset.go_on(Some([99, 100]), STEP);
    assert_eq!(onset.silent_from(40, 128, STEP), Some(96));
    assert_eq!(onset.silent_from(98, 128, STEP), Some(98));

    let mut onset = Onset::sounding_until(99);
    onset.go_on(Some([131, 140]), STEP);
    assert_eq!(onset.silent_from(110, 160, STEP), None);
    let mut onset = Onset::sounding_until(99);
    onset.go_on(Some([132, 140]), STEP);
    assert_eq!(onset.silent_from(110, 160, STEP), Some(132));
}

#[test]
fn what_may_still_sound_before_a_beginning_is_not_silent_until_then() {
    let mut onset = Onset::default();
    onset.go_on(None, 64);
    assert_eq!(onset.silent_from(740, 704, 64), None);
    // The samples before it are all known.
    assert_eq!(onset.silent_from(704, 704, 64), Some(704));
    onset.go_on(Some([705, 705]), 64);
    assert_eq!(onset.silent_from(740, 706, 64), None);
    assert_eq!(onset.silent_from(740, 768, 64), None);
}

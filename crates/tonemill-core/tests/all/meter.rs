//! What the promises about bars and beats mean, with known values and with random ones.

use std::num::NonZeroU32;

use proptest::prelude::*;
use tonemill_core::{Bars, Beat, Meter, MeterError, Position};

/// Bars of this meter, the first of which begins at position 0.
fn bars(numerator: u8, denominator: u8) -> Bars {
    Meter::new(numerator, denominator)
        .expect("a valid meter")
        .into()
}

fn quarters(quarters: i32) -> Position {
    Position::from_quarter_notes(quarters)
}

#[test]
fn an_eighth_note_beat_lasts_half_a_quarter_note() {
    // Seven of them in a bar, so two bars are seven quarter notes.
    let start = bars(7, 8).position(Beat { bar: 2, beat: 0 });
    assert_eq!(start, Some(quarters(7)));
}

#[test]
fn a_count_in_lies_before_bar_0() {
    let common = bars(4, 4);
    let last = Beat { bar: -1, beat: 3 };
    assert_eq!(common.position(last), Some(quarters(-1)));
    assert_eq!(common.beat(quarters(-1)), last);
    assert_eq!(common.beat(quarters(-4)), Beat { bar: -1, beat: 0 });
}

#[test]
fn a_meter_changes_at_a_bar_line_and_the_count_goes_on() {
    // Bar 12 begins after 40 quarter notes, from where a waltz goes on.
    let waltz = Bars {
        line: quarters(40),
        number: 12,
        ..bars(3, 4)
    };
    assert_eq!(waltz.beat(quarters(40)), Beat { bar: 12, beat: 0 });
    assert_eq!(waltz.beat(quarters(47)), Beat { bar: 14, beat: 1 });
    let start = waltz.position(Beat { bar: 14, beat: 1 });
    assert_eq!(start, Some(quarters(47)));
}

#[test]
fn a_beat_beyond_the_bar_counts_into_the_next_ones() {
    let start = bars(3, 4).position(Beat { bar: 1, beat: 7 });
    assert_eq!(start, bars(3, 4).position(Beat { bar: 3, beat: 1 }));
}

#[test]
fn a_meter_without_beats_or_with_beats_without_a_length_is_refused() {
    assert_eq!(Meter::new(0, 4), Err(MeterError::NoBeats));
    assert_eq!(Meter::new(4, 0), Err(MeterError::ZeroDenominator));
    assert!(MeterError::NoBeats.to_string().contains("numerator"));
    assert!(
        MeterError::ZeroDenominator
            .to_string()
            .contains("denominator")
    );
}

#[test]
fn bars_reach_only_so_far() {
    for bar in [i64::MIN, i64::MAX] {
        assert_eq!(bars(255, 1).position(Beat { bar, beat: 255 }), None);
    }
}

prop_compose! {
    fn any_bars()(
        numerator in 1..=u8::MAX,
        denominator in 1..=u8::MAX,
        line in any::<i32>(),
        number in any::<i32>(),
    ) -> Bars {
        Bars { line: quarters(line), number: number.into(), ..bars(numerator, denominator) }
    }
}

proptest! {
    /// None is left out and none comes twice, wherever one begins to count.
    #[test]
    fn beats_follow_each_other(bars in any_bars(), sixteenths in any::<i32>()) {
        let position = Position::from_ticks(sixteenths.into(), NonZeroU32::new(4).expect("not 0"))
            .expect("in range");
        let a_little = Position::from_ticks(1, NonZeroU32::MAX).expect("in range");
        let mut before = bars.beat(position - a_little);
        for (beat, start) in bars.beats_from(position).take(300) {
            prop_assert!(start >= position);
            prop_assert_eq!(bars.position(beat), Some(start));
            let next = Beat { bar: before.bar, beat: before.beat + 1 };
            let next = if next.beat < bars.meter.numerator() { next } else { Beat { bar: before.bar + 1, beat: 0 } };
            prop_assert_eq!(beat, next);
            before = beat;
        }
    }

    #[test]
    fn a_beat_begins_where_it_says_and_not_before(
        bars in any_bars(),
        bar in -1_i64 << 40..1 << 40,
        beat in any::<u8>(),
    ) {
        let beat = Beat { bar, beat: beat % bars.meter.numerator() };
        let start = bars.position(beat).expect("in range");
        prop_assert_eq!(bars.beat(start), beat);
        let a_little = Position::from_ticks(1, NonZeroU32::MAX).expect("in range");
        prop_assert!(bars.beat(start - a_little) < beat);
    }

    #[test]
    fn no_position_and_no_number_of_a_bar_is_too_far_for_a_beat(bars in any_bars()) {
        let first = Position::ZERO - Position::MAX;
        for (position, number) in [(first, i64::MIN), (Position::MAX, i64::MAX)] {
            let far = Bars { number, ..bars };
            prop_assert!(far.beat(position).beat < bars.meter.numerator());
        }
        prop_assert!(bars.beats_from(Position::MAX).count() <= 1);
    }
}

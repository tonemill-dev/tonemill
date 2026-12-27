//! What the promises about time mean, with known values and with random ones.

use proptest::prelude::*;
use tonemill_core::{Beat, Flicks, Meter, Position, SampleRate, Tempo};

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).expect("a valid rate")
}

fn tempo(milli_bpm: u32) -> Tempo {
    Tempo::from_milli_bpm(milli_bpm).expect("a valid tempo")
}

fn meter(numerator: u8, denominator: u8) -> Meter {
    Meter::new(numerator, denominator).expect("a valid meter")
}

#[test]
fn samples_of_the_common_rates_have_exact_times() {
    for hz in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] {
        let second = Flicks::from_sample(hz.into(), rate(hz));
        assert_eq!(second, Some(Flicks::new(Flicks::PER_SECOND)));
        let sample = Flicks::from_sample(1, rate(hz)).expect("in range");
        assert_eq!(sample.get() * u64::from(hz), Flicks::PER_SECOND);
    }
}

#[test]
fn bars_of_a_waltz_have_three_quarter_notes() {
    let start = Position::from_beat(Beat { bar: 5, beat: 1 }, meter(3, 4));
    assert_eq!(start, Some(Position::from_quarter_notes(16)));
}

#[test]
fn an_eighth_note_beat_lasts_half_a_quarter_note() {
    // Seven of them in a bar, so two bars are seven quarter notes.
    let start = Position::from_beat(Beat { bar: 2, beat: 0 }, meter(7, 8));
    assert_eq!(start, Some(Position::from_quarter_notes(7)));
}

#[test]
fn tempo_counts_quarter_notes_in_every_meter() {
    // At 60, a bar of 6/8 lasts three seconds.
    let bar = Position::from_beat(Beat { bar: 1, beat: 0 }, meter(6, 8)).expect("in range");
    let three_seconds = Flicks::new(3 * Flicks::PER_SECOND);
    assert_eq!(bar.time(tempo(60_000)), Some(three_seconds));
}

#[test]
fn what_makes_no_sense_is_refused() {
    assert_eq!(SampleRate::new(0), None);
    assert_eq!(SampleRate::new(SampleRate::MAX.hz() + 1), None);
    assert_eq!(Tempo::from_bpm(0), None);
    assert_eq!(Tempo::from_bpm(u32::MAX), None);
    assert_eq!(Meter::new(0, 4), None);
    assert_eq!(Meter::new(4, 0), None);
}

#[test]
fn what_is_too_far_away_has_no_time() {
    assert_eq!(Flicks::from_sample(u64::MAX, rate(48_000)), None);
    assert_eq!(Position::from_quarter_notes(u32::MAX).time(tempo(1)), None);
    let last = Beat {
        bar: u64::MAX,
        beat: u8::MAX,
    };
    assert_eq!(Position::from_beat(last, meter(u8::MAX, 1)), None);
}

prop_compose! {
    fn any_meter()(numerator in 1..=u8::MAX, denominator in 1..=u8::MAX) -> Meter {
        meter(numerator, denominator)
    }
}

proptest! {
    #[test]
    fn a_sample_lasts_from_its_first_flick_to_the_next_sample(
        sample in 1..1_u64 << 33,
        hz in 1..=SampleRate::MAX.hz(),
    ) {
        if let Some(first) = Flicks::from_sample(sample, rate(hz)) {
            prop_assert_eq!(first.sample(rate(hz)), sample);
            prop_assert_eq!(Flicks::new(first.get() - 1).sample(rate(hz)), sample - 1);
        }
    }

    #[test]
    fn a_position_is_reached_at_its_first_moment(
        quarters in 1..=u32::MAX,
        milli_bpm in 1..=u32::MAX,
    ) {
        let position = Position::from_quarter_notes(quarters);
        if let Some(first) = position.time(tempo(milli_bpm)) {
            prop_assert!(Position::at(first, tempo(milli_bpm)) >= position);
            let before = Flicks::new(first.get() - 1);
            prop_assert!(Position::at(before, tempo(milli_bpm)) < position);
        }
    }

    #[test]
    fn a_beat_starts_where_it_says(
        meter in any_meter(),
        bar in 0..1_u64 << 40,
        beat in any::<u8>(),
    ) {
        let beat = Beat { bar, beat: beat % meter.numerator() };
        let start = Position::from_beat(beat, meter).expect("in range");
        prop_assert_eq!(start.beat(meter), beat);
    }

    #[test]
    fn every_moment_has_a_sample_and_a_beat(
        flicks in any::<u64>(),
        hz in 1..=SampleRate::MAX.hz(),
        milli_bpm in 1..=u32::MAX,
        meter in any_meter(),
    ) {
        let time = Flicks::new(flicks);
        let first = Flicks::from_sample(time.sample(rate(hz)), rate(hz));
        prop_assert!(first.expect("no later than the moment") <= time);
        let position = Position::at(time, tempo(milli_bpm));
        let start = Position::from_beat(position.beat(meter), meter);
        prop_assert!(start.expect("no later than the moment") <= position);
    }
}

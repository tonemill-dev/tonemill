//! What the promises about tempo and positions mean, with known values and with random ones.

use std::num::NonZeroU32;

use proptest::prelude::*;
use tonemill_core::{Flicks, Meter, Position, SampleRate, Tempo, TempoLine, Transport};

fn tempo(milli_bpm: u32) -> Tempo {
    Tempo::from_milli_bpm(milli_bpm).expect("a valid tempo")
}

fn line(from: u32, to: u32, over: Flicks) -> TempoLine {
    TempoLine {
        from: tempo(from),
        to: tempo(to),
        over,
    }
}

/// Music that runs from the start of the clock.
fn running(tempo: impl Into<TempoLine>) -> Transport {
    let meter = Meter::new(4, 4).expect("a valid meter");
    let rate = SampleRate::new(48_000).expect("a valid rate");
    Transport::new(rate, tempo, meter).started(Flicks::ZERO)
}

fn quarters(quarters: i32) -> Position {
    Position::from_quarter_notes(quarters)
}

#[test]
fn a_tempo_counts_quarter_notes_in_a_minute() {
    let music = running(Tempo::from_bpm(90).expect("a valid tempo"));
    assert_eq!(music.position(Flicks::from_seconds(60)), quarters(90));
    assert_eq!(music.time(quarters(3)), Some(Flicks::from_seconds(2)));
}

#[test]
fn a_tempo_that_makes_no_sense_is_refused() {
    assert_eq!(Tempo::from_bpm(0), None);
    assert_eq!(Tempo::from_bpm(u32::MAX), None);
    assert_eq!(Tempo::from_milli_bpm(0), None);
}

#[test]
fn a_tempo_on_its_way_passes_all_between_and_stays_at_the_end() {
    let music = running(line(60_000, 120_000, Flicks::from_seconds(60)));
    assert_eq!(music.tempo(Flicks::from_seconds(0)), tempo(60_000));
    assert_eq!(music.tempo(Flicks::from_seconds(20)), tempo(80_000));
    assert_eq!(music.tempo(Flicks::from_seconds(60)), tempo(120_000));
    assert_eq!(music.tempo(Flicks::from_seconds(600)), tempo(120_000));
    // One thousandth passes in a millisecond, so 1.6 ms are nearer to two of them.
    let shortly_after = Flicks::new(1_128_960);
    assert_eq!(music.tempo(shortly_after).milli_bpm(), 60_002);
    let slower = running(line(120_000, 60_000, Flicks::from_seconds(60)));
    assert_eq!(slower.tempo(shortly_after).milli_bpm(), 119_998);

    // After 20 of 60 seconds the mean so far is 70, and that of the whole way is 90.
    let after_20 = music
        .position(Flicks::from_seconds(20))
        .as_quarter_notes_f64();
    assert!((after_20 - 70.0 / 3.0).abs() < 1e-12);
    assert_eq!(music.position(Flicks::from_seconds(60)), quarters(90));
    assert_eq!(music.position(Flicks::from_seconds(120)), quarters(210));
}

#[test]
fn a_line_goes_over_no_distance_but_not_over_a_negative_or_endless_one() {
    let line = |distance| TempoLine::over_distance(tempo(60_000), tempo(120_000), distance);
    assert_eq!(line(quarters(-1)), None);
    let less_than_a_flick = Position::from_ticks(-1, NonZeroU32::MAX).expect("in range");
    assert_eq!(line(less_than_a_flick), None);
    assert_eq!(line(Position::MAX), None);
    let at_once = line(Position::ZERO).expect("a line without a length");
    assert_eq!(at_once.over, Flicks::ZERO);
}

#[test]
fn a_line_without_a_length_has_arrived() {
    let music = running(line(60_000, 120_000, Flicks::from_seconds(0)));
    assert_eq!(music.tempo(Flicks::from_seconds(0)), tempo(120_000));
    assert_eq!(music.position(Flicks::from_seconds(1)), quarters(2));
}

#[test]
fn positions_can_be_constants() {
    const UPBEAT: Position = Position::from_quarter_notes(-1);
    assert_eq!(UPBEAT, quarters(-1));
}

#[test]
fn positions_add_up_and_stop_at_the_ends_of_their_range() {
    assert_eq!(quarters(1) - quarters(5) + quarters(1), quarters(-3));
    assert_eq!(Position::MAX + quarters(1), Position::MAX);
    let first = Position::ZERO - Position::MAX;
    assert_eq!(first - quarters(1), first);
}

#[test]
fn ticks_are_parts_of_a_quarter_note() {
    let ticks = |ticks, parts| Position::from_ticks(ticks, NonZeroU32::new(parts).expect("not 0"));
    assert_eq!(ticks(960, 480), Some(quarters(2)));
    assert_eq!(ticks(-960, 480), Some(quarters(-2)));
    // Sevenths fall between the smallest steps. Seven of them may be too long, but not short.
    let seventh = ticks(1, 7).expect("in range");
    let seven = (1..7).fold(seventh, |sum, _| sum + seventh);
    assert!(seven >= quarters(1));
    assert!(seven.as_quarter_notes_f64() < 1.0 + 1e-12);
    assert_eq!(ticks(i64::MAX, 1), None);
    assert_eq!(ticks(i64::MIN, 1), None);
}

/// Four hours in which the tempo never stands still. A line covers as much as the sum of the tempos
/// at its ends does in half the time.
#[test]
fn no_rounding_adds_up_while_the_tempo_moves() {
    let mut music = running(tempo(100_000));
    let (mut now, mut exact, mut from) = (0, Position::ZERO, 100_000);
    for i in 0..4 * 3600 {
        // Lengths and tempos with no common measure.
        let over = 2 * (Flicks::PER_SECOND / 2 + 7919 * (i % 101));
        let to = 40_001 + u32::try_from(i * 6_007 % 160_000).expect("small");
        music = music.with_tempo(Flicks::new(now), line(from, to, Flicks::new(over)));
        exact = exact + running(tempo(from + to)).position(Flicks::new(over / 2));
        now += over;
        from = to;
        assert_eq!(music.position(Flicks::new(now)), exact);
    }
}

prop_compose! {
    /// From any tempo to any other, over any time, however absurd.
    fn any_line()(
        from in 1..=u32::MAX,
        to in 1..=u32::MAX,
        over in prop_oneof![Just(0), 0..1_u64 << 45, any::<u64>()],
    ) -> TempoLine {
        line(from, to, Flicks::new(over))
    }
}

proptest! {
    /// The music has moved this far when the line ends, and would not if it were a flick shorter.
    #[test]
    fn a_line_over_a_distance_ends_where_it_says(
        from in 1..=u32::MAX,
        to in 1..=u32::MAX,
        ticks in 0..1_i64 << 40,
        parts in 1..=960_u32,
    ) {
        let parts = NonZeroU32::new(parts).expect("not 0");
        let distance = Position::from_ticks(ticks, parts).expect("in range");
        let line = TempoLine::over_distance(tempo(from), tempo(to), distance);
        // The slowest tempos take longer than there is time.
        prop_assume!(line.is_some());
        let line = line.expect("just seen");
        prop_assert_eq!((line.from, line.to), (tempo(from), tempo(to)));
        prop_assert!(running(line).position(line.over) >= distance);
        if line.over > Flicks::ZERO {
            let over = line.over - Flicks::new(1);
            let shorter = running(TempoLine { over, ..line });
            prop_assert!(shorter.position(over) < distance);
        }
    }

    /// Up to any moment on the way, a line covers as much as its mean tempo until then.
    #[test]
    fn the_way_under_a_line_is_exact(
        mean in 1_000_001..3_000_000_i32,
        difference in -900..900_i32,
        parts in 1..1000_i32,
        elapsed in 0..1_u64 << 54,
    ) {
        // The line changes by `2 * difference` until `elapsed`, and is `parts` times as long.
        let from = mean - difference;
        let to = (from + 2 * difference * parts).unsigned_abs().max(1);
        prop_assume!(from + 2 * difference * parts > 0);
        let over = Flicks::new(elapsed * u64::from(parts.unsigned_abs()));
        let music = running(line(from.unsigned_abs(), to, over));
        let elapsed = Flicks::new(elapsed);
        let steady = running(tempo(mean.unsigned_abs()));
        prop_assert_eq!(music.position(elapsed), steady.position(elapsed));
    }

    /// The application asks for the time of a beat, and a node for the position at each time.
    #[test]
    fn a_position_is_reached_at_its_first_moment(
        line in any_line(),
        ticks in 1..=u32::MAX,
        in_a_quarter_note in 1..=u32::MAX,
    ) {
        let parts = NonZeroU32::new(in_a_quarter_note).expect("not 0");
        let position = Position::from_ticks(ticks.into(), parts).expect("in range");
        let music = running(line);
        if let Some(first) = music.time(position) {
            prop_assert!(music.position(first) >= position);
            prop_assert!(music.position(Flicks::new(first.get() - 1)) < position);
        } else {
            prop_assert!(music.position(Flicks::new(u64::MAX)) < position);
        }
    }

    #[test]
    fn a_line_stays_between_its_ends(line in any_line(), time in any::<u64>()) {
        let tempo = running(line).tempo(Flicks::new(time));
        prop_assert!(tempo >= line.from.min(line.to) && tempo <= line.from.max(line.to));
    }
}

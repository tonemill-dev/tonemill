//! What the application and a node learn from the transport, with known music and with random music.

use std::num::NonZeroU32;

use proptest::prelude::*;
use tonemill_core::{
    Bars, Beat, ControlStep, Flicks, Meter, Position, SampleRate, Tempo, TempoLine, Transport,
    TransportBuffer, Transports,
};

fn bpm(bpm: u32) -> Tempo {
    Tempo::from_bpm(bpm).expect("a valid tempo")
}

fn quarters(quarters: i32) -> Position {
    Position::from_quarter_notes(quarters)
}

fn ticks(ticks: i64, parts: u32) -> Position {
    let parts = NonZeroU32::new(parts).expect("not 0");
    Position::from_ticks(ticks, parts).expect("in range")
}

fn bars(numerator: u8, denominator: u8) -> Bars {
    Meter::new(numerator, denominator)
        .expect("a valid meter")
        .into()
}

fn at_48_khz() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// Music in 4/4 at 60, so that a beat lasts a second.
fn standing() -> Transport {
    standing_at(at_48_khz())
}

fn standing_at(rate: SampleRate) -> Transport {
    Transport::new(rate, bpm(60), bars(4, 4))
}

#[test]
fn music_that_stands_still_reaches_nothing_and_keeps_its_tempo() {
    let start = standing();
    assert!(!start.is_running());
    assert_eq!(start.position(Flicks::from_seconds(100)), Position::ZERO);
    assert_eq!(start.time(Position::ZERO), None);
    assert_eq!(start.tempo(Flicks::from_seconds(100)), bpm(60));
    assert_eq!(start.bars(), bars(4, 4));
}

#[test]
fn music_goes_on_where_it_stopped() {
    let first = standing().started(Flicks::from_seconds(2));
    assert!(first.is_running());
    assert_eq!(first.since(), Flicks::from_seconds(2));
    assert_eq!(first.time(quarters(0)), Some(Flicks::from_seconds(2)));
    assert_eq!(first.time(quarters(3)), Some(Flicks::from_seconds(5)));

    let stopped = first.stopped(Flicks::from_seconds(5));
    assert_eq!(stopped.position(Flicks::from_seconds(50)), quarters(3));
    let again = stopped.started(Flicks::from_seconds(60));
    assert_eq!(again.position(Flicks::from_seconds(61)), quarters(4));
    // It has not been there yet when it stopped, so it sounds now.
    assert_eq!(again.time(quarters(3)), Some(Flicks::from_seconds(60)));
    assert_eq!(again.time(quarters(2)), None);
}

#[test]
fn a_loop_jumps_back_and_leaves_the_bars_where_they_are() {
    let music = standing().started(Flicks::from_seconds(0));
    // From the middle of bar 2 to the last beat of bar 0.
    let looped = music.moved_to(Flicks::from_seconds(10), quarters(3));
    assert_eq!(
        music.beat(Flicks::from_seconds(9)),
        Beat { bar: 2, beat: 1 }
    );
    assert_eq!(
        looped.beat(Flicks::from_seconds(10)),
        Beat { bar: 0, beat: 3 }
    );
    assert_eq!(
        looped.beat(Flicks::from_seconds(11)),
        Beat { bar: 1, beat: 0 }
    );
    assert_eq!(looped.time(quarters(3)), Some(Flicks::from_seconds(10)));
    assert_eq!(looped.time(quarters(2)), None);
}

#[test]
fn a_change_of_the_meter_disturbs_no_tempo_on_its_way() {
    let faster = TempoLine {
        from: bpm(60),
        to: bpm(120),
        over: Flicks::from_seconds(10),
    };
    let music = standing()
        .with_tempo(Flicks::from_seconds(0), faster)
        .started(Flicks::from_seconds(0));
    let waltz = Bars {
        line: quarters(4),
        number: 1,
        ..bars(3, 4)
    };
    let changed = music.with_bars(Flicks::new(2_500_000_007), waltz);
    for second in 4..20 {
        let time = Flicks::from_seconds(second);
        assert_eq!(changed.position(time), music.position(time));
        assert_eq!(changed.tempo(time), music.tempo(time));
    }
    assert_eq!(
        changed.beat(Flicks::from_seconds(10)),
        Beat { bar: 4, beat: 2 }
    );
}

#[test]
fn a_tempo_on_its_way_moves_on_while_the_music_stops_and_jumps() {
    let faster = TempoLine {
        from: bpm(60),
        to: bpm(120),
        over: Flicks::from_seconds(10),
    };
    let music = standing()
        .started(Flicks::from_seconds(0))
        .with_tempo(Flicks::from_seconds(0), faster)
        .stopped(Flicks::from_seconds(2))
        .started(Flicks::from_seconds(4))
        .moved_to(Flicks::from_seconds(5), quarters(100));
    assert_eq!(music.tempo(Flicks::from_seconds(5)), bpm(90));
    // The mean of the other half of the way is 105, which makes 8 3/4 beats in 5 seconds.
    assert_eq!(
        music.position(Flicks::from_seconds(10)),
        quarters(100) + ticks(35, 4)
    );
}

#[test]
fn an_earlier_time_counts_as_that_of_the_last_change() {
    let music = standing().started(Flicks::from_seconds(5));
    assert_eq!(
        music.position(Flicks::from_seconds(1)),
        music.position(Flicks::from_seconds(5))
    );
    assert_eq!(
        music.with_tempo(Flicks::from_seconds(1), bpm(90)).since(),
        Flicks::from_seconds(5)
    );
}

#[test]
fn what_the_clock_never_reaches_has_no_time() {
    let slow = Tempo::from_milli_bpm(1).expect("a valid tempo");
    let music = Transport::new(at_48_khz(), slow, bars(4, 4)).started(Flicks::from_seconds(0));
    assert_eq!(music.time(quarters(i32::MAX)), None);
    let late = music.started(Flicks::MAX);
    assert_eq!(late.time(quarters(1)), None);
}

#[test]
fn music_that_reaches_the_last_position_stays_there() {
    let music = standing()
        .moved_to(Flicks::ZERO, Position::MAX - quarters(1))
        .started(Flicks::ZERO);
    assert_eq!(music.position(Flicks::from_seconds(5)), Position::MAX);
}

#[test]
fn a_value_says_from_which_position_on_it_answers() {
    let start = standing().started(Flicks::from_seconds(1));
    let jump = start.moved_to(Flicks::from_seconds(3), quarters(8));
    assert_eq!(jump.first_position(), quarters(8));
    assert_eq!(jump.time(jump.first_position()), Some(jump.since()));

    let faster = start.with_tempo(Flicks::from_seconds(3), bpm(120));
    assert!(faster.first_position() > quarters(1));
    assert_eq!(faster.time(faster.first_position()), Some(faster.since()));
    assert_eq!(faster.time(quarters(1)), None);
}

/// What a change does.
#[derive(Debug, Clone, Copy)]
enum Change {
    Tempo(TempoLine),
    Bars(Bars),
    Pause { flicks: u64 },
    Jump(i32),
}

#[derive(Debug, Clone, Copy)]
enum When {
    /// At the beat that is this far away, and so many flicks beside it.
    Beat(i32, i64),
    /// At any time.
    After(u64),
}

prop_compose! {
    fn any_line()(from in 1000..400_000_u32, to in 1000..400_000_u32, over in 0..1_u64 << 34) -> TempoLine {
        let tempo = |milli_bpm| Tempo::from_milli_bpm(milli_bpm).expect("a valid tempo");
        TempoLine { from: tempo(from), to: tempo(to), over: Flicks::new(over) }
    }
}

fn any_change() -> impl Strategy<Value = Change> {
    prop_oneof![3 => any_steady_change(), 1 => (-20..20).prop_map(Change::Jump)]
}

/// One with which the music goes on.
fn any_steady_change() -> impl Strategy<Value = Change> {
    prop_oneof![
        any_line().prop_map(Change::Tempo),
        (1..20_u8, 1..20_u8).prop_map(|(n, d)| Change::Bars(bars(n, d))),
        (0..3_u64).prop_map(|flicks| Change::Pause { flicks }),
    ]
}

fn any_time() -> impl Strategy<Value = When> {
    prop_oneof![
        (0..4, -2..=2_i64).prop_map(|(beat, beside)| When::Beat(beat, beside)),
        (0..4, -30_000..30_000_i64).prop_map(|(beat, beside)| When::Beat(beat, beside)),
        (0..1_u64 << 32).prop_map(When::After),
    ]
}

/// The values of a piece, in their order.
fn plan(rate: SampleRate, changes: &[(When, Change)]) -> Vec<Transport> {
    let mut values = vec![standing_at(rate).started(Flicks::from_seconds(1))];
    for &(when, change) in changes {
        let last = values[values.len() - 1];
        let time = match when {
            When::Beat(ahead, beside) => {
                let here = last.position(last.since()).as_quarter_notes_f64();
                #[expect(clippy::cast_possible_truncation, reason = "a whole number")]
                let beat = quarters(here.ceil() as i32 + ahead);
                let time = last.time(beat).unwrap_or(last.since()).get();
                Flicks::new(time.saturating_add_signed(beside))
            }
            When::After(flicks) => Flicks::new(last.since().get() + flicks),
        };
        match change {
            Change::Tempo(line) => values.push(last.with_tempo(time, line)),
            Change::Bars(bars) => values.push(last.with_bars(time, bars)),
            Change::Pause { flicks } => {
                let stopped = last.stopped(time);
                let again = Flicks::new(stopped.since().get() + flicks);
                values.extend([stopped, stopped.started(again)]);
            }
            Change::Jump(to) => values.push(last.moved_to(time, quarters(to))),
        }
    }
    values
}

/// The application plans ahead, and sends a click for each beat.
fn sent_clicks(values: &[Transport], end: u64) -> Vec<(Beat, u64)> {
    let next = values
        .iter()
        .skip(1)
        .map(|next| next.since().sample(next.rate()));
    let ends = next.chain([end]).map(|next| next.min(end));
    values
        .iter()
        .zip(ends)
        .flat_map(|(value, end)| value.beats(0..end))
        .collect()
}

/// A node gets the changes with the steps, and clicks on each beat.
fn node_clicks(values: &[Transport], step: ControlStep, end: u64) -> Vec<(Beat, u64)> {
    let rate = values[0].rate();
    let mut buffer = TransportBuffer::new(step, standing_at(rate));
    let mut waiting = values.iter().peekable();
    let mut heard = Vec::new();
    for first in (0..end).step_by(step.samples()) {
        buffer.next_step(first);
        let next = first + step.samples() as u64;
        while let Some(value) = waiting.next_if(|value| value.since().sample(rate) < next) {
            buffer.change(*value);
        }
        let Transports {
            at_start, changes, ..
        } = buffer.read(0..step.samples());
        let (mut begin, mut present) = (first, at_start);
        for change in changes {
            heard.extend(present.beats(begin..change.sample));
            (begin, present) = (change.sample, change.transport);
        }
        heard.extend(present.beats(begin..next));
    }
    heard.retain(|(_, sample)| *sample < end);
    heard
}

/// Somebody who looks at the position at each sample, and notes when it has reached the next
/// quarter note.
fn watched_clicks(changes: &[(When, Change)], values: &[Transport], end: u64) -> Vec<u64> {
    let rate = values[0].rate();
    let (mut heard, mut quarter, mut present) = (Vec::new(), 0, 0);
    for sample in values[0].since().sample(rate)..end {
        while values
            .get(present + 1)
            .is_some_and(|next| next.since().sample(rate) <= sample)
        {
            if let Change::Jump(to) = changes[present].1 {
                quarter = to;
            }
            present += 1;
        }
        let position = values[present].position(Flicks::from_sample(sample, rate));
        while quarters(quarter) <= position {
            heard.push(sample);
            quarter += 1;
        }
    }
    heard
}

/// One control step of 32 samples that begins after a second, with changes at these samples of it
/// and the flicks between them.
fn in_a_step(before: Transport, changes: &[Transport]) -> TransportBuffer {
    let step = ControlStep::for_rate(at_48_khz());
    let mut buffer = TransportBuffer::new(step, before);
    buffer.next_step(48_000);
    for change in changes {
        buffer.change(*change);
    }
    buffer
}

/// The time of a sample of that step.
fn frame(frame: u64) -> Flicks {
    Flicks::from_sample(48_000 + frame, at_48_khz())
}

fn samples_and_jumps(buffer: &TransportBuffer) -> Vec<(u64, bool)> {
    let changes = buffer.read(0..32).changes.iter();
    changes
        .map(|change| (change.sample - 48_000, change.is_jump))
        .collect()
}

#[test]
fn only_a_change_of_the_position_is_a_jump() {
    let start = standing().started(frame(1));
    let faster = start.with_tempo(frame(2), bpm(200));
    let waltz = faster.with_bars(frame(3), bars(3, 4));
    let jump = waltz.moved_to(frame(4), quarters(9));
    let stop = jump.stopped(frame(5));
    let buffer = in_a_step(standing(), &[start, faster, waltz, jump, stop]);
    let expected = [(1, false), (2, false), (3, false), (4, true), (5, false)];
    assert_eq!(samples_and_jumps(&buffer), expected);
}

#[test]
fn a_change_between_two_samples_holds_from_the_second() {
    let between = Flicks::new(frame(7).get() + 1);
    let buffer = in_a_step(standing(), &[standing().started(between)]);
    assert_eq!(samples_and_jumps(&buffer), [(8, false)]);
}

#[test]
fn a_change_for_a_later_step_stays_within_this_one() {
    let buffer = in_a_step(standing(), &[standing().started(frame(100))]);
    assert_eq!(samples_and_jumps(&buffer), [(31, false)]);
}

#[test]
fn a_late_change_counts_as_on_time() {
    // The music should have started half a second before the step.
    let start = standing().started(Flicks::new(Flicks::PER_SECOND / 2));
    let buffer = in_a_step(standing(), &[start]);
    assert_eq!(samples_and_jumps(&buffer), [(0, true)]);
    let heard = buffer.read(0..32).at_start;
    assert_eq!(heard.position(frame(0)), ticks(1, 2));
    assert_eq!(
        heard.time(quarters(1)),
        Some(Flicks::new(Flicks::PER_SECOND / 2 * 3))
    );

    // Late as well, but it moves nothing.
    let waltz = start.with_bars(Flicks::new(Flicks::PER_SECOND / 4 * 3), bars(3, 4));
    assert_eq!(samples_and_jumps(&in_a_step(start, &[waltz])), [(0, false)]);
}

#[test]
fn of_two_changes_at_one_sample_the_second_holds_and_the_jump_of_the_first_is_told() {
    let jump = standing().moved_to(frame(3), quarters(8));
    let start = jump.started(frame(3));
    let buffer = in_a_step(standing(), &[jump, start]);
    assert_eq!(samples_and_jumps(&buffer), [(3, true)]);
    assert_eq!(buffer.present(), start);
}

#[test]
fn a_stretch_shows_what_holds_at_its_start_and_changes_within_it() {
    let start = standing().started(frame(4));
    let stop = start.stopped(frame(8));
    let mut buffer = in_a_step(standing(), &[start, stop]);
    let seen = |buffer: &TransportBuffer, frames| {
        let transports = buffer.read(frames);
        (transports.at_start.is_running(), transports.changes.len())
    };
    assert_eq!(seen(&buffer, 0..4), (false, 0));
    assert_eq!(seen(&buffer, 0..5), (false, 1));
    // The change at the first sample already holds, and is there to be seen.
    assert_eq!(seen(&buffer, 4..8), (true, 1));
    assert_eq!(seen(&buffer, 5..8), (true, 0));
    assert_eq!(seen(&buffer, 5..32), (true, 1));
    buffer.next_step(48_032);
    assert_eq!(seen(&buffer, 0..32), (false, 0));
}

/// No sample is left for a beat if the music stops before the next one, and it does not come when
/// the music goes on either.
#[test]
fn a_beat_on_the_sample_of_a_stop_is_not_heard() {
    let a_flick = Flicks::new(1);
    let start = standing().started(a_flick);
    let beat = start.time(quarters(1)).expect("it runs");
    assert_eq!(beat, frame(0) + a_flick);
    let clicks = |time: Flicks| {
        let stop = start.stopped(time);
        let again = stop.started(frame(9));
        sent_clicks(&[start, stop, again], 90_000)
    };
    let first = (Beat { bar: 0, beat: 0 }, 1);
    assert_eq!(clicks(beat + a_flick), [first]);
    // At the time of the stop itself, the music has yet to get there.
    assert_eq!(clicks(beat), [first, (Beat { bar: 0, beat: 1 }, 48_009)]);
}

#[test]
fn a_change_given_after_a_later_one_applies_with_it() {
    let later = standing().moved_to(frame(9), quarters(1));
    let earlier = standing().moved_to(frame(4), quarters(2));
    let buffer = in_a_step(standing(), &[later, earlier]);
    assert_eq!(samples_and_jumps(&buffer), [(9, true)]);
    assert_eq!(buffer.present(), earlier);
}

#[test]
fn a_flood_of_changes_leaves_the_last_one() {
    let mut last = standing();
    let mut flood = Vec::new();
    for i in 0..1000 {
        last = last.moved_to(Flicks::new(frame(0).get() + i * 1000), quarters(1));
        flood.push(last);
    }
    let buffer = in_a_step(standing(), &flood);
    assert!(buffer.read(0..32).changes.len() <= 32);
    assert_eq!(buffer.present(), last);
}

proptest! {
    /// At any rate and with any step, whatever the music does and whenever it does it.
    #[test]
    fn the_application_and_a_node_find_the_same_beats_at_the_same_samples(
        changes in prop::collection::vec((any_time(), any_change()), 0..8),
        hz in 50..2000_u32,
        power in 0..8_u32,
    ) {
        let step = ControlStep::new(1 << power).expect("a power of two");
        let values = plan(SampleRate::new(hz).expect("a valid rate"), &changes);
        let end = u64::from(hz) * 10;
        prop_assert_eq!(node_clicks(&values, step, end), sent_clicks(&values, end));
    }

    /// Each beat is found once and at the first sample that has reached it, also if the tempo
    /// changes on the beat or between it and the sample.
    #[test]
    fn beats_are_where_the_position_reaches_them(
        changes in prop::collection::vec((any_time(), any_change()), 0..8),
        hz in 50..500_u32,
    ) {
        // Without pauses, and with a quarter note for each beat.
        let changes: Vec<_> = changes
            .into_iter()
            .filter_map(|(when, change)| match change {
                Change::Pause { .. } => None,
                Change::Bars(old) => {
                    Some((when, Change::Bars(bars(old.meter.numerator(), 4))))
                }
                other => Some((when, other)),
            })
            .collect();
        let values = plan(SampleRate::new(hz).expect("a valid rate"), &changes);
        let end = u64::from(hz) * 10;
        let sent: Vec<_> = sent_clicks(&values, end).iter().map(|(_, sample)| *sample).collect();
        prop_assert_eq!(sent, watched_clicks(&changes, &values, end));
    }

    /// Where one value ends, the next one goes on.
    #[test]
    fn the_music_moves_on_through_changes(
        changes in prop::collection::vec((any_time(), any_steady_change()), 1..12),
    ) {
        for pair in plan(at_48_khz(), &changes).windows(2) {
            let time = pair[1].since();
            prop_assert_eq!(pair[0].position(time), pair[1].position(time));
        }
    }

    /// Also after jumps to anywhere, and while the tempo moves.
    #[test]
    fn a_position_has_a_time_and_the_time_that_position(
        changes in prop::collection::vec((any_time(), any_change()), 0..4),
        jump in any::<i32>(),
        later in 0..1_u64 << 33,
        ahead in 0..1_000_000_i64,
    ) {
        let values = plan(at_48_khz(), &changes);
        let last = values[values.len() - 1];
        let music = last.moved_to(Flicks::new(last.since().get() + later), quarters(jump));
        let position = quarters(jump) + ticks(ahead, 7919);
        let time = music.time(position).expect("it runs");
        prop_assert!(music.position(time) >= position);
        if time > music.since() {
            prop_assert!(music.position(Flicks::new(time.get() - 1)) < position);
        }
    }
}

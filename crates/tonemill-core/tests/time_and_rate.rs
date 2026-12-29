//! Times and rates: what an application can send in two units, and what a node hears of it while the
//! tempo moves.

mod errors;
mod simple;

use errors::chain;
use proptest::prelude::*;
use simple::{
    CARRIES, CV_OUT, Carried, DEPTH, HEIGHT, OUT, PACE, PLAIN_CV_OUT, RATE, TIME, registry,
};
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::{Condition, Phase};
use tonemill_core::control::{ControlSide, Core, SendError, When};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
use tonemill_core::live::{Cv, LiveValue};
use tonemill_core::node::Session;
use tonemill_core::nodes::sink;
use tonemill_core::parameter::{
    Description, Descriptions, Key, ParameterType, Value, ValueErrorKind,
};
use tonemill_core::unit::{Hertz, Octaves, QuarterNotes, Rate, Ratio, Seconds, Time, Unit};
use tonemill_core::{Audio, Flicks, Meter, Position, SampleRate, Tempo, TempoLine, Transport};

fn seconds(seconds: u64) -> Flicks {
    Flicks::from_seconds(seconds)
}

fn bpm(bpm: u32) -> Tempo {
    Tempo::from_bpm(bpm).expect("not 0")
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// At 120 beats a minute, where a quarter note lasts half a second.
fn transport() -> Transport {
    let meter = Meter::new(4, 4).expect("a valid meter");
    Transport::new(rate(), bpm(120), meter)
}

/// From 60 to 240 beats a minute within ten seconds.
fn faster() -> Transport {
    let line = TempoLine {
        from: bpm(60),
        to: bpm(240),
        over: seconds(10),
    };
    transport().with_tempo(Flicks::new(0), line)
}

// What the audio side computes.

/// A time or a rate as its node plays it.
#[derive(Clone)]
struct Playing {
    parameters: Descriptions,
    live: LiveValue,
    transport: Transport,
}

impl Playing {
    fn new(description: Description, transport: Transport) -> Self {
        let parameters = Descriptions::parameters([description]).expect("one name");
        let description = parameters.iter().next().expect("one parameter");
        let default = description.default_value(0).expect("a default");
        let first = parameters
            .check(description.name(), 0, default)
            .expect("a possible default");
        let live = LiveValue::new(description, first, Flicks::new(0), &transport);
        Self {
            parameters,
            live,
            transport,
        }
    }

    /// From 0.1 to 4 seconds, or up to 16 quarter notes.
    fn time(first: impl Into<Time>, transport: Transport) -> Self {
        let own = Seconds(0.1)..=Seconds(4.0);
        let quarter_notes = QuarterNotes(0.0)..=QuarterNotes(16.0);
        let time = Description::time(TIME, "What it does.", own, quarter_notes, first.into());
        Self::new(time.expect("valid ranges"), transport)
    }

    /// Up to 8 Hz, or from 1/4 to 16 quarter notes.
    fn rate(first: impl Into<Rate>, transport: Transport) -> Self {
        let own = Hertz(0.0)..=Hertz(8.0);
        let quarter_notes = QuarterNotes(0.25)..=QuarterNotes(16.0);
        let rate = Description::rate(RATE, "What it does.", own, quarter_notes, first.into());
        Self::new(rate.expect("valid ranges"), transport)
    }

    fn name(&self) -> String {
        let mut names = self.parameters.iter().map(Description::name);
        names.next().expect("one parameter").to_owned()
    }

    fn set(&mut self, value: impl Into<Value>) {
        let value = self.parameters.check(&self.name(), 0, &value.into());
        assert_eq!(self.live.set(value.expect("a possible value")), None);
    }

    /// Goes in a straight line to a number in some seconds.
    fn go(&mut self, unit: Unit, from: u64, to: u64, number: f64) {
        let points = [Point::new(seconds(to), number, Shape::Linear)];
        let curve = Curve::new_in(unit, seconds(from), points).expect("a valid curve");
        let curve = self.parameters.check_curve(&self.name(), 0, curve);
        let curve = curve.expect("a curve in the range");
        let over = self.live.follow(curve, Flicks::new(0), &self.transport);
        assert_eq!(over, None);
    }

    /// The value at the end of a step that ends after so many seconds.
    fn at(&mut self, end: u64, cv: Option<Cv>) -> f64 {
        let _ = self.live.step(seconds(end), &self.transport, cv);
        self.live.reading().now
    }

    fn cycle(&self) -> Option<f64> {
        self.live.cycle().map(|cycle| cycle.0)
    }
}

#[track_caller]
fn assert_close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-12 * b.abs(), "{a} is not {b}");
}

#[test]
fn a_node_hears_seconds_and_hertz_whatever_was_sent() {
    let mut time = Playing::time(QuarterNotes(1.0), transport());
    // Also before its first step.
    assert_eq!(time.live.reading().now, 0.5);
    assert_eq!(time.at(1, None), 0.5);
    time.set(QuarterNotes(0.75));
    assert_eq!(time.at(2, None), 0.375);
    time.set(Seconds(0.3));
    assert_eq!(time.at(3, None), 0.3);

    let mut rate = Playing::rate(QuarterNotes(4.0), transport());
    assert_eq!((rate.at(1, None), rate.cycle()), (0.5, Some(4.0)));
    // A shorter cycle is faster.
    rate.set(QuarterNotes(0.5));
    assert_eq!((rate.at(2, None), rate.cycle()), (4.0, Some(0.5)));
    rate.set(Hertz(3.0));
    assert_eq!((rate.at(3, None), rate.cycle()), (3.0, None));
}

#[test]
fn quarter_notes_follow_the_tempo_and_seconds_do_not() {
    let mut in_notes = Playing::time(QuarterNotes(1.0), faster());
    let mut in_seconds = Playing::time(Seconds(1.0), faster());
    let mut cycle = Playing::rate(QuarterNotes(2.0), faster());
    let mut before = 1.0;
    for second in 1..12 {
        let tempo = f64::from(u32::try_from(second.min(10)).expect("small")) * 18.0 + 60.0;
        let now = in_notes.at(second, None);
        assert_close(now, 60.0 / tempo);
        // It goes on from where it was.
        assert_eq!(in_notes.live.reading().before, before);
        before = now;
        assert_close(cycle.at(second, None), tempo / 120.0);
        assert_eq!(cycle.cycle(), Some(2.0));
        assert_eq!(in_seconds.at(second, None), 1.0);
    }
    assert_eq!(before, 0.25);
    // Another tempo reaches also what stands still.
    in_notes.transport = transport().with_tempo(seconds(11), bpm(100));
    assert_eq!(in_notes.at(12, None), 0.6);
}

#[test]
fn the_tempo_is_known_while_the_music_stands() {
    let stands = transport();
    assert!(!stands.is_running());
    let runs = stands.started(Flicks::new(0));
    let stopped = runs.stopped(seconds(1));
    for transport in [stands, runs, stopped] {
        let mut time = Playing::time(QuarterNotes(1.5), transport);
        assert_eq!(time.at(3, None), 0.75);
    }
}

#[test]
fn an_octave_is_twice_the_time_and_twice_the_speed_in_both_units() {
    let up = Some(Cv::Moves(1.0));
    let down = Some(Cv::Moves(-1.0));
    for first in [Time::Seconds(0.5), Time::QuarterNotes(1.0)] {
        let mut time = Playing::time(first, transport());
        assert_eq!((time.at(1, up), time.at(2, down)), (1.0, 0.25));
    }
    for first in [Rate::Hertz(0.5), Rate::Cycle(QuarterNotes(4.0))] {
        let mut rate = Playing::rate(first, transport());
        assert_eq!((rate.at(1, up), rate.at(2, down)), (1.0, 0.25));
    }
    // A cycle that is passed twice as fast is half as long.
    let mut rate = Playing::rate(QuarterNotes(4.0), transport());
    rate.at(1, up);
    assert_eq!(rate.cycle(), Some(2.0));
    rate.at(2, down);
    assert_eq!(rate.cycle(), Some(8.0));
}

#[test]
fn cv_can_replace_the_base_in_either_unit() {
    let notes = |number| Some(Cv::Replaces(number, Unit::QuarterNotes));
    let mut time = Playing::time(Seconds(1.0), transport());
    assert_eq!(time.at(1, notes(3.0)), 1.5);
    assert_eq!(time.at(2, Some(Cv::Replaces(3.0, Unit::Seconds))), 3.0);
    // Without CV the base is there again.
    assert_eq!(time.at(3, None), 1.0);

    for first in [Rate::Hertz(1.0), Rate::Cycle(QuarterNotes(2.0))] {
        let mut rate = Playing::rate(first, transport());
        assert_eq!((rate.at(1, notes(0.5)), rate.cycle()), (4.0, Some(0.5)));
        let hertz = Some(Cv::Replaces(3.0, Unit::Hertz));
        assert_eq!((rate.at(2, hertz), rate.cycle()), (3.0, None));
        // No cycle is so short, and none lasts less than nothing.
        assert_eq!((rate.at(3, notes(0.0)), rate.cycle()), (8.0, Some(0.25)));
        assert_eq!((rate.at(4, notes(-1.0)), rate.cycle()), (8.0, Some(0.25)));
        assert_eq!((rate.at(5, notes(99.0)), rate.cycle()), (0.125, Some(16.0)));
        // What is not a number leaves the base alone, and so does what counts something else.
        assert_eq!(rate.at(6, notes(f64::NAN)), 1.0);
        for unit in [Unit::Semitones, Unit::Seconds, Unit::Plain] {
            assert_eq!(rate.at(7, Some(Cv::Replaces(4.0, unit))), 1.0);
        }
    }
}

#[test]
fn a_movement_begins_where_the_value_stands_in_the_other_unit() {
    // A second is two quarter notes at the beginning, and four quarter notes are two seconds.
    let mut time = Playing::time(Seconds(1.0), transport());
    time.go(Unit::QuarterNotes, 0, 4, 4.0);
    assert_eq!(
        [1, 2, 3, 4].map(|end| time.at(end, None)),
        [1.25, 1.5, 1.75, 2.0]
    );

    let mut time = Playing::time(QuarterNotes(2.0), transport());
    time.go(Unit::Seconds, 0, 4, 3.0);
    assert_eq!(
        [1, 2, 4, 5].map(|end| time.at(end, None)),
        [1.5, 2.0, 3.0, 3.0]
    );

    // Twice a second is a quarter note.
    let mut rate = Playing::rate(Hertz(2.0), transport());
    rate.go(Unit::QuarterNotes, 0, 3, 4.0);
    let cycles = [1, 2, 3].map(|end| {
        rate.at(end, None);
        rate.cycle()
    });
    assert_eq!(cycles, [Some(2.0), Some(3.0), Some(4.0)]);

    let mut rate = Playing::rate(QuarterNotes(1.0), transport());
    rate.go(Unit::Hertz, 0, 2, 4.0);
    assert_eq!([1, 2].map(|end| rate.at(end, None)), [3.0, 4.0]);
}

#[test]
fn the_other_unit_counts_at_the_tempo_of_the_beginning() {
    // After five seconds, at 150 beats a minute, a quarter note lasts 0.4 seconds.
    let mut time = Playing::time(Seconds(2.0), faster());
    time.go(Unit::QuarterNotes, 5, 7, 9.0);
    // Half of the way later there are 7, at 186.
    assert_close(time.at(6, None), 7.0 * 60.0 / 168.0);

    let mut time = Playing::time(QuarterNotes(5.0), faster());
    time.go(Unit::Seconds, 5, 7, 3.0);
    assert_close(time.at(6, None), 2.5);
}

#[test]
fn a_movement_in_the_same_unit_needs_no_tempo() {
    let mut time = Playing::time(QuarterNotes(2.0), faster());
    time.go(Unit::QuarterNotes, 5, 7, 6.0);
    assert_close(time.at(6, None), 4.0 * 60.0 / 168.0);
}

#[test]
fn what_has_no_counterpart_begins_at_the_end_of_the_range() {
    // Nothing that repeats never has a length.
    for nothing in [0.0, -0.0] {
        let mut rate = Playing::rate(Hertz(nothing), transport());
        rate.go(Unit::QuarterNotes, 0, 2, 4.0);
        rate.at(1, None);
        assert_eq!(rate.cycle(), Some(10.0));
    }
    // 8 Hz would be a sixteenth of a quarter note at this tempo.
    let slow = transport().with_tempo(Flicks::new(0), bpm(30));
    let mut rate = Playing::rate(Hertz(8.0), slow);
    rate.go(Unit::QuarterNotes, 0, 2, 4.25);
    rate.at(1, None);
    assert_eq!(rate.cycle(), Some(2.25));
    // 16 quarter notes last 32 seconds, and nothing at all is too short.
    let mut time = Playing::time(QuarterNotes(16.0), slow);
    time.go(Unit::Seconds, 0, 2, 2.0);
    assert_eq!(time.at(1, None), 3.0);
    let mut time = Playing::time(QuarterNotes(0.0), slow);
    time.go(Unit::Seconds, 0, 2, 2.1);
    assert_close(time.at(1, None), 1.1);
}

#[test]
fn a_time_beyond_its_range_is_held_until_the_tempo_brings_it_back() {
    let mut time = Playing::time(QuarterNotes(8.0), transport());
    // Exactly at the end of the range.
    assert_eq!(time.at(1, None), 4.0);
    assert!(!time.live.is_held());
    time.transport = transport().with_tempo(seconds(1), bpm(60));
    assert_eq!(time.at(2, None), 4.0);
    assert!(time.live.is_held());
    // CV acts on what it would be.
    assert_eq!(time.at(3, Some(Cv::Moves(-1.0))), 4.0);
    assert!(!time.live.is_held());
    assert_eq!(time.at(4, Some(Cv::Moves(-2.0))), 2.0);
    assert!(!time.live.is_held());
    assert_eq!(time.at(5, Some(Cv::Moves(1.0))), 4.0);
    assert!(time.live.is_held());
    // It has no part in what takes its place.
    assert_eq!(time.at(6, Some(Cv::Replaces(1.0, Unit::Seconds))), 1.0);
    assert!(!time.live.is_held());
    time.transport = transport().with_tempo(seconds(6), bpm(240));
    assert_eq!(time.at(7, None), 2.0);
    assert!(!time.live.is_held());

    // Too short as well.
    time.set(QuarterNotes(0.25));
    assert_eq!(time.at(8, None), 0.1);
    assert!(time.live.is_held());
}

#[test]
fn only_the_tempo_counts_as_holding() {
    let mut time = Playing::time(QuarterNotes(6.0), transport());
    assert_eq!(time.at(1, Some(Cv::Moves(3.0))), 4.0);
    assert!(!time.live.is_held());
    let mut time = Playing::time(Seconds(4.0), transport());
    assert_eq!(time.at(1, Some(Cv::Moves(1.0))), 4.0);
    assert!(!time.live.is_held());
    let notes = Some(Cv::Replaces(16.0, Unit::QuarterNotes));
    assert_eq!(time.at(2, notes), 4.0);
    assert!(!time.live.is_held());
}

#[test]
fn a_cycle_lasts_as_long_as_the_rate_says() {
    let at_tempo = |tempo| transport().with_tempo(Flicks::new(0), bpm(tempo));
    // Half a quarter note at 60 beats a minute is 2 Hz, and two octaves more are 8 Hz, also where no
    // cycle that is sent can be so short.
    let mut rate = Playing::rate(QuarterNotes(0.5), at_tempo(60));
    assert_eq!(rate.at(1, Some(Cv::Moves(2.0))), 8.0);
    assert_eq!(rate.cycle(), Some(0.125));
    // The range in hertz is the end for both.
    assert_eq!(rate.at(2, Some(Cv::Moves(4.0))), 8.0);
    assert_eq!(rate.cycle(), Some(0.125));
    let mut rate = Playing::rate(QuarterNotes(0.25), at_tempo(240));
    assert_eq!((rate.at(1, None), rate.cycle()), (8.0, Some(0.5)));
    assert!(rate.live.is_held());
    // However far CV goes, a cycle is a number.
    assert_eq!(rate.at(2, Some(Cv::Moves(-5000.0))), 0.0);
    assert_eq!(rate.cycle(), Some(f64::MAX));
}

#[test]
fn a_value_on_the_limit_is_not_held_however_it_is_rounded() {
    // Each is a tenth of a second, or 8 Hz, but not as a number of 64 bits.
    for tempo in 60..400 {
        let transport = transport().with_tempo(Flicks::new(0), bpm(tempo));
        for limit in [0.1, 4.0] {
            let notes = limit * f64::from(tempo) / 60.0;
            if notes <= 16.0 {
                let mut time = Playing::time(QuarterNotes(notes), transport);
                assert_close(time.at(1, None), limit);
                assert!(!time.live.is_held(), "{notes} at {tempo}");
            }
        }
        let notes = f64::from(tempo) / 480.0;
        if notes >= 0.25 {
            let mut rate = Playing::rate(QuarterNotes(notes), transport);
            assert_close(rate.at(1, None), 8.0);
            assert!(!rate.live.is_held(), "{notes} at {tempo}");
        }
    }
    // A millionth more is too much.
    let mut time = Playing::time(QuarterNotes(8.000_008), transport());
    time.at(1, None);
    assert!(time.live.is_held());
}

proptest! {
    /// Whatever stands there goes on without a jump when a movement in the other unit begins.
    #[test]
    fn no_movement_begins_with_a_jump(
        first in 0.5..3.0_f64,
        in_notes in any::<bool>(),
        is_rate in any::<bool>(),
        tempo in 100u32..150,
        to in 0.5..4.0_f64,
    ) {
        let transport = transport().with_tempo(Flicks::new(0), bpm(tempo));
        let (mut playing, own) = match (is_rate, in_notes) {
            (true, true) => (Playing::rate(QuarterNotes(first), transport), Unit::Hertz),
            (true, false) => (Playing::rate(Hertz(first), transport), Unit::Hertz),
            (false, true) => (Playing::time(QuarterNotes(first), transport), Unit::Seconds),
            (false, false) => (Playing::time(Seconds(first), transport), Unit::Seconds),
        };
        let before = playing.at(1, None);
        playing.go(if in_notes { own } else { Unit::QuarterNotes }, 1, 2, to);
        let now = playing.at(1, None);
        prop_assert!((now - before).abs() < 1e-12 * before, "{before} {now}");
    }
}

// What an application sends, and what comes out.

const SWING: NodeId = NodeId::new(1);
const SINK: NodeId = NodeId::new(2);
const WAVE: NodeId = NodeId::new(3);
const WAY: EdgeId = EdgeId::new(10);
const STEP: usize = 32;
/// Until the first graph is heard whole.
const FADE: usize = 480;

fn core() -> Core<f64> {
    Core::new(Session::new(rate()), registry())
}

/// A slow oscillator whose time and rate are heard.
fn swing(spec: NodeSpec) -> Graph {
    let mut graph = Graph::default();
    graph.nodes.insert(SWING, spec);
    graph.nodes.insert(SINK, NodeSpec::new(sink::NAME));
    let edge = Edge::new((SWING, OUT), (SINK, sink::IN));
    graph.edges.insert(WAY, edge);
    graph
}

fn started(graph: &Graph) -> (ControlSide<f64>, AudioSide<f64>) {
    let (control, mut audio) = core().start(graph).expect("a right graph");
    play(&mut audio, FADE);
    (control, audio)
}

/// The last sample of both channels.
struct Last([f64; 2]);

impl AudioIo<f64> for Last {
    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f64>) {
        for (last, channel) in self.0.iter_mut().zip(sound.channels()) {
            *last = *channel.last().expect("a call has samples");
        }
    }
}

/// The time and the rate after so many samples more.
fn play(audio: &mut AudioSide<f64>, frames: usize) -> [f64; 2] {
    let mut last = Last([0.0; 2]);
    let used = allocation_counter::measure(|| audio.compute(frames, &mut last));
    assert_eq!((used.count_total, used.count_current), (0, 0));
    last.0
}

fn send_edit(control: &mut ControlSide<f64>, changes: impl Into<Vec<Change>>) {
    let preparer = control.preparer().expect("nothing is withdrawn");
    let edit = preparer.prepare(Edit::new(changes));
    let edit = edit.expect("it fits the graph");
    control.send_edit(edit, When::Now).expect("room");
}

#[test]
fn an_application_sends_values_and_curves_in_both_units() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    // What the node begins with: one quarter note, and a cycle of four.
    assert_eq!(play(&mut audio, STEP), [0.5, 0.5]);

    let mut hear = |time: Time, rate: Rate| {
        let sent = control.send_value(SWING, TIME, When::Now, time);
        sent.expect("in the range");
        let sent = control.send_value(SWING, RATE, When::Now, rate);
        sent.expect("in the range");
        play(&mut audio, STEP)
    };
    assert_eq!(hear(Seconds(0.3).into(), Hertz(3.0).into()), [0.3, 3.0]);
    let notes = hear(QuarterNotes(0.75).into(), QuarterNotes(0.5).into());
    assert_eq!(notes, [0.375, 4.0]);

    let by_name: [(&str, Value, usize, f64); 4] = [
        ("time", Seconds(2.0).into(), 0, 2.0),
        ("time", QuarterNotes(2.0).into(), 0, 1.0),
        ("rate", Hertz(2.0).into(), 1, 2.0),
        ("rate", QuarterNotes(2.0).into(), 1, 1.0),
    ];
    for (name, value, place, expected) in by_name {
        let sent = control.send_value_by_name(SWING, name, 0, When::Now, &value);
        sent.expect("in the range");
        assert_eq!(play(&mut audio, STEP)[place], expected, "{name} {value:?}");
    }

    // From a second, which is two quarter notes, to four.
    let begin = audio.time();
    let step = Flicks::from_sample(STEP as u64, rate());
    let points = [Point::new(
        begin + step + step,
        QuarterNotes(4.0),
        Shape::Linear,
    )];
    let curve = Curve::new(begin, points).expect("a possible curve");
    control.send_curve(SWING, TIME, &curve).expect("in range");
    let [time, _] = play(&mut audio, STEP);
    assert!((1.4..1.5).contains(&time), "{time}");
    assert_eq!(play(&mut audio, 2 * STEP), [2.0, 1.0]);

    let points = [Point::new(audio.time(), Hertz(5.0), Shape::Linear)];
    let curve = Curve::new(begin, points).expect("a possible curve");
    let sent = control.send_curve_by_name(SWING, "rate", 0, &curve);
    sent.expect("in range");
    assert_eq!(play(&mut audio, STEP), [2.0, 5.0]);
}

#[test]
fn both_ranges_are_checked_when_something_is_sent() {
    let (mut control, _audio) = started(&swing(NodeSpec::new("swing")));
    let mut refused = |name: &str, value: Value| {
        let sent = control.send_value_by_name(SWING, name, 0, When::Now, &value);
        match sent.expect_err("it does not fit") {
            SendError::Value { error, .. } => error.kind,
            other => panic!("{other}"),
        }
    };
    let range = |number, low, high| ValueErrorKind::Range { number, low, high };
    assert_eq!(refused("time", Seconds(5.0).into()), range(5.0, 0.05, 4.0));
    // It would last long enough at this tempo, but only at this one.
    let notes = refused("time", QuarterNotes(17.0).into());
    assert_eq!(notes, range(17.0, 0.0, 16.0));
    assert_eq!(refused("rate", Hertz(9.0).into()), range(9.0, 0.0, 8.0));
    let notes = refused("rate", QuarterNotes(0.125).into());
    assert_eq!(notes, range(0.125, 0.25, 16.0));

    let curve = Curve::new(
        Flicks::new(0),
        [Point::new(seconds(1), QuarterNotes(20.0), Shape::Linear)],
    );
    let curve = curve.expect("a possible curve");
    let sent = control.send_curve(SWING, TIME, &curve);
    let error = chain(&sent.expect_err("it leaves the range"));
    assert!(error.contains("20") && error.contains("16"), "{error}");

    let wrong = control.send_value_by_name(SWING, "rate", 0, When::Now, &Seconds(1.0).into());
    let error = chain(&wrong.expect_err("a rate is no time"));
    let units = ["hertz", "quarter notes", "seconds"];
    assert!(units.iter().all(|unit| error.contains(unit)), "{error}");
}

#[test]
fn a_change_of_tempo_reaches_what_rests() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    assert_eq!(play(&mut audio, 1000 * STEP), [0.5, 0.5]);
    // The music stands still all the time.
    let mut transport = transport();
    for (tempo, expected) in [(60, [1.0, 0.25]), (240, [0.25, 1.0]), (120, [0.5, 0.5])] {
        transport = transport.with_tempo(audio.time(), bpm(tempo));
        control.send_transport(transport).expect("room");
        assert_eq!(play(&mut audio, STEP), expected);
        assert_eq!(play(&mut audio, 10 * STEP), expected);
    }
    // What was sent in seconds and hertz since stays.
    let sent = control.send_value(SWING, TIME, When::Now, Seconds(0.7).into());
    sent.expect("in range");
    let sent = control.send_value(SWING, RATE, When::Now, Hertz(0.7).into());
    sent.expect("in range");
    transport = transport.with_tempo(audio.time(), bpm(200));
    control.send_transport(transport).expect("room");
    assert_eq!(play(&mut audio, STEP), [0.7, 0.7]);
}

#[test]
fn a_tempo_in_the_middle_of_a_step_counts_at_its_end() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    let middle = audio.time() + Flicks::from_sample(STEP as u64 / 2, rate());
    let slower = transport().with_tempo(middle, bpm(60));
    control.send_transport(slower).expect("room");
    assert_eq!(play(&mut audio, STEP), [1.0, 0.25]);
}

#[test]
fn a_tempo_on_its_way_moves_the_value_until_it_arrives() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    play(&mut audio, 10 * STEP);
    let begin = audio.time();
    let line = TempoLine {
        from: bpm(120),
        to: bpm(240),
        over: Flicks::from_sample(100 * STEP as u64, rate()),
    };
    let transport = transport().with_tempo(begin, line);
    control.send_transport(transport).expect("room");
    let mut before = 0.5;
    for _ in 0..100 {
        let [time, _] = play(&mut audio, STEP);
        assert!(time < before && before - time < 0.01, "{before} {time}");
        before = time;
    }
    assert_eq!(play(&mut audio, STEP), [0.25, 1.0]);
}

/// An oscillator with this cycle, of which its phase is heard.
fn phase_of(cycle: QuarterNotes) -> Graph {
    let mut graph = swing(NodeSpec::new("swing").with_value(RATE, cycle.into()));
    // It moves the time of another one, by octaves.
    let listener = NodeId::new(20);
    let target = Target::parameter(listener, TIME, CvAction::Moves);
    let edge = Edge::new((SWING, PLAIN_CV_OUT), target).with_gain(Octaves(1.0));
    let spec = NodeSpec::new("swing").with_value(TIME, Seconds(1.0).into());
    graph.nodes.insert(listener, spec);
    graph.edges.insert(EdgeId::new(11), edge);
    graph
        .edges
        .insert(WAY, Edge::new((listener, OUT), (SINK, sink::IN)));
    graph
}

/// The phase at the end of a control step more.
fn next_phase(audio: &mut AudioSide<f64>) -> f64 {
    let [time, _] = play(audio, STEP);
    tonemill_core::math::log2(time)
}

/// How far a cycle is that follows the bars, at the last sample that was computed.
fn in_the_bars(audio: &AudioSide<f64>, transport: Transport, cycle: f64) -> f64 {
    let last = audio.time().sample(rate()) - 1;
    let position = transport.position(Flicks::from_sample(last, rate()));
    (position.as_quarter_notes_f64() / cycle).fract()
}

#[test]
fn an_oscillator_follows_the_bars_through_every_jump() {
    let graph = phase_of(QuarterNotes(3.0));
    let (mut control, mut audio) = started(&graph);

    let mut transport = transport().started(audio.time());
    let mut check = |transport: Transport, audio: &mut AudioSide<f64>| {
        control.send_transport(transport).expect("room");
        for _ in 0..500 {
            let phase = next_phase(audio);
            let expected = in_the_bars(audio, transport, 3.0);
            assert!((phase - expected).abs() < 1e-9, "{phase} {expected}");
        }
    };
    check(transport, &mut audio);
    transport = transport.moved_to(audio.time(), Position::from_quarter_notes(7));
    check(transport, &mut audio);
    let line = TempoLine {
        from: bpm(200),
        to: bpm(90),
        over: Flicks::from_sample(5000, rate()),
    };
    transport = transport.with_tempo(audio.time(), line);
    check(transport, &mut audio);
}

#[test]
fn an_oscillator_goes_on_while_its_cycle_becomes_longer() {
    let (mut control, mut audio) = started(&phase_of(QuarterNotes(4.0)));
    // Far into the piece, one quarter note more is 50 cycles less.
    let transport = transport().moved_to(audio.time(), Position::from_quarter_notes(1000));
    let transport = transport.started(audio.time());
    control.send_transport(transport).expect("room");
    let mut before = next_phase(&mut audio);

    let begin = audio.time();
    let points = [Point::new(
        begin + seconds(1),
        QuarterNotes(5.0),
        Shape::Linear,
    )];
    let curve = Curve::new(begin, points).expect("a possible curve");
    control.send_curve(SWING, RATE, &curve).expect("in range");
    for _ in 0..48_000 / STEP {
        let phase = next_phase(&mut audio);
        let way = (phase - before).rem_euclid(1.0);
        // It goes on, at half a hertz or a little less.
        assert!((0.000_2..0.000_4).contains(&way), "{before} {phase}");
        before = phase;
    }
    // Then it is where the bars say again.
    next_phase(&mut audio);
    let phase = next_phase(&mut audio);
    let expected = in_the_bars(&audio, transport, 5.0);
    assert!((phase - expected).abs() < 1e-9, "{phase} {expected}");
}

fn moves<T: ParameterType>(key: Key<T>) -> Target {
    Target::parameter(SWING, key, CvAction::Moves)
}

fn replaces<T: ParameterType>(key: Key<T>) -> Target {
    Target::parameter(SWING, key, CvAction::Replaces)
}

/// A graph in which CV with this value leads to the time of the oscillator.
fn steered(carried: Carried, value: f64, target: Target) -> Graph {
    let mut graph = swing(NodeSpec::new("swing"));
    let wave = NodeSpec::new("wave")
        .with_setting(CARRIES, carried)
        .with_value(DEPTH, Ratio(0.0))
        .with_value(HEIGHT, Ratio(value));
    graph.nodes.insert(WAVE, wave);
    let edge = Edge::new((WAVE, CV_OUT), target);
    graph.edges.insert(EdgeId::new(11), edge);
    graph
}

#[test]
fn cv_reaches_a_time_and_a_rate_in_each_unit_that_fits() {
    let play_with = |carried, value, target| {
        let (_control, mut audio) = started(&steered(carried, value, target));
        play(&mut audio, STEP)
    };
    assert_eq!(play_with(Carried::Seconds, 1.5, replaces(TIME)), [1.5, 0.5]);
    assert_eq!(
        play_with(Carried::QuarterNotes, 1.5, replaces(TIME)),
        [0.75, 0.5]
    );
    assert_eq!(play_with(Carried::Hertz, 1.5, replaces(RATE)), [0.5, 1.5]);
    assert_eq!(
        play_with(Carried::QuarterNotes, 0.5, replaces(RATE)),
        [0.5, 4.0]
    );
    assert_eq!(play_with(Carried::Octaves, 1.0, moves(TIME)), [1.0, 0.5]);
    assert_eq!(play_with(Carried::Octaves, 1.0, moves(RATE)), [0.5, 1.0]);
}

#[test]
fn cv_in_another_unit_is_refused_and_told_what_fits() {
    let refused = [
        (
            Carried::Hertz,
            replaces(TIME),
            "seconds or CV in quarter notes",
        ),
        (
            Carried::Seconds,
            replaces(RATE),
            "hertz or CV in quarter notes",
        ),
        (
            Carried::Octaves,
            replaces(TIME),
            "seconds or CV in quarter notes",
        ),
        (Carried::Semitones, moves(RATE), "octaves"),
        (Carried::QuarterNotes, moves(TIME), "octaves"),
    ];
    for (carried, target, fits) in refused {
        let graph = steered(carried, 0.0, target);
        let error = chain(&core().start(&graph).expect_err("it does not fit"));
        assert!(error.ends_with(&format!(" to CV in {fits}")), "{error}");
    }
}

/// CV of half a quarter note on a rate in hertz, which has nothing to do with the tempo itself. The
/// oscillator has latency beside it.
fn started_behind_latency() -> (ControlSide<f64>, AudioSide<f64>) {
    let mut graph = steered(Carried::QuarterNotes, 0.5, replaces(RATE));
    let spec = NodeSpec::new("swing").with_value(RATE, Hertz(3.0).into());
    graph.nodes.insert(SWING, spec);
    let late = NodeId::new(20);
    graph.nodes.insert(late, NodeSpec::new("late"));
    let target = Target::parameter(WAVE, DEPTH, CvAction::Moves);
    let edge = Edge::new((late, PLAIN_CV_OUT), target);
    graph.edges.insert(EdgeId::new(12), edge);
    let (control, audio) = started(&graph);
    assert!(
        control
            .latency_of(SWING)
            .is_some_and(|latency| latency > Flicks::ZERO)
    );
    (control, audio)
}

#[test]
fn cv_in_quarter_notes_follows_the_tempo_behind_latency() {
    let (mut control, mut audio) = started_behind_latency();
    // By now it has stood still for long.
    assert_eq!(play(&mut audio, 100 * STEP)[1], 4.0);
    let slower = transport().with_tempo(audio.time(), bpm(60));
    control.send_transport(slower).expect("room");
    assert_eq!(play(&mut audio, 100 * STEP)[1], 2.0);
}

/// Wherever in a control step the tempo begins to move, and also right after something else.
#[test]
fn cv_in_quarter_notes_follows_a_moving_tempo_behind_latency() {
    let (mut control, mut audio) = started_behind_latency();
    for begin in 0..4 * STEP as u64 {
        let plays = transport().started(audio.time());
        control.send_transport(plays).expect("room");
        let begin = audio.time() + Flicks::from_sample(begin, rate());
        let line = TempoLine {
            from: bpm(120),
            to: bpm(240),
            over: Flicks::from_sample(8 * STEP as u64, rate()),
        };
        let faster = plays.with_tempo(begin, line);
        control.send_transport(faster).expect("room");
        assert_eq!(play(&mut audio, 40 * STEP)[1], 8.0, "from {begin:?}");
        let before = transport().with_tempo(audio.time(), bpm(120));
        control.send_transport(before).expect("room");
        assert_eq!(play(&mut audio, 40 * STEP)[1], 4.0);
    }
}

/// When times or rates of the oscillator were held, and no longer.
fn held(control: &mut ControlSide<f64>) -> Vec<Phase> {
    let conditions = control.take_conditions().into_iter();
    let held = conditions.filter_map(|condition| match condition {
        Condition::Held { node, phase, .. } => {
            assert_eq!(node, SWING);
            Some(phase)
        }
        _ => None,
    });
    held.collect()
}

#[test]
fn an_application_learns_when_the_tempo_holds_a_value() {
    let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(8.0).into());
    let (mut control, mut audio) = started(&swing(spec));
    assert_eq!(play(&mut audio, STEP)[0], 4.0);
    assert_eq!(held(&mut control), []);

    let slower = transport().with_tempo(audio.time(), bpm(100));
    control.send_transport(slower).expect("room");
    assert_eq!(play(&mut audio, 100 * STEP)[0], 4.0);
    assert_eq!(held(&mut control), [Phase::Begins]);
    // As long as it lasts.
    play(&mut audio, 60_000);
    assert_eq!(held(&mut control), []);

    let faster = slower.with_tempo(audio.time(), bpm(240));
    control.send_transport(faster).expect("room");
    play(&mut audio, 47_000);
    assert_eq!(held(&mut control), []);
    play(&mut audio, 1100);
    assert_eq!(held(&mut control), [Phase::Ends]);

    // For an application that asks only later, an end that was not one never came.
    for tempo in [60, 240, 60] {
        let next = faster.with_tempo(audio.time(), bpm(tempo));
        control.send_transport(next).expect("room");
        play(&mut audio, 49_000);
    }
    assert_eq!(held(&mut control), [Phase::Begins]);
}

#[test]
fn each_parameter_is_held_on_its_own_and_has_a_name() {
    // At 120 beats a minute, both are in their ranges.
    let spec = NodeSpec::new("swing")
        .with_value(TIME, QuarterNotes(6.0).into())
        .with_value(RATE, QuarterNotes(0.5).into());
    let (mut control, mut audio) = started(&swing(spec));
    // Which begins and ends at each tempo. The rate is held from 240 on, and the time below 90.
    let mut at_tempo = |tempo| {
        let next = transport().with_tempo(audio.time(), bpm(tempo));
        control.send_transport(next).expect("room");
        play(&mut audio, 49_000);
        let conditions = control.take_conditions().into_iter();
        let held = conditions.filter_map(|condition| match condition {
            Condition::Held {
                parameter, phase, ..
            } => {
                let (name, place) = control.name_of(parameter).expect("the core has it");
                Some((name.to_owned(), place, phase))
            }
            _ => None,
        });
        held.collect::<Vec<_>>()
    };
    let (time, rate) = ("time".to_owned(), "rate".to_owned());
    assert_eq!(at_tempo(60), [(time.clone(), 0, Phase::Begins)]);
    assert_eq!(
        at_tempo(300),
        [(rate.clone(), 0, Phase::Begins), (time, 0, Phase::Ends)]
    );
    assert_eq!(at_tempo(120), [(rate, 0, Phase::Ends)]);
}

#[test]
fn a_held_value_goes_on_when_a_moving_tempo_lets_it() {
    let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(10.0).into());
    let (mut control, mut audio) = started(&swing(spec));
    // From 6 seconds to 2, of which 4 are allowed.
    let line = TempoLine {
        from: bpm(100),
        to: bpm(300),
        over: Flicks::from_seconds(1),
    };
    let faster = transport().with_tempo(audio.time(), line);
    control.send_transport(faster).expect("room");
    assert_eq!(play(&mut audio, 100 * STEP)[0], 4.0);
    assert_eq!(play(&mut audio, 48_000)[0], 2.0);
}

#[test]
fn a_value_at_the_end_of_its_range_is_not_held() {
    for quarter_notes in [0.1, 8.0] {
        let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(quarter_notes).into());
        let (mut control, mut audio) = started(&swing(spec));
        assert_eq!(play(&mut audio, STEP)[0], 0.5 * quarter_notes);
        assert_eq!(held(&mut control), [], "{quarter_notes}");
    }
}

#[test]
fn an_application_learns_that_a_value_under_cv_is_held() {
    let mut graph = steered(Carried::Octaves, 0.0, moves(TIME));
    let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(16.0).into());
    graph.nodes.insert(SWING, spec);
    let (mut control, mut audio) = started(&graph);
    assert_eq!(play(&mut audio, STEP)[0], 4.0);
    assert_eq!(held(&mut control), [Phase::Begins]);
}

#[test]
fn what_was_held_is_over_when_its_node_goes() {
    let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(16.0).into());
    let (mut control, mut audio) = started(&swing(spec));
    assert_eq!(held(&mut control), [Phase::Begins]);
    send_edit(
        &mut control,
        [
            Change::RemoveEdge { id: WAY },
            Change::RemoveNode { id: SWING },
        ],
    );
    play(&mut audio, 2 * FADE);
    assert_eq!(held(&mut control), [Phase::Ends]);
}

#[test]
fn a_value_is_held_also_while_cv_fades_in() {
    let mut graph = steered(Carried::Octaves, 0.0, moves(TIME));
    let spec = NodeSpec::new("swing").with_value(TIME, QuarterNotes(8.0).into());
    graph.nodes.insert(SWING, spec);
    let id = EdgeId::new(11);
    let edge = graph.edges.remove(&id).expect("the CV");
    let (mut control, mut audio) = started(&graph);
    send_edit(
        &mut control,
        [Change::AddEdge {
            id,
            edge,
            group: None,
        }],
    );
    play(&mut audio, 2 * STEP);
    let slower = transport().with_tempo(audio.time(), bpm(100));
    control.send_transport(slower).expect("room");
    assert_eq!(play(&mut audio, STEP)[0], 4.0);
    assert_eq!(held(&mut control), [Phase::Begins]);
}

#[test]
fn a_cycle_keeps_its_length_while_cv_fades_in() {
    // An octave more is two cycles in the time of one.
    let mut graph = steered(Carried::Octaves, 1.0, moves(RATE));
    let way = Edge::new((SWING, PACE), (SINK, sink::IN));
    graph.edges.insert(WAY, way);
    let id = EdgeId::new(11);
    let edge = graph.edges.remove(&id).expect("the CV");
    let (mut control, mut audio) = started(&graph);
    let mut before = play(&mut audio, STEP)[0];
    let end = 2.0 * before;
    assert!(before > 0.0);
    send_edit(
        &mut control,
        [Change::AddEdge {
            id,
            edge,
            group: None,
        }],
    );
    let mut on_the_way = 0;
    for _ in 0..2 * FADE / STEP {
        let pace = play(&mut audio, STEP)[0];
        assert!(
            (before..=end * (1.0 + 1e-12)).contains(&pace),
            "{before} {pace}"
        );
        on_the_way += usize::from(pace > before && pace < end);
        before = pace;
    }
    assert!(on_the_way > 3, "{on_the_way}");
    assert_close(before, end);
}

/// At 0 Hz a cycle is as long as a number can be. While CV that leads there fades in, each length on the
/// way is a number as well.
#[test]
fn a_cycle_is_a_number_while_cv_that_stops_it_fades_in() {
    let mut graph = steered(Carried::Octaves, 1.0, moves(RATE));
    let way = Edge::new((SWING, PACE), (SINK, sink::IN));
    graph.edges.insert(WAY, way);
    let id = EdgeId::new(11);
    let edge = graph.edges.remove(&id).expect("the CV");
    let edge = edge.with_gain(Ratio(-5000.0));
    let (mut control, mut audio) = started(&graph);
    let group = None;
    send_edit(&mut control, [Change::AddEdge { id, edge, group }]);
    let mut pace = 1.0;
    for _ in 0..2 * FADE / STEP {
        pace = play(&mut audio, STEP)[0];
        assert!(pace > 0.0, "a cycle without an end");
    }
    assert!(pace < 1e-300);
}

#[test]
fn a_node_can_be_made_again_any_number_of_times() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    // Both of its values rest until the tempo changes. That takes no memory on the audio side,
    // which `play` sees to, however often their places have been used.
    for _ in 0..200 {
        send_edit(&mut control, [Change::ClearNode { id: SWING }]);
        assert_eq!(play(&mut audio, 2 * FADE), [0.5, 0.5]);
        assert_eq!(held(&mut control), []);
    }
    let slower = transport().with_tempo(audio.time(), bpm(60));
    control.send_transport(slower).expect("room");
    assert_eq!(play(&mut audio, STEP), [1.0, 0.25]);
}

#[test]
fn a_value_goes_on_in_quarter_notes_when_its_node_is_made_again() {
    let (mut control, mut audio) = started(&swing(NodeSpec::new("swing")));
    let sent = control.send_value(SWING, TIME, When::Now, QuarterNotes(3.0).into());
    sent.expect("in range");
    assert_eq!(play(&mut audio, STEP)[0], 1.5);
    send_edit(&mut control, [Change::ClearNode { id: SWING }]);
    assert_eq!(play(&mut audio, 2 * FADE)[0], 1.5);
    let faster = transport().with_tempo(audio.time(), bpm(240));
    control.send_transport(faster).expect("room");
    assert_eq!(play(&mut audio, STEP)[0], 0.75);
}

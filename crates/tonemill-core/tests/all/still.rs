//! What a node hears of whether anything moves it, and gains that stop moving.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};

use tonemill_core::audio::AudioIo;
use tonemill_core::control::{ControlSide, Core};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, CvInput, CvOutput, MakeNode, Node,
    NodeDescription, NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{Description, Descriptions, Key, Reading, Values};
use tonemill_core::unit::{Plain, QuarterNotes, Ratio, Seconds, Time};
use tonemill_core::{
    Audio, AudioMut, Flicks, Layout, Meter, Position, Sample, SampleRate, Tempo, TempoLine,
    Transport,
};

use crate::simple;

const IN: Key<AudioInput> = Key::new("in");
const OUT: Key<AudioOutput> = Key::new("out");
const CV: Key<CvInput<Plain>> = Key::new("cv");
const CV_OUT: Key<CvOutput<Plain>> = Key::new("cv out");
const LEVEL: Key<Ratio> = Key::new("level");
const TIME: Key<Time> = Key::new("time");

const STEP: usize = 32;

const EAR: NodeId = NodeId::new(1);
const SOURCE: NodeId = NodeId::new(2);
const SINK: NodeId = NodeId::new(3);
const GIVER: NodeId = NodeId::new(4);
const MIX: NodeId = NodeId::new(5);
const TO_EAR: EdgeId = EdgeId::new(10);
const FROM_EAR: EdgeId = EdgeId::new(11);

/// Everything but sound that moves a node, as it was in one control step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stand {
    level: Reading<Ratio>,
    time: Option<Reading<Seconds>>,
    cv: Reading<Plain>,
    transport: Transport,
}

/// What a node was told in a control step.
#[derive(Debug, Clone, Copy)]
struct Seen {
    /// Which of the nodes it was, in the order in which they were made.
    node: usize,
    step: usize,
    is_still: bool,
    /// The first one of those that it has just gone on from, through others.
    goes_on_from: Option<usize>,
    /// How many changes of the transport it heard in the control step before.
    changes: usize,
    stand: Stand,
}

/// Notes what it is told in each control step, and gives CV that does not move.
struct Ear {
    /// Without, it can be on a loop that is shorter than a control step.
    gives_cv: bool,
    /// Whether it has a parameter that follows the tempo, which moves with each change of it.
    is_timed: bool,
    seen: Sender<Seen>,
    made: AtomicUsize,
    /// What it says at the end of each.
    activity: Activity,
}

impl NodeType for Ear {
    type Settings = ();

    fn name(&self) -> &'static str {
        if self.gives_cv { "ear" } else { "short ear" }
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let level =
            Description::number(LEVEL, "What it does.", Ratio(0.0)..=Ratio(1.0), Ratio(1.0))?;
        let time = Description::time(
            TIME,
            "What it does.",
            Seconds(0.0)..=Seconds(9.0),
            QuarterNotes(0.0)..=QuarterNotes(9.0),
            Time::QuarterNotes(1.0),
        )?;
        let parameters = [level].into_iter().chain(self.is_timed.then_some(time));
        let mut description = NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
            .with_cv_input(CV, "The value that it hears.")
            .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode)
            .with_parameters(Descriptions::parameters(parameters)?);
        if self.gives_cv {
            description = description.with_cv_output(CV_OUT, "The value that it gives.");
        }
        Ok(description)
    }
}

impl<S: Sample> MakeNode<S> for Ear {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(EarNode {
            cv: start.place(CV)?,
            cv_out: self.gives_cv.then(|| start.place(CV_OUT)).transpose()?,
            level: start.place(LEVEL)?,
            time: self.is_timed.then(|| start.place(TIME)).transpose()?,
            node: self.made.fetch_add(1, Ordering::Relaxed),
            seen: self.seen.clone(),
            activity: self.activity,
            origin: None,
            goes_on_from: None,
            is_still: false,
            changes: 0,
        })
    }
}

struct EarNode {
    cv: Place<CvInput<Plain>>,
    cv_out: Option<Place<CvOutput<Plain>>>,
    level: Place<Ratio>,
    time: Option<Place<Time>>,
    node: usize,
    seen: Sender<Seen>,
    activity: Activity,
    /// The first one of those that it has gone on from at any time.
    origin: Option<usize>,
    goes_on_from: Option<usize>,
    is_still: bool,
    changes: usize,
}

impl<S: Sample> Node<S> for EarNode {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let seen = Seen {
            node: self.node,
            step: usize::try_from(controls.sample()).expect("small") / STEP,
            is_still: controls.are_still(),
            goes_on_from: self.goes_on_from.take(),
            changes: std::mem::take(&mut self.changes),
            stand: Stand {
                level: controls.parameter(self.level),
                time: self.time.map(|time| controls.parameter(time)),
                cv: controls.cv(self.cv),
                transport: *controls.transports().at_end(),
            },
        };
        self.is_still = seen.is_still;
        self.seen.send(seen).expect("the test waits for it");
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // In a short loop a step has several stretches, and it is told the same in all of them.
        assert_eq!(stretch.controls().are_still(), self.is_still);
        self.changes += stretch.transports().changes.len();
        if let Some(cv) = self.cv_out {
            stretch.set_cv(cv, Plain(0.25));
        }
    }

    fn end_step(&mut self) -> Activity {
        self.activity
    }

    fn go_on_from(&mut self, old: &Self) {
        self.origin = old.origin.or(Some(old.node));
        self.goes_on_from = self.origin;
    }
}

/// A device whose sources sound in some of its calls. It keeps the first channel of what it hears.
#[derive(Default)]
struct Device {
    sounds: bool,
    heard: Vec<f32>,
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for channel in sound.channels_mut() {
            channel.fill(1.0);
        }
        if self.sounds { sound.frames() } else { 0 }
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        self.heard.extend(sound.channel(0).expect("one at least"));
    }
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(step: usize) -> Flicks {
    Flicks::from_sample((step * STEP) as u64, rate())
}

/// Music that runs from the beginning on.
fn music() -> Transport {
    let tempo = Tempo::from_bpm(120).expect("not 0");
    let meter = Meter::new(4, 4).expect("valid");
    Transport::new(rate(), tempo, meter).started(at(0))
}

fn sound(from: NodeId) -> Edge {
    Edge::new((from, source::OUT), (EAR, IN))
}

fn in_mono(node: NodeSpec) -> NodeSpec {
    node.with_setting(source::LAYOUT, Layout::mono())
}

/// How many control steps the edit of the start needs until nothing fades any more.
const READY: usize = 60;
/// When something happens.
const THEN: usize = 100;
/// A node that an edit brings runs a control step ahead.
const BEFORE: usize = THEN - 1;
const END: usize = 220;

/// One that is told what moves it. With a source before it, it hears the music a control step later.
fn graph(is_late: bool) -> Graph {
    let mut graph = Graph::default();
    graph.nodes.insert(EAR, NodeSpec::new("ear"));
    graph.nodes.insert(GIVER, NodeSpec::new("ear"));
    graph
        .nodes
        .insert(SOURCE, in_mono(NodeSpec::new(source::NAME)));
    graph.nodes.insert(SINK, NodeSpec::new(sink::NAME));
    if is_late {
        graph.edges.insert(TO_EAR, sound(SOURCE));
    }
    let to_sink = Edge::new((EAR, OUT), (SINK, sink::IN));
    graph.edges.insert(FROM_EAR, to_sink);
    graph
}

/// What a node is told while something happens.
fn told(
    is_late: bool,
    activity: Activity,
    is_timed: bool,
    happens: impl FnOnce(&mut ControlSide<f32>),
) -> Vec<Seen> {
    told_in(&graph(is_late), activity, is_timed, happens)
}

fn told_in(
    graph: &Graph,
    activity: Activity,
    is_timed: bool,
    happens: impl FnOnce(&mut ControlSide<f32>),
) -> Vec<Seen> {
    let ((sender, seen), mut types) = (channel(), simple::registry());
    for gives_cv in [true, false] {
        let ear = Ear {
            gives_cv,
            is_timed,
            seen: sender.clone(),
            made: AtomicUsize::new(0),
            activity,
        };
        types.insert(ear).expect("a new name");
    }
    let core = Core::new(Session::new(rate()), types);
    let (mut control, mut audio) = core.start(graph).expect("a right graph");
    control.send_transport(music()).expect("room");
    happens(&mut control);
    for step in 0..END {
        // A node that rests is woken from time to time.
        let sounds = activity == Activity::Sounding || step % 40 == 0;
        let mut device = Device {
            sounds,
            ..Device::default()
        };
        audio.compute(STEP, &mut device);
    }
    // The first one is the ear, and the second one gives CV. A node that an edit makes comes later.
    seen.try_iter().filter(|seen| seen.node != 1).collect()
}

/// A node that keeps what it read as long as it is told that nothing moves never has anything else
/// than what holds. It is told so while nothing happens. Gives the steps in which it is not.
fn check(name: &str, seen: &[Seen]) -> Vec<usize> {
    let mut kept: BTreeMap<usize, Seen> = BTreeMap::new();
    for seen in seen {
        let last = kept.insert(seen.node, *seen);
        if seen.is_still {
            let last = last.map(|last| last.stand);
            assert_eq!(last, Some(seen.stand), "{name}: {seen:?}");
        }
        // Every step begins where the last one ended, so none is stuck on its way.
        if let Some(last) = last.filter(|last| last.step + 1 == seen.step) {
            let (last, stand) = (last.stand, seen.stand);
            assert_eq!(last.level.now, stand.level.before, "{name}: {seen:?}");
            let times = last.time.zip(stand.time);
            assert!(
                times.is_none_or(|(last, time)| last.now == time.before),
                "{name}: {seen:?}"
            );
        }
    }
    let moves = seen.iter().filter(|seen| !seen.is_still);
    let moves: Vec<_> = moves.map(|seen| seen.step).collect();
    let is_quiet = |step: &usize| (READY..BEFORE).contains(step) || *step >= THEN + 80;
    assert!(!moves.iter().any(is_quiet), "{name}: {moves:?}");
    moves.into_iter().filter(|step| *step >= BEFORE).collect()
}

fn edit(control: &mut ControlSide<f32>, step: usize, change: Change) {
    let ready = control.preparer().expect("nothing is withdrawn");
    let edit = ready
        .prepare(Edit::new(vec![change]))
        .expect("it makes sense");
    control.send_edit(edit, at(step)).expect("room");
}

fn add(edge: Edge) -> Change {
    Change::AddEdge {
        id: EdgeId::new(20),
        edge,
        group: None,
    }
}

#[test]
fn a_node_is_told_that_nothing_moves_only_where_that_is_so() {
    type Happens = fn(&mut ControlSide<f32>);
    let cases: [(&str, Happens); 10] = [
        ("a value", |control| {
            control
                .send_value(EAR, LEVEL, at(THEN), Ratio(0.5))
                .expect("room");
        }),
        ("a value for a single step", |control| {
            control
                .send_value(EAR, LEVEL, at(THEN), Ratio(0.5))
                .expect("room");
            control
                .send_value(EAR, LEVEL, at(THEN + 1), Ratio(1.0))
                .expect("room");
        }),
        ("a curve", |control| {
            let end = Point::new(at(THEN + 9), Ratio(0.1), Shape::Linear);
            let curve = Curve::new(at(THEN), [end]).expect("a possible curve");
            control.send_curve(EAR, LEVEL, &curve).expect("room");
        }),
        ("another tempo", |control| {
            let tempo = Tempo::from_bpm(90).expect("not 0");
            control
                .send_transport(music().with_tempo(at(THEN), tempo))
                .expect("room");
        }),
        ("a tempo on its way to another one", |control| {
            let [from, to] = [120, 90].map(|bpm| Tempo::from_bpm(bpm).expect("not 0"));
            let line = TempoLine {
                from,
                to,
                over: at(9),
            };
            control
                .send_transport(music().with_tempo(at(THEN), line))
                .expect("room");
        }),
        ("a jump", |control| {
            control
                .send_transport(music().moved_to(at(THEN), Position::ZERO))
                .expect("room");
        }),
        ("CV for an input", |control| {
            edit(control, THEN, add(Edge::new((GIVER, CV_OUT), (EAR, CV))));
            edit(
                control,
                THEN + 40,
                Change::RemoveEdge {
                    id: EdgeId::new(20),
                },
            );
        }),
        ("CV for a parameter", |control| {
            let level = Target::parameter(EAR, LEVEL, CvAction::Moves);
            edit(control, THEN, add(Edge::new((GIVER, CV_OUT), level)));
            edit(
                control,
                THEN + 40,
                Change::RemoveEdge {
                    id: EdgeId::new(20),
                },
            );
        }),
        ("another node in its place", |control| {
            let node = NodeSpec::new("ear").with_value(LEVEL, Ratio(0.75));
            edit(control, THEN, Change::ReplaceNode { id: EAR, node });
        }),
        ("the same node, cleared", |control| {
            edit(control, THEN, Change::ClearNode { id: EAR });
        }),
    ];
    let listeners = [
        (false, Activity::Sounding, true),
        (true, Activity::Sounding, true),
        (false, Activity::Sounding, false),
        (true, Activity::Sounding, false),
        // Without a source, nothing would wake it.
        (true, Activity::Resting, true),
        (true, Activity::Resting, false),
    ];
    for (is_late, activity, is_timed) in listeners {
        for (name, happens) in cases {
            let name = format!("{name}, late: {is_late}, {activity:?}, timed: {is_timed}");
            let moves = check(&name, &told(is_late, activity, is_timed, happens));
            assert!(!moves.is_empty(), "{name}: it misses that");
        }
    }
}

#[test]
fn a_value_moves_a_node_only_while_it_does() {
    for (is_late, first) in [(false, THEN), (true, THEN + 1)] {
        let seen = told(is_late, Activity::Sounding, true, |control| {
            control
                .send_value(EAR, LEVEL, at(THEN), Ratio(0.5))
                .expect("room");
        });
        let moves = check("a value", &seen);
        let levels = seen.iter().map(|seen| seen.stand.level);
        let [one, half] = [Ratio(1.0), Ratio(0.5)];
        let ways = [(one, one), (one, half), (half, half)];
        let ways = ways.map(|(before, now)| Reading { before, now });
        let mut levels: Vec<_> = levels.collect();
        assert_eq!(levels[first - 1..first + 2], ways);
        levels.dedup();
        assert_eq!(levels, ways);
        // One step to go there and one to stand there. Behind latency, the core looks for longer.
        assert!(
            moves.contains(&first) && moves.contains(&(first + 1)),
            "{moves:?}"
        );
        assert!(moves.iter().all(|step| *step <= first + 3), "{moves:?}");
    }
}

#[test]
fn a_value_arrives_while_the_latency_of_its_node_changes() {
    for first in THEN..THEN + 70 {
        let seen = told(true, Activity::Sounding, true, |control| {
            edit(control, THEN, Change::RemoveEdge { id: TO_EAR });
            edit(control, THEN + 35, add(sound(SOURCE)));
            control
                .send_value(EAR, LEVEL, at(first), Ratio(0.5))
                .expect("room");
        });
        check(&format!("a value at {first}"), &seen);
        let last = seen.last().map(|seen| seen.stand.level.now);
        assert_eq!(last, Some(Ratio(0.5)));
    }
}

/// One that computes each control step in several stretches.
fn short_loop() -> Graph {
    let mut graph = Graph::default();
    let delay = NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, 5);
    let sink = in_mono(NodeSpec::new(sink::NAME));
    let ear = NodeSpec::new("short ear");
    let nodes = [(EAR, ear), (GIVER, delay), (SINK, sink)];
    graph.nodes.extend(nodes);
    let ways = [
        (TO_EAR, (GIVER, loop_delay::OUT), (EAR, IN)),
        (EdgeId::new(12), (EAR, OUT), (GIVER, loop_delay::IN)),
        (FROM_EAR, (EAR, OUT), (SINK, sink::IN)),
    ];
    let edges = ways.map(|(id, from, to)| (id, Edge::new(from, to)));
    graph.edges.extend(edges);
    graph
}

/// It is told at the beginning of the control step, although the change comes in one of the last
/// stretches.
#[test]
fn a_change_of_the_transport_moves_a_node_in_a_short_loop() {
    for sample in [0, 1, 20, 31] {
        let seen = told_in(&short_loop(), Activity::Sounding, false, |control| {
            let time = Flicks::from_sample((THEN * STEP + sample) as u64, rate());
            let tempo = Tempo::from_bpm(90).expect("not 0");
            let faster = music().with_tempo(time, tempo);
            control.send_transport(faster).expect("room");
        });
        assert_eq!(check("a short loop", &seen).first(), Some(&THEN));
    }
}

/// For a node that goes, the music stands still from the edit on, and not earlier.
#[test]
fn a_node_that_goes_from_a_short_loop_hears_the_transport_until_the_edit() {
    let time = |sample| Flicks::from_sample((THEN * STEP + sample) as u64, rate());
    // The other change is the stop.
    for (sample, expected) in [(1, 2), (20, 2), (29, 2), (31, 1)] {
        let seen = told_in(&short_loop(), Activity::Sounding, false, |control| {
            let tempo = Tempo::from_bpm(90).expect("not 0");
            let faster = music().with_tempo(time(sample), tempo);
            control.send_transport(faster).expect("room");
            let ready = control.preparer().expect("nothing is withdrawn");
            let edit = ready.prepare(Edit::new(vec![Change::RemoveNode { id: EAR }]));
            let edit = edit.expect("it makes sense");
            control.send_edit(edit, time(30)).expect("room");
        });
        let after = seen.iter().filter(|seen| seen.step > THEN);
        let heard: usize = after.map(|seen| seen.changes).sum();
        assert_eq!(heard, expected, "a change at {sample}");
    }
}

/// More changes than there is room for behind latency. The node hears early what holds after those that
/// are skipped, and is told of no change there.
#[test]
fn a_change_of_the_transport_that_is_skipped_moves_a_node() {
    const CHANGES: usize = 270;
    let mut graph = graph(false);
    let late = NodeSpec::new("late").with_setting(simple::BY, simple::By::Hundred);
    let ids = (30..36).map(NodeId::new);
    graph.nodes.extend(ids.clone().map(|id| (id, late.clone())));
    let mut last = (SOURCE, source::OUT);
    for (number, id) in (40..).zip(ids) {
        let edge = Edge::new(last, (id, simple::IN));
        graph.edges.insert(EdgeId::new(number), edge);
        last = (id, simple::OUT);
    }
    graph.edges.insert(TO_EAR, Edge::new(last, (EAR, IN)));
    let seen = told_in(&graph, Activity::Sounding, false, |control| {
        for (change, bpm) in (0..CHANGES).zip(100..) {
            let time = Flicks::from_sample((THEN * STEP + change) as u64, rate());
            let tempo = Tempo::from_bpm(bpm).expect("not 0");
            control
                .send_transport(music().with_tempo(time, tempo))
                .expect("room");
        }
    });
    check("skipped changes", &seen);
}

#[test]
fn a_layout_that_changes_makes_a_node_that_knows_nothing_yet() {
    let seen = told(true, Activity::Sounding, true, |control| {
        let node = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, Layout::stereo());
        let settings = node.settings;
        edit(
            control,
            THEN,
            Change::ChangeSettings {
                id: SOURCE,
                settings,
            },
        );
    });
    check("a layout", &seen);
    let made = seen.iter().find(|seen| seen.node > 0);
    assert!(made.is_some_and(|first| !first.is_still), "{made:?}");
}

/// What a node takes over from another one can be what it has worked something out from.
#[test]
fn a_node_that_goes_on_from_another_one_is_not_told_that_nothing_moves() {
    const OTHER: NodeId = NodeId::new(6);
    let mut graph = graph(false);
    graph.nodes.insert(OTHER, NodeSpec::new("level"));
    let to_other = EdgeId::new(12);
    let ways = |first: NodeId, last: NodeId| {
        let end = Edge::new((last, OUT), (SINK, sink::IN));
        [
            (TO_EAR, Edge::new((GIVER, OUT), (first, IN))),
            (to_other, Edge::new((first, OUT), (last, IN))),
            (FROM_EAR, end),
        ]
    };
    graph.edges.extend(ways(EAR, OTHER));
    let seen = told_in(&graph, Activity::Sounding, false, |control| {
        let changes = ways(OTHER, EAR);
        let changes = changes.map(|(id, edge)| Change::ReplaceEdge { id, edge });
        let ready = control.preparer().expect("nothing is withdrawn");
        let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
        control.send_edit(edit, at(THEN)).expect("room");
    });
    check("another place", &seen);
    let goes_on: Vec<_> = seen
        .iter()
        .filter(|seen| seen.goes_on_from.is_some())
        .collect();
    // Until its input has faded in.
    assert_eq!(goes_on.len(), 480 / STEP);
    assert!(goes_on.iter().all(|seen| !seen.is_still), "{goes_on:?}");
}

#[test]
fn only_a_node_whose_setting_changes_goes_on_from_the_one_before_it() {
    let ear = || NodeSpec::new("ear");
    let settings = Change::ChangeSettings {
        id: EAR,
        settings: ear().settings,
    };
    let clear = Change::ClearNode { id: EAR };
    let replace = Change::ReplaceNode {
        id: EAR,
        node: ear(),
    };
    for (change, expected) in [(settings, Some(0)), (clear, None), (replace, None)] {
        let name = format!("{change:?}");
        let seen = told(true, Activity::Sounding, false, |control| {
            edit(control, THEN, change);
        });
        assert!(seen.iter().any(|seen| seen.node > 0), "{name}");
        let from = seen.iter().find_map(|seen| seen.goes_on_from);
        assert_eq!(from, expected, "{name}");
    }
}

#[test]
fn what_two_edits_exchange_in_one_step_is_handed_on_from_the_first_to_the_last() {
    let seen = told(true, Activity::Sounding, false, |control| {
        for _ in 0..2 {
            let settings = NodeSpec::new("ear").settings;
            edit(control, THEN, Change::ChangeSettings { id: EAR, settings });
        }
    });
    // The second one gives CV elsewhere.
    for node in [2, 3] {
        let mut own = seen.iter().filter(|seen| seen.node == node);
        let first = own.find_map(|seen| Some((seen.step, seen.goes_on_from?)));
        assert_eq!(first, Some((THEN, 0)), "the node {node}");
    }
}

/// Also if its first sound comes with a later edit, and so has not faded in by then.
#[test]
fn a_node_goes_on_from_another_one_only_while_that_is_there() {
    let seen = told(false, Activity::Sounding, false, |control| {
        let settings = NodeSpec::new("ear").settings;
        edit(control, THEN, Change::ChangeSettings { id: EAR, settings });
        edit(control, THEN + 5, add(Edge::new((GIVER, OUT), (EAR, IN))));
    });
    let steps = seen.iter().filter(|seen| seen.goes_on_from.is_some());
    let steps: Vec<_> = steps.map(|seen| seen.step).collect();
    let expected: Vec<_> = (THEN..THEN + 480 / STEP).collect();
    assert_eq!(steps, expected);
}

#[test]
fn a_gain_that_stops_stands_exactly_where_it_was_sent() {
    // Beside a way with latency, the sound waits before it gets its gain. By then the curve ends
    // within a control step, and it arrives with the end of that one.
    for (is_delayed, steps) in [(false, 6), (true, 7)] {
        let mut graph = Graph::default();
        let nodes = &mut graph.nodes;
        nodes.insert(SOURCE, in_mono(NodeSpec::new(source::NAME)));
        nodes.insert(SINK, in_mono(NodeSpec::new(sink::NAME)));
        nodes.insert(MIX, NodeSpec::new("mix"));
        let into_mix = |from, out, number| Edge::new((from, out), (MIX, simple::INS.at(number)));
        graph.edges = BTreeMap::from([
            (FROM_EAR, into_mix(SOURCE, source::OUT, 0)),
            (
                EdgeId::new(20),
                Edge::new((MIX, simple::OUT), (SINK, sink::IN)),
            ),
        ]);
        if is_delayed {
            let late = NodeSpec::new("late")
                .with_setting(simple::BY, simple::By::Hundred)
                .with_value(simple::LEVEL, Ratio(0.0));
            nodes.insert(GIVER, late);
            let there = Edge::new((SOURCE, source::OUT), (GIVER, simple::IN));
            graph.edges.insert(EdgeId::new(21), there);
            let back = into_mix(GIVER, simple::OUT, 1);
            graph.edges.insert(EdgeId::new(22), back);
        }
        let core = Core::<f32>::new(Session::new(rate()), simple::registry());
        let (mut control, mut audio) = core.start(&graph).expect("a right graph");
        let end = Point::new(at(THEN + 5), Ratio(0.3), Shape::Linear);
        let curve = Curve::new(at(THEN), [end]).expect("a possible curve");
        control.send_gain_curve(FROM_EAR, &curve).expect("room");
        let mut device = Device {
            sounds: true,
            ..Device::default()
        };
        audio.compute(END * STEP, &mut device);
        let heard = &device.heard[READY * STEP..];
        let is_moving = |sample: &&f32| (0.300_001..0.999_999).contains(*sample);
        assert_eq!(heard.iter().filter(is_moving).count(), steps * STEP - 1);
        assert!(heard.is_sorted_by(|one, next| one >= next));
        assert_eq!(heard.last(), Some(&0.3));
    }
}

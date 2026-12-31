//! Edits that are sent while the audio side computes, as another thread can. They apply later than the
//! control side has planned, and the fades of others are not as far as it takes them to be.

use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::sample::{Index, select};
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core, When};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    Channels, CvInput, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{Choice as _, Description, Descriptions, Values};
use tonemill_core::unit::{Plain, Ratio, Semitones};
use tonemill_core::{
    Amount, Audio, AudioMut, Flicks, Layout, Meter, NoteAction, NoteId, Pitch, Sample, SampleRate,
    Tempo, Transport, math,
};

use crate::simple::{
    BY, By, CV_OUT, DEPTH, HEIGHT, IN, LAYOUT, LEVEL, OUT, PITCH, PLAIN_CV, PLAIN_CV_OUT,
    SIDECHAIN, registry,
};

const SOURCE: u64 = 1;
const SINK: u64 = 2;

/// How many samples a fade lasts.
const FADE: usize = 480;

/// Fades alone never let two neighbouring samples differ by this much. Where 1 fades in or out, they
/// differ by up to 1.5 / 480, and fades one behind the other can add up to twice that.
const STEEPEST: f32 = 0.0065;

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(sample: usize) -> Flicks {
    Flicks::from_sample(sample as u64, rate())
}

/// Sends something to the core.
type Sending = Box<dyn FnOnce(&mut ControlSide<f32>)>;

fn edit(time: usize, changes: Vec<Change>) -> Sending {
    Box::new(move |control| {
        let edit = control.preparer().expect("nothing is withdrawn");
        let edit = edit.prepare(Edit::new(changes)).expect("a right edit");
        let sent = control.send_edit(edit, at(time));
        sent.expect("there is room");
    })
}

/// Every source gives 1. So wherever the sound comes through one way, 1 is heard.
struct Device {
    control: ControlSide<f32>,
    /// What all sinks give together.
    heard: Vec<f32>,
    /// How much of it there was before the present call.
    before: usize,
    /// These are sent when so many samples have been heard, also in the middle of a call.
    waiting: Vec<(usize, Sending)>,
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for channel in sound.channels_mut() {
            channel.fill(1.0);
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, first: usize, sound: Audio<'_, f32>) {
        // The control side allocates, on a thread of its own.
        allocation_counter::opt_out(|| {
            let channel = sound.channel(0).expect("a sink has sound");
            let first = self.before + first;
            let frames = self.heard.len().max(first + channel.len());
            self.heard.resize(frames, 0.0);
            for (sum, sample) in self.heard[first..].iter_mut().zip(channel) {
                *sum += sample;
            }
            self.send_due();
        });
    }
}

impl Device {
    fn start(graph: &Graph) -> (Self, AudioSide<f32>) {
        let mut types = registry();
        types.insert(Witness).expect("a new name");
        let core = Core::new(Session::new(rate()), types);
        let (control, audio) = core.start(graph).expect("a right graph");
        let device = Self {
            control,
            heard: Vec::new(),
            before: 0,
            waiting: Vec::new(),
        };
        (device, audio)
    }

    /// Computes so many samples in one call, which must not allocate or free anything.
    fn play(&mut self, audio: &mut AudioSide<f32>, frames: usize) {
        self.before = self.heard.len();
        let used = allocation_counter::measure(|| audio.compute(frames, self));
        assert_eq!((used.count_total, used.count_current), (0, 0), "{used:?}");
    }

    fn send_due(&mut self) {
        let heard = self.heard.len();
        let waiting = std::mem::take(&mut self.waiting).into_iter();
        let (due, waiting): (Vec<_>, Vec<_>) = waiting.partition(|(sent, _)| *sent <= heard);
        self.waiting = waiting;
        for (_, send) in due {
            send(&mut self.control);
        }
    }

    /// The largest difference between two neighbouring samples from one sample on, and where it is.
    fn largest_step(&self, from: usize) -> (f32, usize) {
        let pairs = self.heard.windows(2).enumerate().skip(from);
        let steps = pairs.map(|(at, pair)| ((pair[1] - pair[0]).abs(), at + 1));
        steps
            .max_by(|(one, _), (other, _)| one.total_cmp(other))
            .expect("something is heard")
    }

    /// The samples at which the edits have applied.
    fn applied(&mut self) -> Vec<u64> {
        let conditions = self.control.take_conditions().into_iter();
        let applied = conditions.filter_map(|condition| match condition {
            Condition::EditApplied { at, .. } => Some(at.sample(rate())),
            _ => None,
        });
        applied.collect()
    }
}

fn add(id: u64, node: NodeSpec) -> Change {
    Change::AddNode {
        id: NodeId::new(id),
        node,
        group: None,
    }
}

fn remove(id: u64) -> Change {
    let id = NodeId::new(id);
    Change::RemoveNode { id }
}

fn connect(id: u64, edge: Edge) -> Change {
    Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    }
}

fn lead(id: u64, edge: Edge) -> Change {
    let id = EdgeId::new(id);
    Change::ReplaceEdge { id, edge }
}

fn way(from: u64, to: u64) -> Edge {
    Edge::new((NodeId::new(from), OUT), (NodeId::new(to), IN))
}

/// A chain of nodes between a source and a sink that change nothing, each with its id. Some give the
/// sound later.
type Chain = Vec<(u64, Option<By>)>;

fn spec(late: Option<By>) -> NodeSpec {
    match late {
        Some(by) => NodeSpec::new("late").with_setting(BY, by),
        None => NodeSpec::new("level"),
    }
}

/// The edge that leads to a node.
const fn into(id: u64) -> u64 {
    1000 + id
}

fn ways(chain: &Chain) -> Vec<(u64, u64)> {
    let nodes = || chain.iter().map(|(id, _)| *id);
    let from = [SOURCE].into_iter().chain(nodes());
    from.zip(nodes().chain([SINK])).collect()
}

/// The edit that makes one chain out of another.
fn changes(before: &Chain, after: &Chain) -> Vec<Change> {
    let find = |chain: &Chain, id| chain.iter().find(|node| node.0 == id).copied();
    let mut changes = Vec::new();
    for &(id, late) in after {
        match find(before, id) {
            None => changes.push(add(id, spec(late))),
            Some((_, old)) if old != late => changes.push(Change::ChangeSettings {
                id: NodeId::new(id),
                settings: spec(late).settings,
            }),
            Some(_) => {}
        }
    }
    let old = ways(before);
    for (from, to) in ways(after) {
        match old.iter().find(|way| way.1 == to) {
            None => changes.push(connect(into(to), way(from, to))),
            Some(old) if old.0 != from => changes.push(lead(into(to), way(from, to))),
            Some(_) => {}
        }
    }
    let gone = before.iter().filter(|(id, _)| find(after, *id).is_none());
    changes.extend(gone.map(|(id, _)| remove(*id)));
    changes
}

fn graph(chain: &Chain) -> Graph {
    let mono = |name: &str| NodeSpec::new(name).with_setting(LAYOUT, Layout::mono());
    let mut graph = Graph::default();
    let ends = [(SOURCE, mono(source::NAME)), (SINK, mono(sink::NAME))];
    let nodes = chain.iter().map(|(id, late)| (*id, spec(*late)));
    let nodes = ends.into_iter().chain(nodes);
    graph
        .nodes
        .extend(nodes.map(|(id, node)| (NodeId::new(id), node)));
    let edges = ways(chain).into_iter();
    let edges = edges.map(|(from, to)| (EdgeId::new(into(to)), way(from, to)));
    graph.edges.extend(edges);
    graph
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    /// Lets a node give the sound later by more or less.
    Set,
    Swap,
    Remove,
    Replace,
    Insert,
}

/// An edit of a chain, and the call in which it is sent.
#[derive(Debug, Clone)]
struct Step {
    kind: Kind,
    place: Index,
    late: Option<By>,
    /// How many samples the call has, and after how many of them it is sent.
    frames: usize,
    sent: Index,
    /// By how many samples after that it is to apply, counted from 200 before. `None` for the time of
    /// the edit before it.
    time: Option<usize>,
}

fn step() -> impl Strategy<Value = Step> {
    use Kind::{Insert, Remove, Replace, Set, Swap};
    let kind = select(vec![Set, Swap, Swap, Remove, Replace, Insert, Insert]);
    let late = proptest::option::of(select(By::ALL));
    let frames = prop_oneof![2 => 1..700usize, 1 => 1..3000usize];
    let time = proptest::option::weighted(0.8, 0..900usize);
    let step = (kind, any::<Index>(), late, frames, any::<Index>(), time);
    step.prop_map(|(kind, place, late, frames, sent, time)| Step {
        kind,
        place,
        late,
        frames,
        sent,
        time,
    })
}

impl Step {
    fn apply(&self, chain: &mut Chain, fresh: u64) {
        let place = self.place.index(chain.len().max(1));
        match self.kind {
            Kind::Insert if chain.len() < 4 => chain.insert(place, (fresh, self.late)),
            Kind::Swap if place + 1 < chain.len() => chain.swap(place, place + 1),
            Kind::Remove if !chain.is_empty() => {
                chain.remove(place);
            }
            Kind::Replace if !chain.is_empty() => chain[place] = (fresh, self.late),
            // A node of another type cannot take the settings.
            Kind::Set if self.late.is_some() => {
                let node = chain.get_mut(place);
                if let Some((_, late @ Some(_))) = node {
                    *late = self.late;
                }
            }
            _ => {}
        }
    }
}

/// Plays edits, each sent during a call or between two.
fn play(steps: &[Step], is_during: bool) -> Device {
    let mut chain = vec![(10, None), (11, Some(By::ALL[0]))];
    let (mut device, mut audio) = Device::start(&graph(&chain));
    device.play(&mut audio, 4000);
    let (mut last, mut fresh) = (0, 100);
    for step in steps {
        let before = chain.clone();
        step.apply(&mut chain, fresh);
        fresh += 1;
        let wait = if is_during {
            step.sent.index(step.frames)
        } else {
            0
        };
        let sent = device.heard.len() + wait;
        let time = step.time.map(|time| (sent + time).saturating_sub(200));
        last = time.unwrap_or(last).max(last);
        device
            .waiting
            .push((sent, edit(last, changes(&before, &chain))));
        if wait == 0 {
            device.send_due();
        }
        device.play(&mut audio, step.frames);
    }
    device.play(&mut audio, steps.len() * 4 * FADE);
    device
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn nothing_clicks_whenever_an_edit_arrives(
        steps in proptest::collection::vec(step(), 1..12),
    ) {
        for is_during in [false, true] {
            let mut device = play(&steps, is_during);
            let (size, sample) = device.largest_step(4000);
            prop_assert!(size < STEEPEST, "{size} at {sample}, sent during a call: {is_during}");
            let loudest = device.heard.iter().copied().fold(0.0, math::max);
            prop_assert!(loudest < 1.0 + 1e-5, "{loudest}, sent during a call: {is_during}");
            prop_assert_eq!(device.heard.last(), Some(&1.0));
            prop_assert_eq!(device.applied().len(), steps.len());
        }
    }
}

/// Both are sent during one call for the control step after the next one, so they apply later than planned
/// and closer to each other. What the first one has taken away still leads to the same place.
#[test]
fn a_sound_keeps_its_level_if_two_edits_for_one_node_come_late() {
    type Exchange<'a> = &'a dyn Fn(u32) -> Change;
    const CALL: usize = 1024;
    let lasting = |length| {
        let delay = NodeSpec::new(loop_delay::NAME);
        delay.with_setting(loop_delay::LENGTH, length)
    };
    let delay = NodeId::new(10);
    let mut behind = graph(&vec![(10, None)]);
    behind.nodes.insert(delay, lasting(100));
    // The first channel gets the same in both layouts.
    let end = |name, wide: bool| {
        let layout = if wide {
            Layout::surround_5_1()
        } else {
            Layout::stereo()
        };
        NodeSpec::new(name).with_setting(LAYOUT, layout)
    };
    let mut wide = graph(&vec![]);
    for (id, name) in [(SOURCE, source::NAME), (SINK, sink::NAME)] {
        wide.nodes.insert(NodeId::new(id), end(name, false));
    }
    let exchanges: [(&str, Graph, Exchange<'_>); 2] = [
        ("a loop delay", behind, &|number| Change::ChangeSettings {
            id: delay,
            settings: lasting(101 + number).settings,
        }),
        ("a sink", wide, &|number| Change::ChangeSettings {
            id: NodeId::new(SINK),
            settings: end(sink::NAME, number == 0).settings,
        }),
    ];
    for (name, graph, exchange) in exchanges {
        for first in (0..CALL).step_by(64) {
            for second in (first + 64..CALL + 512).step_by(64) {
                let (mut device, mut audio) = Device::start(&graph);
                device.play(&mut audio, 4 * CALL);
                for (number, sent) in (0..).zip([first, second]) {
                    let sent = 4 * CALL + sent;
                    let change = vec![exchange(number)];
                    device.waiting.push((sent, edit(sent + 64, change)));
                }
                for _ in 0..4 {
                    device.play(&mut audio, CALL);
                }
                let name = format!("{name}, sent after {first} and {second} samples");
                let loudest = device.heard.iter().copied().fold(0.0, math::max);
                assert!(loudest < 1.0 + 1e-5, "{name}: {loudest}");
                assert_eq!(device.heard.last(), Some(&1.0), "{name}");
                assert_eq!(device.applied().len(), 2, "{name}");
            }
        }
    }
}

#[test]
fn a_value_waits_for_a_node_that_comes_later_than_planned() {
    let chain = vec![(3, None), (4, None), (5, None)];
    let (mut device, mut audio) = Device::start(&graph(&chain));
    // The first edit takes the way from 3 to 4, and the second one leads from 5 back to 3. That relies on
    // the first one being over. As it comes too late, so does the second one, and by its time the node
    // for the value is not there.
    let cut = vec![lead(into(4), way(SOURCE, 4))];
    let back = vec![
        lead(into(5), way(SOURCE, 5)),
        lead(into(3), way(5, 3)),
        add(6, spec(None)),
        connect(into(6), way(5, 6)),
        lead(into(SINK), way(6, SINK)),
    ];
    let quieter: Sending = Box::new(move |control| {
        let sent = control.send_value(NodeId::new(6), LEVEL, at(4400), Ratio(0.5));
        sent.expect("it is there");
    });
    device.waiting = vec![
        (3500, edit(3200, cut)),
        (3500, edit(4200, back)),
        (3500, quieter),
    ];
    device.play(&mut audio, 4320);
    for _ in 0..200 {
        device.play(&mut audio, 32);
    }
    let applied = device.applied();
    assert!(applied[1] > 4400, "{applied:?}");
    assert_eq!(device.heard.last(), Some(&0.5));
}

#[test]
fn a_value_does_not_reach_what_replaces_its_node_after_effects_have_changed_places() {
    let chain = |ids: &[u64]| -> Chain { ids.iter().map(|id| (*id, None)).collect() };
    let [first, turned, more] = [&[3, 4, 6][..], &[4, 3, 6], &[3, 4, 6, 5]].map(chain);
    let (mut device, mut audio) = Device::start(&graph(&first));
    let again = Change::ReplaceNode {
        id: NodeId::new(5),
        node: spec(None),
    };
    let quieter: Sending = Box::new(|control| {
        let sent = control.send_value(NodeId::new(5), LEVEL, at(3300), Ratio(0.5));
        sent.expect("it is there");
    });
    device.waiting = vec![
        (0, edit(3000, changes(&first, &turned))),
        (0, edit(3200, changes(&turned, &more))),
        (0, quieter),
        (0, edit(3400, vec![again])),
    ];
    device.send_due();
    device.play(&mut audio, 8000);
    let applied = device.applied();
    assert_eq!(applied, [3000, 3200, 3400]);
    assert_eq!(device.heard.last(), Some(&1.0));
}

#[test]
fn effects_can_change_places_many_times_at_one_moment() {
    let mut chain = vec![(3, None), (4, None)];
    let (mut device, mut audio) = Device::start(&graph(&chain));
    device.play(&mut audio, 4000);
    for _ in 0..50 {
        let before = chain.clone();
        chain.swap(0, 1);
        let edit = device.control.preparer().expect("nothing is withdrawn");
        let edit = edit.prepare(Edit::new(changes(&before, &chain)));
        let edit = edit.expect("a right edit");
        device.control.send_edit(edit, When::Now).expect("room");
    }
    // What is sent after all of them reaches the last of these nodes.
    let quieter = Ratio(0.5);
    let sent = (device.control).send_value(NodeId::new(3), LEVEL, When::Now, quieter);
    sent.expect("room");
    device.play(&mut audio, 4 * FADE);
    let applied = device.applied();
    assert_eq!(applied.len(), 50);
    assert!(applied.iter().all(|time| *time == applied[0]));
    assert_eq!(device.heard.last(), Some(&0.5));
}

#[test]
fn cv_fades_if_all_but_the_first_of_three_edits_for_one_moment_come_late() {
    // A follower gives the sum of a whole control step.
    let cv = |amount: f64| {
        let to = Target::parameter(NodeId::new(5), LEVEL, CvAction::Moves);
        let edge = Edge::new((NodeId::new(6), PLAIN_CV_OUT), to);
        edge.with_gain(Ratio(amount))
    };
    let before = vec![(3, None)];
    let after = vec![(3, None), (5, None)];
    let mut first = changes(&before, &after);
    first.extend([
        add(6, NodeSpec::new("follower")),
        connect(into(6), way(SOURCE, 6)),
        connect(7, cv(0.0)),
    ]);
    let (mut device, mut audio) = Device::start(&graph(&before));
    device.waiting = vec![
        (0, edit(3000, first)),
        (2944, edit(3000, vec![lead(7, cv(-0.2 / 32.0))])),
        (2944, edit(3000, vec![lead(7, cv(-0.5 / 32.0))])),
    ];
    device.send_due();
    device.play(&mut audio, 2900);
    device.play(&mut audio, 2000);
    device.play(&mut audio, 2000);
    let (size, sample) = device.largest_step(1000);
    assert!(size < STEEPEST, "{size} at {sample}");
    assert_eq!(device.heard.last(), Some(&0.5));
}

/// What is heard if an effect comes behind another one with latency, and a second edit for the same sample
/// takes that latency away. The level of the effect rises meanwhile. The second edit is sent
/// during a call, and so arrives with the next one, which begins at this sample. Gives the device and
/// how late that edit has applied.
fn latency_that_comes_and_goes(arrives: usize, late: By, with_cv: bool) -> (Device, u64) {
    let (before, first) = (vec![], vec![(3, Some(late)), (4, None)]);
    let mut second = changes(&first, &vec![(4, None)]);
    let mut first = changes(&before, &first);
    if with_cv {
        let to = Target::parameter(NodeId::new(4), LEVEL, CvAction::Moves);
        let cv = Edge::new((NodeId::new(6), PLAIN_CV_OUT), to).with_gain(Ratio(-0.25 / 32.0));
        let other = cv.clone().with_gain(Ratio(-0.5 / 32.0));
        first.extend([
            add(6, NodeSpec::new("follower")),
            connect(into(6), way(SOURCE, 6)),
            connect(7, cv),
        ]);
        second.push(lead(7, other));
    }
    let (mut device, mut audio) = Device::start(&graph(&before));
    let rises = |control: &mut ControlSide<f32>| {
        let level = NodeId::new(4);
        let nothing = control.send_value(level, LEVEL, at(3000), Ratio(0.0));
        nothing.expect("there is room");
        let points = [Point::new(at(3600), Ratio(1.0), Shape::Linear)];
        let rises = Curve::new(at(3000), points).expect("a possible curve");
        let sent = control.send_curve(level, LEVEL, &rises);
        sent.expect("there is room");
    };
    device.waiting = vec![
        (0, edit(3000, first)),
        (0, Box::new(rises)),
        (2901, edit(3000, second)),
    ];
    device.send_due();
    for frames in [2900, arrives - 2900, 5000] {
        device.play(&mut audio, frames);
    }
    let applied = device.applied();
    assert_eq!((applied.len(), applied[0]), (2, 3000));
    (device, applied[1] - 3000)
}

#[test]
fn latency_fades_if_an_edit_takes_it_away_that_should_have_come_with_the_node() {
    for late in [By::Hundred, By::MoreThanAFade] {
        for with_cv in [false, true] {
            // In time, and so late that the node has heard the music later before.
            for arrives in [2930, 3100, 3300, 3500, 3900] {
                let (device, behind) = latency_that_comes_and_goes(arrives, late, with_cv);
                assert_eq!(behind > 0, arrives > 3000, "{arrives}: {behind}");
                let (size, sample) = device.largest_step(2000);
                let about = (late, with_cv, arrives);
                assert!(size < STEEPEST, "{about:?}: {size} at {sample}");
            }
        }
    }
}

/// One edit takes an edge away behind latency, and the next one the latency. What went away ends when the
/// sound does that has less latency from then on, also if both edits come late and apply together. If only the next
/// one comes late, it ends as it was to end before.
#[test]
fn what_an_edit_takes_away_ends_by_the_latency_of_the_next_one() {
    let (beside, other_sink) = (NodeId::new(3), NodeId::new(4));
    let mut graph = graph(&vec![(5, Some(By::MoreThanAFade))]);
    let mono = NodeSpec::new(sink::NAME).with_setting(LAYOUT, Layout::mono());
    graph
        .nodes
        .extend([(beside, spec(None)), (other_sink, mono)]);
    // Both sinks are heard together, so this one waits for the other one.
    let ways = [way(SOURCE, 3), way(3, 4)];
    graph.edges.extend((50..).map(EdgeId::new).zip(ways));
    let latency = By::MoreThanAFade.samples();
    let play = |sent: [usize; 2], times: [usize; 2]| {
        let (mut device, mut audio) = Device::start(&graph);
        let taken_away = Change::RemoveEdge {
            id: EdgeId::new(51),
        };
        let shorter = vec![remove(5), connect(52, way(SOURCE, SINK))];
        device.waiting = vec![
            (sent[0], edit(times[0], vec![taken_away])),
            (sent[1], edit(times[1], shorter)),
        ];
        device.send_due();
        for frames in [2901, 1100, 5000] {
            device.play(&mut audio, frames);
        }
        let applied = device.applied();
        (device.heard, applied)
    };
    for (sent, times, together) in [
        ([2902; 2], [3000, 3600], true),
        ([0, 2902], [3400, 3900], false),
    ] {
        let (late, applied) = play(sent, times);
        let [first, second] = applied[..] else {
            panic!("both apply: {applied:?}")
        };
        let [planned, _] = times.map(|time| time as u64);
        assert_eq!([first == second, first == planned], [together, !together]);
        // By the times for which they are planned, the other edit would let it end first.
        let is_by_second = |[first, second]: [usize; 2]| second < first + latency;
        let applied_at = [first, second].map(|time| usize::try_from(time).expect("a short time"));
        assert_ne!(is_by_second(times), is_by_second(applied_at), "{applied:?}");
        let times = applied_at;
        let (in_time, again) = play([0; 2], times);
        assert_eq!(again, applied);
        let differs = late.iter().zip(&in_time);
        let differs = differs
            .skip(times[0])
            .position(|(one, other)| (one - other).abs() > 0.0);
        assert_eq!(differs, None, "{applied:?}");
        // One sink sounds on, and the other one fades out once. A source has the latency of a control step.
        let step = Session::new(rate()).step().samples();
        let end = step + times[1].min(times[0] + latency);
        for (at, expected) in [(0, 2.0), (240, 1.5), (480, 1.0)] {
            let heard = late[end + at];
            let is_right = (heard - expected).abs() < 0.005;
            assert!(is_right, "{heard}, not {expected} at {at} of {applied:?}");
        }
    }
}

/// An edit that changes how much later new nodes hear the music.
#[derive(Debug, Clone)]
struct Turn {
    /// The latency of what comes before them from then on.
    late: Option<By>,
    /// How much CV each of them hears from then on.
    amount: f64,
    /// How many samples after the edit before it this one is to apply.
    after: usize,
}

fn turn() -> impl Strategy<Value = Turn> {
    let late = prop_oneof![1 => Just(None), 4 => select(By::ALL).prop_map(Some)];
    let after = prop_oneof![3 => Just(0), 1 => 1..300usize];
    let turn = (late, -0.1..0.1, after);
    turn.prop_map(|(late, amount, after)| Turn {
        late,
        amount,
        after,
    })
}

/// Gives the sum of all that it has heard: CV, a parameter, where the music is and how often it has jumped.
/// So whatever was wrong once can be heard from then on. The first control step does not count, as that is
/// before the edit that brings the node.
struct Witness;

impl NodeType for Witness {
    type Settings = ();

    fn name(&self) -> &'static str {
        "witness"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Ratio(-2.0)..=Ratio(2.0);
        let level = Description::number(LEVEL, "What it does.", range, Ratio(1.0))?;
        Ok(NodeDescription::new()
            .with_audio_input(
                IN,
                "The sound that it hears.",
                Channels::Fixed(Layout::mono()),
            )
            .with_cv_input(PLAIN_CV, "The value that it hears.")
            .with_cv_output(PLAIN_CV_OUT, "The value that it gives.")
            .with_parameters(Descriptions::parameters([level])?))
    }
}

impl<S: Sample> MakeNode<S> for Witness {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(WitnessNode {
            cv: start.place(PLAIN_CV)?,
            level: start.place(LEVEL)?,
            output: start.place(PLAIN_CV_OUT)?,
            sum: None,
        })
    }
}

struct WitnessNode {
    cv: Place<CvInput<Plain>>,
    level: Place<Ratio>,
    output: Place<CvOutput<Plain>>,
    sum: Option<f64>,
}

impl<S: Sample> Node<S> for WitnessNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let transport = *stretch.transports().at_end();
        let end = stretch.sample() + stretch.frames() as u64;
        let end = Flicks::from_sample(end, stretch.session().rate());
        let place = transport.position(end).as_quarter_notes_f64();
        let changes = stretch.transports().changes.iter();
        let jumps = changes.filter(|change| change.is_jump).count();
        let jumps = f64::from(u8::try_from(jumps).expect("a few"));
        let heard = place + jumps + stretch.parameter(self.level).now.0 + stretch.cv(self.cv).now.0;
        let sum = self.sum.map_or(0.0, |sum| sum + heard);
        self.sum = Some(sum);
        stretch.set_cv(self.output, Plain(sum));
    }
}

const TONE: u64 = 10;
const WITNESS: u64 = 11;
const WAVE: u64 = 20;
/// This one is always there, and lets CV of the new nodes be heard.
const TO_AUDIO: u64 = 21;

/// What the new nodes hear after a number of edits, each edge with its place: CV for parameters and for an
/// input, and sound that comes later. Without latency there is no sound, as that of a source always comes
/// later by a control step.
fn heard_after(turns: &[Turn]) -> BTreeMap<u64, Edge> {
    let Some(last) = turns.last() else {
        return BTreeMap::new();
    };
    let cv = |to| Edge::new((NodeId::new(WAVE), CV_OUT), to);
    let amount = Ratio(last.amount);
    let level = Target::parameter(NodeId::new(WITNESS), LEVEL, CvAction::Moves);
    let pitch = Target::parameter(NodeId::new(TONE), PITCH, CvAction::Moves);
    let input = (NodeId::new(WITNESS), PLAIN_CV).into();
    let mut edges = BTreeMap::from([
        (30, cv(level).with_gain(amount)),
        (31, cv(pitch).with_gain(Semitones(20.0 * last.amount))),
        (32, cv(input).with_gain(amount)),
    ]);
    if last.late.is_some() {
        let late = 100 + turns.len() as u64;
        let sidechain = (NodeId::new(TONE), SIDECHAIN);
        edges.insert(33, Edge::new((NodeId::new(late), OUT), sidechain));
        edges.insert(34, way(late, WITNESS));
    }
    edges
}

/// The edits. The first one brings the nodes, and all others change what these hear. The sound of the one
/// that plays notes goes to a new sink, if it is to be heard.
fn turned(turns: &[Turn], with_sound: bool) -> Vec<Vec<Change>> {
    let mono = |name: &str| NodeSpec::new(name).with_setting(LAYOUT, Layout::mono());
    let edits = (1..=turns.len()).map(|count| {
        let (id, late) = (100 + count as u64, turns[count - 1].late);
        let mut changes = Vec::new();
        if late.is_some() {
            changes.push(add(id, spec(late)));
            changes.push(connect(into(id), way(SOURCE, id)));
        }
        if count == 1 {
            changes.push(add(TONE, mono("tone")));
            changes.push(add(WITNESS, NodeSpec::new("witness")));
            let cv = (NodeId::new(WITNESS), PLAIN_CV_OUT);
            let cv = Edge::new(cv, (NodeId::new(TO_AUDIO), PLAIN_CV));
            changes.push(connect(40, cv));
            if with_sound {
                changes.push(add(50, mono(sink::NAME)));
                changes.push(connect(51, way(TONE, 50)));
            }
        }
        let mut before = heard_after(&turns[..count - 1]);
        for (id, edge) in heard_after(&turns[..count]) {
            changes.push(match before.remove(&id) {
                Some(_) => lead(id, edge),
                None => connect(id, edge),
            });
        }
        let gone = before.into_keys().map(EdgeId::new);
        changes.extend(gone.map(|id| Change::RemoveEdge { id }));
        if count > 1 && turns[count - 2].late.is_some() {
            changes.push(remove(id - 1));
        }
        changes
    });
    edits.collect()
}

/// What is heard of such edits, each of them for a time, and when they have applied. Some are sent during a
/// call, and so arrive only when that is over, at this sample.
fn play_turns(
    edits: &[Vec<Change>],
    times: &[usize],
    (late, arrive): (usize, usize),
) -> (Vec<f32>, Vec<usize>) {
    let mut graph = graph(&vec![]);
    for (id, name) in [(WAVE, "wave"), (TO_AUDIO, "to audio")] {
        graph.nodes.insert(NodeId::new(id), NodeSpec::new(name));
    }
    let heard = way(TO_AUDIO, SINK);
    graph.edges.insert(EdgeId::new(into(SINK)), heard);
    let (mut device, mut audio) = Device::start(&graph);
    let mut sent: Vec<_> = edits.iter().zip(times).collect();
    let during = sent.split_off(sent.len() - late);
    let mut sent: Vec<_> = sent.into_iter().map(|own| (0, own)).collect();
    sent.extend(during.into_iter().map(|own| (901, own)));
    let sent = sent.into_iter().map(|(sent, (changes, time))| {
        let sending: (usize, Sending) = (sent, edit(*time, changes.clone()));
        sending
    });
    device.waiting = sent.collect();
    let transport = Transport::new(
        rate(),
        Tempo::from_bpm(120).expect("not 0"),
        Meter::new(4, 4).expect("valid"),
    );
    let playing = transport.started(Flicks::ZERO);
    device
        .control
        .send_transport(playing)
        .expect("there is room");
    let begin = times[0];
    let play = move |control: &mut ControlSide<f32>| {
        for (number, time) in (0..12u8).zip((begin..).step_by(97)) {
            let start = NoteAction::Start {
                id: NoteId(number.into()),
                pitch: Pitch::new(60.0 + f64::from(number)).expect("in range"),
                velocity: Amount::clamped(0.5),
            };
            let sent = control.send_note(NodeId::new(TONE), at(time), start);
            sent.expect("there is room");
        }
        let points = [Point::new(at(begin + 900), Ratio(-1.0), Shape::Linear)];
        let falls = Curve::new(at(begin), points).expect("a possible curve");
        let sent = control.send_curve(NodeId::new(WITNESS), LEVEL, &falls);
        sent.expect("there is room");
    };
    // After all edits that are sent now, as one of them brings the nodes.
    device
        .waiting
        .insert(edits.len() - late, (0, Box::new(play)));
    device.send_due();
    for until in [900, arrive, 5000] {
        let frames = until - device.heard.len();
        device.play(&mut audio, frames);
    }
    let applied = device.applied().into_iter();
    let applied = applied.map(|at| usize::try_from(at).expect("a short time"));
    let applied = applied.collect();
    (device.heard, applied)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn what_a_new_node_hears_later_depends_on_when_its_edits_apply(
        turns in proptest::collection::vec(turn(), 2..5),
        late in 1..4usize,
        arrive in 901..2000usize,
    ) {
        let edits = turned(&turns, true);
        let mut time = 1000;
        let times: Vec<_> = turns.iter().map(|turn| {
            time += turn.after;
            time
        }).collect();
        let late = late.min(turns.len() - 1);
        let (sound, applied) = play_turns(&edits, &times, (late, arrive));
        prop_assert_eq!(applied.len(), edits.len());
        let (in_time, again) = play_turns(&edits, &applied, (0, 901));
        prop_assert_eq!(&again, &applied);
        let differs = sound.iter().zip(&in_time).position(|(one, other)| (one - other).abs() > 0.0);
        prop_assert_eq!(differs, None, "for {:?}, at {:?}", times, applied);
    }

    /// This holds for a node that comes behind latency, and for a place that something leads to from then on.
    /// A node that comes without latency hears the music as it is until a later edit brings some, also at the
    /// same moment, and the first CV or sound that a later edit leads to a place fades in.
    #[test]
    fn edits_that_apply_with_the_one_that_brings_a_node_are_like_one_edit(
        first in select(By::ALL),
        turns in proptest::collection::vec(turn(), 1..4),
        (later, after) in (turn(), 1..700usize),
    ) {
        // Behind latency from the beginning.
        let first = Turn { late: Some(first), amount: 0.1, after: 0 };
        let mut turns = [&[first], &turns[..]].concat();
        // While it grows, there would be something to hear by the shorter one already.
        turns.sort_by_key(|turn| std::cmp::Reverse(turn.late.map(By::samples)));
        // The first control step is over before any of them applies, so there it counts how much CV comes.
        for turn in &mut turns {
            turn.amount = 0.1;
        }
        // One more takes the place of these before or after they have faded in.
        turns.push(later);
        let play = |turns: &[Turn]| {
            // Without their sound, as each edit that lets it come through later lets it fade in.
            let edits = turned(turns, false);
            let mut times = vec![1000; turns.len()];
            times[turns.len() - 1] += after;
            let (heard, applied) = play_turns(&edits, &times, (0, 901));
            assert_eq!(applied, times);
            heard
        };
        let (many, one) = (play(&turns), play(&turns[turns.len() - 2..]));
        // Sound that fades from an edge to itself is rounded.
        let is_other = |(one, other): (&f32, &f32)| (one - other).abs() > 1e-5 * math::max(one.abs(), 1.0);
        let differs = many.iter().zip(&one).position(is_other);
        prop_assert_eq!(differs, None);
    }
}

#[test]
fn a_new_node_forgets_latency_that_goes_and_comes_back_before_it_is_heard() {
    // The last one leaves it as it is.
    let turns = [Some(By::Twenty), None, Some(By::One), Some(By::One)];
    let turns = turns.map(|late| {
        let (amount, after) = (0.1, 0);
        Turn {
            late,
            amount,
            after,
        }
    });
    let play = |turns: &[Turn]| {
        // One that has nothing to do with them comes first.
        let edits = [vec![vec![add(99, spec(None))]], turned(turns, false)].concat();
        play_turns(&edits, &vec![1000; edits.len()], (0, 901))
    };
    let (many, applied) = play(&turns);
    assert_eq!(applied, [1000; 5]);
    let (one, _) = play(&turns[3..]);
    // Until then the sink, which was there before, fades from one latency to the next.
    let [many, one] = [many, one].map(|heard| heard[1000 + 2 * FADE..].to_vec());
    assert!(one.iter().any(|sample| *sample > 1.0));
    let differs = many
        .iter()
        .zip(&one)
        .position(|(one, other)| (one - other).abs() > 0.0);
    assert_eq!(differs, None);
}

#[test]
fn the_level_stays_whatever_comes_in_front_of_new_effects_or_takes_the_place_of_what_they_hear() {
    let histories: [&[&[u64]]; 6] = [
        // In front of each other, and gone again.
        &[&[], &[3], &[4, 3], &[5, 4, 3]],
        &[&[], &[3], &[4, 3], &[3]],
        &[&[], &[4, 3], &[3]],
        &[&[], &[5, 4, 3], &[4, 3], &[3]],
        // Effects change places.
        &[&[3, 4], &[4, 3], &[5, 4, 3], &[4, 3]],
        &[&[], &[4, 3], &[3, 4], &[4, 3]],
    ];
    for history in histories {
        let chain = |ids: &&[u64]| -> Chain { ids.iter().map(|id| (*id, None)).collect() };
        let chains: Vec<_> = history.iter().map(chain).collect();
        let edits = chains.windows(2);
        let edits: Vec<_> = edits.map(|pair| changes(&pair[0], &pair[1])).collect();
        keeps_the_level(&graph(&chains[0]), &edits, &format!("{history:?}"));
    }
    // Another source, as loud, takes the place of what a new effect hears, also through one more.
    let other = NodeSpec::new(source::NAME).with_setting(LAYOUT, Layout::mono());
    let mut first = changes(&vec![], &vec![(3, None)]);
    first.push(add(7, other.clone()));
    let edits = [first, vec![lead(into(3), way(7, 3))]];
    keeps_the_level(&graph(&vec![]), &edits, "another source");
    let first = changes(&vec![], &vec![(3, None)]);
    let next = vec![
        add(7, other),
        add(4, spec(None)),
        connect(into(4), way(7, 4)),
        lead(into(3), way(4, 3)),
    ];
    keeps_the_level(&graph(&vec![]), &[first, next], "through one more");
}

/// Whether the level stays with these edits after each other, however close they are.
fn keeps_the_level(graph: &Graph, edits: &[Vec<Change>], name: &str) {
    for apart in [1, 32, 100, 200, 300] {
        // In time, and so late that two or all arrive with the same call.
        for late in [None, Some(0), Some(150)] {
            let (mut device, mut audio) = Device::start(graph);
            let all = edits.iter().zip(0..).map(|(changes, number)| {
                let time = 3000 + number * apart;
                let sent = late.map_or(0, |late| time + late);
                (sent, edit(time, changes.clone()))
            });
            device.waiting = all.collect();
            device.send_due();
            for _ in 0..50 {
                device.play(&mut audio, 100);
            }
            assert_eq!(device.applied().len(), edits.len());
            let steady = |sample: &f32| (sample - 1.0).abs() < 1e-6;
            let mut heard = device.heard[1000..].iter();
            let differs = heard.position(|sample| !steady(sample));
            assert_eq!(differs, None, "{name}: {apart} apart, {late:?} late");
        }
    }
}

#[test]
fn a_place_that_nothing_leads_to_any_more_is_like_one_that_nothing_ever_led_to() {
    let away = Change::RemoveEdge {
        id: EdgeId::new(into(SINK)),
    };
    let node = |id| {
        let source = NodeSpec::new(source::NAME).with_setting(LAYOUT, Layout::mono());
        vec![add(id, source), add(id + 1, NodeSpec::new("level"))]
    };
    // The first effect fades in, and the second one takes its place meanwhile.
    let first = [
        node(10),
        vec![connect(into(11), way(10, 11)), connect(100, way(11, SINK))],
    ];
    let second = [
        node(20),
        vec![connect(into(21), way(20, 21)), lead(100, way(21, SINK))],
    ];
    let play = |time: usize, heard_before: usize| {
        let (mut device, mut audio) = Device::start(&graph(&vec![]));
        edit(time, vec![away.clone()])(&mut device.control);
        device.play(&mut audio, heard_before);
        edit(3000, first.concat())(&mut device.control);
        edit(3100, second.concat())(&mut device.control);
        device.play(&mut audio, 5000 - heard_before);
        assert_eq!(device.heard.last(), Some(&1.0));
        device
    };
    let (ahead, late) = (play(500, 100), play(500, 2900));
    assert!(
        ahead.heard == late.heard,
        "it depends on when they are sent"
    );
    // Also if it becomes one while the others fade in.
    for time in [2600, 2700, 2900] {
        let (size, sample) = play(time, 100).largest_step(1000);
        assert!(size < STEEPEST, "{size} at {sample}");
    }
}

/// What sounds at its moment fades in. If it is silent for a while before that is over, its next sound
/// counts as an attack, but what has come after it goes on rising.
#[test]
fn a_new_sound_that_stops_meanwhile_lets_the_next_one_rise_on() {
    let mut before = graph(&vec![]);
    before.edges.clear();
    // Each lets a new node sound, by its CV.
    let wave = NodeSpec::new("wave").with_value(DEPTH, Ratio(0.0));
    for id in [30, 40] {
        before.nodes.insert(NodeId::new(id), wave.clone());
    }
    let sounds = |id: u64, wave: u64| {
        let cv = Edge::new((NodeId::new(wave), CV_OUT), (NodeId::new(id), PLAIN_CV));
        [add(id, NodeSpec::new("to audio")), connect(into(id), cv)]
    };
    let (mut device, mut audio) = Device::start(&before);
    let [mut first, mut second] = [sounds(10, 30), sounds(20, 40)].map(Vec::from);
    first.push(connect(100, way(10, SINK)));
    second.push(lead(100, way(20, SINK)));
    edit(1000, first)(&mut device.control);
    let control = &mut device.control;
    let sent = control.send_value(NodeId::new(30), HEIGHT, at(1200), Ratio(0.0));
    sent.expect("there is room");
    edit(1020, second)(&mut device.control);
    device.play(&mut audio, 3000);
    assert_eq!(device.heard.last(), Some(&1.0));
    // From here on the first one is silent.
    let (size, sample) = device.largest_step(1215);
    assert!(size < STEEPEST, "{size} at {sample}");
}

#[test]
fn a_new_parameter_does_not_get_the_place_of_one_that_an_edit_on_its_way_can_still_name() {
    let id = NodeId::new(10);
    let height = Target::parameter(id, HEIGHT, CvAction::Moves);
    let cv = |gain| Edge::new((NodeId::new(WAVE), CV_OUT), height.clone()).with_gain(Ratio(gain));
    let sink = || NodeSpec::new(sink::NAME).with_setting(LAYOUT, Layout::mono());
    let nodes = [
        (WAVE, NodeSpec::new("wave")),
        (10, NodeSpec::new("wave").with_value(DEPTH, Ratio(0.0))),
        (TO_AUDIO, NodeSpec::new("to audio")),
        (SINK, sink()),
        (40, sink()),
    ];
    let edges = [
        (30, cv(0.1)),
        (
            31,
            Edge::new((id, CV_OUT), (NodeId::new(TO_AUDIO), PLAIN_CV)),
        ),
        (32, way(TO_AUDIO, SINK)),
    ];
    let mut graph = Graph::default();
    let nodes = nodes.map(|(id, node)| (NodeId::new(id), node));
    graph.nodes.extend(nodes);
    let edges = edges.map(|(id, edge)| (EdgeId::new(id), edge));
    graph.edges.extend(edges);

    let (mut device, mut audio) = Device::start(&graph);
    device.waiting = vec![
        (0, edit(1000, vec![lead(30, cv(0.2))])),
        (0, edit(1100, vec![Change::ClearNode { id }])),
        (0, edit(1200, vec![remove(40)])),
        // By now the first fade is over, and the old node still fades. It has gone when this applies, which
        // was made with it.
        (1520, edit(5000, vec![remove(WAVE)])),
        // The places of the old node and of the sink are empty now, but the edit before this one can still
        // name them. If the new parameters had one of them, that edit would take them for the old ones.
        (3000, edit(5000, vec![Change::ClearNode { id }])),
    ];
    while device.heard.len() < 4500 {
        device.send_due();
        device.play(&mut audio, 10);
    }
    let sent = device.control.send_value(id, HEIGHT, at(5100), Ratio(0.5));
    sent.expect("there is room");
    device.play(&mut audio, 1500);
    // The parameter has moved long before the fade is over.
    let sound = device.heard[5000 + FADE];
    assert!((sound - 0.5).abs() < 1e-3, "{sound}");
}

#[test]
fn a_new_parameter_can_have_the_place_of_a_gain_that_goes_before_an_edit_applies() {
    let (moved, level) = (NodeId::new(10), NodeId::new(11));
    let height = Target::parameter(moved, HEIGHT, CvAction::Moves);
    let cv = |gain| Edge::new((NodeId::new(WAVE), CV_OUT), height.clone()).with_gain(Ratio(gain));
    let mut graph = graph(&Vec::new());
    graph.edges.clear();
    let waves = [NodeId::new(WAVE), moved].map(|id| (id, NodeSpec::new("wave")));
    graph.nodes.extend(waves);
    graph.edges.insert(EdgeId::new(30), cv(0.1));

    let (mut device, mut audio) = Device::start(&graph);
    device.waiting = vec![
        (0, edit(1000, vec![lead(30, cv(0.2))])),
        // This one would apply while the edge from before fades, but it comes later than that.
        (1200, edit(1400, Vec::new())),
        // By now the fade is over, and this brings a parameter in the place of the gain.
        (
            2500,
            edit(
                2600,
                vec![
                    add(11, spec(None)),
                    connect(31, way(SOURCE, 11)),
                    connect(32, way(11, SINK)),
                ],
            ),
        ),
    ];
    device.send_due();
    device.play(&mut audio, 1100);
    device.play(&mut audio, 1900);
    device.play(&mut audio, 1000);
    assert_eq!(device.applied(), [1000, 3040, 3040]);
    let sent = device
        .control
        .send_value(level, LEVEL, at(4100), Ratio(0.5));
    sent.expect("there is room");
    device.play(&mut audio, 1000);
    let sound = device.heard[4800];
    assert!((sound - 0.5).abs() < 1e-3, "{sound}");
}

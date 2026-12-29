//! Edits that are sent while the audio side computes, as another thread can. They apply later than the
//! control side has planned, and the fades of others are not as far as it takes them to be.

mod simple;

use proptest::prelude::*;
use proptest::sample::{Index, select};
use simple::{
    BY, By, CV_OUT, DEPTH, HEIGHT, IN, LAYOUT, LEVEL, OUT, PLAIN_CV, PLAIN_CV_OUT, registry,
};
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core, When};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::Session;
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::Choice as _;
use tonemill_core::unit::Ratio;
use tonemill_core::{Audio, AudioMut, Flicks, Layout, SampleRate, math};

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
        let core = Core::new(Session::new(rate()), registry());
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

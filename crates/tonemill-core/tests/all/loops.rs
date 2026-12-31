//! Loops: how long they last, whatever is in them, what an edit makes of what goes around, and what
//! the core says about it.

use std::collections::BTreeMap;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use tonemill_core::audio::AudioIo;
use tonemill_core::condition::{Condition, Lengthening, Phase};
use tonemill_core::control::{ControlSide, Core, EditErrorReason};
use tonemill_core::edit::{Change, Edit, Refusal};
use tonemill_core::graph::{Edge, EdgeId, End, Graph, NodeId, NodeSpec};
use tonemill_core::math;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, NoteOutput, Place, Session, Start, Stretch,
};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{Choice, Values};
use tonemill_core::profile::Profile;
use tonemill_core::unit::Ratio;
use tonemill_core::{
    Amount, Audio, AudioMut, ControlStep, Flicks, Layout, NoteAction, NoteEvent, NoteId, Pitch,
    Sample, SampleRate,
};

use crate::errors;
use crate::random::at_the_start;
use crate::reference::{Reference, Sent, What};
use crate::simple::{BY, By, CV, CV_OUT, CVS, IN, INS, LAYOUT, NOTES_OUT, OUT, registry};

const SOURCE: u64 = 1;
const SINK: u64 = 2;
const MIX: u64 = 3;
const EFFECT: u64 = 4;
const DELAY: u64 = 5;

/// Of a fade.
const FADE: usize = 480;

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// A session with so many samples in a control step.
fn session(step: usize) -> Session {
    let step = ControlStep::new(step).expect("a power of two");
    Session::new(rate()).with_step(step)
}

fn node(id: u64, node: NodeSpec) -> Change {
    Change::AddNode {
        id: NodeId::new(id),
        node,
        group: None,
    }
}

fn plain(id: u64, type_name: &str) -> Change {
    node(id, NodeSpec::new(type_name))
}

fn mono(id: u64, type_name: &str) -> Change {
    let mono = NodeSpec::new(type_name).with_setting(LAYOUT, Layout::mono());
    node(id, mono)
}

fn behind(by: By) -> NodeSpec {
    NodeSpec::new("behind").with_setting(BY, by)
}

fn lasting(length: usize) -> NodeSpec {
    let length = u32::try_from(length).expect("a short time");
    NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, length)
}

fn edge(id: u64, edge: Edge) -> Change {
    Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    }
}

fn way(from: u64, to: u64) -> Edge {
    Edge::new((NodeId::new(from), OUT), (NodeId::new(to), IN))
}

/// To an input of a mix that counts with its number. This gain takes that away.
fn into_mix(from: u64, mix: u64, number: u32, gain: f64) -> Edge {
    let gain = Ratio(gain * f64::from(number + 1));
    Edge::new((NodeId::new(from), OUT), (NodeId::new(mix), INS.at(number))).with_gain(gain)
}

fn lasts(id: u64, length: usize) -> Change {
    Change::ChangeSettings {
        id: NodeId::new(id),
        settings: lasting(length).settings,
    }
}

fn replace(id: u64, node: NodeSpec) -> Change {
    Change::ReplaceNode {
        id: NodeId::new(id),
        node,
    }
}

fn graph(session: &Session, changes: Vec<Change>) -> Graph {
    let mut graph = Graph::default();
    let applied = Edit::new(changes).apply(&mut graph, &registry::<f64>(), session);
    applied.expect("it makes sense");
    graph
}

fn refused(session: &Session, changes: Vec<Change>) -> Vec<Refusal> {
    let applied = Edit::new(changes).apply(&mut Graph::default(), &registry::<f64>(), session);
    applied.expect_err("it cannot be").reasons().to_vec()
}

struct Device<'a> {
    sound: &'a dyn Fn(usize) -> f64,
    first: usize,
    heard: Vec<f64>,
}

impl AudioIo<f64> for Device<'_> {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f64>) -> usize {
        for channel in sound.channels_mut() {
            for (sample, place) in channel.iter_mut().zip(self.first + first..) {
                *sample = (self.sound)(place);
            }
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, first: usize, sound: Audio<'_, f64>) {
        let channel = sound.channel(0).expect("a sink has sound");
        let heard = &mut self.heard[self.first + first..];
        heard
            .iter_mut()
            .zip(channel)
            .for_each(|(own, sample)| *own += *sample);
    }
}

/// What the sink gives, and all conditions about loops. Of every source there is this sound. The edits
/// apply at their samples.
fn play(
    session: &Session,
    changes: Vec<Change>,
    sound: &dyn Fn(usize) -> f64,
    edits: Vec<(usize, Vec<Change>)>,
    (call, end): (usize, usize),
) -> (Vec<f64>, Vec<Condition>) {
    let core = Core::new(session.clone(), registry());
    let graph = graph(session, changes);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    for (time, changes) in edits {
        let ready = control.preparer().expect("nothing is withdrawn");
        let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
        let time = Flicks::from_sample(time as u64, session.rate());
        control.send_edit(edit, time).expect("there is room");
    }
    let mut device = Device {
        sound,
        first: 0,
        heard: vec![0.0; end],
    };
    let mut told = Vec::new();
    while device.first < end {
        let frames = (end - device.first).min(call);
        let used = allocation_counter::measure(|| audio.compute(frames, &mut device));
        assert_eq!((used.count_total, used.count_current), (0, 0));
        device.first += frames;
        told.extend(control.take_conditions());
    }
    told.retain(|told| {
        !matches!(
            told,
            Condition::EditApplied { .. } | Condition::EditOver { .. }
        )
    });
    (device.heard, told)
}

/// A sound without a period that a test could hit by chance.
fn noise(sample: usize) -> f64 {
    let place = u16::try_from(sample * sample % 1009).expect("below 1009");
    f64::from(place) / 1009.0 - 0.5
}

/// Where a sound has more than nothing, and how much.
fn peaks(sound: &[f64]) -> BTreeMap<usize, f64> {
    let sound = sound.iter().copied().enumerate();
    let peaks = sound.filter(|(_, sample)| sample.abs() > 1e-9);
    peaks.collect()
}

fn assert_close(heard: &[f64], expected: &[f64], what: &str) {
    assert_eq!(heard.len(), expected.len());
    for (at, (heard, expected)) in heard.iter().zip(expected).enumerate() {
        let apart = (heard - expected).abs();
        assert!(apart < 1e-12, "{what}: {heard}, not {expected} at {at}");
    }
}

/// Two loops among three nodes that follow each other. Each leads from one of them back to one.
#[derive(Debug, Clone, Copy)]
struct Pair {
    loops: [(usize, usize); 2],
    lengths: [usize; 2],
}

/// Nested in each other or with some nodes that both have, in lengths from one sample to more than any
/// control step.
const PAIRS: [Pair; 6] = [
    // One inside the other.
    Pair {
        loops: [(1, 1), (2, 0)],
        lengths: [1, 7],
    },
    Pair {
        loops: [(1, 1), (2, 0)],
        lengths: [300, 3],
    },
    Pair {
        loops: [(1, 0), (2, 0)],
        lengths: [40, 90],
    },
    // They overlap.
    Pair {
        loops: [(1, 0), (2, 1)],
        lengths: [5, 5],
    },
    Pair {
        loops: [(1, 0), (2, 1)],
        lengths: [2, 129],
    },
    // The same way with two lengths.
    Pair {
        loops: [(2, 0), (2, 0)],
        lengths: [33, 64],
    },
];

/// How much of the sound goes on in each loop.
const AROUND: [f64; 2] = [0.45, -0.35];

impl Pair {
    /// The nodes 10 to 12 follow each other, 20 and 21 are the loop delays. Behind the middle one there
    /// can be an effect that has latency.
    fn graph(self, latency: Option<By>) -> Vec<Change> {
        let mut changes = vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(10, "mix"),
            plain(11, "mix"),
            plain(12, "mix"),
            edge(30, into_mix(SOURCE, 10, 0, 1.0)),
            edge(31, into_mix(10, 11, 0, 0.9)),
            edge(33, way(12, SINK)),
        ];
        if let Some(by) = latency {
            changes.extend([
                node(EFFECT, behind(by)),
                edge(32, way(11, EFFECT)),
                edge(34, into_mix(EFFECT, 12, 0, 1.0)),
            ]);
        } else {
            changes.push(edge(32, into_mix(11, 12, 0, 1.0)));
        }
        for (place, ((from, to), length)) in (0..).zip(self.loops.into_iter().zip(self.lengths)) {
            let number = u32::try_from(place).expect("two") + 1;
            let gain = AROUND[usize::try_from(place).expect("two")];
            changes.extend([
                node(20 + place, lasting(length)),
                edge(40 + place, way(10 + from as u64, 20 + place)),
                edge(
                    50 + place,
                    into_mix(20 + place, 10 + to as u64, number, gain),
                ),
            ]);
        }
        changes
    }

    /// The same, one sample after the other.
    fn program(self, sound: impl Fn(usize) -> f64, end: usize) -> Vec<f64> {
        let mut nodes: [Vec<f64>; 3] = [vec![], vec![], vec![]];
        for sample in 0..end {
            for node in 0..3 {
                let mut sum = match node {
                    0 => sound(sample),
                    1 => 0.9 * nodes[0][sample],
                    _ => nodes[1][sample],
                };
                for (((from, to), length), gain) in
                    self.loops.into_iter().zip(self.lengths).zip(AROUND)
                {
                    let before = sample.checked_sub(length).filter(|_| to == node);
                    sum += before.map_or(0.0, |before| gain * nodes[from][before]);
                }
                nodes[node].push(sum);
            }
        }
        let [.., last] = nodes;
        last
    }
}

/// The source is silent while the sink fades in.
fn after_the_start(sample: usize) -> f64 {
    if sample < 2 * FADE {
        0.0
    } else {
        noise(sample)
    }
}

#[test]
fn two_loops_sound_like_a_program_that_computes_each_sample() {
    const END: usize = 3000;
    for pair in PAIRS {
        for step in [8, 32, 64] {
            for call in [1, 64, 147, END] {
                let session = session(step);
                let (heard, _) = play(
                    &session,
                    pair.graph(None),
                    &after_the_start,
                    vec![],
                    (call, END),
                );
                // A source gives its sound a control step later.
                let mut expected = vec![0.0; step];
                expected.extend(pair.program(after_the_start, END - step));
                assert_close(&heard, &expected, &format!("{pair:?}, {step}, {call}"));
            }
        }
    }
}

#[test]
fn latency_in_a_loop_makes_no_loop_longer() {
    const END: usize = 3000;
    // Each loop has room for this latency, or does not have it.
    let long = PAIRS.into_iter().filter(|pair| {
        let through = pair.loops.into_iter().zip(pair.lengths);
        let mut through = through.filter(|((from, to), _)| *to <= 1 && *from == 2);
        through.all(|(_, length)| length > 20)
    });
    let long: Vec<_> = long.collect();
    assert_eq!(long.len(), 3);
    for pair in long {
        for step in [8, 32, 64] {
            for profile in [Profile::render(), Profile::draft()] {
                // In draft, shorter ones last for a control step.
                if profile != Profile::render() && pair.lengths.iter().any(|length| *length < step)
                {
                    continue;
                }
                let session = session(step).with_profile(profile);
                let graph = pair.graph(Some(By::Twenty));
                let (heard, told) = play(&session, graph, &after_the_start, vec![], (147, END));
                let later = step + 20;
                let mut expected = vec![0.0; later];
                expected.extend(pair.program(after_the_start, END - later));
                assert_close(&heard, &expected, &format!("{pair:?} in steps of {step}"));
                let is_lengthened =
                    |told: &Condition| matches!(told, Condition::LoopLengthened { .. });
                assert!(!told.iter().any(is_lengthened), "{told:?}");
            }
        }
    }
}

/// A click that goes around in a loop for ever, through an effect.
fn echo(effect: NodeSpec, delay: NodeSpec) -> Vec<Change> {
    vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(MIX, "mix"),
        node(EFFECT, effect),
        node(DELAY, delay),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(11, into_mix(DELAY, MIX, 1, 1.0)),
        edge(12, way(MIX, EFFECT)),
        edge(13, way(EFFECT, DELAY)),
        edge(14, way(EFFECT, SINK)),
    ]
}

const CLICK: usize = 1000;

fn click(sample: usize) -> f64 {
    if sample == CLICK { 1.0 } else { 0.0 }
}

/// One of each time, so late in total.
fn repeats(times: impl IntoIterator<Item = usize>, later: usize) -> BTreeMap<usize, f64> {
    times.into_iter().map(|time| (time + later, 1.0)).collect()
}

fn assert_peaks(heard: &[f64], expected: &BTreeMap<usize, f64>, what: &str) {
    let heard = peaks(heard);
    let apart = |(at, peak): (&usize, &f64)| (peak - expected[at]).abs() < 1e-9;
    assert!(
        heard.keys().eq(expected.keys()) && heard.iter().all(apart),
        "{what}: {heard:?}, not {expected:?}"
    );
}

#[test]
fn an_echo_comes_at_its_time_in_every_profile_and_with_any_effect() {
    const END: usize = 5000;
    let effects = By::ALL.iter().map(|by| (behind(*by), by.samples()));
    let effects = effects.chain([(NodeSpec::new("level"), 0)]);
    for (effect, latency) in effects {
        for profile in [Profile::render(), Profile::draft()] {
            for step in [8, 64] {
                let session = session(step).with_profile(profile.clone());
                let graph = echo(effect.clone(), lasting(700));
                let (heard, told) = play(&session, graph, &click, vec![], (147, END));
                let later = step + latency;
                let times = (CLICK..END - later).step_by(700);
                assert_peaks(&heard, &repeats(times, later), &format!("{effect:?}"));
                assert_eq!(told, []);
            }
        }
    }
}

/// Behind each of two loop delays is an effect.
#[test]
fn several_loop_delays_share_the_latency_of_their_loop() {
    const END: usize = 6000;
    for lengths in [[10, 890], [890, 10], [450, 450], [60, 640]] {
        let mut graph = echo(behind(By::Hundred), lasting(lengths[0]));
        graph.extend([
            node(20, lasting(lengths[1])),
            node(21, behind(By::MoreThanAFade)),
        ]);
        graph.retain(|change| {
            let removed = [EdgeId::new(11)];
            !matches!(change, Change::AddEdge { id, .. } if removed.contains(id))
        });
        graph.extend([
            edge(30, way(DELAY, 21)),
            edge(31, way(21, 20)),
            edge(32, into_mix(20, MIX, 1, 1.0)),
        ]);
        let session = session(32);
        let length: usize = lengths.iter().sum();
        let (heard, told) = play(&session, graph, &click, vec![], (147, END));
        // The loop has room for all of its latency. But nobody can hear what comes out of the second
        // loop delay before it has gone through the effect in front of it.
        assert!(length > 100 + 530);
        let waits = (530 + 1usize).saturating_sub(lengths[1]);
        let later = 32 + waits + 100;
        let times = (CLICK..END - later).step_by(length);
        assert_peaks(&heard, &repeats(times, later), &format!("{lengths:?}"));
        let is_lengthened = |told: &Condition| matches!(told, Condition::LoopLengthened { .. });
        assert!(!told.iter().any(is_lengthened), "{told:?}");
    }
}

#[test]
fn a_graph_sounds_the_same_whatever_edits_led_to_it() {
    const END: usize = 4000;
    let session = session(32);
    // Two loops that share the effect, of which one is too short for it.
    let start = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(MIX, "mix"),
        node(EFFECT, behind(By::Hundred)),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(12, way(MIX, EFFECT)),
        edge(14, way(EFFECT, SINK)),
    ];
    let one = vec![
        node(20, lasting(70)),
        edge(30, way(EFFECT, 20)),
        edge(31, into_mix(20, MIX, 1, 0.5)),
    ];
    let other = vec![
        node(21, lasting(333)),
        edge(32, way(EFFECT, 21)),
        edge(33, into_mix(21, MIX, 2, 0.3)),
    ];
    let without = vec![Change::RemoveNode {
        id: NodeId::new(20),
    }];
    let orders = [
        vec![one.clone(), other.clone()],
        vec![other.clone(), one.clone()],
        vec![one.clone(), without, other, one],
    ];
    let late = |sample: usize| if sample == 2600 { 1.0 } else { 0.0 };
    let mut known: Option<(Vec<f64>, Vec<Condition>)> = None;
    for edits in orders {
        let edits = (0..)
            .zip(edits)
            .map(|(place, edit)| (100 + 600 * place, edit));
        let (heard, mut told) = play(&session, start.clone(), &late, edits.collect(), (64, END));
        // Of what has begun and ended there is nothing left.
        told.retain(|told| {
            !matches!(
                told,
                Condition::LoopLengthened {
                    phase: Phase::Ends,
                    ..
                }
            )
        });
        told.dedup();
        let (expected, conditions) = known.get_or_insert((heard.clone(), told.clone()));
        assert_close(&heard, expected, "another order");
        assert_eq!(told.last(), conditions.last());
    }
    let (heard, told) = known.expect("there were some");
    // It has to hold everything for one sample at least.
    let lengthened = (
        NodeId::new(20),
        31,
        Some((Some(NodeId::new(EFFECT)), 101)),
        Phase::Begins,
    );
    assert_eq!(told_of(&told).last(), Some(&lengthened));
    let later = 2600 + 32 + 100;
    assert!((heard[later] - 1.0).abs() < 1e-12);
    assert!((heard[later + 101] - 0.5).abs() < 1e-12);
    assert!((heard[later + 333] - 0.3).abs() < 1e-12);
}

/// When a click that goes around for ever comes back, and how much of it, if each time a part of it goes
/// through a loop of the one length, and what an edit brings of it through one of the other length.
fn around(first: usize, edit: usize, [old, new]: [usize; 2], end: usize) -> BTreeMap<usize, f64> {
    let mut all = BTreeMap::from([(first, 1.0)]);
    let mut next = Some(first);
    while let Some(time) = next {
        let (peak, comes) = (all[&time], share(edit, time));
        for (length, part) in [(old, 1.0 - comes), (new, comes)] {
            if part > 0.0 && time + length < end {
                *all.entry(time + length).or_default() += peak * part;
            }
        }
        next = all.range(time + 1..).next().map(|(time, _)| *time);
    }
    all
}

/// Everything that is heard later than the fades of the edit, and before them.
#[test]
fn no_repeat_is_lost_or_doubled_when_the_latency_or_the_length_of_a_loop_changes() {
    const END: usize = 6000;
    let bys = [By::One, By::Twenty, By::Hundred, By::MoreThanAFade];
    for (step, call) in [(8, 147), (32, 1), (64, 6000)] {
        for (from, to) in bys.into_iter().flat_map(|from| bys.map(|to| (from, to))) {
            for length in [560, 700, 1000] {
                // The click is long gone from the effect, still in it, in the fade, or comes later. The
                // repeats are at the same places.
                for edit in [1100, 1555, 1690, 1777, 2100] {
                    let session = session(step);
                    let graph = echo(behind(from), lasting(700));
                    let mut changes = vec![replace(EFFECT, behind(to))];
                    if length != 700 {
                        changes.push(lasts(DELAY, length));
                    }
                    let edits = vec![(edit, changes)];
                    let (heard, _) = play(&session, graph, &click, edits, (call, END));
                    let what = format!("{from:?} to {to:?} and {length} at {edit}, {step}");
                    // Times in the music. It is heard as much later as the latency is.
                    let all = around(CLICK, edit, [700, length], END - step);

                    // While the sink goes from one latency to the other, it hears both.
                    let [from, to] = [from, to].map(|by| step + by.samples());
                    let begins = edit + to;
                    let over = edit + FADE + from.max(to);
                    let clicks =
                        |later: usize| all.iter().map(move |(at, peak)| (at + later, *peak));
                    let before = clicks(from).filter(|(at, _)| *at < begins);
                    let after = clicks(to).filter(|(at, _)| (over..END).contains(at));
                    let expected: BTreeMap<_, _> = before.chain(after).collect();
                    let mut heard = heard;
                    heard[begins..over].fill(0.0);
                    assert_peaks(&heard, &expected, &what);
                }
            }
        }
    }
}

/// A node that stays hears the music later or earlier from the edit on, by as much as the latency before
/// it changes. So it hears as much of it twice, or not at all, as everybody does behind such an edit.
/// What has come through before that, and what comes after it, goes around as ever.
#[test]
fn behind_a_node_that_stays_only_the_change_of_latency_is_missing() {
    const END: usize = 9000;
    let bys = [By::One, By::Twenty, By::Hundred, By::MoreThanAFade];
    for (from, to) in bys.into_iter().flat_map(|from| bys.map(|to| (from, to))) {
        let change = from.samples().abs_diff(to.samples());
        for edit in [CLICK + 1 + change, CLICK + 1700 - FADE - change] {
            let mut graph = echo(behind(from), lasting(1700));
            graph.extend([plain(20, "level"), edge(30, way(EFFECT, 20))]);
            lead(&mut graph, 13, &way(20, DELAY));
            lead(&mut graph, 14, &way(20, SINK));
            let edits = vec![(edit, vec![replace(EFFECT, behind(to))])];
            let (mut heard, _) = play(&session(32), graph, &click, edits, (147, END));
            let times = (CLICK..END - 700).step_by(1700).skip(1);
            let expected = repeats(times, 32 + to.samples());
            heard[..CLICK + 1000].fill(0.0);
            let what = format!("{from:?} to {to:?} at {edit}");
            assert_peaks(&heard, &expected, &what);
        }
    }
}

/// Leads an edge elsewhere, before there is a graph.
fn lead(changes: &mut Vec<Change>, id: u64, edge: &Edge) {
    for change in changes {
        if let Change::AddEdge {
            id: own, edge: to, ..
        } = change
        {
            if *own == EdgeId::new(id) {
                *to = edge.clone();
            }
        }
    }
}

/// How far a fade is that begins at a sample.
fn share(begin: usize, sample: usize) -> f64 {
    share_of(FADE, begin, sample)
}

/// The same of a fade that lasts for so many samples.
fn share_of(fade: usize, begin: usize, sample: usize) -> f64 {
    let done = (sample + 1).saturating_sub(begin).min(fade);
    let [done, fade] = [done, fade].map(|own| u16::try_from(own).expect("a short time"));
    let x = f64::from(done) / f64::from(fade);
    x * x * (3.0 - 2.0 * x)
}

/// Mixes that follow each other, and loops that lead from one of them back to one, each with a loop
/// delay whose length edits change.
#[derive(Debug, Clone)]
struct Echoes {
    /// What is behind each mix but the last one.
    between: Vec<Option<NodeSpec>>,
    loops: Vec<Echo>,
    /// The moment of each edit, which loop delay it changes, and how long that lasts from then on.
    edits: Vec<(usize, usize, usize)>,
}

#[derive(Debug, Clone)]
struct Echo {
    from: usize,
    to: usize,
    length: usize,
    /// What is in front of the loop delay and behind it.
    before: Option<NodeSpec>,
    behind: Option<NodeSpec>,
}

/// How much of the sound goes on behind each mix, and in each loop.
const ONWARD: f64 = 0.9;
const BACK: f64 = -0.3;

impl Echoes {
    fn graph(&self) -> Vec<Change> {
        let mut changes = vec![mono(SOURCE, source::NAME), mono(SINK, sink::NAME)];
        let mut names = 100..;
        let mut name = || names.next().expect("there are enough");
        // Leads through something on the way, if there is anything.
        let mut through = |changes: &mut Vec<Change>, from: u64, on_the_way: &Option<NodeSpec>| {
            let Some(spec) = on_the_way else { return from };
            let own = name();
            changes.extend([node(own, spec.clone()), edge(name(), way(from, own))]);
            own
        };
        let mixes = 10..=10 + self.between.len() as u64;
        changes.extend(mixes.clone().map(|mix| plain(mix, "mix")));
        changes.push(edge(30, into_mix(SOURCE, 10, 0, 1.0)));
        changes.push(edge(31, way(*mixes.end(), SINK)));
        for (mix, between) in mixes.zip(&self.between) {
            let from = through(&mut changes, mix, between);
            changes.push(edge(40 + mix, into_mix(from, mix + 1, 0, ONWARD)));
        }
        for (place, echo) in (0..).zip(&self.loops) {
            let delay = 20 + place;
            let from = through(&mut changes, 10 + echo.from as u64, &echo.before);
            changes.extend([
                node(delay, lasting(echo.length)),
                edge(60 + place, way(from, delay)),
            ]);
            let from = through(&mut changes, delay, &echo.behind);
            let number = u32::try_from(place).expect("a few") + 1;
            let into = into_mix(from, 10 + echo.to as u64, number, BACK);
            changes.push(edge(70 + place, into));
        }
        changes
    }

    fn edits(&self) -> Vec<(usize, Vec<Change>)> {
        let edits = self.edits.iter();
        let edits =
            edits.map(|&(moment, echo, length)| (moment, vec![lasts(20 + echo as u64, length)]));
        edits.collect()
    }

    /// The same, one sample after the other. What goes into a loop now comes out after exactly the time
    /// that its loop delay lasts, and while an edit fades in, a part of it after the other time.
    fn program(&self, sound: impl Fn(usize) -> f64, fade: usize, end: usize) -> Vec<f64> {
        let mut back = vec![vec![0.0; end]; self.between.len() + 1];
        let mut heard = Vec::with_capacity(end);
        for now in 0..end {
            let mut onward = sound(now);
            for mix in 0..back.len() {
                let sum = onward + back[mix][now];
                for (place, echo) in self.loops.iter().enumerate() {
                    if echo.from != mix {
                        continue;
                    }
                    let mut parts = vec![(echo.length, 1.0)];
                    for &(moment, _, length) in self.edits.iter().filter(|own| own.1 == place) {
                        // An edit that changes nothing is not heard.
                        if parts.last().is_some_and(|last| last.0 == length) {
                            continue;
                        }
                        let comes = share_of(fade, moment, now);
                        for (_, part) in &mut parts {
                            *part *= 1.0 - comes;
                        }
                        parts.push((length, comes));
                    }
                    for (length, part) in parts {
                        if let Some(later) = back[echo.to].get_mut(now + length) {
                            *later += BACK * part * sum;
                        }
                    }
                }
                onward = ONWARD * sum;
                if mix + 1 == back.len() {
                    heard.push(sum);
                }
            }
        }
        heard
    }
}

/// Something on the way, how much latency it has, and whether it needs whole control steps.
type OnTheWay = Option<(By, bool)>;

fn on_the_way() -> impl Strategy<Value = OnTheWay> {
    let effect = (prop::sample::select(By::ALL), prop::bool::weighted(0.2));
    prop::option::weighted(0.5, effect)
}

/// Some, for control steps of so many samples.
///
/// Each loop has room for all that is on its way. If something is behind a loop delay, which makes the
/// mix there wait, each has room for everything there is. So no edit changes the time at which a mix
/// hears the music.
fn echoes(step: usize) -> impl Strategy<Value = Echoes> {
    let longer = || prop_oneof![0..8_usize, 0..1200_usize];
    let ends = (any::<Index>(), any::<Index>());
    let echo = (ends, longer(), on_the_way(), on_the_way());
    // Many of them begin in the fade of the one before.
    let apart = prop_oneof![1..500_usize, 1100..2000_usize];
    let edit = (apart, any::<Index>(), longer());
    let parts = (vec(on_the_way(), 0..3), vec(echo, 1..4), vec(edit, 0..12));
    parts.prop_map(move |(between, loops, edits)| {
        let latency = |own: &OnTheWay| own.map_or(0, |(by, _)| by.samples());
        let spec = |own: OnTheWay| {
            let (by, is_whole) = own?;
            let name = if is_whole { "late" } else { "behind" };
            Some(NodeSpec::new(name).with_setting(BY, by))
        };
        let of_loops = loops
            .iter()
            .flat_map(|(.., before, behind)| [before, behind]);
        let everything: usize = between.iter().chain(of_loops).map(latency).sum();
        let is_any_behind = loops.iter().any(|(.., behind)| latency(behind) > 0);
        // How long each loop has to last at least.
        let mut least = Vec::new();
        let loops = loops
            .into_iter()
            .map(|((one, other), longer, before, behind)| {
                let [one, other] = [one, other].map(|end| end.index(between.len() + 1));
                let (from, to) = (one.max(other), one.min(other));
                let on_it = between[to..from].iter().chain([&before, &behind]);
                let is_whole = on_it.clone().flatten().any(|(_, is_whole)| *is_whole);
                let own = if is_any_behind {
                    everything
                } else {
                    on_it.map(latency).sum()
                };
                let own = own + if is_whole { step } else { 1 };
                least.push(own);
                Echo {
                    from,
                    to,
                    length: own + longer,
                    before: spec(before),
                    behind: spec(behind),
                }
            });
        let loops: Vec<_> = loops.collect();
        let mut moment = 2000;
        let edits = edits.into_iter().map(|(later, echo, longer)| {
            moment += later;
            let echo = echo.index(loops.len());
            (moment, echo, least[echo] + longer)
        });
        Echoes {
            edits: edits.collect(),
            between: between.into_iter().map(spec).collect(),
            loops,
        }
    })
}

/// A core, and how many samples it computes in a call.
fn cores() -> impl Strategy<Value = (Session, usize)> {
    let rates = prop::sample::select(vec![44_100, 48_000, 96_000]);
    let steps = prop::sample::select(vec![1, 8, 32, 64]);
    let calls = prop_oneof![1..200_usize, Just(20_000)];
    (rates, steps, calls).prop_map(|(rate, step, call)| {
        let step = ControlStep::new(step).expect("a power of two");
        let rate = SampleRate::new(rate).expect("a valid rate");
        (Session::new(rate).with_step(step), call)
    })
}

fn sounds_like_the_program(
    echoes: &Echoes,
    session: &Session,
    call: usize,
) -> Result<(), TestCaseError> {
    let fade = usize::try_from(session.rate().hz() / 100).expect("a short time");
    let last = echoes.edits.last().map_or(0, |last| last.0);
    let end = last + 5000;
    let late = |sample| if sample < 1500 { 0.0 } else { noise(sample) };
    let core = Core::<f64>::new(session.clone(), registry());
    let (control, _audio) = core
        .start(&graph(session, echoes.graph()))
        .expect("a right graph");
    let later = usize::try_from(control.latency().sample(session.rate())).expect("a short time");
    let (heard, told) = play(session, echoes.graph(), &late, echoes.edits(), (call, end));
    let is_lengthened = |told: &Condition| matches!(told, Condition::LoopLengthened { .. });
    prop_assert!(!told.iter().any(is_lengthened), "{:?}", told);
    let expected = echoes.program(late, fade, end - later);
    for (at, (heard, expected)) in heard[later..].iter().zip(&expected).enumerate() {
        prop_assert!(
            (heard - expected).abs() < 1e-9,
            "{heard}, not {expected} at {at}"
        );
    }
    Ok(())
}

/// 100 cases, unless the environment says how many.
fn config() -> ProptestConfig {
    let config = ProptestConfig::default();
    match std::env::var_os("PROPTEST_CASES") {
        Some(_) => config,
        None => ProptestConfig {
            cases: 100,
            ..config
        },
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn loops_sound_like_a_program_that_goes_sample_by_sample(
        (echoes, (session, call)) in cores().prop_flat_map(|(session, call)| {
            (echoes(session.step().samples()), Just((session, call)))
        })
    ) {
        sounds_like_the_program(&echoes, &session, call)?;
    }
}

/// Mixes with edges and loop delays between them in any way. All of them are heard together.
#[derive(Debug, Clone)]
struct Tangle {
    /// What is behind each mix, if anything.
    effects: Vec<Option<NodeSpec>>,
    /// From one mix to a later one.
    edges: Vec<(usize, usize)>,
    detours: Vec<Detour>,
}

/// From any mix to any other one or back to itself, through a loop delay.
#[derive(Debug, Clone)]
struct Detour {
    from: usize,
    to: usize,
    length: usize,
    /// Whether what comes out is also heard without the mix.
    is_heard: bool,
}

/// How much of the sound goes on by each edge, by each detour, and from there to the sink.
const BY_EDGE: f64 = 0.1;
const BY_DETOUR: f64 = -0.1;
const FROM_DETOUR: f64 = 0.7;

/// How much of each mix is heard.
fn of_mix(place: usize) -> f64 {
    0.1 * f64::from(u32::try_from(place).expect("a few") + 1)
}

impl Tangle {
    fn graph(&self) -> Vec<Change> {
        let mut changes = vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            edge(4, way(MIX, SINK)),
        ];
        let mut ways = 1000..;
        let mut inputs = BTreeMap::new();
        // To the next input of a mix that nothing leads to.
        let mut lead = |from: u64, mix: u64, gain: f64| {
            let number = inputs.entry(mix).or_insert(0);
            let own = into_mix(from, mix, *number, gain);
            *number += 1;
            edge(ways.next().expect("there are enough"), own)
        };
        let mix = |place: usize| 100 + place as u64;
        let behind = |place: usize| match self.effects[place] {
            Some(_) => 200 + place as u64,
            None => mix(place),
        };
        for (place, effect) in self.effects.iter().enumerate() {
            changes.push(plain(mix(place), "mix"));
            if let Some(effect) = effect {
                changes.push(node(behind(place), effect.clone()));
                changes.push(edge(400 + place as u64, way(mix(place), behind(place))));
            }
            changes.push(lead(behind(place), MIX, of_mix(place)));
        }
        changes.push(lead(SOURCE, mix(0), 1.0));
        for &(from, to) in &self.edges {
            changes.push(lead(behind(from), mix(to), BY_EDGE));
        }
        for (own, detour) in (300..).zip(&self.detours) {
            changes.push(node(own, lasting(detour.length)));
            changes.push(edge(200 + own, way(behind(detour.from), own)));
            changes.push(lead(own, mix(detour.to), BY_DETOUR));
            changes.extend(detour.is_heard.then(|| lead(own, MIX, FROM_DETOUR)));
        }
        changes
    }

    /// The same, one sample after the other. It knows nothing of latency, only for how many samples the
    /// core has said that each loop delay lasts longer.
    fn program(&self, sound: impl Fn(usize) -> f64, longer: &[usize], end: usize) -> Vec<f64> {
        let mut mixes = vec![vec![0.0; end]; self.effects.len()];
        let mut heard = vec![0.0; end];
        for now in 0..end {
            let detours = self.detours.iter().zip(longer);
            let detours: Vec<_> = detours
                .map(|(detour, longer)| {
                    let before = now.checked_sub(detour.length + longer);
                    let from = before.map_or(0.0, |before| mixes[detour.from][before]);
                    (detour, from)
                })
                .collect();
            for place in 0..mixes.len() {
                let mut own = if place == 0 { sound(now) } else { 0.0 };
                for (from, _) in self.edges.iter().filter(|(_, to)| *to == place) {
                    own += BY_EDGE * mixes[*from][now];
                }
                for (_, from) in detours.iter().filter(|(detour, _)| detour.to == place) {
                    own += BY_DETOUR * from;
                }
                mixes[place][now] = own;
                heard[now] += of_mix(place) * own;
            }
            for (_, from) in detours.iter().filter(|(detour, _)| detour.is_heard) {
                heard[now] += FROM_DETOUR * from;
            }
        }
        heard
    }
}

fn tangle() -> impl Strategy<Value = Tangle> {
    const MIXES: usize = 5;
    let mix = || 0..MIXES;
    let effect = on_the_way().prop_map(|own| {
        let (by, is_whole) = own?;
        let name = if is_whole { "late" } else { "behind" };
        Some(NodeSpec::new(name).with_setting(BY, by))
    });
    let edges = vec((mix(), mix()), 2..8);
    let length = prop_oneof![1..6_usize, 1..40_usize, 1..300_usize];
    let detour = (mix(), mix(), length, any::<bool>());
    let detour = detour.prop_map(|(from, to, length, is_heard)| Detour {
        from,
        to,
        length,
        is_heard,
    });
    let parts = (vec(effect, MIXES), edges, vec(detour, 1..5));
    parts.prop_map(|(effects, edges, detours)| Tangle {
        effects,
        edges: edges.into_iter().filter(|(from, to)| from < to).collect(),
        detours,
    })
}

/// What leads from one graph to another. All that has another name goes, and what has the same one
/// changes.
fn between(from: &Graph, to: &Graph) -> Vec<Change> {
    let is_same = |id, own| to.edges.get(id) == Some(own);
    let gone = from.edges.iter().filter(|(id, own)| !is_same(*id, *own));
    let gone = gone.map(|(id, _)| Change::RemoveEdge { id: *id });
    let nodes = from.nodes.keys().filter(|id| !to.nodes.contains_key(id));
    let nodes = nodes.map(|id| Change::RemoveNode { id: *id });
    let mut changes: Vec<_> = gone.chain(nodes).collect();
    for (&id, spec) in &to.nodes {
        let spec = spec.clone();
        changes.extend(match from.nodes.get(&id) {
            None => Some(Change::AddNode {
                id,
                node: spec,
                group: None,
            }),
            Some(own) if own.type_name != spec.type_name => {
                Some(Change::ReplaceNode { id, node: spec })
            }
            Some(own) if own.settings != spec.settings => Some(Change::ChangeSettings {
                id,
                settings: spec.settings,
            }),
            Some(_) => None,
        });
    }
    let new = to.edges.iter();
    let new = new.filter(|(id, own)| from.edges.get(id) != Some(*own));
    changes.extend(new.map(|(&id, edge)| Change::AddEdge {
        id,
        edge: edge.clone(),
        group: None,
    }));
    changes
}

proptest! {
    #![proptest_config(ProptestConfig { max_global_rejects: 1_000_000, ..config() })]

    #[test]
    fn every_loop_lasts_as_long_as_the_core_says(
        tangles in vec(tangle(), 1..4),
        (session, call) in cores(),
        // With sound from the start on, or only after all edits, when nothing of them may be heard.
        is_late in any::<bool>(),
        apart in prop_oneof![Just(0), 1..700_usize],
    ) {
        const END: usize = 16_000;
        const LATE: usize = 6000;
        let rate = session.rate();
        let types = registry::<f64>();
        let mut graphs = Vec::new();
        for tangle in &tangles {
            let mut graph = Graph::default();
            let applied = Edit::new(tangle.graph()).apply(&mut graph, &types, &session);
            // A node that needs whole control steps can be on too short a loop.
            prop_assume!(applied.is_ok());
            graphs.push(graph);
        }
        let sound = |sample: usize| if is_late && sample < LATE { 0.0 } else { noise(sample) };
        let edits = graphs.windows(2).zip(0..);
        let edits = edits.map(|(own, number)| (700 + number * apart, between(&own[0], &own[1])));
        let first = tangles[0].graph();
        let (heard, told) = play(&session, first, &sound, edits.collect(), (call, END));

        let last = tangles.last().expect("there is one");
        let mut longer = vec![0; last.detours.len()];
        for told in told {
            match told {
                Condition::LoopLengthened { node, by, phase, .. } => {
                    let by = usize::try_from(by.sample(rate)).expect("a short time");
                    let own = usize::try_from(node.get()).expect("a low one") - 300;
                    match (longer.get_mut(own), phase) {
                        (Some(longer), Phase::Begins) => *longer += by,
                        (Some(longer), Phase::Ends) => *longer -= by,
                        // It has gone with an edit.
                        (None, _) => {}
                    }
                }
                Condition::LoopInStretches { .. } => {}
                _ => prop_assert!(false, "{:?}", told),
            }
        }
        let expected = last.program(sound, &longer, END);
        let core = Core::<f64>::new(session, types);
        let last = graphs.last().expect("there is one");
        let (control, _) = core.start(last).expect("a right graph");
        let later = usize::try_from(control.latency().sample(rate)).expect("a short time");
        // What was there before the edits gets quieter for as long as the loops go around.
        let (from, tolerance) = if is_late { (LATE, 1e-11) } else { (END - 1000, 1e-5) };
        for now in from..END {
            let (heard, expected) = (heard[now], expected[now - later]);
            prop_assert!(
                (heard - expected).abs() < tolerance,
                "{} and not {} at {}, {} later, longer by {:?}", heard, expected, now, later, longer
            );
        }
    }
}

/// The inner loop hears the music much later than the outer one, so it has time to wait before it gives
/// what it holds. How long the edit makes it must not matter for that.
#[test]
fn an_inner_loop_loses_and_doubles_nothing_when_its_length_changes() {
    for (from, to) in [(887, 82), (82, 887)] {
        for edit in [4050, 4439] {
            let inner = Echo {
                from: 1,
                to: 1,
                length: from,
                before: Some(behind(By::TwoSteps)),
                behind: None,
            };
            let outer = Echo {
                to: 0,
                length: 3000,
                before: None,
                ..inner.clone()
            };
            let echoes = Echoes {
                between: vec![Some(behind(By::MoreThanAFade))],
                loops: vec![inner, outer],
                edits: vec![(edit, 0, to)],
            };
            let same = sounds_like_the_program(&echoes, &session(32), 147);
            same.unwrap_or_else(|apart| panic!("{from} to {to} at {edit}: {apart}"));
        }
    }
}

/// Whatever has to fade out does so for each edit that comes before that is over.
#[test]
fn edits_in_a_fade_make_nothing_louder() {
    const END: usize = 8000;
    let through = |id: u64| {
        vec![
            mono(SOURCE, source::NAME),
            node(id, lasting(40)),
            mono(SINK, sink::NAME),
            edge(10, way(SOURCE, id)),
            edge(11, way(id, SINK)),
        ]
    };
    let another_sink = |place: usize| {
        let name = NodeSpec::new(sink::NAME);
        let mono = name.clone().with_setting(LAYOUT, Layout::mono());
        vec![replace(SINK, if place % 2 == 0 { name } else { mono })]
    };
    let another_length = |place: usize| vec![lasts(DELAY, 41 + place)];
    let kinds: [&dyn Fn(usize) -> Vec<Change>; 2] = [&another_length, &another_sink];
    for change in kinds {
        for apart in [1, 48, 384] {
            let edits = (0..10).map(|place| (2000 + place * apart, change(place)));
            let (heard, _) = play(
                &session(32),
                through(DELAY),
                &|_| 1.0,
                edits.collect(),
                (147, END),
            );
            for (at, level) in heard.iter().enumerate().skip(1500) {
                // Each length is a little longer than the one before, which leaves hardly a gap.
                assert!(
                    (0.9..1.0 + 1e-9).contains(level),
                    "{level} at {at}, {apart} apart"
                );
            }
        }
    }
}

/// While an effect that has just come hears the sound fade in, one more comes in front of it, which has a
/// loop delay.
#[test]
fn a_loop_delay_in_front_of_a_new_effect_makes_nothing_louder() {
    const END: usize = 5000;
    let [first, second] = [20, 21];
    let graph = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, SINK)),
    ];
    for (length, least) in [(1, 0.99), (100, 0.0)] {
        for apart in [1, 100, 300] {
            let mut one = led([(10, way(first, SINK))]);
            one.extend([plain(first, "level"), edge(11, way(SOURCE, first))]);
            let mut other = led([(11, way(second, first))]);
            other.extend([
                plain(second, "level"),
                node(DELAY, lasting(length)),
                edge(12, way(SOURCE, DELAY)),
                edge(13, way(DELAY, second)),
            ]);
            let edits = vec![(2000, one), (2000 + apart, other)];
            let (heard, _) = play(&session(32), graph.clone(), &|_| 1.0, edits, (147, END));
            let mut heard = heard.iter().skip(1500);
            let differs = heard.find(|level| !(least..1.0 + 1e-9).contains(*level));
            assert_eq!(differs, None, "{length} long, {apart} apart");
        }
    }
}

/// Nothing is heard with that of what was in the memory for its sound, also by those that hear it later.
#[test]
fn a_short_loop_begins_again_within_a_control_step() {
    const END: usize = 3000;
    let [late, last] = [20, 21];
    let changes = vec![
        mono(SOURCE, source::NAME),
        plain(MIX, "mix"),
        node(DELAY, lasting(5)),
        node(late, behind(By::Hundred)),
        plain(last, "mix"),
        mono(SINK, sink::NAME),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(11, way(MIX, DELAY)),
        edge(12, into_mix(DELAY, MIX, 1, 0.0)),
        edge(13, way(MIX, late)),
        edge(14, into_mix(late, last, 0, 1.0)),
        edge(15, into_mix(DELAY, last, 1, 1.0)),
        edge(16, way(last, SINK)),
    ];
    for apart in (7..400).step_by(7) {
        let clicks = [1024, 1024 + apart];
        let sound = |sample: usize| if clicks.contains(&sample) { 1.0 } else { 0.0 };
        let (heard, _) = play(&session(32), changes.clone(), &sound, vec![], (147, END));
        let later = clicks.map(|click| click + 32 + 100);
        let times = later.into_iter().flat_map(|first| [first, first + 5]);
        assert_peaks(&heard, &repeats(times, 0), &format!("{apart} apart"));
    }
}

/// Nothing comes out of a new effect before the edit, so it is heard at once and only what it hears fades
/// in. That is also so on a loop that is computed in stretches, wherever in a control step the edit
/// applies.
#[test]
fn a_new_effect_in_a_short_loop_keeps_the_level() {
    const END: usize = 2000;
    let mut graph = echo(NodeSpec::new("level"), lasting(5));
    lead(&mut graph, 11, &into_mix(DELAY, MIX, 1, 0.0));
    for edit in 1024..1056 {
        let edits = vec![(edit, vec![replace(EFFECT, NodeSpec::new("level"))])];
        let (heard, _) = play(&session(32), graph.clone(), &|_| 1.0, edits, (147, END));
        let whole = &heard[600..];
        assert_close(whole, &vec![1.0; whole.len()], &format!("{edit}"));
    }
}

/// The one before an edit and the one after it are at the same place, and together beyond all numbers.
#[test]
fn a_loop_delay_gives_only_numbers() {
    const END: usize = 5000;
    let graph = vec![
        mono(SOURCE, source::NAME),
        node(DELAY, lasting(1500)),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, DELAY)),
        edge(11, way(DELAY, SINK)),
    ];
    let edits = vec![(2000, vec![lasts(DELAY, 100)])];
    let loud = |_: usize| 0.9 * f64::MAX;
    let (heard, told) = play(&session(32), graph, &loud, edits, (147, END));
    assert!(heard.iter().all(|sample| sample.is_finite()));
    assert_eq!(heard[2800].to_bits(), 0.0_f64.to_bits());
    assert_eq!(heard[4500].to_bits(), loud(0).to_bits());
    let node = NodeId::new(DELAY);
    let is_it =
        |told: &Condition| matches!(told, Condition::NotANumber { node: own, .. } if *own == node);
    assert!(told.iter().any(is_it), "{told:?}");
}

/// Each time around it is half as loud, until hardly anything is left.
#[test]
fn a_loop_comes_to_an_end() {
    const END: usize = 3000;
    let mut graph = echo(NodeSpec::new("level"), lasting(1));
    lead(&mut graph, 11, &into_mix(DELAY, MIX, 1, 0.5));
    let (heard, _) = play(&session(32), graph, &click, vec![], (147, END));
    let last = heard.iter().rposition(|sample| *sample != 0.0);
    // The smallest number with all its digits in half the memory is 2 to the power of -126.
    assert_eq!(last, Some(CLICK + 32 + 127));
}

/// Each time around it is twice as loud, until there are no such numbers any more.
#[test]
fn a_loop_goes_on_after_it_was_louder_than_all_numbers() {
    const END: usize = 8000;
    let mut graph = echo(NodeSpec::new("level"), lasting(1));
    lead(&mut graph, 11, &into_mix(DELAY, MIX, 1, 2.0));
    let sound = |sample: usize| {
        if [1000, 5000].contains(&sample) {
            1.0
        } else {
            0.0
        }
    };
    let (heard, _) = play(&session(32), graph, &sound, vec![], (147, END));
    assert!(heard.iter().all(|sample| sample.is_finite()));
    for click in [1032, 5032] {
        assert_eq!(heard[click - 1..click + 3], [0.0, 1.0, 2.0, 4.0]);
    }
}

#[test]
fn what_is_in_a_loop_delay_comes_out_at_its_time() {
    const END: usize = 5000;
    for length in [300, 1500] {
        // Between two repeats, and just before one, a part of which then comes back as before.
        for edit in [1100, 1650] {
            let edits = vec![(edit, vec![lasts(DELAY, length)])];
            let graph = echo(NodeSpec::new("level"), lasting(700));
            let expected = around(CLICK, edit, [700, length], END - 32).into_iter();
            let expected = expected.map(|(time, peak)| (time + 32, peak)).collect();
            let (heard, _) = play(&session(32), graph, &click, edits, (147, END));
            assert_peaks(&heard, &expected, &format!("{length} at {edit}"));
        }
    }
}

/// Which nodes each of these edits exchanges without naming them. For the first one, where nothing fades
/// yet, this is known before it is sent.
fn renewed(changes: Vec<Change>, edits: Vec<(usize, Vec<Change>)>) -> Vec<Vec<u64>> {
    let session = session(32);
    let core = Core::<f64>::new(session.clone(), registry());
    let graph = graph(&session, changes);
    let (mut control, _audio) = core.start(&graph).expect("a right graph");
    let edits = edits.into_iter().enumerate();
    let edits = edits.map(|(number, (time, changes))| {
        let ready = control.preparer().expect("nothing is withdrawn");
        let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
        let known = edit.renewed().to_vec();
        let time = Flicks::from_sample(time as u64, session.rate());
        let sent = control.send_edit(edit, time).expect("there is room");
        assert_eq!(sent.at, time);
        if number == 0 {
            assert_eq!(known, sent.renewed);
        }
        sent.renewed.into_iter().map(NodeId::get).collect()
    });
    edits.collect()
}

fn led(ways: impl IntoIterator<Item = (u64, Edge)>) -> Vec<Change> {
    let ways = ways.into_iter().map(|(id, edge)| Change::ReplaceEdge {
        id: EdgeId::new(id),
        edge,
    });
    ways.collect()
}

#[test]
fn an_echo_goes_on_while_effects_in_its_loop_change_places() {
    const END: usize = 6000;
    let [first, last] = [20, 21];
    for by in [None, Some(By::Hundred), Some(By::MoreThanAFade)] {
        let one = by.map_or_else(|| NodeSpec::new("level"), behind);
        let graph = vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            node(first, one),
            plain(last, "level"),
            node(DELAY, lasting(1000)),
            edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
            edge(11, into_mix(DELAY, MIX, 1, 0.5)),
            edge(12, way(MIX, first)),
            edge(13, way(first, last)),
            edge(14, way(last, DELAY)),
            edge(15, way(last, SINK)),
        ];
        let swap = led([
            (12, way(MIX, last)),
            (13, way(last, first)),
            (14, way(first, DELAY)),
            (15, way(first, SINK)),
        ]);
        let edits = vec![(2200, swap)];
        assert_eq!(renewed(graph.clone(), edits.clone()), [[first, last]]);
        let heard = |edits| play(&session(32), graph.clone(), &noise, edits, (147, END)).0;
        assert_close(&heard(edits), &heard(vec![]), &format!("{by:?}"));
    }
}

/// An edge that goes still fades out, and only the loop delay kept what comes through it from going around at
/// once. So the loop delay can go with it, or at any time after it, and the nodes on that loop are exchanged.
#[test]
fn a_loop_delay_can_go_while_its_loop_still_fades_out() {
    const END: usize = 12_000;
    const TIME: usize = 3000;
    let opened = || Change::RemoveEdge {
        id: EdgeId::new(12),
    };
    let around = || {
        let gone = Change::RemoveNode {
            id: NodeId::new(DELAY),
        };
        vec![gone, edge(20, into_mix(EFFECT, MIX, 1, 0.5))]
    };
    let whole = NodeSpec::new("late").with_setting(BY, By::One);
    let ways = [
        vec![replace(DELAY, NodeSpec::new("level"))],
        vec![replace(DELAY, behind(By::MoreThanAFade))],
        vec![replace(DELAY, whole)],
        around(),
        // Another loop delay comes, so that there are as many as before.
        vec![
            replace(DELAY, NodeSpec::new("level")),
            node(20, lasting(1000)),
        ],
    ];
    for by in [By::One, By::MoreThanAFade] {
        let graph = vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            node(EFFECT, behind(by)),
            node(DELAY, lasting(1000)),
            edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
            edge(11, into_mix(DELAY, MIX, 1, 0.5)),
            edge(12, way(MIX, EFFECT)),
            edge(13, way(EFFECT, DELAY)),
            edge(14, way(MIX, SINK)),
        ];
        let heard = |edits| play(&session(32), graph.clone(), &noise, edits, (147, END)).0;
        let before = heard(vec![]);
        for way in &ways {
            let together = [vec![opened()], way.clone()].concat();
            let nodes = [MIX, EFFECT];
            assert_eq!(
                renewed(graph.clone(), vec![(TIME, together.clone())]),
                [nodes]
            );
            let after = heard(vec![(100, together.clone())]);
            let mut all = vec![vec![(TIME, together)]];
            all.extend(
                [0, 40, 470].map(|apart| vec![(TIME, vec![opened()]), (TIME + apart, way.clone())]),
            );
            for edits in all {
                let what = format!("{by:?}: {edits:?}");
                if edits.len() == 2 {
                    assert_eq!(renewed(graph.clone(), edits.clone())[1], nodes, "{what}");
                }
                let heard = heard(edits);
                assert_close(&heard[..TIME], &before[..TIME], &what);
                let over = TIME + 6000;
                assert_close(&heard[over..], &after[over..], &what);
            }
        }
    }
}

/// A loop delay is two parts, and neither of them leads to the other. So what takes its place is not on the way of
/// what it still gives, and the other way around. A source and a sink have only one side as well. Where nothing
/// goes around, all other nodes stay, with what rings in them.
#[test]
fn what_takes_the_place_of_another_kind_of_node_closes_no_loop_with_it() {
    let [other, second] = [20, 21];
    let level = || NodeSpec::new("level");
    let end = |name| NodeSpec::new(name).with_setting(LAYOUT, Layout::mono());
    let graph = |kind: NodeSpec, edges: Vec<Change>| {
        let nodes = vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            plain(EFFECT, "level"),
            plain(second, "mix"),
            node(other, kind),
            edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
            edge(11, way(MIX, EFFECT)),
            edge(12, into_mix(EFFECT, second, 0, 1.0)),
            edge(13, way(second, SINK)),
        ];
        [nodes, edges].concat()
    };
    let gone = |id| Change::RemoveEdge {
        id: EdgeId::new(id),
    };
    let back = || into_mix(other, MIX, 1, 0.5);
    let on = || into_mix(other, second, 1, 0.5);
    let into = || edge(30, way(EFFECT, other));
    let cases = [
        // A loop delay that nothing hears any more, and an effect that becomes one.
        (
            lasting(1000),
            vec![into(), edge(31, back())],
            vec![gone(31)],
            level(),
        ),
        (
            level(),
            vec![into(), edge(31, on())],
            vec![edge(32, back())],
            lasting(1000),
        ),
        // Something else comes out where a source was, and goes in where a sink was.
        (
            end(source::NAME),
            vec![edge(31, back())],
            vec![gone(31), into(), edge(32, on())],
            level(),
        ),
        (
            end(sink::NAME),
            vec![into()],
            vec![gone(30), edge(33, way(SOURCE, other)), edge(31, back())],
            level(),
        ),
        (
            end(source::NAME),
            vec![edge(31, back())],
            vec![gone(31), into()],
            end(sink::NAME),
        ),
        (
            end(sink::NAME),
            vec![into()],
            vec![gone(30), edge(31, back())],
            end(source::NAME),
        ),
    ];
    for (before, edges, changes, after) in cases {
        let graph = graph(before.clone(), edges);
        let after = vec![replace(other, after)];
        let what = format!("{} to {after:?}", before.type_name);
        let together = vec![(3000, [changes.clone(), after.clone()].concat())];
        assert_eq!(renewed(graph.clone(), together), [[0; 0]], "{what}");
        if before.type_name == loop_delay::NAME {
            let edits = vec![(3000, changes), (3100, after)];
            assert_eq!(renewed(graph, edits), [[0; 0]; 2], "{what}, one by one");
        }
    }
}

/// The same if the edit has been withdrawn and is sent once more, while the one before it stays.
#[test]
fn a_loop_delay_can_go_also_after_the_edit_was_withdrawn() {
    let session = session(32);
    let graph = graph(&session, echo(NodeSpec::new("level"), lasting(1000)));
    let core = Core::new(session.clone(), registry());
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let send = |control: &mut ControlSide<f64>, sample, change| {
        let ready = control.preparer().expect("nothing is withdrawn");
        let edit = ready
            .prepare(Edit::new(vec![change]))
            .expect("it makes sense");
        let sent = control.send_edit(edit, Flicks::from_sample(sample, session.rate()));
        sent.expect("there is room")
    };
    let id = EdgeId::new(12);
    send(&mut control, 3000, Change::RemoveEdge { id });
    let ordinary = || replace(DELAY, NodeSpec::new("level"));
    let first = send(&mut control, 3040, ordinary());
    control.withdraw_edits(first.number).expect("there is room");
    let mut device = Device {
        sound: &noise,
        first: 0,
        heard: vec![0.0; 6000],
    };
    audio.compute(0, &mut device);
    let again = send(&mut control, 3040, ordinary());
    assert_eq!(first.renewed, [MIX, EFFECT].map(NodeId::new));
    assert_eq!(again.renewed, first.renewed);
    audio.compute(6000, &mut device);
}

/// A node that needs whole control steps cannot be on a loop with a loop delay that is shorter, also not
/// for as long as old and new edges are both there. What has nothing to do with that stays.
#[test]
fn a_loop_delay_is_exchanged_only_if_it_comes_together_with_a_node_that_needs_whole_steps() {
    let [first, whole, last] = [20, 21, 22];
    let short = |length| {
        vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            plain(first, "level"),
            node(DELAY, lasting(length)),
            node(whole, NodeSpec::new("late").with_setting(BY, By::One)),
            plain(last, "level"),
            edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
            edge(11, into_mix(DELAY, MIX, 1, 0.5)),
            edge(12, way(MIX, first)),
            edge(13, way(first, DELAY)),
            edge(14, way(SOURCE, whole)),
            edge(15, way(first, last)),
            edge(16, way(last, SINK)),
        ]
    };
    // It comes into the loop, which has to be long enough for that afterwards.
    let mut into = led([(13, way(whole, DELAY)), (14, way(first, whole))]);
    into.push(lasts(DELAY, 400));
    // It comes before it, or after it.
    let before = led([(10, into_mix(whole, MIX, 0, 1.0))]);
    let after = led([(14, way(first, whole)), (15, way(whole, last))]);
    // Others change places beside it.
    let beside = led([(10, into_mix(last, MIX, 0, 1.0)), (15, way(SOURCE, last))]);
    let of = |length, change: &Vec<Change>| renewed(short(length), vec![(1000, change.clone())]);
    for change in [&before, &after] {
        assert_eq!(of(3, change), [[0; 0]]);
    }
    assert_eq!(of(3, &into), [[MIX, first, whole]]);
    assert_eq!(of(300, &into), [[0; 0]]);
    for length in [3, 300] {
        assert_eq!(of(length, &beside), [[MIX, first, last]]);
    }
    // A short one that only leads away from a loop with such a node.
    let mut away = echo(
        NodeSpec::new("late").with_setting(BY, By::One),
        lasting(400),
    );
    away.extend([node(last, lasting(3)), edge(17, way(EFFECT, last))]);
    away.extend(led([(14, way(last, SINK))]));
    let edits = vec![(1000, vec![lasts(last, 4)])];
    assert_eq!(renewed(away, edits), [[0; 0]]);
}

/// What the sink gives and which nodes each edit exchanges without naming them, for calls of so many
/// frames. The edits have the sample at which they apply, and that at which they are sent.
fn play_sent(
    changes: &[Change],
    edits: &[(usize, usize, Vec<Change>)],
    (call, end): (usize, usize),
) -> (Vec<f64>, Vec<Vec<NodeId>>) {
    let session = session(32);
    let core = Core::new(session.clone(), registry());
    let graph = graph(&session, changes.to_vec());
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut device = Device {
        sound: &noise,
        first: 0,
        heard: vec![0.0; end],
    };
    let mut waiting = edits.iter().peekable();
    let mut renewed = Vec::new();
    while device.first < end {
        while let Some((time, _, changes)) = waiting.next_if(|(_, sent, _)| *sent <= device.first) {
            let ready = control.preparer().expect("nothing is withdrawn");
            let edit = ready.prepare(Edit::new(changes.clone()));
            let time = Flicks::from_sample(*time as u64, session.rate());
            let sent = control.send_edit(edit.expect("it makes sense"), time);
            renewed.push(sent.expect("there is room").renewed);
        }
        let frames = call.min(end - device.first);
        audio.compute(frames, &mut device);
        device.first += frames;
    }
    (device.heard, renewed)
}

/// A short loop delay is exchanged together with a node that needs whole control steps. Long after that,
/// but maybe before the control side has heard that it is gone, comes another edit.
#[test]
fn it_makes_no_difference_when_an_edit_is_sent_after_a_short_loop_delay_has_gone() {
    let whole = NodeSpec::new("late").with_setting(BY, By::One);
    let graph = echo(NodeSpec::new("level"), lasting(5));
    let first = vec![lasts(DELAY, 700), replace(EFFECT, whole.clone())];
    let second = vec![replace(EFFECT, whole)];
    let sent_at = |sent: usize, call: usize| {
        let edits = [(1000, 0, first.clone()), (5000, sent, second.clone())];
        play_sent(&graph, &edits, (call, 8000))
    };
    let (expected, renewed) = sent_at(4900, 100);
    assert_eq!(renewed, [vec![NodeId::new(MIX)], vec![]]);
    for (sent, call) in [(0, 100), (1200, 100), (2500, 100), (2500, 2500)] {
        let (heard, now) = sent_at(sent, call);
        assert_eq!(now, renewed, "sent at {sent}");
        assert!(heard == expected, "sent at {sent} in calls of {call}");
    }
}

/// An edit takes a node that needs whole control steps out of a loop. When the next one makes the loop delay
/// short, nothing comes through the old way in any more, but the control side does not know yet that it
/// is gone.
#[test]
fn a_loop_can_be_short_as_soon_as_a_node_that_needs_whole_steps_has_left_it() {
    let [whole, last] = [20, 21];
    let graph = [
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(MIX, "mix"),
        node(whole, NodeSpec::new("late").with_setting(BY, By::One)),
        plain(last, "mix"),
        node(DELAY, lasting(400)),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(11, into_mix(DELAY, MIX, 1, 0.5)),
        edge(12, way(MIX, whole)),
        edge(13, into_mix(whole, last, 0, 1.0)),
        edge(14, way(last, DELAY)),
        edge(15, way(last, SINK)),
    ];
    let mut out = led([(12, way(SOURCE, whole))]);
    out.push(edge(16, into_mix(MIX, last, 1, 1.0)));
    let sent_at = |sent| {
        let edits = [(1000, 0, out.clone()), (3000, sent, vec![lasts(DELAY, 5)])];
        play_sent(&graph, &edits, (100, 5000))
    };
    let (expected, renewed) = sent_at(2900);
    assert_eq!(renewed, [[]; 2]);
    assert_eq!(sent_at(0), (expected, renewed));
}

/// While the length of a loop delay changes several times in one fade, several halves of it store for the
/// same samples. In which order depends on nothing that an edit long before has left free.
#[test]
fn to_the_last_bit_it_makes_no_difference_when_edits_of_a_loop_delay_are_sent() {
    let graph = echo(NodeSpec::new("level"), lasting(700));
    let first: Vec<_> = (20..26).map(|id| plain(id, "level")).collect();
    let gone = (20..26).map(|id| Change::RemoveNode {
        id: NodeId::new(id),
    });
    let gone: Vec<_> = gone.collect();
    let sent_at = |sent| {
        let mut edits = vec![(1000, 0, first.clone()), (1200, 0, gone.clone())];
        let lengths = (0..5).map(|number| {
            let change = lasts(DELAY, 690 - 10 * number);
            (3000 + 70 * number, sent, vec![change])
        });
        edits.extend(lengths);
        play_sent(&graph, &edits, (100, 6000)).0
    };
    assert_eq!(sent_at(0), sent_at(2900));
}

/// The loop is gone after the edit, so its loop delay can be short. But the old way back is still there.
#[test]
fn a_loop_that_an_edit_takes_away_is_exchanged_if_its_loop_delay_gets_shorter() {
    const END: usize = 4000;
    let graph = echo(
        NodeSpec::new("late").with_setting(BY, By::One),
        lasting(400),
    );
    // Behind the loop delay or behind the mix.
    for edge in [11, 12] {
        let id = EdgeId::new(edge);
        let edits = vec![(2100, vec![Change::RemoveEdge { id }, lasts(DELAY, 5)])];
        assert_eq!(renewed(graph.clone(), edits.clone()), [[MIX, EFFECT]]);
        let (heard, _) = play(&session(32), graph.clone(), &click, edits, (147, END));
        assert_peaks(&heard[..2100], &repeats([1000, 1400, 1800], 33), "before");
        assert_peaks(&heard[2100 + FADE + 33..], &repeats([], 0), "after");
    }
}

/// Before the edit there is no node that needs whole control steps, or afterwards.
#[test]
fn a_loop_delay_can_get_long_as_such_a_node_comes_and_short_as_it_goes() {
    let whole = || NodeSpec::new("late").with_setting(BY, By::One);
    let plain = || NodeSpec::new("level");
    let comes = vec![lasts(DELAY, 700), replace(EFFECT, whole())];
    let goes = vec![lasts(DELAY, 5), replace(EFFECT, plain())];
    for (graph, edit) in [
        (echo(plain(), lasting(5)), comes),
        (echo(whole(), lasting(700)), goes),
    ] {
        assert_eq!(renewed(graph, vec![(1000, edit)]), [[MIX]]);
    }
}

#[test]
fn what_an_edit_exchanges_follows_from_the_one_on_which_it_builds() {
    let whole = NodeSpec::new("late").with_setting(BY, By::One);
    let session = session(32);
    let graph = graph(&session, echo(NodeSpec::new("level"), lasting(700)));
    let core = Core::<f64>::new(session.clone(), registry());
    let (mut control, _audio) = core.start(&graph).expect("a right graph");
    let ready = control.preparer().expect("nothing is withdrawn");
    let first = ready.prepare(Edit::new(vec![lasts(DELAY, 5)]));
    let first = first.expect("it makes sense");
    let second = Edit::new(vec![lasts(DELAY, 700), replace(EFFECT, whole)]);
    let second = ready.after(&first).prepare(second).expect("so does this");
    assert_eq!(second.renewed(), [NodeId::new(MIX)]);
    for (edit, sample) in [(first, 1000), (second, 3000)] {
        let known = edit.renewed().to_vec();
        let sent = control.send_edit(edit, Flicks::from_sample(sample, session.rate()));
        assert_eq!(sent.expect("there is room").renewed, known);
    }
}

/// Of two loop delays in a row, one is long enough for a node that needs whole control steps, and after
/// the edit the other one is.
#[test]
fn two_loop_delays_can_exchange_their_lengths_around_a_node_that_needs_whole_steps() {
    const END: usize = 4000;
    let [whole, other] = [20, 21];
    let graph = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(MIX, "mix"),
        node(whole, NodeSpec::new("late").with_setting(BY, By::One)),
        node(DELAY, lasting(400)),
        node(other, lasting(5)),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(11, into_mix(other, MIX, 1, 1.0)),
        edge(12, way(MIX, whole)),
        edge(13, way(whole, DELAY)),
        edge(14, way(DELAY, other)),
        edge(15, way(MIX, SINK)),
    ];
    let edits = vec![(2100, vec![lasts(DELAY, 5), lasts(other, 400)])];
    assert_eq!(renewed(graph.clone(), edits.clone()), [[MIX, whole]]);
    let (heard, _) = play(&session(32), graph, &click, edits, (147, END));
    let before = repeats([1000, 1405, 1810], 32);
    assert_peaks(&heard[..2100], &before, "before the edit");
    // What was in the loop fades out with it.
    assert_peaks(&heard[2100 + FADE + 32..], &repeats([], 0), "after it");
}

/// Here a node that needs whole control steps comes behind a loop delay that still stores what the same
/// node gave before, for as long as the latency there, after an edit has taken that way away.
#[test]
fn a_loop_delay_is_exchanged_if_it_still_stores_what_the_edit_before_has_taken_away() {
    const END: usize = 5000;
    let [before, whole] = [20, 21];
    let graph = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        node(before, behind(By::MoreThanAFade)),
        node(whole, NodeSpec::new("late").with_setting(BY, By::One)),
        node(DELAY, lasting(1)),
        edge(10, way(SOURCE, before)),
        edge(11, way(before, whole)),
        edge(12, way(whole, DELAY)),
        edge(13, way(DELAY, SINK)),
    ];
    let late = |sample: usize| if sample == 3500 { 1.0 } else { 0.0 };
    // The second way also makes everything as early as it is after the last edit.
    for first in [
        led([(12, way(SOURCE, DELAY))]),
        led([(12, way(SOURCE, DELAY)), (11, way(SOURCE, whole))]),
    ] {
        let last = led([(11, way(DELAY, whole)), (13, way(whole, SINK))]);
        let edits = vec![(1000, first), (1000, last)];
        let expected = [vec![], vec![DELAY, whole]];
        assert_eq!(renewed(graph.clone(), edits.clone()), expected);
        let (heard, _) = play(&session(32), graph.clone(), &late, edits, (147, END));
        let times: Vec<_> = peaks(&heard).into_keys().collect();
        assert_eq!(times, [3500 + 32 + 1 + 1]);
    }
}

#[test]
fn a_loop_delay_that_begins_anew_holds_nothing() {
    const END: usize = 4000;
    let clear = Change::ClearNode {
        id: NodeId::new(DELAY),
    };
    let same = lasts(DELAY, 700);
    for (change, count) in [
        (clear, 1),
        (replace(DELAY, lasting(700)), 1),
        (same, 5),
        (replace(SINK, NodeSpec::new(sink::NAME)), 5),
    ] {
        let graph = echo(NodeSpec::new("level"), lasting(700));
        let edits = vec![(1200, vec![change.clone()])];
        let (heard, _) = play(&session(32), graph, &click, edits, (147, END));
        assert_eq!(peaks(&heard).len(), count, "{change:?}");
    }
}

/// What a loop delay for CV hears with much latency still goes in after the edit that takes it away. The
/// edit is over only after that.
#[test]
fn an_edit_is_over_only_when_a_cv_loop_delay_that_goes_has_heard_the_last() {
    const EDIT: u64 = 1000;
    let session = session(32);
    let to_delay = Edge::new(
        End::new(NodeId::new(EFFECT), CV_OUT.name()),
        (NodeId::new(DELAY), loop_delay::CV_IN),
    );
    let graph = graph(
        &session,
        vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            node(20, behind(By::MoreThanAFade)),
            plain(EFFECT, "follower"),
            node(DELAY, cv_lasting(100)),
            edge(10, way(SOURCE, SINK)),
            edge(11, way(SOURCE, 20)),
            edge(12, way(20, EFFECT)),
            edge(13, to_delay),
        ],
    );
    let core = Core::<f64>::new(session.clone(), registry());
    let (mut control, _audio) = core.start(&graph).expect("a right graph");
    let ready = control.preparer().expect("nothing is withdrawn");
    let id = NodeId::new(DELAY);
    let edit = ready.prepare(Edit::new(vec![Change::RemoveNode { id }]));
    let time = Flicks::from_sample(EDIT, session.rate());
    let sent = control.send_edit(edit.expect("it makes sense"), time);
    let ends = sent.expect("there is room").ends.sample(session.rate());
    // It hears the source a control step later.
    let lag = 32 + By::MoreThanAFade.samples() + FADE;
    assert_eq!(ends, EDIT + lag as u64);
}

/// A pulse of CV that goes around in a loop and is heard as sound.
fn cv_loop(length: u32) -> Vec<Change> {
    let from = |id: u64, name: &str| End::new(NodeId::new(id), name);
    vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(EFFECT, "follower"),
        plain(MIX, "cv mix"),
        node(DELAY, cv_lasting(length)),
        plain(20, "to audio"),
        edge(10, way(SOURCE, EFFECT)),
        edge(
            11,
            Edge::new(from(EFFECT, CV_OUT.name()), (NodeId::new(MIX), CV)),
        ),
        edge(
            12,
            Edge::new(
                from(DELAY, loop_delay::CV_OUT.name()),
                (NodeId::new(MIX), CVS.at(0)),
            ),
        ),
        edge(
            13,
            Edge::new(
                from(MIX, CV_OUT.name()),
                (NodeId::new(DELAY), loop_delay::CV_IN),
            ),
        ),
        edge(
            14,
            Edge::new(from(MIX, CV_OUT.name()), (NodeId::new(20), CV)),
        ),
        edge(15, way(20, SINK)),
    ]
}

fn cv_lasting(length: u32) -> NodeSpec {
    NodeSpec::new(loop_delay::CV_NAME).with_setting(loop_delay::LENGTH, length)
}

fn lasts_for_cv(length: u32) -> Change {
    Change::ChangeSettings {
        id: NodeId::new(DELAY),
        settings: cv_lasting(length).settings,
    }
}

#[test]
fn cv_goes_around_as_sound_does() {
    const END: usize = 6000;
    // The pulse is highest at the end of the control step in which the click is.
    let first = (CLICK + 32).next_multiple_of(32) - 1;
    let highest = |sound: &[f64]| {
        let peaks = peaks(sound).into_iter();
        let peaks = peaks.filter(|(_, peak)| *peak > 0.99);
        peaks.map(|(at, _)| at).collect::<Vec<_>>()
    };
    for call in [1, 147, END] {
        let session = session(32);
        let (heard, told) = play(&session, cv_loop(1600), &click, vec![], (call, END));
        let expected: Vec<_> = (first..END).step_by(1600).collect();
        assert_eq!((highest(&heard), told), (expected, vec![]));

        // What is in it by then comes out at its time, and all that follows with the other length.
        for length in [1280, 1920] {
            let change = Change::ChangeSettings {
                id: NodeId::new(DELAY),
                settings: cv_lasting(length).settings,
            };
            let edits = vec![(first + 500, vec![change])];
            let (heard, _) = play(&session, cv_loop(1600), &click, edits, (call, END));
            let length = usize::try_from(length).expect("a short time");
            let expected = (first + 1600..END).step_by(length);
            let expected: Vec<_> = [first].into_iter().chain(expected).collect();
            assert_eq!(highest(&heard), expected, "{length}");
        }
    }
}

/// A value that rises evenly goes on doing so while many edits change how long it is held.
#[test]
fn cv_does_not_jump_however_many_edits_follow_each_other() {
    const END: usize = 6000;
    let mut graph = cv_loop(1280);
    let from = End::new(NodeId::new(DELAY), loop_delay::CV_OUT.name());
    lead(&mut graph, 14, &Edge::new(from, (NodeId::new(20), CV)));
    graph.retain(|change| !matches!(change, Change::AddEdge { id, .. } if *id == EdgeId::new(12)));
    let rises = |sample: usize| f64::from(u16::try_from(sample).expect("a short time")) / 6000.0;
    // The follower gives the sum of a control step.
    let sound = |sample: usize| rises(sample) / 32.0;
    for apart in [1, 40] {
        let edits = (0..12).map(|place| {
            let settings = cv_lasting(1281 + u32::try_from(place).expect("a few")).settings;
            let id = NodeId::new(DELAY);
            (
                3000 + place * apart,
                vec![Change::ChangeSettings { id, settings }],
            )
        });
        let (heard, _) = play(
            &session(32),
            graph.clone(),
            &sound,
            edits.collect(),
            (147, END),
        );
        for (at, level) in heard.iter().enumerate().skip(2000) {
            // The end of a control step has the value of its last sample, as if it came so much later.
            let expected = rises(at - 1280 - 32);
            assert!(
                (level - expected).abs() < 50.0 / 6000.0,
                "{level}, not {expected} at {at}"
            );
        }
    }
}

/// Only so many edits can store values for the same moment. One that has not begun is not among them.
#[test]
fn many_edits_change_nothing_of_cv_before_their_moments() {
    const END: usize = 4000;
    let lengths = [1290, 1315, 1340, 1375];
    let edits = |count: usize| {
        let edits = lengths[..count].iter().enumerate();
        let edits =
            edits.map(|(place, &length)| (1000 + 64 * place + 20, vec![lasts_for_cv(length)]));
        edits.collect::<Vec<_>>()
    };
    let heard = [3, 4].map(|count| {
        play(
            &session(32),
            cv_loop(1280),
            &noise,
            edits(count),
            (147, END),
        )
        .0
    });
    let moment: usize = 1000 + 64 * 3 + 20;
    let same = heard[0].iter().zip(&heard[1]);
    let same = same.take_while(|(before, after)| (**before - **after).abs() < 1e-12);
    // The value for the end of the next control step is the first one that it stores, and comes out after
    // its length. It takes a control step until sound from the source is there.
    let first = moment.next_multiple_of(32) + 1375 + 1;
    assert_eq!(same.count(), first);
}

/// Each edit lets another half of the loop delay store. The later ones store for longer, so for one moment they
/// store before the earlier ones, and all of them still fade. With room for fewer, the reference knows what comes of it.
#[test]
fn eight_lengths_of_a_loop_delay_for_cv_can_follow_each_other_within_one_fade() {
    const END: usize = 4000;
    const COUNT: u32 = 8;
    let edits = (0..COUNT).map(|place| {
        let change = lasts_for_cv(1290 + 30 * place);
        (1000 + 32 * place as usize, vec![change])
    });
    let edits: Vec<_> = edits.collect();
    let sent = edits.iter().cloned().map(|(time, changes)| Sent {
        time: Flicks::from_sample(time as u64, rate()),
        // All are sent before the first sample.
        arrives: 0,
        what: What::Edit(Edit::new(changes)),
        renewed: Vec::new(),
    });
    let sent: Vec<_> = sent.collect();
    let types = registry::<f64>();
    for room in [16, 7, 3, 1] {
        let session = session(32).with_cv_loop_edits(room);
        let (heard, _) = play(&session, cv_loop(1280), &noise, edits.clone(), (147, END));
        let reference = Reference {
            types: &types,
            session: &session,
            transport: at_the_start(rate()),
            source: |_, _, sample| noise(usize::try_from(sample).expect("a short time")),
            steps: END / 32,
        };
        let expected = reference.compute(&graph(&session, cv_loop(1280)), &sent);
        let expected = expected.expect("it is a number");
        // Where the core has room for all of them, nothing depends on which of them come together first.
        assert_eq!(expected.is_rounded, room < COUNT as usize);
        let most = if expected.is_rounded { 1e-12 } else { 0.0 };
        let expected = &expected.sounds[&(NodeId::new(SINK), 1)][0];
        let differs = heard
            .iter()
            .zip(expected)
            .position(|(a, b)| (a - b).abs() > most);
        assert_eq!(differs, None, "room for {room}");
    }
}

/// The number of edits that can overlap belongs to the session. With as many as there are, the CV is right but for
/// rounding. With fewer, what is stored while they overlap is wrong, and everything after that is right.
#[test]
fn a_session_says_how_many_lengths_of_a_loop_delay_for_cv_can_overlap() {
    const LAST: usize = 1000 + 32 * 7;
    let edits = (0..8).map(|place| {
        let change = lasts_for_cv(1290 + 30 * place);
        (1000 + 32 * place as usize, vec![change])
    });
    let edits: Vec<_> = edits.collect();
    let heard = |count| {
        let session = session(32).with_cv_loop_edits(count);
        assert_eq!(session.cv_loop_edits(), count.max(1));
        // It goes around once only, so that nothing that was wrong comes back.
        let mut graph = cv_loop(1280);
        graph.retain(
            |change| !matches!(change, Change::AddEdge { id, .. } if *id == EdgeId::new(12)),
        );
        let to_sound = Edge::new(
            End::new(NodeId::new(DELAY), loop_delay::CV_OUT.name()),
            (NodeId::new(30), CV),
        );
        graph.extend([
            plain(30, "to audio"),
            mono(31, sink::NAME),
            edge(40, to_sound),
            edge(41, way(30, 31)),
        ]);
        play(&session, graph, &noise, edits.clone(), (147, 5000)).0
    };
    let expected = heard(16);
    for enough in [8, 9, 100] {
        assert_close(&heard(enough), &expected, "as many as there are");
    }
    let largest = |apart: &[f64]| apart.iter().copied().fold(0.0, math::max);
    for few in [0, 1, 4] {
        let apart: Vec<_> = heard(few)
            .iter()
            .zip(&expected)
            .map(|(one, other)| (one - other).abs())
            .collect();
        let over = LAST + FADE + 1500 + 64;
        assert!(largest(&apart[..over]) > 1e-3, "{few}");
        assert!(largest(&apart[over..]) < 1e-12, "{few}");
    }
}

/// Which node makes a loop longer, if it is not the profile, and how many samples it has to last at least.
type Longer = (Option<NodeId>, u64);

/// What a condition says of a loop: the loop delay, how many samples, why it is longer if it is, and the
/// phase.
fn told_of(told: &[Condition]) -> Vec<(NodeId, u64, Option<Longer>, Phase)> {
    let told = told.iter().map(|told| match *told {
        Condition::LoopInStretches {
            node,
            samples,
            phase,
            ..
        } => (node, samples, None, phase),
        Condition::LoopLengthened {
            node,
            by,
            shortest,
            cause,
            phase,
            ..
        } => {
            let slowest = match cause {
                Lengthening::Profile => None,
                Lengthening::Latency { slowest, .. } => Some(slowest),
                ref other => panic!("{other:?}"),
            };
            let longer = (slowest, shortest.sample(rate()));
            (node, by.sample(rate()), Some(longer), phase)
        }
        ref other => panic!("{other:?}"),
    });
    told.collect()
}

#[test]
fn the_application_learns_what_becomes_of_a_loop() {
    let (render, draft) = (Profile::render(), Profile::draft());
    let level = || NodeSpec::new("level");
    let long = (behind(By::Hundred), 700);
    // The effect that an application can name, and the shortest time that it can offer.
    let by_latency = (Some(NodeId::new(EFFECT)), 101);
    let by_profile = (None, 32);
    let cases = [
        (&render, (level(), 32), vec![]),
        (&render, (level(), 5), vec![(5, None)]),
        (&draft, (level(), 5), vec![(27, Some(by_profile))]),
        (&render, long.clone(), vec![]),
        (&draft, long.clone(), vec![]),
        // What the latency leaves of it is as short as that.
        (&render, (behind(By::Hundred), 107), vec![(7, None)]),
        (&render, (behind(By::Hundred), 101), vec![(1, None)]),
        (
            &render,
            (behind(By::Hundred), 70),
            vec![(1, None), (31, Some(by_latency))],
        ),
        // At least a control step, and then as much more as the latency asks for.
        (
            &draft,
            (behind(By::Hundred), 5),
            vec![(1, None), (27, Some(by_profile)), (69, Some(by_latency))],
        ),
    ];
    let node = NodeId::new(DELAY);
    for (profile, (effect, length), expected) in cases {
        let session = session(32).with_profile(profile.clone());
        let phases = |phase| {
            let expected = expected.iter();
            expected.map(move |&(samples, longer)| (node, samples, longer, phase))
        };
        let begins: Vec<_> = phases(Phase::Begins).collect();
        let what = format!("{effect:?} in {length}");
        let short = echo(effect.clone(), lasting(length));
        let (_, told) = play(&session, short.clone(), &click, vec![], (147, 2000));
        assert_eq!(told_of(&told), begins, "{what}");

        // It is over when an edit makes it so, and not told again if another one leaves it alone.
        let repaired = vec![replace(EFFECT, long.0.clone()), lasts(DELAY, long.1)];
        let another = vec![plain(20, "mix")];
        let edits = vec![(400, another), (1000, repaired)];
        let (_, told) = play(&session, short, &click, edits, (147, 2000));
        let both: Vec<_> = begins.into_iter().chain(phases(Phase::Ends)).collect();
        assert_eq!(told_of(&told), both, "{what}");
    }
}

/// Next to a loop in which everything is computed in stretches are a loop delay on no loop, and a loop with
/// one more loop delay that is long enough.
#[test]
fn only_what_is_computed_in_stretches_is_said_to_be() {
    let [alone, second, short, long, end, last] = [20, 21, 22, 23, 24, 25];
    let mut graph = echo(NodeSpec::new("level"), lasting(5));
    graph.extend([
        node(alone, lasting(3)),
        mono(end, sink::NAME),
        edge(30, way(SOURCE, alone)),
        edge(31, way(alone, end)),
        plain(second, "mix"),
        node(short, lasting(3)),
        node(long, lasting(400)),
        mono(last, sink::NAME),
        edge(32, way(second, short)),
        edge(33, way(short, long)),
        edge(34, into_mix(long, second, 0, 0.5)),
        edge(35, way(second, last)),
    ]);
    let (_, told) = play(&session(32), graph, &click, vec![], (147, 1000));
    let expected = (NodeId::new(DELAY), 5, None, Phase::Begins);
    assert_eq!(told_of(&told), [expected]);
}

/// Of two loop delays around a node that needs whole control steps, the longer one waits for these. The
/// other one is on a second loop, whose latency leaves it less than a control step.
#[test]
fn the_longest_loop_delay_of_a_loop_holds_a_control_step() {
    let [whole, last, long] = [20, 21, 22];
    let graph = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        plain(MIX, "mix"),
        node(whole, NodeSpec::new("late").with_setting(BY, By::One)),
        plain(last, "mix"),
        node(EFFECT, behind(By::Twenty)),
        node(DELAY, lasting(40)),
        node(long, lasting(100)),
        edge(10, into_mix(SOURCE, MIX, 0, 1.0)),
        edge(11, into_mix(long, MIX, 1, 0.5)),
        edge(12, way(MIX, whole)),
        edge(13, into_mix(whole, last, 0, 1.0)),
        edge(14, way(last, DELAY)),
        edge(15, way(DELAY, long)),
        edge(16, way(DELAY, EFFECT)),
        edge(17, into_mix(EFFECT, last, 1, 0.5)),
        edge(18, way(last, SINK)),
    ];
    let (_, told) = play(&session(32), graph, &click, vec![], (147, 1000));
    let longer = told_of(&told).into_iter();
    let longer: Vec<_> = longer.filter(|own| own.2.is_some()).collect();
    assert_eq!(longer, []);
}

/// Lets sound through, and rests when there is none. Gives five notes at the first sample of all.
struct Hasty;

struct HastyNode {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    notes: Place<NoteOutput>,
}

impl NodeType for Hasty {
    type Settings = ();

    fn name(&self) -> &'static str {
        "hasty"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = || Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", mono())
            .with_audio_output(OUT, "The sound that it gives.", mono())
            .with_note_output(NOTES_OUT, "The notes that it gives."))
    }
}

impl<S: Sample> MakeNode<S> for Hasty {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(HastyNode {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            notes: start.place(NOTES_OUT)?,
        })
    }
}

impl<S: Sample> Node<S> for HastyNode {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let step = controls.session().step().samples() as u64;
        assert_eq!(controls.sample() % step, 0, "it begins with the step");
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        let [output] = output.channel_array_mut().expect("mono");
        let [input] = input.channel_array().expect("mono");
        output.copy_from_slice(input);
        for number in 0..5 {
            if stretch.sample() == 0 {
                let start = NoteAction::Start {
                    id: NoteId(number),
                    pitch: Pitch::new(60.0).expect("in range"),
                    velocity: Amount::ONE,
                };
                stretch.send_note(self.notes, NoteEvent::new(0, start));
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

/// What the loop delay gives comes in the middle of a control step, after stretches in which the node behind
/// it rests.
#[test]
fn notes_without_room_count_once_in_a_short_loop_and_a_node_that_wakes_begins_with_the_step() {
    const END: usize = 1100;
    let session = session(32).with_note_events(3);
    let mut types = registry::<f64>();
    types.insert(Hasty).expect("an unused name");
    let mut graph = Graph::default();
    let hasty = 20;
    let mut changes = echo(NodeSpec::new("level"), lasting(5));
    lead(&mut changes, 11, &way(DELAY, hasty));
    changes.push(node(hasty, NodeSpec::new("hasty")));
    changes.push(edge(30, into_mix(hasty, MIX, 1, 1.0)));
    let applied = Edit::new(changes).apply(&mut graph, &types, &session);
    applied.expect("it makes sense");
    let core = Core::new(session, types);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut device = Device {
        sound: &click,
        first: 0,
        heard: vec![0.0; END],
    };
    audio.compute(END, &mut device);
    let times = (CLICK + 32..END).step_by(5);
    assert!(peaks(&device.heard).into_keys().eq(times));
    let dropped = control.take_conditions().into_iter();
    let dropped = dropped.filter_map(|told| match told {
        Condition::NotesDropped { node, count, .. } => Some((node, count)),
        _ => None,
    });
    assert_eq!(dropped.collect::<Vec<_>>(), [(NodeId::new(hasty), 2)]);
}

#[test]
fn of_a_loop_that_is_too_short_the_application_learns_which_effect_it_is_and_the_shortest_time() {
    // The one with the most latency is in front of the loop. Only the last one is on the shorter way.
    let [in_front, second, third] = [20, 21, 22];
    let graph = |lengths: [usize; 2]| {
        vec![
            mono(SOURCE, source::NAME),
            mono(SINK, sink::NAME),
            plain(MIX, "mix"),
            node(in_front, behind(By::MoreThanAFade)),
            node(EFFECT, behind(By::Twenty)),
            node(second, behind(By::Hundred)),
            node(DELAY, lasting(lengths[0])),
            node(third, lasting(lengths[1])),
            edge(10, way(SOURCE, in_front)),
            edge(11, into_mix(in_front, MIX, 0, 1.0)),
            edge(12, way(MIX, EFFECT)),
            edge(13, way(EFFECT, DELAY)),
            edge(14, way(DELAY, second)),
            edge(15, way(second, third)),
            edge(16, into_mix(third, MIX, 1, 0.5)),
            edge(17, way(second, SINK)),
        ]
    };
    let told = |lengths| {
        let (_, told) = play(&session(32), graph(lengths), &click, vec![], (147, 2000));
        let told = told_of(&told).into_iter();
        told.filter(|own| own.2.is_some()).collect::<Vec<_>>()
    };
    // Each loop delay has to hold everything for one sample.
    let shortest = 20 + 100 + 2;
    let longer = Some((Some(NodeId::new(second)), shortest));
    let expected = (NodeId::new(third), 52, longer, Phase::Begins);
    assert_eq!(told([40, 30]), [expected]);
    // The application can offer that time, however it is shared out.
    for lengths in [[40, 82], [92, 30], [1, 121]] {
        assert_eq!(told(lengths), [], "{lengths:?}");
    }
}

#[test]
fn a_loop_delay_on_no_loop_keeps_its_length_in_every_profile() {
    for profile in [Profile::render(), Profile::draft()] {
        for length in [1, 5, 40] {
            let graph = vec![
                mono(SOURCE, source::NAME),
                mono(SINK, sink::NAME),
                node(DELAY, lasting(length)),
                edge(10, way(SOURCE, DELAY)),
                edge(11, way(DELAY, SINK)),
            ];
            let session = session(32).with_profile(profile.clone());
            let (heard, told) = play(&session, graph, &click, vec![], (147, 2000));
            assert_peaks(&heard, &repeats([CLICK + length], 32), "a plain delay");
            assert_eq!(told, []);
        }
    }
}

#[test]
fn a_loop_without_a_long_enough_loop_delay_is_refused() {
    let session = session(32);
    // The late node gives CV as well, so it needs whole control steps.
    let late = || NodeSpec::new("late").with_setting(BY, By::Twenty);
    for length in [32, 1000] {
        graph(&session, echo(late(), lasting(length)));
    }
    let refusals = refused(&session, echo(late(), lasting(31)));
    let [
        ref refusal @ Refusal::LoopTooShort {
            id,
            ref loop_delays,
            step: 32,
            ..
        },
    ] = refusals[..]
    else {
        panic!("{refusals:?}");
    };
    assert_eq!(
        (id, &loop_delays[..]),
        (NodeId::new(EFFECT), &[NodeId::new(DELAY)][..])
    );
    assert_eq!(
        refusal.to_string(),
        format!(
            "node {id} needs whole control steps, so its loop needs a loop delay of at least 32 \
             samples, and its loop delays are all shorter: node {}",
            NodeId::new(DELAY)
        )
    );

    let mut without = echo(NodeSpec::new("level"), lasting(100));
    without.push(edge(20, into_mix(EFFECT, MIX, 2, 0.5)));
    let refusals = refused(&session, without);
    let [Refusal::LoopWithoutDelay(nodes)] = &refusals[..] else {
        panic!("{refusals:?}");
    };
    let mut nodes = nodes.clone();
    nodes.sort_unstable();
    assert_eq!(nodes, [MIX, EFFECT].map(NodeId::new));

    // CV has no value for less than a control step.
    let refusals = refused(&session, vec![node(DELAY, cv_lasting(31))]);
    let [ref refusal @ Refusal::Node { .. }] = refusals[..] else {
        panic!("{refusals:?}");
    };
    let text = errors::chain(refusal);
    assert!(text.contains("one value for each control step"), "{text}");
}

#[test]
fn what_loop_delays_hold_counts_as_memory() {
    let memory = |bytes| session(32).with_delay_memory(bytes);
    let long = || echo(NodeSpec::new("level"), lasting(100_000));
    let refusals = refused(&memory(500_000), long());
    let [
        Refusal::DelayMemory {
            bytes: Some(bytes), ..
        },
    ] = refusals[..]
    else {
        panic!("{refusals:?}");
    };
    graph(&memory(bytes), long());
    let one_less = refused(&memory(bytes - 1), long());
    assert!(matches!(one_less[..], [Refusal::DelayMemory { .. }]));
}

/// There is as much memory for CV as the session says, to the byte: for each control step its number, and a number, a
/// value and a share for each edit that can overlap and for one more.
#[test]
fn each_edit_of_a_loop_delay_for_cv_that_can_overlap_takes_memory() {
    let needed = |edits| {
        let session = session(32).with_delay_memory(0).with_cv_loop_edits(edits);
        let refusals = refused(&session, cv_loop(100_000));
        let [Refusal::DelayMemory { bytes, .. }] = refusals[..] else {
            panic!("{refusals:?}");
        };
        bytes
    };
    // What there is room for is a power of two, and the present control step.
    let steps = 131_072 / 32 + 1;
    let other = needed(1).expect("not too much to count") - steps * (8 + 2 * 24);
    for edits in [2, 16, 1000] {
        assert_eq!(needed(edits), Some(other + steps * (8 + (edits + 1) * 24)));
    }
    assert_eq!(needed(0), needed(1));
    for too_many in [usize::MAX, usize::MAX / 24] {
        assert_eq!(needed(too_many), None);
    }
}

/// What an edit replaces stays until everything in it has come out, so edits that follow each other add up.
#[test]
fn edits_on_their_way_take_a_few_times_the_memory_that_is_allowed() {
    let length = 100_000;
    let long = || echo(NodeSpec::new("level"), lasting(length));
    let refusals = refused(&session(32).with_delay_memory(0), long());
    let [
        Refusal::DelayMemory {
            bytes: Some(allowed),
            ..
        },
    ] = refusals[..]
    else {
        panic!("{refusals:?}");
    };
    let session = session(32).with_delay_memory(allowed);
    let core = Core::<f64>::new(session.clone(), registry());
    let (mut control, mut audio) = core.start(&graph(&session, long())).expect("a right graph");
    let mut device = Device {
        sound: &|_| 1.0,
        first: 0,
        heard: vec![0.0; 500_000],
    };
    let mut play = |frames| {
        audio.compute(frames, &mut device);
        device.first += frames;
    };
    let mut refused = None;
    let mut count = 0;
    let used = allocation_counter::measure(|| {
        for length in (0..50).map(|number| [1000, length][number % 2]) {
            let ready = control.preparer().expect("nothing is withdrawn");
            let edit = ready.prepare(Edit::new([lasts(DELAY, length)]));
            let time = Flicks::from_sample(0, rate());
            match control.send_edit(edit.expect("it makes sense"), time) {
                Ok(_) => count += 1,
                Err(error) => {
                    refused = Some(error);
                    break;
                }
            }
            play(2400);
        }
    });
    let refused = refused.expect("too much is on its way");
    let reason = &refused.reason;
    assert!(
        matches!(reason, EditErrorReason::DelayMemory { .. }),
        "{reason}"
    );
    assert!(count > 6, "{count} edits were sent");
    let used = usize::try_from(used.bytes_current).expect("it takes some");
    assert!(used < 6 * allowed, "{used} of {allowed} bytes");
    // Once nothing can come out of any of it, there is room again.
    play(2 * length + 2 * FADE);
    let sent = control.send_edit(*refused.edit, Flicks::from_sample(0, rate()));
    sent.expect("there is room");
}

/// As much as is really taken, whatever the loop delay carries.
#[test]
fn the_memory_of_loop_delays_is_counted_closely() {
    let stereo = |length| {
        let mut graph = echo(NodeSpec::new("level"), lasting(length));
        for change in &mut graph {
            if let Change::AddNode { node, .. } = change {
                if [source::NAME, sink::NAME].contains(&node.type_name.as_str()) {
                    *node = NodeSpec::new(&*node.type_name);
                }
            }
        }
        graph
    };
    let sound = |length| echo(NodeSpec::new("level"), lasting(length));
    let cv = |length: usize| cv_loop(u32::try_from(length).expect("a short time"));
    let lengths = [100_000, 100];
    let kinds = [
        ("mono", lengths.map(sound)),
        ("stereo", lengths.map(stereo)),
        ("CV", lengths.map(cv)),
    ];
    let needed = |session: &Session, changes: Vec<Change>| {
        let refusals = refused(&session.clone().with_delay_memory(0), changes);
        match refusals[..] {
            [
                Refusal::DelayMemory {
                    bytes: Some(bytes), ..
                },
            ] => bytes,
            _ => panic!("{refusals:?}"),
        }
    };
    let taken = |session: &Session, changes: Vec<Change>| {
        let graph = graph(session, changes);
        let mut sides = None;
        let core = Core::<f64>::new(session.clone(), registry());
        let used = allocation_counter::measure(|| sides = core.start(&graph).ok());
        assert!(sides.is_some());
        usize::try_from(used.bytes_current).expect("it takes some")
    };
    for (name, [long, short]) in kinds {
        for edits in [16, 3] {
            let session = session(32).with_cv_loop_edits(edits);
            let counted = needed(&session, long.clone()) - needed(&session, short.clone());
            let taken = taken(&session, long.clone()) - taken(&session, short.clone());
            assert!(
                counted.abs_diff(taken) < 2000,
                "{name}, {edits} edits: {counted}, not {taken}"
            );
        }
    }
}

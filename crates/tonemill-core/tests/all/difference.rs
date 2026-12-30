//! The edit that leads from one graph to another.

use std::collections::BTreeMap;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::control::{ControlSide, Core, SentEdit, When};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit, EditNumber, Refusal};
use tonemill_core::graph::{
    CvAction, Edge, EdgeId, End, Graph, Group, GroupId, Id, NodeId, NodeSpec, Target,
};
use tonemill_core::node::{
    AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session,
    Start, Stretch,
};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Value, Values};
use tonemill_core::unit::{Hertz, Ratio, Semitones, Unit};
use tonemill_core::{Amount, Audio, Flicks, Layout, NoteAction, NoteId, Pitch, Sample, SampleRate};

use crate::simple::{CARRIES, CV_OUT, Carried, IN, LEVEL, OUT, PITCH, registry};

fn session() -> Session {
    Session::new(SampleRate::new(48_000).expect("a valid rate"))
}

fn apply(edit: &Edit, graph: &Graph) -> Graph {
    let mut graph = graph.clone();
    let applied = edit.apply(&mut graph, &registry::<f32>(), &session());
    applied.unwrap_or_else(|refusals| panic!("{refusals}\n{edit:#?}"));
    graph
}

/// What a [drawn](Drawn::nodes) node is.
#[derive(Debug, Clone, Copy)]
struct DrawnNode {
    is_there: bool,
    /// Which group before it holds it.
    holder: Index,
    /// Its type.
    kind: Index,
    is_mono: bool,
    value: Option<u8>,
    /// What it carries.
    carried: Index,
    text: u8,
}

/// Numbers from which a graph follows. The same place in two of them is the same id.
#[derive(Debug, Clone)]
struct Drawn {
    /// Now and then a number is one of another kind.
    turned: u64,
    /// From outside to inside.
    order: Vec<usize>,
    /// Whether each is there, which one before it holds it, and its text.
    groups: Vec<(bool, Index, u8)>,
    nodes: Vec<DrawnNode>,
    /// Which end of what a group holds has a name.
    names: Vec<Vec<(Index, u8)>>,
    /// Whether each is there, what holds it, from where to where it leads, its gain and its text.
    edges: Vec<(bool, Index, [Index; 2], u8, u8)>,
}

const GROUPS: usize = 4;
const NODES: usize = 9;

fn drawn() -> impl Strategy<Value = Drawn> {
    let there = || prop::bool::weighted(0.8);
    // Mostly equal in two graphs.
    let text = || prop_oneof![4 => Just(0u8), 1 => 1..3u8];
    let group = (there(), any::<Index>(), text());
    let value = proptest::option::weighted(0.7, 0..3u8);
    let node = (
        there(),
        any::<Index>(),
        any::<Index>(),
        any::<bool>(),
        value,
        any::<Index>(),
        text(),
    )
        .prop_map(
            |(is_there, holder, kind, is_mono, value, carried, text)| DrawnNode {
                is_there,
                holder,
                kind,
                is_mono,
                value,
                carried,
                text,
            },
        );
    let edge = (there(), any::<Index>(), any::<[Index; 2]>(), 0..3u8, text());
    (
        prop_oneof![9 => Just(0u64), 1 => 1..3u64],
        Just((0..GROUPS).collect::<Vec<_>>()).prop_shuffle(),
        vec(group, GROUPS),
        vec(node, NODES),
        vec(vec((any::<Index>(), 0..3u8), 0..6), GROUPS),
        vec(edge, 14),
    )
        .prop_map(|(turned, order, groups, nodes, names, edges)| Drawn {
            turned,
            order,
            groups,
            nodes,
            names,
            edges,
        })
}

/// Two graphs that have much in common.
fn two() -> impl Strategy<Value = [Drawn; 2]> {
    let kept = any::<u8>();
    (drawn(), drawn(), vec(kept, 40)).prop_map(|(first, mut second, kept)| {
        // In a quarter of all cases nothing is kept on purpose, in the others most is.
        let mut kept = kept.into_iter();
        let most = kept.next().expect("there are enough") % 4;
        let mut is_kept =
            || most > 0 && kept.next().is_some_and(|number| number % 8 < most * 2 + 1);
        if is_kept() {
            second.order.clone_from(&first.order);
        }
        for (own, other) in second.groups.iter_mut().zip(&first.groups) {
            if is_kept() {
                *own = *other;
            }
        }
        for (own, other) in second.nodes.iter_mut().zip(&first.nodes) {
            if is_kept() {
                *own = *other;
            }
        }
        for (own, other) in second.names.iter_mut().zip(&first.names) {
            if is_kept() {
                own.clone_from(other);
            }
        }
        for (own, other) in second.edges.iter_mut().zip(&first.edges) {
            if is_kept() {
                *own = *other;
            }
        }
        [first, second]
    })
}

const KINDS: [&str; 10] = [
    source::NAME,
    sink::NAME,
    "level",
    "mix",
    "tone",
    "harmony",
    "wave",
    "follower",
    "cv mix",
    loop_delay::NAME,
];

impl Drawn {
    /// The number of something, by its kind and its place among these.
    fn number(&self, kind: u64, place: usize) -> u64 {
        (kind + self.turned) % 3 * 100 + place as u64 + 1
    }

    /// A graph that a core takes, with its layouts.
    fn graph(&self) -> Graph {
        let (types, session) = (registry::<f32>(), session());
        let there = self.order.iter().copied();
        let there = there.filter(|&place| self.groups[place].0);
        let there: Vec<_> = there.collect();
        let id_of = |place: usize| GroupId::new(self.number(0, place));
        let mut held: BTreeMap<Option<GroupId>, Graph> = BTreeMap::new();
        let mut ends: BTreeMap<Option<GroupId>, Vec<(Kind, End)>> = BTreeMap::new();
        let holder = |among: &[usize], by: &Index| {
            let place = by.index(among.len() + 1);
            place.checked_sub(1).map(|place| id_of(among[place]))
        };
        for (drawn, place) in self.nodes.iter().zip(0..) {
            if !drawn.is_there {
                continue;
            }
            let id = NodeId::new(self.number(1, place));
            let mut node = NodeSpec::new(*drawn.kind.get(&KINDS));
            let settings = types.settings(&node.type_name).expect("it is known");
            if drawn.is_mono && settings.get("layout").is_some() {
                node = node.with_setting(source::LAYOUT, Layout::mono());
            }
            if settings.get("carries").is_some() {
                node = node.with_setting(CARRIES, *drawn.carried.get(Carried::ALL));
            }
            let description = types.describe(&node.type_name, &node.settings, &session);
            let description = description.expect("the settings are right");
            if let Some(value) = drawn.value {
                if description.parameters().get("level").is_some() {
                    node = node.with_value(LEVEL, Ratio(f64::from(value) / 4.0));
                }
            }
            node.text = text_of(drawn.text);
            let holder = holder(&there, &drawn.holder);
            ends.entry(holder)
                .or_default()
                .extend(ends_of(id, &description));
            held.entry(holder).or_default().nodes.insert(id, node);
        }
        // From inside to outside, so that what it gives names to is there.
        let mut all = ends.values().flatten().cloned().collect::<Vec<_>>();
        for (place, &group) in there.iter().enumerate().rev() {
            let (_, by, text) = &self.groups[group];
            let id = id_of(group);
            let graph = held.remove(&Some(id)).unwrap_or_default();
            let mut own = Group {
                graph,
                text: text_of(*text),
                ..Group::default()
            };
            let inside = ends.remove(&Some(id)).unwrap_or_default();
            let mut names = Vec::new();
            for (which, name) in &self.names[group] {
                if inside.is_empty() {
                    break;
                }
                let (kind, end) = which.get(&inside).clone();
                let name = format!("name {name}");
                let into = match kind {
                    Kind::Output => &mut own.outputs,
                    Kind::Input => &mut own.inputs,
                    Kind::Parameter => &mut own.parameters,
                };
                if into.insert(name.clone(), end).is_none() {
                    names.push((kind, End::new(id, name)));
                }
            }
            all.extend(names.clone());
            let holder = holder(&there[..place], by);
            ends.entry(holder).or_default().extend(names);
            held.entry(holder).or_default().groups.insert(id, own);
        }
        let mut graph = held.remove(&None).unwrap_or_default();
        self.add_edges(&mut graph, &there, &all);
        apply(&Edit::default(), &graph)
    }

    /// Adds those that the core takes.
    fn add_edges(&self, graph: &mut Graph, groups: &[usize], ends: &[(Kind, End)]) {
        let (types, session) = (registry::<f32>(), session());
        let of = |kind: Kind| ends.iter().filter(move |end| end.0 == kind);
        let from: Vec<_> = of(Kind::Output).map(|(_, end)| end.clone()).collect();
        let to = ends.iter().filter(|end| end.0 != Kind::Output);
        let to: Vec<_> = to.cloned().collect();
        if from.is_empty() || to.is_empty() {
            return;
        }
        for ((is_there, by, ways, gain, text), place) in self.edges.iter().zip(0..) {
            if !is_there {
                continue;
            }
            let id = EdgeId::new(self.number(2, place));
            let (kind, end) = ways[1].get(&to).clone();
            let to = match kind {
                Kind::Parameter => Target::Parameter {
                    end,
                    place: 0,
                    action: CvAction::Moves,
                },
                _ => Target::Input { end, number: 0 },
            };
            let mut edge = Edge::new(ways[0].get(&from).clone(), to);
            edge.gain = Value::Number {
                number: f64::from(*gain) / 2.0,
                unit: Unit::Ratio,
            };
            edge.text = text_of(*text);
            let place = by.index(groups.len() + 1);
            let group = place.checked_sub(1);
            let group = group.map(|place| GroupId::new(self.number(0, groups[place])));
            let edit = Edit::new([Change::AddEdge { id, edge, group }]);
            // What does not fit is left out.
            let _ = edit.apply(graph, &types, &session);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Input,
    Output,
    Parameter,
}

fn ends_of(id: NodeId, description: &NodeDescription) -> Vec<(Kind, End)> {
    let inputs = description.inputs().map(|end| (Kind::Input, &*end.name));
    let outputs = description.outputs().map(|end| (Kind::Output, &*end.name));
    let parameters = description.parameters().iter();
    let parameters = parameters.map(|one| (Kind::Parameter, one.name()));
    let all = inputs.chain(outputs).chain(parameters);
    all.map(|(kind, name)| (kind, End::new(id, name))).collect()
}

fn text_of(number: u8) -> String {
    ["", "a word", "another one"][usize::from(number)].to_owned()
}

/// A change without which an edit leads to the same graph.
fn needless_change(edit: &Edit, from: &Graph, to: &Graph) -> Option<Change> {
    (0..edit.changes.len()).find_map(|place| {
        let mut less = edit.clone();
        let change = less.changes.remove(place);
        let mut graph = from.clone();
        let applied = less.apply(&mut graph, &registry::<f32>(), &session());
        // A name can go by itself with what it leads to, but then so do the edges through it. And
        // only the node types tell to which nodes sound comes, which find their layouts themselves.
        let is_careful = matches!(
            change,
            Change::ChangeNames { .. } | Change::ChangeLayouts { .. }
        );
        let is_same = !is_careful && applied.is_ok() && graph == *to;
        is_same.then_some(change)
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: if std::env::var_os("PROPTEST_CASES").is_some() {
            ProptestConfig::default().cases
        } else {
            200
        },
        ..ProptestConfig::default()
    })]

    #[test]
    fn an_edit_leads_from_any_graph_to_any_other_and_back(two in two()) {
        let [first, second] = two.map(|drawn| drawn.graph());
        for (from, to) in [(&first, &second), (&second, &first), (&first, &first)] {
            let edit = from.edit_to(to);
            let edited = apply(&edit, from);
            prop_assert_eq!(&edited, to, "{:#?}", edit);
            prop_assert_eq!(needless_change(&edit, from, to), None, "{:#?}", edit);
            let (before, after) = (from.all_nodes(), to.all_nodes());
            for change in &edit.changes {
                let (Change::AddNode { id, .. }
                | Change::RemoveNode { id }
                | Change::ReplaceNode { id, .. }
                | Change::ChangeSettings { id, .. }) = change
                else {
                    continue;
                };
                let what = [&before, &after].map(|nodes| {
                    let node = nodes.get(id);
                    node.map(|node| (&node.type_name, &node.settings))
                });
                prop_assert_ne!(&what[0], &what[1], "{:?}", change);
            }
        }
    }
}

/// Two nodes in a group, one outside of it, and edges through the names of the group.
fn grouped() -> Graph {
    let [first, second, last] = [1, 2, 3].map(NodeId::new);
    let id = GroupId::new(10);
    let mut inside = Graph::default();
    let level = NodeSpec::new("level").with_value(LEVEL, Ratio(0.5));
    inside.nodes.insert(first, level.clone());
    inside.nodes.insert(second, level);
    let way = Edge::new((first, OUT), (second, IN));
    inside.edges.insert(EdgeId::new(20), way);
    let group = Group {
        graph: inside,
        inputs: [("in".to_owned(), End::new(first, "in"))].into(),
        outputs: [("out".to_owned(), End::new(second, "out"))].into(),
        ..Group::default()
    };
    let mut graph = Graph::default();
    graph.groups.insert(id, group);
    graph.nodes.insert(last, NodeSpec::new(sink::NAME));
    let way = Edge::new(End::new(id, "out"), (last, IN));
    graph.edges.insert(EdgeId::new(21), way);
    apply(&Edit::default(), &graph)
}

fn group_of(graph: &mut Graph) -> &mut Group {
    graph
        .groups
        .get_mut(&GroupId::new(10))
        .expect("it is there")
}

/// The first node in the group.
fn first_of(graph: &mut Graph) -> &mut NodeSpec {
    let nodes = &mut group_of(graph).graph.nodes;
    nodes.get_mut(&NodeId::new(1)).expect("it is there")
}

/// The edge out of the group.
fn way_of(graph: &mut Graph) -> &mut Edge {
    let edge = graph.edges.get_mut(&EdgeId::new(21));
    edge.expect("it is there")
}

type Editing = fn(&mut Graph);

#[test]
fn what_changes_in_one_place_takes_one_change() {
    let before = grouped();
    let (first, way, group) = (NodeId::new(1), EdgeId::new(21), GroupId::new(10));
    let named = || {
        let mut graph = before.clone();
        let own = group_of(&mut graph);
        let level = End::new(first, "level");
        own.parameters.insert("loud".into(), level);
        own.clone()
    };
    let text = |id: Id, text: &str| Change::ChangeText {
        id,
        text: text.to_owned(),
    };
    let changes: [(Editing, Change); 8] = [
        (
            |graph| {
                first_of(graph).values.insert(LEVEL, Ratio(0.25));
            },
            Change::value(first, LEVEL, Some(Ratio(0.25))),
        ),
        (
            |graph| {
                first_of(graph).values.remove(LEVEL);
            },
            Change::value(first, LEVEL, None),
        ),
        (
            |graph| first_of(graph).text = "louder".into(),
            text(Id::Node(first), "louder"),
        ),
        (
            |graph| way_of(graph).gain = Ratio(0.5).into(),
            Change::ChangeGain {
                id: way,
                gain: Ratio(0.5).into(),
            },
        ),
        (
            |graph| way_of(graph).text = "to the speakers".into(),
            text(Id::Edge(way), "to the speakers"),
        ),
        (
            |graph| group_of(graph).text = "loud".into(),
            text(Id::Group(group), "loud"),
        ),
        (
            |graph| {
                let level = End::new(NodeId::new(1), "level");
                group_of(graph).parameters.insert("loud".into(), level);
            },
            Change::ChangeNames {
                id: group,
                inputs: named().inputs,
                outputs: named().outputs,
                parameters: named().parameters,
            },
        ),
        (
            |graph| {
                let edge = group_of(graph).graph.edges.pop_first();
                graph.edges.extend(edge);
            },
            Change::Move {
                id: Id::Edge(EdgeId::new(20)),
                group: None,
            },
        ),
    ];
    for (edit, expected) in changes {
        let mut after = before.clone();
        edit(&mut after);
        let there = before.edit_to(&after);
        assert_eq!(there.changes, [expected]);
        assert_eq!(apply(&there, &before), after);
        let back = after.edit_to(&before);
        assert_eq!(back.changes.len(), 1, "{back:?}");
        assert_eq!(apply(&back, &after), before);
    }
}

/// An edit for graphs that no core takes: one number stands for several things. The core says so.
#[test]
fn graphs_that_make_no_sense_lead_to_an_edit_that_is_refused() {
    let sound = grouped();
    let mut twice = sound.clone();
    let way = way_of(&mut twice).clone();
    twice.edges.insert(EdgeId::new(3), way);
    twice.groups.insert(GroupId::new(3), Group::default());
    let edit = sound.edit_to(&twice);
    let refused = edit.apply(&mut sound.clone(), &registry::<f32>(), &session());
    let refused = refused.expect_err("the node has this number");
    let in_use = [Id::Group(GroupId::new(3)), Id::Edge(EdgeId::new(3))];
    assert_eq!(refused.reasons(), in_use.map(Refusal::IdInUse));
    // The way back begins at a graph that is already wrong.
    let _ = twice.edit_to(&sound);
}

#[test]
fn a_group_can_come_into_another_one_and_not_into_itself() {
    let before = grouped();
    let (inner, outer) = (GroupId::new(10), GroupId::new(11));
    let mut after = before.clone();
    let around = Group {
        graph: Graph {
            groups: std::mem::take(&mut after.groups),
            ..Graph::default()
        },
        outputs: [("out".to_owned(), End::new(inner, "out"))].into(),
        ..Group::default()
    };
    after.groups.insert(outer, around);
    let edit = before.edit_to(&after);
    assert_eq!(edit.changes.len(), 2, "{edit:?}");
    assert_eq!(apply(&edit, &before), after);
    assert_eq!(apply(&after.edit_to(&before), &after), before);

    let missing = GroupId::new(12);
    for (id, group, text) in [
        (
            inner,
            inner,
            format!("group {inner} cannot come into itself, where group {inner} is"),
        ),
        (
            outer,
            inner,
            format!("group {outer} cannot come into itself, where group {inner} is"),
        ),
        (missing, inner, format!("there is no group {missing}")),
        (inner, missing, format!("there is no group {missing}")),
    ] {
        let id = Id::Group(id);
        let into = Change::Move {
            id,
            group: Some(group),
        };
        // What comes after it finds the group where it was.
        let out = Change::Move {
            id: Id::Group(inner),
            group: None,
        };
        let mut graph = after.clone();
        let refused = Edit::new([into, out]).apply(&mut graph, &registry::<f32>(), &session());
        let refused = refused.expect_err("there is no such place");
        assert_eq!(refused.to_string(), text);
        assert_eq!(graph, after);
    }
}

/// What the speakers get.
#[derive(Default)]
struct Speakers(Vec<f32>);

impl AudioIo<f32> for Speakers {
    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        self.0
            .extend(sound.channels().next().expect("there is one"));
    }
}

/// Plays a graph and does something after 480 samples.
fn play(graph: &Graph, act: impl FnOnce(&mut ControlSide<f32>)) -> Vec<f32> {
    let core = Core::new(session(), registry());
    let (mut control, mut audio) = core.start(graph).expect("it makes sense");
    for (id, node) in graph.all_nodes() {
        if node.type_name == "tone" {
            let (pitch, velocity) = (Pitch::new(60.0).expect("in range"), Amount::clamped(1.0));
            let id_of_note = NoteId(0);
            let start = NoteAction::Start {
                id: id_of_note,
                pitch,
                velocity,
            };
            control.send_note(id, When::Now, start).expect("room");
        }
    }
    let mut speakers = Speakers::default();
    audio.compute(480, &mut speakers);
    act(&mut control);
    audio.compute(1440, &mut speakers);
    assert!(speakers.0[960..].iter().any(|sample| *sample != 0.0));
    speakers.0
}

/// The graph above with an instrument.
fn sounding() -> Graph {
    let mut graph = grouped();
    graph.nodes.insert(NodeId::new(4), NodeSpec::new("tone"));
    let way = Edge::new((NodeId::new(4), OUT), (GroupId::new(10), IN));
    graph.edges.insert(EdgeId::new(22), way);
    apply(&Edit::default(), &graph)
}

fn time_of(sample: u64) -> Flicks {
    Flicks::from_sample(sample, session().rate())
}

fn send(control: &mut ControlSide<f32>, when: impl Into<When>, edit: Edit) -> SentEdit {
    let prepared = control.preparer().expect("nothing is withdrawn");
    let prepared = prepared.prepare(edit).expect("it fits");
    control.send_edit(prepared, when).expect("there is room")
}

#[test]
fn an_edit_moves_a_value_and_a_gain_as_if_they_were_sent() {
    let before = sounding();
    let mut after = before.clone();
    let (first, edge) = (NodeId::new(1), EdgeId::new(22));
    let node = group_of(&mut after).graph.nodes.get_mut(&first);
    node.expect("it is there").values.insert(LEVEL, Ratio(0.25));
    let own = after.edges.get_mut(&edge).expect("it is there");
    own.gain = Ratio(-0.5).into();
    let time = time_of(700);
    let edited = play(&before, |control| {
        let sent = send(control, time, before.edit_to(&after));
        assert_eq!(sent.renewed, []);
    });
    let sent = play(&before, |control| {
        control
            .send_value(first, LEVEL, time, Ratio(0.25))
            .expect("room");
        control.send_gain(edge, time, Ratio(-0.5)).expect("room");
    });
    assert_eq!(edited, sent);
    assert_ne!(edited, play(&before, |_| {}));
}

/// What is sent for the first instrument's level or for the gain behind it.
#[derive(Debug, Clone, Copy)]
enum Sending {
    /// An edit that moves it.
    Edit(f64),
    Value(f64),
    /// A curve that gets there in a millisecond.
    Curve(f64),
}

/// Sends these one after the other, each for its sample or for now. Gives the number of the last edit.
fn send_in_order(
    control: &mut ControlSide<f32>,
    is_gain: bool,
    sent: &[(Option<u64>, Sending)],
) -> Option<EditNumber> {
    let (first, edge) = (NodeId::new(1), EdgeId::new(22));
    let mut last = None;
    for &(sample, sending) in sent {
        let when = sample.map_or(When::Now, |sample| time_of(sample).into());
        let accepted = match (sending, is_gain) {
            (Sending::Edit(level), false) => {
                let change = Change::value(first, LEVEL, Some(Ratio(level)));
                last = Some(send(control, when, Edit::new([change])).number);
                Ok(())
            }
            (Sending::Edit(level), true) => {
                let gain = Ratio(level).into();
                let change = Change::ChangeGain { id: edge, gain };
                last = Some(send(control, when, Edit::new([change])).number);
                Ok(())
            }
            (Sending::Value(level), false) => control.send_value(first, LEVEL, when, Ratio(level)),
            (Sending::Value(level), true) => control.send_gain(edge, when, Ratio(level)),
            (Sending::Curve(level), _) => {
                let start = time_of(sample.unwrap_or(480));
                let end = start + time_of(48);
                let curve = Curve::new(start, [Point::new(end, Ratio(level), Shape::Linear)]);
                let curve = curve.expect("it goes ahead");
                if is_gain {
                    control.send_gain_curve(edge, &curve)
                } else {
                    control.send_curve(first, LEVEL, &curve)
                }
            }
        };
        accepted.expect("there is room");
    }
    last
}

/// The sound if that happens after 480 samples.
fn sent_in_order(is_gain: bool, sent: &[(Option<u64>, Sending)]) -> Vec<f32> {
    play(&sounding(), |control| {
        send_in_order(control, is_gain, sent);
    })
}

#[test]
fn what_is_sent_after_an_edit_or_for_a_later_time_counts() {
    // An edit for a time before 544 is late.
    let now = None;
    for (edit, message, is_edit_first, edit_counts) in [
        (now, now, true, false),
        (now, now, false, true),
        (Some(490), Some(500), true, false),
        (Some(490), Some(500), false, true),
        (Some(490), Some(700), false, false),
        (now, Some(100), true, false),
        (Some(700), Some(700), true, false),
        (Some(700), Some(700), false, true),
        (Some(700), Some(710), false, false),
        (Some(710), Some(700), true, true),
        (Some(710), now, true, true),
    ] {
        for is_gain in [false, true] {
            for sending in [Sending::Value(0.75), Sending::Curve(0.75)] {
                let mut sent = [(edit, Sending::Edit(0.25)), (message, sending)];
                if !is_edit_first {
                    sent.reverse();
                }
                let sound = sent_in_order(is_gain, &sent);
                let last = if edit_counts { 0.25 } else { 0.75 };
                let expected = sent_in_order(is_gain, &[(now, Sending::Value(last))]);
                assert_eq!(sound[1300..], expected[1300..], "{is_gain}, {sent:?}");
            }
        }
    }
}

/// What comes too late applies in the order of sending, whatever times it was sent for.
#[test]
fn of_what_comes_too_late_the_last_one_counts() {
    let last = |level| [(None, Sending::Value(level))];
    for is_gain in [false, true] {
        for sending in [Sending::Value, Sending::Curve] {
            for time in [470, 460, 400] {
                let edit = (Some(470), Sending::Edit(0.25));
                let (first, second) = ((Some(470), sending(0.125)), (Some(time), sending(0.75)));
                for sent in [&[first, edit, second][..], &[first, second]] {
                    let sound = sent_in_order(is_gain, sent);
                    let expected = sent_in_order(is_gain, &last(0.75));
                    assert_eq!(sound[1300..], expected[1300..], "{is_gain}, {sent:?}");
                }
            }
        }
    }
}

#[test]
fn what_was_sent_goes_on_as_if_an_edit_that_is_withdrawn_was_never_there() {
    for is_gain in [false, true] {
        for sending in [Sending::Value(0.75), Sending::Curve(0.75)] {
            for (sample, is_edit_first) in [(700, true), (700, false), (900, true)] {
                let message = (Some(sample), sending);
                let mut sent = [(Some(700), Sending::Edit(0.25)), message];
                if !is_edit_first {
                    sent.reverse();
                }
                let withdrawn = play(&sounding(), |control| {
                    let edit = send_in_order(control, is_gain, &sent);
                    let edit = edit.expect("there is one");
                    control.withdraw_edits(edit).expect("there is room");
                });
                assert_eq!(withdrawn, sent_in_order(is_gain, &[message]));
            }
        }
    }
}

#[test]
fn nobody_hears_that_something_comes_into_a_group_or_gets_a_name() {
    let before = sounding();
    let mut after = before.clone();
    after.groups.clear();
    let mut inside = before.groups[&GroupId::new(10)].clone();
    after.nodes.append(&mut inside.graph.nodes);
    after.edges.append(&mut inside.graph.edges);
    let [into, out] = [22, 21].map(EdgeId::new);
    let edges = &mut after.edges;
    edges.get_mut(&into).expect("it is there").to = (NodeId::new(1), IN).into();
    edges.get_mut(&out).expect("it is there").from = (NodeId::new(2), OUT).into();
    after
        .nodes
        .get_mut(&NodeId::new(1))
        .expect("it is there")
        .text = "quiet".into();
    // The edges name something else, so they fade from the same sound to the same sound.
    for (from, to) in [(&before, &after), (&after, &before)] {
        let edited = play(from, |control| {
            let sent = send(control, time_of(700), from.edit_to(to));
            assert_eq!(sent.renewed, []);
        });
        let still = play(from, |_| {});
        let mut both = edited.iter().zip(&still);
        assert!(both.all(|(a, b)| (a - b).abs() <= b.abs() * 1e-6));
    }
}

#[test]
fn what_rang_in_a_node_does_not_come_back_with_it() {
    let [tone, echo, last] = [1, 2, 3].map(NodeId::new);
    let mut before = Graph::default();
    before.nodes.insert(tone, NodeSpec::new("tone"));
    let node = NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, 1000);
    before.nodes.insert(echo, node);
    before.nodes.insert(last, NodeSpec::new(sink::NAME));
    let into = Edge::new((tone, OUT), (echo, loop_delay::IN));
    let out = Edge::new((echo, OUT), (last, IN));
    before.edges = [(EdgeId::new(10), into), (EdgeId::new(11), out)].into();
    let before = apply(&Edit::default(), &before);
    let removal = Edit::new([Change::RemoveNode { id: echo }]);
    let after = apply(&removal, &before);

    // The instrument has just stopped, and all that is to be heard is still in the echo.
    let stop = |control: &mut ControlSide<f32>| {
        let end = control.send_note(tone, When::Now, NoteAction::AllEnd);
        end.expect("there is room");
    };
    let untouched = play(&before, stop);
    assert!(untouched[1300..].iter().any(|sample| *sample != 0.0));
    // Also if both edits are for the same time.
    for back in [700, 710, 1400] {
        let sound = play(&before, |control| {
            stop(control);
            send(control, time_of(700), before.edit_to(&after));
            send(control, time_of(back), after.edit_to(&before));
        });
        assert!(sound[1300..].iter().all(|sample| *sample == 0.0));
    }
    // An edit that waits can be taken back instead.
    let sound = play(&before, |control| {
        stop(control);
        let waiting = send(control, time_of(700), before.edit_to(&after));
        control
            .withdraw_edits(waiting.number)
            .expect("there is room");
    });
    assert_eq!(sound, untouched);
}

#[test]
fn a_node_that_no_sound_reaches_gets_the_layouts_of_the_other_graph() {
    let mut before = grouped();
    let first = NodeId::new(1);
    before.nodes.insert(NodeId::new(4), NodeSpec::new("tone"));
    let mut plugged = before.clone();
    let way = Edge::new((NodeId::new(4), OUT), (first, IN));
    plugged.edges.insert(EdgeId::new(22), way);
    let [before, plugged] = [before, plugged].map(|graph| apply(&Edit::default(), &graph));
    let core = Core::<f32>::new(session(), registry());
    let (mut control, _audio) = core.start(&plugged).expect("it makes sense");
    let present = control.preparer().expect("nothing is withdrawn");
    let renewed = |graph: &Graph| {
        let prepared = present.prepare(plugged.edit_to(graph));
        prepared.expect("it fits").renewed().to_vec()
    };
    assert_eq!(renewed(&before), [1, 2].map(NodeId::new));

    // The application has made this one itself.
    let mut unchecked = before.clone();
    for node in group_of(&mut unchecked).graph.nodes.values_mut() {
        node.layouts = None;
    }
    assert_eq!(renewed(&unchecked), []);
    let edited = apply(&plugged.edit_to(&unchecked), &plugged);
    assert_eq!(edited.all_nodes()[&first], plugged.all_nodes()[&first]);
}

/// Gives as many values as a setting says as one sound, the second one ten times.
struct Levels;

const COUNT: Key<u32> = Key::new("count");

impl NodeType for Levels {
    type Settings = u32;

    fn name(&self) -> &'static str {
        "levels"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let count = Description::whole(COUNT, "How many values it has.", 1..=2, 2)?;
        Ok(Descriptions::settings([count])?)
    }

    fn read(&self, settings: &Values) -> Result<u32, NodeError> {
        Ok(settings.get(COUNT)?)
    }

    fn describe(&self, count: &u32, _: &Session) -> Result<NodeDescription, NodeError> {
        let level = Description::number(LEVEL, "The value.", Ratio(0.0)..=Ratio(1.0), Ratio(0.5))?;
        let mono = Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new()
            .with_parameters(Descriptions::parameters([level.repeated(*count)])?)
            .with_audio_output(OUT, "The sound that it gives.", mono))
    }
}

impl<S: Sample> MakeNode<S> for Levels {
    fn make(&self, count: &u32, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let levels = (0..*count).map(|place| start.place(LEVEL.at(place)));
        Ok(LevelsNode {
            levels: levels.collect::<Result<_, _>>()?,
            output: start.place(OUT)?,
        })
    }
}

struct LevelsNode {
    levels: Vec<Place<Ratio>>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for LevelsNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let levels = self.levels.iter().zip([1.0, 10.0]);
        let sum = levels.map(|(level, times)| stretch.parameter(*level).now.0 * times);
        let sum = S::from_f64(sum.sum());
        for samples in stretch.output(self.output).channels_mut() {
            samples.fill(sum);
        }
    }
}

/// A core that plays these values, each of which is a half.
fn with_levels() -> (ControlSide<f32>, AudioSide<f32>) {
    let (levels, last) = (NodeId::new(1), NodeId::new(2));
    let mut graph = Graph::default();
    graph.nodes.insert(levels, NodeSpec::new("levels"));
    graph.nodes.insert(last, NodeSpec::new(sink::NAME));
    let way = Edge::new((levels, OUT), (last, IN));
    graph.edges.insert(EdgeId::new(3), way);
    let mut types = registry();
    types.insert(Levels).expect("a new name");
    let core = Core::new(session(), types);
    core.start(&graph).expect("it makes sense")
}

/// The sample that is heard once nothing fades any more.
fn last_of(audio: &mut AudioSide<f32>) -> f32 {
    let mut speakers = Speakers::default();
    audio.compute(1440, &mut speakers);
    *speakers.0.last().expect("there is some sound")
}

#[test]
fn what_is_sent_after_an_edit_counts_in_a_node_that_is_exchanged_before_it() {
    let levels = NodeId::new(1);
    for (is_sent, expected) in [(false, 0.25f32), (true, 0.75)] {
        let (mut control, mut audio) = with_levels();
        last_of(&mut audio);
        let settings = Values::new().with(COUNT, 1);
        let fewer = Change::ChangeSettings {
            id: levels,
            settings,
        };
        send(&mut control, When::Now, Edit::new([fewer]));
        let quieter = Change::value(levels, LEVEL, Some(Ratio(0.25)));
        send(&mut control, When::Now, Edit::new([quieter]));
        if is_sent {
            // It is late, and reaches the node that is still there.
            let sent = control.send_value(levels, LEVEL, time_of(100), Ratio(0.75));
            sent.expect("there is room");
        }
        assert_eq!(last_of(&mut audio).to_bits(), expected.to_bits());
    }
}

/// The node is exchanged later than all of this is for, but the messages come in time.
#[test]
fn what_waits_for_another_edit_counts_as_for_its_own_time() {
    let levels = NodeId::new(1);
    for (after, expected) in [(25, 0.25f32), (31, 0.75)] {
        let (mut control, mut audio) = with_levels();
        last_of(&mut audio);
        let settings = Values::new().with(COUNT, 1);
        let fewer = Change::ChangeSettings {
            id: levels,
            settings,
        };
        send(&mut control, When::Now, Edit::new([fewer]));
        let time = |after: u64| time_of(1440 + after);
        let sent = control.send_value(levels, LEVEL, time(30), Ratio(0.125));
        sent.expect("there is room");
        let quieter = Change::value(levels, LEVEL, Some(Ratio(0.25)));
        send(&mut control, time(31), Edit::new([quieter]));
        let sent = control.send_value(levels, LEVEL, time(after), Ratio(0.75));
        sent.expect("there is room");
        assert_eq!(last_of(&mut audio).to_bits(), expected.to_bits(), "{after}");
    }
}

#[test]
fn an_edit_finds_a_value_by_its_place_and_refuses_one_that_the_node_does_not_have() {
    let (levels, second) = (NodeId::new(1), LEVEL.at(1));
    let (mut control, mut audio) = with_levels();
    let to = |value| Change::value(levels, second, value);
    let fewer = Change::ChangeSettings {
        id: levels,
        settings: Values::new().with(COUNT, 1),
    };
    for (changes, expected) in [
        (vec![to(Some(Ratio(0.25)))], 3.0f32),
        // Its default.
        (vec![to(None)], 5.5),
        // Also if the graph holds no value.
        (vec![to(None)], 5.5),
        (vec![to(Some(Ratio(0.75)))], 8.0),
        // The setting takes the value away.
        (vec![fewer, to(None)], 0.5),
    ] {
        send(&mut control, When::Now, Edit::new(changes));
        let heard = last_of(&mut audio);
        assert_eq!(heard.to_bits(), expected.to_bits(), "{heard}");
    }
    let preparer = control.preparer().expect("nothing is withdrawn");
    for key in [second, Key::new("loudness")] {
        for value in [None, Some(Ratio(0.25))] {
            let refused = preparer.prepare(Edit::new([Change::value(levels, key, value)]));
            let refused = refused.expect_err("there is no such value").refusals;
            let reasons = refused.reasons();
            assert!(
                matches!(reasons, [Refusal::Values { id, .. }] if *id == levels),
                "{refused}"
            );
        }
    }
}

#[test]
fn a_value_counts_that_comes_with_another_setting() {
    let before = sounding();
    let mut after = before.clone();
    let node = after.nodes.get_mut(&NodeId::new(4)).expect("it is there");
    node.settings.insert(source::LAYOUT, Layout::stereo());
    let changes = before.edit_to(&after).changes;
    assert!(matches!(changes[..], [Change::ChangeSettings { .. }]));
    after
        .nodes
        .get_mut(&NodeId::new(4))
        .expect("it is there")
        .values
        .insert(PITCH, Hertz(660.0));
    let time = time_of(700);
    let edited = play(&before, |control| {
        let sent = send(control, time, before.edit_to(&after));
        assert_eq!(sent.renewed, []);
    });
    let sent = play(&before, |control| {
        send(control, time, Edit::new(changes));
        control
            .send_value(NodeId::new(4), PITCH, time, Hertz(660.0))
            .expect("room");
    });
    assert_eq!(edited, sent);
}

/// Two effects in a group, one behind the other through its names alone, and the same with both the other
/// way around.
fn around_by_names() -> [Graph; 2] {
    let [tone, first, second, last] = [1, 2, 3, 4].map(NodeId::new);
    let id = GroupId::new(10);
    [[first, second], [second, first]].map(|[near, far]| {
        let mut graph = Graph::default();
        graph.nodes.insert(tone, NodeSpec::new("tone"));
        graph.nodes.insert(last, NodeSpec::new(sink::NAME));
        let mut group = Group::default();
        for (name, node) in [("near", near), ("far", far)] {
            group.graph.nodes.insert(node, NodeSpec::new("level"));
            group.inputs.insert(name.into(), End::new(node, IN.name()));
            group
                .outputs
                .insert(name.into(), End::new(node, OUT.name()));
        }
        graph.groups.insert(id, group);
        let end = |name: &str| End::new(id, name);
        let to = |name: &str| Target::Input {
            end: end(name),
            number: 0,
        };
        let edges = [
            Edge::new((tone, OUT), to("near")),
            Edge::new(end("near"), to("far")),
            Edge::new(end("far"), (last, IN)),
        ];
        graph.edges = (20..).map(EdgeId::new).zip(edges).collect();
        apply(&Edit::default(), &graph)
    })
}

#[test]
fn effects_can_change_places_by_the_names_of_their_group() {
    let [before, after] = around_by_names();
    let edit = before.edit_to(&after);
    assert!(matches!(edit.changes[..], [Change::ChangeNames { .. }]));
    let sound = play(&before, |control| {
        let prepared = control.preparer().expect("nothing is withdrawn");
        let prepared = prepared.prepare(edit).expect("it fits");
        assert_eq!(prepared.renewed(), [2, 3].map(NodeId::new));
        let sent = control.send_edit(prepared, When::Now);
        sent.expect("there is room");
    });
    // Both do the same, so nobody hears which one comes first.
    let mut both = sound.iter().zip(play(&before, |_| {}));
    assert!(both.all(|(a, b)| (a - b).abs() <= b.abs() * 1e-5));
}

#[test]
fn a_depth_gets_another_unit_with_the_parameter_behind_a_name() {
    let [wave, tone, level] = [1, 2, 3].map(NodeId::new);
    let (group, edge) = (GroupId::new(10), EdgeId::new(20));
    let with = |end: End, gain: Value| {
        let mut inside = Group::default();
        inside.graph.nodes.insert(tone, NodeSpec::new("tone"));
        inside.graph.nodes.insert(level, NodeSpec::new("level"));
        inside.parameters.insert("depth".into(), end);
        let mut graph = Graph::default();
        graph.groups.insert(group, inside);
        let plain = NodeSpec::new("wave").with_setting(CARRIES, Carried::Plain);
        graph.nodes.insert(wave, plain);
        let to = Target::Parameter {
            end: End::new(group, "depth"),
            place: 0,
            action: CvAction::Moves,
        };
        let way = Edge::new((wave, CV_OUT), to).with_gain(gain);
        graph.edges.insert(edge, way);
        apply(&Edit::default(), &graph)
    };
    let pitch = with(End::new(tone, PITCH.name()), Semitones(3.0).into());
    let level = with(End::new(level, LEVEL.name()), Ratio(0.5).into());
    let core = Core::<f32>::new(session(), registry());
    let (mut control, _audio) = core.start(&pitch).expect("it makes sense");
    let prepared = control.preparer().expect("nothing is withdrawn");
    let prepared = prepared.prepare(pitch.edit_to(&level)).expect("it fits");
    control
        .send_edit(prepared, When::Now)
        .expect("there is room");
    let sent = control.send_gain(edge, When::Now, Semitones(1.0));
    assert!(sent.is_err());
    control
        .send_gain(edge, When::Now, Ratio(0.25))
        .expect("it is a ratio");
}

#[test]
fn a_curve_ends_where_an_edit_moves_its_value_and_gives_its_room_back() {
    let before = sounding();
    let mut after = before.clone();
    let first = NodeId::new(1);
    let node = group_of(&mut after).graph.nodes.get_mut(&first);
    node.expect("it is there").values.insert(LEVEL, Ratio(0.25));
    let core = Core::new(session(), registry()).with_queue_size(4);
    let (mut control, mut audio) = core.start(&before).expect("it makes sense");
    let hour = Flicks::new(Flicks::PER_SECOND * 3600);
    let curve = Curve::new(Flicks::ZERO, [Point::new(hour, Ratio(1.0), Shape::Linear)]);
    let curve = curve.expect("it goes ahead");
    control
        .send_curve(first, LEVEL, &curve)
        .expect("there is room");
    send(&mut control, time_of(700), before.edit_to(&after));
    let mut speakers = Speakers(Vec::with_capacity(4096));
    let used = allocation_counter::measure(|| audio.compute(4096, &mut speakers));
    assert_eq!((used.count_total, used.count_current), (0, 0));
    for _ in 0..4 {
        let sent = control.send_value(first, LEVEL, When::Now, Ratio(0.5));
        sent.expect("the room of the curve and of the edit is there again");
    }
}

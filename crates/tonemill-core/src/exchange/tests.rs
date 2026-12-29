//! Random graphs whose nodes have random latency take the place of each other while their fades run,
//! and in every control step each node is computed after all that it hears.

use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::collection::vec;
use proptest::prelude::*;

use crate::crossing::{Fitted, Touched, step_of};
use crate::edit::{Change, Checked, Edit, EditNumber};
use crate::fade::{Stage, length};
use crate::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use crate::node::{
    AudioInputs, AudioOutput, Channels, CvInputs, CvOutput, MakeNode, Node, NodeDescription,
    NodeError, NodeType, NoteInputs, NoteOutput, Session, Start, Stretch,
};
use crate::nodes::sink;
use crate::parameter::{Description, Descriptions, Key, Values};
use crate::parts::{Accounts, Entrance, Fade, Parts};
use crate::registry::Registry;
use crate::schedule::{BySlot, Plan, Pool};
use crate::unit::Unit;
use crate::{ControlStep, Layout, Sample, SampleRate};

use Brings::{Cv, Notes, Sound};

const INS: Key<AudioInputs> = Key::new("ins");
const OUT: Key<AudioOutput> = Key::new("out");
const NOTES: Key<NoteInputs> = Key::new("notes");
const NOTES_OUT: Key<NoteOutput> = Key::new("notes out");
const CV: Key<CvInputs<f64>> = Key::new("cv");
const CV_OUT: Key<CvOutput<f64>> = Key::new("cv out");

/// The nodes of each graph, without the sink.
const NODES: usize = 6;
const SINK: usize = NODES;

/// How many samples of latency a node has.
const LATENCY: Key<u32> = Key::new("latency");

/// Something that hands on sound, notes and CV.
#[derive(Debug)]
struct Relay;

impl NodeType for Relay {
    type Settings = u32;

    fn name(&self) -> &'static str {
        "relay"
    }

    fn text(&self) -> &'static str {
        "Hands on what it hears."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let latency = Description::whole(LATENCY, "How much later it is.", 0..=5000, 0)?;
        Ok(Descriptions::settings([latency])?)
    }

    fn read(&self, settings: &Values) -> Result<u32, NodeError> {
        Ok(settings.get(LATENCY)?)
    }

    fn describe(&self, latency: &u32, _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = || Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new()
            .with_audio_inputs(INS, "What it hears.", mono())
            .with_note_inputs(NOTES, "The notes that it hears.")
            .with_audio_output(OUT, "What it gives.", mono())
            .with_note_output(NOTES_OUT, "The notes that it gives.")
            .with_cv_inputs_in(Unit::Ratio, CV, "The values that it hears.")
            .with_cv_output_in(Unit::Ratio, CV_OUT, "The value that it gives.")
            .with_latency(*latency as usize))
    }
}

impl<S: Sample> MakeNode<S> for Relay {
    fn make(&self, _: &u32, _: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Silent)
    }
}

struct Silent;

impl<S: Sample> Node<S> for Silent {
    fn compute(&mut self, _: &mut Stretch<'_, S>) {}
}

/// What an edge brings, except to the sink, which takes only sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Brings {
    Sound,
    Notes,
    Cv,
}

/// What comes with an edit.
#[derive(Debug, Clone)]
struct Next {
    /// How many samples after the edit before it.
    after: u64,
    /// The nodes in an order in which they can run.
    order: Vec<usize>,
    /// Which of them lead to which other one, by their places in that order, and with what.
    edges: Vec<(usize, usize, Brings)>,
    /// Those that others replace, each with its latency.
    replaced: Vec<(usize, u32)>,
}

fn next() -> impl Strategy<Value = Next> {
    let after = prop_oneof![Just(0), 0..40u64, 0..700u64, 0..5000u64];
    let order = Just((0..NODES).collect::<Vec<_>>()).prop_shuffle();
    let brings = prop_oneof![Just(Sound), Just(Notes), Just(Cv)];
    let edge = (0..NODES, 1..=NODES, brings);
    let latency = prop_oneof![2 => Just(0), 1 => 1..64u32, 1 => 1..700u32, 1 => 1..5000u32];
    let replaced = vec((0..NODES, latency), 0..3);
    (after, order, vec(edge, 1..12), replaced).prop_map(|(after, order, edges, replaced)| Next {
        after,
        order,
        edges,
        replaced,
    })
}

fn id(node: usize) -> NodeId {
    NodeId::new(node as u64 + 1)
}

/// The graph with these edges, whose ids say from where to where they lead, and with nodes of these
/// latencies.
fn graph(next: &Next, latencies: &[u32; NODES]) -> Graph {
    let mut graph = Graph::default();
    for (node, latency) in latencies.iter().enumerate() {
        let relay = NodeSpec::new("relay").with_setting(LATENCY, *latency);
        graph.nodes.insert(id(node), relay);
    }
    graph.nodes.insert(id(SINK), NodeSpec::new(sink::NAME));
    let mut taken = BTreeSet::new();
    for &(from, to, brings) in &next.edges {
        if from >= to {
            continue;
        }
        let from = next.order[from];
        let to = next.order.get(to).copied().unwrap_or(SINK);
        // Two nodes share each number, so that one can take the place of the other.
        let number = u32::try_from(from / 2).expect("a small number");
        // The sink has one input, and it comes last.
        let (place, edge) = match brings {
            _ if to == SINK => ((Sound, 0), Edge::new((id(from), OUT), (id(to), sink::IN))),
            Sound => (
                (brings, number),
                Edge::new((id(from), OUT), (id(to), INS.at(number))),
            ),
            Notes => (
                (brings, number),
                Edge::new((id(from), NOTES_OUT), (id(to), NOTES.at(number))),
            ),
            Cv => (
                (brings, number),
                Edge::new((id(from), CV_OUT), (id(to), CV.at(number))),
            ),
        };
        if !taken.insert((to, place)) {
            continue;
        }
        let name = (from * 100 + to * 10 + place.0 as usize) as u64 + 1;
        graph.edges.insert(EdgeId::new(name), edge);
    }
    graph
}

/// The changes from one graph to the next one.
fn edit(from: &Graph, to: &Graph, next: &Next) -> Edit {
    let gone = from.edges.keys().filter(|id| !to.edges.contains_key(id));
    let gone = gone.map(|id| Change::RemoveEdge { id: *id });
    let new = to
        .edges
        .iter()
        .filter(|(id, _)| !from.edges.contains_key(id));
    let new = new.map(|(id, edge)| Change::AddEdge {
        id: *id,
        edge: edge.clone(),
        group: None,
    });
    let replaced = next.replaced.iter().map(|(node, _)| Change::ReplaceNode {
        id: id(*node),
        node: to.nodes[&id(*node)].clone(),
    });
    Edit::new(gone.chain(new).chain(replaced).collect::<Vec<_>>())
}

/// Fails if a node hears another one in this control step that is computed after it.
fn check(parts: &Parts, plan: &Plan, start: u64, session: &Session) -> Result<(), TestCaseError> {
    let turns = plan.turns.iter().map(|turn| turn.node).zip(0usize..);
    let turns: BySlot<usize> = turns.collect();
    let step = start..start + step_of(session);
    for (reader, part) in parts.all.iter() {
        for link in &part.links {
            // What has always been there for its reader leaves nothing of what came before it.
            let mut is_covered = false;
            let length = if link.is_for_notes() {
                0
            } else {
                length(session)
            };
            for (layer, span) in link.spans() {
                let stage = Stage::of(&span, &step, length);
                let was_there = layer
                    .coming
                    .is_some_and(|coming| coming.entrance == Entrance::WasThere);
                let was_there = was_there && !link.is_for_notes() && stage != Stage::Gone;
                let is_heard = was_there || matches!(stage, Stage::Whole | Stage::Fades(_));
                let is_heard = is_heard && !is_covered;
                is_covered |= was_there;
                let Some(way) = layer.way.as_ref().filter(|_| is_heard) else {
                    continue;
                };
                let [from, to] = [way.from.node, reader].map(|slot| turns.get(slot));
                prop_assert!(from < to, "at {start}, {from:?} to {to:?}: {layer:?}");
            }
        }
    }
    Ok(())
}

/// The first sample of the control step in which a sample lies.
fn step_with(sample: u64, session: &Session) -> u64 {
    sample - sample % step_of(session)
}

/// Plays these edits. Fails if a node hears another one that is computed after it.
fn play(all: &[Next]) -> Result<(), TestCaseError> {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let step = ControlStep::new(32).expect("a power of two");
    let session = Session::new(rate).with_step(step);
    let mut types = Registry::<f32>::new();
    types.insert(Relay).expect("a new name");
    let mut accounts = Accounts::default();
    let (mut parts, mut before) = (Parts::default(), Graph::default());
    let (mut latencies, mut sample) = ([0; NODES], 0);
    let mut ends = Vec::new();
    let mut number = EditNumber::FIRST;
    for next in all {
        for &(node, latency) in &next.replaced {
            latencies[node] = latency;
        }
        let after = graph(next, &latencies);
        let changes = edit(&before, &after, next);
        let checked = Checked::new(&after, &types, &session);
        let (checked, _) = checked.map_err(|e| TestCaseError::fail(e.to_string()))?;
        let touched = Touched::by(&changes);
        let is_first = number == EditNumber::FIRST;
        let is_fresh = checked
            .nodes
            .iter()
            .map(|node| is_first || touched.node(node.id));
        let fitted = Fitted {
            is_fresh: is_fresh.collect(),
            graph: Arc::new(after.clone()),
            touched,
            renewed: Vec::new(),
            checked,
        };
        sample += if is_first { 0 } else { next.after };
        let fade = Fade {
            edit: number,
            sample,
        };
        let is_over = |edit: EditNumber| {
            ends.iter()
                .any(|(own, end)| *own == edit && *end <= step_with(sample, &session))
        };
        let edited = parts
            .settled(is_over)
            .edited(&fitted, fade, &session, &mut accounts);
        sample = edited.fade.sample;
        let mut to = edited.parts;
        let start = step_with(sample, &session);
        let step = start..start + step_of(&session);
        let mut pool = Pool::<f32>::new(&session);
        let plans = to.plans(step, length(&session), &mut pool);
        let mut plan = plans.first;
        let mut plans = plans.next.into_iter().peekable();
        let mut now = start;
        while now < to.over + step_of(&session) {
            let has_begun = |(coming, _): &(crate::parts::Coming, Plan)| {
                coming.begin() < now + step_of(&session)
            };
            while let Some((_, next)) = plans.next_if(has_begun) {
                plan = next;
            }
            check(&to, &plan, now, &session)?;
            now += step_of(&session);
        }
        ends.push((number, to.over));
        (parts, before, number) = (to, after, number.next());
    }
    Ok(())
}

proptest! {
    #[test]
    fn whatever_is_heard_is_computed_before(all in vec(next(), 2..7)) {
        play(&all)?;
    }
}

fn after<const N: usize>(
    after: u64,
    order: [usize; NODES],
    edges: [(usize, usize, Brings); N],
    replaced: &[(usize, u32)],
) -> Next {
    Next {
        after,
        order: order.to_vec(),
        edges: edges.to_vec(),
        replaced: replaced.to_vec(),
    }
}

#[test]
fn an_edge_that_another_replaces_before_it_begins_takes_the_place_of_none() {
    // All at one moment: a new node hears CV, another edit takes that away and brings latency, and
    // the last one brings a loop.
    let all = [
        after(0, [4, 5, 3, 2, 0, 1], [(3, 5, Cv)], &[(3, 32)]),
        after(0, [3, 2, 4, 5, 1, 0], [(2, 4, Sound), (0, 2, Sound)], &[]),
        after(0, [0, 1, 3, 2, 5, 4], [(1, 3, Sound)], &[]),
        after(0, [0, 2, 4, 3, 1, 5], [(1, 2, Sound)], &[]),
    ];
    play(&all).expect("an order in which all of it can be computed");
}

#[test]
fn loops_that_share_an_edge_wait_together() {
    let all = [
        after(0, [4, 2, 5, 0, 1, 3], [(0, 1, Sound)], &[]),
        after(
            0,
            [5, 2, 4, 1, 3, 0],
            [(4, 5, Sound), (3, 4, Sound), (1, 3, Sound)],
            &[(1, 27)],
        ),
        after(6, [0, 3, 2, 4, 1, 5], [(0, 1, Sound)], &[]),
        after(0, [1, 0, 4, 3, 2, 5], [(0, 4, Sound)], &[(3, 0)]),
    ];
    play(&all).expect("an order in which all of it can be computed");
}

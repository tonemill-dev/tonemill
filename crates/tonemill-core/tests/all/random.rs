//! Random graphs in which much happens, and which are edited meanwhile, give the same samples however
//! the device asks for them: those of a [reference](reference) that computes the same in the most
//! obvious way.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::iter::repeat;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::{Index, select};
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::{Condition, Recipient};
use tonemill_core::control::{ControlSide, Core, Selection, SendError};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit, EditNumber, Refusal, Refusals};
use tonemill_core::graph::{
    CvAction, Edge, EdgeId, End, EndKind, Graph, Group, GroupId, Id, NodeId, NodeSpec, Target,
};
use tonemill_core::math;
use tonemill_core::node::{NodeDescription, Session, Signal};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{Choice, Description, Kind, Name, Number, Value};
use tonemill_core::profile::ShortestLoopDelay;
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Hertz, Octaves, QuarterNotes, Rate, Ratio, Unit};
use tonemill_core::{
    Amount, Audio, AudioMut, Bars, ControlStep, Flicks, Layout, Meter, NoteAction, NoteChange,
    NoteId, Pitch, Position, Sample, SampleRate, Tempo, TempoLine, Transport,
};

use crate::reference::{
    Computed, Reference, Sent, Sounds, Stopped, What, layouts_of, without_groups,
};
use crate::simple;
use crate::simple::{By, Carried, Supported, registry, restless};

/// The length of one test in samples.
const SAMPLES: usize = 3072;
/// In flicks.
const FIVE_MS: u64 = Flicks::PER_SECOND / 200;
/// How many times as long it takes when little happens.
const QUIET: usize = 10;
/// How long a source has sound.
const SOURCE: u64 = 1400;
/// For how many samples after that the device has too little. The core tells it of every source in each
/// control step, and more of that would leave no room for other conditions in one long call.
const MISSED: u64 = 400;

/// Numbers from which a graph and everything that happens to it follow.
#[derive(Debug, Clone)]
struct Recipe {
    rate: u32,
    /// Samples in a control step.
    step: usize,
    /// Whether loop delays may be shorter than that.
    is_exact: bool,
    /// That of the last way out.
    layout: Layout,
    nodes: Vec<(u64, &'static str, Chosen, f64)>,
    /// Each says for one input or parameter what leads there: which of the outputs that fit, by
    /// which gain, and by how much its number is higher than the one before. Without an index,
    /// nothing does.
    edges: Vec<(u64, Option<Index>, u32, f64)>,
    events: Vec<Event>,
    withdrawal: Option<Withdrawal>,
    /// Whether little happens in a long time, so that most nodes rest for most of it.
    is_quiet: bool,
    /// How many edits of a loop delay for CV can overlap.
    cv_loop_edits: usize,
}

/// The settings of a node, of which each type has one at most.
#[derive(Debug, Clone)]
struct Chosen {
    layout: Layout,
    supported: Supported,
    carried: Carried,
    by: By,
    /// Of a loop delay, in samples.
    length: u32,
}

/// The application takes back what it sent ahead, and sends it again.
#[derive(Debug, Clone)]
struct Withdrawal {
    /// When it does so, in thousandths of the whole time.
    time: u64,
    /// From how many flicks after that on.
    after: u64,
    kind: Taken,
    place: Index,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Taken {
    Everything,
    Node,
    Parameter,
    Gain,
    Edits,
}

#[derive(Debug, Clone)]
struct Event {
    /// In tenths of a sample.
    time: u64,
    /// By how many samples it is sent too late, if it is.
    late: Option<u64>,
    /// Which of all things of this kind it is about.
    place: Index,
    kind: Happening,
}

#[derive(Debug, Clone)]
enum Happening {
    Note(NoteAction),
    Value(f64),
    /// Each with its distance from the point before in flicks.
    Curve(Vec<(u64, f64, bool)>),
    Transport(Turn),
    Edit(Vec<Step>),
    /// Back to one of the graphs that were there before.
    Return(Index),
    /// Some of all that there is comes into a group, or out of all. It can be a new one with this number.
    Group(Vec<Index>, Index, u64),
    /// Two names of a group change what they lead to.
    Rename(Index),
    /// An edit moves a value or a gain, or takes a value away.
    Move(Option<f64>, Vec<Around>),
    /// An edge of a loop goes.
    Open(Index),
    /// A node of another type comes in the place of one, mostly of a loop delay. All its edges stay, except for
    /// those that would close a loop without a loop delay.
    Retype(Index, Chosen, f64, Index),
}

/// Something that is sent for the same value or gain as an edit moves.
#[derive(Debug, Clone)]
struct Around {
    /// For so many samples after 20 before the time of the edit.
    after: u64,
    /// Whether it comes before the edit if both are for the same time.
    is_first: bool,
    value: f64,
    is_curve: bool,
    /// It is sent together with the edit, but for so many samples earlier.
    back: Option<u64>,
}

/// A change of the graph, or some that belong together.
#[derive(Debug, Clone)]
struct Step {
    kind: StepKind,
    /// What it is about.
    places: [Index; 2],
    /// The number of something that is added.
    id: u64,
    node: (&'static str, Chosen, f64),
    gain: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum StepKind {
    /// With an edge that leads there, and one that leads away.
    AddNode,
    ReplaceNode,
    ChangeSettings,
    ClearNode,
    RemoveNode,
    AddEdge,
    /// It comes from somewhere else.
    ReplaceEdge,
    RemoveEdge,
    /// Two nodes that follow each other change places.
    Swap,
    /// With a loop delay from a node back to one that leads to it.
    AddLoop,
}

#[derive(Debug, Clone)]
enum Turn {
    Start,
    Stop,
    Move(i32),
    /// In beats a minute, and how long it takes to get there in flicks.
    Tempo(u32, u64),
    Meter(u8),
}

/// Whether there is to be little else than edits, most of which lead edges elsewhere.
fn mostly_edits() -> bool {
    match std::env::var("TONEMILL_RANDOM") {
        Ok(wanted) => {
            assert_eq!(wanted, "edits", "there are no other weights");
            true
        }
        Err(_) => false,
    }
}

/// 80 cases, unless the environment says how many.
fn config() -> ProptestConfig {
    let config = ProptestConfig::default();
    match std::env::var_os("PROPTEST_CASES") {
        Some(_) => config,
        None => ProptestConfig {
            cases: 80,
            ..config
        },
    }
}

fn recipe() -> impl Strategy<Value = Recipe> {
    let layouts = [
        Layout::mono(),
        Layout::stereo(),
        Layout::surround_5_1(),
        Layout::surround_7_1(),
    ];
    // More of what makes sound and passes it on.
    let kind = (0..KINDS.len()).prop_map(|kind| KINDS[kind]);
    let node = (id(), kind, chosen(), -1.0..1.0);
    let gain = prop_oneof![4 => Just(1.0), 1 => Just(0.0), 4 => -2.0..2.0];
    let output = proptest::option::weighted(0.9, any::<Index>());
    let edge = (id(), output, 1u32..4, gain);
    (
        (
            select(vec![44_100, 48_000]),
            select(vec![8, 32, 64]),
            prop::bool::weighted(0.8),
        ),
        select(layouts.to_vec()),
        vec(node, 2..7),
        vec(edge, 80),
        vec(event(), if mostly_edits() { 5..30 } else { 0..40 }),
        proptest::option::weighted(0.8, withdrawal()),
        prop_oneof![1 => Just(16), 1 => 1..4usize],
    )
        .prop_map(
            |((rate, step, is_exact), layout, nodes, edges, events, withdrawal, cv_loop_edits)| {
                Recipe {
                    rate,
                    step,
                    is_exact,
                    layout,
                    nodes,
                    edges,
                    events,
                    withdrawal,
                    is_quiet: false,
                    cv_loop_edits,
                }
            },
        )
}

/// One in which most nodes rest for most of the time.
fn quiet_recipe() -> impl Strategy<Value = Recipe> {
    (recipe(), 0..30usize).prop_map(|(mut recipe, most)| {
        recipe.is_quiet = true;
        recipe.events.truncate(most);
        for event in &mut recipe.events {
            event.time *= QUIET as u64;
            if let Happening::Edit(steps) = &mut event.kind {
                for step in steps {
                    step.node.0 = quieter(step.node.0);
                }
            }
        }
        recipe
    })
}

/// A type that connects the same as another one, but gives nothing unless something reaches it.
fn quieter(kind: &'static str) -> &'static str {
    match kind {
        "late" | "level" | "swing" | "follower" | "to audio" => "strip",
        "wave" => "knob",
        "beats" => "tone",
        kind => kind,
    }
}

fn chosen() -> impl Strategy<Value = Chosen> {
    // Two different ones above stereo often lead to a refusal.
    let layout = prop_oneof![
        4 => Just(Layout::mono()),
        4 => Just(Layout::stereo()),
        4 => Just(Layout::surround_5_1()),
        1 => Just(Layout::surround_7_1()),
    ];
    let supported = prop_oneof![4 => Just(Supported::Every), 1 => select(Supported::ALL)];
    let (carried, by) = (select(Carried::ALL), select(By::ALL));
    // Some are shorter than a control step, some take the latency of their loop, and some do not.
    let length = prop_oneof![
        2 => 1..8u32,
        2 => 8..70u32,
        1 => select(vec![32, 64, 128]),
        2 => 70..900u32,
    ];
    let all = (layout, supported, carried, by, length);
    all.prop_map(|(layout, supported, carried, by, length)| Chosen {
        layout,
        supported,
        carried,
        by,
        length,
    })
}

fn withdrawal() -> impl Strategy<Value = Withdrawal> {
    // What is for one thing often finds nothing that waits.
    let kind = prop_oneof![
        3 => Just(Taken::Everything),
        1 => Just(Taken::Node),
        1 => Just(Taken::Parameter),
        1 => Just(Taken::Gain),
        3 => Just(Taken::Edits),
    ];
    let after = prop_oneof![Just(0), 0..FIVE_MS * 2];
    (0..1000u64, after, kind, any::<Index>()).prop_map(|(time, after, kind, place)| Withdrawal {
        time,
        after,
        kind,
        place,
    })
}

fn step() -> impl Strategy<Value = Step> {
    let [add, clear, remove, other_way, swap, around] = if mostly_edits() {
        [1, 3, 2, 6, 6, 3]
    } else {
        [3, 1, 1, 3, 3, 3]
    };
    let kinds = prop_oneof![
        add => Just(StepKind::AddNode),
        2 => Just(StepKind::ReplaceNode),
        2 => Just(StepKind::ChangeSettings),
        clear => Just(StepKind::ClearNode),
        remove => Just(StepKind::RemoveNode),
        2 => Just(StepKind::AddEdge),
        other_way => Just(StepKind::ReplaceEdge),
        1 => Just(StepKind::RemoveEdge),
        swap => Just(StepKind::Swap),
        around => Just(StepKind::AddLoop),
    ];
    let kind = (0..EDITED.len()).prop_map(|kind| EDITED[kind]);
    let node = (kind, chosen(), -1.0..1.0);
    let gain = prop_oneof![2 => Just(1.0), 1 => -2.0..2.0];
    (kinds, any::<[Index; 2]>(), id(), node, gain).prop_map(|(kind, places, id, node, gain)| Step {
        kind,
        places,
        id,
        node,
        gain,
    })
}

/// They stay as they are when a failure is made smaller. Otherwise two of them would become equal.
fn id() -> impl Strategy<Value = u64> {
    any::<u64>().no_shrink()
}

fn event() -> impl Strategy<Value = Event> {
    let edits = if mostly_edits() { 40 } else { 3 };
    let kind = prop_oneof![
        4 => note().prop_map(Happening::Note),
        // A half is where a gain changes nothing, which has a shorter way.
        2 => prop_oneof![3 => -1.0..1.0, 1 => Just(0.5)].prop_map(Happening::Value),
        // Some last until the end.
        4 => vec((0..FIVE_MS * 2, -1.0..1.0, any::<bool>()), 1..4).prop_map(Happening::Curve),
        2 => change().prop_map(Happening::Transport),
        edits => vec(step(), 1..5).prop_map(Happening::Edit),
    ];
    at_some_time(kind)
}

/// Edits that lead back to an earlier graph, or change groups. They come after all other numbers, so
/// that a case which was kept stays what it is.
fn more_events() -> impl Strategy<Value = Vec<Event>> {
    let kind = prop_oneof![
        3 => any::<Index>().prop_map(Happening::Return),
        2 => (vec(any::<Index>(), 1..5), any::<Index>(), id()).prop_map(|(moved, to, id)| Happening::Group(moved, to, id)),
        1 => any::<Index>().prop_map(Happening::Rename),
    ];
    let most = if mostly_edits() { 20 } else { 8 };
    let events = proptest::option::weighted(0.5, vec(at_some_time(kind), 1..most));
    events.prop_map(Option::unwrap_or_default)
}

/// Edits that move values and gains, with what is sent for the same around them. They come last, for the same
/// reason.
fn moves() -> impl Strategy<Value = Vec<Event>> {
    let after = prop_oneof![1 => Just(20), 2 => 0..150u64];
    let around = (after, any::<bool>(), -1.0..1.0, prop::bool::weighted(0.3));
    let around = around.prop_map(|(after, is_first, value, is_curve)| Around {
        after,
        is_first,
        value,
        is_curve,
        back: None,
    });
    let to = proptest::option::weighted(0.9, -1.0..1.0);
    let kind = (to, vec(around, 0..4)).prop_map(|(to, around)| Happening::Move(to, around));
    let event = (at_some_time(kind), any::<bool>(), 0..100u64);
    // Many of them are late, as then something can be sent for a time before they apply.
    let event = event.prop_map(|(mut event, is_late, late)| {
        event.late = is_late.then_some(late);
        event
    });
    let events = proptest::option::weighted(0.5, vec(event, 1..12));
    events.prop_map(Option::unwrap_or_default)
}

/// The same, but all that is sent around an edit comes with it, for times that run backwards. That comes
/// last as well.
fn backwards() -> impl Strategy<Value = Vec<Event>> {
    let back = prop_oneof![1 => Just(0), 2 => 0..70u64];
    let around = (back, any::<bool>(), -1.0..1.0, prop::bool::weighted(0.3));
    let around = around.prop_map(|(back, is_first, value, is_curve)| Around {
        after: 20,
        is_first,
        value,
        is_curve,
        back: Some(back),
    });
    let to = proptest::option::weighted(0.9, -1.0..1.0);
    let kind = (to, vec(around, 1..5)).prop_map(|(to, around)| Happening::Move(to, around));
    let event = (at_some_time(kind), prop::bool::weighted(0.7), 0..100u64);
    let event = event.prop_map(|(mut event, is_late, late)| {
        event.late = is_late.then_some(late);
        event
    });
    let events = proptest::option::weighted(0.3, vec(event, 1..8));
    events.prop_map(Option::unwrap_or_default)
}

/// Nodes that become others, often right after a loop has been opened. This comes last as well.
fn retyped() -> impl Strategy<Value = Vec<Event>> {
    let kind = (any::<Index>(), chosen(), -1.0..1.0, any::<Index>());
    let kind = kind
        .prop_map(|(kind, chosen, value, opened)| Happening::Retype(kind, chosen, value, opened));
    let before = proptest::option::weighted(0.7, (0..700u64, any::<Index>()));
    let events = (at_some_time(kind), before).prop_map(|(event, before)| {
        let opened = before.map(|(before, place)| Event {
            time: event.time.saturating_sub(before * 10),
            late: None,
            place: event.place,
            kind: Happening::Open(place),
        });
        opened.into_iter().chain([event]).collect::<Vec<_>>()
    });
    let events = proptest::option::weighted(0.3, vec(events, 1..4));
    events.prop_map(|events| events.unwrap_or_default().concat())
}

fn at_some_time(kind: impl Strategy<Value = Happening>) -> impl Strategy<Value = Event> {
    // Now and then at the same time as others, or in the same control step.
    let whole = SAMPLES as u64 * 10;
    let meetings = || select(vec![0, whole / 4 + 70, whole / 2]);
    let close = (meetings(), 0..40u64).prop_map(|(time, samples)| time + samples * 10);
    let time = prop_oneof![3 => 0..whole, 1 => meetings(), 2 => close];
    let late = proptest::option::weighted(0.1, 0..300u64);
    (time, late, any::<Index>(), kind).prop_map(|(time, late, place, kind)| Event {
        time,
        late,
        place,
        kind,
    })
}

fn note() -> impl Strategy<Value = NoteAction> {
    let id = (0..3u64).prop_map(NoteId);
    let amount = || (0.0..=1.0).prop_map(Amount::clamped);
    let pitch = || (0.0..127.0).prop_map(|pitch| Pitch::new(pitch).expect("in range"));
    let to = prop_oneof![
        pitch().prop_map(NoteChange::Pitch),
        amount().prop_map(NoteChange::Pressure),
    ];
    let over = (0..FIVE_MS).prop_map(Flicks::new);
    prop_oneof![
        3 => (id.clone(), pitch(), amount())
            .prop_map(|(id, pitch, velocity)| NoteAction::Start { id, pitch, velocity }),
        1 => (id.clone(), to, over).prop_map(|(id, to, over)| NoteAction::Change { id, to, over }),
        1 => (id, amount()).prop_map(|(id, velocity)| NoteAction::End { id, velocity }),
        1 => Just(NoteAction::AllEnd),
    ]
}

fn change() -> impl Strategy<Value = Turn> {
    prop_oneof![
        3 => Just(Turn::Start),
        1 => Just(Turn::Stop),
        1 => (-4..4).prop_map(Turn::Move),
        1 => (20u32..2000, 0..FIVE_MS).prop_map(|(tempo, over)| Turn::Tempo(tempo, over)),
        1 => (1u8..8).prop_map(Turn::Meter),
    ]
}

/// The types of the nodes. Those that connect others are there more often.
const KINDS: [&str; 29] = [
    source::NAME,
    "late",
    "late",
    "late",
    "late",
    "mix",
    "level",
    "leveler",
    "leveler",
    "mix",
    "mix",
    "split",
    "tone",
    "harmony",
    "harmony",
    "beats",
    "wave",
    "cv mix",
    "follower",
    "follower",
    "to audio",
    "swing",
    "swing",
    loop_delay::NAME,
    loop_delay::NAME,
    loop_delay::NAME,
    loop_delay::CV_NAME,
    "behind",
    "behind",
];

/// The types that edits add: as above, and also other ways out.
const EDITED: [&str; 22] = [
    source::NAME,
    "late",
    "late",
    "late",
    sink::NAME,
    "mix",
    "level",
    "leveler",
    "leveler",
    "split",
    "tone",
    "harmony",
    "beats",
    "wave",
    "cv mix",
    "follower",
    "to audio",
    "swing",
    loop_delay::NAME,
    loop_delay::NAME,
    loop_delay::CV_NAME,
    "behind",
];

/// By how much less there is of everything each time that it goes around in a loop, as more than all of
/// it would soon be more than any number.
const AROUND: f64 = 1.0 / 1024.0;

/// A graph, a session and all that is sent.
struct Case {
    session: Session,
    graph: Graph,
    /// In the order of time.
    planned: Vec<Planned>,
    withdrawal: Option<Withdrawal>,
    is_quiet: bool,
}

/// Something that is to be sent.
#[derive(Debug, Clone)]
struct Planned {
    time: Flicks,
    late: Option<u64>,
    /// It is sent as if it were for so much later.
    back: Flicks,
    what: What,
}

impl Case {
    fn new(recipe: &Recipe, more: &[Event]) -> Self {
        let rate = SampleRate::new(recipe.rate).expect("a valid rate");
        let step = ControlStep::new(recipe.step).expect("a power of two");
        let shortest = if recipe.is_exact {
            ShortestLoopDelay::Sample
        } else {
            ShortestLoopDelay::ControlStep
        };
        // Many edits are on their way at once, each with memory for so many notes.
        let session = Session::new(rate)
            .with_step(step)
            .with_note_events(2048)
            .with_delay_memory(1 << 30)
            .with_cv_loop_edits(recipe.cv_loop_edits);
        let profile = session.profile().clone().with_shortest_loop_delay(shortest);
        let session = session.with_profile(profile);
        let mut graph = Graph::default();
        // Edges lead only from one to a later one, except for those to loop delays. The ids are in
        // another order.
        let mut nodes: Vec<(NodeId, NodeDescription)> = Vec::new();
        let wanted = recipe.nodes.iter();
        let wanted = wanted.map(|(id, kind, chosen, value)| (*id, *kind, chosen.clone(), *value));
        // Something that sounds comes first, and two ways out at the end.
        let usual = |layout| Chosen {
            layout,
            supported: Supported::Every,
            carried: Carried::Plain,
            by: By::Hundred,
            length: 1,
        };
        let givers = [(3, source::NAME), (6, "harmony"), (4, "tone"), (5, "wave")];
        let givers = givers.map(|(id, kind)| (id, kind, usual(Layout::stereo()), 0.5));
        let sinks = [(1, Layout::surround_5_1()), (2, recipe.layout.clone())];
        let sinks = sinks.map(|(id, layout)| (id, sink::NAME, usual(layout), 0.0));
        for (id, kind, chosen, value) in givers.into_iter().chain(wanted).chain(sinks) {
            let id = NodeId::new(id);
            let kind = if recipe.is_quiet { quieter(kind) } else { kind };
            let (spec, description) = node_spec(kind, &chosen, value, &session);
            graph.nodes.insert(id, spec);
            nodes.push((id, description));
        }
        let types = registry::<f32>();
        let mut picks = recipe.edges.iter();
        for place in 0..nodes.len() {
            let mut number = 0;
            for (target, signals) in targets(&nodes[place]) {
                let Some(&(id, output, distance, gain)) = picks.next() else {
                    break;
                };
                let is_around = is_loop_delay(&graph.nodes[&nodes[place].0].type_name);
                let before = if is_around {
                    &nodes[..]
                } else {
                    &nodes[..place]
                };
                let outputs = outputs(before, &signals);
                let Some(output) = output.filter(|_| !outputs.is_empty()) else {
                    continue;
                };
                let mut edge = Edge::new(output.get(&outputs).clone(), target);
                edge.gain = Value::Number {
                    number: if is_around { gain * AROUND } else { gain },
                    unit: unit_of_gain(&edge, &nodes),
                };
                if let Target::Input { number: own, .. } = &mut edge.to {
                    // The numbers of one input go up, with gaps.
                    number = if *own == 0 { 0 } else { number + distance };
                    *own = number;
                }
                if graph
                    .edges
                    .values()
                    .all(|other| place_of(other) != place_of(&edge))
                {
                    let id = EdgeId::new(id);
                    graph.edges.insert(id, edge);
                    // The sound may not fit.
                    if let Err(refusals) = graph.check(&types, &session) {
                        check_layouts(&refusals, &graph, &session);
                        graph.edges.remove(&id);
                    }
                }
            }
        }
        close_loops(&mut graph, &nodes, picks, &session);
        let held = Edit::default().apply(&mut graph, &types, &session);
        held.expect("a graph that makes sense");
        let planned = plan(&[&recipe.events, more].concat(), &graph, &session);
        Self {
            session,
            graph,
            planned,
            withdrawal: recipe.withdrawal.clone(),
            is_quiet: recipe.is_quiet,
        }
    }

    /// How many samples of it are played.
    const fn samples(&self) -> usize {
        if self.is_quiet {
            SAMPLES * QUIET
        } else {
            SAMPLES
        }
    }

    /// What is sent for a graph of a test.
    fn of(mut graph: Graph, planned: Vec<(Flicks, What)>) -> Self {
        let planned = planned.into_iter().map(|(time, what)| Planned {
            time,
            late: None,
            back: Flicks::new(0),
            what,
        });
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        let held = Edit::default().apply(&mut graph, &registry::<f32>(), &session);
        held.expect("a graph that makes sense");
        Self {
            session,
            graph,
            planned: planned.collect(),
            withdrawal: None,
            is_quiet: false,
        }
    }

    /// Plays the graph in a core that is asked for so many samples at a time, over and over. Gives
    /// what the sinks gave, all that was accepted, and how much of it found nobody.
    ///
    /// Nothing is what the sinks gave if some of it was no number, which only a loop comes to.
    fn play<S: Sample>(
        &self,
        calls: &[usize],
        ahead: u64,
    ) -> (Option<(Sounds<S>, u64)>, Vec<Sent>) {
        self.play_with(registry(), calls, ahead).finish()
    }

    /// The same with nodes of these types.
    fn play_with<S: Sample>(
        &self,
        types: Registry<S>,
        calls: &[usize],
        ahead: u64,
    ) -> Player<'_, S> {
        let core = Core::new(self.session.clone(), types);
        let (control, audio) = core.start(&self.graph).expect("a graph that makes sense");
        // The sinks fade in with the first sound.
        let rate = self.session.rate();
        let over = control.latency().sample(rate) + u64::from(rate.hz()).div_ceil(100);
        let mut player = Player {
            case: self,
            control,
            audio,
            device: Device::new(self.samples(), self.is_quiet),
            graphs: vec![Known {
                first: 0,
                asked: 0,
                applies: 0,
                over,
                number: None,
                grouped: self.graph.clone(),
                graph: self.graph.clone(),
            }],
            sent: Vec::new(),
        };
        let mut waiting: Vec<_> = self.planned.iter().collect();
        let mut withdrawal = self.withdrawal.as_ref();
        let step = self.session.step().samples();
        for frames in calls.iter().cycle() {
            let first = player.device.first;
            let frames = (*frames).min(self.samples() - first);
            if frames == 0 {
                break;
            }
            // What applies in a control step has to be there before the core computes the step.
            // An edit has to be there one control step before that.
            let end = (first + frames).next_multiple_of(step) as u64 + ahead;
            let mut is_edit_kept = false;
            waiting.retain(|planned| {
                let sample = planned.time.sample(self.session.rate());
                let is_edit = matches!(planned.what, What::Edit(_));
                let is_due = match planned.late {
                    Some(late) => sample + late <= first as u64,
                    None if is_edit => sample < end + step as u64,
                    None => sample < end,
                };
                // An edit builds on those before it.
                if !is_due || is_edit && is_edit_kept {
                    is_edit_kept |= is_edit;
                    return true;
                }
                player.send(planned.time, &planned.what);
                false
            });
            let is_now = |withdrawal: &&Withdrawal| {
                withdrawal.time * self.samples() as u64 / 1000 < (first + frames) as u64
            };
            if let Some(now) = withdrawal.filter(is_now) {
                withdrawal = None;
                player.withdraw(now);
            }
            player.compute(frames);
            let conditions = player.control.take_conditions();
            player.device.conditions.extend(conditions);
        }
        player
    }

    /// Plays the graph in a core to which edits are sent in the middle of its calls, and all else before
    /// the first one.
    fn play_meanwhile<'a>(&self, calls: &[usize], edits: Vec<Late<'a>>) -> Meanwhile<'a> {
        let core = Core::new(self.session.clone(), registry());
        let (mut control, mut audio) = core.start(&self.graph).expect("a graph that makes sense");
        for planned in &self.planned {
            if !matches!(planned.what, What::Edit(_)) {
                // What is for something that is not there yet is left out.
                let _ = send_message(&mut control, planned.time, &planned.what);
            }
        }
        let mut player = Meanwhile {
            device: Device::new(SAMPLES, false),
            control,
            waiting: edits.into(),
            sent: Vec::new(),
        };
        for frames in calls.iter().cycle() {
            let first = player.device.first;
            let frames = (*frames).min(SAMPLES - first);
            player.send_due(first);
            if frames == 0 {
                return player;
            }
            player.device.make_room(frames);
            // Sending takes memory, so this is not a call that the real-time sanitizer could watch.
            compute(|| audio.compute(frames, &mut player));
            player.device.keep_what_came();
            player.device.first += frames;
        }
        panic!("there are no calls")
    }

    /// The edits of the case, each with the number of samples by which it is sent later than 200 before
    /// its time, and whether it is for that of the one before it.
    fn late_edits(&self, lates: &[(usize, bool)]) -> Vec<Late<'_>> {
        let rate = self.session.rate();
        let (mut last, mut after) = (0, 0);
        let edits = self
            .planned
            .iter()
            .filter_map(|planned| match &planned.what {
                What::Edit(edit) => Some((planned.time.sample(rate), edit)),
                _ => None,
            });
        let edits = edits.zip(lates).map(|((sample, edit), (late, is_twin))| {
            if last == 0 || !is_twin {
                last = sample.max(last);
            }
            let sent = usize::try_from(last).expect("a short time") + late;
            after = sent.saturating_sub(200).max(after);
            Late {
                after,
                time: Flicks::from_sample(last, rate),
                edit,
            }
        });
        edits.collect()
    }

    /// Where the sound begins to differ from that of the same edits if each is sent long before, for
    /// the time at which it has applied.
    ///
    /// There is one exception, and what follows from its control step on is not compared: where effects
    /// change places, an edit exchanges more nodes if one that was replaced still fades at the planned time.
    /// That can be over when the edit applies.
    fn difference_to_in_time(
        &self,
        edits: &[Late<'_>],
        calls: &[usize],
    ) -> Option<Difference<f32>> {
        let late = self.play_meanwhile(calls, edits.to_vec());
        let applied = late.applied();
        let in_time = applied.iter().map(|edit| Late {
            after: 0,
            time: Flicks::from_sample(edit.applied, self.session.rate()),
            edit: edit.edit,
        });
        let in_time = self.play_meanwhile(&[SAMPLES], in_time.collect());
        let again = in_time.applied().into_iter().map(Some);
        let again = again.chain(repeat(None));
        let differs = applied.iter().zip(again).find(|(edit, again)| {
            let is_same = again.as_ref().is_some_and(|again| {
                (again.applied, again.fades) == (edit.applied, edit.fades)
                    && again.renewed == edit.renewed
            });
            !is_same
        });
        // CV has one value for each step, and so differs from the beginning of the step on.
        let step = self.session.step().samples() as u64;
        let until = differs.map_or(u64::MAX, |(edit, _)| edit.applied - edit.applied % step);

        let mut sounds = [late, in_time].map(|player| player.device.sinks);
        // A sink that comes after that can be there only once.
        let sinks: Vec<_> = sounds.iter().flat_map(BTreeMap::keys).copied().collect();
        for sounds in &mut sounds {
            for &(sink, channels) in &sinks {
                let silence = || vec![vec![0.0; SAMPLES]; channels];
                sounds.entry((sink, channels)).or_insert_with(silence);
            }
        }
        let difference = first_difference(&sounds[0], &sounds[1], |one, other| {
            (one - other).abs() <= 0.0
        });
        difference.filter(|(_, _, sample, ..)| (*sample as u64) < until)
    }

    /// What a failure is about, shorter than the numbers from which it follows.
    fn story(&self, sent: &[Sent]) -> String {
        let mut story = format!("steps of {:?}\n", self.session.step());
        let nodes = self.graph.nodes.iter();
        story.extend(nodes.map(|(id, node)| format!("node {id}: {node:?}\n")));
        let edges = self.graph.edges.iter();
        story.extend(edges.map(|(id, edge)| format!("edge {id}: {edge:?}\n")));
        let sent = sent.iter().map(|sent| {
            let sample = sent.time.sample(self.session.rate());
            format!("{sample}, in step {}: {:?}\n", sent.arrives, sent.what)
        });
        story.extend(sent);
        story
    }

    fn reference<S: Sample>(&self, sent: &[Sent]) -> Option<Computed<S>> {
        let types = registry();
        let reference = Reference {
            types: &types,
            session: &self.session,
            transport: at_the_start(self.session.rate()),
            source: sound_of_source,
            steps: SAMPLES / self.session.step().samples(),
        };
        reference.compute(&self.graph, sent)
    }
}

/// An application that plays a case.
struct Player<'a, S> {
    case: &'a Case,
    control: ControlSide<S>,
    audio: AudioSide<S>,
    device: Device<S>,
    /// The graph after each edit.
    graphs: Vec<Known>,
    sent: Vec<Sent>,
}

struct Known {
    /// The first sample for which its edit counts. That of the one before it if that is later.
    first: u64,
    /// The first sample for which its edit was sent.
    asked: u64,
    /// The control step in which its edit applies.
    applies: usize,
    /// The first sample from which on nothing fades any more.
    over: u64,
    number: Option<EditNumber>,
    grouped: Graph,
    /// The same without groups.
    graph: Graph,
}

impl<S: Sample> Player<'_, S> {
    fn compute(&mut self, frames: usize) {
        self.device.make_room(frames);
        compute(|| compute_in_real_time(&mut self.audio, frames, &mut self.device));
        self.device.keep_what_came();
        self.device.first += frames;
    }

    /// The first control step that is not computed yet.
    fn next_step(&self) -> usize {
        self.device
            .first
            .div_ceil(self.case.session.step().samples())
    }

    /// The control step in which something applies that is sent at present.
    fn arrives(&self, time: Flicks) -> usize {
        self.next_step().max(self.step_of(time))
    }

    fn step_of(&self, time: Flicks) -> usize {
        let step = self.sample(time) / self.case.session.step().samples() as u64;
        usize::try_from(step).expect("a short time")
    }

    fn sample(&self, time: Flicks) -> u64 {
        time.sample(self.case.session.rate())
    }

    /// The graph that something reaches that is sent for a time: that of the last edit up to this time,
    /// unless a later edit has applied already.
    fn graph_at(&self, time: Flicks) -> &Graph {
        let (sample, next) = (self.sample(time), self.next_step());
        let holds = |known: &&Known| known.asked <= sample || known.applies < next;
        let known = self.graphs.iter().rfind(holds);
        &known.expect("the first one is there from the start").graph
    }

    /// Sends something, and notes whether it was accepted.
    fn send(&mut self, time: Flicks, what: &What) {
        let mut exchanged = Vec::new();
        let accepted = match what {
            What::Edit(edit) => {
                let last = self.graphs.last().expect("there is a first one");
                let (mut graph, last_edit, last_over) =
                    (last.grouped.clone(), last.first, last.over);
                let (types, session) = (self.control.types(), self.control.session());
                let expected = edit.apply(&mut graph, types, session);
                let ready = self.control.preparer().expect("all has come back");
                assert_eq!(**ready.graph(), last.grouped);
                let prepared = ready.prepare(edit.clone());
                assert_eq!(
                    prepared.as_ref().map(drop).map_err(|e| &e.refusals),
                    expected.as_ref().map(drop)
                );
                let Ok(prepared) = prepared else { return };
                let by_layout = renewed(edit, &last.grouped, &graph);
                let known = prepared.renewed().to_vec();
                assert!(by_layout.iter().all(|id| known.contains(id)));
                let mut loaded = graph.clone();
                let (types, session) = (self.control.types(), self.control.session());
                let again = Edit::default().apply(&mut loaded, types, session);
                assert_eq!((again, &loaded), (Ok(()), &graph));
                let sent = self.control.send_edit(prepared, time).expect("in order");
                assert_eq!(*sent.graph, graph);
                assert!(known.iter().all(|id| sent.renewed.contains(id)));
                // What still fades can go the other way, and is gone at the beginning of a control step.
                let step = self.case.session.step().samples() as u64;
                if last_over <= self.sample(sent.at) / step * step {
                    assert_eq!(known, sent.renewed, "{edit:?}");
                }
                exchanged = sent.renewed;
                self.graphs.push(Known {
                    first: self.sample(time).max(last_edit),
                    asked: self.sample(time),
                    applies: self.step_of(sent.at),
                    over: self.sample(sent.ends).max(last_over),
                    number: Some(sent.number),
                    graph: without_groups(&graph),
                    grouped: graph,
                });
                Ok(())
            }
            message => send_message(&mut self.control, time, message),
        };
        if let Err(error) = accepted {
            // Only because what it is for is not there.
            let is_right = |graph: &Graph| match &error {
                SendError::NoNode(id) => !graph.nodes.contains_key(id),
                SendError::NoEdge(id) => !graph.edges.contains_key(id),
                SendError::Value { .. } | SendError::NoNotes(_) => {
                    can_take(graph, what, &self.case.session) == Some(false)
                }
                _ => false,
            };
            assert!(is_right(self.graph_at(time)), "{error}: {what:?}");
            return;
        }
        let is_edit = matches!(what, What::Edit(_));
        self.sent.push(Sent {
            time,
            arrives: if is_edit {
                self.next_step()
            } else {
                self.arrives(time)
            },
            what: what.clone(),
            renewed: exchanged,
        });
    }

    fn withdraw(&mut self, withdrawal: &Withdrawal) {
        let step = self.case.session.step().samples();
        let from = Flicks::from_sample((self.next_step() * step) as u64, self.case.session.rate());
        let from = from + Flicks::new(withdrawal.after);
        if withdrawal.kind == Taken::Edits {
            // The nodes of one that applies in the next control step are there already.
            self.withdraw_edits(from + Flicks::from_sample(step as u64, self.case.session.rate()));
            return;
        }
        let graph = self.graph_at(from);
        let nodes: Vec<_> = graph.nodes.keys().copied().collect();
        let edges: Vec<_> = graph.edges.keys().copied().collect();
        let parameters = ["level", "pitch", "depth", "height", "wide"];
        let node = (!nodes.is_empty()).then(|| *withdrawal.place.get(&nodes));
        let edge = (!edges.is_empty()).then(|| *withdrawal.place.get(&edges));
        let name = *withdrawal.place.get(&parameters);
        let (what, selection) = match (withdrawal.kind, node, edge) {
            (Taken::Node, Some(id), _) => (Stopped::Node(id), Selection::Node(id)),
            (Taken::Parameter, Some(node), _) => (
                Stopped::Parameter(node, name.to_owned()),
                Selection::Parameter {
                    node,
                    name,
                    place: 0,
                },
            ),
            (Taken::Gain, _, Some(id)) => (Stopped::Gain(id), Selection::Gain(id)),
            _ => (Stopped::Everything, Selection::Everything),
        };
        self.control
            .withdraw(selection, from)
            .expect("there is room");
        let is_taken = |sent: &Sent| sent.time >= from && what.has(&sent.what);
        let (taken, rest) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(is_taken);
        self.sent = rest;
        self.sent.push(Sent {
            time: from,
            arrives: self.next_step(),
            what: What::Stop(what),
            renewed: Vec::new(),
        });
        let taken: Vec<Sent> = taken;
        for sent in taken {
            self.send(sent.time, &sent.what);
        }
    }

    /// Takes back all edits from a time on, and sends them again.
    fn withdraw_edits(&mut self, from: Flicks) {
        let sample = self.sample(from);
        let first = self.graphs.iter().find(|known| known.first >= sample);
        let Some(number) = first.and_then(|known| known.number) else {
            return;
        };
        self.control.withdraw_edits(number).expect("there is room");
        self.compute(0);
        let conditions = self.control.take_conditions();
        let is_answer = |condition: &Condition| match condition {
            Condition::EditsWithdrawn { from, applied, .. } => *from == number && applied.is_none(),
            _ => false,
        };
        assert!(conditions.iter().any(is_answer), "{conditions:?}");
        self.device.conditions.extend(conditions);
        self.graphs.retain(|known| known.first < sample);
        let rate = self.case.session.rate();
        let is_taken =
            |sent: &Sent| matches!(sent.what, What::Edit(_)) && sent.time.sample(rate) >= sample;
        let (taken, rest) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(is_taken);
        self.sent = rest;
        let taken: Vec<Sent> = taken;
        for sent in taken {
            self.send(sent.time, &sent.what);
        }
    }

    fn finish(mut self) -> (Option<(Sounds<S>, u64)>, Vec<Sent>) {
        self.device
            .conditions
            .extend(self.control.take_conditions());
        let (mut lost, mut is_beyond) = (0, false);
        let step = self.case.session.step().samples() as u64;
        let is_early = |number: &EditNumber| {
            let mut graphs = self.graphs.iter();
            graphs.any(|known| known.number == Some(*number) && known.asked < step)
        };
        let is_late = self
            .case
            .planned
            .iter()
            .any(|planned| planned.late.is_some());
        for condition in &self.device.conditions {
            match condition {
                Condition::NotFound { count, .. } => lost += count,
                // Before the first control step there is none in which its nodes could run.
                Condition::Late {
                    to: Recipient::Edit(number),
                    ..
                } if is_early(number) => {}
                Condition::Late { .. } => assert!(is_late, "{condition:?}"),
                Condition::NotANumber { .. } => is_beyond = true,
                Condition::NotesDropped { .. } => panic!("{condition:?}"),
                _ => {}
            }
        }
        // Everything comes back when an edit is over.
        let heard = (!is_beyond).then_some((self.device.sinks, lost));
        (heard, self.sent)
    }
}

fn send_message<S: Sample>(
    control: &mut ControlSide<S>,
    time: Flicks,
    message: &What,
) -> Result<(), SendError> {
    match message {
        What::Note(id, action) => control.send_note(*id, time, *action),
        What::Value(id, name, value) => control.send_value_by_name(*id, name, 0, time, value),
        What::Curve(id, name, curve) => control.send_curve_by_name(*id, name, 0, curve),
        What::Gain(id, value) => control.send_gain(*id, time, value.clone()),
        What::GainCurve(id, curve) => control.send_gain_curve(*id, curve),
        What::Transport(transport) => control.send_transport(*transport),
        What::Edit(_) | What::Stop(_) => panic!("it is no message: {message:?}"),
    }
}

/// The call that an application makes from its audio thread. The real-time sanitizer, where it is built
/// in, ends the program when anything in here could wait.
#[cfg_attr(tonemill_sanitizer, sanitize(realtime = "nonblocking"))]
fn compute_in_real_time<S: Sample>(
    audio: &mut AudioSide<S>,
    frames: usize,
    device: &mut impl AudioIo<S>,
) {
    audio.compute(frames, device);
}

/// Makes one call of the audio side, which must not allocate or free anything.
fn compute(call: impl FnOnce()) {
    // The counter has to come to its end after a panic too, of which there are many while a failure
    // is made smaller.
    let mut done = Ok(());
    let used = allocation_counter::measure(|| {
        done = catch_unwind(AssertUnwindSafe(call));
    });
    done.unwrap_or_else(|panic| resume_unwind(panic));
    // `free` is counted by neither of the others if as much was taken.
    assert_eq!((used.count_total, used.count_current), (0, 0));
}

/// An edit that is sent for a time as soon as so many samples have been heard.
#[derive(Debug, Clone)]
struct Late<'a> {
    after: usize,
    time: Flicks,
    edit: &'a Edit,
}

/// An application that sends edits while the audio side computes, as from another thread.
struct Meanwhile<'a> {
    device: Device<f32>,
    control: ControlSide<f32>,
    waiting: VecDeque<Late<'a>>,
    sent: Vec<Accepted<'a>>,
}

/// An edit that the core has accepted.
#[derive(Clone)]
struct Accepted<'a> {
    number: EditNumber,
    edit: &'a Edit,
    /// The sample at which it has applied. That for which it was planned as long as it has not.
    applied: u64,
    /// When its fades begin and end, from the time for which it was planned on.
    fades: [Flicks; 2],
    /// The nodes that it exchanges without naming them.
    renewed: Vec<NodeId>,
}

impl<'a> Meanwhile<'a> {
    fn send_due(&mut self, heard: usize) {
        let is_due = |late: &Late<'_>| late.after <= heard;
        while self.waiting.front().is_some_and(is_due) {
            let late = self.waiting.pop_front().expect("it is there");
            let prepared = self.control.preparer().expect("nothing is withdrawn");
            // One that does not fit is left out, and so may be others that build on it.
            let Ok(prepared) = prepared.prepare(late.edit.clone()) else {
                continue;
            };
            let sent = self.control.send_edit(prepared, late.time);
            let sent = sent.expect("in order, and not too many");
            let sample = sent.at.sample(self.control.session().rate());
            self.sent.push(Accepted {
                number: sent.number,
                edit: late.edit,
                applied: sample,
                fades: [sent.begins - sent.at, sent.ends - sent.at],
                renewed: sent.renewed,
            });
        }
        let conditions = self.control.take_conditions();
        self.device.conditions.extend(conditions);
    }

    /// The edits that have applied.
    fn applied(&self) -> Vec<Accepted<'a>> {
        let rate = self.control.session().rate();
        let applied = self.sent.iter().filter_map(|sent| {
            let mut conditions = self.device.conditions.iter();
            let applied = conditions.find_map(|condition| match condition {
                Condition::EditApplied { edit, at, .. } if *edit == sent.number => {
                    Some(at.sample(rate))
                }
                _ => None,
            })?;
            Some(Accepted {
                applied,
                ..sent.clone()
            })
        });
        applied.collect()
    }
}

impl AudioIo<f32> for Meanwhile<'_> {
    fn read(&mut self, source: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        self.device.read(source, first, sound)
    }

    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, f32>) {
        let heard = self.device.first + first + sound.frames();
        self.device.write(sink, first, sound);
        allocation_counter::opt_out(|| self.send_due(heard));
    }
}

/// The nodes whose layouts an edit changes, although it does not name them.
fn renewed(edit: &Edit, before: &Graph, after: &Graph) -> Vec<NodeId> {
    let is_named = |id: &NodeId| {
        edit.changes.iter().any(|change| match change {
            Change::AddNode { id: own, .. }
            | Change::ReplaceNode { id: own, .. }
            | Change::ChangeSettings { id: own, .. }
            | Change::ClearNode { id: own } => own == id,
            _ => false,
        })
    };
    let (before, after) = (before.all_nodes(), after.all_nodes().into_iter());
    let changed = after.filter(|(id, node)| !is_named(id) && before[id].layouts != node.layouts);
    changed.map(|(id, _)| id).collect()
}

/// A stretch of sound that came for a sink.
struct Part {
    sink: NodeId,
    first: usize,
    frames: usize,
    channels: usize,
}

/// What an application with a sound card does, which here has all of its sound in memory.
struct Device<S> {
    /// The first sample of the present call.
    first: usize,
    sinks: Sounds<S>,
    /// What the present call has given to sinks, and its samples, one channel after the other.
    came: Vec<Part>,
    came_samples: Vec<S>,
    conditions: Vec<Condition>,
    /// How many there are.
    samples: usize,
    /// Whether its sources have only short sounds, and nothing in between.
    is_quiet: bool,
}

impl<S: Sample> Device<S> {
    fn new(samples: usize, is_quiet: bool) -> Self {
        Self {
            first: 0,
            sinks: BTreeMap::new(),
            came: Vec::new(),
            came_samples: Vec::new(),
            conditions: Vec::new(),
            samples,
            is_quiet,
        }
    }

    /// Takes the memory for what comes in the next call, where taking any would be a fault.
    fn make_room(&mut self, frames: usize) {
        // More than a few sinks can give, of eight channels at most, even sample by sample.
        self.came.reserve(16 * frames);
        self.came_samples.reserve(128 * frames);
    }

    fn keep_what_came(&mut self) {
        let mut samples = self.came_samples.iter();
        for part in &self.came {
            let channels = self.sinks.entry((part.sink, part.channels)).or_default();
            channels.resize_with(part.channels, || vec![S::ZERO; self.samples]);
            for all in channels {
                let sums = &mut all[part.first..][..part.frames];
                for (sum, sample) in sums.iter_mut().zip(&mut samples) {
                    *sum += *sample;
                }
            }
        }
        self.came.clear();
        self.came_samples.clear();
    }
}

impl<S: Sample> AudioIo<S> for Device<S> {
    fn read(&mut self, source: NodeId, first: usize, sound: &mut AudioMut<'_, S>) -> usize {
        let first = (self.first + first) as u64;
        if self.is_quiet {
            // One of 11 parts of the time.
            if (first / 700 + source.get()) % 11 > 0 {
                return 0;
            }
            for (channel, samples) in sound.channels_mut().enumerate() {
                for (sample, at) in samples.iter_mut().zip(first..) {
                    *sample = S::from_f64(sound_of_source(source, channel, at % SOURCE));
                }
            }
            return sound.frames();
        }
        let is_silent = first >= SOURCE + MISSED;
        for (channel, samples) in sound.channels_mut().enumerate() {
            for (sample, at) in samples.iter_mut().zip(first..) {
                // What lies behind the end is not to be heard.
                let is_missed = !is_silent && at >= SOURCE;
                let value = if is_missed {
                    99.0
                } else {
                    sound_of_source(source, channel, at)
                };
                *sample = S::from_f64(value);
            }
        }
        if is_silent {
            return sound.frames();
        }
        usize::try_from(SOURCE.saturating_sub(first)).expect("a short sound")
    }

    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, S>) {
        self.came.push(Part {
            sink,
            first: self.first + first,
            frames: sound.frames(),
            channels: sound.channels().len(),
        });
        for samples in sound.channels() {
            self.came_samples.extend_from_slice(samples);
        }
    }
}

fn sound_of_source(id: NodeId, channel: usize, sample: u64) -> f64 {
    if sample >= SOURCE {
        return 0.0;
    }
    let place = (id.get() % 100 + channel as u64 * 7 + sample * 13) % 101;
    f64::from(u32::try_from(place).expect("below 101")) / 101.0 - 0.5
}

/// A core begins with music that stands still.
pub(crate) fn at_the_start(rate: SampleRate) -> Transport {
    let tempo = Tempo::from_bpm(120).expect("not 0");
    Transport::new(rate, tempo, Meter::new(4, 4).expect("not 0"))
}

/// A number from -1 to 1 as a value in the range of a parameter.
fn within(kind: &Kind, value: f64) -> Value {
    match kind {
        Kind::Switch => Value::Switch(value > 0.0),
        kind => {
            let number = one_number(kind, value).expect("no simple node has others");
            Value::Number {
                number: in_range(number, value),
                unit: number.unit,
            }
        }
    }
}

/// One of the units in which a value can be sent, which follows from the value.
fn one_number(kind: &Kind, value: f64) -> Option<&Number> {
    let numbers: Vec<_> = kind.numbers().collect();
    let is_last = (value * 8.0).rem_euclid(2.0) < 1.0;
    let one = if is_last {
        numbers.last()
    } else {
        numbers.first()
    };
    one.copied()
}

fn in_range(number: &Number, value: f64) -> f64 {
    let half = (number.high - number.low) / 2.0;
    number.low + half + half * value
}

/// What only one edge can have.
fn place_of(edge: &Edge) -> (&End, u32) {
    match &edge.to {
        Target::Input { end, number } => (end, *number),
        Target::Parameter { end, place, .. } => (end, *place),
    }
}

/// Everything of a node to which an edge can lead, with the signals that fit. An input that repeats
/// is there three times.
fn targets((id, node): &(NodeId, NodeDescription)) -> Vec<(Target, Vec<Signal>)> {
    let mut targets = Vec::new();
    for input in node.inputs() {
        let signals = vec![input.signal];
        for number in 0..if input.repeats { 3 } else { 1 } {
            let end = End::new(*id, input.name.clone());
            targets.push((Target::Input { end, number }, signals.clone()));
        }
    }
    for parameter in node.parameters() {
        let numbers = || parameter.kind().numbers();
        if let Some(number) = numbers().next() {
            let end = End::new(*id, parameter.name());
            let moves = [Signal::Cv(number.moved_by), Signal::Cv(Unit::Plain)];
            let replaces = numbers().map(|number| Signal::Cv(number.unit));
            // The nodes before it decide which of them is possible.
            let mut ways = [
                (CvAction::Moves, moves.to_vec()),
                (CvAction::Replaces, replaces.collect()),
            ];
            // The first one that is possible takes the place.
            if id.get() % 2 == 0 {
                ways.reverse();
            }
            targets.extend(ways.map(|(action, signals)| {
                let end = end.clone();
                (
                    Target::Parameter {
                        end,
                        place: 0,
                        action,
                    },
                    signals,
                )
            }));
        }
    }
    targets
}

fn is_loop_delay(type_name: &str) -> bool {
    [loop_delay::NAME, loop_delay::CV_NAME].contains(&type_name)
}

/// Whether an edge leads to a loop delay.
fn leads_around(graph: &Graph, edge: &Edge) -> bool {
    let is_reader = |(id, node): (&NodeId, &NodeSpec)| {
        edge.to.end().of == (*id).into() && is_loop_delay(&node.type_name)
    };
    graph.nodes.iter().any(is_reader)
}

/// The outputs of these nodes that carry one of these signals.
fn outputs(nodes: &[(NodeId, NodeDescription)], signals: &[Signal]) -> Vec<End> {
    let all = nodes.iter().flat_map(|(id, node)| {
        let outputs = node
            .outputs()
            .filter(|output| signals.contains(&output.signal));
        outputs.map(|output| End::new(*id, output.name.clone()))
    });
    // Only the last ones, so that long paths come about.
    let mut all: Vec<_> = all.collect();
    all.split_off(all.len().saturating_sub(5))
}

/// A node of a type with all that the type asks for, and what it has.
fn node_spec(
    kind: &str,
    chosen: &Chosen,
    value: f64,
    session: &Session,
) -> (NodeSpec, NodeDescription) {
    let types = registry::<f32>();
    let mut spec = NodeSpec::new(kind);
    let settings = types.settings(kind).expect("it is registered");
    if settings.get(simple::LAYOUT.name()).is_some() {
        spec = spec.with_setting(simple::LAYOUT, chosen.layout.clone());
    }
    if settings.get(simple::SUPPORTS.name()).is_some() {
        spec = spec.with_setting(simple::SUPPORTS, chosen.supported);
    }
    if settings.get(simple::CARRIES.name()).is_some() {
        spec = spec.with_setting(simple::CARRIES, chosen.carried);
    }
    if settings.get(simple::BY.name()).is_some() {
        spec = spec.with_setting(simple::BY, chosen.by);
    }
    if is_loop_delay(kind) {
        let least = if kind == loop_delay::CV_NAME {
            u32::try_from(session.step().samples()).expect("a few")
        } else {
            1
        };
        spec = spec.with_setting(loop_delay::LENGTH, chosen.length.max(least));
    }
    if kind == loop_delay::CV_NAME {
        spec = spec.with_setting(loop_delay::UNIT, chosen.carried.unit());
    }
    let description = types.describe(kind, &spec.settings, session);
    let description = description.expect("the type is right");
    for parameter in description.parameters() {
        let value = within(parameter.kind(), value);
        spec.values.insert_by_name(parameter.name(), 0, value);
    }
    (spec, description)
}

type Described = Vec<(NodeId, NodeDescription)>;

fn ratio(number: f64) -> Value {
    Value::Number {
        number,
        unit: Unit::Ratio,
    }
}

/// The nodes to which one leads, by whatever way, and itself.
fn reached(graph: &Graph, from: NodeId) -> BTreeSet<NodeId> {
    let mut reached = BTreeSet::from([from]);
    loop {
        let edges = graph.edges.values();
        let next = edges.filter(|edge| reached.iter().any(|id| edge.from.of == (*id).into()));
        let next: Vec<_> = next.map(|edge| edge.to.end().of).collect();
        let nodes = graph.nodes.keys();
        let next = nodes.filter(|id| next.contains(&(**id).into()));
        let all: BTreeSet<_> = next.copied().chain(reached.clone()).collect();
        if all == reached {
            return reached;
        }
        reached = all;
    }
}

/// Puts as many loop delays on a loop as there are picks for. By chance alone it would be few.
fn close_loops<'a>(
    graph: &mut Graph,
    nodes: &Described,
    picks: impl Iterator<Item = &'a (u64, Option<Index>, u32, f64)>,
    session: &Session,
) {
    let types = registry::<f32>();
    let is_delay = |id: &NodeId| is_loop_delay(&graph.nodes[id].type_name);
    let delays: Vec<_> = nodes.iter().filter(|(id, _)| is_delay(id)).collect();
    for (delay, (id, output, _, gain)) in delays.into_iter().zip(picks) {
        let edge = output.and_then(|output| edge_back(nodes, delay, output, graph));
        let Some(mut edge) = edge else { continue };
        edge.gain = ratio(gain * AROUND);
        let to = place_of(&edge);
        let present = graph.edges.iter().find(|(_, own)| place_of(own) == to);
        let present = present.map(|(id, own)| (*id, own.clone()));
        if let Some((id, _)) = &present {
            graph.edges.remove(id);
        }
        let id = EdgeId::new(*id);
        graph.edges.insert(id, edge);
        if let Err(refusals) = graph.check(&types, session) {
            check_layouts(&refusals, graph, session);
            graph.edges.remove(&id);
            graph.edges.extend(present);
        }
    }
}

/// An edge to a loop delay from one of those to which it leads.
fn edge_back(
    nodes: &Described,
    (id, delay): &(NodeId, NodeDescription),
    place: Index,
    graph: &Graph,
) -> Option<Edge> {
    let reached = reached(graph, *id);
    let mut outputs = all_outputs(nodes);
    let input = delay.inputs().next()?;
    outputs.retain(|(end, signal)| {
        let is_own = end.of == (*id).into();
        *signal == input.signal && !is_own && reached.iter().any(|id| end.of == (*id).into())
    });
    let (from, _) = pick(place, &outputs)?;
    let to = End::new(*id, input.name.clone());
    Some(Edge::new(from, Target::Input { end: to, number: 0 }))
}

fn describe(graph: &Graph, session: &Session) -> Described {
    let types = registry::<f32>();
    let nodes = graph.nodes.iter().map(|(&id, spec)| {
        let description = types.describe(&spec.type_name, &spec.settings, session);
        (id, description.expect("the graph makes sense"))
    });
    nodes.collect()
}

fn pick<T: Clone>(place: Index, all: &[T]) -> Option<T> {
    (!all.is_empty()).then(|| place.get(all).clone())
}

/// An edge that nothing else is in the way of, from an output to one of these nodes.
fn edge_to(from: &(End, Signal), readers: &Described, place: Index, graph: &Graph) -> Option<Edge> {
    let targets = readers.iter().flat_map(targets);
    let fitting = targets.filter(|(_, signals)| signals.contains(&from.1));
    let edges = fitting.map(|(target, _)| Edge::new(from.0.clone(), target));
    let is_free = |edge: &Edge| {
        graph
            .edges
            .values()
            .all(|other| place_of(other) != place_of(edge))
    };
    pick(place, &edges.filter(is_free).collect::<Vec<_>>())
}

fn all_outputs(nodes: &Described) -> Vec<(End, Signal)> {
    let outputs = nodes.iter().flat_map(|(id, node)| {
        let outputs = node.outputs();
        outputs.map(|output| (End::new(*id, output.name.clone()), output.signal))
    });
    outputs.collect()
}

/// The changes for one step of an edit. They can make a graph that the core refuses.
#[expect(clippy::too_many_lines, reason = "one case for each kind of step")]
fn changes(step: &Step, graph: &Graph, session: &Session) -> Option<Vec<Change>> {
    let [first, second] = step.places;
    let nodes = describe(graph, session);
    let ids: Vec<_> = graph.nodes.keys().copied().collect();
    let edges: Vec<_> = graph
        .edges
        .iter()
        .map(|(id, edge)| (*id, edge.clone()))
        .collect();
    let (kind, chosen, value) = &step.node;
    let with_gain = |mut edge: Edge, nodes: &Described| {
        let is_new = edge.to.end().of == NodeId::new(step.id).into();
        let is_around = if is_new {
            is_loop_delay(kind)
        } else {
            leads_around(graph, &edge)
        };
        edge.gain = Value::Number {
            number: if is_around {
                step.gain * AROUND
            } else {
                step.gain
            },
            unit: unit_of_gain(&edge, nodes),
        };
        edge
    };
    let id = NodeId::new(step.id);
    let another = |id: &NodeId| {
        let kind = &graph.nodes[id].type_name;
        node_spec(kind, chosen, *value, session).0
    };
    let changes = match step.kind {
        StepKind::AddNode => {
            let (node, description) = node_spec(kind, chosen, *value, session);
            let own = vec![(id, description)];
            let mut changes = vec![Change::AddNode {
                id,
                node,
                group: None,
            }];
            let all: Described = nodes.iter().chain(&own).cloned().collect();
            let to = pick(first, &all_outputs(&nodes));
            let to = to.and_then(|from| edge_to(&from, &own, second, graph));
            let from = pick(second, &all_outputs(&own));
            let from = from.and_then(|from| edge_to(&from, &nodes, first, graph));
            for (edge, number) in to.into_iter().chain(from).zip(1..) {
                changes.push(Change::AddEdge {
                    id: EdgeId::new(step.id.wrapping_add(number)),
                    edge: with_gain(edge, &all),
                    group: None,
                });
            }
            changes
        }
        StepKind::ReplaceNode => {
            let id = pick(first, &ids)?;
            let node = another(&id);
            vec![Change::ReplaceNode { id, node }]
        }
        StepKind::ChangeSettings => {
            let id = pick(first, &ids)?;
            let settings = another(&id).settings;
            vec![Change::ChangeSettings { id, settings }]
        }
        StepKind::ClearNode => vec![Change::ClearNode {
            id: pick(first, &ids)?,
        }],
        StepKind::RemoveNode => vec![Change::RemoveNode {
            id: pick(first, &ids)?,
        }],
        StepKind::AddEdge => {
            let from = pick(first, &all_outputs(&nodes))?;
            let edge = edge_to(&from, &nodes, second, graph)?;
            vec![Change::AddEdge {
                id: EdgeId::new(step.id),
                edge: with_gain(edge, &nodes),
                group: None,
            }]
        }
        StepKind::ReplaceEdge => {
            let (id, mut edge) = pick(first, &edges)?;
            let own = targets(
                nodes
                    .iter()
                    .find(|(id, _)| edge.to.end().of == (*id).into())?,
            );
            let is_own = |(target, _): &&(Target, Vec<Signal>)| match (target, &edge.to) {
                (Target::Input { end, .. }, Target::Input { end: own, .. }) => end == own,
                (target, own) => target == own,
            };
            let signals = own.iter().find(is_own)?.1.clone();
            let mut from = all_outputs(&nodes);
            from.retain(|(end, signal)| signals.contains(signal) && *end != edge.from);
            edge.from = pick(second, &from)?.0;
            let edge = with_gain(edge, &nodes);
            vec![Change::ReplaceEdge { id, edge }]
        }
        StepKind::AddLoop => {
            // For sound or for CV, whatever the first one gives.
            let mut outputs = all_outputs(&nodes);
            outputs.retain(|(_, signal)| *signal != Signal::Notes);
            let (from, signal) = pick(first, &outputs)?;
            let (kind, input, output) = match signal {
                Signal::Audio => (loop_delay::NAME, "in", "out"),
                _ => (loop_delay::CV_NAME, "cv", "cv out"),
            };
            let (mut node, _) = node_spec(kind, chosen, *value, session);
            if let Signal::Cv(unit) = signal {
                node = node.with_setting(loop_delay::UNIT, unit);
            }
            let before = |(own, _): &&(NodeId, NodeDescription)| {
                let reached = reached(graph, *own);
                reached.iter().any(|id| from.of == (*id).into())
            };
            let before: Described = nodes.iter().filter(before).cloned().collect();
            let back = edge_to(&(End::new(id, output), signal), &before, second, graph)?;
            let mut own = nodes.clone();
            let types = registry::<f32>();
            let description = types.describe(kind, &node.settings, session);
            own.push((id, description.expect("the type is right")));
            let to = Target::Input {
                end: End::new(id, input),
                number: 0,
            };
            let mut into = Edge::new(from, to);
            into.gain = ratio(step.gain * AROUND);
            vec![
                Change::AddNode {
                    id,
                    node,
                    group: None,
                },
                Change::AddEdge {
                    id: EdgeId::new(step.id.wrapping_add(1)),
                    edge: into,
                    group: None,
                },
                Change::AddEdge {
                    id: EdgeId::new(step.id.wrapping_add(2)),
                    edge: with_gain(back, &own),
                    group: None,
                },
            ]
        }
        StepKind::RemoveEdge => vec![Change::RemoveEdge {
            id: pick(first, &edges)?.0,
        }],
        StepKind::Swap => {
            let outputs = all_outputs(&nodes);
            // The first output of a node that gives sound, notes, or CV in any unit.
            let gives = |end: &End, kind: Signal| {
                let first = outputs.iter().find(|(output, signal)| {
                    let is_it = match signal {
                        Signal::Cv(_) => matches!(kind, Signal::Cv(_)),
                        signal => *signal == kind,
                    };
                    output.of == end.of && is_it
                });
                first.map(|(output, _)| output.clone())
            };
            let kind_of = |edge: &Edge| {
                let is_it = |kind: &Signal| gives(&edge.from, *kind).as_ref() == Some(&edge.from);
                let kinds = [Signal::Audio, Signal::Notes, Signal::Cv(Unit::Plain)];
                kinds.into_iter().find(is_it)
            };
            // Each edge between two nodes that both have some to give, and one that leads there.
            let pairs = edges.iter().filter_map(|(id, edge)| {
                let kind = kind_of(edge)?;
                let end = gives(edge.to.end(), kind)?;
                let before = edges.iter().find(|(_, other)| {
                    other.to.end().of == edge.from.of && kind_of(other) == Some(kind)
                })?;
                Some((*id, edge.clone(), before.clone(), end))
            });
            let (id, mut edge, (before_id, mut before), end) =
                pick(first, &pairs.collect::<Vec<_>>())?;
            let others = edges.iter().filter(|(_, other)| other.from == end);
            let mut changes: Vec<_> = others
                .map(|(id, other)| {
                    let mut other = other.clone();
                    other.from = edge.from.clone();
                    (*id, other)
                })
                .collect();
            std::mem::swap(&mut edge.from, &mut before.from);
            before.from = end;
            changes.extend([(id, edge), (before_id, before)]);
            let changes = changes.into_iter();
            changes
                .map(|(id, edge)| Change::ReplaceEdge { id, edge })
                .collect()
        }
    };
    Some(changes)
}

/// The kind of an end, with the names that a group gives to those of this kind.
type Names = (EndKind, fn(&mut Group) -> &mut BTreeMap<String, End>);
const NAMES: [Names; 3] = [
    (EndKind::Input, |group| &mut group.inputs),
    (EndKind::Output, |group| &mut group.outputs),
    (EndKind::Parameter, |group| &mut group.parameters),
];

/// Every second edge leads through the names of the groups that hold its nodes, if they have some.
fn through_names(id: EdgeId, mut edge: Edge, graph: &Graph) -> Edge {
    let to = match &mut edge.to {
        Target::Input { end, .. } => (end, EndKind::Input),
        Target::Parameter { end, .. } => (end, EndKind::Parameter),
    };
    for (own, kind) in [(&mut edge.from, EndKind::Output), to] {
        let named = graph.all_groups().into_iter().find_map(|(id, group)| {
            let mut group = group.clone();
            let (_, names) = NAMES.iter().find(|(other, _)| *other == kind)?;
            let (name, _) = names(&mut group).iter().find(|(_, end)| *end == own)?;
            Some(End::new(id, name.clone()))
        });
        *own = named.filter(|_| id.get() % 2 == 0).unwrap_or(own.clone());
    }
    edge
}

fn names_of(groups: impl IntoIterator<Item = (GroupId, Group)>) -> impl Iterator<Item = Change> {
    groups.into_iter().map(|(id, group)| Change::ChangeNames {
        id,
        inputs: group.inputs,
        outputs: group.outputs,
        parameters: group.parameters,
    })
}

/// These come into another group or out of all. The ends of nodes get names there, and the edges at them
/// lead through these names or not.
fn regrouped(
    (moved, to): (&[Index], Index),
    new: GroupId,
    graph: &Graph,
    session: &Session,
) -> Option<Vec<Change>> {
    let nodes = || graph.all_nodes().into_keys().map(Id::Node);
    let edges = graph.all_edges().into_keys().map(Id::Edge);
    let groups = graph.all_groups().into_keys().map(Id::Group);
    // Mostly nodes.
    let all = nodes().chain(nodes()).chain(edges).chain(groups);
    let all: Vec<_> = all.collect();
    let moved = moved.iter().filter_map(|place| pick(*place, &all));
    let moved: BTreeSet<_> = moved.collect();
    let groups = graph.all_groups().into_iter();
    let mut groups: BTreeMap<_, _> = groups.map(|(id, group)| (id, group.clone())).collect();
    let known = groups.keys().copied().map(Some);
    let to = pick(to, &known.chain([None, Some(new)]).collect::<Vec<_>>())?;
    let mut changes = Vec::new();
    if to == Some(new) {
        let group = Group::default();
        groups.insert(new, group.clone());
        changes.push(Change::AddGroup {
            id: new,
            group,
            parent: None,
        });
    }
    changes.extend(moved.iter().map(|&id| Change::Move { id, group: to }));

    let direct = without_groups(graph);
    let mut nodes = describe(&direct, session);
    nodes.retain(|(id, _)| moved.contains(&Id::Node(*id)));
    let is_at = |end: &End| nodes.iter().any(|(id, _)| end.of == (*id).into());
    for group in groups.values_mut() {
        for (_, names) in NAMES {
            names(group).retain(|_, end| !is_at(end));
        }
    }
    if let Some(group) = to.and_then(|to| groups.get_mut(&to)) {
        for (id, node) in &nodes {
            let name = |end: &str| (format!("{end} of {id}"), End::new(*id, end));
            let inputs = node.inputs().map(|input| name(&input.name));
            group.inputs.extend(inputs);
            let outputs = node.outputs().map(|output| name(&output.name));
            group.outputs.extend(outputs);
            let parameters = node.parameters().iter();
            let parameters = parameters.map(|parameter| name(parameter.name()));
            group.parameters.extend(parameters);
        }
    }
    let mut others = groups.clone();
    let before = graph.all_groups();
    others.retain(|id, group| before.get(id) != Some(&&*group));
    changes.extend(names_of(others));

    // What the edges find in the new groups.
    let mut named = Graph::default();
    named.groups.extend(groups);
    let edges = direct.edges.into_iter();
    let edges = edges.filter(|(_, edge)| is_at(&edge.from) || is_at(edge.to.end()));
    let edges = edges.map(|(id, edge)| (id, through_names(id, edge, &named)));
    let before = graph.all_edges();
    let edges = edges.filter(|(id, edge)| before[id] != edge);
    changes.extend(edges.map(|(id, edge)| Change::ReplaceEdge { id, edge }));
    Some(changes)
}

/// Two names of a group for the same end of two nodes change places, and with them what leads through
/// them.
fn renamed(which: Index, graph: &Graph) -> Option<Vec<Change>> {
    let mut swapped = Vec::new();
    for (id, group) in graph.all_groups() {
        for (_, names) in NAMES {
            let own: Vec<_> = names(&mut group.clone()).clone().into_iter().collect();
            for (place, (name, end)) in own.iter().enumerate() {
                let others = own[place + 1..].iter();
                for (other, other_end) in others.filter(|(_, other)| other.name == end.name) {
                    let mut group = group.clone();
                    names(&mut group).insert(name.clone(), other_end.clone());
                    names(&mut group).insert(other.clone(), end.clone());
                    swapped.push((id, group));
                }
            }
        }
    }
    let swapped = pick(which, &swapped)?;
    Some(names_of([swapped]).collect())
}

/// The edges on loops through a node.
fn around(graph: &Graph, id: NodeId) -> Vec<EdgeId> {
    let after = reached(graph, id);
    let is_on_it = |edge: &Edge| {
        let from = after.iter().any(|own| edge.from.of == (*own).into());
        let to = after.iter().find(|own| edge.to.end().of == (**own).into());
        from && to.is_some_and(|to| reached(graph, *to).contains(&id))
    };
    let edges = graph.edges.iter().filter(|(_, edge)| is_on_it(edge));
    edges.map(|(id, _)| *id).collect()
}

/// Takes an edge out of a loop.
fn open(place: Index, which: Index, graph: &Graph) -> Option<Vec<Change>> {
    let nodes = graph.nodes.iter();
    let delays = nodes.filter(|(_, node)| is_loop_delay(&node.type_name));
    let loops = delays.map(|(id, _)| around(graph, *id));
    let loops: Vec<_> = loops.filter(|edges| !edges.is_empty()).collect();
    let id = pick(which, &pick(place, &loops)?)?;
    Some(vec![Change::RemoveEdge { id }])
}

/// Puts a node of another type where all the edges of one can stay. If they close a loop then, some of its edges go,
/// which the third argument picks.
fn retype(
    place: Index,
    (kind, chosen, value): (Index, &Chosen, f64),
    opened: Index,
    graph: &Graph,
    session: &Session,
) -> Option<Vec<Change>> {
    let nodes = describe(graph, session);
    let (delays, mut others): (Vec<_>, Vec<_>) = graph
        .nodes
        .iter()
        .partition(|(_, node)| is_loop_delay(&node.type_name));
    if !delays.is_empty() && place.index(4) > 0 {
        others = delays;
    }
    let (&id, node) = pick(place, &others)?;
    let outputs = all_outputs(&nodes);
    let fits = |own: &(NodeId, NodeDescription)| {
        let gives = all_outputs(&vec![own.clone()]);
        let hears = targets(own);
        graph.edges.values().all(|edge| {
            let signal = outputs.iter().find(|(end, _)| *end == edge.from);
            let (_, signal) = signal.expect("the graph makes sense");
            let is_heard = |(to, signals): &(Target, Vec<Signal>)| {
                to.end() == edge.to.end() && signals.contains(signal)
            };
            (edge.from.of != id.into() || gives.contains(&(edge.from.clone(), *signal)))
                && (edge.to.end().of != id.into() || hears.iter().any(is_heard))
        })
    };
    let all = EDITED.iter().filter(|name| **name != node.type_name);
    let all = all.map(|name| node_spec(name, chosen, value, session));
    let all = all.filter(|(_, description)| fits(&(id, description.clone())));
    let node = pick(kind, &all.map(|(node, _)| node).collect::<Vec<_>>())?;
    let mut changes = vec![Change::ReplaceNode { id, node }];
    loop {
        let after = attempted(graph, &changes);
        let Err(refusals) = after.check(&registry::<f32>(), session) else {
            return Some(changes);
        };
        let is_loop = |refusal: &Refusal| matches!(refusal, Refusal::LoopWithoutDelay(_));
        if !refusals.reasons().iter().any(is_loop) {
            return Some(changes);
        }
        let gone = pick(opened, &around(&after, id))?;
        changes.insert(0, Change::RemoveEdge { id: gone });
    }
}

/// If the core refused a graph for its layouts alone, the reference must find none for it either.
fn check_layouts(refusals: &Refusals, graph: &Graph, session: &Session) {
    let mut refusals = refusals.reasons().iter();
    if refusals.all(|refusal| matches!(refusal, Refusal::Layouts { .. })) {
        let found = layouts_of(graph, &describe(graph, session).into_iter().collect());
        assert_eq!(found, None, "{graph:?}");
    }
}

/// What an edit makes of a graph, whether that makes sense or not.
fn attempted(graph: &Graph, changes: &[Change]) -> Graph {
    let mut graph = graph.clone();
    for change in changes.iter().cloned() {
        match change {
            Change::AddNode { id, node, .. } | Change::ReplaceNode { id, node } => {
                graph.nodes.insert(id, node);
            }
            Change::ChangeSettings { id, settings } => {
                let node = graph.nodes.get_mut(&id);
                node.expect("it is there").settings = settings;
            }
            Change::AddEdge { id, edge, .. } | Change::ReplaceEdge { id, edge } => {
                graph.edges.insert(id, edge);
            }
            Change::RemoveNode { id } => {
                graph.nodes.remove(&id);
                let is_at = |end: &End| end.of == id.into();
                let edges = &mut graph.edges;
                edges.retain(|_, edge| !is_at(&edge.from) && !is_at(edge.to.end()));
            }
            Change::RemoveEdge { id } => {
                graph.edges.remove(&id);
            }
            Change::ClearNode { .. } => {}
            other => panic!("there are no groups, as in {other:?}"),
        }
    }
    graph
}

/// A parameter, or the gain of an edge.
type Movable = Result<(NodeId, String), EdgeId>;

/// Everything with a value that can move, and how it is described.
fn movable(graph: &Graph, nodes: &Described) -> Vec<(Movable, Kind)> {
    let mut all = Vec::new();
    for (id, node) in nodes {
        let parameters = node.parameters().iter().map(|parameter| {
            let name = parameter.name().to_owned();
            (Ok((*id, name)), parameter.kind().clone())
        });
        all.extend(parameters);
    }
    for (id, edge) in &graph.edges {
        let unit = unit_of_gain(edge, nodes);
        let most = if leads_around(graph, edge) {
            2.0 * AROUND
        } else {
            2.0
        };
        let (range, first) = (-most..=most, most / 2.0);
        let gain = Description::number_in(unit, Name("gain"), "What it does.", range, first);
        all.push((Err(*id), gain.expect("a valid range").kind().clone()));
    }
    all
}

fn value_for(to: &Movable, value: Value) -> What {
    match to {
        Ok((id, name)) => What::Value(*id, name.clone(), value),
        Err(id) => What::Gain(*id, value),
    }
}

fn curve_for(to: &Movable, curve: Curve) -> What {
    match to {
        Ok((id, name)) => What::Curve(*id, name.clone(), curve),
        Err(id) => What::GainCurve(*id, curve),
    }
}

/// The edit that moves something, and what is sent for the same around the edit: first what comes before
/// the edit if both are for the same time.
fn moved(
    (time, event): (Flicks, &Event),
    graph: &Graph,
    session: &Session,
) -> Option<(Edit, [Vec<Planned>; 2])> {
    let Happening::Move(to, around) = &event.kind else {
        return None;
    };
    let direct = without_groups(graph);
    let all = movable(&direct, &describe(&direct, session));
    let (moved, kind) = pick(event.place, &all)?;
    let change = match &moved {
        Ok((id, name)) => Change::ChangeValue {
            id: *id,
            name: name.clone(),
            place: 0,
            value: to.map(|to| within(&kind, to)),
        },
        Err(id) => Change::ChangeGain {
            id: *id,
            gain: within(&kind, to.unwrap_or(0.5)),
        },
    };
    let rate = session.rate();
    let mut sent = [vec![], vec![]];
    for own in around {
        let sample = (time.sample(rate) + own.after).saturating_sub(20);
        let back = own.back.unwrap_or(0).min(sample);
        let asked = Flicks::from_sample(sample - back, rate);
        let later = own.back.map_or(Flicks::new(0), |_| time - asked);
        let time = asked;
        let number = one_number(&kind, own.value).filter(|_| own.is_curve);
        let what = if let Some(number) = number {
            let end = time + Flicks::new(FIVE_MS);
            let point = Point::new(end, in_range(number, own.value), Shape::Linear);
            let curve = Curve::new_in(number.unit, time, [point]);
            curve_for(&moved, curve.expect("a possible curve"))
        } else {
            value_for(&moved, within(&kind, own.value))
        };
        sent[usize::from(!own.is_first)].push(Planned {
            time,
            // The edit is made to come later by as much again.
            late: event
                .late
                .filter(|_| own.back.is_some())
                .map(|late| late + back),
            back: later,
            what,
        });
    }
    Some((Edit::new([change]), sent))
}

/// What the events of a recipe are for this graph, in the order of time.
#[expect(clippy::too_many_lines, reason = "one case for each kind of event")]
fn plan(events: &[Event], graph: &Graph, session: &Session) -> Vec<Planned> {
    let rate = session.rate();
    let types = registry::<f32>();
    let sample = Flicks::from_sample(1, rate).get();
    let mut events: Vec<_> = events
        .iter()
        .map(|event| (Flicks::new(sample * event.time / 10), event))
        .collect();
    events.sort_by_key(|(time, _)| *time);

    // First all edits, as what is sent can be for something that is there only for a while.
    let mut graphs = vec![graph.clone()];
    let mut edits = Vec::new();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for (time, event) in &events {
        let planned = |edit| Planned {
            time: *time,
            late: event.late,
            back: Flicks::new(0),
            what: What::Edit(edit),
        };
        let last = graphs.len() - 1;
        let mut graph = graphs[last].clone();
        if let Some((edit, [first, second])) = moved((*time, event), &graph, session) {
            let applied = edit.apply(&mut graph, &types, session);
            applied.expect("the graph makes sense");
            edits.push(planned(edit));
            graphs.push(graph);
            before.extend(first);
            after.extend(second);
            continue;
        }
        let changes_of_groups = match &event.kind {
            Happening::Group(moved, to, id) => {
                regrouped((moved, *to), GroupId::new(*id), &graph, session)
            }
            Happening::Rename(which) => renamed(*which, &graph),
            _ => None,
        };
        let changes_of_event = match &event.kind {
            Happening::Open(which) => open(event.place, *which, &without_groups(&graph)),
            Happening::Retype(kind, chosen, value, opened) => {
                let to = (*kind, chosen, *value);
                retype(event.place, to, *opened, &without_groups(&graph), session)
            }
            _ => changes_of_groups,
        };
        let steps = match &event.kind {
            Happening::Edit(steps) => steps,
            Happening::Return(which) => {
                // Mostly the one before.
                let back = [1, 1, 1, 2, 3][which.index(5)].min(last);
                let edit = graph.edit_to(&graphs[last - back]);
                let applied = edit.apply(&mut graph, &types, session);
                applied.expect("the graph makes sense");
                assert_eq!(graph, graphs[last - back]);
                edits.push(planned(edit));
                graphs.push(graph);
                continue;
            }
            _ => {
                let Some(changes) = changes_of_event else {
                    continue;
                };
                // It can be refused, as when a group comes into itself, and is sent all the same.
                let edit = Edit::new(changes);
                if edit.apply(&mut graph, &types, session).is_ok() {
                    graphs.push(graph);
                }
                edits.push(planned(edit));
                continue;
            }
        };
        let mut edit = Edit::default();
        let mut refused = Vec::new();
        for step in steps {
            let direct = without_groups(&graph);
            let Some(mut changes) = changes(step, &direct, session) else {
                continue;
            };
            let direct = attempted(&direct, &changes);
            for change in &mut changes {
                if let Change::AddEdge { id, edge, .. } | Change::ReplaceEdge { id, edge } = change
                {
                    *edge = through_names(*id, edge.clone(), &graph);
                }
            }
            let next = Edit::new(changes);
            let mut edited = graph.clone();
            match next.apply(&mut edited, &types, session) {
                Ok(()) => {
                    edit.changes.extend(next.changes);
                    graph = edited;
                }
                Err(refusals) => {
                    check_layouts(&refusals, &direct, session);
                    refused.push(next);
                }
            }
        }
        edits.extend(refused.into_iter().take(1).map(planned));
        edits.push(planned(edit));
        graphs.push(graph);
    }

    let mut known = BTreeSet::new();
    let (mut listeners, mut values) = (Vec::new(), Vec::new());
    for graph in graphs.iter().map(without_groups) {
        let nodes = describe(&graph, session);
        let is_new = |(id, _): &&(NodeId, NodeDescription)| !known.contains(&id.get());
        for (id, node) in nodes.iter().filter(is_new) {
            if node.inputs().any(|input| input.signal == Signal::Notes) {
                listeners.push(*id);
            }
        }
        let mut new = movable(&graph, &nodes);
        new.retain(|(to, _)| {
            let id = match to {
                Ok((id, _)) => id.get(),
                Err(id) => id.get(),
            };
            !known.contains(&id)
        });
        values.extend(new);
        known.extend(graph.nodes.keys().map(|id| id.get()));
        known.extend(graph.edges.keys().map(|id| id.get()));
    }

    let mut transport = at_the_start(rate);
    let sent = events.into_iter().filter_map(|(time, event)| {
        let what = match &event.kind {
            // These are there already.
            Happening::Edit(_)
            | Happening::Return(_)
            | Happening::Group(..)
            | Happening::Rename(_)
            | Happening::Move(..)
            | Happening::Open(_)
            | Happening::Retype(..) => return None,
            Happening::Note(action) => {
                let to = (!listeners.is_empty()).then(|| *event.place.get(&listeners))?;
                What::Note(to, *action)
            }
            Happening::Value(value) => {
                let (to, kind) = (!values.is_empty()).then(|| event.place.get(&values))?;
                value_for(to, within(kind, *value))
            }
            Happening::Curve(points) => {
                let (to, kind) = (!values.is_empty()).then(|| event.place.get(&values))?;
                let number = one_number(kind, points[0].1)?;
                let mut at = time;
                let points = points.iter().map(|(distance, value, linear)| {
                    at = at + Flicks::new(*distance);
                    let shape = if *linear {
                        Shape::Linear
                    } else {
                        Shape::SShaped
                    };
                    Point::new(at, in_range(number, *value), shape)
                });
                let points: Vec<_> = points.collect();
                let curve = Curve::new_in(number.unit, time, points);
                curve_for(to, curve.expect("a possible curve"))
            }
            Happening::Transport(change) => {
                transport = match *change {
                    Turn::Start => transport.started(time),
                    Turn::Stop => transport.stopped(time),
                    Turn::Move(beat) => {
                        transport.moved_to(time, Position::from_quarter_notes(beat))
                    }
                    Turn::Tempo(bpm, over) => {
                        let tempo = |bpm| Tempo::from_bpm(bpm).expect("not 0");
                        let line = TempoLine {
                            from: tempo(120),
                            to: tempo(bpm),
                            over: Flicks::new(over),
                        };
                        transport.with_tempo(time, line)
                    }
                    Turn::Meter(beats) => {
                        let meter = Meter::new(beats, 4).expect("not 0");
                        transport.with_bars(time, Bars::from(meter))
                    }
                };
                What::Transport(transport)
            }
        };
        // The transport stays in time: when a jump that is late shows is no matter of the graph.
        let late = event.late.filter(|_| !matches!(what, What::Transport(_)));
        Some(Planned {
            time,
            late,
            back: Flicks::new(0),
            what,
        })
    });
    let sent = sent.chain(before).chain(edits).chain(after);
    let mut planned: Vec<_> = sent.collect();
    planned.sort_by_key(|planned| planned.time + planned.back);
    // An edit that is late can have an earlier time than one that has applied.
    for planned in &mut planned {
        if let (What::Edit(_), Some(late)) = (&planned.what, &mut planned.late) {
            let sample = planned.time.sample(rate);
            planned.time = Flicks::from_sample(sample.saturating_sub(*late), rate);
            *late += sample - planned.time.sample(rate);
        }
    }
    planned
}

/// Whether what something is sent to has an input or a value for it. `None` if it is not there. All
/// values are in range, as parameters with the same name have the same.
fn can_take(graph: &Graph, what: &What, session: &Session) -> Option<bool> {
    let nodes = describe(graph, session);
    let find = |id: &NodeId| {
        let node = nodes.iter().find(|(other, _)| other == id);
        node.map(|(_, node)| node)
    };
    let has_unit = |id, unit| Some(unit == unit_of_gain(graph.edges.get(id)?, &nodes));
    match what {
        What::Note(id, _) => {
            let mut inputs = find(id)?.inputs();
            Some(inputs.any(|input| input.signal == Signal::Notes))
        }
        What::Value(id, name, _) | What::Curve(id, name, _) => {
            Some(find(id)?.parameters().get(name).is_some())
        }
        What::Gain(id, Value::Number { unit, .. }) => has_unit(id, *unit),
        What::GainCurve(id, curve) => has_unit(id, curve.unit()),
        other => panic!("it is not for a node or an edge: {other:?}"),
    }
}

/// A signal without a unit that moves a parameter has a gain in the unit that moves it.
fn unit_of_gain(edge: &Edge, nodes: &[(NodeId, NodeDescription)]) -> Unit {
    let Target::Parameter {
        end,
        action: CvAction::Moves,
        ..
    } = &edge.to
    else {
        return Unit::Ratio;
    };
    let find = |end: &End| {
        let node = nodes.iter().find(|(id, _)| end.of == (*id).into());
        &node.expect("it is there").1
    };
    let mut outputs = find(&edge.from).outputs();
    let output = outputs
        .find(|output| output.name == edge.from.name)
        .expect("it is there");
    let parameter = find(end).parameters().get(&end.name);
    let mut numbers = parameter.expect("it is there").kind().numbers();
    match numbers.next() {
        Some(number) if output.signal == Signal::Cv(Unit::Plain) => number.moved_by,
        _ => Unit::Ratio,
    }
}

/// The sink, the channel and the sample at which two sounds begin to differ, with both samples. `is_same` says
/// whether two samples are the same.
type Difference<S> = (NodeId, usize, usize, S, S);

fn first_difference<S: Sample>(
    sounds: &Sounds<S>,
    expected: &Sounds<S>,
    is_same: impl Fn(f64, f64) -> bool,
) -> Option<Difference<S>> {
    assert!(sounds.keys().eq(expected.keys()));
    let channels = sounds
        .iter()
        .zip(expected.values())
        .flat_map(|((key, a), b)| {
            let channels = a.iter().zip(b).enumerate();
            channels.map(move |(channel, both)| (key.0, channel, both))
        });
    let samples = channels.flat_map(|(sink, channel, (a, b))| {
        let samples = a.iter().zip(b).enumerate();
        samples.map(move |(at, (a, b))| (sink, channel, at, *a, *b))
    });
    let differing = samples.filter(|(.., a, b)| !is_same((*a).into(), (*b).into()));
    differing.min_by_key(|(_, _, at, ..)| *at)
}

/// Compares what the sinks gave and how many messages found nobody. Both have to agree as well on
/// whether some of the sound was no number.
fn same<S: Sample>(
    heard: Option<&(Sounds<S>, u64)>,
    expected: Option<&Computed<S>>,
    story: &dyn Fn() -> String,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(heard.is_some(), expected.is_some(), "a number, {}", story());
    let (Some((sounds, lost)), Some(expected)) = (heard, expected) else {
        return Ok(());
    };
    let sinks = [sounds, &expected.sounds].map(|sounds| sounds.keys().collect::<Vec<_>>());
    prop_assert_eq!(&sinks[0], &sinks[1], "{}", story());
    let samples = expected.sounds.values().flatten().flatten();
    let levels = samples.map(|sample| Into::<f64>::into(*sample).abs());
    let loudest = levels.fold(0.0, math::max);
    // Rounding is far below that.
    let most = if expected.is_rounded {
        loudest * if size_of::<S>() == 4 { 1e-5 } else { 1e-13 }
    } else {
        0.0
    };
    let difference = first_difference(sounds, &expected.sounds, |heard, expected| {
        (heard - expected).abs() <= most
    });
    prop_assert_eq!(difference, None, "{}", story());
    prop_assert_eq!(*lost, expected.lost, "{}", story());
    Ok(())
}

/// Gains that are in range each lead to more than a sample can be: on the way into a sink, into a loop
/// delay from which nothing has come out yet, and in the sum of a node. The reference says so where the core
/// does, and neither of them as long as it is less.
#[test]
fn the_reference_knows_what_is_no_number() {
    let [from, mix, sink, wave, cv_mix, delay] = [1, 2, 3, 4, 5, 6].map(NodeId::new);
    let mono = |kind: &str| NodeSpec::new(kind).with_setting(simple::LAYOUT, Layout::mono());
    let steady = NodeSpec::new("wave").with_value(simple::DEPTH, Ratio(0.0));
    let steady = steady.with_value(simple::HEIGHT, Ratio(1.0));
    let length = u32::try_from(SAMPLES).expect("a short time");
    let long = NodeSpec::new(loop_delay::CV_NAME).with_setting(loop_delay::LENGTH, length);
    let nodes = BTreeMap::from([
        (from, mono(source::NAME)),
        (mix, NodeSpec::new("mix")),
        (sink, mono(sink::NAME)),
        (wave, steady),
        (cv_mix, NodeSpec::new("cv mix")),
        (delay, long),
    ]);
    let into_mix = Edge::new((from, simple::OUT), (mix, simple::INS.at(0)));
    let into_sink = Edge::new((mix, simple::OUT), (sink, simple::IN));
    let into_cv_mix = Edge::new((wave, simple::CV_OUT), (cv_mix, simple::CV));
    let once_more = Edge::new((wave, simple::CV_OUT), (cv_mix, simple::CVS.at(0)));
    let into_delay = Edge::new((cv_mix, simple::CV_OUT), (delay, simple::CV));
    for (last, is_number) in [(0.1, true), (8.0, false)] {
        let ways = [
            [(&into_mix, 3e38), (&into_sink, last)],
            [(&into_cv_mix, -3e38), (&into_delay, last)],
            [(&into_cv_mix, -3e38), (&once_more, -3e37 * last)],
        ];
        for ways in ways {
            let edges = ways.map(|(edge, gain)| edge.clone().with_gain(Ratio(gain)));
            let mut graph = Graph::default();
            graph.nodes.clone_from(&nodes);
            graph.edges.extend((10..).map(EdgeId::new).zip(edges));
            check_beyond(graph, vec![], !is_number);
        }
    }
}

/// The same of a new instrument that is whole from its first sample on, while what was there still goes.
#[test]
fn the_reference_knows_that_a_fade_can_lead_beyond_all_numbers() {
    let [from, sink, tone] = [1, 2, 3].map(NodeId::new);
    let mono = |kind: &str| NodeSpec::new(kind).with_setting(simple::LAYOUT, Layout::mono());
    let way = EdgeId::new(10);
    let time = Flicks::from_sample(960, SampleRate::new(48_000).expect("a valid rate"));
    let start = NoteAction::Start {
        id: NoteId(0),
        pitch: Pitch::new(60.0).expect("in range"),
        velocity: Amount::ONE,
    };
    // Alone it is less than the largest number.
    for (gain, is_beyond) in [(1e36, false), (1.15e37, true)] {
        let mut graph = Graph::default();
        graph.nodes.insert(from, mono(source::NAME));
        graph.nodes.insert(sink, mono(sink::NAME));
        let old = Edge::new((from, simple::OUT), (sink, simple::IN));
        graph.edges.insert(way, old.with_gain(Ratio(3e38)));
        let new = Edge::new((tone, simple::OUT), (sink, simple::IN));
        let edit = Edit::new([
            Change::AddNode {
                id: tone,
                node: mono("tone").with_value(simple::PITCH, Hertz(20.0)),
                group: None,
            },
            Change::ReplaceEdge {
                id: way,
                edge: new.with_gain(Ratio(gain)),
            },
        ]);
        let planned = [What::Edit(edit), What::Note(tone, start)];
        check_beyond(graph, planned.map(|what| (time, what)).into(), is_beyond);
    }
}

/// CV that takes the place of nothing slows a rate down until its cycle lasts for the largest number.
#[test]
fn the_reference_knows_a_cycle_that_never_ends() {
    let [sink, wave, swing] = [1, 2, 3].map(NodeId::new);
    let steady = NodeSpec::new("wave").with_value(simple::DEPTH, Ratio(0.0));
    let cycle = Rate::Cycle(QuarterNotes(8.0));
    let mono = NodeSpec::new(sink::NAME).with_setting(simple::LAYOUT, Layout::mono());
    let mut graph = Graph::default();
    graph.nodes.insert(sink, mono);
    graph
        .nodes
        .insert(wave, steady.with_value(simple::HEIGHT, Ratio(-1.0)));
    graph.nodes.insert(
        swing,
        NodeSpec::new("swing").with_value(simple::RATE, cycle),
    );
    let pace = Edge::new((swing, simple::PACE), (sink, simple::IN));
    graph.edges.insert(EdgeId::new(10), pace);
    let to = Target::parameter(swing, simple::RATE, CvAction::Moves);
    let slower = Edge::new((wave, simple::CV_OUT), to).with_gain(Octaves(1e6));
    let edit = Edit::new([Change::AddEdge {
        id: EdgeId::new(11),
        edge: slower,
        group: None,
    }]);
    let time = Flicks::from_sample(960, SampleRate::new(48_000).expect("a valid rate"));
    check_beyond(graph, vec![(time, What::Edit(edit))], false);
}

/// Three edits for one moment: the first one brings a node behind latency, the second one takes that away, and
/// the third one brings other latency. The node has the last one from the beginning.
#[test]
fn the_reference_knows_latency_that_goes_and_comes_back_as_a_node_comes() {
    let [sink, beats, late, later] = [1, 2, 3, 4].map(NodeId::new);
    let mono = NodeSpec::new(sink::NAME).with_setting(simple::LAYOUT, Layout::mono());
    let mut graph = Graph::default();
    graph.nodes.insert(sink, mono);
    let add = |id, node| Change::AddNode {
        id,
        node,
        group: None,
    };
    let connect = |id, edge| Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    };
    // It hears notes, so nothing but where the music is changes for it.
    let behind = |id: NodeId, by| {
        let edge = Edge::new((id, simple::NOTES_OUT), (beats, simple::NOTES));
        let node = NodeSpec::new("late").with_setting(simple::BY, by);
        [add(id, node), connect(20 + id.get(), edge)]
    };
    let heard = Edge::new((beats, simple::OUT), (sink, simple::IN));
    let mut first = vec![add(beats, NodeSpec::new("beats")), connect(10, heard)];
    first.extend(behind(late, By::Twenty));
    let second = [
        Change::RemoveEdge {
            id: EdgeId::new(20 + late.get()),
        },
        Change::RemoveNode { id: late },
    ];
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let time = Flicks::from_sample(960, rate);
    let edits = [
        Edit::new(first),
        Edit::new(second),
        Edit::new(behind(later, By::Hundred)),
    ];
    let playing = at_the_start(rate).started(Flicks::ZERO);
    let mut planned = vec![(Flicks::ZERO, What::Transport(playing))];
    planned.extend(edits.map(|edit| (time, What::Edit(edit))));
    check_beyond(graph, planned, false);
}

/// Three edits for one moment: the first one brings a node into a loop with latency, the second one takes the
/// latency away, and the third one exchanges the node. The music stands still for the node where it is at that
/// moment, also if that is the first sample of a control step.
#[test]
fn the_reference_knows_where_the_music_is_as_a_node_comes_and_goes() {
    let [sink, hear, swing, delay, late] = [1, 2, 3, 4, 5].map(NodeId::new);
    let mono = NodeSpec::new(sink::NAME).with_setting(simple::LAYOUT, Layout::mono());
    let mut graph = Graph::default();
    graph.nodes.insert(sink, mono);
    graph.nodes.insert(hear, NodeSpec::new("to audio"));
    let heard = Edge::new((hear, simple::OUT), (sink, simple::IN));
    graph.edges.insert(EdgeId::new(10), heard);
    let add = |id, node| Change::AddNode {
        id,
        node,
        group: None,
    };
    let connect = |id, edge| Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    };
    let cycle = Rate::Cycle(QuarterNotes(8.0));
    let around = Edge::new((delay, loop_delay::CV_OUT), (late, simple::CV));
    let to = Target::parameter(swing, simple::TIME, CvAction::Moves);
    let first = [
        add(
            swing,
            NodeSpec::new("swing").with_value(simple::RATE, cycle),
        ),
        add(
            delay,
            NodeSpec::new(loop_delay::CV_NAME).with_setting(loop_delay::LENGTH, 64),
        ),
        add(
            late,
            NodeSpec::new("late").with_setting(simple::BY, By::Twenty),
        ),
        connect(
            11,
            Edge::new((swing, simple::CV_OUT), (delay, loop_delay::CV_IN)),
        ),
        connect(12, around.with_gain(Ratio(AROUND))),
        connect(
            13,
            Edge::new((late, simple::CV_OUT), to).with_gain(Octaves(1.0)),
        ),
        connect(
            14,
            Edge::new((delay, loop_delay::CV_OUT), (hear, simple::CV)),
        ),
    ];
    let second = [Change::RemoveNode { id: late }];
    let third = [Change::ClearNode { id: swing }];
    let edits = [Edit::new(first), Edit::new(second), Edit::new(third)];
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let playing = at_the_start(rate).started(Flicks::ZERO);
    for sample in [959, 960, 961] {
        let time = Flicks::from_sample(sample, rate);
        let mut planned = vec![(Flicks::ZERO, What::Transport(playing))];
        planned.extend(edits.clone().map(|edit| (time, What::Edit(edit))));
        check_beyond(graph.clone(), planned, false);
    }
}

/// An edge to a sink is taken away behind latency, then the latency, and then the sink. Whichever of the first
/// two edits lets the sound end first, it ends once.
#[test]
fn the_reference_knows_an_end_that_comes_forward_before_its_reader_goes() {
    let [source, sink, late, other] = [1, 2, 3, 4].map(NodeId::new);
    for by in [By::Hundred, By::MoreThanAFade] {
        let mono = |name| NodeSpec::new(name).with_setting(simple::LAYOUT, Layout::mono());
        let mut graph = Graph::default();
        graph.nodes.extend([
            (source, mono(source::NAME)),
            (sink, mono(sink::NAME)),
            (late, NodeSpec::new("late").with_setting(simple::BY, by)),
            (other, mono(sink::NAME)),
        ]);
        let way = |from, to| Edge::new((from, simple::OUT), (to, simple::IN));
        // All sinks are heard together, so the first one waits for the other one.
        let ways = [way(source, sink), way(source, late), way(late, other)];
        graph.edges.extend((10..).map(EdgeId::new).zip(ways));
        let edits = [
            Edit::new([Change::RemoveEdge {
                id: EdgeId::new(10),
            }]),
            Edit::new([
                Change::RemoveNode { id: late },
                Change::AddEdge {
                    id: EdgeId::new(13),
                    edge: way(source, other),
                    group: None,
                },
            ]),
            Edit::new([Change::RemoveNode { id: sink }]),
        ];
        check_ends(&graph, &edits, by, None);
    }
}

/// CV and notes are taken away from a node that hears the music later, and then it does no more. Whichever of
/// both edits lets them end first, they end once.
#[test]
fn the_reference_knows_an_end_of_cv_and_notes_that_comes_forward() {
    let [source, sink, late, wave, harmony, reader, last] = [1, 2, 3, 4, 5, 6, 7].map(NodeId::new);
    let mono = |name| NodeSpec::new(name).with_setting(simple::LAYOUT, Layout::mono());
    let way = |from, to| Edge::new((from, simple::OUT), (to, simple::IN));
    let to_sink = way(reader, sink);
    let into_cv = |from| Edge::new((from, simple::CV_OUT), (reader, simple::CV));
    let cv = [
        Edge::new((wave, simple::CV_OUT), (reader, simple::CVS.at(1))),
        into_cv(late),
        into_cv(wave),
        Edge::new((reader, simple::CV_OUT), (last, simple::CV)),
        way(last, sink),
    ];
    let to = Target::parameter(reader, simple::LEVEL, CvAction::Moves);
    let level = Edge::new((wave, simple::CV_OUT), to);
    let value = [
        level,
        way(late, reader),
        way(source, reader),
        to_sink.clone(),
    ];
    let into_side = |from| Edge::new((from, simple::OUT), (reader, simple::SIDECHAIN));
    let notes = Edge::new((harmony, simple::NOTES_OUT), (reader, simple::NOTES));
    let notes = [notes, into_side(late), into_side(source), to_sink];
    let kinds = [
        (NodeSpec::new("cv mix"), cv.to_vec()),
        (NodeSpec::new("level"), value.to_vec()),
        (mono("tone"), notes.to_vec()),
    ];
    // It sounds until its edge goes.
    let note = NoteAction::Start {
        id: NoteId(1),
        pitch: Pitch::new(60.0).expect("in range"),
        velocity: Amount::clamped(0.5),
    };
    for (kind, ways) in kinds {
        for by in [By::Hundred, By::MoreThanAFade] {
            let mut graph = Graph::default();
            graph.nodes.extend([
                (source, mono(source::NAME)),
                (sink, mono(sink::NAME)),
                (late, NodeSpec::new("late").with_setting(simple::BY, by)),
                (
                    wave,
                    NodeSpec::new("wave").with_value(simple::HEIGHT, Ratio(0.5)),
                ),
                (harmony, NodeSpec::new("harmony")),
                (reader, kind.clone()),
                (last, NodeSpec::new("to audio")),
            ]);
            let mut edges: BTreeMap<_, _> = (10..).map(EdgeId::new).zip(ways.clone()).collect();
            let [taken_away, slow, direct] = [10, 11, 12].map(EdgeId::new);
            let direct = edges.remove(&direct).expect("the third one");
            graph.edges = edges;
            let edits = [
                Edit::new([Change::RemoveEdge { id: taken_away }]),
                Edit::new([Change::ReplaceEdge {
                    id: slow,
                    edge: direct,
                }]),
            ];
            check_ends(&graph, &edits, by, Some((harmony, note)));
        }
    }
}

/// Two edits for one moment: the first one brings a node behind latency, and the second one takes that away. In
/// its first step the music still waits for the node as the first one has it, and its CV goes on from there.
#[test]
fn the_reference_knows_where_the_music_is_in_the_first_step_of_a_node() {
    let [sink, hear, swing, late] = [1, 2, 3, 4].map(NodeId::new);
    let mono = NodeSpec::new(sink::NAME).with_setting(simple::LAYOUT, Layout::mono());
    let mut graph = Graph::default();
    graph.nodes.insert(sink, mono);
    let add = |id, node| Change::AddNode {
        id,
        node,
        group: None,
    };
    let connect = |id, edge| Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    };
    let cycle = Rate::Cycle(QuarterNotes(8.0));
    let to = Target::parameter(swing, simple::TIME, CvAction::Moves);
    // Who was there before would fade the CV in, and not hear from where it goes on.
    let first = [
        add(hear, NodeSpec::new("to audio")),
        connect(10, Edge::new((hear, simple::OUT), (sink, simple::IN))),
        add(
            swing,
            NodeSpec::new("swing").with_value(simple::RATE, cycle),
        ),
        add(
            late,
            NodeSpec::new("late").with_setting(simple::BY, By::Twenty),
        ),
        connect(
            11,
            Edge::new((late, simple::CV_OUT), to).with_gain(Octaves(1.0)),
        ),
        connect(12, Edge::new((swing, simple::CV_OUT), (hear, simple::CV))),
    ];
    let second = [Change::RemoveNode { id: late }];
    let edits = [Edit::new(first), Edit::new(second)];
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let playing = at_the_start(rate).started(Flicks::ZERO);
    for sample in [960, 970, 991] {
        let time = Flicks::from_sample(sample, rate);
        let mut planned = vec![(Flicks::ZERO, What::Transport(playing))];
        planned.extend(edits.clone().map(|edit| (time, What::Edit(edit))));
        check_beyond(graph.clone(), planned, false);
    }
}

/// Plays a graph with two edits: the removing one takes something away that is heard so much later, and the latency
/// one takes the latency away. A third one can follow. What was taken away ends when the removing edit says so or when
/// the latency edit does, whichever is first.
///
/// All is compared with the reference, and then with edits that come late. Those are sent in the middle of a call that
/// goes beyond their times, so the control side does not know that they are late.
///
/// - If all are late, they apply together, and the latency edit lets it end. By the planned times the removing one would.
/// - If the removing edit is in time, that one lets it end. By the planned times the latency one would.
fn check_ends(graph: &Graph, edits: &[Edit], by: By, note: Option<(NodeId, NoteAction)>) {
    const FIRST: usize = 300;
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let at = |sample: usize| Flicks::from_sample(sample as u64, rate);
    let note = note.map(|(node, note)| (at(100), What::Note(node, note)));
    let begin = FIRST - 60;
    for (first_sent, second) in [(begin + 1, by.samples() + 40), (0, by.samples() - 20)] {
        let times = [FIRST, FIRST + second, FIRST + second + 60];
        let edits: Vec<_> = times.map(at).into_iter().zip(edits).collect();
        let planned = edits.iter();
        let planned = planned.map(|(time, edit)| (*time, What::Edit((*edit).clone())));
        let planned = note.clone().into_iter().chain(planned);
        check_beyond(graph.clone(), planned.collect(), false);

        let case = Case::of(graph.clone(), note.clone().into_iter().collect());
        let end = times[2] + 20;
        let calls = [begin, end - begin, SAMPLES];
        let after = [first_sent].into_iter().chain(repeat(begin + 1));
        let late = edits.iter().zip(after);
        let late = late.map(|(&(time, edit), after)| Late { after, time, edit });
        let late: Vec<_> = late.collect();
        let applied = case.play_meanwhile(&calls, late.clone()).applied();
        let are_late = applied.iter().filter(|edit| edit.applied >= end as u64);
        assert_eq!(are_late.count(), edits.len() - usize::from(first_sent == 0));
        let difference = case.difference_to_in_time(&late, &calls);
        assert_eq!(
            difference,
            None,
            "sent at {first_sent}, {}",
            case.story(&[])
        );
    }
}

/// Plays a graph with what is sent at these times, all of which has to be accepted, and compares it with the
/// reference. With samples of 32 bits something is no number or not, and with samples of 64 bits everything
/// is one.
fn check_beyond(graph: Graph, planned: Vec<(Flicks, What)>, is_beyond: bool) {
    let case = Case::of(graph, planned);
    let (heard, sent) = case.play::<f32>(&[SAMPLES], 0);
    let story = || case.story(&sent);
    // What is refused is not sent, and then the case would be another one than it says.
    assert_eq!(sent.len(), case.planned.len(), "{}", story());
    assert_eq!(heard.is_none(), is_beyond, "{}", story());
    let agree = same(heard.as_ref(), case.reference(&sent).as_ref(), &story);
    agree.expect("they agree");
    let (heard, sent) = case.play::<f64>(&[SAMPLES], 0);
    assert_eq!(sent.len(), case.planned.len(), "{}", story());
    assert!(heard.is_some(), "{}", story());
    let agree = same(heard.as_ref(), case.reference(&sent).as_ref(), &story);
    agree.expect("they agree in 64 bits");
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn a_graph_sounds_the_same_however_the_device_asks_for_it(
        recipe in recipe(),
        odd in vec(1usize..150, 1..6),
        // Much of what is sent long before its time can be withdrawn.
        ahead in prop_oneof![0u64..100, 100..800u64, 800..3000u64],
        more in more_events(),
        moves in moves(),
        backwards in backwards(),
        retyped in retyped(),
    ) {
        let case = Case::new(&recipe, &[more, moves, backwards, retyped].concat());
        let mut known: Vec<(Vec<Sent>, _, _)> = Vec::new();
        for calls in [&[SAMPLES][..], &[32], &odd] {
            let (heard, sent) = case.play::<f32>(calls, ahead);
            // What comes in time gives the same whenever it was sent.
            let place = known.iter().position(|(known, ..)| *known == sent);
            let place = place.unwrap_or_else(|| {
                known.push((sent.clone(), case.reference(&sent), heard.clone()));
                known.len() - 1
            });
            let story = || format!("in calls of {calls:?}, {}", case.story(&sent));
            let (_, expected, before) = &known[place];
            same(heard.as_ref(), expected.as_ref(), &story)?;
            // The rounding is always the same as well.
            prop_assert!(heard == *before, "{}", story());
        }
        let (heard, sent) = case.play::<f64>(&odd, ahead);
        let story = || format!("in f64, in calls of {odd:?}, {}", case.story(&sent));
        same(heard.as_ref(), case.reference::<f64>(&sent).as_ref(), &story)?;
    }

    /// Whatever wakes a node, and whenever, nobody can tell that it has rested.
    #[test]
    fn a_node_that_rests_gives_the_same_as_one_that_never_does(
        recipe in quiet_recipe(),
        calls in vec(prop_oneof![1usize..150, 1usize..900], 1..6),
        ahead in prop_oneof![0u64..100, 100..800u64, 800..6000u64],
    ) {
        let case = Case::new(&recipe, &[]);
        let heard = case.play_with::<f32>(registry(), &calls, ahead);
        let expected = case.play_with::<f32>(restless(), &calls, ahead);
        let story = || format!("in calls of {calls:?}, {}", case.story(&expected.sent));
        // To the last bit, also of zeros.
        let is_same = |heard: f64, expected: f64| heard.to_bits() == expected.to_bits();
        let difference = first_difference(&heard.device.sinks, &expected.device.sinks, is_same);
        prop_assert_eq!(difference, None, "{}", story());
        prop_assert!(heard.device.conditions == expected.device.conditions, "{}", story());
    }

    #[test]
    fn an_edit_that_comes_late_sounds_as_one_for_the_time_at_which_it_applies(
        recipe in recipe(),
        calls in vec(1usize..1500, 1..6),
        lates in vec((prop_oneof![0usize..150, 0usize..700], any::<bool>()), 40),
        more in more_events(),
        moves in moves(),
        backwards in backwards(),
        retyped in retyped(),
    ) {
        let case = Case::new(&recipe, &[more, moves, backwards, retyped].concat());
        let edits = case.late_edits(&lates);
        let difference = case.difference_to_in_time(&edits, &calls);
        let story = || format!("{edits:?}, in calls of {calls:?}, {}", case.story(&[]));
        prop_assert_eq!(difference, None, "{}", story());
    }
}

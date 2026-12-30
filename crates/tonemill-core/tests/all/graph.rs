//! A graph as data: ids, groups, edits, and everything for which the core refuses it.

use proptest::prelude::*;
use tonemill_core::edit::{Change, Edit, Refusal};
use tonemill_core::graph::{
    CvAction, Edge, EdgeId, End, EndKind, Graph, Group, GroupId, Id, IdError, NodeId, NodeSpec,
    Target,
};
use tonemill_core::node::{
    AudioInput, AudioOutput, Channels, CvOutput, EndLayouts, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Session, Signal, Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{
    Description, Descriptions, Key, Name, Value, ValueErrorKind, Values,
};
use tonemill_core::registry::{Registry, RegistryError, TypeError};
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Semitones, Unit};
use tonemill_core::{Layout, Layouts, Sample, SampleRate};

use crate::errors::chain;
use crate::simple;
use crate::simple::{
    CARRIES, CV, CV_OUT, Carried, IN, INS, LEVEL, NOTES, NOTES_OUT, OUT, PITCH, SIDECHAIN,
    Supported, WIDE,
};

const fn node(id: u64) -> NodeId {
    NodeId::new(id)
}

const fn edge(id: u64) -> EdgeId {
    EdgeId::new(id)
}

const fn group(id: u64) -> GroupId {
    GroupId::new(id)
}

fn session() -> Session {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    Session::new(rate)
}

/// A graph of these nodes and edges.
fn graph<const N: usize, const E: usize>(
    nodes: [(u64, NodeSpec); N],
    edges: [(u64, Edge); E],
) -> Graph {
    Graph {
        nodes: nodes.map(|(id, spec)| (node(id), spec)).into(),
        edges: edges.map(|(id, spec)| (edge(id), spec)).into(),
        ..Graph::default()
    }
}

fn spec(type_name: &str) -> NodeSpec {
    NodeSpec::new(type_name)
}

/// Every reason for which the core refuses a graph.
fn refusals(graph: &Graph) -> Vec<Refusal> {
    let checked = graph.check(&simple::registry::<f32>(), &session());
    checked.map_or_else(|refusals| refusals.reasons().to_vec(), |()| Vec::new())
}

/// What an application can log or show of them.
fn texts(refusals: &[Refusal]) -> Vec<String> {
    refusals.iter().map(|refusal| chain(refusal)).collect()
}

/// Applies changes that are possible.
fn edited(graph: &Graph, changes: impl Into<Vec<Change>>) -> Graph {
    let mut graph = graph.clone();
    let edit = Edit::new(changes);
    let applied = edit.apply(&mut graph, &simple::registry::<f32>(), &session());
    applied.expect("changes that make sense");
    graph
}

/// Why changes are refused. The graph stays as it was.
fn refused(graph: &Graph, changes: impl Into<Vec<Change>>) -> Vec<Refusal> {
    let mut edited = graph.clone();
    let types = simple::registry::<f32>();
    let refusals = Edit::new(changes).apply(&mut edited, &types, &session());
    assert_eq!(&edited, graph);
    refusals.expect_err("they make no sense").reasons().to_vec()
}

#[test]
fn an_id_is_written_with_13_characters_that_nobody_mixes_up() {
    assert_eq!(node(0).to_string(), "0000000000000");
    assert_eq!(node(33).to_string(), "0000000000011");
    assert_eq!(edge(u64::MAX).to_string(), "fzzzzzzzzzzzz");
    assert_eq!(format!("{:?}", group(31)), "GroupId(000000000000z)");
    for wrong in [
        "",
        "000000000000",
        "00000000000000",
        "000000000000l",
        "000000000000Z",
        // More than 64 bits.
        "g000000000000",
        "00000000000é",
    ] {
        assert_eq!(wrong.parse::<NodeId>(), Err(IdError), "{wrong}");
    }
    let text = "an id has 13 of the characters 0 to 9 and a to z without i, l, o and u";
    assert_eq!(IdError.to_string(), text);
}

/// Ids decide the chance of nodes, so another number would change how existing graphs sound.
#[test]
fn an_id_from_a_name_never_changes() {
    const PIANO: NodeId = NodeId::from_name("piano");
    let ids = [
        PIANO.to_string(),
        NodeId::from_name("piano 2").to_string(),
        NodeId::from_name("").to_string(),
        NodeId::from_name("Flöte").to_string(),
        EdgeId::from_name("piano").to_string(),
        GroupId::from_name("piano").to_string(),
    ];
    assert_eq!(
        ids,
        [
            "0r8d4xjhjrjh0",
            "9etzg48z6rywe",
            "5d4gp3m80p1f5",
            "7vfcqckhp6g5s",
            "e1ywfyq65s8ss",
            "8v75e9h153mk3"
        ]
    );
}

proptest! {
    #[test]
    fn a_written_id_can_be_read_and_sorts_like_its_number(first: u64, second: u64) {
        let texts = [first, second].map(|id| node(id).to_string());
        prop_assert_eq!(texts[0].parse(), Ok(node(first)));
        prop_assert_eq!(texts[0].cmp(&texts[1]), first.cmp(&second));
    }
}

/// A voice through a level, whose pitch and level CV moves, to a sink.
fn voice() -> Graph {
    graph(
        [
            (1, spec("tone")),
            (2, spec("level")),
            (3, spec(sink::NAME)),
            (4, spec("wave")),
            (5, spec("harmony")),
        ],
        [
            (10, Edge::new((node(1), OUT), (node(2), IN))),
            (11, Edge::new((node(2), OUT), (node(3), sink::IN))),
            (
                12,
                Edge::new(
                    (node(4), CV_OUT),
                    Target::parameter(node(1), PITCH, CvAction::Moves),
                )
                .with_gain(Semitones(1.0)),
            ),
            (13, Edge::new((node(5), NOTES_OUT), (node(1), NOTES))),
        ],
    )
}

#[test]
fn a_graph_that_makes_sense_is_not_refused() {
    assert_eq!(refusals(&Graph::default()), []);
    assert_eq!(refusals(&voice()), []);
}

#[test]
fn sources_and_sinks_have_the_layout_that_is_set() {
    let types = Registry::<f32>::new();
    let layouts = |settings: &Values| {
        let of = |name| types.describe(name, settings, &session());
        let (source, sink) = (of(source::NAME), of(sink::NAME));
        let (source, sink) = (source.expect("a layout"), sink.expect("a layout"));
        let output = source.outputs().next().and_then(|end| end.channels.clone());
        (output, sink.layouts().clone())
    };
    let expected = |layout: Layout| {
        let only = Layouts::only([layout.clone()]);
        (Some(Channels::Fixed(layout)), only)
    };
    assert_eq!(layouts(&Values::new()), expected(Layout::stereo()));
    let large = Values::new().with(source::LAYOUT, Layout::surround_7_1());
    assert_eq!(layouts(&large), expected(Layout::surround_7_1()));
}

/// The layout of each node after an edit without changes, which gives a graph those that it lacks.
fn layouts(graph: &Graph) -> Vec<String> {
    let nodes = edited(graph, []).nodes;
    let layouts = nodes.values().map(|node| {
        let layouts = node.layouts.as_ref().expect("the edit adds them");
        layouts.node.to_string()
    });
    layouts.collect()
}

fn in_layout(type_name: &str, layout: Layout) -> NodeSpec {
    spec(type_name).with_setting(simple::LAYOUT, layout)
}

fn supporting(type_name: &str, supported: Supported) -> NodeSpec {
    spec(type_name).with_setting(simple::SUPPORTS, supported)
}

/// Sources in these layouts, which lead to the inputs of a mix, number 1.
fn mixed<const N: usize>(supported: Supported, sources: [Layout; N]) -> Graph {
    let mut mixed = graph([(1, supporting("mix", supported))], []);
    for ((layout, id), number) in sources.into_iter().zip(10..).zip(0..) {
        let source = in_layout(source::NAME, layout);
        mixed.nodes.insert(node(id), source);
        let way = Edge::new((node(id), OUT), (node(1), INS.at(number)));
        mixed.edges.insert(edge(id + 10), way);
    }
    mixed
}

#[test]
fn a_node_gets_the_largest_layout_that_reaches_it() {
    let (mono, stereo, large) = (Layout::mono, Layout::stereo, Layout::surround_5_1);
    let of_mix = |graph: &Graph| layouts(graph)[0].clone();
    let every = |sources| of_mix(&mixed(Supported::Every, sources));
    assert_eq!(every([mono(), mono(), mono()]), "mono");
    assert_eq!(every([mono(), stereo(), mono()]), "stereo");
    assert_eq!(every([stereo(), mono(), large()]), "5.1");
    // Or the next larger one that it supports.
    let from_stereo = mixed(Supported::FromStereo, [mono()]);
    assert_eq!(of_mix(&from_stereo), "stereo");
    assert_eq!(of_mix(&mixed(Supported::Large, [mono()])), "5.1");
    let gap = mixed(Supported::MonoAndLarge, [mono(), stereo()]);
    assert_eq!(of_mix(&gap), "5.1");
    // The smallest one that it supports, if nothing reaches it.
    assert_eq!(of_mix(&mixed(Supported::Every, [])), "mono");
    assert_eq!(of_mix(&mixed(Supported::Stereo, [])), "stereo");
    assert_eq!(of_mix(&mixed(Supported::Large, [])), "5.1");
}

#[test]
fn what_no_layout_takes_is_refused_with_the_edges_that_are_at_fault() {
    let (stereo, large) = (Layout::stereo, Layout::surround_5_1);
    let two = mixed(
        Supported::Every,
        [large(), stereo(), Layout::surround_7_1()],
    );
    let text = "different surround layouts meet in node 0000000000001: \
                5.1 through edge 000000000000m, 7.1 through edge 000000000000p";
    assert_eq!(texts(&refusals(&two)), [text]);
    // The mix is at fault, and not what comes after it, whichever of the two it hears.
    for [first, second] in [[10, 12], [12, 10]] {
        let mut two = two.clone();
        two.nodes.insert(node(2), spec("mix"));
        let ways = [(node(1), OUT), (node(first), OUT), (node(second), OUT)];
        for ((from, id), number) in ways.into_iter().zip(30..).zip(0..) {
            let way = Edge::new(from, (node(2), INS.at(number)));
            two.edges.insert(edge(id), way);
            if number == 1 {
                assert_eq!(texts(&refusals(&two)), [text]);
            }
        }
        assert_eq!(refusals(&two).len(), 2);
    }

    let small = mixed(Supported::MonoAndStereo, [large(), stereo()]);
    let text = "node 0000000000001 does not support 5.1 through edge 000000000000m";
    assert_eq!(texts(&refusals(&small)), [text]);

    // A sink has the layout that is set.
    let sink = |layout| {
        let nodes = [
            (1, in_layout(source::NAME, stereo())),
            (2, in_layout(sink::NAME, layout)),
        ];
        graph(nodes, [(10, Edge::new((node(1), OUT), (node(2), IN)))])
    };
    assert_eq!(
        texts(&refusals(&sink(Layout::mono()))),
        ["node 0000000000002 does not support stereo through edge 000000000000a"]
    );
    assert_eq!(refusals(&sink(Layout::surround_7_1())), []);
}

#[test]
fn a_node_that_nothing_reaches_keeps_its_layout_as_long_as_it_can() {
    // A level between the mix and a sink of any layout that is wanted.
    let mut wide = mixed(Supported::Every, [Layout::surround_5_1()]);
    wide.nodes.insert(node(2), spec("level"));
    let on = Edge::new((node(1), OUT), (node(2), IN));
    wide.edges.insert(edge(30), on);
    let wide = edited(&wide, []);
    assert_eq!(layouts(&wide), ["5.1", "5.1", "5.1"]);

    let unplugged = edited(&wide, [Change::RemoveNode { id: node(10) }]);
    assert_eq!(layouts(&unplugged), ["5.1", "5.1"]);
    let sink = |layout| {
        let way_out = Edge::new((node(2), OUT), (node(3), sink::IN));
        [
            Change::AddNode {
                id: node(3),
                node: in_layout(sink::NAME, layout),
                group: None,
            },
            Change::AddEdge {
                id: edge(31),
                edge: way_out,
                group: None,
            },
        ]
    };
    let with_sink = |layout| layouts(&edited(&unplugged, sink(layout)));
    assert_eq!(with_sink(Layout::surround_5_1()), ["5.1", "5.1", "5.1"]);
    // What they kept would lead to a refusal.
    assert_eq!(with_sink(Layout::stereo()), ["mono", "mono", "stereo"]);

    // What reaches a node counts more than what it had.
    let stereo = Change::AddNode {
        id: node(11),
        node: spec(source::NAME),
        group: None,
    };
    let way_in = Change::AddEdge {
        id: edge(32),
        edge: Edge::new((node(11), OUT), (node(1), INS.at(4))),
        group: None,
    };
    let again = edited(&unplugged, [stereo, way_in]);
    assert_eq!(layouts(&again), ["stereo", "stereo", "stereo"]);
}

const ONLY_STEREO: Key<AudioInput> = Key::new("only stereo");

/// Hears a second sound, which has to have the layout of the first, and a third one in stereo.
struct Alike;

impl NodeType for Alike {
    type Settings = ();

    fn name(&self) -> &'static str {
        "alike"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
            .with_listening_input(
                SIDECHAIN,
                "The sound to which it only listens.",
                Channels::Own,
            )
            .with_listening_input(
                ONLY_STEREO,
                "The sound to which it only listens.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode))
    }

    fn check_layouts(&self, (): &(), layouts: EndLayouts<'_>) -> Result<(), NodeError> {
        let is_alike = layouts.of(SIDECHAIN)? == layouts.of(IN)?;
        let refusal = || NodeError::Other("both sounds need the same layout".into());
        is_alike.then_some(()).ok_or_else(refusal)
    }
}

impl<S: Sample> MakeNode<S> for Alike {
    fn make(&self, (): &(), _: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Nothing)
    }
}

#[test]
fn a_type_can_refuse_what_its_inputs_get_together() {
    let mut types = Registry::<f32>::new();
    types.insert(Alike).expect("an unused name");
    let check = |second| {
        let nodes = [
            (1, spec(source::NAME)),
            (2, in_layout(source::NAME, second)),
            (3, spec("alike")),
        ];
        let edges = [
            (10, Edge::new((node(1), OUT), (node(3), IN))),
            (11, Edge::new((node(2), OUT), (node(3), SIDECHAIN))),
        ];
        let checked = graph(nodes, edges).check(&types, &session());
        checked.map_err(|refusals| refusals.to_string())
    };
    assert_eq!(check(Layout::stereo()), Ok(()));
    let text = "node 0000000000003 does not take together stereo through edge 000000000000a, \
                mono through edge 000000000000b: both sounds need the same layout";
    assert_eq!(check(Layout::mono()), Err(text.to_owned()));
}

#[test]
fn an_input_with_a_layout_of_its_own_takes_nothing_larger() {
    let mut types = Registry::<f32>::new();
    types.insert(Alike).expect("an unused name");
    let check = |layout| {
        let nodes = [(1, in_layout(source::NAME, layout)), (3, spec("alike"))];
        let way = Edge::new((node(1), OUT), (node(3), ONLY_STEREO));
        let checked = graph(nodes, [(10, way)]).check(&types, &session());
        checked.map_err(|refusals| refusals.to_string())
    };
    assert_eq!(check(Layout::mono()), Ok(()));
    let text = "node 0000000000003 does not support 5.1 through edge 000000000000a";
    assert_eq!(check(Layout::surround_5_1()), Err(text.to_owned()));
}

/// An input that is no longer fed keeps its layout too, unless the type refuses it.
#[test]
fn an_input_of_its_own_keeps_its_layout_as_long_as_it_can() {
    let mut types = simple::registry::<f32>();
    types.insert(Alike).expect("an unused name");
    let edit = |graph: &mut Graph, changes: Vec<Change>| {
        let edited = Edit::new(changes).apply(graph, &types, &session());
        edited.expect("it makes sense");
        let layouts = graph.nodes[&node(3)].layouts.clone();
        let layouts = layouts.expect("the edit adds them");
        let sidechain = &layouts.inputs[SIDECHAIN.name()];
        (layouts.node.to_string(), sidechain.to_string())
    };
    let source = |id, layout| Change::ReplaceNode {
        id: node(id),
        node: in_layout(source::NAME, layout),
    };
    let edges = [
        (10, Edge::new((node(1), OUT), (node(3), IN))),
        (11, Edge::new((node(2), OUT), (node(3), SIDECHAIN))),
    ];
    let nodes = [
        (1, spec(source::NAME)),
        (2, spec(source::NAME)),
        (3, spec("alike")),
    ];
    let mut graph = graph(nodes, edges);
    let both = |layout: &str| (layout.to_owned(), layout.to_owned());
    assert_eq!(edit(&mut graph, Vec::new()), both("stereo"));
    let unplug = Change::RemoveEdge { id: edge(11) };
    assert_eq!(edit(&mut graph, vec![unplug]), both("stereo"));
    // With the one that it kept, the type would refuse this.
    let mono = source(1, Layout::mono());
    assert_eq!(edit(&mut graph, vec![mono]), both("mono"));
}

#[test]
fn all_reasons_come_at_once() {
    let mut wrong = voice();
    wrong.nodes.insert(node(6), spec("theremin"));
    wrong
        .edges
        .insert(edge(14), Edge::new((node(7), OUT), (node(2), IN)));
    wrong
        .edges
        .insert(edge(15), Edge::new((node(6), OUT), (node(3), sink::IN)));
    assert_eq!(
        texts(&refusals(&wrong)),
        [
            "node 0000000000006 is not possible: there is no node type \"theremin\"",
            "edge 000000000000e: there is no \"out\" of node 0000000000007",
            // Nobody knows what the refused node has, so its edge is no further reason.
        ]
    );
    let refused = wrong.check(&simple::registry::<f32>(), &session());
    let text = refused.expect_err("wrong").to_string();
    assert_eq!(text, texts(&refusals(&wrong)).join("; "));
}

#[test]
fn a_node_is_refused_for_settings_and_values_that_do_not_fit() {
    let wrong = graph(
        [
            (
                1,
                spec("level").with_setting(Key::<bool>::new("loud"), true),
            ),
            (2, spec("level").with_value(LEVEL, Ratio(3.0))),
            (
                3,
                spec("tone").with_value(Key::<Ratio>::new("pitch"), Ratio(1.0)),
            ),
        ],
        [],
    );
    let refusals = refusals(&wrong);
    let [
        Refusal::Node {
            error: TypeError::Settings(settings),
            ..
        },
        Refusal::Values { error: level, .. },
        Refusal::Values { error: pitch, .. },
    ] = refusals.as_slice()
    else {
        panic!("{refusals:?}");
    };
    assert_eq!(settings.errors()[0].kind, ValueErrorKind::Name);
    assert_eq!(level.errors()[0].name, "level");
    assert_eq!(pitch.errors()[0].name, "pitch");
    assert_eq!(
        texts(&refusals)[0],
        format!("node 0000000000001 is not possible: settings do not fit: {settings}")
    );
    assert_eq!(
        texts(&refusals)[1],
        format!("first values do not fit node 0000000000002: {level}")
    );
}

#[test]
fn an_edge_needs_both_ends_and_a_place_of_its_own() {
    let from = (node(4), OUT);
    let wrong = graph(
        [
            (1, spec("level")),
            (2, spec("mix")),
            (3, spec("split")),
            (4, spec(source::NAME)),
        ],
        [
            // An output is no input, and an input no parameter.
            (
                10,
                Edge::new((node(1), Key::<AudioOutput>::new("in")), (node(3), IN)),
            ),
            (
                11,
                Edge::new(
                    from,
                    Target::Input {
                        end: End::new(node(1), "in"),
                        number: 1,
                    },
                ),
            ),
            (12, Edge::new(from, (node(1), IN))),
            (13, Edge::new(from, (node(1), IN))),
            // Inputs that repeat take any number, each once.
            (14, Edge::new(from, (node(2), INS.at(7)))),
            (15, Edge::new(from, (node(2), INS.at(u32::MAX)))),
            (16, Edge::new(from, (node(2), INS.at(7)))),
        ],
    );
    assert_eq!(
        texts(&refusals(&wrong)),
        [
            "edge 000000000000a: there is no \"in\" of node 0000000000001",
            "edge 000000000000b: its target has no place 1",
            "edge 000000000000d: edge 000000000000c leads to the same place",
            "edge 000000000000g: edge 000000000000e leads to the same place",
        ]
    );
}

#[test]
fn an_edge_leads_only_to_what_takes_its_signal() {
    let wave = |unit| spec("wave").with_setting(CARRIES, unit);
    let nodes = [
        (1, wave(Carried::Plain)),
        (2, wave(Carried::Semitones)),
        (3, wave(Carried::Hertz)),
        (4, spec("tone")),
        (5, spec("split")),
        (6, spec("cv mix").with_setting(CARRIES, Carried::Hertz)),
        (7, spec("harmony")),
    ];
    let steer = |from, action| {
        let pitch = Target::parameter(node(4), PITCH, action);
        let edge = Edge::new((node(from), CV_OUT), pitch);
        // Only the first one has no unit, and a depth instead.
        if (from, action) == (1, CvAction::Moves) {
            edge.with_gain(Semitones(1.0))
        } else {
            edge
        }
    };
    let (moves, replaces) = (CvAction::Moves, CvAction::Replaces);
    let why = |wrong: Edge| {
        let wrong = graph(nodes.clone(), [(10, wrong)]);
        match refusals(&wrong).as_slice() {
            [] => None,
            [Refusal::Signals { from, to, .. }] => Some((*from, *to)),
            other => panic!("{other:?}"),
        }
    };
    let cv = Signal::Cv;

    // Semitones move a frequency, and so does what has no unit. Only hertz replace it.
    assert_eq!(why(steer(1, moves)), None);
    assert_eq!(why(steer(2, moves)), None);
    assert_eq!(
        why(steer(3, moves)),
        Some((cv(Unit::Hertz), cv(Unit::Semitones)))
    );
    assert_eq!(
        why(steer(1, replaces)),
        Some((cv(Unit::Plain), cv(Unit::Hertz)))
    );
    assert_eq!(
        why(steer(2, replaces)),
        Some((cv(Unit::Semitones), cv(Unit::Hertz)))
    );
    assert_eq!(why(steer(3, replaces)), None);

    let mono = Signal::Audio;
    let to_cv = |from| Edge::new(from, (node(6), CV));
    assert_eq!(why(to_cv(End::from((node(3), CV_OUT)))), None);
    assert_eq!(
        why(to_cv((node(1), CV_OUT).into())),
        Some((cv(Unit::Plain), cv(Unit::Hertz)))
    );
    assert_eq!(
        why(to_cv((node(5), OUT).into())),
        Some((mono, cv(Unit::Hertz)))
    );
    let sung = Edge::new((node(7), NOTES_OUT), (node(5), IN));
    assert_eq!(why(sung), Some((Signal::Notes, Signal::Audio)));

    let switch = Target::parameter(node(5), WIDE, moves);
    let place = Target::parameter(node(4), PITCH.at(1), moves);
    let wrong = graph(
        nodes.clone(),
        [
            (10, Edge::new((node(1), CV_OUT), switch)),
            (11, Edge::new((node(1), CV_OUT), place)),
            (12, Edge::new((node(5), OUT), (node(6), CV))),
        ],
    );
    assert_eq!(
        texts(&refusals(&wrong)),
        [
            "edge 000000000000a: its parameter is not a number",
            "edge 000000000000b: its target has no place 1",
            "edge 000000000000c: it leads from audio to CV in hertz",
        ]
    );
}

#[test]
fn an_edge_is_refused_for_a_gain_that_does_not_fit() {
    let why = |to: Target, gain: Value| {
        let nodes = [(1, spec("wave")), (2, spec("tone")), (3, spec("cv mix"))];
        let edge = Edge::new((node(1), CV_OUT), to).with_gain(gain);
        match refusals(&graph(nodes, [(10, edge)])).as_slice() {
            [] => None,
            [Refusal::Gain { error, .. }] => Some(error.kind.clone()),
            other => panic!("{other:?}"),
        }
    };
    let input = || (node(3), CV).into();
    assert_eq!(why(input(), Ratio(-2.0).into()), None);
    let (expected, given) = (Unit::Ratio, Unit::Decibels);
    assert_eq!(
        why(input(), Decibels(-6.0).into()),
        Some(ValueErrorKind::Unit {
            expected,
            or: None,
            given
        })
    );
    // Samples of 32 bits cannot hold it.
    let is_out_of_range = |why| matches!(why, Some(ValueErrorKind::Range { .. }));
    for gain in [1e39, -1e39, f64::NAN] {
        assert!(is_out_of_range(why(input(), Ratio(gain).into())), "{gain}");
    }

    // What has no unit needs a depth, for which there is no default.
    let pitch = || Target::parameter(node(2), PITCH, CvAction::Moves);
    assert_eq!(why(pitch(), Semitones(2.0).into()), None);
    let default = Edge::new((node(1), CV_OUT), pitch()).gain;
    let edge = Edge::new((node(1), CV_OUT), pitch());
    let without = graph([(1, spec("wave")), (2, spec("tone"))], [(10, edge)]);
    let text = "the gain of edge 000000000000a does not fit: \"gain\", place 0: expected semitones \
                and not ratio";
    assert_eq!(texts(&refusals(&without)), [text]);
    let (expected, given) = (Unit::Semitones, Unit::Ratio);
    assert_eq!(
        why(pitch(), default),
        Some(ValueErrorKind::Unit {
            expected,
            or: None,
            given
        })
    );
}

#[test]
fn every_loop_is_refused_with_its_nodes() {
    let mix = || spec("mix");
    let way = |from, to, number| Edge::new((node(from), OUT), (node(to), INS.at(number)));
    let wrong = graph(
        [
            (1, mix()),
            (2, mix()),
            (3, mix()),
            (4, mix()),
            (5, mix()),
            (6, mix()),
        ],
        [
            // From 1 over 2 and 3 back to 1, and from there out to 4.
            (10, way(1, 2, 0)),
            (11, way(2, 3, 0)),
            (12, way(3, 1, 0)),
            (13, way(3, 4, 0)),
            // From a node to itself.
            (14, way(5, 5, 0)),
            // Two ways to the same node are no loop.
            (15, way(6, 4, 1)),
            (16, way(6, 4, 2)),
        ],
    );
    let refusals = refusals(&wrong);
    let mut loops: Vec<_> = refusals
        .iter()
        .map(|refusal| match refusal {
            Refusal::LoopWithoutDelay(nodes) => nodes.clone(),
            other => panic!("{other}"),
        })
        .collect();
    loops.sort_by_key(Vec::len);
    assert_eq!(loops[0], [node(5)]);
    // Each leads to the next one, wherever it begins.
    let start = loops[1].iter().position(|id| *id == node(1));
    loops[1].rotate_left(start.expect("it is part of the loop"));
    assert_eq!(loops[1], [node(1), node(2), node(3)]);
    assert_eq!(loops.len(), 2);
    let text = "a loop without a loop delay: 0000000000005";
    assert!(texts(&refusals).contains(&text.to_owned()));
}

/// A node type that is wrong in the way that its value says.
struct Wrong(Mistake);

#[derive(Clone, Copy, PartialEq)]
enum Mistake {
    Twice,
    Undeclared,
    Settings,
    First,
    OwnOutput,
    Instrument,
    Layouts,
    Refuses,
    SilentType,
    SilentSetting,
    SilentParameter,
    SilentInput,
    SilentOutput,
}

impl NodeType for Wrong {
    type Settings = ();

    fn name(&self) -> &'static str {
        "wrong"
    }

    fn text(&self) -> &'static str {
        match self.0 {
            Mistake::SilentType => " ",
            _ => "Does what a test needs.",
        }
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        match self.0 {
            Mistake::Settings => Err(NodeError::Other("it was a bad day".into())),
            Mistake::Refuses => {
                let switch = Description::switch(WIDE, "What it does.", false).repeated(2);
                Ok(Descriptions::settings([switch])?)
            }
            Mistake::SilentSetting => {
                let switch = Description::switch(WIDE, "", false);
                Ok(Descriptions::settings([switch])?)
            }
            _ => Ok(Descriptions::default()),
        }
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        match self.0 {
            Mistake::Refuses => Err(NodeError::refused(WIDE.at(1), "it is too late for that")),
            _ => Ok(()),
        }
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let description = NodeDescription::new().with_audio_output(
            OUT,
            "The sound that it gives.",
            Channels::Fixed(Layout::mono()),
        );
        Ok(match self.0 {
            // The same name for sound and for CV would leave an edge with two ends.
            Mistake::Twice => description.with_cv_output(
                Key::<CvOutput<Plain>>::new("out"),
                "The value that it gives.",
            ),
            // Too large for the samples of this core.
            Mistake::First => description.with_cv_output_from(
                Key::new("cv"),
                "The value that it gives.",
                Plain(1e39),
            ),
            Mistake::OwnOutput => description.with_audio_output_named(
                Name("other"),
                "The sound that it gives.",
                Channels::Own,
            ),
            // No sound reaches it that could give it one.
            Mistake::Instrument => description
                .with_note_input(Key::new("notes"), "The notes that it hears.")
                .with_audio_output_named(
                    Name("other"),
                    "The sound that it gives.",
                    Channels::OfNode,
                ),
            // Sound in stereo could become either.
            Mistake::Layouts => description.with_layouts(Layouts::only([
                Layout::mono(),
                Layout::surround_5_1(),
                Layout::surround_7_1(),
            ])),
            Mistake::SilentParameter => {
                let switch = Description::switch(WIDE, "\n", false);
                description.with_parameters(Descriptions::parameters([switch])?)
            }
            Mistake::SilentInput => description.with_note_input(Key::new("notes"), ""),
            Mistake::SilentOutput => {
                description.with_cv_output(Key::<CvOutput<Plain>>::new("cv"), " ")
            }
            _ => description,
        })
    }
}

impl<S: Sample> MakeNode<S> for Wrong {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        // It is there, but it carries sound.
        start.place(Key::<Ratio>::new("out"))?;
        Ok(Nothing)
    }
}

struct Nothing;

impl<S: Sample> Node<S> for Nothing {
    fn compute(&mut self, _: &mut Stretch<'_, S>) {}
}

#[test]
fn mistakes_of_a_type_are_refused() {
    let types = |mistake| {
        let mut types = Registry::<f32>::new();
        types.insert(Wrong(mistake)).map(|()| types)
    };
    let one = graph([(1, spec("wrong"))], []);
    let check = |mistake| {
        let types = types(mistake).expect("its settings are right");
        let refusals = one.check(&types, &session()).expect_err("wrong");
        refusals.to_string()
    };
    let start = "node 0000000000001";
    let twice = "the type gives the name \"out\" to two inputs or outputs";
    assert_eq!(
        check(Mistake::Twice),
        format!("{start} is not possible: {twice}")
    );

    let first = "the CV output \"cv\" begins at what is no value";
    assert_eq!(
        check(Mistake::First),
        format!("{start} is not possible: {first}")
    );
    let own = "the output \"other\" has a layout that no input gives it";
    for mistake in [Mistake::OwnOutput, Mistake::Instrument] {
        assert_eq!(check(mistake), format!("{start} is not possible: {own}"));
    }
    let layouts = "the type does not name one layout for sound in stereo";
    assert_eq!(
        check(Mistake::Layouts),
        format!("{start} is not possible: {layouts}")
    );
    for (mistake, name) in [
        (Mistake::SilentInput, "notes"),
        (Mistake::SilentOutput, "cv"),
    ] {
        let silent = format!("the input or output \"{name}\" has no text that says what it is for");
        assert_eq!(check(mistake), format!("{start} is not possible: {silent}"));
    }
    let silent = "\"wide\": there is no text that says what it does";
    assert!(check(Mistake::SilentParameter).ends_with(silent));
    // No mistake, but refused in the same way.
    let refused = "\"wide\", place 1: it is too late for that";
    assert_eq!(
        check(Mistake::Refuses),
        format!("{start} is not possible: {refused}")
    );

    // This one shows only when the node is made.
    let types_with = types(Mistake::Undeclared).expect("its settings are right");
    assert_eq!(one.check(&types_with, &session()), Ok(()));
    let core = tonemill_core::control::Core::new(session(), types_with);
    let refusals = core.start(&one).expect_err("wrong").refusals;
    let undeclared = "the node uses \"out\", which its type does not declare";
    assert_eq!(
        refusals.to_string(),
        format!("{start} is not possible: {undeclared}")
    );

    let error = types(Mistake::Settings).expect_err("wrong");
    assert_eq!(
        chain(&error),
        "node type \"wrong\" is not possible: it was a bad day"
    );
    let error = types(Mistake::SilentSetting).expect_err("wrong");
    assert!(chain(&error).ends_with(silent));
    let error = types(Mistake::SilentType).expect_err("wrong");
    assert_eq!(error, RegistryError::Text("wrong"));
    assert_eq!(
        error.to_string(),
        "node type \"wrong\" has no text that says what it does"
    );
    let mut types = types(Mistake::Twice).expect("its settings are right");
    let again = types.insert(Wrong(Mistake::Twice));
    assert_eq!(again, Err(RegistryError::Name("wrong")));
    assert_eq!(
        types.names().collect::<Vec<_>>(),
        ["cv loop delay", "loop delay", "sink", "source", "wrong"]
    );
    // A program can show what a type does before it has a node of it.
    assert_eq!(types.text("wrong"), Some("Does what a test needs."));
    assert!(types.text("sink").is_some());
    assert_eq!(types.text("other"), None);
}

/// The voice as a group in a group, with a sink outside.
fn nested() -> Graph {
    let mut inner = Group {
        graph: voice(),
        ..Group::default()
    };
    inner.graph.nodes.remove(&node(3));
    inner.graph.edges.remove(&edge(11));
    let named = |of, name: &str| [("it".to_owned(), End::new(node(of), name))].into();
    inner.inputs = named(5, "notes");
    inner.outputs = named(2, "out");
    inner.parameters = named(2, "level");

    let mut outer = Group {
        outputs: [("sound".to_owned(), End::new(group(20), "it"))].into(),
        parameters: [("volume".to_owned(), End::new(group(20), "it"))].into(),
        ..Group::default()
    };
    outer.graph.groups.insert(group(20), inner);

    let mut graph = graph(
        [(3, spec(sink::NAME)), (6, spec("wave"))],
        [
            (
                11,
                Edge::new((group(21), OUT_OF_GROUP), (node(3), sink::IN)),
            ),
            (
                14,
                Edge::new(
                    (node(6), CV_OUT),
                    Target::parameter(group(21), Key::<Ratio>::new("volume"), CvAction::Moves),
                ),
            ),
        ],
    );
    graph.groups.insert(group(21), outer);
    edited(&graph, [])
}

const OUT_OF_GROUP: Key<AudioOutput> = Key::new("sound");

#[test]
fn an_edge_leads_through_the_names_of_groups_in_groups() {
    let graph = nested();
    assert_eq!(refusals(&graph), []);
    assert_eq!(graph.all_nodes().len(), 6);
    assert_eq!(graph.all_edges().len(), 5);
    assert_eq!(graph.all_groups().len(), 2);
    let outer = &graph.groups[&group(21)];
    let volume = outer.resolve("volume", EndKind::Parameter);
    assert_eq!(volume, Some((node(2), "level")));
    assert_eq!(outer.resolve("volume", EndKind::Output), None);

    // A node in a group can be addressed directly as well, but takes only one edge.
    let direct = Edge::new(
        (node(6), CV_OUT),
        Target::parameter(node(2), LEVEL, CvAction::Moves),
    );
    let add = Change::AddEdge {
        id: edge(15),
        edge: direct,
        group: None,
    };
    assert_eq!(
        texts(&refused(&graph, [add])),
        ["edge 000000000000f: edge 000000000000e leads to the same place"]
    );
}

#[test]
fn a_name_that_leads_nowhere_is_refused() {
    let mut graph = nested();
    let outer = graph.groups.get_mut(&group(21)).expect("it is there");
    // The node is there, but not in this group itself. The other group has no such name.
    outer.inputs = [
        ("a".to_owned(), End::new(node(5), "notes")),
        ("b".to_owned(), End::new(group(20), "notes")),
    ]
    .into();
    let inner = outer.graph.groups.get_mut(&group(20)).expect("it is there");
    inner
        .outputs
        .insert("c".to_owned(), End::new(node(2), "in"));
    assert_eq!(
        texts(&refusals(&graph)),
        [
            "group 000000000000m gives a name to \"in\" of node 0000000000002, which it does not have",
            "group 000000000000n gives a name to \"notes\" of node 0000000000005, which it does not have",
            "group 000000000000n gives a name to \"notes\" of group 000000000000m, which it does not have",
        ]
    );
}

#[test]
fn an_id_is_there_once_in_all_groups_and_kinds() {
    let mut graph = nested();
    graph.nodes.insert(node(20), spec("mix"));
    graph.nodes.insert(node(1), spec("mix"));
    let mut twice: Vec<_> = refusals(&graph)
        .into_iter()
        .map(|refusal| match refusal {
            Refusal::IdInUse(id) => id.get(),
            other => panic!("{other}"),
        })
        .collect();
    twice.sort_unstable();
    assert_eq!(twice, [1, 20]);
}

#[test]
fn an_edit_makes_all_of_its_changes_or_none() {
    let graph = voice();
    let add = |id| Change::AddNode {
        id: node(id),
        node: spec("mix"),
        group: None,
    };
    // A change finds what the ones before it have left.
    let changes = [add(6), Change::RemoveNode { id: node(6) }, add(6)];
    assert_eq!(edited(&graph, changes).nodes[&node(6)].type_name, "mix");

    let refusals = refused(
        &graph,
        [
            add(7),
            // An edge has this id.
            add(10),
            Change::RemoveEdge { id: edge(99) },
        ],
    );
    assert_eq!(
        refusals,
        [
            Refusal::IdInUse(Id::Node(node(10))),
            Refusal::NotThere(Id::Edge(edge(99))),
        ]
    );
    assert_eq!(
        refusals[0].to_string(),
        "the id of node 000000000000a is in use"
    );
    assert_eq!(refusals[1].to_string(), "there is no edge 0000000000033");
}

#[test]
fn every_change_of_something_that_is_not_there_is_refused() {
    let (node, edge, group) = (node(99), edge(99), group(99));
    let way = || Edge::new((node, OUT), (node, IN));
    let changes = [
        Change::ReplaceNode {
            id: node,
            node: spec("mix"),
        },
        Change::RemoveNode { id: node },
        Change::ChangeSettings {
            id: node,
            settings: Values::new(),
        },
        Change::ClearNode { id: node },
        Change::AddNode {
            id: node,
            node: spec("mix"),
            group: Some(group),
        },
        Change::ReplaceEdge {
            id: edge,
            edge: way(),
        },
        Change::RemoveEdge { id: edge },
        Change::AddEdge {
            id: edge,
            edge: way(),
            group: Some(group),
        },
        Change::ReplaceGroup {
            id: group,
            group: Group::default(),
        },
        Change::RemoveGroup { id: group },
    ];
    let wanted = [
        Id::Node(node),
        Id::Node(node),
        Id::Node(node),
        Id::Node(node),
        Id::Group(group),
        Id::Edge(edge),
        Id::Edge(edge),
        Id::Group(group),
        Id::Group(group),
        Id::Group(group),
    ];
    assert_eq!(refused(&nested(), changes), wanted.map(Refusal::NotThere));
}

#[test]
fn what_is_removed_takes_its_edges_and_names_along() {
    let graph = nested();
    // The level has a name in both groups, and edges inside and outside of them.
    let without = edited(&graph, [Change::RemoveNode { id: node(2) }]);
    let outer = &without.groups[&group(21)];
    let inner = &outer.graph.groups[&group(20)];
    assert!(outer.outputs.is_empty() && outer.parameters.is_empty());
    assert!(inner.outputs.is_empty() && inner.parameters.is_empty());
    assert_eq!(inner.inputs.len(), 1);
    let edges: Vec<_> = without.all_edges().into_keys().collect();
    assert_eq!(edges, [edge(12), edge(13)]);
    assert_eq!(refusals(&without), []);

    let without = edited(&graph, [Change::RemoveGroup { id: group(20) }]);
    assert!(without.groups[&group(21)].outputs.is_empty());
    assert!(without.all_edges().is_empty());
    assert_eq!(
        without.all_nodes().into_keys().collect::<Vec<_>>(),
        [node(3), node(6)]
    );

    let without = edited(&graph, [Change::RemoveEdge { id: edge(12) }]);
    assert_eq!(without.all_edges().len(), 4);
}

#[test]
fn what_is_removed_together_goes_as_one_after_the_other() {
    let graph = nested();
    let is_there = |graph: &Graph, change: &Change| match change {
        Change::RemoveNode { id } => graph.all_nodes().contains_key(id),
        Change::RemoveEdge { id } => graph.all_edges().contains_key(id),
        Change::RemoveGroup { id } => graph.all_groups().contains_key(id),
        _ => panic!("nothing else is removed"),
    };
    let nodes = graph.all_nodes().into_keys();
    let nodes = nodes.map(|id| Change::RemoveNode { id });
    let edges = graph.all_edges().into_keys();
    let edges = edges.map(|id| Change::RemoveEdge { id });
    let groups = graph.all_groups().into_keys();
    let groups = groups.map(|id| Change::RemoveGroup { id });
    let all: Vec<_> = nodes.chain(edges).chain(groups).collect();
    let mut refused_edits = 0;
    let (count, choices) = (all.len().pow(3), all.len());
    for number in 0..count {
        // Any three of them in any order, also one of them twice.
        let places = [number, number / choices, number / choices.pow(2)];
        let changes = places.map(|place| all[place % choices].clone());
        let mut one_by_one = graph.clone();
        let mut lost = 0;
        for change in changes.clone() {
            if is_there(&one_by_one, &change) {
                one_by_one = edited(&one_by_one, [change]);
            } else {
                lost += 1;
            }
        }
        if lost == 0 {
            assert_eq!(edited(&graph, changes), one_by_one);
        } else {
            refused_edits += 1;
            assert_eq!(refused(&graph, changes.clone()).len(), lost, "{changes:?}");
        }
    }
    assert!((1..count).contains(&refused_edits));
}

#[test]
fn a_node_that_is_replaced_keeps_its_edges() {
    let graph = nested();
    let mix = Change::ReplaceNode {
        id: node(2),
        node: spec("mix"),
    };
    // They lead to inputs and a parameter that a mix does not have.
    assert_eq!(refused(&graph, [mix]).len(), 4);
    let other = Change::ReplaceNode {
        id: node(2),
        node: spec("level").with_value(LEVEL, Ratio(0.5)),
    };
    let replaced = edited(&graph, [other]);
    assert_eq!(replaced.all_edges(), graph.all_edges());

    let settings = Values::new().with(simple::SUPPORTS, Supported::Stereo);
    let changes = [
        Change::ChangeSettings {
            id: node(2),
            settings: settings.clone(),
        },
        Change::ClearNode { id: node(2) },
    ];
    let after = edited(&graph, changes);
    let mut expected = graph.all_nodes()[&node(2)].clone();
    expected.settings = settings;
    assert_eq!(*after.all_nodes()[&node(2)], expected);

    let quieter = Edge::new((node(1), OUT), (node(2), IN)).with_gain(Ratio(0.5));
    let change = Change::ReplaceEdge {
        id: edge(10),
        edge: quieter.clone(),
    };
    assert_eq!(*edited(&graph, [change]).all_edges()[&edge(10)], quieter);
}

#[test]
fn a_group_comes_and_goes_with_all_ids_in_it() {
    let graph = nested();
    let outer = &graph.groups[&group(21)];
    let copy = |id| Change::AddGroup {
        id: group(id),
        group: outer.clone(),
        parent: None,
    };
    // The nodes, the edges and the group in it.
    let refusals = refused(&graph, [copy(22)]);
    assert_eq!(refusals.len(), 4 + 3 + 1);

    let removed = edited(&graph, [Change::RemoveGroup { id: group(21) }, copy(22)]);
    assert_eq!(removed.groups[&group(22)], *outer);

    // The same ids can come back in the same place.
    let same = Change::ReplaceGroup {
        id: group(21),
        group: outer.clone(),
    };
    assert_eq!(edited(&graph, [same]), graph);
    let mut other = Group::default();
    other.graph.nodes.insert(node(3), spec("mix"));
    let taken = Change::ReplaceGroup {
        id: group(21),
        group: other,
    };
    // The one before is still there for the changes after it.
    let clear = |id| Change::ClearNode { id };
    let mut changes = vec![taken];
    changes.extend(outer.graph.all_nodes().into_keys().map(clear));
    assert_eq!(
        refused(&graph, changes),
        [Refusal::IdInUse(Id::Node(node(3)))]
    );

    let deep = Change::AddNode {
        id: node(7),
        node: spec("tone").with_value(PITCH, Hertz(220.0)),
        group: Some(group(20)),
    };
    let graph = edited(&graph, [deep]);
    let inner = &graph.groups[&group(21)].graph.groups[&group(20)];
    assert!(inner.graph.nodes.contains_key(&node(7)));
}

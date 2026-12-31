//! Latency: what the core lines up, what it says about it, and how messages and edits move with it.

use std::ops::Range;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use tonemill_core::audio::AudioIo;
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core, EditErrorReason, PrepareError, SendError, When};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit, Refusal};
use tonemill_core::graph::{CvAction, Edge, EdgeId, End, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session,
    Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Hertz, Ratio};
use tonemill_core::{
    Amount, Audio, AudioMut, Chord, Flicks, Layout, Meter, NoteAction, NoteId, Pitch, PitchClass,
    Position, Sample, SampleRate, Tempo, TempoLine, Transport,
};

use crate::simple;
use crate::simple::{
    BY, By, CV_OUT, Carried, IN, INS, LAYOUT, LEVEL, NOTES, NOTES_OUT, OUT, PITCH, PLAIN_CV,
    PLAIN_CV_OUT, QUIET, SECONDS, SIDECHAIN, registry,
};

/// Of a control step, which is the latency of a source, and of a fade.
const STEP: usize = 32;
const FADE: usize = 480;

const SOURCE: u64 = 1;
const SINK: u64 = 2;
const LATE: u64 = 3;
const MIX: u64 = 4;
const HARMONY: u64 = 5;
const TONE: u64 = 6;
const BEATS: u64 = 7;
const MASTER: u64 = 20;
const GUIDE: u64 = 21;

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(sample: usize) -> Flicks {
    Flicks::from_sample(sample as u64, rate())
}

fn samples(time: Flicks) -> usize {
    usize::try_from(time.sample(rate())).expect("a short time")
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

fn late(by: By) -> NodeSpec {
    NodeSpec::new("late").with_setting(BY, by)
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

fn into_mix(from: u64, number: u32) -> Edge {
    Edge::new((NodeId::new(from), OUT), (NodeId::new(MIX), INS.at(number)))
}

/// What another node adds to the mix takes away what this one adds.
fn against(from: u64) -> Edge {
    // Each input of a mix counts by its number.
    let [one, other] = [0, 1].map(simple::weight::<f32>);
    into_mix(from, 1).with_gain(Ratio(f64::from(-one / other)))
}

fn changes_to(by: By) -> Vec<Change> {
    let settings = late(by).settings;
    vec![Change::ChangeSettings {
        id: NodeId::new(LATE),
        settings,
    }]
}

fn types() -> Registry<f32> {
    let mut types = registry();
    types.insert(Chooser).expect("a new name");
    types.insert(Guide).expect("a new name");
    types
}

fn core() -> Core<f32> {
    Core::new(Session::new(rate()), types())
}

fn graph(changes: Vec<Change>) -> Graph {
    let mut graph = Graph::default();
    let applied = Edit::new(changes).apply(&mut graph, &types(), &Session::new(rate()));
    applied.expect("it makes sense");
    graph
}

/// Says which latency the core has from this edit on.
fn send(control: &mut ControlSide<f32>, time: usize, changes: Vec<Change>) -> Flicks {
    let ready = control.preparer().expect("nothing is withdrawn");
    let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
    let expected = edit.latency();
    let sent = control.send_edit(edit, at(time)).expect("there is room");
    assert_eq!([sent.latency, control.latency()], [expected; 2]);
    sent.latency
}

/// Every source gives a sound that follows from the sample, and every sink is heard.
struct Device {
    sound: fn(usize) -> f32,
    first: usize,
    heard: Vec<f32>,
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for channel in sound.channels_mut() {
            for (sample, place) in channel.iter_mut().zip(self.first + first..) {
                *sample = (self.sound)(place);
            }
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, first: usize, sound: Audio<'_, f32>) {
        let channel = sound.channel(0).expect("a sink has sound");
        let first = self.first + first;
        for (sum, sample) in self.heard[first..].iter_mut().zip(channel) {
            *sum += sample;
        }
    }
}

/// A sound without a period that a test could hit by chance.
fn noise(sample: usize) -> f32 {
    let place = u16::try_from(sample * sample % 1009).expect("below 1009");
    f32::from(place) / 1009.0 - 0.5
}

/// A straight line, in whole numbers.
fn ramp(sample: usize) -> f32 {
    f32::from(u16::try_from(sample).expect("a short time"))
}

fn play_with(
    graph: &Graph,
    sound: fn(usize) -> f32,
    end: usize,
    messages: impl FnOnce(&mut ControlSide<f32>),
) -> Vec<f32> {
    let (mut control, mut audio) = core().start(graph).expect("a right graph");
    messages(&mut control);
    let mut device = Device {
        sound,
        first: 0,
        heard: vec![0.0; end],
    };
    // In calls that have nothing in common with control steps.
    while device.first < end {
        let frames = (end - device.first).min(147);
        let used = allocation_counter::measure(|| audio.compute(frames, &mut device));
        assert_eq!((used.count_total, used.count_current), (0, 0));
        device.first += frames;
    }
    let told = control.take_conditions();
    let is_expected = |told: &Condition| {
        matches!(
            told,
            Condition::EditApplied { .. } | Condition::EditOver { .. }
        )
    };
    assert!(told.iter().all(is_expected), "{told:?}");
    device.heard
}

fn send_note(control: &mut ControlSide<f32>, to: u64, id: u64, [from, end]: [usize; 2]) {
    let pitch = Pitch::new(60.0).expect("in range");
    let (id, velocity) = (NoteId(id), Amount::ONE);
    let start = NoteAction::Start {
        id,
        pitch,
        velocity,
    };
    let node = NodeId::new(to);
    control.send_note(node, at(from), start).expect("room");
    let end_of_note = NoteAction::End { id, velocity };
    control.send_note(node, at(end), end_of_note).expect("room");
}

/// Two ways to the mix, one of them through the late node, for sound, for notes and for CV. Each
/// ends in a sound that the other one takes away.
fn sound_and_copy(by: By) -> Graph {
    graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(by)),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, into_mix(LATE, 0)),
        edge(12, against(SOURCE)),
        edge(13, way(MIX, SINK)),
    ])
}

fn notes_and_copy(by: By) -> Graph {
    let notes =
        |from: u64, to: u64| Edge::new((NodeId::new(from), NOTES_OUT), (NodeId::new(to), NOTES));
    graph(vec![
        plain(5, "harmony"),
        node(LATE, late(by)),
        mono(6, "tone"),
        mono(7, "tone"),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, notes(5, LATE)),
        edge(11, notes(LATE, 6)),
        edge(12, notes(5, 7)),
        edge(13, into_mix(6, 0)),
        edge(14, against(7)),
        edge(15, way(MIX, SINK)),
    ])
}

/// The CV comes from an output of this name of the node 5.
fn cv_and_copy(by: By, from: Change, name: &'static str) -> Graph {
    let cv = |from: u64, name: &str, to: u64| {
        let from = End::new(NodeId::new(from), name);
        Edge::new(from, (NodeId::new(to), PLAIN_CV))
    };
    graph(vec![
        mono(SOURCE, source::NAME),
        from,
        node(LATE, late(by)),
        plain(6, "to audio"),
        plain(7, "to audio"),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, cv(5, name, LATE)),
        edge(11, cv(LATE, PLAIN_CV_OUT.name(), 6)),
        edge(12, cv(5, name, 7)),
        edge(13, into_mix(6, 0)),
        edge(14, against(7)),
        edge(15, way(MIX, SINK)),
    ])
}

/// Each of these cancels before an edit that makes the late way longer or shorter, and again once
/// its fades are over.
fn check_that_it_cancels(
    what: &str,
    sound: fn(usize) -> f32,
    own: impl Fn(By) -> Graph,
    bys: &[By],
    messages: fn(&mut ControlSide<f32>),
) {
    const EDIT: usize = 2500;
    for &from in bys {
        for &to in bys {
            let mut graph = own(from);
            let heard = play_with(&graph, sound, 7000, |control| {
                messages(control);
                send(control, EDIT, changes_to(to));
            });
            // Nothing is left of the edit when the sound of its moment has come through and faded. CV
            // has faded at the end of a control step.
            let latency = STEP + from.samples().max(to.samples());
            let over = (EDIT + latency + FADE).next_multiple_of(STEP);
            let is_quiet = |heard: &[f32]| heard.iter().all(|sample| *sample == 0.0);
            // A straight line of CV is none before the source has faded in.
            assert!(is_quiet(&heard[1100..EDIT]), "{what}: {from:?} at first");
            let after = heard[over..].iter().position(|sample| *sample != 0.0);
            assert_eq!(after, None, "{what}: from {from:?} to {to:?}");

            // There is something that it takes away.
            let changes = Edit::new([Change::RemoveEdge {
                id: EdgeId::new(if graph.edges.len() == 4 { 12 } else { 14 }),
            }]);
            let applied = changes.apply(&mut graph, &types(), &Session::new(rate()));
            applied.expect("it is there");
            let alone = play_with(&graph, sound, 7000, messages);
            assert!(!is_quiet(&alone[2000..EDIT]) && !is_quiet(&alone[over..]));
        }
    }
}

#[test]
fn a_sound_cancels_its_copy_on_a_way_with_other_latency() {
    check_that_it_cancels("sound", noise, sound_and_copy, By::ALL, |_| ());
}

#[test]
fn notes_cancel_their_copies_on_a_way_with_other_latency() {
    check_that_it_cancels("notes", noise, notes_and_copy, By::ALL, |control| {
        for note in 0..60 {
            let from = 40 + 110 * usize::try_from(note).expect("a few");
            send_note(control, 5, note, [from, from + 95]);
        }
    });
}

#[test]
fn straight_cv_cancels_its_copy_at_every_latency_and_cv_with_corners_at_whole_steps() {
    let straight = |by| {
        let follower = plain(5, "follower");
        let mut graph = cv_and_copy(by, follower, PLAIN_CV_OUT.name());
        let applied = Edit::new([edge(16, way(SOURCE, 5))]).apply(
            &mut graph,
            &types(),
            &Session::new(rate()),
        );
        applied.expect("it makes sense");
        graph
    };
    check_that_it_cancels("straight CV", ramp, straight, By::ALL, |_| ());
    let corners = |by| cv_and_copy(by, plain(5, "wave"), CV_OUT.name());
    check_that_it_cancels("CV with corners", ramp, corners, &[By::TwoSteps], |_| ());
}

/// A piece behind a node: an instrument that ducks under its sound, CV, clicks on the beats, a guide
/// who hears the music as late as that sound, and a level for all of it.
fn piece(behind: NodeSpec) -> Graph {
    graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, behind),
        mono(TONE, "tone"),
        plain(BEATS, "beats"),
        plain(8, "wave"),
        plain(9, "level"),
        plain(MIX, "mix"),
        plain(MASTER, "level"),
        plain(GUIDE, "guide"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, into_mix(LATE, 0)),
        edge(
            12,
            Edge::new((NodeId::new(LATE), OUT), (NodeId::new(TONE), SIDECHAIN)),
        ),
        edge(13, way(TONE, 9)),
        edge(
            14,
            Edge::new(
                (NodeId::new(8), CV_OUT),
                Target::parameter(NodeId::new(9), LEVEL, CvAction::Moves),
            ),
        ),
        edge(15, into_mix(9, 1)),
        edge(16, into_mix(BEATS, 2)),
        edge(17, way(MIX, MASTER)),
        edge(18, way(MASTER, SINK)),
        edge(19, way(LATE, GUIDE)),
        edge(22, into_mix(GUIDE, 3)),
    ])
}

/// What an application sends.
type Messages<'a> = &'a dyn Fn(&mut ControlSide<f32>);

/// What sounds behind latency is what sounds without it, only later: each message, the transport and
/// each edit come to a node as much later as its sound does.
#[test]
fn everything_moves_with_the_sound() {
    let [tone, beats, master] = [TONE, BEATS, MASTER].map(NodeId::new);
    let faster = |time| {
        let (tempo, meter) = (Tempo::from_bpm(1500), Meter::new(3, 4));
        let transport = Transport::new(rate(), tempo.expect("not 0"), meter.expect("valid"));
        transport.started(at(time))
    };
    let sharp = |control: &mut ControlSide<f32>| {
        for (id, note) in (0..).zip([[700, 1500], [1111, 2222], [3000, 3050], [3700, 4500]]) {
            send_note(control, TONE, id, note);
        }
        let chord = |pitch| Chord::new(PitchClass::from(pitch), []).expect("few pitches");
        let chord = NoteAction::Chord {
            present: chord(Pitch::new(60.0).expect("in range")),
            next: Some((chord(Pitch::new(67.0).expect("in range")), at(2505))),
        };
        let guide = NodeId::new(GUIDE);
        control.send_note(guide, at(2100), chord).expect("room");
        control.send_transport(faster(1000)).expect("room");
        let tempo = |bpm| Tempo::from_bpm(bpm).expect("not 0");
        let line = TempoLine {
            from: tempo(1500),
            to: tempo(3000),
            over: at(1000),
        };
        let faster_yet = faster(1000).with_tempo(at(1300), line);
        control.send_transport(faster_yet).expect("room");
        send(control, 1801, vec![Change::ClearNode { id: tone }]);
        // A mute on a beat, whose fade the second edit meets on its way.
        send(control, 2920, vec![Change::RemoveNode { id: beats }]);
        send(control, 3112, vec![Change::ClearNode { id: master }]);
    };
    let moving = |control: &mut ControlSide<f32>| {
        sharp(control);
        let curve = |to| {
            let points = [Point::new(at(2400), to, Shape::SShaped)];
            Curve::new(at(1300), points).expect("a possible curve")
        };
        let up = curve(Hertz(2000.0));
        control.send_curve(tone, PITCH, &up).expect("room");
        let points = [Point::new(at(4000), Ratio(0.1), Shape::Linear)];
        let down = Curve::new(at(2700), points).expect("a possible curve");
        let id = EdgeId::new(15);
        control.send_gain_curve(id, &down).expect("room");
        control
            .send_value(master, LEVEL, at(4100), Ratio(0.3))
            .expect("room");
    };
    // What moves has a corner at the end of each control step, so it stays the same only where it
    // comes by whole steps later.
    let cases: [(Messages<'_>, &[By]); 2] = [(&sharp, By::ALL), (&moving, &[By::TwoSteps])];
    for (messages, bys) in cases {
        for &by in bys {
            let mut without = piece(NodeSpec::new("level"));
            let mut behind = piece(late(by));
            if bys.len() > 1 {
                // The CV has corners as well.
                for graph in [&mut without, &mut behind] {
                    graph.edges.remove(&EdgeId::new(14));
                }
            }
            let [without, behind] =
                [without, behind].map(|graph| play_with(&graph, noise, 6000, messages));
            assert!(
                behind[..STEP + by.samples()]
                    .iter()
                    .all(|sample| *sample == 0.0)
            );
            let pairs = behind[by.samples()..].iter().zip(&without);
            let other = pairs.map(|(behind, without)| behind.to_bits() != without.to_bits());
            assert_eq!(other.into_iter().position(|other| other), None, "{by:?}");
        }
    }
}

/// Each edit brings another late node, and others look back further or less far at the nodes that stay. The
/// places and the memory of what goes come back, also where the next edit does not wait for the fades.
#[test]
fn a_long_session_of_edits_takes_no_more_and_more_memory() {
    let cv = |by| cv_and_copy(by, plain(5, "wave"), CV_OUT.name());
    let graphs = [
        sound_and_copy(By::One),
        notes_and_copy(By::One),
        cv(By::One),
        piece(late(By::One)),
    ];
    for (place, graph) in graphs.iter().enumerate() {
        let (mut control, mut audio) = core().start(graph).expect("a right graph");
        let mut device = Device {
            sound: noise,
            first: 0,
            heard: vec![0.0; 1500],
        };
        let mut session = || {
            let used = allocation_counter::measure(|| {
                for edit in 0..40 {
                    let mut changes = changes_to(By::ALL[edit % By::ALL.len()]);
                    if edit % 2 == 0 {
                        changes.extend(graph.edges.iter().flat_map(|(&id, way)| {
                            [Change::RemoveEdge { id }, edge(id.get(), way.clone())]
                        }));
                    }
                    let ready = control.preparer().expect("nothing is withdrawn");
                    let ready = ready.prepare(Edit::new(changes)).expect("it makes sense");
                    let sent = control.send_edit(ready, When::Now);
                    sent.expect("there is room");
                    audio.compute(if edit % 4 == 0 { 1500 } else { 100 }, &mut device);
                    drop(control.take_conditions());
                }
                // It is known for a minute what was heard when.
                for _ in 0..61 * 32 {
                    audio.compute(1500, &mut device);
                }
                drop(control.take_conditions());
            });
            used.bytes_current
        };
        // By then, each list is as long as it gets.
        session();
        assert_eq!(session(), 0, "bytes, graph {place}");
    }
}

/// After an edit that takes latency away, somebody still looks back to the memory from before it, on one way
/// for longer than on others. Meanwhile a node goes that had such memory, and the next one comes in its place.
/// When the memory goes back, the new one keeps its own. That does not reach the sink, as it would wait for the
/// others then and come too late for this. What notices a wrong name for the place is the check of the core
/// with debug assertions.
#[test]
fn the_memory_of_a_node_goes_back_when_another_one_is_in_its_place() {
    let [goes, short, both, comes] = [30, 31, 32, 33];
    let to = |from, number| {
        let input = (NodeId::new(both), INS.at(number));
        Edge::new((NodeId::new(from), OUT), input)
    };
    // Each takes longer than a fade.
    let long = 50..54;
    let mut changes: Vec<_> = long
        .clone()
        .flat_map(|id| {
            let before = if id == long.start { SOURCE } else { id - 1 };
            [
                node(id, late(By::MoreThanAFade)),
                edge(id + 10, way(before, id)),
            ]
        })
        .collect();
    changes.extend([
        mono(SOURCE, source::NAME),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, into_mix(SOURCE, 0)),
        edge(11, into_mix(long.end - 1, 1)),
        edge(12, way(MIX, SINK)),
        // This does not lead to the sink, so it does not wait for what does.
        plain(goes, "level"),
        node(short, late(By::Hundred)),
        plain(both, "mix"),
        edge(40, way(SOURCE, goes)),
        edge(41, way(goes, short)),
        edge(42, to(goes, 0)),
        edge(43, to(short, 1)),
    ]);
    let remove = |id| Change::RemoveNode {
        id: NodeId::new(id),
    };
    let edits = [
        vec![
            remove(long.end - 1),
            edge(13, into_mix(long.end - 2, 1)),
            Change::ChangeSettings {
                id: NodeId::new(short),
                settings: late(By::One).settings,
            },
        ],
        vec![remove(goes)],
        vec![
            plain(comes, "level"),
            edge(44, way(SOURCE, comes)),
            edge(45, way(comes, short)),
            edge(46, to(comes, 0)),
        ],
    ];
    let (mut control, mut audio) = core().start(&graph(changes)).expect("a right graph");
    let mut device = Device {
        sound: noise,
        first: 0,
        heard: vec![0.0; 10_000],
    };
    let mut play = |device: &mut Device| {
        audio.compute(STEP, device);
        device.first += STEP;
    };
    while device.first < 4000 {
        play(&mut device);
    }
    drop(control.take_conditions());
    for changes in edits {
        send(&mut control, device.first, changes);
        let is_over = |told: &Condition| matches!(told, Condition::EditOver { .. });
        while !control.take_conditions().iter().any(is_over) {
            play(&mut device);
        }
    }
    while device.first + STEP <= device.heard.len() {
        play(&mut device);
    }
    // Both ways into the mix are as late as the three that are left.
    let late = STEP + 3 * By::MoreThanAFade.samples();
    let [one, other] = [0, 1].map(simple::weight::<f32>);
    let heard = device.heard.iter().enumerate();
    for (sample, heard) in heard.take(device.first).skip(8000) {
        let expected = (one + other) * noise(sample - late);
        assert!((heard - expected).abs() < 1e-6, "{heard} at {sample}");
    }
}

/// Gives the place of its choice in the list of all as sound.
struct Chooser;

struct ChooserNode {
    output: Place<AudioOutput>,
    choice: Place<Carried>,
}

const CHOICE: Key<Carried> = Key::new("choice");

impl NodeType for Chooser {
    type Settings = ();

    fn name(&self) -> &'static str {
        "chooser"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let choice = Description::choice(CHOICE, "What it gives.", Carried::Plain)?;
        Ok(NodeDescription::new()
            .with_audio_input(
                IN,
                "The sound that it lets wait.",
                Channels::Fixed(Layout::mono()),
            )
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            )
            .with_parameters(Descriptions::parameters([choice])?))
    }
}

impl MakeNode<f32> for Chooser {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<f32>, NodeError> {
        Ok(ChooserNode {
            output: start.place(OUT)?,
            choice: start.place(CHOICE)?,
        })
    }
}

impl Node<f32> for ChooserNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, f32>) {
        let choice = stretch.parameter(self.choice).now;
        let place = Carried::ALL.iter().position(|one| *one == choice);
        let place = u8::try_from(place.expect("one of them")).expect("a few");
        let mut output = stretch.output(self.output);
        for channel in output.channels_mut() {
            channel.fill(f32::from(place));
        }
    }
}

/// Says where the music is, and gives a click for each note and where a chord begins of which it was
/// told before.
struct Guide;

struct GuideNode {
    output: Place<AudioOutput>,
    next: Option<Flicks>,
}

impl NodeType for Guide {
    type Settings = ();

    fn name(&self) -> &'static str {
        "guide"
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
            .with_audio_input(IN, "The sound that it lets wait.", mono())
            .with_note_input(NOTES, "The notes that it hears.")
            .with_audio_output(OUT, "The sound that it gives.", mono()))
    }
}

impl MakeNode<f32> for Guide {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<f32>, NodeError> {
        Ok(GuideNode {
            output: start.place(OUT)?,
            next: None,
        })
    }
}

impl Node<f32> for GuideNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, f32>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let (transport, first) = (piece.transport(), piece.sample());
            let mut clicks = 0.0;
            for event in piece.notes() {
                match event.action {
                    NoteAction::Start { .. } => clicks += 1.0,
                    NoteAction::Chord { next, .. } => self.next = next.map(|(_, time)| time),
                    _ => {}
                }
            }
            let next = self.next.map(|next| next.sample(rate()));
            let mut output = piece.output(self.output);
            let [output] = output.channel_array_mut().expect("mono");
            for (output, sample) in output.iter_mut().zip(first..) {
                *output = f32::from_f64(simple::place(transport, sample));
                if next == Some(sample) {
                    *output += 1.0;
                }
            }
            output[0] += clicks;
        }
    }
}

/// Numbers go in straight lines between the ends of control steps, also where the latency ends within
/// a step. Between two choices there is nothing.
#[test]
fn a_choice_behind_latency_passes_no_other_ones() {
    const CHOSEN: usize = 2000;
    for &by in By::ALL {
        let changes = vec![
            mono(SOURCE, source::NAME),
            node(LATE, late(by)),
            plain(TONE, "chooser"),
            mono(SINK, sink::NAME),
            edge(10, way(SOURCE, LATE)),
            edge(11, way(LATE, TONE)),
            edge(12, way(TONE, SINK)),
        ];
        let (mut control, mut audio) = core().start(&graph(changes)).expect("right");
        let last = *Carried::ALL.last().expect("some");
        let sent = control.send_value(NodeId::new(TONE), CHOICE, at(CHOSEN), last);
        sent.expect("room");
        let mut device = Device {
            sound: noise,
            first: 0,
            heard: vec![0.0; 4000],
        };
        audio.compute(4000, &mut device);
        // It counts for the whole control step in which it comes, and for each one of the reader into
        // which some of that step falls.
        let heard = device.heard.iter().position(|sample| *sample != 0.0);
        let heard = heard.expect("it is chosen");
        let time = CHOSEN + STEP + by.samples();
        assert!(
            (time - 2 * STEP + 1..=time).contains(&heard),
            "{by:?}: {heard}"
        );
        let same = vec![5.0; device.heard.len() - heard];
        assert_eq!(device.heard[heard..], same, "{by:?}");
    }
}

/// An instrument that hears the music as late as a sound that leads to it.
fn late_voice(by: By) -> Graph {
    graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(by)),
        mono(TONE, "tone"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(
            11,
            Edge::new((NodeId::new(LATE), OUT), (NodeId::new(TONE), SIDECHAIN)),
        ),
        edge(12, way(TONE, SINK)),
    ])
}

/// Plays without a source, sends what there is to send before each control step, and says what is
/// heard and how many notes found no room.
fn play_voice(
    core: Core<f32>,
    graph: &Graph,
    mut messages: impl FnMut(&mut ControlSide<f32>, usize),
) -> (Vec<f32>, u64) {
    let (mut control, mut audio) = core.start(graph).expect("a right graph");
    let mut device = Device {
        sound: |_| 0.0,
        first: 0,
        heard: vec![0.0; 100 * STEP],
    };
    while device.first < device.heard.len() {
        messages(&mut control, device.first);
        let used = allocation_counter::measure(|| audio.compute(STEP, &mut device));
        assert_eq!((used.count_total, used.count_current), (0, 0));
        device.first += STEP;
    }
    let dropped = control.take_conditions().into_iter();
    let dropped = dropped.map(|condition| match condition {
        Condition::NotesDropped { count, .. } => count,
        _ => 0,
    });
    (device.heard, dropped.sum())
}

fn first_heard(heard: &[f32]) -> Option<usize> {
    heard.iter().position(|sample| *sample != 0.0)
}

/// A note keeps its place in the queue until it is heard. So an application learns at once that there is
/// no room for more, and none is lost on its way.
#[test]
fn notes_behind_latency_wait_in_the_queue_until_they_are_heard() {
    const ROOM: usize = 64;
    const START: usize = 30 * STEP;
    let by = By::MoreThanAFade;
    let mut sent = 0;
    let core = core().with_queue_size(ROOM);
    let (heard, dropped) = play_voice(core, &late_voice(by), |control, time| {
        if time < START {
            return;
        }
        let tone = NodeId::new(TONE);
        while sent < 3 * ROOM as u64 {
            match control.send_note(tone, at(time), start_note(sent)) {
                Ok(()) => sent += 1,
                Err(error) => {
                    assert!(matches!(error, SendError::Full), "{error}");
                    break;
                }
            }
        }
        // Each time that so many are heard, the next ones find room.
        let rounds = (time - START) / (by.samples() + STEP) + 1;
        assert_eq!(sent, (rounds.min(3) * ROOM) as u64, "at {time}");
    });
    assert_eq!((sent, dropped), (3 * ROOM as u64, 0));
    assert_eq!(first_heard(&heard), Some(START + STEP + by.samples()));
}

fn start_note(id: u64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(60.0).expect("in range"),
        velocity: Amount::ONE,
    }
}

/// The instrument behind latency, with notes that come through a node beside that.
fn harmony_behind(by: By) -> Graph {
    let mut graph = late_voice(by);
    let harmony = NodeId::new(HARMONY);
    graph.nodes.insert(harmony, NodeSpec::new("harmony"));
    let tone = NodeId::new(TONE);
    let edges = [
        Edge::new((harmony, NOTES_OUT), (tone, NOTES)),
        Edge::new((harmony, SECONDS), (tone, QUIET.at(0))),
        Edge::new((harmony, SECONDS), (tone, QUIET.at(1))),
    ];
    graph.edges.extend((20..).map(EdgeId::new).zip(edges));
    graph
}

/// What a node gives is kept until its time is heard. More notes than there is room for are reported,
/// and none of those that sound goes on for ever, although its end is among those that found no room.
#[test]
fn notes_that_find_no_room_behind_latency_are_reported_and_end() {
    const EACH: usize = 4;
    const START: usize = 10 * STEP;
    // Longer than the way of a note, in which an output can fill some control steps but not all.
    const END: usize = START + 30 * STEP;
    let by = By::MoreThanAFade;
    let session = Session::new(rate()).with_note_events(EACH);
    let core = Core::new(session, types());
    let (heard, dropped) = play_voice(core, &harmony_behind(by), |control, time| {
        for id in 0..EACH as u64 / 2 {
            let id = (time as u64 / STEP as u64) * EACH as u64 + id;
            let action = match time {
                START..END => start_note(id),
                _ if (END..END + 30 * STEP).contains(&time) => NoteAction::End {
                    id: NoteId(id - 30 * EACH as u64),
                    velocity: Amount::ONE,
                },
                _ => return,
            };
            let sent = control.send_note(NodeId::new(HARMONY), at(time), action);
            sent.expect("room");
        }
    });
    assert!(dropped > 0);
    assert_eq!(first_heard(&heard), Some(START + STEP + by.samples()));
    assert_eq!(first_heard(&heard[END + 31 * STEP + by.samples()..]), None);
}

/// How many notes the guide of a graph hears, if these go to a node. The edit is sent shortly before its
/// time, when some of them are on their way.
fn heard_by_the_guide(
    graph: &Graph,
    to: u64,
    notes: impl Iterator<Item = usize>,
    (moment, changes): (usize, Vec<Change>),
) -> f32 {
    let session = Session::new(rate()).with_note_events(2);
    let core = Core::new(session, types());
    let (mut notes, mut changes) = (notes.peekable(), Some(changes));
    let (heard, dropped) = play_voice(core, graph, |control, time| {
        while let Some(note) = notes.next_if(|note| *note < time + 4 * STEP) {
            let sent = control.send_note(NodeId::new(to), at(note), start_note(note as u64));
            sent.expect("room");
        }
        if time + 3 * STEP > moment {
            if let Some(changes) = changes.take() {
                send(control, moment, changes);
            }
        }
    });
    assert_eq!(dropped, 0);
    heard.iter().sum()
}

fn guide_behind(by: By, more: Vec<Change>) -> Graph {
    let mut changes = vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(by)),
        plain(GUIDE, "guide"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, way(LATE, GUIDE)),
        edge(12, way(GUIDE, SINK)),
    ];
    changes.extend(more);
    graph(changes)
}

#[test]
fn notes_on_their_way_are_all_heard_when_an_edit_changes_the_latency() {
    let notes = || (1000..1500).step_by(5);
    for &from in By::ALL {
        for &to in By::ALL {
            // It also brings notes by another way, for which the audio side needs more memory.
            let mut changes = changes_to(to);
            let [harmony, guide] = [HARMONY, GUIDE].map(NodeId::new);
            let others = Edge::new((harmony, NOTES_OUT), (guide, NOTES));
            changes.extend([plain(HARMONY, "harmony"), edge(13, others)]);
            let edit = (1250, changes);
            let heard = heard_by_the_guide(&guide_behind(from, Vec::new()), GUIDE, notes(), edit);
            assert_eq!(heard, 100.0, "from {from:?} to {to:?}");
        }
    }
}

/// A note that nobody will hear any more does not keep its place in the queue.
#[test]
fn notes_for_a_node_that_goes_make_room() {
    const ROOM: usize = 16;
    let core = core().with_queue_size(ROOM);
    let harmony = plain(HARMONY, "harmony");
    let graph = guide_behind(By::MoreThanAFade, vec![harmony]);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let guide = NodeId::new(GUIDE);
    let mut play = |control: &mut ControlSide<f32>| {
        let mut device = Device {
            sound: |_| 0.0,
            first: 0,
            heard: vec![0.0; 3000],
        };
        audio.compute(3000, &mut device);
        control.take_conditions()
    };
    // For a moment the node hears the music as it is, and has gone before its notes could come.
    send(&mut control, 1000, changes_to(By::One));
    let clear = Change::ClearNode { id: guide };
    send(&mut control, 1000, vec![clear]);
    assert_eq!(fill(&mut control, GUIDE, 900), ROOM - 2);
    play(&mut control);
    // By the time for which others are, it has gone altogether.
    for _ in 1..ROOM {
        let sent = control.send_note(guide, at(4000), start_note(0));
        sent.expect("room");
    }
    send(&mut control, 3500, vec![Change::RemoveNode { id: guide }]);
    let told = play(&mut control).into_iter();
    let lost = told.filter(|told| matches!(told, Condition::NotFound { .. }));
    assert_eq!(lost.count(), 1);
    assert_eq!(fill(&mut control, HARMONY, 7000), ROOM);
}

/// Notes that were on their way to a node which goes before it hears them are gone with it: others
/// have room again, and the next node in its place hears none of them.
#[test]
fn a_node_that_goes_leaves_no_notes_behind() {
    const ROOM: usize = 64;
    const NEXT: u64 = 22;
    let harmony = plain(HARMONY, "harmony");
    let graph = guide_behind(By::MoreThanAFade, vec![harmony]);
    let core = core().with_queue_size(ROOM);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut device = Device {
        sound: |_| 0.0,
        first: 0,
        heard: vec![0.0; 12_000],
    };
    let mut compute_until = |control: &mut ControlSide<f32>, end| {
        audio.compute(end - device.first, &mut device);
        device.first = end;
        let _ = control.take_conditions();
    };
    // Whoever hears it gives a click at the time of the next chord.
    let send_chord = |control: &mut ControlSide<f32>, node, time, next| {
        let pitch = Pitch::new(60.0).expect("in range");
        let chord = || Chord::new(PitchClass::from(pitch), []).expect("few pitches");
        let action = NoteAction::Chord {
            present: chord(),
            next: Some((chord(), at(next))),
        };
        let sent = control.send_note(NodeId::new(node), at(time), action);
        sent.expect("room");
    };
    compute_until(&mut control, 960);
    for note in 0..40 {
        send_chord(&mut control, GUIDE, 1000 + 8 * note, 4000);
    }
    compute_until(&mut control, 1160);
    let id = NodeId::new(GUIDE);
    send(&mut control, 1330, vec![Change::RemoveNode { id }]);
    compute_until(&mut control, 5000);
    assert_eq!(fill(&mut control, HARMONY, 5100), ROOM);
    compute_until(&mut control, 5500);
    let next = vec![
        plain(NEXT, "guide"),
        edge(13, way(LATE, NEXT)),
        edge(14, way(NEXT, SINK)),
    ];
    let latency = send(&mut control, 6000, next);
    send_chord(&mut control, NEXT, 9000, 10_000);
    compute_until(&mut control, 12_000);
    let heard = device.heard.iter().enumerate();
    let clicks = heard.filter(|(_, sample)| **sample > 0.0);
    let clicks: Vec<_> = clicks.map(|(sample, _)| at(sample)).collect();
    assert_eq!(clicks, [at(10_000) + latency]);
}

/// How many notes for a node find room in the queue.
fn fill(control: &mut ControlSide<f32>, node: u64, time: usize) -> usize {
    let sent = (0..).take_while(|_| {
        let sent = control.send_note(NodeId::new(node), at(time), start_note(0));
        sent.is_ok()
    });
    sent.count()
}

/// If the latency falls while an edge that was removed is still heard, that ends as soon as the sound of
/// the later edit is there.
#[test]
fn a_removed_edge_ends_with_the_lag_of_its_reader() {
    const LATER: usize = 1100;
    let graph = graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(By::MoreThanAFade)),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, into_mix(LATE, 0)),
        edge(12, into_mix(SOURCE, 1)),
        edge(13, way(MIX, SINK)),
    ]);
    let mut latency = Flicks::ZERO;
    let heard = play_with(
        &graph,
        |_| 1.0,
        4000,
        |control| {
            let id = EdgeId::new(12);
            send(control, 1000, vec![Change::RemoveEdge { id }]);
            latency = send(control, LATER, changes_to(By::One));
        },
    );
    let [one, other] = [0, 1].map(simple::weight::<f32>);
    let ends = LATER + samples(latency);
    assert_eq!(heard[ends - 1], one + other);
    let rest = &heard[ends + FADE..];
    assert!(
        rest.iter().all(|sample| (sample - one).abs() < 1e-6),
        "{:?}",
        &rest[..8]
    );
}

/// Where effects change places, what was there goes on until its last sound has come through. An edit
/// meanwhile that has nothing to do with that leaves it alone.
#[test]
fn an_exchange_of_effects_goes_on_during_another_edit() {
    let graph = graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(By::MoreThanAFade)),
        plain(MIX, "mix"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, into_mix(LATE, 0)),
        edge(12, into_mix(SOURCE, 1)),
        edge(13, way(MIX, SINK)),
    ]);
    let play = |more: &[usize]| {
        play_with(
            &graph,
            |_| 1.0,
            6000,
            |control| {
                let lead = |id, edge| Change::ReplaceEdge {
                    id: EdgeId::new(id),
                    edge,
                };
                let id = EdgeId::new(12);
                let swap = vec![
                    lead(10, way(MIX, LATE)),
                    lead(11, into_mix(SOURCE, 0)),
                    lead(13, way(LATE, SINK)),
                    Change::RemoveEdge { id },
                ];
                send(control, 2000, swap);
                for &time in more {
                    send(control, time, Vec::new());
                }
            },
        )
    };
    let swapped = play(&[]);
    assert!(swapped[5000] > 0.0 && swapped[5000] < swapped[1500]);
    let is_same = play(&[2100]) == swapped;
    assert!(is_same, "the other edit is heard");
}

/// Then it is another node that hears them, and hears the music less late than the one before it.
#[test]
fn all_notes_from_then_on_are_heard_where_an_instrument_and_an_effect_change_places() {
    const EDIT: usize = 1000;
    let notes = Edge::new(
        (NodeId::new(HARMONY), NOTES_OUT),
        (NodeId::new(GUIDE), NOTES),
    );
    let graph = graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(By::Hundred)),
        plain(HARMONY, "harmony"),
        plain(GUIDE, "guide"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, way(LATE, GUIDE)),
        edge(12, way(GUIDE, SINK)),
        edge(13, notes),
    ]);
    let lead = |id, edge| Change::ReplaceEdge {
        id: EdgeId::new(id),
        edge,
    };
    let swap = vec![
        lead(10, way(SOURCE, GUIDE)),
        lead(11, way(GUIDE, LATE)),
        lead(12, way(LATE, SINK)),
    ];
    let times = || (EDIT..EDIT + 512).step_by(2 * STEP);
    let heard = heard_by_the_guide(&graph, HARMONY, times(), (EDIT, swap));
    assert_eq!(heard, times().map(|_| 2.0).sum::<f32>());
}

/// They can be more than an application can send in one control step, or a node can give in one.
#[test]
fn notes_that_come_together_as_latency_goes_take_no_memory() {
    const EACH: usize = 16;
    // All of them, and the edit.
    const ROOM: usize = 15 * EACH + 1;
    const EDIT: usize = 38 * STEP;
    let by = By::MoreThanAFade;
    let (sent, given) = (late_voice(by), harmony_behind(by));
    let [tone, harmony] = [TONE, HARMONY].map(NodeId::new);
    // The harmony makes two of each note at one output.
    for (graph, to, count) in [(sent, tone, EACH), (given, harmony, EACH / 2)] {
        let session = Session::new(rate()).with_note_events(EACH);
        let core = Core::new(session, types()).with_queue_size(ROOM);
        let (heard, dropped) = play_voice(core, &graph, |control, time| {
            if (EDIT - 15 * STEP..EDIT).contains(&time) {
                for id in 0..count {
                    let sent = control.send_note(to, at(time), start_note((time + id) as u64));
                    sent.expect("room");
                }
            } else if time == EDIT {
                send(control, EDIT, changes_to(By::One));
            }
        });
        assert_eq!(dropped, 0);
        // An edit that is sent for now applies one control step later, once its nodes have run.
        assert_eq!(first_heard(&heard), Some(EDIT + 2 * STEP + 1));
    }
}

/// An application can follow another clock with a change in every control step. That is more than there
/// is room for only if the latency is very long.
#[test]
fn an_application_learns_of_changes_of_the_transport_that_are_too_many() {
    const CHANGES: u64 = 400;
    const NODES: u64 = 20;
    let long = Some(By::MoreThanAFade);
    for (by, skipped) in [(None, 0), (Some(By::Hundred), 0), (long, CHANGES - 256)] {
        let mut changes = vec![
            plain(GUIDE, "guide"),
            mono(SINK, sink::NAME),
            edge(11, way(100 + NODES - 1, GUIDE)),
            edge(12, way(GUIDE, SINK)),
        ];
        if by.is_some() {
            // Sound that comes in has latency of its own.
            changes.push(mono(SOURCE, source::NAME));
            changes.push(edge(10, way(SOURCE, 100)));
        }
        let passes = || by.map_or(NodeSpec::new("level"), late);
        changes.extend((100..100 + NODES).map(|id| node(id, passes())));
        changes.extend((100..100 + NODES - 1).map(|id| edge(id + NODES, way(id, id + 1))));
        let (mut control, mut audio) = core().start(&graph(changes)).expect("right");
        for change in 0..CHANGES {
            let tempo = Tempo::from_bpm(100 + u32::try_from(change).expect("a few"));
            let meter = Meter::new(4, 4).expect("valid");
            let transport = Transport::new(rate(), tempo.expect("not 0"), meter);
            let time = at((10 + usize::try_from(change).expect("a few")) * STEP);
            control
                .send_transport(transport.started(time))
                .expect("room");
        }
        let mut device = Device {
            sound: |_| 0.0,
            first: 0,
            heard: vec![0.0; 500 * STEP],
        };
        audio.compute(500 * STEP, &mut device);
        let told = control.take_conditions().into_iter();
        let told = told.map(|told| match told {
            Condition::TransportSkipped { count, .. } => count,
            _ => 0,
        });
        assert_eq!(told.sum::<u64>(), skipped, "{by:?}");
    }
}

/// Many of these behind each other are more than 100 ms of latency.
#[test]
fn effects_behind_much_latency_are_exchanged_when_their_moment_is_heard() {
    const NODES: u64 = 10;
    let latency = STEP + 10 * By::MoreThanAFade.samples();
    let level = |level| NodeSpec::new("level").with_value(LEVEL, Ratio(level));
    let mut changes = vec![
        mono(SOURCE, source::NAME),
        mono(SINK, sink::NAME),
        node(MASTER, level(1.0)),
        edge(50, way(SOURCE, 100)),
        edge(51, way(100 + NODES - 1, MASTER)),
        edge(52, way(MASTER, SINK)),
    ];
    changes.extend((100..100 + NODES).map(|id| node(id, late(By::MoreThanAFade))));
    changes.extend((100..100 + NODES - 1).map(|id| edge(id + NODES, way(id, id + 1))));
    let graph = graph(changes);
    // A beat, and 20 ms later.
    let [first, second] = [7200, 7200 + 960];
    let heard = play_with(
        &graph,
        |_| 1.0,
        16_000,
        |control| {
            assert_eq!(control.latency(), at(latency));
            for (time, value) in [(first, 0.5), (second, 0.25)] {
                let (id, node) = (NodeId::new(MASTER), level(value));
                send(control, time, vec![Change::ReplaceNode { id, node }]);
            }
        },
    );
    let stands = |samples: Range<usize>, level: f32| {
        let samples = &heard[samples.start + latency..samples.end + latency];
        assert!(samples.iter().all(|sample| (sample - level).abs() < 1e-6));
    };
    stands(2 * FADE..first, 1.0);
    stands(first + FADE..second, 0.5);
    stands(second + FADE..10_000, 0.25);
    // Each begins with its sample.
    for time in [first, second] {
        let place = time + latency;
        assert!(heard[place + 1] < heard[place - 1]);
    }
}

/// The old ones give what is on its way through them, and the new ones what comes after that.
#[test]
fn sound_keeps_its_level_while_effects_with_latency_change_places() {
    let lead = |id: u64, edge: Edge| Change::ReplaceEdge {
        id: EdgeId::new(id),
        edge,
    };
    for &by in By::ALL {
        let start = graph(vec![
            mono(SOURCE, source::NAME),
            node(LATE, late(by)),
            plain(9, "level"),
            mono(SINK, sink::NAME),
            edge(10, way(SOURCE, LATE)),
            edge(11, way(LATE, 9)),
            edge(12, way(9, SINK)),
        ]);
        let swap = vec![
            lead(10, way(SOURCE, 9)),
            lead(11, way(9, LATE)),
            lead(12, way(LATE, SINK)),
        ];
        let heard = play_with(
            &start,
            |_| 1.0,
            6000,
            |control| {
                send(control, 2000, swap);
            },
        );
        for (at, sample) in heard.iter().enumerate().skip(1500) {
            assert!((sample - 1.0).abs() < 1e-6, "{by:?}: {sample} at {at}");
        }
    }
}

#[test]
fn an_application_learns_the_latency_of_the_core_and_of_every_node() {
    let start = sound_and_copy(By::Hundred);
    let (mut control, _audio) = core().start(&start).expect("a right graph");
    let of = |control: &ControlSide<f32>, ids: &[u64]| {
        let of = ids.iter().map(|id| control.latency_of(NodeId::new(*id)));
        let of = of.map(|latency| latency.map(samples));
        of.collect::<Vec<_>>()
    };
    let all = [SOURCE, LATE, MIX, SINK, 99];
    assert_eq!(control.latency(), at(132));
    let of_all = [Some(32), Some(132), Some(132), Some(132), None];
    assert_eq!(of(&control, &all), of_all);
    // All sinks are lined up, also with one that nothing reaches.
    send(&mut control, 0, vec![mono(9, sink::NAME)]);
    assert_eq!(of(&control, &[9, SINK]), [Some(132); 2]);
    // One that was prepared before another was sent knows the latency without that.
    let ready = control.preparer().expect("nothing is withdrawn");
    let clear = Edit::new([Change::ClearNode {
        id: NodeId::new(MIX),
    }]);
    let clear = ready.prepare(clear).expect("it makes sense");
    let latency = send(&mut control, 0, changes_to(By::MoreThanAFade));
    assert_eq!(latency, at(562));
    assert_eq!(clear.latency(), at(132));
    let sent = control.send_edit(clear, at(0)).expect("there is room");
    assert_eq!(sent.latency, latency);
    let gone = Change::RemoveNode {
        id: NodeId::new(LATE),
    };
    assert_eq!(send(&mut control, 0, vec![gone]), at(32));

    // Where there is no latency, there is nothing to report.
    let instrument = graph(vec![
        mono(TONE, "tone"),
        mono(SINK, sink::NAME),
        edge(10, way(TONE, SINK)),
    ]);
    let (control, _audio) = core().start(&instrument).expect("a right graph");
    assert_eq!(control.latency(), Flicks::ZERO);
}

/// What a graph needs of memory for delays.
fn needed(graph: &Graph) -> usize {
    let session = Session::new(rate()).with_delay_memory(0);
    let Err(refused) = graph.check(&types(), &session) else {
        return 0;
    };
    let [Refusal::DelayMemory { bytes, most: 0, .. }] = *refused.reasons() else {
        panic!("{refused}");
    };
    bytes.expect("not so much")
}

#[test]
fn a_graph_that_needs_too_much_memory_for_delays_is_refused() {
    let graph = sound_and_copy(By::MoreThanAFade);
    let bytes = needed(&graph);
    let check = |most| graph.check(&types(), &Session::new(rate()).with_delay_memory(most));
    check(bytes).expect("as much as it needs");
    let refused = check(bytes - 1).expect_err("too much");
    assert_eq!(
        refused.to_string(),
        format!(
            "it takes about {bytes} bytes to line up all paths and for loop delays, and there are {}",
            bytes - 1
        )
    );

    // While it plays, such an edit changes nothing.
    let session = Session::new(rate()).with_delay_memory(bytes - 1);
    let core = Core::new(session, types());
    let (mut control, _audio) = core.start(&sound_and_copy(By::One)).expect("little enough");
    let edit = control.preparer().expect("nothing is withdrawn");
    let edit = edit.prepare(Edit::new(changes_to(By::MoreThanAFade)));
    let PrepareError { refusals, .. } = edit.expect_err("too much");
    assert_eq!(refusals.to_string(), refused.to_string());
    assert_eq!(control.latency(), at(33));
}

/// Also where nobody hears the node that has it.
#[test]
fn a_latency_that_is_too_long_to_be_counted_is_refused() {
    let mut types = types();
    types.insert(Endless).expect("a new name");
    let mut graph = Graph::default();
    let session = Session::new(rate()).with_delay_memory(usize::MAX);
    let endless = Edit::new([plain(1, "endless")]).apply(&mut graph, &types, &session);
    let refused = endless.expect_err("nobody can wait for so long");
    assert_eq!(
        refused.to_string(),
        format!(
            "it takes more bytes than can be counted to line up all paths and for loop delays, and there are {}",
            usize::MAX
        )
    );
}

/// Instruments behind some latency, with parameters and with notes that come through edges, and beside
/// them sound with two channels that waits for others.
#[test]
fn delays_take_as_much_memory_as_was_counted() {
    let graph = |by: Option<By>, voices: u64, waits: bool| {
        let stereo = |name| NodeSpec::new(name).with_setting(LAYOUT, Layout::stereo());
        let mut changes = vec![
            mono(SOURCE, source::NAME),
            node(LATE, by.map_or(NodeSpec::new("level"), late)),
            plain(HARMONY, "harmony"),
            node(8, stereo(source::NAME)),
            plain(MIX, "mix"),
            node(SINK, stereo(sink::NAME)),
            edge(10, way(SOURCE, LATE)),
            edge(11, into_mix(LATE, 0)),
            edge(13, way(MIX, SINK)),
        ];
        if waits {
            changes.push(edge(12, against(8)));
        }
        for voice in 100..100 + voices {
            let [late, tone, harmony] = [LATE, voice, HARMONY].map(NodeId::new);
            let sound = Edge::new((late, OUT), (tone, SIDECHAIN));
            let notes = Edge::new((harmony, NOTES_OUT), (tone, NOTES));
            changes.push(mono(voice, "tone"));
            changes.push(edge(voice + voices, sound));
            changes.push(edge(voice + 2 * voices, notes));
        }
        graph(changes)
    };
    let memory = |graph: &Graph| {
        let mut sides = None;
        let used = allocation_counter::measure(|| sides = core().start(graph).ok());
        assert!(sides.is_some());
        used.bytes_current
    };
    // The source has latency as well, and the late node takes memory of its own.
    let more = |by, voices, waits| {
        let [late, other] = [Some(by), None].map(|by| graph(by, voices, waits));
        let taken = memory(&late) - memory(&other);
        (taken, needed(&late) - needed(&other))
    };
    for &by in By::ALL {
        let (own, _) = more(by, 0, false);
        for (voices, waits) in [(100, false), (0, true)] {
            let (taken, counted) = more(by, voices, waits);
            let taken = usize::try_from(taken - own).expect("it takes some");
            assert!(
                taken.abs_diff(counted) < 2000,
                "{by:?}: {taken} of {counted}"
            );
        }
    }
}

/// An edit keeps its place in the queue until the memory is back that it brought, and that which was
/// there before it. Then there is as much room as before.
#[test]
fn memory_for_delays_comes_back_when_nobody_looks_back_to_it() {
    let (short, long) = (sound_and_copy(By::One), sound_and_copy(By::MoreThanAFade));
    let more = needed(&long) - needed(&short);
    let core = core().with_queue_size(1);
    let (mut control, mut audio) = core.start(&long).expect("a right graph");
    let mut device = Device {
        sound: noise,
        first: 0,
        heard: vec![0.0; 4000],
    };
    audio.compute(4000, &mut device);
    drop(control.take_conditions());
    for (round, by) in [By::One, By::MoreThanAFade]
        .into_iter()
        .cycle()
        .take(6)
        .enumerate()
    {
        let used = allocation_counter::measure(|| {
            let changes = changes_to(by);
            let ready = control.preparer().expect("nothing is withdrawn");
            let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
            control.send_edit(edit, When::Now).expect("room for one");
            let other = ready.prepare(Edit::new(Vec::new())).expect("nothing");
            let refused = control.send_edit(other, When::Now).err();
            let reason = refused.map(|refused| refused.reason);
            assert!(matches!(reason, Some(EditErrorReason::Full)), "{by:?}");
            drop(ready);
            audio.compute(4000, &mut device);
            drop(control.take_conditions());
        });
        let taken = if by == By::One {
            -used.bytes_current
        } else {
            used.bytes_current
        };
        // At first there is something of the start as well.
        if round >= 2 {
            let taken = usize::try_from(taken).expect("longer delays take more");
            // The late node has memory of its own.
            assert!(taken >= more, "{by:?}: {taken} of {more}");
        }
    }
}

/// A node with more latency than there can be.
struct Endless;

impl NodeType for Endless {
    type Settings = ();

    fn name(&self) -> &'static str {
        "endless"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new().with_latency(usize::MAX))
    }
}

impl MakeNode<f32> for Endless {
    fn make(&self, (): &(), _: &Start<'_>) -> Result<impl Node<f32>, NodeError> {
        Ok(Self)
    }
}

impl Node<f32> for Endless {
    fn compute(&mut self, _: &mut Stretch<'_, f32>) {}
}

const PLACES: u64 = 8;
const PLACES_SINK: u64 = 9;

/// Gives where the music is, and the time of the sound of the source. Both come late.
fn places_behind(by: By) -> Graph {
    graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(by)),
        mono(SINK, sink::NAME),
        plain(BEATS, "beats"),
        node(PLACES, late(by)),
        mono(PLACES_SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, way(LATE, SINK)),
        edge(12, way(BEATS, PLACES)),
        edge(13, way(PLACES, PLACES_SINK)),
    ])
}

/// What two sinks give, and what an application shows meanwhile.
#[derive(Default)]
struct Shown {
    first: usize,
    ramp: Vec<f32>,
    places: Vec<f32>,
    /// The sample of the music that is heard at each one of the clock.
    heard: Vec<usize>,
    /// When something fades.
    fades: Vec<Range<usize>>,
}

impl AudioIo<f32> for Shown {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for channel in sound.channels_mut() {
            for (sample, place) in channel.iter_mut().zip(self.first + first..) {
                *sample = ramp(place);
            }
        }
        sound.frames()
    }

    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, f32>) {
        let own = if sink == NodeId::new(SINK) {
            &mut self.ramp
        } else {
            &mut self.places
        };
        own.extend_from_slice(sound.channel(0).expect("a sink has sound"));
    }
}

/// An edit that is sent once so many samples are computed, for a sample that can be past by then.
#[derive(Debug, Clone, Copy)]
struct Later {
    sent: usize,
    time: usize,
    by: By,
}

/// Shows where the music is while such edits change the latency.
fn show(from: By, edits: &[Later], transports: &[Transport], end: usize) -> Shown {
    let (mut control, mut audio) = core().start(&places_behind(from)).expect("a right graph");
    for transport in transports {
        control.send_transport(*transport).expect("there is room");
    }
    let mut shown = Shown::default();
    // The sinks fade in as the first sound comes.
    shown.fades.push(0..STEP + from.samples() + FADE);
    let mut edits = edits.iter().peekable();
    while shown.first < end {
        while let Some(edit) = edits.next_if(|edit| edit.sent <= shown.first) {
            let settings = late(edit.by).settings;
            let changes = [LATE, PLACES].map(|id| Change::ChangeSettings {
                id: NodeId::new(id),
                settings: settings.clone(),
            });
            let ready = control.preparer().expect("nothing is withdrawn");
            let ready = ready.prepare(Edit::new(changes)).expect("it makes sense");
            let sent = control.send_edit(ready, at(edit.time)).expect("in order");
            shown.fades.push(samples(sent.begins)..samples(sent.ends));
        }
        audio.compute(147, &mut shown);
        let next = shown.first + 147;
        assert_eq!(control.time(), at(next.next_multiple_of(STEP)));
        for sample in shown.first..next {
            shown.heard.push(samples(control.heard_at(at(sample))));
        }
        shown.first = next;
    }
    // A display that lags behind shows the same.
    for (sample, heard) in shown.heard.iter().enumerate() {
        assert_eq!(control.heard_at(at(sample)), at(*heard), "{sample}");
    }
    shown
}

/// Music that runs from a sample on and goes back to its beginning each time after so many.
fn rounds(from: usize, length: usize, end: usize) -> Vec<Transport> {
    let (tempo, meter) = (Tempo::from_bpm(1500), Meter::new(3, 4));
    let transport = Transport::new(rate(), tempo.expect("not 0"), meter.expect("valid"));
    let mut rounds = vec![transport, transport.started(at(from))];
    for start in (from + length..end).step_by(length) {
        let last = rounds[rounds.len() - 1];
        rounds.push(last.moved_to(at(start), Position::ZERO));
    }
    rounds
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    /// Whatever edits do to the latency, a playhead never goes back but where the music does, and it is
    /// where the sound is, but for what is heard a second time.
    #[test]
    fn a_playhead_goes_with_the_sound_while_the_latency_changes(
        from in select(By::ALL),
        edits in vec((0..1500_usize, 0..900_usize, select(By::ALL)), 1..8),
        length in 700..4000_usize,
    ) {
        let (mut sent, mut last) = (0, 0);
        let edits = edits.into_iter().map(|(later, ahead, by)| {
            sent += later;
            // Some come too late.
            last = last.max((sent + ahead).saturating_sub(200));
            Later { sent, time: last, by }
        });
        let edits: Vec<_> = edits.collect();
        let end = last.max(sent) + 2500;
        let rounds = rounds(600, length, end);
        let shown = show(from, &edits, &rounds, end);

        let mut before = 0;
        for (sample, &heard) in shown.heard.iter().enumerate() {
            prop_assert!(heard >= before, "back at {sample}");
            let longest = STEP + By::MoreThanAFade.samples();
            prop_assert!(heard >= sample.saturating_sub(longest) && heard + STEP < sample.max(STEP + 1));
            if !shown.fades.iter().any(|fade| fade.contains(&sample)) {
                let sound = shown.ramp[sample];
                if ramp(heard).to_bits() == sound.to_bits() {
                    let holds = rounds.iter().rev().find(|round| round.since() <= at(heard));
                    let holds = *holds.expect("the first one holds from the start");
                    let place = simple::place(holds, heard as u64);
                    // A beat and a jump are clicks of 1.
                    let sound = f64::from(shown.places[sample]) % 1.0;
                    prop_assert!((place - sound).abs() < 2e-7, "{sample}: {place}, not {sound}");
                } else {
                    let is_second_time = heard == before && sound < ramp(heard);
                    prop_assert!(is_second_time, "{sample}: {heard}, not {sound}");
                }
            }
            before = heard;
        }
    }
}

#[test]
fn a_playhead_waits_while_music_is_heard_twice_and_leaps_over_what_is_left_out() {
    let edit = |time, by| Later { sent: 0, time, by };
    let (few, many) = (By::One, By::MoreThanAFade);
    let edits = [edit(2000, many), edit(5000, few)];
    let heard = show(few, &edits, &[], 7000).heard;
    let [short, long] = [few, many].map(|by| STEP + by.samples());

    // At first nothing has come through yet.
    assert!(heard[..short].iter().all(|heard| *heard == 0));
    let is_late = |samples: Range<usize>, by: usize| {
        let is_late = |sample: usize| heard[sample] == sample - by;
        samples.into_iter().all(is_late)
    };
    let over = 2000 + long + FADE - 1;
    assert!(is_late(short..over + 1, short));
    // As long as it takes until the sound with the longer latency has come as far.
    let again = over + long - short;
    assert!(
        heard[over..=again]
            .iter()
            .all(|heard| *heard == over - short)
    );
    let falls = 5000 + short;
    assert!(is_late(again..falls, long));
    assert!(is_late(falls..7000, short));
}

/// Where effects change places and the latency falls, it does so with the sound.
#[test]
fn a_playhead_leaps_while_effects_change_places() {
    let lead = |id: u64, edge: Edge| Change::ReplaceEdge {
        id: EdgeId::new(id),
        edge,
    };
    let start = graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(By::MoreThanAFade)),
        plain(9, "level"),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, way(LATE, 9)),
        edge(12, way(9, SINK)),
    ]);
    let (mut control, mut audio) = core().start(&start).expect("a right graph");
    let mut swap = changes_to(By::One);
    swap.extend([
        lead(10, way(SOURCE, 9)),
        lead(11, way(9, LATE)),
        lead(12, way(LATE, SINK)),
    ]);
    send(&mut control, 2000, swap);
    let mut shown = Shown::default();
    audio.compute(4000, &mut shown);
    let [short, long] = [By::One, By::MoreThanAFade].map(|by| STEP + by.samples());
    for (sample, sound) in shown.ramp.iter().enumerate().skip(FADE + long) {
        let heard = control.heard_at(at(sample));
        // All old sound, then a fade, then all new sound.
        if sample < 2000 + short {
            assert_eq!((heard, *sound), (at(sample - long), ramp(sample - long)));
        } else if sample >= 2000 + short + FADE {
            assert_eq!((heard, *sound), (at(sample - short), ramp(sample - short)));
        }
    }
}

#[test]
fn an_edit_that_is_withdrawn_moves_no_playhead() {
    let start = places_behind(By::One);
    let (mut control, mut audio) = core().start(&start).expect("a right graph");
    let ready = control.preparer().expect("nothing is withdrawn");
    let edit = ready.prepare(Edit::new(changes_to(By::Hundred)));
    let sent = control.send_edit(edit.expect("it makes sense"), at(1000));
    let mut shown = Shown::default();
    audio.compute(500, &mut shown);
    let number = sent.expect("there is room").number;
    control.withdraw_edits(number).expect("there is room");
    audio.compute(1500, &mut shown);
    assert_eq!(control.heard_at(at(2000)), at(2000 - STEP - 1));
}

/// What is on its way is heard to its end, though the latency is 0 without a sink.
#[test]
fn a_playhead_goes_on_with_the_sound_until_the_last_sink_has_faded_out() {
    let start = graph(vec![
        mono(SOURCE, source::NAME),
        node(LATE, late(By::MoreThanAFade)),
        mono(SINK, sink::NAME),
        edge(10, way(SOURCE, LATE)),
        edge(11, way(LATE, SINK)),
    ]);
    let (mut control, mut audio) = core().start(&start).expect("a right graph");
    let long = samples(control.latency());
    let gone = Change::RemoveNode {
        id: NodeId::new(SINK),
    };
    assert_eq!(send(&mut control, 2000, vec![gone]), Flicks::ZERO);
    let mut shown = Shown::default();
    audio.compute(4000, &mut shown);
    let fades = 2000 + long;
    let sounds = shown.ramp.iter().enumerate();
    for (sample, sound) in sounds.take(fades + FADE).skip(long + FADE) {
        let heard = control.heard_at(at(sample));
        assert_eq!(heard, at(sample - long));
        // It gets quieter from there on.
        if sample < fades {
            assert_eq!((sample, *sound), (sample, ramp(sample - long)));
        }
    }
    assert_eq!(control.heard_at(at(fades + 2 * FADE)), at(fades + 2 * FADE));
}

/// Sends an edit while the audio side computes one long call, as another thread can.
struct SendsMeanwhile {
    control: ControlSide<f32>,
    shown: Shown,
    /// It is sent once so many samples are there.
    edit: Option<(usize, Vec<Change>)>,
}

impl AudioIo<f32> for SendsMeanwhile {
    fn read(&mut self, node: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        self.shown.read(node, first, sound)
    }

    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, f32>) {
        self.shown.write(sink, first, sound);
        let is_due = |edit: &mut (usize, _)| edit.0 <= self.shown.ramp.len();
        if let Some((sent, changes)) = self.edit.take_if(is_due) {
            send(&mut self.control, sent, changes);
        }
    }
}

/// The audio side takes in what was sent when it is called. So an edit that is sent during a long
/// call applies later than the answer said.
#[test]
fn a_playhead_waits_for_an_edit_that_applies_later_than_it_was_told() {
    let [short, long] = [By::One, By::MoreThanAFade].map(|by| STEP + by.samples());
    let call = 3000;
    for (from, to, lags) in [
        (By::One, By::MoreThanAFade, [short, long]),
        (By::MoreThanAFade, By::One, [long, short]),
    ] {
        let (control, mut audio) = core().start(&places_behind(from)).expect("a right graph");
        let changes = [LATE, PLACES].map(|id| Change::ChangeSettings {
            id: NodeId::new(id),
            settings: late(to).settings,
        });
        let mut device = SendsMeanwhile {
            control,
            shown: Shown::default(),
            edit: Some((2000, changes.into())),
        };
        for _ in 0..2 {
            audio.compute(call, &mut device);
            device.shown.first += call;
        }
        let SendsMeanwhile {
            mut control, shown, ..
        } = device;
        let applied = control.take_conditions().into_iter().find_map(|condition| {
            let Condition::EditApplied { at, .. } = condition else {
                return None;
            };
            Some(samples(at))
        });
        // The first control step that begins after the call, and one more for its nodes.
        let applied = applied.expect("it applied");
        assert!((call..call + 2 * STEP).contains(&applied), "{applied}");
        let fades = applied + lags[1];
        let rises = lags[1].saturating_sub(lags[0]);
        let sounds = shown.ramp.iter().enumerate();
        for (sample, sound) in sounds.take(fades + 2 * FADE + long).skip(2 * FADE + long) {
            let lag = match sample {
                _ if sample < fades => lags[0],
                _ if sample >= fades + FADE + rises => lags[1],
                _ => continue,
            };
            let heard = (control.heard_at(at(sample)), *sound);
            assert_eq!(heard, (at(sample - lag), ramp(sample - lag)));
        }
    }
}

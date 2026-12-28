//! Latency: what the core lines up, what it says about it, and how messages and edits move with it.

mod simple;

use simple::{
    BY, By, CV_OUT, Carried, IN, INS, LAYOUT, LEVEL, NOTES, NOTES_OUT, OUT, PITCH, PLAIN_CV,
    PLAIN_CV_OUT, QUIET, SECONDS, SIDECHAIN, registry,
};
use tonemill_core::audio::AudioIo;
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core, PrepareError};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit, Refusal};
use tonemill_core::graph::{CvAction, Edge, EdgeId, End, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session,
    Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill_core::unit::{Hertz, Ratio};
use tonemill_core::{
    Amount, Audio, AudioMut, Flicks, Layout, Meter, NoteAction, NoteId, Pitch, SampleRate, Tempo,
    TempoLine, Transport,
};

/// Of a control step, which is the latency of a source, and of a fade.
const STEP: usize = 32;
const FADE: usize = 480;

const SOURCE: u64 = 1;
const SINK: u64 = 2;
const LATE: u64 = 3;
const MIX: u64 = 4;
const TONE: u64 = 6;
const BEATS: u64 = 7;
const MASTER: u64 = 20;

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(sample: usize) -> Flicks {
    Flicks::from_sample(sample as u64, rate())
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

fn core() -> Core<f32> {
    Core::new(Session::new(rate()), registry())
}

fn graph(changes: Vec<Change>) -> Graph {
    let mut graph = Graph::default();
    let applied = Edit::new(changes).apply(&mut graph, &registry::<f32>(), &Session::new(rate()));
    applied.expect("it makes sense");
    graph
}

fn send(control: &mut ControlSide<f32>, time: usize, changes: Vec<Change>) {
    let ready = control.preparer().expect("nothing is withdrawn");
    let edit = ready.prepare(Edit::new(changes)).expect("it makes sense");
    control.send_edit(edit, at(time)).expect("there is room");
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
            let applied = changes.apply(&mut graph, &registry::<f32>(), &Session::new(rate()));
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
            &registry::<f32>(),
            &Session::new(rate()),
        );
        applied.expect("it makes sense");
        graph
    };
    check_that_it_cancels("straight CV", ramp, straight, By::ALL, |_| ());
    let corners = |by| cv_and_copy(by, plain(5, "wave"), CV_OUT.name());
    check_that_it_cancels("CV with corners", ramp, corners, &[By::TwoSteps], |_| ());
}

/// A piece behind a node: an instrument that ducks under its sound, CV, clicks on the beats and a
/// level for all of it.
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
        let mut types = registry();
        types.insert(Chooser).expect("a new name");
        let session = Session::new(rate());
        let mut graph = Graph::default();
        let applied = Edit::new(changes).apply(&mut graph, &types, &session);
        applied.expect("it makes sense");
        let (mut control, mut audio) = Core::new(session, types).start(&graph).expect("right");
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
/// heard and how many notes of the instrument found no room.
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
        Condition::NotesDropped { node, count, .. } if node == NodeId::new(TONE) => count,
        _ => 0,
    });
    (device.heard, dropped.sum())
}

fn first_heard(heard: &[f32]) -> Option<usize> {
    heard.iter().position(|sample| *sample != 0.0)
}

/// What is sent is kept until its time is heard. More notes than there is room for are reported, and
/// none of those that sound goes on for ever, although its end is among those that found no room.
#[test]
fn notes_that_find_no_room_behind_latency_are_reported_and_end() {
    const ROOM: usize = 64;
    const START: usize = 30 * STEP;
    const END: usize = 36 * STEP;
    let core = core().with_queue_size(ROOM).with_note_events(1);
    let by = By::MoreThanAFade;
    let (heard, dropped) = play_voice(core, &late_voice(by), |control, time| {
        for id in (0..).map(NoteId).take(ROOM) {
            let (pitch, velocity) = (Pitch::new(60.0).expect("in range"), Amount::ONE);
            let action = match time {
                START => NoteAction::Start {
                    id,
                    pitch,
                    velocity,
                },
                END => NoteAction::End { id, velocity },
                _ => return,
            };
            let sent = control.send_note(NodeId::new(TONE), at(time), action);
            sent.expect("room");
        }
    });
    assert_eq!(dropped, ROOM as u64);
    let [start, end] = [START, END].map(|sent| sent + STEP + by.samples());
    assert_eq!(first_heard(&heard), Some(start));
    assert!(heard[start..end].iter().all(|sample| *sample != 0.0));
    assert_eq!(first_heard(&heard[end..]), None);
}

/// They can be more than an application can send in one control step, or a node can give in one.
#[test]
fn notes_that_come_together_as_latency_goes_take_no_memory() {
    const EACH: usize = 16;
    const EDIT: usize = 38 * STEP;
    let sent = late_voice(By::MoreThanAFade);
    let mut given = sent.clone();
    let harmony = NodeId::new(5);
    given.nodes.insert(harmony, NodeSpec::new("harmony"));
    let tone = NodeId::new(TONE);
    let edges = [
        Edge::new((harmony, NOTES_OUT), (tone, NOTES)),
        Edge::new((harmony, SECONDS), (tone, QUIET.at(0))),
        Edge::new((harmony, SECONDS), (tone, QUIET.at(1))),
    ];
    given.edges.extend((20..).map(EdgeId::new).zip(edges));
    // The harmony makes two of each note at one output.
    for (graph, to, count) in [(sent, tone, EACH), (given, harmony, EACH / 2)] {
        let core = core().with_queue_size(2 * EACH).with_note_events(EACH);
        let (heard, dropped) = play_voice(core, &graph, |control, time| {
            if (EDIT - 15 * STEP..EDIT).contains(&time) {
                for id in 0..count {
                    let start = NoteAction::Start {
                        id: NoteId((time + id) as u64),
                        pitch: Pitch::new(60.0).expect("in range"),
                        velocity: Amount::ONE,
                    };
                    let sent = control.send_note(to, at(time), start);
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
            assert_eq!(control.latency(), latency);
            for (time, value) in [(first, 0.5), (second, 0.25)] {
                let (id, node) = (NodeId::new(MASTER), level(value));
                send(control, time, vec![Change::ReplaceNode { id, node }]);
            }
        },
    );
    let stands = |samples: std::ops::Range<usize>, level: f32| {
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

/// Old edges of a loop fade out before others fade in. What was on its way through the effect that
/// came first is lost with them, and no more than that.
#[test]
fn effects_that_change_places_are_silent_for_one_gap_and_the_latency_of_the_first_one() {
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
        let heard = play_with(&start, |_| 1.0, 6000, |control| send(control, 2000, swap));
        // From the middle of one fade to the middle of the other one.
        let silent = heard[FADE + 1000..].iter().filter(|sample| **sample < 0.5);
        let (silent, most) = (silent.count(), FADE + 4 * STEP + 8 + by.samples());
        assert!(
            (FADE..=most).contains(&silent),
            "{by:?}: {silent} of {most}"
        );
        assert_eq!(heard[5000..], [1.0; 1000]);
    }
}

#[test]
fn an_application_learns_the_latency_of_the_core_and_of_every_node() {
    let start = sound_and_copy(By::Hundred);
    let (mut control, _audio) = core().start(&start).expect("a right graph");
    let of = |control: &ControlSide<f32>, ids: &[u64]| {
        let of = ids.iter().map(|id| control.latency_of(NodeId::new(*id)));
        of.collect::<Vec<_>>()
    };
    let all = [SOURCE, LATE, MIX, SINK, 99];
    assert_eq!(control.latency(), 132);
    let of_all = [Some(32), Some(132), Some(132), Some(132), None];
    assert_eq!(of(&control, &all), of_all);
    // All sinks are lined up, also with one that nothing reaches.
    send(&mut control, 0, vec![mono(9, sink::NAME)]);
    assert_eq!(of(&control, &[9, SINK]), [Some(132); 2]);
    send(&mut control, 0, changes_to(By::MoreThanAFade));
    assert_eq!(control.latency(), 562);
    let gone = Change::RemoveNode {
        id: NodeId::new(LATE),
    };
    send(&mut control, 0, vec![gone]);
    assert_eq!(control.latency(), 32);

    // Where there is no latency, there is nothing to report.
    let instrument = graph(vec![
        mono(TONE, "tone"),
        mono(SINK, sink::NAME),
        edge(10, way(TONE, SINK)),
    ]);
    let (control, _audio) = core().start(&instrument).expect("a right graph");
    assert_eq!(control.latency(), 0);
}

#[test]
fn a_graph_that_needs_too_much_memory_for_delays_is_refused() {
    let session = |bytes| Session::new(rate()).with_delay_memory(bytes);
    let types = registry::<f32>();
    let graph = sound_and_copy(By::MoreThanAFade);
    let refusals = |bytes| graph.check(&types, &session(bytes)).err();
    let refused = refusals(100).expect("too much");
    let [Refusal::DelayMemory { bytes, most, .. }] = *refused.reasons() else {
        panic!("{refused}");
    };
    assert_eq!(most, 100);
    // The sound of one edge, and little beside it for the values of the time before.
    let sound = By::MoreThanAFade.samples() * size_of::<f32>();
    assert!((sound..sound + 4000).contains(&bytes), "{bytes}");
    assert_eq!(
        refused.to_string(),
        format!("it takes {bytes} bytes to line up all paths, and there are 100")
    );
    assert_eq!(refusals(bytes), None);
    assert!(refusals(bytes - 1).is_some());

    // Only the sound takes twice as much in larger samples. It is kept in whole control steps.
    let refused = graph.check(&registry::<f64>(), &session(100)).err();
    let refused = refused.expect("too much");
    let [Refusal::DelayMemory { bytes: larger, .. }] = *refused.reasons() else {
        panic!("{refused}");
    };
    let step = STEP * size_of::<f32>();
    let kept = larger - bytes;
    assert!((sound..sound + 3 * step).contains(&kept), "{kept}");
    assert_eq!(kept % step, 0);

    // Each channel of the sound that waits takes the same.
    let [one, two] = [Layout::mono(), Layout::stereo()].map(|layout| {
        let mut graph = graph.clone();
        for (id, name) in [(8, source::NAME), (SINK, sink::NAME)] {
            let end = NodeSpec::new(name).with_setting(LAYOUT, layout.clone());
            graph.nodes.insert(NodeId::new(id), end);
        }
        graph.edges.insert(EdgeId::new(12), against(8));
        let refused = graph.check(&types, &session(100)).err();
        let refused = refused.expect("too much");
        let [Refusal::DelayMemory { bytes, .. }] = *refused.reasons() else {
            panic!("{refused}");
        };
        bytes
    });
    assert_eq!((one, two), (bytes, bytes + kept));

    // While it plays, such an edit changes nothing.
    let start = sound_and_copy(By::One);
    let core = Core::<f32>::new(session(2000), registry());
    let (mut control, _audio) = core.start(&start).expect("little enough");
    let edit = control.preparer().expect("nothing is withdrawn");
    let edit = edit.prepare(Edit::new(changes_to(By::MoreThanAFade)));
    let PrepareError { refusals, .. } = edit.expect_err("too much");
    assert!(refusals.to_string().contains("to line up all paths"));
    assert_eq!(control.latency(), 33);
}

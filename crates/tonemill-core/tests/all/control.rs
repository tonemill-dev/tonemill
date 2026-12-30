//! The two sides of a running core: what is sent, what is refused, and what is reported.

#[cfg(panic = "unwind")]
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicBool, Ordering};

use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::{Condition, Phase, Recipient};
use tonemill_core::control::{ControlSide, Core, SendError, When};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::data::{Content, Data, DataHandle, DataId, DataStore};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{Edge, EdgeId, End, Graph, Group, GroupId, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    AudioInput, AudioOutput, Channels, CvInput, CvOutput, MakeNode, Node, NodeDescription,
    NodeError, NodeType, NoteOutput, Place, Session, Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio};
use tonemill_core::{
    Amount, Audio, AudioMut, Flicks, Layout, Meter, NoteAction, NoteId, Pitch, Sample, SampleRate,
    Tempo, Transport, math,
};

use crate::errors::chain;
use crate::simple::{
    CV_OUT, DEPTH, HEIGHT, IN, LEVEL, NOTES, NOTES_OUT, OUT, PITCH, PLAIN_CV, PLAIN_CV_OUT,
    registry,
};

const SOURCE: NodeId = NodeId::new(1);
const SINK: NodeId = NodeId::new(2);
const VOICE: NodeId = NodeId::new(3);
const OTHER: NodeId = NodeId::new(4);
/// How many samples a fade lasts, and so how long it takes until a sink is heard whole.
const FADE: usize = 480;
/// The edge that leads to the sink.
const WAY: EdgeId = EdgeId::new(10);

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(sample: u64) -> Flicks {
    Flicks::from_sample(sample, rate())
}

/// A core with the simplest nodes and the ones of this file.
fn core() -> Core<f32> {
    core_for(Session::new(rate()))
}

fn core_for(session: Session) -> Core<f32> {
    let mut types = registry();
    types.insert(Faulty).expect("an unused name");
    types.insert(Player).expect("an unused name");
    types.insert(Hasty).expect("an unused name");
    types.insert(Count).expect("an unused name");
    types.insert(Sum).expect("an unused name");
    Core::new(session, types)
}

/// A node with a setting for its layout.
fn mono(type_name: &str) -> NodeSpec {
    NodeSpec::new(type_name).with_setting(sink::LAYOUT, Layout::mono())
}

/// A node that leads to the sink.
fn alone(id: NodeId, spec: NodeSpec, out: Key<AudioOutput>) -> Graph {
    let mut graph = Graph::default();
    graph.nodes.insert(id, spec);
    graph.nodes.insert(SINK, mono(sink::NAME));
    graph
        .edges
        .insert(WAY, Edge::new((id, out), (SINK, sink::IN)));
    graph
}

fn voice() -> Graph {
    alone(VOICE, mono("tone"), OUT)
}

fn microphone() -> Graph {
    alone(SOURCE, mono(source::NAME), source::OUT)
}

/// A device that brings sound and takes what comes out.
struct Device {
    /// The value of all samples that it brings.
    sound: f32,
    taken: Vec<f32>,
    /// How many samples it brings in each call.
    brings: usize,
}

impl Device {
    fn new() -> Self {
        Self {
            sound: 1.0,
            taken: Vec::new(),
            brings: usize::MAX,
        }
    }
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        let value = self.sound;
        sound.channels_mut().for_each(|channel| channel.fill(value));
        self.brings.saturating_sub(first)
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        self.taken.extend(sound.channels().flatten());
    }
}

/// So many samples of what comes out.
fn play(audio: &mut AudioSide<f32>, frames: usize) -> Vec<f32> {
    let mut device = Device::new();
    // An application can choose one while it runs.
    let chosen: &mut dyn AudioIo<f32> = &mut device;
    audio.compute(frames, chosen);
    device.taken
}

fn start(id: u64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(60.0).expect("in range"),
        velocity: Amount::ONE,
    }
}

fn curve(from: u64, to: u64, value: Ratio) -> Curve {
    let points = [Point::new(at(to), value, Shape::Linear)];
    Curve::new(at(from), points).expect("a possible curve")
}

#[test]
fn a_call_can_have_any_length() {
    let (mut control, mut audio) = core().start(&microphone()).expect("a right graph");
    assert_eq!(play(&mut audio, 0), []);
    assert_eq!(audio.time(), at(0));
    play(&mut audio, 40);
    assert_eq!(audio.time(), at(40));
    play(&mut audio, 24);
    assert_eq!(audio.time(), at(64));
    assert_eq!(control.take_conditions(), []);
}

/// A device that has had enough.
#[cfg(panic = "unwind")]
struct Full(usize);

#[cfg(panic = "unwind")]
impl AudioIo<f32> for Full {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        // Without this, a core that gives no sound away would never end.
        assert!(first < 2 * self.0, "no sink takes sound");
        sound.silence();
        sound.frames()
    }

    fn write(&mut self, _: NodeId, first: usize, _: Audio<'_, f32>) {
        assert!(first < self.0, "enough");
    }
}

#[test]
#[cfg(panic = "unwind")]
fn a_call_that_never_ends_begins_as_any_other() {
    let (_, mut audio) = core().start(&microphone()).expect("a right graph");
    play(&mut audio, 1);
    let endless = AssertUnwindSafe(|| audio.compute(usize::MAX, &mut Full(100)));
    let reason = catch_unwind(endless).expect_err("the device stops it");
    assert_eq!(reason.downcast_ref::<&str>(), Some(&"enough"));
}

#[test]
fn a_group_makes_no_difference_to_the_sound() {
    let flat = voice();
    let mut grouped = flat.clone();
    let voice = grouped.nodes.remove(&VOICE).expect("it is there");
    let mut group = Group::default();
    group.graph.nodes.insert(VOICE, voice);
    let sound = End::new(VOICE, OUT.name());
    group.outputs.insert("sound".into(), sound);
    let id = GroupId::new(20);
    grouped.groups.insert(id, group);
    let from = End::new(id, "sound");
    grouped.edges.insert(WAY, Edge::new(from, (SINK, sink::IN)));

    let sounds = [flat, grouped].map(|graph| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        // What is in a group can be reached directly.
        let sent = control.send_note(VOICE, at(5), start(0));
        sent.expect("it has an input for notes");
        play(&mut audio, 100)
    });
    assert!(sounds[0][5..].iter().any(|sample| *sample != 0.0));
    assert_eq!(sounds[0], sounds[1]);
}

#[test]
fn what_comes_too_late_applies_at_once_and_is_reported() {
    let play_note = |sample, early: usize| {
        let (mut control, mut audio) = core().start(&voice()).expect("a right graph");
        let mut sound = play(&mut audio, early);
        control
            .send_note(VOICE, at(sample), start(0))
            .expect("room");
        sound.extend(play(&mut audio, 200 - early));
        (sound, control.take_conditions())
    };
    // Two steps are computed by then.
    let (late, conditions) = play_note(10, 40);
    let (expected, none) = play_note(64, 0);
    assert_eq!(late, expected);
    assert_eq!(none, []);
    let [
        Condition::Late {
            to, count: 1, by, ..
        },
    ] = conditions[..]
    else {
        panic!("{conditions:?}");
    };
    assert_eq!((to, by), (Recipient::Node(VOICE), at(64) - at(10)));
}

#[test]
fn what_is_for_now_never_comes_too_late() {
    let play_note = |when: fn(&ControlSide<f32>) -> When, early: usize| {
        let (mut control, mut audio) = core().start(&voice()).expect("a right graph");
        let mut sound = play(&mut audio, early);
        let when = when(&control);
        control.send_note(VOICE, when, start(0)).expect("room");
        sound.extend(play(&mut audio, 200 - early));
        assert_eq!(control.take_conditions(), []);
        sound
    };
    // Two steps are computed by then.
    let expected = play_note(|_| at(64).into(), 0);
    assert_eq!(play_note(|_| When::Now, 40), expected);
    assert_eq!(play_note(|control| control.time().into(), 40), expected);

    let (control, mut audio) = core().start(&voice()).expect("a right graph");
    assert_eq!(control.time(), at(0));
    play(&mut audio, 65);
    assert_eq!(control.time(), at(96));
}

#[test]
fn what_is_for_now_applies_in_the_order_of_sending() {
    let both = [When::Now, at(512).into()];
    for [first, second] in [both, [both[1], both[0]]] {
        let (mut control, mut audio) = core().start(&microphone()).expect("a right graph");
        play(&mut audio, 512);
        let mut send = |when, gain| control.send_gain(WAY, when, Ratio(gain)).expect("room");
        send(first, 0.25);
        send(second, 0.5);
        // What comes later in the step has not been sent yet.
        let mut sound = play(&mut audio, 32);
        send(at(513).into(), 1.0);
        sound.extend(play(&mut audio, 64));
        // The sink hears each a control step later, as the sound of the source does.
        assert_eq!([sound[63], sound[95]], [0.5, 1.0], "{first:?}, {second:?}");
    }
}

fn late(conditions: Vec<Condition>) -> Vec<(Recipient, u64, Flicks)> {
    let late = conditions.into_iter().map(|condition| match condition {
        Condition::Late { to, count, by, .. } => (to, count, by),
        other => panic!("{other:?}"),
    });
    late.collect()
}

#[test]
fn everything_late_is_counted_for_what_it_was_sent_to() {
    let (mut control, mut audio) = core().start(&voice()).expect("a right graph");
    play(&mut audio, 64);
    control.send_gain(WAY, at(33), Ratio(0.5)).expect("room");
    control.send_gain(WAY, at(1), Ratio(0.5)).expect("room");
    control.send_gain(WAY, at(40), Ratio(0.5)).expect("room");
    control.send_transport(transport(rate())).expect("room");
    control.send_gain(WAY, at(64), Ratio(0.5)).expect("room");
    play(&mut audio, 32);
    let expected = [
        (Recipient::Transport, 1, at(64)),
        (Recipient::Edge(WAY), 3, at(64) - at(1)),
    ];
    assert_eq!(late(control.take_conditions()), expected);
    // Each is told once.
    assert_eq!(control.take_conditions(), []);
}

#[test]
fn a_curve_is_late_only_if_its_first_target_has_passed() {
    let gains = |from, to| {
        let (mut control, mut audio) = core().start(&microphone()).expect("a right graph");
        play(&mut audio, 640);
        let up = curve(from, to, Ratio(2.0));
        control.send_gain_curve(WAY, &up).expect("room");
        // The sink hears it a control step later, as the sound of the source does.
        let sound = play(&mut audio, 128).split_off(32);
        // It begins where the gain stands at 640, as everything before that is computed by then.
        assert_eq!(sound[95], 2.0);
        (sound, late(control.take_conditions()))
    };
    // The first one is there in the middle of its way.
    let (sound, conditions) = gains(10, 704);
    assert_eq!(conditions, []);
    assert!((1.4..1.6).contains(&sound[31]), "{}", sound[31]);
    assert_eq!(gains(10, 640).1, []);
    let by = at(640) - at(639);
    assert_eq!(gains(10, 639).1, [(Recipient::Edge(WAY), 1, by)]);
}

#[test]
fn what_comes_late_is_told_later_if_there_is_no_room() {
    let (mut control, mut audio) = core().start(&voice()).expect("a right graph");
    play(&mut audio, 64);
    // Many more than the audio side can tell of at once.
    for _ in 0..1000 {
        let sent = control.send_gain(WAY, at(40), Ratio(0.5));
        sent.expect("room");
    }
    // It applies after all others, and so nobody hears of it.
    control
        .send_transport(transport(rate()).started(at(41)))
        .expect("room");
    play(&mut audio, 32);

    let to = Recipient::Edge(WAY);
    let [(first_to, first, by)] = late(control.take_conditions())[..] else {
        panic!("one line for all of the same kind");
    };
    assert_eq!((first_to, by), (to, at(64) - at(40)));
    play(&mut audio, 32);
    let rest = [(to, 1001 - first, at(64) - at(40))];
    assert_eq!(late(control.take_conditions()), rest);
}

#[test]
fn a_full_queue_refuses_until_there_is_room() {
    let core = core().with_queue_size(3);
    let (mut control, mut audio) = core.start(&voice()).expect("a right graph");
    for id in 0..3 {
        control
            .send_note(VOICE, at(id * 50), start(id))
            .expect("room");
    }
    assert_eq!(
        control.send_note(VOICE, at(0), start(3)),
        Err(SendError::Full)
    );
    // The other two still wait, though the audio side has them.
    play(&mut audio, 32);
    control
        .send_note(VOICE, at(200), start(3))
        .expect("room for one");
    assert_eq!(
        control.send_note(VOICE, at(0), start(4)),
        Err(SendError::Full)
    );
}

#[test]
fn a_curve_takes_room_until_it_is_over() {
    let core = core().with_queue_size(1);
    let (mut control, mut audio) = core.start(&voice()).expect("a right graph");
    let up = curve(0, 100, Ratio(1.5));
    control.send_gain_curve(WAY, &up).expect("room");
    play(&mut audio, 96);
    let refused = control.send_gain_curve(WAY, &up);
    assert_eq!(refused, Err(SendError::Full));
    play(&mut audio, 32);
    control.send_gain_curve(WAY, &up).expect("room again");
}

#[test]
fn what_ends_a_curve_makes_room() {
    let core = core().with_queue_size(2);
    let (mut control, mut audio) = core.start(&voice()).expect("a right graph");
    for _ in 0..5 {
        let time = audio.time();
        let long = [Point::new(at(90_000), Ratio(1.5), Shape::Linear)];
        let long = Curve::new(time, long).expect("a possible curve");
        control.send_gain_curve(WAY, &long).expect("room");
        play(&mut audio, 32);
        control
            .send_gain(WAY, time, Ratio(1.0))
            .expect("room for one");
        play(&mut audio, 32);
    }
}

fn transport(rate: SampleRate) -> Transport {
    let tempo = Tempo::from_bpm(100).expect("not 0");
    Transport::new(rate, tempo, Meter::new(3, 4).expect("not 0"))
}

#[test]
fn what_makes_no_sense_is_not_sent() {
    let graph = {
        let mut graph = voice();
        graph.nodes.insert(OTHER, NodeSpec::new("level"));
        graph
    };
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let nobody = NodeId::new(99);
    let time = at(0);
    let hertz = [Point::new(time, Hertz(1.0), Shape::Hold)];
    let hertz = Curve::new(time, hertz).expect("a possible curve");
    let errors = [
        control.send_note(nobody, time, start(0)),
        control.send_note(OTHER, time, start(0)),
        control.send_value(nobody, LEVEL, time, Ratio(1.0)),
        control.send_value(OTHER, PITCH, time, Hertz(100.0)),
        control.send_value(OTHER, LEVEL, time, Ratio(3.0)),
        control.send_value(OTHER, LEVEL.at(1), time, Ratio(1.0)),
        control.send_curve(nobody, LEVEL, &curve(0, 1, Ratio(1.0))),
        control.send_curve(OTHER, LEVEL, &curve(0, 1, Ratio(3.0))),
        control.send_gain(EdgeId::new(99), time, Ratio(1.0)),
        control.send_gain(WAY, time, Decibels(1.0)),
        control.send_gain(WAY, time, Ratio(1e39)),
        control.send_gain_curve(EdgeId::new(99), &curve(0, 1, Ratio(1.0))),
        control.send_gain_curve(WAY, &hertz),
        control.send_transport(transport(SampleRate::new(44_100).expect("a valid rate"))),
    ];
    let errors = errors.map(|error| chain(&error.expect_err("it makes no sense")));
    let most = f64::from(f32::MAX);
    let other = "node 0000000000004 cannot take this:";
    let level = format!("{other} \"level\", place");
    let gain = "edge 000000000000a cannot take this: \"gain\", place 0:";
    assert_eq!(
        errors,
        [
            "there is no node 0000000000033",
            "node 0000000000004 has no input for notes",
            "there is no node 0000000000033",
            &format!("{other} \"pitch\", place 0: unknown name"),
            &format!("{level} 0: 3 is not between -2 and 2"),
            &format!("{level} 1: the number of places is 1"),
            "there is no node 0000000000033",
            &format!("{level} 0: 3 at point 0 is not between -2 and 2"),
            "there is no edge 0000000000033",
            &format!("{gain} expected ratio and not decibels"),
            &format!(
                "{gain} 1{} is not between -{most} and {most}",
                "0".repeat(39)
            ),
            "there is no edge 0000000000033",
            &format!("{gain} expected ratio and not hertz"),
            "the transport was made for 44100 Hz",
        ]
    );
    play(&mut audio, 64);
    assert_eq!(control.take_conditions(), []);
}

/// A node whose sound and CV are not numbers at some samples.
struct Faulty;

/// Samples of the clock at which the sound is wrong: once, and long after that for a while.
const WRONG: [u64; 4] = [520, 521, 100_000, 100_040];

impl NodeType for Faulty {
    type Settings = ();

    fn name(&self) -> &'static str {
        "faulty"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            )
            .with_cv_output(PLAIN_CV_OUT, "The value that it gives.")
            .with_cv_output(LOUDNESS, "The value that it gives."))
    }
}

const LOUDNESS: Key<CvOutput<Decibels>> = Key::new("loudness");

impl<S: Sample> MakeNode<S> for Faulty {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(FaultyNode {
            sound: start.place(OUT)?,
            cv: start.place(PLAIN_CV_OUT)?,
            loudness: start.place(LOUDNESS)?,
        })
    }
}

struct FaultyNode {
    sound: Place<AudioOutput>,
    cv: Place<CvOutput<Plain>>,
    loudness: Place<CvOutput<Decibels>>,
}

impl<S: Sample> Node<S> for FaultyNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let samples = stretch.sample()..;
        for channel in stretch.output(self.sound).channels_mut() {
            for (sample, at) in channel.iter_mut().zip(samples.clone()) {
                let wrong = if at % 2 == 0 { f64::NAN } else { f64::INFINITY };
                *sample = S::from_f64(if WRONG.contains(&at) { wrong } else { 0.5 });
            }
        }
        // Silence is a level.
        stretch.set_cv(self.loudness, Decibels(f64::NEG_INFINITY));
        let is_wrong = stretch.sample() == 200_000 / 32 * 32;
        stretch.set_cv(self.cv, Plain(if is_wrong { f64::NAN } else { 0.5 }));
    }
}

/// When values of a node that are no numbers began and ended.
fn faults(control: &mut ControlSide<f32>, of: NodeId) -> Vec<Phase> {
    let conditions = control.take_conditions().into_iter();
    let faults = conditions.filter_map(|condition| match condition {
        Condition::NotANumber { node, phase, .. } if node == of => Some(phase),
        _ => None,
    });
    faults.collect()
}

#[test]
fn what_is_not_a_number_becomes_zero_and_is_reported_once() {
    let graph = alone(VOICE, NodeSpec::new("faulty"), OUT);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    play(&mut audio, FADE);
    let sound = play(&mut audio, 64);
    // Only the samples that were wrong.
    for (at, sample) in (FADE as u64..).zip(&sound) {
        assert_eq!(*sample, if WRONG.contains(&at) { 0.0 } else { 0.5 }, "{at}");
    }
    assert_eq!(faults(&mut control, VOICE), [Phase::Begins]);
    // It is over after a second without a fault.
    play(&mut audio, 48_000 - 32 - 1);
    assert_eq!(faults(&mut control, VOICE), []);
    play(&mut audio, 33);
    assert_eq!(faults(&mut control, VOICE), [Phase::Ends]);
    play(&mut audio, 60_000);
    assert_eq!(faults(&mut control, VOICE), [Phase::Begins]);

    // By now it is over, and has begun again in the CV. For an application that asks only here, it
    // has never stopped.
    play(&mut audio, 100_000);
    assert_eq!(faults(&mut control, VOICE), []);
}

/// A device that has nothing for one source, and this value for the other.
struct HalfDevice(f32);

impl AudioIo<f32> for HalfDevice {
    fn read(&mut self, id: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        sound
            .channels_mut()
            .for_each(|channel| channel.fill(self.0));
        if id == SOURCE { sound.frames() } else { 0 }
    }

    fn write(&mut self, _: NodeId, _: usize, _: Audio<'_, f32>) {}
}

#[test]
fn a_fault_is_told_later_if_there_is_no_room() {
    let mut graph = microphone();
    graph.nodes.insert(OTHER, mono(source::NAME));
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    // A source without sound tells of it in every step, so that no room is left.
    audio.compute(32 * 1000, &mut HalfDevice(0.5));
    audio.compute(32, &mut HalfDevice(f32::NAN));
    audio.compute(32, &mut HalfDevice(0.5));
    assert_eq!(faults(&mut control, SOURCE), []);
    audio.compute(32, &mut HalfDevice(0.5));
    assert_eq!(faults(&mut control, SOURCE), [Phase::Begins]);
    for _ in 0..9 {
        audio.compute(4800, &mut HalfDevice(0.5));
        assert_eq!(faults(&mut control, SOURCE), []);
    }
    audio.compute(4800, &mut HalfDevice(0.5));
    assert_eq!(faults(&mut control, SOURCE), [Phase::Ends]);
}

#[test]
fn a_device_gets_only_numbers() {
    let mut graph = microphone();
    let way = graph.edges.get_mut(&WAY).expect("it is there");
    // Too much for a sample.
    way.gain = Ratio(3e38).into();
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let mut device = Device::new();
    device.sound = 8.0;
    audio.compute(100, &mut device);
    assert_eq!(device.taken, [0.0; 100]);
    let conditions = control.take_conditions();
    assert!(
        matches!(
            conditions[..],
            [Condition::NotANumber {
                node: SINK,
                phase: Phase::Begins,
                ..
            }]
        ),
        "{conditions:?}"
    );
}

/// A new instrument that begins with a note is whole from its first sample on, while what was there
/// before still goes. Each of them alone is no more than a sample can be.
#[test]
fn a_fade_gives_only_numbers() {
    let mut graph = microphone();
    let way = graph.edges.get_mut(&WAY).expect("it is there");
    way.gain = Ratio(3e38).into();
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let edit = Edit::new([
        Change::AddNode {
            id: VOICE,
            node: mono("tone").with_value(PITCH, Hertz(20.0)),
            group: None,
        },
        Change::ReplaceEdge {
            id: WAY,
            edge: Edge::new((VOICE, OUT), (SINK, sink::IN)).with_gain(Ratio(1e37)),
        },
    ]);
    let preparer = control.preparer().expect("nothing is withdrawn");
    let edit = preparer.prepare(edit).expect("it makes sense");
    let moment = 2 * FADE;
    control.send_edit(edit, at(moment as u64)).expect("room");
    let sent = control.send_note(VOICE, at(moment as u64), start(0));
    sent.expect("room");
    let sound = play(&mut audio, 4 * FADE);
    assert_eq!(sound[moment - 1], 3e38);
    assert_eq!(sound[moment], 0.0);
    assert!(sound.iter().all(|sample| sample.is_finite()));
    assert!(sound[moment + FADE..].iter().all(|sample| *sample > 9e37));
    assert_eq!(faults(&mut control, SINK), [Phase::Begins]);
}

#[test]
fn a_node_that_goes_says_what_became_of_its_notes_and_faults() {
    let mut graph = microphone();
    graph.nodes.insert(VOICE, NodeSpec::new("faulty"));
    graph.nodes.insert(OTHER, mono(source::NAME));
    let harmony = NodeId::new(77);
    graph.nodes.insert(harmony, NodeSpec::new("harmony"));
    let hasty = NodeId::new(78);
    graph.nodes.insert(hasty, NodeSpec::new("hasty"));
    let core = core_for(Session::new(rate()).with_note_events(1));
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let gone = [VOICE, OTHER, harmony, hasty].map(|id| Change::RemoveNode { id });
    let preparer = control.preparer().expect("nothing is withdrawn");
    let edit = preparer.prepare(Edit::new(gone));
    let edit = edit.expect("they are there");
    let gone = WRONG[2] + 96;
    control.send_edit(edit, at(gone)).expect("room");
    // It hands on one note, and has no room for the second one that it adds.
    let sent = control.send_note(harmony, at(gone - 10), start(1));
    sent.expect("room");
    // It gives its note for the next control step.
    let sent = control.send_note(hasty, at(gone - 10), start(1));
    sent.expect("room");
    // The first fault is over by then.
    let heard = 60_000;
    play(&mut audio, heard);
    let both = [Phase::Begins, Phase::Ends];
    assert_eq!(faults(&mut control, VOICE), both);
    // The sources tell of their silence until there is no room, long before the second fault.
    let mut silent = Device::new();
    silent.brings = 0;
    audio.compute(50_000, &mut silent);

    let conditions = control.take_conditions();
    let faults = conditions.iter().filter_map(|condition| match condition {
        Condition::NotANumber { phase, .. } => Some(*phase),
        _ => None,
    });
    assert_eq!(faults.collect::<Vec<_>>(), both);
    let missed = conditions.iter().filter_map(|condition| match condition {
        Condition::SourceTooShort {
            source: OTHER,
            samples,
            ..
        } => Some(*samples),
        _ => None,
    });
    let end = gone + FADE as u64;
    assert_eq!(missed.collect::<Vec<_>>(), [end - heard as u64]);
    let is_dropped = |condition: &Condition| match condition {
        Condition::NotesDropped { node, count, .. } => (*node, *count) == (harmony, 1),
        _ => false,
    };
    assert!(conditions.iter().any(is_dropped), "{conditions:?}");
    let is_misplaced = |condition: &Condition| match condition {
        Condition::NotesMisplaced { node, count, .. } => (*node, *count) == (hasty, 1),
        _ => false,
    };
    assert!(conditions.iter().any(is_misplaced), "{conditions:?}");
}

#[test]
fn a_fault_is_told_even_if_the_node_is_gone_when_the_application_asks() {
    let graph = alone(VOICE, NodeSpec::new("faulty"), OUT);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let preparer = control.preparer().expect("nothing is withdrawn");
    let edit = preparer.prepare(Edit::new([Change::RemoveNode { id: VOICE }]));
    let edit = edit.expect("it is there");
    let gone = FADE as u64 + 64;
    control.send_edit(edit, at(gone)).expect("room");
    play(&mut audio, 3 * FADE);
    assert_eq!(faults(&mut control, VOICE), [Phase::Begins, Phase::Ends]);
}

/// The sum of all that it hears, of which it forgets half in each control step. As in a filter, what is
/// not a number stays.
struct Sum;

const SUM_LEVEL: Key<CvInput<Decibels>> = Key::new("level");

impl NodeType for Sum {
    type Settings = ();

    fn name(&self) -> &'static str {
        "sum"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(
                IN,
                "The sound that it hears.",
                Channels::Fixed(Layout::mono()),
            )
            .with_cv_input(PLAIN_CV, "The value that it hears.")
            .with_cv_input(SUM_LEVEL, "The value that it hears.")
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Sum {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(SumNode {
            input: start.place(IN)?,
            cv: start.place(PLAIN_CV)?,
            level: start.place(SUM_LEVEL)?,
            output: start.place(OUT)?,
            sum: 0.0,
        })
    }
}

struct SumNode {
    input: Place<AudioInput>,
    cv: Place<CvInput<Plain>>,
    level: Place<CvInput<Decibels>>,
    output: Place<AudioOutput>,
    sum: f64,
}

impl<S: Sample> Node<S> for SumNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        self.sum *= 0.5;
        for sample in stretch.input(self.input).channels().flatten() {
            self.sum += (*sample).into();
        }
        self.sum += stretch.cv(self.cv).now.0;
        self.sum += math::db_to_gain(stretch.cv(self.level).now.0);
        let output = S::from_f64(self.sum);
        let mut sound = stretch.output(self.output);
        sound
            .channels_mut()
            .for_each(|channel| channel.fill(output));
    }
}

#[test]
fn a_gain_brings_no_node_what_is_not_a_number() {
    // The sound is 8 and the wave goes up to 9, which is too much for a sample with such gains. And
    // silence turned over is no level.
    let ways: [(End, Target, f64); 3] = [
        ((SOURCE, source::OUT).into(), (OTHER, IN).into(), 3e38),
        ((SINK, CV_OUT).into(), (OTHER, PLAIN_CV).into(), 3e38),
        ((VOICE, LOUDNESS).into(), (OTHER, SUM_LEVEL).into(), -1.0),
    ];
    for (from, to, gain) in ways {
        let mut graph = Graph::default();
        let wave = NodeSpec::new("wave").with_value(HEIGHT, Ratio(2.0));
        graph.nodes.insert(SINK, wave.with_value(DEPTH, Ratio(2.0)));
        graph.nodes.insert(VOICE, NodeSpec::new("faulty"));
        graph.nodes.insert(SOURCE, mono(source::NAME));
        graph.nodes.insert(OTHER, NodeSpec::new("sum"));
        graph
            .edges
            .insert(WAY, Edge::new(from, to).with_gain(Ratio(gain)));
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        audio.compute(32 * 20, &mut HalfDevice(8.0));
        assert_eq!(faults(&mut control, OTHER), [Phase::Begins], "{gain}");
        // Also on the way there from a gain that brings only numbers.
        let changes = [
            (1.0, Phase::Ends),
            (gain, Phase::Begins),
            (1.0, Phase::Ends),
        ];
        for (gain, phase) in changes {
            let sent = control.send_gain(WAY, When::Now, Ratio(gain));
            sent.expect("a right gain");
            audio.compute(50_000, &mut HalfDevice(8.0));
            assert_eq!(faults(&mut control, OTHER), [phase], "{gain}");
        }
    }
}

#[test]
fn a_source_with_too_few_samples_is_silent_and_reported() {
    let mut graph = microphone();
    graph.nodes.insert(OTHER, mono(source::NAME));
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let mut device = Device::new();
    // A source is heard one control step later than all else.
    audio.compute(FADE + 32, &mut device);
    device.taken.clear();
    device.brings = 40;
    audio.compute(100, &mut device);
    device.brings = 0;
    audio.compute(100, &mut device);
    // One control step later than it was brought.
    let expected = [&[1.0; 32 + 40][..], &[0.0; 128]].concat();
    assert_eq!(device.taken, expected);
    // The last step was not computed yet.
    assert_eq!(short(&mut control), [(SOURCE, 152), (OTHER, 152)]);
}

/// How many samples each source missed.
fn short(control: &mut ControlSide<f32>) -> Vec<(NodeId, u64)> {
    let conditions = control.take_conditions().into_iter();
    let short = conditions.map(|condition| match condition {
        Condition::SourceTooShort {
            source, samples, ..
        } => (source, samples),
        other => panic!("{other:?}"),
    });
    short.collect()
}

/// A device that only plays.
struct Speakers;

impl AudioIo<f32> for Speakers {
    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        assert!(sound.channels().flatten().all(|sample| *sample == 0.0));
    }
}

#[test]
fn a_device_need_not_bring_sound() {
    let (mut control, mut audio) = core().start(&microphone()).expect("a right graph");
    for _ in 0..3 {
        audio.compute(32, &mut Speakers);
    }
    assert_eq!(short(&mut control), [(SOURCE, 64)]);
}

#[test]
fn notes_that_an_output_does_not_take_are_reported() {
    let mut graph = voice();
    for id in [OTHER, SOURCE] {
        graph.nodes.insert(id, NodeSpec::new("harmony"));
    }
    let core = core_for(Session::new(rate()).with_note_events(3));
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    // Each has a second one, so half of those of the first node find no room.
    for sample in [0, 1, 2, 40, 41, 42] {
        let sent = control.send_note(OTHER, at(sample), start(sample));
        sent.expect("room");
    }
    for sample in [50, 51] {
        let sent = control.send_note(SOURCE, at(sample), start(sample));
        sent.expect("room");
    }
    play(&mut audio, 64);
    let conditions = control.take_conditions().into_iter();
    let dropped = conditions.map(|condition| match condition {
        Condition::NotesDropped { node, count, .. } => (node, count),
        other => panic!("{other:?}"),
    });
    assert_eq!(dropped.collect::<Vec<_>>(), [(OTHER, 6), (SOURCE, 1)]);
}

/// Gives each note at once, although it is for a later sample.
struct Hasty;

struct HastyNode(Place<NoteOutput>);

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
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes that it hears.")
            .with_note_output(NOTES_OUT, "The notes that it gives."))
    }
}

impl<S: Sample> MakeNode<S> for Hasty {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(HastyNode(start.place(NOTES_OUT)?))
    }
}

impl<S: Sample> Node<S> for HastyNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        for event in stretch.notes() {
            stretch.send_note(self.0, event.later(20, stretch.session().rate()));
        }
    }
}

#[test]
fn notes_that_a_node_gives_for_other_samples_are_reported() {
    let mut graph = voice();
    graph.nodes.insert(OTHER, NodeSpec::new("hasty"));
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    // Those from the 13th sample of a control step on are for the next one.
    for sample in [0, 11, 12, 40, 63] {
        let sent = control.send_note(OTHER, at(sample), start(sample));
        sent.expect("room");
    }
    play(&mut audio, 64);
    let [Condition::NotesMisplaced { node, count, .. }] = control.take_conditions()[..] else {
        panic!("one node has done so");
    };
    assert_eq!((node, count), (OTHER, 2));
}

/// Repeats a sound that the application hands over.
struct Player;

const SOUND: Key<DataId> = Key::new("sound");

impl NodeType for Player {
    type Settings = DataId;

    fn name(&self) -> &'static str {
        "player"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let sound = Description::data(
            SOUND,
            "What it does.",
            Content::Numbers {
                meaning: "samples".into(),
            },
        );
        Ok(Descriptions::settings([sound])?)
    }

    fn read(&self, settings: &Values) -> Result<DataId, NodeError> {
        Ok(settings.get(SOUND)?)
    }

    fn describe(&self, _: &DataId, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new().with_audio_output(
            OUT,
            "The sound that it gives.",
            Channels::Fixed(Layout::mono()),
        ))
    }
}

impl<S: Sample> MakeNode<S> for Player {
    fn make(&self, sound: &DataId, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(PlayerNode {
            out: start.place(OUT)?,
            sound: start.data(*sound)?,
        })
    }
}

struct PlayerNode {
    out: Place<AudioOutput>,
    sound: DataHandle,
}

impl<S: Sample> Node<S> for PlayerNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let Data::Numbers(numbers) = &*self.sound else {
            return;
        };
        let mut output = stretch.output(self.out);
        let [output] = output.channel_array_mut().expect("mono");
        for (sample, number) in output.iter_mut().zip(numbers.iter().cycle()) {
            *sample = S::from_f64(*number);
        }
    }
}

#[test]
fn a_node_reads_data_for_as_long_as_it_plays() {
    let id = DataId::new(7);
    let graph = alone(VOICE, NodeSpec::new("player").with_setting(SOUND, id), OUT);
    let other = Data::Numbers([1.0].into());
    let mut data = DataStore::new();
    data.insert(DataId::new(8), other).expect("an unused id");
    let error = core().with_data(data).start(&graph).expect_err("no data");
    let text = "node 0000000000003 is not possible: there is no data with the id 7";
    assert_eq!(chain(&error), text);
    assert_eq!(error.refusals.reasons().len(), 1);
    // Whoever expects a start to work does not want all samples in the message.
    let debug = format!("{error:?}");
    assert!(debug.contains("Refusals"), "{debug}");
    assert!(!debug.contains("Numbers"), "{debug}");

    // The core is still there, with its types and its data.
    let mut core = error.core;
    let numbers = Data::Numbers([0.5, 0.25].into());
    let handle = core.data_mut().insert(id, numbers);
    drop(handle.expect("an unused id"));
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    assert_eq!(control.data_mut().free_unused(), 1);
    assert_eq!(control.data_mut().free_unused(), 0);
    play(&mut audio, FADE);
    assert_eq!(play(&mut audio, 32), [0.5, 0.25].repeat(16));
    // The application stops the device, but another node could still be made of the data.
    let preparer = control.preparer().expect("nothing is withdrawn");
    drop(audio);
    assert_eq!(control.data_mut().free_unused(), 0);
    let edit = Edit::new([Change::ClearNode { id: VOICE }]);
    drop(preparer.prepare(edit).expect("the data is there"));
    // Nobody needs it any more.
    drop(preparer);
    assert_eq!(control.data_mut().free_unused(), 1);
}

/// Gives, at each note, how hard it was struck. The notes have to come in the order of their ids.
struct Count;

impl NodeType for Count {
    type Settings = ();

    fn name(&self) -> &'static str {
        "count"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes that it hears.")
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Count {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let out = start.place(OUT)?;
        Ok(CountNode { out, next: 0 })
    }
}

struct CountNode {
    out: Place<AudioOutput>,
    next: u64,
}

impl<S: Sample> Node<S> for CountNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (first, notes) = (stretch.sample(), stretch.notes());
        let mut output = stretch.output(self.out);
        output.silence();
        let [output] = output.channel_array_mut().expect("mono");
        for event in notes {
            if let NoteAction::Start { id, velocity, .. } = event.action {
                assert_eq!(id, NoteId(self.next));
                self.next += 1;
                let place = usize::try_from(event.sample - first).expect("within the stretch");
                output[place] += S::from_f64(velocity.get());
            }
        }
    }
}

#[test]
#[cfg(not(target_family = "wasm"))]
#[expect(clippy::disallowed_methods, reason = "an application has threads")]
fn nothing_is_lost_between_two_threads_when_the_queue_is_full() {
    const NOTES_SENT: u64 = 20_000;
    let core = core().with_queue_size(16);
    let graph = alone(VOICE, NodeSpec::new("count"), OUT);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    // Until the sink has faded in.
    play(&mut audio, FADE);

    let is_sent = AtomicBool::new(false);
    let mut refused = 0;
    let heard = std::thread::scope(|scope| {
        let is_sent = &is_sent;
        let heard = scope.spawn(move || {
            let (mut heard, mut since) = (0.0, 0);
            while heard < f64::from(u32::try_from(NOTES_SENT).expect("a few")) {
                // All are late, so that the last ones are there soon after they were sent.
                since += u64::from(is_sent.load(Ordering::Acquire));
                assert!(since < 100, "some notes are lost");
                heard += play(&mut audio, 40).into_iter().map(f64::from).sum::<f64>();
            }
            heard
        });
        for id in 0..NOTES_SENT {
            // All come late, and so in the order in which they were sent.
            while let Err(error) = control.send_note(VOICE, at(0), start(id)) {
                assert_eq!(error, SendError::Full);
                refused += 1;
                assert!(!heard.is_finished(), "nobody makes room any more");
                std::thread::yield_now();
            }
        }
        is_sent.store(true, Ordering::Release);
        heard.join().expect("the notes are in order")
    });
    assert!(refused > 0);
    assert!((heard - 20_000.0).abs() < 0.5);
}

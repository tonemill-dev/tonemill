//! What the audio side does with the samples and the turns of its nodes.

use std::collections::BTreeMap;

use super::*;
use crate::control::{ControlSide, Core};
use crate::curve::{Point, Shape};
use crate::edit::{Change, Edit};
use crate::graph::{CvAction, Edge, EdgeId, Graph, NodeSpec, Target};
use crate::node::{
    Activity, AudioInputs, AudioOutput, Channels, CvInput, CvOutput, MakeNode, Node,
    NodeDescription, NodeError, NodeType, NoteInputs, NoteOutput, Place, Start, Stretch,
};
use crate::nodes::{loop_delay, sink, source};
use crate::parameter::{Description, Descriptions, Key, Values};
use crate::past::Past;
use crate::registry::Registry;
use crate::unit::{Octaves, Plain, QuarterNotes, Ratio, Seconds, Time};
use crate::{Amount, Layout, Meter, NoteId, Pitch, SampleRate, Tempo, TempoLine};

/// In a whole buffer, and in a stretch of it.
#[test]
fn what_is_no_number_is_mended_in_every_channel() {
    for frames in [0..8, 2..5] {
        for channel in [0, 1] {
            let mut buffer = AudioBuffer::<f64>::new(2, 8);
            let mut all = buffer.write(0..8);
            all.channels_mut().for_each(|samples| samples.fill(1.0));
            assert!(mend(&mut buffer, &frames));
            for (place, fault) in [(3, f64::NAN), (4, f64::INFINITY)] {
                let mut all = buffer.write(0..8);
                let samples = all.channels_mut().nth(channel);
                samples.expect("there are two")[place] = fault;
            }
            assert!(!mend(&mut buffer, &frames), "channel {channel}");
            let mut expected = [[1.0; 8]; 2];
            expected[channel][3..5].fill(0.0);
            let mended = buffer.read(0..8);
            assert!(
                mended
                    .channels()
                    .eq(expected.iter().map(|samples| &samples[..]))
            );
        }
    }
}

const INS: Key<AudioInputs> = Key::new("ins");
const NOTES: Key<NoteInputs> = Key::new("notes");
const CV: Key<CvInput<Plain>> = Key::new("cv");
const OUT: Key<AudioOutput> = Key::new("out");
const NOTES_OUT: Key<NoteOutput> = Key::new("notes out");
const CV_OUT: Key<CvOutput<Plain>> = Key::new("cv out");
const LEVEL: Key<Ratio> = Key::new("level");
const TIME: Key<Time> = Key::new("time");
const LATENCY: Key<u32> = Key::new("latency");

/// The sum of what it hears, with a level, as long as that is loud enough. Each note that begins gives one
/// sample that says where all its values stand, but for those of two pitches with which something is wrong.
/// It rests whenever it can.
struct Strip;

/// The pitch of a note that gives a sample that is no number.
const NO_NUMBER: f64 = 0.0;
/// The pitch of a note that is handed on for a sample of another control step.
const MISPLACED: f64 = 1.0;

impl NodeType for Strip {
    type Settings = u32;

    fn name(&self) -> &'static str {
        "strip"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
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
        let level = Ratio(-9.0)..=Ratio(9.0);
        let (seconds, notes) = (
            Seconds(0.0)..=Seconds(9.0),
            QuarterNotes(0.0)..=QuarterNotes(9.0),
        );
        let quarter = Time::QuarterNotes(1.0);
        Ok(NodeDescription::new()
            .with_audio_inputs(INS, "What it hears.", mono())
            .with_note_inputs(NOTES, "The notes that it hears.")
            .with_cv_input(CV, "The value that it hears.")
            .with_audio_output(OUT, "What it gives.", mono())
            .with_note_output(NOTES_OUT, "The notes that it gives.")
            .with_parameters(Descriptions::parameters([
                Description::number(LEVEL, "How loud it is.", level, Ratio(1.0))?,
                Description::time(TIME, "What it does.", seconds, notes, quarter)?,
            ])?)
            .with_latency(*latency as usize))
    }
}

impl<S: Sample> MakeNode<S> for Strip {
    fn make(&self, _: &u32, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(StripNode {
            inputs: start.place(INS)?,
            cv: start.place(CV)?,
            output: start.place(OUT)?,
            notes: start.place(NOTES_OUT)?,
            level: start.place(LEVEL)?,
            time: start.place(TIME)?,
            values: [S::ZERO; STEP].into(),
        })
    }
}

struct StripNode<S> {
    inputs: Place<AudioInputs>,
    cv: Place<CvInput<Plain>>,
    output: Place<AudioOutput>,
    notes: Place<NoteOutput>,
    level: Place<Ratio>,
    time: Place<Time>,
    values: Box<[S]>,
}

impl<S: Sample> Node<S> for StripNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (cv, time) = (stretch.cv(self.cv), stretch.parameter(self.time));
        stretch.write_line(stretch.parameter(self.level), &mut self.values);
        let mut sound = [S::ZERO; STEP];
        for (_, input) in stretch.sounding(self.inputs) {
            for (sound, input) in sound.iter_mut().zip(input.channel(0).expect("mono")) {
                *sound += *input;
            }
        }
        for (sound, level) in sound.iter_mut().zip(&self.values) {
            *sound *= *level;
        }
        for event in stretch.notes() {
            let mut event = *event;
            if let NoteAction::Start { pitch, .. } = event.action {
                let place = usize::try_from(event.sample - stretch.sample()).expect("small");
                let values = [cv.before.0, cv.now.0, time.before.0, time.now.0];
                let weights = [1.0, 0.1, 0.01, 0.001];
                let sum: f64 = values
                    .iter()
                    .zip(weights)
                    .map(|(value, by)| value * by)
                    .sum();
                sound[place] += self.values[place] + S::from_f64(sum);
                if pitch == Pitch::new(NO_NUMBER).expect("in range") {
                    sound[place] = S::from_f64(f64::NAN);
                }
                if pitch == Pitch::new(MISPLACED).expect("in range") {
                    event.sample += 5 * STEP as u64;
                }
            }
            stretch.send_note(self.notes, event);
        }
        let is_quiet = |sample: &S| sample.abs() <= S::from_f64(1e-3);
        if !sound.iter().all(is_quiet) {
            let mut output = stretch.output(self.output);
            let [output] = output.channel_array_mut().expect("mono");
            output.copy_from_slice(&sound[..output.len()]);
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

/// CV that stands where its parameter does. It never rests.
struct Knob;

impl NodeType for Knob {
    type Settings = ();

    fn name(&self) -> &'static str {
        "knob"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let level = Ratio(-9.0)..=Ratio(9.0);
        let level = Description::number(LEVEL, "Where it stands.", level, Ratio(0.5))?;
        Ok(NodeDescription::new()
            .with_cv_output(CV_OUT, "The value that it gives.")
            .with_parameters(Descriptions::parameters([level])?))
    }
}

impl<S: Sample> MakeNode<S> for Knob {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(KnobNode {
            output: start.place(CV_OUT)?,
            level: start.place(LEVEL)?,
        })
    }
}

struct KnobNode {
    output: Place<CvOutput<Plain>>,
    level: Place<Ratio>,
}

impl<S: Sample> Node<S> for KnobNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let level = stretch.parameter(self.level).now;
        stretch.set_cv(self.output, Plain(level.0));
    }
}

/// Sound in its first control step, and none after it.
struct Click;

impl NodeType for Click {
    type Settings = ();

    fn name(&self) -> &'static str {
        "click"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new().with_audio_output(OUT, "What it gives.", mono))
    }
}

impl<S: Sample> MakeNode<S> for Click {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let output = start.place(OUT)?;
        Ok(ClickNode {
            output,
            is_over: false,
        })
    }
}

struct ClickNode {
    output: Place<AudioOutput>,
    is_over: bool,
}

impl<S: Sample> Node<S> for ClickNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if !std::mem::replace(&mut self.is_over, true) {
            let mut output = stretch.output(self.output);
            output.channels_mut().for_each(|all| all.fill(S::ONE));
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

const STEP: usize = 32;
const SOURCE: NodeId = NodeId::new(1);
const KNOB: NodeId = NodeId::new(2);
/// Hands its notes on to the first strip. The knob moves its values, and it hears nothing later.
const PLAYER: NodeId = NodeId::new(3);
/// It has latency, for which everything beside it waits.
const LATE: NodeId = NodeId::new(4);
const FIRST: NodeId = NodeId::new(5);
/// The knob moves its level.
const SECOND: NodeId = NodeId::new(6);
const MIX: NodeId = NodeId::new(7);
const REPEATS: NodeId = NodeId::new(8);
const SINK: NodeId = NodeId::new(9);
/// From the knob to the input of the first strip, and to the levels of the second one and of the player.
const TO_INPUT: EdgeId = EdgeId::new(20);
const TO_LEVEL: EdgeId = EdgeId::new(21);
const TO_PLAYER: EdgeId = EdgeId::new(30);

/// Two strips in a row that lead into a mix with an echo, with everything that can reach them. All that
/// does not come through the late node is heard later.
fn graph() -> Graph {
    let mono = |name: &str| NodeSpec::new(name).with_setting(sink::LAYOUT, Layout::mono());
    let repeats = NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, 700);
    let level = |strip| Target::parameter(strip, LEVEL, CvAction::Moves);
    let time = Target::parameter(PLAYER, TIME, CvAction::Moves);
    Graph {
        nodes: BTreeMap::from([
            (SOURCE, mono(source::NAME)),
            (KNOB, NodeSpec::new("knob")),
            (PLAYER, NodeSpec::new("strip")),
            (LATE, NodeSpec::new("strip").with_setting(LATENCY, 100)),
            (FIRST, NodeSpec::new("strip")),
            (SECOND, NodeSpec::new("strip")),
            (MIX, NodeSpec::new("strip")),
            (REPEATS, repeats),
            (SINK, mono(sink::NAME)),
        ]),
        edges: BTreeMap::from([
            (TO_INPUT, Edge::new((KNOB, CV_OUT), (FIRST, CV))),
            (
                TO_LEVEL,
                Edge::new((KNOB, CV_OUT), level(SECOND)).with_gain(Ratio(0.5)),
            ),
            (
                TO_PLAYER,
                Edge::new((KNOB, CV_OUT), level(PLAYER)).with_gain(Ratio(0.5)),
            ),
            (
                EdgeId::new(31),
                Edge::new((KNOB, CV_OUT), time).with_gain(Octaves(0.5)),
            ),
            (EdgeId::new(32), Edge::new((PLAYER, OUT), (MIX, INS.at(2)))),
            (
                EdgeId::new(22),
                Edge::new((SOURCE, source::OUT), (FIRST, INS.at(0))),
            ),
            (EdgeId::new(23), Edge::new((LATE, OUT), (FIRST, INS.at(1)))),
            (
                EdgeId::new(24),
                Edge::new((PLAYER, NOTES_OUT), (FIRST, NOTES.at(0))),
            ),
            (
                EdgeId::new(25),
                Edge::new((FIRST, OUT), (SECOND, INS.at(0))),
            ),
            (EdgeId::new(26), Edge::new((SECOND, OUT), (MIX, INS.at(0)))),
            (
                EdgeId::new(27),
                Edge::new((MIX, OUT), (REPEATS, loop_delay::IN)),
            ),
            (
                EdgeId::new(28),
                Edge::new((REPEATS, loop_delay::OUT), (MIX, INS.at(1))).with_gain(Ratio(0.1)),
            ),
            (EdgeId::new(29), Edge::new((MIX, OUT), (SINK, sink::IN))),
        ]),
        ..Graph::default()
    }
}

/// A device whose source sounds in some of its calls.
#[derive(Default)]
struct Device {
    sounds: bool,
    heard: Vec<f64>,
}

impl AudioIo<f64> for Device {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f64>) -> usize {
        for channel in sound.channels_mut() {
            channel.fill(1.0);
        }
        if self.sounds { sound.frames() } else { 0 }
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f64>) {
        self.heard.extend(sound.channel(0).expect("mono"));
    }
}

fn start(graph: &Graph) -> (ControlSide<f64>, AudioSide<f64>) {
    let mut types = Registry::new();
    types.insert(Strip).expect("a new name");
    types.insert(Knob).expect("a new name");
    types.insert(Click).expect("a new name");
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let core = Core::new(Session::new(rate), types);
    core.start(graph).expect("a right graph")
}

/// How many nodes take their turns in the next control step.
fn turns(audio: &AudioSide<f64>) -> usize {
    let plan = &audio.schedule.plan;
    let (mut next, mut count) = (0, 0);
    while let Some(places) = plan.next_turn(next) {
        next = places.end;
        let own = plan.turns[places].iter();
        count += own
            .filter(|planned| matches!(planned, Planned::Turn(_)))
            .count();
    }
    count
}

/// Computes a control step, or some of them. In one of two ways, every node takes its turn in each one.
fn compute(audio: &mut AudioSide<f64>, steps: usize, device: &mut Device, all_run: bool) {
    for _ in 0..steps {
        if all_run {
            audio.schedule.plan.wake_all();
        }
        audio.compute(STEP, device);
    }
}

fn note() -> NoteAction {
    note_at(60.0)
}

fn note_at(pitch: f64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(1),
        pitch: Pitch::new(pitch).expect("in range"),
        velocity: Amount::ONE,
    }
}

/// What the sink has while something happens in each scene, and which conditions there are. In one of two
/// ways, every node takes its turn in every control step.
fn play(scenes: &[Scene], all_run: bool) -> (Vec<f64>, Vec<Condition>) {
    let (mut control, mut audio) = start(&graph());
    let mut device = Device::default();
    for scene in scenes {
        (scene.happens)(&mut control, audio.time());
        for step in 0..SCENE {
            device.sounds = scene.sounds && step == 3;
            compute(&mut audio, 1, &mut device, all_run);
        }
        let turns = turns(&audio);
        assert!(all_run || turns == ALWAYS, "{turns} after {}", scene.name);
    }
    (device.heard, control.take_conditions())
}

/// How many turns are always taken: the source, the knob and the sink.
const ALWAYS: usize = 3;
/// How many control steps a scene lasts, at the end of which everything rests.
const SCENE: usize = 400;

struct Scene {
    name: &'static str,
    sounds: bool,
    happens: fn(&mut ControlSide<f64>, Flicks),
}

/// So many samples later.
fn after(time: Flicks, samples: u64) -> Flicks {
    time + Flicks::from_sample(samples, SampleRate::new(48_000).expect("a valid rate"))
}

/// Within a control step, and not at its beginning.
const WITHIN: u64 = 45;
/// How long all that moves does so.
const MOVES: u64 = 1700;
/// While it moves, once it stands still everywhere, and once everything rests again.
const ASKS: [u64; 3] = [1500, 2000, 6007];
/// Before the first of these, in the same control step.
const RIGHT_BEFORE: u64 = 1490;

/// Notes that say where the values of the strips stand.
fn ask(control: &mut ControlSide<f64>, time: Flicks) {
    for samples in ASKS {
        for strip in [PLAYER, FIRST, SECOND] {
            control
                .send_note(strip, after(time, samples), note())
                .expect("room");
        }
    }
}

fn line(from: Flicks, to: Ratio) -> Curve {
    let point = Point::new(after(from, MOVES), to, Shape::Linear);
    Curve::new(from, [point]).expect("a possible curve")
}

fn change(control: &mut ControlSide<f64>, time: Flicks, changes: Vec<Change>) {
    let preparer = control.preparer().expect("nothing is withdrawn");
    let edit = preparer.prepare(Edit::new(changes)).expect("a right edit");
    control.send_edit(edit, time).expect("room");
}

const fn scene(name: &'static str, happens: fn(&mut ControlSide<f64>, Flicks)) -> Scene {
    Scene {
        name,
        sounds: false,
        happens,
    }
}

const SCENES: [Scene; 14] = [
    scene("the start", |_, _| {}),
    Scene {
        name: "sound",
        sounds: true,
        happens: |_, _| {},
    },
    scene("a note to a strip", |control, time| {
        control
            .send_note(FIRST, after(time, 45), note())
            .expect("room");
    }),
    scene("a note through another node", |control, time| {
        control
            .send_note(PLAYER, after(time, 45), note())
            .expect("room");
    }),
    scene("sound with latency", |control, time| {
        control
            .send_note(LATE, after(time, 45), note())
            .expect("room");
    }),
    scene("a value", |control, time| {
        control
            .send_value(FIRST, LEVEL, after(time, 45), Ratio(0.7))
            .expect("room");
        ask(control, time);
    }),
    scene("a value that CV moves", |control, time| {
        for strip in [PLAYER, SECOND] {
            control
                .send_value(strip, LEVEL, after(time, RIGHT_BEFORE), Ratio(0.7))
                .expect("room");
        }
        ask(control, time);
    }),
    scene("curves", |control, time| {
        for strip in [PLAYER, FIRST, SECOND] {
            let curve = line(after(time, 45), Ratio(0.2));
            control.send_curve(strip, LEVEL, &curve).expect("room");
        }
        ask(control, time);
    }),
    scene("CV", |control, time| {
        let curve = line(after(time, 45), Ratio(0.9));
        control.send_curve(KNOB, LEVEL, &curve).expect("room");
        ask(control, time);
    }),
    scene("a gain of CV", |control, time| {
        for edge in [TO_INPUT, TO_LEVEL, TO_PLAYER] {
            let curve = line(after(time, 45), Ratio(0.3));
            control.send_gain_curve(edge, &curve).expect("room");
        }
        ask(control, time);
    }),
    scene("a transport", |control, time| {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let [slow, fast] = [60, 90].map(|bpm| Tempo::from_bpm(bpm).expect("not 0"));
        let over = Flicks::from_sample(MOVES, rate);
        let tempo = TempoLine {
            from: slow,
            to: fast,
            over,
        };
        let transport = Transport::new(rate, slow, Meter::new(4, 4).expect("valid"));
        let transport = transport.with_tempo(after(time, 45), tempo);
        control.send_transport(transport).expect("room");
        ask(control, time);
    }),
    scene("another edge", |control, time| {
        let edge = Edge::new((KNOB, CV_OUT), (FIRST, CV)).with_gain(Ratio(2.0));
        let edits = vec![Change::ReplaceEdge { id: TO_INPUT, edge }];
        change(control, after(time, 45), edits);
        ask(control, time);
    }),
    scene("another node", |control, time| {
        let node = NodeSpec::new("strip").with_setting(LATENCY, 333);
        let edits = vec![Change::ReplaceNode { id: LATE, node }];
        change(control, after(time, 45), edits);
        ask(control, time);
    }),
    scene("nothing more", ask),
];

/// The first sample in which two sounds are not the same.
fn first_difference(heard: &[f64], expected: &[f64]) -> Option<usize> {
    let mut pairs = heard.iter().zip(expected);
    pairs.position(|(heard, expected)| heard.to_bits() != expected.to_bits())
}

#[test]
fn whatever_reaches_a_node_that_is_left_out_is_heard_as_if_it_never_had_been() {
    let (heard, conditions) = play(&SCENES, false);
    let (expected, others) = play(&SCENES, true);
    let (heard, expected) = (heard.chunks(SCENE * STEP), expected.chunks(SCENE * STEP));
    for ((heard, expected), scene) in heard.zip(expected).zip(&SCENES).skip(1) {
        assert!(heard.iter().any(|sample| *sample != 0.0), "{}", scene.name);
        assert_eq!(first_difference(heard, expected), None, "{}", scene.name);
    }
    assert_eq!(conditions, others);
}

/// Something that happens once everything rests is heard and told as if everything were awake.
/// Gives the conditions with the control steps in which they came.
fn check_at_rest(
    name: &str,
    steps: usize,
    happens: impl Fn(&mut ControlSide<f64>, Flicks),
) -> Vec<(usize, Condition)> {
    check_graph_at_rest(name, &graph(), ALWAYS, steps, happens)
}

/// The same with another graph, in which so many nodes always take their turns.
fn check_graph_at_rest(
    name: &str,
    graph: &Graph,
    always: usize,
    steps: usize,
    happens: impl Fn(&mut ControlSide<f64>, Flicks),
) -> Vec<(usize, Condition)> {
    let [(heard, told), (expected, others)] = [false, true].map(|all_run| {
        let (mut control, mut audio) = start(graph);
        let mut device = Device::default();
        compute(&mut audio, SCENE, &mut device, all_run);
        assert!(all_run || turns(&audio) == always);
        let _ = control.take_conditions();
        happens(&mut control, audio.time());
        let mut told = Vec::new();
        for step in 0..steps {
            compute(&mut audio, 1, &mut device, all_run);
            let mut conditions = control.take_conditions();
            // The source is silent in every one.
            conditions.retain(|one| !matches!(one, Condition::SourceTooShort { .. }));
            told.extend(conditions.into_iter().map(|one| (step, one)));
        }
        (device.heard, told)
    });
    assert!(expected.iter().any(|sample| *sample != 0.0), "{name}");
    assert_eq!(first_difference(&heard, &expected), None, "{name}");
    assert_eq!(told, others, "{name}");
    told
}

/// Whoever hears CV later is there when it arrives, for however short a time it has moved.
#[test]
fn cv_that_has_moved_arrives_at_nodes_that_rest() {
    check_at_rest("at once", 100, |control, time| {
        let value = Ratio(0.9);
        control
            .send_value(KNOB, LEVEL, after(time, WITHIN), value)
            .expect("room");
        for strip in [FIRST, SECOND] {
            control
                .send_note(strip, after(time, 2000), note())
                .expect("room");
        }
    });
    for steps in 1..=40 {
        check_at_rest(&format!("in {steps} steps"), 200, |control, time| {
            let from = after(time, WITHIN);
            let to = after(from, steps * STEP as u64);
            let point = Point::new(to, Ratio(0.9), Shape::Linear);
            let curve = Curve::new(from, [point]).expect("a possible curve");
            control.send_curve(KNOB, LEVEL, &curve).expect("room");
            control
                .send_note(FIRST, after(time, 5000), note())
                .expect("room");
        });
    }
}

/// What a loop delay stores of CV that moves and then stands still, also where a control step of what it gives
/// begins within one of what it hears.
#[test]
fn cv_comes_out_of_a_loop_delay_once_it_stands_still() {
    let delay = NodeId::new(900);
    for length in [64, 100, 700] {
        let mut graph = graph();
        let node = NodeSpec::new(loop_delay::CV_NAME).with_setting(loop_delay::LENGTH, length);
        graph.nodes.insert(delay, node);
        let into = Edge::new((KNOB, CV_OUT), (delay, loop_delay::CV_IN));
        let out = Edge::new((delay, loop_delay::CV_OUT), (LATE, CV));
        let edges = [into, out].map(|edge| edge.with_gain(Ratio(2.0)));
        graph.edges.extend((901..).map(EdgeId::new).zip(edges));
        // Both halves of it take their turns.
        check_graph_at_rest(
            &length.to_string(),
            &graph,
            ALWAYS + 2,
            200,
            |control, time| {
                let curve = line(after(time, WITHIN), Ratio(0.9));
                control.send_curve(KNOB, LEVEL, &curve).expect("room");
                for samples in ASKS {
                    control
                        .send_note(LATE, after(time, samples), note())
                        .expect("room");
                }
            },
        );
    }
}

/// A transport that slows down to 20 beats per minute within so many samples.
fn slows_down(from: u32, time: Flicks, samples: u64) -> Transport {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let [from, to] = [from, 20].map(|bpm| Tempo::from_bpm(bpm).expect("not 0"));
    let over = Flicks::from_sample(samples, rate);
    let transport = Transport::new(rate, from, Meter::new(4, 4).expect("valid"));
    transport.with_tempo(time, TempoLine { from, to, over })
}

/// At 20 beats per minute, 9 quarter notes last longer than the 9 seconds that a time can have.
#[test]
fn a_time_that_the_tempo_holds_is_told_of_a_node_that_rests() {
    let long = Time::QuarterNotes(9.0);
    // Neither CV nor latency reaches this one, so nothing but the time concerns it.
    let is_told = |control: &mut ControlSide<f64>, time| {
        control
            .send_note(LATE, after(time, WITHIN), note())
            .expect("room");
    };
    // A second after it has another value, this is over.
    let by_value = check_at_rest("a value", 3000, |control, time| {
        control
            .send_transport(slows_down(20, time, 1))
            .expect("room");
        control
            .send_value(LATE, TIME, after(time, 20_000), long)
            .expect("room");
        control
            .send_value(LATE, TIME, after(time, 30_000), Time::QuarterNotes(1.0))
            .expect("room");
        is_told(control, time);
    });
    let by_tempo = check_at_rest("a tempo", 1600, |control, time| {
        control.send_value(LATE, TIME, time, long).expect("room");
        control
            .send_transport(slows_down(120, time, 40_000))
            .expect("room");
        is_told(control, time);
    });
    let expected = [&[Phase::Begins, Phase::Ends][..], &[Phase::Begins]];
    for (told, expected) in [by_value, by_tempo].iter().zip(expected) {
        let phases = told.iter().filter_map(|(_, one)| match one {
            Condition::Held { phase, .. } => Some(*phase),
            _ => None,
        });
        assert!(phases.eq(expected.iter().copied()), "{told:?}");
    }
}

/// A second after the last sample that was no number, the application hears that this is over.
#[test]
fn a_node_that_rests_says_when_all_it_gives_are_numbers_again() {
    let told = check_at_rest("no number", 1600, |control, time| {
        control
            .send_note(MIX, after(time, WITHIN), note_at(NO_NUMBER))
            .expect("room");
        control
            .send_note(FIRST, after(time, 5000), note())
            .expect("room");
    });
    let phases = told.iter().filter_map(|(_, one)| match one {
        Condition::NotANumber { phase, .. } => Some(*phase),
        _ => None,
    });
    let phases: Vec<_> = phases.collect();
    assert_eq!(phases, [Phase::Begins, Phase::Ends]);
}

/// While the application takes no conditions, there is no room for more. A node tells of its own once there
/// is, also if it has rested for long.
#[test]
fn a_node_that_rests_still_tells_what_it_could_not_before() {
    let (mut control, mut audio) = start(&graph());
    let mut device = Device::default();
    let time = after(audio.time(), (SCENE * STEP) as u64 + WITHIN);
    control
        .send_note(FIRST, time, note_at(MISPLACED))
        .expect("room");
    // By then it was told in every step that the source has nothing.
    compute(&mut audio, 2 * SCENE, &mut device, false);
    let is_it = |one: &Condition| matches!(one, Condition::NotesMisplaced { node: FIRST, .. });
    assert!(!control.take_conditions().iter().any(is_it));
    compute(&mut audio, 1, &mut device, false);
    assert!(control.take_conditions().iter().any(is_it));
}

/// What an edit brings, or changes, reaches nodes that rest: notes long after it ask for that, and the gain of
/// CV still moves its reader.
#[test]
fn what_an_edit_changes_reaches_nodes_that_rest() {
    const ADDED: EdgeId = EdgeId::new(900);
    const NEW: NodeId = NodeId::new(901);
    let to_late = || Edge::new((KNOB, CV_OUT), (LATE, CV)).with_gain(Ratio(2.0));
    let to_level = Target::parameter(LATE, LEVEL, CvAction::Moves);
    let to_level = Edge::new((KNOB, CV_OUT), to_level).with_gain(Ratio(2.0));
    let doubled = Edge::new((KNOB, CV_OUT), (FIRST, CV)).with_gain(Ratio(2.0));
    let add = |id, edge| Change::AddEdge {
        id,
        edge,
        group: None,
    };
    let late = || NodeSpec::new("strip").with_setting(LATENCY, 5000);
    let new = vec![
        Change::AddNode {
            id: NEW,
            node: late(),
            group: None,
        },
        add(ADDED, Edge::new((KNOB, CV_OUT), (NEW, CV))),
        add(EdgeId::new(902), Edge::new((NEW, OUT), (MIX, INS.at(9)))),
    ];
    // Each with the gain that moves long after it.
    let cases = [
        ("CV is added", vec![add(ADDED, to_late())], Some(ADDED)),
        (
            "CV to a level is added",
            vec![add(ADDED, to_level)],
            Some(ADDED),
        ),
        ("CV goes", vec![Change::RemoveEdge { id: TO_INPUT }], None),
        (
            "CV has another gain",
            vec![Change::ReplaceEdge {
                id: TO_INPUT,
                edge: doubled,
            }],
            Some(TO_INPUT),
        ),
        (
            "much more latency",
            vec![Change::ReplaceNode {
                id: LATE,
                node: late(),
            }],
            Some(TO_INPUT),
        ),
        ("a new node", new, Some(ADDED)),
    ];
    for (name, changes, gain) in cases {
        check_at_rest(name, 2000, |control, time| {
            change(control, after(time, WITHIN), changes.clone());
            if let Some(gain) = gain {
                let curve = line(after(time, 9000), Ratio(0.3));
                control.send_gain_curve(gain, &curve).expect("room");
            }
            // The last one is there in one case only.
            let count = if name == "a new node" { 5 } else { 4 };
            let strips = &[PLAYER, LATE, FIRST, SECOND, NEW][..count];
            // The first ones while it fades, but not right after it has applied.
            for samples in [250, 270, 600, 9700, 20_000, 30_000] {
                for strip in strips {
                    control
                        .send_note(*strip, after(time, samples), note())
                        .expect("room");
                }
            }
        });
    }
}

/// What is on its way to a node still arrives if an edit that has nothing to do with it applies meanwhile,
/// also in the very step in which who gave it has stopped.
#[test]
fn what_is_on_its_way_arrives_after_an_edit() {
    const NOTE: u64 = 8000;
    let add = |id| Change::AddNode {
        id: NodeId::new(id),
        node: NodeSpec::new("knob"),
        group: None,
    };
    for strip in [PLAYER, FIRST, SECOND] {
        for later in 0..=8 {
            check_at_rest(
                &format!("{strip}, {later} steps later"),
                400,
                |control, time| {
                    // The first edit reaches everybody, as it takes away how the graph has begun.
                    change(control, after(time, WITHIN), vec![add(900)]);
                    control
                        .send_note(strip, after(time, NOTE), note())
                        .expect("room");
                    let meanwhile = after(time, NOTE + later * STEP as u64);
                    change(control, meanwhile, vec![add(901)]);
                },
            );
        }
    }
}

/// A new node runs a control step before its edit applies. What it gives then is not heard, also not once the
/// node has rested and takes a turn again.
#[test]
fn what_a_new_node_gives_before_its_edit_applies_is_never_heard() {
    let id = NodeId::new(900);
    let step = STEP as u64;
    let changes = [
        Change::AddNode {
            id,
            node: NodeSpec::new("click"),
            group: None,
        },
        // Everything else waits for the late node, so what this one gives is kept.
        Change::AddEdge {
            id: EdgeId::new(901),
            edge: Edge::new((id, OUT), (MIX, INS.at(9))),
            group: None,
        },
    ];
    for later in 1..=20 {
        check_at_rest(&format!("{later} steps later"), 200, |control, time| {
            change(control, after(time, WITHIN), changes.to_vec());
            // It wakes all.
            let transport = slows_down(20, after(time, later * step + WITHIN), 1);
            control.send_transport(transport).expect("room");
            control
                .send_note(PLAYER, after(time, 5000), note())
                .expect("room");
        });
    }
}

/// Nodes that are left out keep silence until nobody needs what was kept before an edit.
#[test]
fn the_memory_from_before_an_edit_goes_back_while_everything_rests() {
    let (mut control, mut audio) = start(&graph());
    let mut device = Device::default();
    for latency in [333, 666] {
        audio.compute(SCENE * STEP, &mut device);
        assert_eq!(turns(&audio), ALWAYS);
        let node = NodeSpec::new("strip").with_setting(LATENCY, latency);
        change(
            &mut control,
            audio.time(),
            vec![Change::ReplaceNode { id: LATE, node }],
        );
        let has_more = |audio: &AudioSide<f64>| {
            let Schedule { plan, memory, .. } = &audio.schedule;
            let mut pasts = plan.nodes().map(|turn| &memory.pasts[turn.node]);
            pasts.any(|past| past.audio.iter().any(Past::has_more))
        };
        audio.compute(2 * STEP, &mut device);
        assert!(has_more(&audio));
        audio.compute(SCENE * STEP, &mut device);
        assert_eq!(turns(&audio), ALWAYS);
        assert!(!has_more(&audio));
    }
}

/// What rests takes no turn, however much there is of it.
#[test]
fn a_thousand_strips_that_rest_are_left_out() {
    let mut graph = graph();
    for place in 0..1000 {
        let ids = [100, 101].map(|id| NodeId::new(id + 2 * u64::from(place)));
        let edges = [
            Edge::new((ids[0], OUT), (ids[1], INS.at(0))),
            Edge::new((ids[1], OUT), (MIX, INS.at(place + 3))),
            Edge::new((KNOB, CV_OUT), (ids[1], CV)),
        ];
        for id in ids {
            graph.nodes.insert(id, NodeSpec::new("strip"));
        }
        for (edge, name) in edges.into_iter().zip(10_000 + 3 * u64::from(place)..) {
            graph.edges.insert(EdgeId::new(name), edge);
        }
    }
    let (mut control, mut audio) = start(&graph);
    let mut device = Device::default();
    let mut taken = vec![turns(&audio)];
    for step in 0..200 {
        if step == 100 {
            let first = NodeId::new(100);
            control
                .send_note(first, audio.time(), note())
                .expect("room");
        }
        audio.compute(STEP, &mut device);
        taken.push(turns(&audio));
    }
    assert!(taken[0] > 2000, "{taken:?}");
    // Before the note, which wakes its strip only as it applies, and at the end.
    assert_eq!([taken[100], taken[200]], [ALWAYS; 2]);
    // Its strip, the one that hears that, the mix, and both halves of the echo.
    let most = taken[101..].iter().max();
    assert_eq!(most, Some(&(ALWAYS + 5)), "{taken:?}");
}

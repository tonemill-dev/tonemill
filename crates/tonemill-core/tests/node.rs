//! What a node finds by its keys, and how it follows lines.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tonemill_core::audio::AudioIo;
use tonemill_core::control::{Core, When};
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::{
    Activity, AudioInput, AudioInputs, AudioOutput, Channels, Controls, CvInput, CvInputs,
    CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, NoteInput, Place, Placed,
    Session, Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Description, Descriptions, Key, Name, Value, Values};
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Decibels, Hertz, QuarterNotes, Rate, Ratio, Seconds, Time, Unit};
use tonemill_core::{
    Audio, AudioMut, Flicks, Layout, Meter, NoteAction, Sample, SampleRate, Tempo, Transport,
};

const INS: Key<AudioInputs> = Key::new("ins");
const NOTES: Key<NoteInput> = Key::new("notes");
const CV: Key<CvInput<Decibels>> = Key::new("cv");
const CVS: Key<CvInputs<Ratio>> = Key::new("cvs");
const CV_OUT: Key<CvOutput<Decibels>> = Key::new("cv out");
const LINES: Key<AudioOutput> = Key::new("lines");
const BARE: Key<AudioOutput> = Key::new("bare");
const LEVEL: Key<Decibels> = Key::new("level");
const DELAY: Key<Time> = Key::new("delay");
const SPEED: Key<Rate> = Key::new("speed");
const ATTACK: Key<Seconds> = Key::new("attack");
/// Its unit is found out while the program runs.
const TUNING: Key<f64> = Key::new("tuning");
const SWITCH: Key<bool> = Key::new("switch");

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

/// A node type that has something of everything.
struct Follower;

impl NodeType for Follower {
    type Settings = ();

    fn name(&self) -> &'static str {
        "follower"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let tuning = Description::number_in(
            Unit::Semitones,
            Name(TUNING.name()),
            "What it does.",
            0.0..=32.0,
            0.0,
        )?;
        Ok(NodeDescription::new()
            .with_audio_inputs(
                INS,
                "The sound that it hears.",
                Channels::Fixed(Layout::mono()),
            )
            .with_note_input(NOTES, "The notes that it hears.")
            .with_cv_input(CV, "The value that it hears.")
            .with_cv_inputs(CVS, "The value that it hears.")
            .with_cv_output_from(CV_OUT, "The value that it gives.", SILENCE)
            .with_audio_output(
                LINES,
                "The sound that it gives.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_audio_output(
                BARE,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            )
            .with_parameters(Descriptions::parameters([
                Description::number(LEVEL, "What it does.", SILENCE..=Decibels(0.0), SILENCE)?,
                tuning,
                Description::time(
                    DELAY,
                    "What it does.",
                    Seconds(0.0)..=Seconds(1.0),
                    QuarterNotes(0.0)..=QuarterNotes(1.0),
                    Seconds(1.0).into(),
                )?,
                Description::rate(
                    SPEED,
                    "What it does.",
                    Hertz(0.0)..=Hertz(1.0),
                    QuarterNotes(1.0)..=QuarterNotes(2.0),
                    Hertz(1.0).into(),
                )?,
                Description::number(
                    ATTACK,
                    "What it does.",
                    Seconds(0.0)..=Seconds(1.0),
                    Seconds(0.0),
                )?,
                Description::switch(SWITCH, "What it does.", false),
            ])?))
    }
}

/// `true` if a node of this type can have a place for the key.
fn finds<T: Placed>(start: &Start<'_>, key: Key<T>) -> bool {
    match start.place(key) {
        Ok(_) => true,
        Err(error) => {
            assert_eq!(error, NodeError::Undeclared(key.name().into()));
            false
        }
    }
}

impl<S: Sample> MakeNode<S> for Follower {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        // Under the right name and in the right unit, or in any.
        assert!(finds(start, CV) && finds(start, CV_OUT));
        assert!(finds(start, Key::<CvInput<f64>>::new("cv")));
        assert!(!finds(start, Key::<CvInput<Ratio>>::new("cv")));
        assert!(!finds(start, Key::<CvOutput<Ratio>>::new("cv out")));
        assert!(!finds(start, Key::<CvInput<Decibels>>::new("cv out")));
        assert!(!finds(start, Key::<CvInputs<Decibels>>::new("cvs")));
        // An input that repeats has one place, whatever its numbers.
        assert!(finds(start, CVS) && !finds(start, CVS.at(1)));
        assert!(finds(start, INS) && !finds(start, INS.at(1)));
        let layout = |key| start.layout(key).map(ToString::to_string);
        assert_eq!(layout(LINES).as_deref(), Ok("stereo"));
        assert_eq!(layout(BARE).as_deref(), Ok("mono"));
        assert_eq!(start.layout(INS), Ok(&Layout::mono()));
        let undeclared = NodeError::Undeclared("ins".into());
        assert_eq!(layout(Key::new("ins")), Err(undeclared.clone()));
        let single = Key::<AudioInput>::new("ins");
        assert_eq!(start.layout(single), Err(undeclared));
        // A name can also be found out while the program runs.
        assert!(start.place_named::<AudioInputs>(INS.name()).is_ok());
        let missing = start.place_named::<AudioInput>(INS.name()).map(drop);
        assert_eq!(missing, Err(NodeError::Undeclared(INS.name().into())));
        // Every number is an `f64`, and nothing else is one.
        assert!(finds(start, TUNING) && !finds(start, TUNING.at(1)));
        assert!(finds(start, Key::<f64>::new("level")));
        assert!(!finds(start, Key::<f64>::new("switch")));
        assert!(!finds(start, Key::<Ratio>::new("level")));
        // A time takes seconds, and is not one.
        assert!(finds(start, DELAY) && finds(start, SPEED) && finds(start, ATTACK));
        assert!(!finds(start, Key::<Seconds>::new("delay")));
        assert!(!finds(start, Key::<Hertz>::new("speed")));
        assert!(!finds(start, Key::<Rate>::new("delay")));
        assert!(!finds(start, Key::<Time>::new("attack")));
        assert!(!finds(start, Key::<f64>::new("delay")));
        Ok(Running {
            cv: start.place(CV)?,
            cv_out: start.place(CV_OUT)?,
            lines: start.place(LINES)?,
            bare: start.place(BARE)?,
            level: start.place(LEVEL)?,
            tuning: start.place(TUNING)?,
            values: vec![S::ZERO; start.session().step().samples()],
        })
    }
}

struct Running<S> {
    cv: Place<CvInput<Decibels>>,
    cv_out: Place<CvOutput<Decibels>>,
    lines: Place<AudioOutput>,
    bare: Place<AudioOutput>,
    level: Place<Decibels>,
    tuning: Place<f64>,
    values: Vec<S>,
}

/// The first sample at which a sink has faded in.
const START: u64 = 480;

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // It stays where it began until a sink is heard whole, and one step longer.
        if stretch.sample() >= START + 32 {
            stretch.set_cv(self.cv_out, Decibels(0.0));
        }
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let frames = piece.frames();
            let values = &mut self.values;
            let untouched = S::from_f64(9.0);
            values.fill(untouched);

            piece.write_line(piece.parameter(self.level), values);
            let mut lines = piece.output(self.lines);
            let [left, _] = lines.channel_array_mut().expect("stereo");
            left.copy_from_slice(&values[..frames]);

            piece.write_line(piece.cv(self.cv), values);
            let mut lines = piece.output(self.lines);
            let [_, right] = lines.channel_array_mut().expect("stereo");
            right.copy_from_slice(&values[..frames]);

            piece.write_line(piece.number(self.tuning), values);
            let mut bare = piece.output(self.bare);
            let [bare] = bare.channel_array_mut().expect("mono");
            bare.copy_from_slice(&values[..frames]);
            assert!(values[frames..].iter().all(|value| *value == untouched));
        }
    }
}

/// The sound of each sink, one channel after the other.
struct Speakers(BTreeMap<NodeId, Vec<Vec<f32>>>);

impl AudioIo<f32> for Speakers {
    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, f32>) {
        let channels = self.0.entry(sink).or_default();
        channels.resize(sound.channels().len(), Vec::new());
        for (all, part) in channels.iter_mut().zip(sound.channels()) {
            all.extend(part);
        }
    }
}

#[test]
fn a_node_follows_lines_wherever_notes_cut_its_stretch() {
    let [first, second, lines, bare] = [1, 2, 3, 4].map(NodeId::new);
    let mut graph = Graph::default();
    graph.nodes.insert(first, NodeSpec::new("follower"));
    graph.nodes.insert(second, NodeSpec::new("follower"));
    let mono = NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, Layout::mono());
    graph.nodes.insert(lines, NodeSpec::new(sink::NAME));
    graph.nodes.insert(bare, mono);
    let edges = [
        Edge::new((first, CV_OUT), (second, CV)),
        Edge::new((second, LINES), (lines, sink::IN)),
        Edge::new((second, BARE), (bare, sink::IN)),
    ];
    graph.edges = (10..).map(EdgeId::new).zip(edges).collect();

    let rate = SampleRate::new(48_000).expect("a valid rate");
    let at = |sample| Flicks::from_sample(sample, rate);
    let mut types = Registry::new();
    types.insert(Follower).expect("an unused name");
    let core = Core::new(Session::new(rate), types);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    for sample in [40, 41, 50].map(|sample| START + sample) {
        let sent = control.send_note(second, at(sample), NoteAction::AllEnd);
        sent.expect("there is room");
    }
    let sent = control.send_value(second, LEVEL, at(START + 32), Decibels(0.0));
    sent.expect("in the range");
    let tuning = Value::Number {
        number: 32.0,
        unit: Unit::Semitones,
    };
    let sent = control.send_value_by_name(second, TUNING.name(), 0, at(START + 32), &tuning);
    sent.expect("in the range");
    let mut speakers = Speakers(BTreeMap::new());
    audio.compute(usize::try_from(START).expect("small"), &mut speakers);
    speakers.0.clear();
    audio.compute(96, &mut speakers);

    // In the second control step, each goes in a straight line to its end: levels as ratios, and
    // the bare number as it is.
    let way = (0..96_u8).map(|sample| f32::from(sample.saturating_sub(31).min(32)));
    let way: Vec<_> = way.collect();
    let ratios: Vec<_> = way.iter().map(|value| value / 32.0).collect();
    assert_eq!(speakers.0[&lines], [ratios.clone(), ratios]);
    assert_eq!(speakers.0[&bare], [way]);
}

/// Gives the number of control steps that have ended.
struct Steps {
    /// How many have begun.
    begun: Arc<AtomicU64>,
    /// What it says at the end of each.
    activity: Activity,
}

impl NodeType for Steps {
    type Settings = ();

    fn name(&self) -> &'static str {
        "steps"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_inputs(
                INS,
                "The sound that it hears.",
                Channels::Fixed(Layout::mono()),
            )
            .with_note_input(NOTES, "The notes that it hears.")
            .with_audio_output(
                BARE,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Steps {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(StepsNode {
            output: start.place(BARE)?,
            begun: Arc::clone(&self.begun),
            activity: self.activity,
            begins_at: None,
            frames: 0,
            step: start.session().step().samples(),
            ended: 0,
        })
    }
}

struct StepsNode {
    output: Place<AudioOutput>,
    begun: Arc<AtomicU64>,
    activity: Activity,
    /// The first sample of the step that has begun.
    begins_at: Option<u64>,
    /// Those since the last step ended.
    frames: usize,
    step: usize,
    ended: u16,
}

impl<S: Sample> Node<S> for StepsNode {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        assert_eq!(self.begins_at.replace(controls.sample()), None);
        self.begun.fetch_add(1, Ordering::Relaxed);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        assert_eq!(self.begins_at, Some(stretch.sample()));
        self.frames += stretch.frames();
        for channel in stretch.output(self.output).channels_mut() {
            channel.fill(S::from_f64(self.ended.into()));
        }
    }

    fn end_step(&mut self) -> Activity {
        assert_eq!(self.frames, self.step);
        self.begins_at = None;
        self.frames = 0;
        self.ended += 1;
        self.activity
    }
}

/// A core with such a node between a source and a sink, and how many steps it began.
fn counting(activity: Activity) -> (Core<f32>, Graph, Arc<AtomicU64>) {
    let [steps, bare, sound] = [1, 2, 3].map(NodeId::new);
    let mut graph = Graph::default();
    graph.nodes.insert(steps, NodeSpec::new("steps"));
    let mono = NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, Layout::mono());
    graph.nodes.insert(bare, mono);
    let mono = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, Layout::mono());
    graph.nodes.insert(sound, mono);
    let edges = [
        Edge::new((steps, BARE), (bare, sink::IN)),
        Edge::new((sound, source::OUT), (steps, INS.at(0))),
    ];
    graph.edges = (10..).map(EdgeId::new).zip(edges).collect();
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let (mut types, begun) = (Registry::new(), Arc::default());
    let counting = Steps {
        begun: Arc::clone(&begun),
        activity,
    };
    types.insert(counting).expect("an unused name");
    (Core::new(Session::new(rate), types), graph, begun)
}

#[test]
fn each_control_step_begins_and_ends_once_around_all_of_it() {
    let (core, graph, begun) = counting(Activity::Sounding);
    let (_control, mut audio) = core.start(&graph).expect("a right graph");
    let (bare, mut speakers) = (NodeId::new(2), Speakers(BTreeMap::new()));
    // Whatever the application asks for.
    for frames in [500, 1, 40, 899] {
        audio.compute(frames, &mut speakers);
    }
    // The steps from the one on in which the sink is heard whole.
    let steps = speakers.0[&bare][0].chunks(32).zip(0_u16..).skip(31);
    for (heard, step) in steps {
        assert_eq!(heard, [f32::from(step); 32]);
    }
    assert_eq!(begun.load(Ordering::Relaxed), 1440 / 32);
}

/// A device that has sound for the source, or none.
struct Player(bool);

impl AudioIo<f32> for Player {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        if self.0 { sound.frames() } else { 0 }
    }

    fn write(&mut self, _: NodeId, _: usize, _: Audio<'_, f32>) {}
}

#[test]
fn a_node_that_rests_is_only_called_when_something_reaches_it() {
    let (core, graph, begun) = counting(Activity::Resting);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let steps = NodeId::new(1);
    let mut called = Vec::new();
    for step in 0..12 {
        match step {
            6 => {
                let sent = control.send_note(steps, When::Now, NoteAction::AllEnd);
                sent.expect("room");
            }
            9 => {
                let rate = SampleRate::new(48_000).expect("a valid rate");
                let tempo = Tempo::from_bpm(100).expect("not 0");
                let transport = Transport::new(rate, tempo, Meter::new(3, 4).expect("valid"));
                control.send_transport(transport).expect("room");
            }
            _ => {}
        }
        // The source gives it a control step later.
        audio.compute(32, &mut Player(step == 2));
        let times = begun.swap(0, Ordering::Relaxed);
        called.extend((0..times).map(|_| step));
    }
    // At first, nobody knows whether it rests. It hears everything a control step later, as it does
    // the source: the start of the music as well, and what was sent before the steps 6 and 9.
    assert_eq!(called, [0, 1, 3, 7, 10]);
}

#[test]
fn a_program_can_see_which_inputs_a_node_only_listens_to() {
    let description = NodeDescription::new()
        .with_audio_inputs(
            INS,
            "The sound that it hears.",
            Channels::Fixed(Layout::mono()),
        )
        .with_listening_input(
            Key::<AudioInput>::new("sidechain"),
            "The sound to which it only listens.",
            Channels::Fixed(Layout::mono()),
        )
        .with_listening_inputs(
            Key::<AudioInputs>::new("others"),
            "The sound to which it only listens.",
            Channels::Fixed(Layout::stereo()),
        )
        .with_note_input(NOTES, "The notes that it hears.");
    let ends = description.inputs();
    let ends = ends.map(|end| (&*end.name, end.repeats, end.listens));
    let expected = [
        ("ins", true, false),
        ("sidechain", false, true),
        ("others", true, true),
        ("notes", false, false),
    ];
    assert_eq!(ends.collect::<Vec<_>>(), expected);
}

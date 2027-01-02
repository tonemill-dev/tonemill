//! Runs one node in a graph, between sources and sinks.
//!
//! The node runs within another one, which can cut control steps, and leave the node out while it
//! rests, as the core may do.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use allocation_counter::AllocationInfo;
use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core};
use tonemill_core::data::{Data, DataId, DataStore};
use tonemill_core::edit::{Edit, Refusals};
use tonemill_core::graph::{CvAction, Edge, EdgeId, End, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::{
    Activity, AudioInput, AudioInputs, AudioOutput, Channels, Controls, CvInput, CvOutput,
    EndLayouts, MakeNode, Node, NodeDescription, NodeError, NodeType, NoteInput, NoteOutput, Place,
    Session, Signal, Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Descriptions, Key, Kind, ParameterType, Value, ValueType, Values};
#[cfg(feature = "presets")]
use tonemill_core::preset::Preset;
use tonemill_core::registry::Registry;
use tonemill_core::unit::Unit;
use tonemill_core::{
    Audio, AudioMut, Flicks, Layout, Meter, NoteAction, NoteEvent, NoteOrigin, Sample, SampleRate,
    TempoLine, Transport, math,
};
use tonemill_nodes::control::{ConvertCv, Follower, SlowOscillator, slow_oscillator};

/// The node that is tested.
pub(crate) const NODE: NodeId = NodeId::new(1);
const CHANCE: NodeId = NodeId::new(2);
const SLOW: NodeId = NodeId::new(3);
const FIRST_SOURCE: u64 = 100;
/// Where the first sound comes from that the node hears.
pub(crate) const SOURCE: NodeId = NodeId::new(FIRST_SOURCE);
const FIRST_SINK: u64 = 200;
const FIRST_READER: u64 = 300;

const CUTS: Key<NoteInput> = Key::new("cuts");
const CUTS_OUT: Key<NoteOutput> = Key::new("cuts");
const READ: Key<CvInput<f64>> = Key::new("cv");
const READ_OUT: Key<AudioOutput> = Key::new("out");

/// What stands for minus infinity where CV is read as sound.
const SILENCE: f64 = -9_999.0;

/// How a node is called.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// In whole control steps, with silence as zeros that nobody announces. So the node computes all
    /// of it, whatever it believes to have forgotten.
    Awake,
    /// Once for each control step.
    #[default]
    Whole,
    /// For parts of control steps, as in a loop: while it rests, from the part on in which sound
    /// begins, or a note.
    CutAndSkipped,
}

/// A graph around one node.
pub(crate) struct Rig<S> {
    session: Session,
    /// That of each sound for which nothing else is said.
    layout: Layout,
    /// Those of single inputs, by name.
    others: Vec<(&'static str, Layout)>,
    spec: NodeSpec,
    way: Way,
    seed: u64,
    /// How long it runs if it is given no sound to hear, in control steps.
    steps: usize,
    is_moved: bool,
    /// The parameters that nothing moves, by name.
    still: Vec<&'static str>,
    /// The CV that inputs for it hear all the time, by name and number.
    given: Vec<(&'static str, u32, f64)>,
    /// Nodes for CV beside the node, and the edges from and to them.
    beside: (Vec<(NodeId, NodeSpec)>, Vec<Edge>),
    /// What is played, each event with its sample.
    melody: Vec<(usize, NoteAction)>,
    /// What settings can name.
    data: Vec<(DataId, Data)>,
    /// The tempo from the first sound on. Without it, it is 120 all the time.
    tempo: Option<TempoLine>,
    insert: Insert<S>,
    describe: fn(&Values, &Session) -> Result<NodeDescription, NodeError>,
}

/// Adds the type of the node that is tested to others.
type Insert<S> = Arc<dyn Fn(&mut Registry<S>, Way, Arc<AtomicU64>)>;

/// What came out of a graph.
pub(crate) struct Heard<S> {
    /// The channels of the sound, of all outputs for it. Each sample has the place of the one that went into the node at
    /// the same time.
    pub(crate) sound: Vec<Vec<S>>,
    /// The CV outputs in the order of their description, each with its value at the end of every
    /// control step.
    pub(crate) cv: Vec<Vec<f64>>,
    /// The sample from which on the node rested for good.
    pub(crate) awake: usize,
}

fn describe<T: NodeType + Default>(
    settings: &Values,
    session: &Session,
) -> Result<NodeDescription, NodeError> {
    let node_type = T::default();
    let settings = node_type.settings()?.complete(settings);
    let settings = node_type.read(&settings.expect("settings that fit"))?;
    node_type.describe(&settings, session)
}

impl<S: Sample> Rig<S> {
    /// A node with everything at its default, in *render*.
    pub(crate) fn new<T: MakeNode<S> + Default>(hz: u32, layout: Layout) -> Self {
        let rate = SampleRate::new(hz).expect("a valid rate");
        Self::in_session::<T>(Session::new(rate), layout)
    }

    pub(crate) fn in_session<T: MakeNode<S> + Default>(session: Session, layout: Layout) -> Self {
        Self {
            session,
            layout,
            others: Vec::new(),
            spec: NodeSpec::new(T::default().name()),
            way: Way::Whole,
            seed: 0,
            steps: 0,
            is_moved: false,
            still: Vec::new(),
            given: Vec::new(),
            beside: Default::default(),
            melody: Vec::new(),
            data: Vec::new(),
            tempo: None,
            insert: Self::inserts(T::default),
            describe: describe::<T>,
        }
    }

    fn inserts<T: MakeNode<S>>(make: impl Fn() -> T + 'static) -> Insert<S> {
        Arc::new(move |types, way, awake| {
            let inner = make();
            types
                .insert(Within { inner, way, awake })
                .expect("a new name");
        })
    }

    /// Takes the node from a type that others have as well, who share what its nodes share.
    pub(crate) fn sharing<T: MakeNode<S> + Clone>(self, node_type: &T) -> Self {
        let node_type = node_type.clone();
        Self {
            insert: Self::inserts(move || node_type.clone()),
            ..self
        }
    }

    pub(crate) fn set<T: ValueType>(self, key: Key<T>, value: T) -> Self {
        let spec = self.spec.with_setting(key, value);
        Self { spec, ..self }
    }

    pub(crate) fn with<T: ParameterType>(self, key: Key<T>, value: impl Into<T>) -> Self {
        let spec = self.spec.with_value(key, value.into());
        Self { spec, ..self }
    }

    /// Lets one input hear sound in another layout.
    pub(crate) fn hears(mut self, input: Key<AudioInput>, layout: Layout) -> Self {
        self.others.push((input.name(), layout));
        self
    }

    pub(crate) fn way(self, way: Way) -> Self {
        Self { way, ..self }
    }

    /// Lets all chance in the node follow from this seed instead of 0.
    pub(crate) fn seed(self, seed: u64) -> Self {
        Self { seed, ..self }
    }

    /// Everything as a preset says.
    #[cfg(feature = "presets")]
    pub(crate) fn preset(mut self, preset: &Preset) -> Self {
        self.spec = NodeSpec::from_preset(self.spec.type_name, preset);
        self.data.clone_from(&preset.data);
        self
    }

    /// Lets settings name data.
    pub(crate) fn data(mut self, id: DataId, data: Data) -> Self {
        self.data.push((id, data));
        self
    }

    /// Lets a node run for so many control steps if it is not given any sound to hear.
    pub(crate) fn steps(self, steps: usize) -> Self {
        Self { steps, ..self }
    }

    /// Gives one of the inputs for CV this value.
    pub(crate) fn give<T>(mut self, input: Key<T>, value: f64) -> Self {
        self.given.push((input.name(), input.place(), value));
        self
    }

    /// Lets a slow oscillator move a parameter around its value, by as much as `depth` says.
    pub(crate) fn swing<T: ParameterType>(
        self,
        slow: NodeSpec,
        key: Key<T>,
        depth: impl Into<Value>,
    ) -> Self {
        let to = Target::parameter(NODE, key, CvAction::Moves);
        let edge = Edge::new((SLOW, slow_oscillator::OUT), to).with_gain(depth);
        self.beside([(SLOW, slow)], [edge])
    }

    /// Puts nodes for CV beside the node, with the edges from and to them.
    pub(crate) fn beside(
        mut self,
        nodes: impl IntoIterator<Item = (NodeId, NodeSpec)>,
        edges: impl IntoIterator<Item = Edge>,
    ) -> Self {
        self.beside.0.extend(nodes);
        self.beside.1.extend(edges);
        self
    }

    /// Lets random CV move every number and every input for CV, and random values everything else.
    pub(crate) fn moved(self) -> Self {
        Self {
            is_moved: true,
            ..self
        }
    }

    /// Leaves out one parameter of these.
    pub(crate) fn still<T: ParameterType>(mut self, key: Key<T>) -> Self {
        self.still.push(key.name());
        self
    }

    /// Plays these events at their samples, in this order.
    pub(crate) fn play(self, melody: impl IntoIterator<Item = (usize, NoteAction)>) -> Self {
        let melody = melody.into_iter().collect();
        Self { melody, ..self }
    }

    /// Lets the tempo move from the first sound on.
    pub(crate) fn tempo(self, line: TempoLine) -> Self {
        Self {
            tempo: Some(line),
            ..self
        }
    }

    pub(crate) fn hz(&self) -> u32 {
        self.session.rate().hz()
    }

    pub(crate) fn step(&self) -> usize {
        self.session.step().samples()
    }

    pub(crate) fn description(&self) -> NodeDescription {
        (self.describe)(&self.spec.settings, &self.session).expect("a node that can be")
    }

    pub(crate) fn latency(&self) -> usize {
        self.description().latency()
    }

    /// The control step in which the test begins to send, after steps of silence. In them the sources
    /// fade in for the node, and then the sinks, as they always do at the start. Each takes 10 ms and
    /// one step more: the sources for the step in which they join, and the sinks because a source is a
    /// step late. What comes out while the sinks still wait for a node with latency is from this
    /// silence.
    fn first(&self) -> usize {
        let hz = usize::try_from(self.session.rate().hz()).expect("a small number");
        (2 * hz.div_ceil(100)).div_ceil(self.step()) + 3
    }

    /// The control step from which on the test listens. A source gives everything one step later, and
    /// the core lets the node hear what is sent as late. Without a source nothing is late, and what is
    /// sent is heard one step after this one, as it is behind a source.
    fn lead(&self) -> usize {
        self.first() - usize::from(self.inputs().is_empty())
    }

    /// The channels of each sound that the node hears. An input that repeats does so three times.
    pub(crate) fn inputs(&self) -> Vec<usize> {
        let inputs = self.audio_inputs().into_iter();
        inputs
            .map(|(_, _, layout)| layout.channels().len())
            .collect()
    }

    /// The name, the number and the layout of each of them.
    fn audio_inputs(&self) -> Vec<(String, u32, Layout)> {
        let description = self.description();
        let audio = description
            .inputs()
            .filter(|end| end.signal == Signal::Audio);
        audio
            .flat_map(|end| {
                let mut others = self.others.iter();
                let layout = match &end.channels {
                    Some(Channels::Fixed(layout)) => layout,
                    _ => others
                        .find(|(name, _)| *name == end.name)
                        .map_or(&self.layout, |(_, layout)| layout),
                };
                let numbers = 0..if end.repeats { 3 } else { 1 };
                numbers.map(|number| (end.name.to_string(), number, layout.clone()))
            })
            .collect()
    }

    /// What the settings can name.
    fn store(&self) -> DataStore {
        let mut store = DataStore::new();
        for (id, data) in &self.data {
            store.insert(*id, data.clone()).expect("another id");
        }
        store
    }

    /// Why the core refuses the node.
    pub(crate) fn refusal(&self) -> String {
        let mut types = Registry::new();
        (self.insert)(&mut types, self.way, Arc::default());
        let (graph, _) = self.graph(&self.description(), &mut types);
        let core = Core::new(self.session.clone(), types).with_data(self.store());
        core.start(&graph).expect_err("a refusal").to_string()
    }

    /// Whether the node takes sound in these layouts.
    pub(crate) fn is_possible(&self) -> bool {
        let mut types = Registry::new();
        (self.insert)(&mut types, self.way, Arc::default());
        self.fed(&types).is_ok()
    }

    /// The node with its sources, and the edges between them.
    fn fed(&self, types: &Registry<S>) -> Result<(Graph, Vec<Edge>), Refusals> {
        let mut graph = Graph::default();
        graph.nodes.insert(NODE, self.spec.clone());
        let mut edges = Vec::new();
        for ((name, number, layout), id) in self.audio_inputs().into_iter().zip(FIRST_SOURCE..) {
            let id = NodeId::new(id);
            let source = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, layout);
            graph.nodes.insert(id, source);
            let end = End::new(NODE, name);
            edges.push(Edge::new((id, source::OUT), Target::Input { end, number }));
        }
        graph.edges = (1_000..).map(EdgeId::new).zip(edges.clone()).collect();
        Edit::default().apply(&mut graph, types, &self.session)?;
        Ok((graph, edges))
    }

    /// The node with sources, sinks and what moves it, and how many channels each sink has. Adds the
    /// types of these.
    fn graph(&self, description: &NodeDescription, types: &mut Registry<S>) -> (Graph, Vec<usize>) {
        let (mut graph, mut edges) = self.fed(types).expect("layouts that fit");
        let layouts = graph.nodes[&NODE].layouts.clone();
        let of_node = layouts.expect("the edit adds them").node;
        let mut counts = Vec::new();
        for (end, number) in description.outputs().zip(0..) {
            let mut from = End::new(NODE, end.name.clone());
            let layout = match end.signal {
                Signal::Audio => match &end.channels {
                    Some(Channels::Fixed(layout)) => layout.clone(),
                    _ => of_node.clone(),
                },
                Signal::Cv(unit) => {
                    // The few names live as long as the test.
                    let name: &str = String::leak(end.name.to_string());
                    types.insert(CvReader(name, unit)).expect("a new name");
                    let reader = NodeId::new(FIRST_READER + number);
                    graph.nodes.insert(reader, NodeSpec::new(name));
                    edges.push(Edge::new(from, (reader, READ)));
                    from = (reader, READ_OUT).into();
                    Layout::mono()
                }
                Signal::Notes => panic!("no effect gives notes"),
            };
            let sink = NodeId::new(FIRST_SINK + number);
            counts.push(layout.channels().len());
            let spec = NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, layout);
            graph.nodes.insert(sink, spec);
            edges.push(Edge::new(from, (sink, sink::IN)));
        }

        let (beside, between) = &self.beside;
        if !beside.is_empty() {
            types.insert(SlowOscillator).expect("a new name");
            types.insert(Follower).expect("a new name");
            types.insert(ConvertCv).expect("a new name");
            graph.nodes.extend(beside.iter().cloned());
            edges.extend(between.iter().cloned());
        }

        let mut moved = if self.is_moved {
            moved(description.parameters(), &self.spec.values)
        } else {
            Vec::new()
        };
        moved.retain(|one| !self.still.contains(&one.name.as_str()));
        moved.extend(self.moved_inputs(description));
        if self.way == Way::CutAndSkipped {
            edges.push(Edge::new((CHANCE, CUTS_OUT), (NODE, CUTS)));
        }
        edges.extend(moved.iter().map(|one| {
            let (end, place) = (End::new(NODE, one.name.clone()), one.place);
            let to = if one.is_input {
                Target::Input { end, number: place }
            } else {
                let action = CvAction::Replaces;
                Target::Parameter { end, place, action }
            };
            Edge::new(End::new(CHANCE, one.output), to)
        }));
        // It takes time to compute, also where nobody hears it.
        if !moved.is_empty() || self.way == Way::CutAndSkipped {
            // One step earlier, so that something has moved by the first sound.
            let begin = (self.first() - 1) * self.step();
            types.insert(Chance { moved, begin }).expect("a new name");
            graph.nodes.insert(CHANCE, NodeSpec::new("chance"));
        }
        graph.edges = (1_000..).map(EdgeId::new).zip(edges).collect();
        (graph, counts)
    }

    /// What inputs for CV hear: what the test gives, or what chance does. One that repeats is there
    /// three times then.
    fn moved_inputs(&self, description: &NodeDescription) -> Vec<Moved> {
        let mut moved = Vec::new();
        for end in description.inputs() {
            let Signal::Cv(unit) = end.signal else {
                continue;
            };
            for place in 0..if end.repeats { 3 } else { 1 } {
                let mut given = self.given.iter();
                let given = given.find(|(name, number, _)| *name == end.name && *number == place);
                let (low, high) = match given {
                    Some((_, _, value)) => (*value, *value),
                    None if self.is_moved => (-100.0, 100.0),
                    None => continue,
                };
                moved.push(Moved {
                    // The few names live as long as the test.
                    output: String::leak(format!("to {} {place}", end.name)),
                    is_input: true,
                    name: end.name.to_string(),
                    place,
                    unit,
                    low,
                    high,
                });
            }
        }
        moved
    }

    /// Both sides of the graph, and how many channels each sink has.
    fn start(
        &self,
        description: &NodeDescription,
        awake: &Arc<AtomicU64>,
    ) -> (ControlSide<S>, AudioSide<S>, Vec<usize>) {
        let mut types = Registry::new();
        (self.insert)(&mut types, self.way, Arc::clone(awake));
        let (graph, counts) = self.graph(description, &mut types);
        let core = Core::new(self.session.clone(), types)
            .with_seed(self.seed)
            .with_data(self.store());
        let (control, audio) = core.start(&graph).expect("a graph that is right");
        (control, audio, counts)
    }

    /// Lets the node hear these sounds, one for each audio input.
    pub(crate) fn run(&self, inputs: &[&[Vec<S>]]) -> Heard<S> {
        self.run_with(inputs, |_, _, _| {})
    }

    /// The same, and calls `send` before each control step, with its number and its time.
    pub(crate) fn run_with(
        &self,
        inputs: &[&[Vec<S>]],
        send: impl FnMut(usize, Flicks, &mut ControlSide<S>),
    ) -> Heard<S> {
        self.run_measured(inputs, send, |compute| compute())
    }

    /// The same, and computes each control step within `measure`.
    ///
    /// # Panics
    ///
    /// If the node gave something that is not a number.
    pub(crate) fn run_measured(
        &self,
        inputs: &[&[Vec<S>]],
        mut send: impl FnMut(usize, Flicks, &mut ControlSide<S>),
        mut measure: impl FnMut(&mut dyn FnMut()),
    ) -> Heard<S> {
        let step = self.step();
        let (lead, first) = (self.lead(), self.first());
        let samples = inputs
            .first()
            .map_or(self.steps * step, |sound| sound[0].len())
            .next_multiple_of(step);
        let description = self.description();
        let awake = Arc::new(AtomicU64::new(0));
        let (mut control, mut audio, counts) = self.start(&description, &awake);
        let mut device = Device {
            is_awake: self.way == Way::Awake,
            inputs,
            frames: step,
            place: None,
            outputs: vec![Vec::new(); counts.len()],
        };
        for (sound, channels) in device.outputs.iter_mut().zip(counts) {
            sound.extend((0..channels).map(|_| Vec::with_capacity(samples + (lead + 1) * step)));
        }
        for number in 0..=lead + samples / step {
            device.place = number.checked_sub(lead).map(|number| number * step);
            if let Some(number) = number.checked_sub(first) {
                let time = audio.time();
                if let Some(line) = self.tempo.filter(|_| number == 0) {
                    let meter = Meter::new(4, 4).expect("a valid meter");
                    let transport = Transport::new(self.session.rate(), line.from, meter);
                    let transport = transport.with_tempo(time, line);
                    control.send_transport(transport).expect("room");
                }
                let samples = number * step..(number + 1) * step;
                let melody = self.melody.iter();
                for (sample, action) in melody.filter(|(sample, _)| samples.contains(sample)) {
                    let later =
                        Flicks::from_sample((sample - samples.start) as u64, self.session.rate());
                    let result = control.send_note(NODE, time + later, *action);
                    result.expect("room");
                }
                send(number, time, &mut control);
                if self.is_moved {
                    choose(&description, &self.still, number, time, &mut control);
                }
            }
            measure(&mut || {
                audio.compute(step, &mut device);
                device.place = device.place.map(|place| place + step);
            });
        }
        let mut outputs = device.outputs.into_iter();
        let mut ends = description.outputs();
        let sounds = ends.position(|end| end.signal != Signal::Audio);
        let sounds = outputs.by_ref().take(sounds.unwrap_or(usize::MAX));
        let mut sound: Vec<_> = sounds.flatten().collect();
        for channel in &mut sound {
            channel.drain(..(lead + 1) * step);
        }
        let cv = outputs.map(|channels| {
            let ends = channels[0].iter().skip((lead + 2) * step - 1).step_by(step);
            let values = ends.map(|value| (*value).into());
            let values = values.map(|value: f64| {
                if value == SILENCE {
                    f64::NEG_INFINITY
                } else {
                    value
                }
            });
            values.collect()
        });
        let conditions = control.take_conditions().into_iter();
        let faults = conditions
            .filter(|one| matches!(one, Condition::NotANumber { node, .. } if *node == NODE));
        let name = &self.spec.type_name;
        assert_eq!(faults.count(), 0, "{name} gives what is no number");
        let awake = usize::try_from(awake.load(Ordering::Relaxed)).expect("a small number");
        Heard {
            sound,
            cv: cv.collect(),
            // This is right without a shift. The source is one control step late, which would make it
            // one less. But in the step after, at whose end it rested, the node still gave sound.
            awake: awake.saturating_sub(lead * step),
        }
    }
}

/// Counts the memory that this takes and gives back. The real-time sanitizer, where it is built in, ends
/// the program when anything in it could wait.
pub(crate) fn measure_memory(compute: &mut dyn FnMut()) -> AllocationInfo {
    allocation_counter::measure(|| in_real_time(compute))
}

#[cfg_attr(tonemill_sanitizer, sanitize(realtime = "nonblocking"))]
fn in_real_time(compute: &mut dyn FnMut()) {
    compute();
}

/// The application around the graph.
struct Device<'a, S> {
    /// Whether silence is given as sound.
    is_awake: bool,
    inputs: &'a [&'a [Vec<S>]],
    /// How many samples it asks for.
    frames: usize,
    /// Where the inputs are read, once the test has begun.
    place: Option<usize>,
    outputs: Vec<Vec<Vec<S>>>,
}

impl<S: Sample> AudioIo<S> for Device<'_, S> {
    fn read(&mut self, source: NodeId, _: usize, sound: &mut AudioMut<'_, S>) -> usize {
        let input = usize::try_from(source.get() - FIRST_SOURCE).expect("a small number");
        let mut is_silent = true;
        let Some(input) = self.inputs.get(input) else {
            return 0;
        };
        for (to, from) in sound.channels_mut().zip(*input) {
            let part = self.place.and_then(|place| {
                let end = from.len().min(place + self.frames);
                from.get(place..end)
            });
            let from = part.unwrap_or_default();
            to[..from.len()].copy_from_slice(from);
            to[from.len()..].fill(S::ZERO);
            is_silent &= from.iter().all(|sample| (*sample).into().to_bits() == 0);
        }
        // Without any samples the source is silent.
        if is_silent && !self.is_awake {
            0
        } else {
            self.frames
        }
    }

    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, S>) {
        let output = usize::try_from(sink.get() - FIRST_SINK).expect("a small number");
        for (to, from) in self.outputs[output].iter_mut().zip(sound.channels()) {
            to.extend_from_slice(from);
        }
    }
}

/// A parameter or an input that chance moves.
struct Moved {
    /// The output of [`Chance`] that moves it.
    output: &'static str,
    /// Whether it is an input for CV, and not a parameter.
    is_input: bool,
    name: String,
    place: u32,
    unit: Unit,
    low: f64,
    high: f64,
}

fn moved(parameters: &Descriptions, values: &Values) -> Vec<Moved> {
    let places = parameters
        .iter()
        .flat_map(|one| (0..one.count().unwrap_or(1)).map(move |place| (one, place)));
    let numbers = places.filter_map(|(one, place)| {
        // A time in the unit in which it begins.
        let own = values.by_name(one.name(), place);
        let default = own.or_else(|| one.default_value(place))?;
        let number = one
            .kind()
            .numbers()
            .find(|number| matches!(default, Value::Number { unit, .. } if *unit == number.unit))?;
        Some(Moved {
            // The few names live as long as the test.
            output: String::leak(format!("{} {place}", one.name())),
            is_input: false,
            name: one.name().to_owned(),
            place,
            unit: number.unit,
            low: number.low,
            high: number.high,
        })
    });
    numbers.collect()
}

/// Now and then sends something else than a number that CV can move: another choice, a switch or a
/// whole number. Leaves alone what is `still`.
fn choose<S: Sample>(
    description: &NodeDescription,
    still: &[&str],
    step: usize,
    time: Flicks,
    control: &mut ControlSide<S>,
) {
    for (index, one) in description.parameters().iter().enumerate() {
        for place in 0..one.count().unwrap_or(1) {
            let chance = chance(
                step,
                1_000 * (index + 1) + usize::try_from(place).expect("few"),
            );
            if chance > 0.05 || still.contains(&one.name()) {
                continue;
            }
            let value = match one.kind() {
                Kind::Choice { names, .. } => {
                    let index = pick(chance * 20.0, names.len());
                    Value::Choice(names[index].clone())
                }
                Kind::Switch => Value::Switch(chance > 0.025),
                Kind::Whole { low, high, .. } => {
                    let count = usize::try_from(high - low + 1).expect("a few numbers");
                    let above = i64::try_from(pick(chance * 20.0, count)).expect("a small number");
                    Value::Whole(low + above)
                }
                _ => continue,
            };
            let sent = control.send_value_by_name(NODE, one.name(), place, time, &value);
            sent.expect("a value that fits");
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small numbers above zero"
)]
fn pick(chance: f64, count: usize) -> usize {
    ((chance * count as f64) as usize).min(count - 1)
}

/// A number from 0 to 1 that follows from two others.
#[expect(clippy::cast_precision_loss, reason = "a rough number")]
pub(crate) fn chance(first: usize, second: usize) -> f64 {
    let mut hash = (first as u64) << 32 | second as u64;
    for _ in 0..2 {
        hash = (hash ^ (hash >> 31)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        hash ^= hash >> 29;
    }
    (hash >> 32) as f64 / f64::from(u32::MAX)
}

/// CV that moves at every control step for a while, and then jumps and stays. Beside it are events
/// that cut control steps.
struct Chance {
    moved: Vec<Moved>,
    /// The sample at which it begins to move them.
    begin: usize,
}

impl NodeType for Chance {
    type Settings = ();

    fn name(&self) -> &'static str {
        "chance"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let description =
            NodeDescription::new().with_note_output(CUTS_OUT, "The events that it gives.");
        Ok(self.moved.iter().fold(description, |description, one| {
            description.with_cv_output_in(
                one.unit,
                Key::new(one.output),
                "The value that it gives.",
            )
        }))
    }
}

impl<S: Sample> MakeNode<S> for Chance {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let outputs = self.moved.iter().map(|one| {
            let place = start.place(Key::<CvOutput<f64>>::new(one.output))?;
            Ok((place, one.low, one.high))
        });
        Ok(ChanceNode {
            outputs: outputs.collect::<Result<_, NodeError>>()?,
            cuts: start.place(CUTS_OUT)?,
            begin: self.begin,
        })
    }
}

struct ChanceNode {
    outputs: Vec<(Place<CvOutput<f64>>, f64, f64)>,
    cuts: Place<NoteOutput>,
    begin: usize,
}

impl<S: Sample> Node<S> for ChanceNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let samples = stretch.session().step().samples();
        let sample = usize::try_from(stretch.sample()).expect("a small number");
        let step = sample.saturating_sub(self.begin) / samples;
        for (index, (output, low, high)) in self.outputs.iter().enumerate() {
            let phase = step / 24 + index;
            let value = match phase % 3 {
                // On to another value with each step.
                0 => {
                    let from = chance(phase, index);
                    let to = chance(phase + 1, index);
                    let share = f64::from(u32::try_from(step % 24).expect("few")) / 24.0;
                    from + (to - from) * share
                }
                // Another one now and then.
                1 => chance(step / 5, index),
                // One end, or the other.
                _ => f64::from(u8::from(chance(step / 7, index) > 0.5)),
            };
            stretch.set_cv(*output, within(value, *low, *high));
        }
        for cut in 0..3 {
            let place = pick(chance(step, 77 + cut), samples);
            let event = NoteEvent::new((sample + place) as u64, NoteAction::AllEnd);
            stretch.send_note(self.cuts, event);
        }
    }
}

/// A value of a range by a number from 0 to 1.
fn within(share: f64, low: f64, high: f64) -> f64 {
    if low >= high {
        low
    } else if low == f64::NEG_INFINITY {
        if share == 0.0 {
            low
        } else {
            high - 80.0 * (1.0 - share)
        }
    } else if low > 0.0 {
        math::min(low * math::powf(high / low, share), high)
    } else {
        low + (high - low) * share
    }
}

/// Gives the numbers of CV as sound.
struct CvReader(&'static str, Unit);

impl NodeType for CvReader {
    type Settings = ();

    fn name(&self) -> &'static str {
        self.0
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_cv_input_in(self.1, READ, "The value that it hears.")
            .with_audio_output(
                READ_OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for CvReader {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(CvReaderNode(start.place(READ)?, start.place(READ_OUT)?))
    }
}

struct CvReaderNode(Place<CvInput<f64>>, Place<AudioOutput>);

impl<S: Sample> Node<S> for CvReaderNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let value = stretch.cv(self.0).now;
        let value = if value == f64::NEG_INFINITY {
            SILENCE
        } else {
            value
        };
        for channel in stretch.output(self.1).channels_mut() {
            channel.fill(S::from_f64(value));
        }
    }
}

/// The type of a node, called in some [`Way`].
struct Within<T> {
    inner: T,
    way: Way,
    /// The end of the last control step after which it did not rest.
    awake: Arc<AtomicU64>,
}

impl<T: NodeType> NodeType for Within<T> {
    type Settings = T::Settings;

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        self.inner.settings()
    }

    fn read(&self, settings: &Values) -> Result<T::Settings, NodeError> {
        self.inner.read(settings)
    }

    fn check_layouts(
        &self,
        settings: &T::Settings,
        layouts: EndLayouts<'_>,
    ) -> Result<(), NodeError> {
        self.inner.check_layouts(settings, layouts)
    }

    fn describe(
        &self,
        settings: &T::Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        let description = self.inner.describe(settings, session)?;
        Ok(match self.way {
            Way::CutAndSkipped => description.with_note_input(CUTS, "The notes that it hears."),
            Way::Whole | Way::Awake => description,
        })
    }
}

impl<S: Sample, T: MakeNode<S>> MakeNode<S> for Within<T> {
    fn make(&self, settings: &T::Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let description = self.describe(settings, start.session())?;
        let (mut inputs, mut repeated) = (Vec::new(), Vec::new());
        for end in description.inputs() {
            match end.signal {
                Signal::Audio if end.repeats => repeated.push(start.place_named(&end.name)?),
                Signal::Audio => inputs.push(start.place_named(&end.name)?),
                _ => {}
            }
        }
        let cuts = match self.way {
            Way::CutAndSkipped => Some(start.place(CUTS)?.origin()),
            Way::Whole | Way::Awake => None,
        };
        Ok(WithinNode {
            inputs,
            repeated,
            cuts,
            inner: self.inner.make(settings, start)?,
            way: self.way,
            rests: false,
            has_begun: false,
            end: 0,
            awake: Arc::clone(&self.awake),
        })
    }
}

struct WithinNode<N> {
    inner: N,
    inputs: Vec<Place<AudioInput>>,
    repeated: Vec<Place<AudioInputs>>,
    /// Where the notes come from that only cut control steps.
    cuts: Option<NoteOrigin>,
    way: Way,
    rests: bool,
    /// Whether it was called in this control step.
    has_begun: bool,
    /// The end of the latest stretch that it computed.
    end: u64,
    awake: Arc<AtomicU64>,
}

impl<N> WithinNode<N> {
    /// Whether anything but zeros comes in, or a note.
    fn hears<S: Sample>(&self, stretch: &Stretch<'_, S>) -> bool {
        let single = self.inputs.iter().map(|input| stretch.input(*input));
        let repeated = self.repeated.iter();
        let repeated = repeated.flat_map(|inputs| stretch.sounding(*inputs));
        let mut sounds = single.chain(repeated.map(|(_, sound)| sound));
        sounds.any(|sound| sound.channels().flatten().any(|sample| *sample != S::ZERO))
            || (stretch.notes().iter()).any(|event| Some(event.origin) != self.cuts)
    }

    fn call<S: Sample>(&mut self, stretch: &mut Stretch<'_, S>, step: &Controls<'_, S>)
    where
        N: Node<S>,
    {
        if !std::mem::replace(&mut self.has_begun, true) {
            self.inner.begin_step(step);
        }
        self.inner.compute(stretch);
        self.end = stretch.sample() + stretch.frames() as u64;
    }
}

impl<S: Sample, N: Node<S>> Node<S> for WithinNode<N> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let step = stretch.controls();
        if self.way != Way::CutAndSkipped {
            return self.call(stretch, &step);
        }
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if self.has_begun || !self.rests || self.hears(&piece) {
                self.call(&mut piece, &step);
            }
        }
    }

    fn go_on_from(&mut self, old: &Self) {
        self.inner.go_on_from(&old.inner);
        // The core does not leave it out after that.
        self.rests = false;
    }

    fn end_step(&mut self) -> Activity {
        if !std::mem::take(&mut self.has_begun) {
            return Activity::Resting;
        }
        let activity = self.inner.end_step();
        self.rests = activity == Activity::Resting;
        if !self.rests {
            self.awake.store(self.end, Ordering::Relaxed);
        }
        activity
    }
}

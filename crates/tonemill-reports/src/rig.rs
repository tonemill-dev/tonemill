//! Runs one node between sources and a sink, as an application would.
//!
//! Only this file knows how a graph is built and played, so a change of the core's interface ends
//! here. The files of the reports name parameters and their values, and nothing else of the core.

use tonemill_core::audio::AudioIo;
use tonemill_core::condition::Condition;
use tonemill_core::control::{ControlSide, Core};
use tonemill_core::edit::Edit;
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::{AudioInput, AudioOutput, MakeNode, NodeDescription, Session};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::ValueType;
use tonemill_core::registry::Registry;
use tonemill_core::{Audio, AudioMut, Flicks, SampleRate, math};

use crate::hidden::Hidden;

pub(crate) use tonemill_core::parameter::{Choice, Key, ParameterType};
pub(crate) use tonemill_core::profile::Profile;
pub(crate) use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds};
pub(crate) use tonemill_core::{Amount, Layout, NoteAction, NoteId, Pitch, Sample};

const NODE: NodeId = NodeId::new(1);
const SINK: NodeId = NodeId::new(2);
const FIRST_SOURCE: u64 = 10;

/// The channels of a sound.
pub(crate) type Sound<S> = Vec<Vec<S>>;

/// A graph around one node.
pub(crate) struct Rig<S> {
    session: Session,
    /// That of the node and of all that it hears.
    layout: Layout,
    spec: NodeSpec,
    /// The type of the node, with its latency hidden.
    types: fn() -> Registry<S>,
    /// The same as it describes itself.
    described: fn() -> Registry<S>,
    /// The inputs of the node, each fed by a source of its own.
    inputs: Vec<Key<AudioInput>>,
    output: Key<AudioOutput>,
}

/// Changes parameters while sound plays.
pub(crate) struct Hand<'a, S> {
    control: &'a mut ControlSide<S>,
    time: Flicks,
}

impl<S: Sample> Hand<'_, S> {
    pub(crate) fn turn<T: ParameterType>(&mut self, key: Key<T>, value: T) {
        let sent = self.control.send_value(NODE, key, self.time, value);
        sent.expect("a value that the node takes, and room in the queue");
    }

    /// Plays something so many samples into the control step.
    pub(crate) fn play(&mut self, later: usize, action: NoteAction, rate: SampleRate) {
        let later = Flicks::from_sample(later as u64, rate);
        let sent = self.control.send_note(NODE, self.time + later, action);
        sent.expect("a node that hears notes, and room in the queue");
    }
}

fn only<S: Sample>(node: impl MakeNode<S>) -> Registry<S> {
    let mut types = Registry::new();
    types.insert(node).expect("the only type");
    types
}

impl<S: Sample> Rig<S> {
    /// A node with all parameters at their defaults, in *render*.
    pub(crate) fn new<T: MakeNode<S> + Default>(
        hz: u32,
        layout: Layout,
        inputs: &[Key<AudioInput>],
        output: Key<AudioOutput>,
    ) -> Self {
        let rate = SampleRate::new(hz).expect("a valid rate");
        Self {
            session: Session::new(rate),
            layout,
            spec: NodeSpec::new(T::default().name()),
            types: || only(Hidden(T::default())),
            described: || only(T::default()),
            inputs: inputs.to_vec(),
            output,
        }
    }

    pub(crate) fn profile(self, profile: Profile) -> Self {
        let session = self.session.with_profile(profile);
        Self { session, ..self }
    }

    pub(crate) fn set<T: ValueType>(self, key: Key<T>, value: T) -> Self {
        let spec = self.spec.with_setting(key, value);
        Self { spec, ..self }
    }

    pub(crate) fn with<T: ParameterType>(self, key: Key<T>, value: T) -> Self {
        let spec = self.spec.with_value(key, value);
        Self { spec, ..self }
    }

    pub(crate) const fn rate(&self) -> u32 {
        self.session.rate().hz()
    }

    pub(crate) fn channels(&self) -> usize {
        self.layout.channels().len()
    }

    /// The samples of a control step.
    pub(crate) fn step(&self) -> usize {
        self.session.step().samples()
    }

    /// The latency that the node reports, in samples.
    pub(crate) fn latency(&self) -> usize {
        self.describe().latency()
    }

    /// The names of all parameters.
    #[cfg(test)]
    pub(crate) fn parameters(&self) -> Vec<String> {
        let description = self.describe();
        let parameters = description.parameters().iter();
        parameters.map(|one| one.name().to_owned()).collect()
    }

    fn describe(&self) -> NodeDescription {
        let description =
            (self.described)().describe(&self.spec.type_name, &self.spec.settings, &self.session);
        description.expect("a node that can be")
    }

    /// What comes out for a sound at the first input, with silence at the others. It has the length
    /// of what went in, and no latency: sound that comes late is moved back by as much as the node
    /// says.
    pub(crate) fn play(&self, sound: &[Vec<S>]) -> Sound<S> {
        self.play_moving(&[sound], |_, _| {})
    }

    /// The same for a sound at each input, and calls `send` at the beginning of each control step
    /// with its number.
    pub(crate) fn play_moving(
        &self,
        inputs: &[&[Vec<S>]],
        send: impl FnMut(usize, &mut Hand<'_, S>),
    ) -> Sound<S> {
        let samples = inputs[0][0].len();
        self.lined_up(inputs, samples, send)
    }

    /// What comes out of an instrument that plays these events at their samples, and no more than so
    /// many samples of it.
    pub(crate) fn perform(&self, events: &[(usize, NoteAction)], samples: usize) -> Sound<S> {
        let (step, rate) = (self.step(), self.session.rate());
        self.lined_up(&[], samples, |number, hand| {
            for (sample, action) in events {
                if sample / step == number {
                    hand.play(sample % step, *action, rate);
                }
            }
        })
    }

    fn lined_up(
        &self,
        inputs: &[&[Vec<S>]],
        samples: usize,
        send: impl FnMut(usize, &mut Hand<'_, S>),
    ) -> Sound<S> {
        let latency = self.latency();
        let mut heard = self.run(inputs, latency + samples, send, |_| false);
        for channel in &mut heard {
            channel.drain(..latency);
            channel.truncate(samples);
        }
        heard
    }

    /// The answer of the first channel to one sample at full scale, until it has fallen to -160 dB
    /// and stayed there for `quiet_for` samples. A node that repeats a sound later needs more than
    /// the time until then. Like all that comes out, it has no latency.
    ///
    /// The sample is played at -60 dB, so that a node that bends or holds back loud sound does not.
    pub(crate) fn impulse_response(&self, quiet_for: usize) -> Vec<f64> {
        let mut answer = self.answer(quiet_for);
        answer.drain(..self.latency());
        answer
    }

    /// The latency as it is found: the place of the loudest sample in the answer to a single one.
    /// This holds for a node that lets the sound itself through before anything louder.
    pub(crate) fn latency_found(&self) -> usize {
        let answer = self.answer(self.latency() + 512).into_iter().enumerate();
        let loudest = answer.max_by(|(_, one), (_, other)| one.abs().total_cmp(&other.abs()));
        loudest.expect("it was heard").0
    }

    fn answer(&self, quiet_for: usize) -> Vec<f64> {
        const QUIET: f64 = 1e-8;
        const LONGEST: usize = 1 << 22;
        /// About -60 dB, and exact in both sample types.
        const LEVEL: f64 = 1.0 / 1_024.0;
        let latency = self.latency();
        let impulse = vec![vec![S::from_f64(LEVEL)]; self.channels()];
        let (mut seen, mut highest, mut loud) = (0, 0.0, 0);
        let is_done = |heard: &[S]| {
            for sample in &heard[seen..] {
                let level = (*sample).into().abs();
                seen += 1;
                highest = math::max(highest, level);
                if level > QUIET * highest {
                    loud = seen;
                }
            }
            // A slow oscillation is quiet for a moment at each turn.
            seen > latency + loud + loud / 2 + quiet_for
        };
        let samples = latency + LONGEST;
        let mut heard = self.run(&[&impulse], samples, |_, _| {}, is_done);
        let heard = heard.swap_remove(0).into_iter();
        let heard: Vec<_> = heard.map(|sample| sample.into() / LEVEL).collect();
        assert!(
            heard.iter().any(|sample| *sample != 0.0),
            "nothing came out within {quiet_for} samples"
        );
        heard
    }

    /// Plays up to so many samples, unless `is_done` says after a control step that what came out of
    /// the first channel is enough.
    fn run(
        &self,
        inputs: &[&[Vec<S>]],
        samples: usize,
        mut send: impl FnMut(usize, &mut Hand<'_, S>),
        mut is_done: impl FnMut(&[S]) -> bool,
    ) -> Sound<S> {
        let step = self.step();
        let types = (self.types)();
        let graph = self.graph(&types);
        let core = Core::new(self.session.clone(), types);
        let (mut control, mut audio) = core.start(&graph).expect("a graph that is right");
        let channels = self.channels();
        let mut device = Device {
            inputs,
            step,
            place: None,
            heard: vec![Vec::new(); channels],
        };
        // First the sources fade in within 10 ms, and then the sink, as always at the start.
        let hz = usize::try_from(self.session.rate().hz()).expect("a small number");
        let lead = (2 * hz.div_ceil(100)).div_ceil(step) + 2;
        for _ in 0..lead {
            audio.compute(step, &mut device);
        }
        // A source gives everything one control step later.
        device.place = Some(0);
        audio.compute(step, &mut device);
        device.heard.iter_mut().for_each(Vec::clear);
        for number in 0..samples.div_ceil(step) {
            device.place = Some((number + 1) * step);
            let time = audio.time();
            send(
                number,
                &mut Hand {
                    control: &mut control,
                    time,
                },
            );
            audio.compute(step, &mut device);
            if is_done(&device.heard[0]) {
                break;
            }
        }
        // Silence comes as no samples at all, which the core tells.
        let mut faults = control.take_conditions();
        faults.retain(|one| !matches!(one, Condition::SourceTooShort { .. }));
        assert!(faults.is_empty(), "{faults:?}");
        device.heard
    }

    fn graph(&self, types: &Registry<S>) -> Graph {
        let mut graph = Graph::default();
        graph.nodes.insert(NODE, self.spec.clone());
        let sink = NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, self.layout.clone());
        graph.nodes.insert(SINK, sink);
        let mut edges = vec![Edge::new((NODE, self.output), (SINK, sink::IN))];
        for (id, input) in (FIRST_SOURCE..).zip(&self.inputs) {
            let id = NodeId::new(id);
            let source = NodeSpec::new(source::NAME);
            let source = source.with_setting(source::LAYOUT, self.layout.clone());
            graph.nodes.insert(id, source);
            edges.push(Edge::new((id, source::OUT), (NODE, *input)));
        }
        graph.edges = (100..).map(EdgeId::new).zip(edges).collect();
        // An empty edit finds the layout of the node.
        let edited = Edit::default().apply(&mut graph, types, &self.session);
        edited.expect("layouts that fit");
        graph
    }
}

/// The application around the graph.
struct Device<'a, S> {
    inputs: &'a [&'a [Vec<S>]],
    step: usize,
    /// Where the inputs are read, once the test has begun.
    place: Option<usize>,
    heard: Sound<S>,
}

impl<S: Sample> AudioIo<S> for Device<'_, S> {
    fn read(&mut self, source: NodeId, _: usize, sound: &mut AudioMut<'_, S>) -> usize {
        let input = usize::try_from(source.get() - FIRST_SOURCE).expect("a small number");
        let (Some(place), Some(input)) = (self.place, self.inputs.get(input)) else {
            return 0;
        };
        let mut given = 0;
        for (to, from) in sound.channels_mut().zip(*input) {
            let from = &from[place.min(from.len())..(place + self.step).min(from.len())];
            to[..from.len()].copy_from_slice(from);
            to[from.len()..].fill(S::ZERO);
            given = from.len();
        }
        given
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, S>) {
        for (to, from) in self.heard.iter_mut().zip(sound.channels()) {
            to.extend_from_slice(from);
        }
    }
}

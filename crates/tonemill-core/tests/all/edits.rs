//! Edits of a core while it plays: what is heard of them, what is refused, what comes back, and what
//! is taken back.

use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::TAU;
use std::sync::Arc;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};

use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::condition::{Condition, Recipient};
use tonemill_core::control::{
    ControlSide, Core, EditError, EditErrorReason, PrepareError, PreparedEdit, Preparer, Selection,
    SendError, When,
};
use tonemill_core::curve::{Curve, Point, Shape};
use tonemill_core::edit::{Change, Edit, EditNumber, Refusal};
use tonemill_core::graph::{
    CvAction, Edge, EdgeId, End, Graph, Group, GroupId, Id, NodeId, NodeSpec, Target,
};
use tonemill_core::node::{
    AudioInput, AudioOutput, Channels, CvInputs, MakeNode, Node, NodeDescription, NodeError,
    NodeType, NoteOutput, Place, Session, Start, Stretch,
};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Description, Descriptions, Key, Value, Values};
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Hertz, Plain, Ratio, Semitones, Time};
use tonemill_core::{
    Amount, Audio, AudioMut, Flicks, Layout, Meter, NoteAction, NoteId, Pitch, Sample, SampleRate,
    Tempo, Transport, math,
};

use crate::errors::chain;
use crate::simple::{
    CARRIES, CV, CV_OUT, Carried, DEPTH, HEIGHT, IN, INS, LAYOUT, LEVEL, NOTES, NOTES_OUT, OUT,
    PITCH, PLAIN_CV, QUIET, SECONDS, SIDECHAIN, TIME, registry,
};

const SOURCE: NodeId = NodeId::new(1);
const SINK: NodeId = NodeId::new(2);
/// How many samples a fade lasts.
const FADE: usize = 480;
/// By how many samples a sink gives everything later where there is a source, whose sound takes one
/// control step to come into the core.
const LATENCY: usize = 32;

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

fn at(sample: usize) -> Flicks {
    Flicks::from_sample(sample as u64, rate())
}

/// The simplest nodes and the ones of this file.
fn types() -> Registry<f32> {
    let mut types = registry();
    types.insert(Bounded).expect("an unused name");
    types.insert(Damp).expect("an unused name");
    types.insert(Duck).expect("an unused name");
    types.insert(Echo).expect("an unused name");
    types.insert(Gauge).expect("an unused name");
    types.insert(Hum).expect("an unused name");
    types.insert(Kicks).expect("an unused name");
    types.insert(Steady).expect("an unused name");
    types
}

fn core() -> Core<f32> {
    Core::new(Session::new(rate()), types())
}

/// Applies changes that make sense to a graph.
fn apply(changes: impl Into<Vec<Change>>, graph: &mut Graph) {
    let applied = Edit::new(changes).apply(graph, &types(), &Session::new(rate()));
    applied.expect("they make sense");
}

/// A filter that lets only low sound through.
struct Damp;

impl NodeType for Damp {
    type Settings = ();

    fn name(&self) -> &'static str {
        "damp"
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
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Damp {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(DampNode {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            last: S::ZERO,
        })
    }
}

struct DampNode<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    last: S,
}

impl<S: Sample> Node<S> for DampNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for (output, input) in output.channels_mut().zip(input.channels()) {
            for (output, input) in output.iter_mut().zip(input) {
                self.last += (*input - self.last) * S::from_f64(0.06);
                *output = self.last;
            }
        }
    }
}

/// An effect that turns its input down where there is sound in the sidechain.
struct Duck;

impl NodeType for Duck {
    type Settings = ();

    fn name(&self) -> &'static str {
        "duck"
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
            .with_listening_input(
                SIDECHAIN,
                "The sound to which it only listens.",
                Channels::Fixed(Layout::mono()),
            )
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Duck {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(DuckNode {
            input: start.place(IN)?,
            sidechain: start.place(SIDECHAIN)?,
            output: start.place(OUT)?,
        })
    }
}

struct DuckNode {
    input: Place<AudioInput>,
    sidechain: Place<AudioInput>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for DuckNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let inputs = [self.input, self.sidechain].map(|place| stretch.input(place));
        let [sound, sidechain] = inputs.map(|input| input.channels().next().expect("mono"));
        let mut output = stretch.output(self.output);
        let [output] = output.channel_array_mut().expect("mono");
        for ((output, sound), sidechain) in output.iter_mut().zip(sound).zip(sidechain) {
            *output = *sound * (S::ONE - sidechain.abs());
        }
    }
}

/// An effect that adds what it heard 2,400 samples before, and before that, and so on.
struct Echo;

const DELAY: usize = 2400;

impl NodeType for Echo {
    type Settings = ();

    fn name(&self) -> &'static str {
        "echo"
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
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Echo {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(EchoNode {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            line: VecDeque::from(vec![S::ZERO; DELAY]),
        })
    }
}

struct EchoNode<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    line: VecDeque<S>,
}

impl<S: Sample> Node<S> for EchoNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for (output, input) in output.channels_mut().zip(input.channels()) {
            for (output, input) in output.iter_mut().zip(input) {
                let before = self.line.pop_front().unwrap_or(S::ZERO);
                *output = *input + before * S::from_f64(0.5);
                self.line.push_back(*output);
            }
        }
    }
}

const CUTOFF: Key<Hertz> = Key::new("cutoff");
const PLAIN_CVS: Key<CvInputs<Plain>> = Key::new("cvs");

/// Gives the value of its parameter as sound, so that a test can see it. Each edge for CV adds its
/// value and 1000.
struct Gauge;

impl NodeType for Gauge {
    type Settings = ();

    fn name(&self) -> &'static str {
        "gauge"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Hertz(0.0)..=Hertz(20_000.0);
        let cutoff = Description::number(CUTOFF, "What it does.", range, Hertz(100.0))?;
        Ok(NodeDescription::new()
            .with_cv_inputs(PLAIN_CVS, "The value that it hears.")
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            )
            .with_parameters(Descriptions::parameters([cutoff])?))
    }
}

impl<S: Sample> MakeNode<S> for Gauge {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(GaugeNode {
            cutoff: start.place(CUTOFF)?,
            cvs: start.place(PLAIN_CVS)?,
            output: start.place(OUT)?,
        })
    }
}

struct GaugeNode {
    cutoff: Place<Hertz>,
    cvs: Place<CvInputs<Plain>>,
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for GaugeNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut sum = [S::ZERO; 32];
        stretch.write_line(stretch.parameter(self.cutoff), &mut sum);
        for (_, cv) in stretch.cvs(self.cvs) {
            let mut line = [S::ZERO; 32];
            stretch.write_line(cv, &mut line);
            for (sum, cv) in sum.iter_mut().zip(line) {
                *sum += S::from_f64(1000.0) + cv;
            }
        }
        let mut output = stretch.output(self.output);
        let [output] = output.channel_array_mut().expect("mono");
        output.copy_from_slice(&sum);
    }
}

/// Gives nothing, and relies on a parameter whose highest value is a setting.
struct Bounded;

const MOST: Key<Hertz> = Key::new("most");

impl NodeType for Bounded {
    type Settings = f64;

    fn name(&self) -> &'static str {
        "bounded"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Hertz(100.0)..=Hertz(20_000.0);
        let most = Description::number(MOST, "The highest value.", range, Hertz(20_000.0))?;
        Ok(Descriptions::settings([most])?)
    }

    fn read(&self, settings: &Values) -> Result<f64, NodeError> {
        Ok(settings.get(MOST)?.0)
    }

    fn describe(&self, most: &f64, _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Hertz(0.0)..=Hertz(*most);
        let cutoff = Description::number(CUTOFF, "What it does.", range, Hertz(100.0))?;
        Ok(NodeDescription::new()
            .with_audio_output(OUT, "Nothing.", Channels::Fixed(Layout::mono()))
            .with_parameters(Descriptions::parameters([cutoff])?))
    }
}

impl<S: Sample> MakeNode<S> for Bounded {
    fn make(&self, most: &f64, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(BoundedNode {
            cutoff: start.place(CUTOFF)?,
            most: *most,
        })
    }
}

struct BoundedNode {
    cutoff: Place<Hertz>,
    most: f64,
}

impl<S: Sample> Node<S> for BoundedNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let cutoff = stretch.parameter(self.cutoff);
        for value in [cutoff.before, cutoff.now] {
            assert!(value.0 <= self.most, "{value:?} is above {}", self.most);
        }
    }
}

/// Gives its parameter as sound. A setting decides the unit of that.
struct Steady;

const IN_HERTZ: Key<bool> = Key::new("in hertz");
const AMOUNT: &str = "amount";

impl NodeType for Steady {
    type Settings = bool;

    fn name(&self) -> &'static str {
        "steady"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let unit = Description::switch(IN_HERTZ, "Which unit the amount has.", false);
        Ok(Descriptions::settings([unit])?)
    }

    fn read(&self, settings: &Values) -> Result<bool, NodeError> {
        Ok(settings.get(IN_HERTZ)?)
    }

    fn describe(&self, in_hertz: &bool, _: &Session) -> Result<NodeDescription, NodeError> {
        const TEXT: &str = "What it gives.";
        let amount = if *in_hertz {
            let range = Hertz(0.0)..=Hertz(1.0);
            Description::number(Key::new(AMOUNT), TEXT, range, Hertz(0.25))?
        } else {
            let range = Ratio(0.0)..=Ratio(1.0);
            Description::number(Key::new(AMOUNT), TEXT, range, Ratio(0.25))?
        };
        Ok(NodeDescription::new()
            .with_audio_output(OUT, "The amount.", Channels::Fixed(Layout::mono()))
            .with_parameters(Descriptions::parameters([amount])?))
    }
}

impl<S: Sample> MakeNode<S> for Steady {
    fn make(&self, in_hertz: &bool, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(if *in_hertz {
            SteadyNode::Hertz(start.place(Key::new(AMOUNT))?, start.place(OUT)?)
        } else {
            SteadyNode::Ratio(start.place(Key::new(AMOUNT))?, start.place(OUT)?)
        })
    }
}

enum SteadyNode {
    Ratio(Place<Ratio>, Place<AudioOutput>),
    Hertz(Place<Hertz>, Place<AudioOutput>),
}

impl<S: Sample> Node<S> for SteadyNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (amount, output) = match *self {
            Self::Ratio(amount, output) => (stretch.parameter(amount).now.0, output),
            Self::Hertz(amount, output) => (stretch.parameter(amount).now.0, output),
        };
        let mut output = stretch.output(output);
        for channel in output.channels_mut() {
            channel.fill(S::from_f64(amount));
        }
    }
}

/// An instrument with a tone of 1,000 Hz that is always there. Each note adds a click.
struct Hum;

impl NodeType for Hum {
    type Settings = ();

    fn name(&self) -> &'static str {
        "hum"
    }

    fn text(&self) -> &'static str {
        "A tone that is always there, and a click for each note."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "Notes that add a click.")
            .with_audio_output(
                OUT,
                "The tone and the clicks.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Hum {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let output = start.place(OUT)?;
        Ok(HumNode { output })
    }
}

struct HumNode {
    output: Place<AudioOutput>,
}

impl<S: Sample> Node<S> for HumNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let first = stretch.sample();
        for channel in stretch.output(self.output).channels_mut() {
            for (sample, at) in channel.iter_mut().zip(first..) {
                // 48 samples are a whole cycle.
                let place = f64::from(u32::try_from(at % 48).expect("below 48"));
                *sample = S::from_f64(0.5 * math::sin(TAU * (place + 0.5) / 48.0));
            }
        }
    }
}

/// A drum machine that strikes on each beat. It also has a faint tone, whose level is a setting.
struct Kicks;

/// How loud the tone is.
const HISS: Key<Ratio> = Key::new("hiss");

impl NodeType for Kicks {
    type Settings = f64;

    fn name(&self) -> &'static str {
        "kicks"
    }

    fn text(&self) -> &'static str {
        "A low drum on each beat."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Ratio(0.0)..=Ratio(1.0);
        let hiss = Description::number(HISS, "How loud its faint tone is.", range, Ratio(0.0))?;
        Ok(Descriptions::settings([hiss])?)
    }

    fn read(&self, settings: &Values) -> Result<f64, NodeError> {
        Ok(settings.get(HISS)?.0)
    }

    fn describe(&self, _: &f64, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new().with_audio_output(
            OUT,
            "The drum.",
            Channels::Fixed(Layout::mono()),
        ))
    }
}

impl<S: Sample> MakeNode<S> for Kicks {
    fn make(&self, hiss: &f64, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(KicksNode {
            output: start.place(OUT)?,
            hiss: *hiss,
            played: 0,
            struck: None,
        })
    }
}

struct KicksNode {
    output: Place<AudioOutput>,
    hiss: f64,
    /// How many samples of its tone there have been.
    played: u64,
    /// The sample of the last beat.
    struck: Option<u64>,
}

impl<S: Sample> Node<S> for KicksNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let (first, transport) = (piece.sample(), piece.transport());
            let mut output = piece.output(self.output);
            let [output] = output.channel_array_mut().expect("mono");
            for (sample, at) in output.iter_mut().zip(first..) {
                if transport.beats(at..at + 1).next().is_some() {
                    self.struck = Some(at);
                }
                let since = self.struck.map(|struck| at - struck);
                let tone = self.hiss * math::cos(TAU * seconds(self.played) * 440.0);
                self.played += 1;
                *sample = S::from_f64(tone + since.map_or(0.0, |since| kick(seconds(since))));
            }
        }
    }
}

fn seconds(samples: u64) -> f64 {
    f64::from(u32::try_from(samples).expect("a short time")) / 48_000.0
}

/// One stroke, so long after its beginning.
fn kick(seconds: f64) -> f64 {
    0.8 * math::sin(TAU * 60.0 * seconds) * math::exp(-20.0 * seconds)
}

/// Adds a node with the defaults of its type.
fn node(id: u64, type_name: &str) -> Change {
    add(id, NodeSpec::new(type_name))
}

fn add(id: u64, node: NodeSpec) -> Change {
    Change::AddNode {
        id: NodeId::new(id),
        node,
        group: None,
    }
}

fn replace(id: NodeId, node: NodeSpec) -> Change {
    Change::ReplaceNode { id, node }
}

fn edge(id: u64, edge: Edge) -> Change {
    Change::AddEdge {
        id: EdgeId::new(id),
        edge,
        group: None,
    }
}

fn lead(id: u64, edge: Edge) -> Change {
    Change::ReplaceEdge {
        id: EdgeId::new(id),
        edge,
    }
}

/// From the sound of a node to the one input of another.
fn way(from: u64, to: u64) -> Edge {
    Edge::new((NodeId::new(from), OUT), (NodeId::new(to), IN))
}

fn into_mix(from: u64, to: u64, number: u32) -> Edge {
    Edge::new((NodeId::new(from), OUT), (NodeId::new(to), INS.at(number)))
}

fn graph(changes: impl Into<Vec<Change>>) -> Graph {
    let mut graph = Graph::default();
    apply(changes, &mut graph);
    graph
}

fn mono(type_name: &str) -> NodeSpec {
    NodeSpec::new(type_name).with_setting(LAYOUT, Layout::mono())
}

fn prepare(control: &mut ControlSide<f32>, changes: impl Into<Vec<Change>>) -> PreparedEdit<f32> {
    let ready = control.preparer().expect("nothing is withdrawn");
    let prepared = ready.prepare(Edit::new(changes));
    prepared.expect("it makes sense")
}

fn send(
    control: &mut ControlSide<f32>,
    when: impl Into<When>,
    changes: impl Into<Vec<Change>>,
) -> EditNumber {
    let prepared = prepare(control, changes);
    let sent = control.send_edit(prepared, when);
    sent.expect("there is room").number
}

/// A device that brings a tone, and takes what each sink has for it.
struct Device {
    /// That of the tone, in hertz.
    frequency: f64,
    /// The first sample of the call.
    first: usize,
    /// The first channel.
    taken: BTreeMap<NodeId, Vec<f32>>,
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for channel in sound.channels_mut() {
            for (sample, place) in channel.iter_mut().zip(self.first + first..) {
                let time = f64::from(u32::try_from(place).expect("a short time")) / 48_000.0;
                *sample = f32::from_f64(math::sin(TAU * self.frequency * time));
            }
        }
        sound.frames()
    }

    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, f32>) {
        let first = self.first + first;
        let taken = self.taken.entry(sink).or_default();
        taken.resize(taken.len().max(first + sound.frames()), 0.0);
        let channel = sound.channels().next().expect("a sink has sound");
        for (sum, sample) in taken[first..].iter_mut().zip(channel) {
            *sum += sample;
        }
    }
}

impl Device {
    fn new(frequency: f64) -> Self {
        Self {
            frequency,
            first: 0,
            taken: BTreeMap::new(),
        }
    }

    /// Lets the core play up to a sample.
    fn play(&mut self, audio: &mut AudioSide<f32>, end: usize) {
        while self.first < end {
            let frames = (end - self.first).min(96);
            let used = allocation_counter::measure(|| audio.compute(frames, &mut Keep(self)));
            assert_eq!((used.count_total, used.count_current), (0, 0));
            self.first += frames;
        }
    }

    fn of(&self, sink: NodeId) -> &[f32] {
        &self.taken[&sink]
    }
}

/// Hides from the counter of allocations what the device does with the sound.
struct Keep<'a>(&'a mut Device);

impl AudioIo<f32> for Keep<'_> {
    fn read(&mut self, id: NodeId, first: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        self.0.read(id, first, sound)
    }

    fn write(&mut self, id: NodeId, first: usize, sound: Audio<'_, f32>) {
        allocation_counter::opt_out(|| self.0.write(id, first, sound));
    }
}

fn start(id: u64, pitch: f64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(pitch).expect("in range"),
        velocity: Amount::ONE,
    }
}

fn end(id: u64) -> NoteAction {
    NoteAction::End {
        id: NoteId(id),
        velocity: Amount::ONE,
    }
}

/// Where two sounds are not the same.
fn differing(a: &[f32], b: &[f32]) -> Vec<usize> {
    let pairs = a.iter().zip(b).enumerate();
    let differing = pairs.filter(|(_, (a, b))| a.to_bits() != b.to_bits());
    differing.map(|(sample, _)| sample).collect()
}

/// The highest level of what lies above 6 kHz, in decibels. The edges of the sound do not count.
fn above_6_khz(sound: &[f32]) -> f64 {
    /// How many samples the filter needs on each side.
    const REACH: usize = 200;
    let half = f64::from(u32::try_from(REACH).expect("a small number"));
    let weights: Vec<_> = (0..=2 * REACH)
        .map(|place| {
            let x = f64::from(u32::try_from(place).expect("a small number")) - half;
            // All but what a filter for everything below lets through.
            let below = if x == 0.0 {
                0.25
            } else {
                math::sin(TAU * x / 8.0) / (TAU * x / 2.0)
            };
            let turn = |times: f64| math::cos(TAU * times * (x + half) / (2.0 * half));
            let window = 0.42 - 0.5 * turn(1.0) + 0.08 * turn(2.0);
            f64::from(u8::from(x == 0.0)) - below * window
        })
        .collect();
    let heard = sound.windows(weights.len()).map(|window| {
        let parts = window.iter().zip(&weights);
        let sum: f64 = parts
            .map(|(sample, weight)| f64::from(*sample) * weight)
            .sum();
        sum.abs()
    });
    20.0 * math::log10(heard.fold(1e-9, math::max))
}

/// Plays until a sample, with edits at times on the way.
fn play_with(graph: &Graph, end: usize, edits: Vec<(usize, Vec<Change>)>) -> Device {
    let (mut control, mut audio) = core().start(graph).expect("a right graph");
    let mut device = Device::new(1000.0);
    for (time, changes) in edits {
        send(&mut control, at(time), changes);
    }
    device.play(&mut audio, end);
    device
}

/// A tone through a filter and an effect, which a mix adds to the tone itself.
fn studio() -> Graph {
    graph([
        add(1, mono(source::NAME)),
        node(3, "damp"),
        add(4, NodeSpec::new("level").with_value(LEVEL, Ratio(0.5))),
        node(5, "mix"),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 4)),
        edge(12, into_mix(4, 5, 0)),
        edge(13, into_mix(1, 5, 1)),
        edge(14, way(5, 2)),
    ])
}

/// Everything that can happen to effects and sinks, except that effects change places.
fn changes_of_a_studio() -> Vec<Vec<Change>> {
    let stereo = NodeSpec::new(sink::NAME).with_setting(LAYOUT, Layout::stereo());
    vec![
        // An effect more, first beside the others and then between them.
        vec![
            add(6, NodeSpec::new("level").with_value(LEVEL, Ratio(-0.8))),
            edge(15, way(1, 6)),
            edge(16, into_mix(6, 5, 2)),
        ],
        vec![lead(15, way(3, 6)), lead(11, way(6, 4))],
        // Others in their places.
        vec![replace(NodeId::new(3), NodeSpec::new("level"))],
        vec![
            replace(NodeId::new(3), NodeSpec::new("damp")),
            Change::ClearNode { id: NodeId::new(6) },
        ],
        // A second sink, which then stays alone.
        vec![add(7, mono(sink::NAME)), edge(17, way(5, 7))],
        vec![Change::RemoveNode { id: SINK }],
        vec![replace(NodeId::new(7), stereo)],
        // One effect after the other goes.
        vec![
            Change::RemoveNode { id: NodeId::new(6) },
            edge(18, way(3, 4)),
        ],
        vec![
            Change::RemoveNode { id: NodeId::new(4) },
            edge(19, into_mix(3, 5, 0)),
        ],
        vec![Change::RemoveNode { id: NodeId::new(3) }],
    ]
}

/// The filter and the effect behind it change places, and back.
fn swaps() -> Vec<Vec<Change>> {
    let turned = vec![
        lead(10, way(1, 4)),
        lead(11, way(4, 3)),
        lead(12, into_mix(3, 5, 0)),
    ];
    let back = vec![
        lead(10, way(1, 3)),
        lead(11, way(3, 4)),
        lead(12, into_mix(4, 5, 0)),
    ];
    vec![turned.clone(), back.clone(), turned, back]
}

/// Checks that a tone stays free of anything above 6 kHz, by so many decibels.
fn stays_clean(frequency: f64, changes: &[Vec<Change>], most: f64) {
    // In the middle of a control step, as most that follow.
    let begin = 1610;
    // Each edit on its own, and then many whose fades overlap.
    for apart in [1010, 200, 41, 5] {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        let mut device = Device::new(frequency);
        for (place, changes) in (0..).zip(changes) {
            send(&mut control, at(begin + apart * place), changes.clone());
        }
        let end = begin + apart * changes.len() + 1200;
        device.play(&mut audio, end);
        let mut sound = vec![0.0; end];
        for taken in device.taken.values() {
            for (sum, sample) in sound.iter_mut().zip(taken) {
                *sum += sample;
            }
        }
        let steady = &sound[1100..begin];
        assert!(above_6_khz(steady) < -90.0, "{}", above_6_khz(steady));
        assert!(steady.iter().copied().fold(0.0, math::max) > 0.5);
        let heard = above_6_khz(&sound[1100..]);
        assert!(heard < most, "{heard} dB with edits every {apart} samples");
    }
}

#[test]
fn a_steady_tone_has_no_clicks_whatever_changes_around_it() {
    stays_clean(1000.0, &changes_of_a_studio(), -85.0);
}

#[test]
fn a_steady_tone_has_no_clicks_when_effects_change_places() {
    stays_clean(100.0, &swaps(), -85.0);
}

/// Plays a tone through a graph and from sample 9,610 on through another one. Checks that it never
/// gets louder than in the louder one of them, and what there is above 6 kHz, in decibels.
fn goes_over(frequency: f64, before: &[Change], changes: &[Change], most: f64) {
    const TIME: usize = 9610;
    let play = |changes: &[Change], edits: &[Change]| {
        let graph = graph(changes.to_vec());
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        send(&mut control, at(TIME), edits.to_vec());
        let mut device = Device::new(frequency);
        device.play(&mut audio, TIME + 6000);
        let sound = device.of(SINK);
        // From where the echoes are complete enough, and with the first of those of the edit.
        sound[TIME - 600..].to_vec()
    };
    let heard = play(before, changes);
    let after: Vec<_> = before.iter().chain(changes).cloned().collect();
    let peak = |sound: &[f32]| {
        let level = sound.iter().map(|sample| f64::from(sample.abs()));
        level.fold(0.0, math::max)
    };
    let louder = math::max(peak(&play(before, &[])), peak(&play(&after, &[])));
    let peak = peak(&heard);
    assert!(
        peak < louder * 1.01,
        "{peak} after {louder} at {frequency} Hz"
    );
    let bright = above_6_khz(&heard) - 20.0 * math::log10(louder);
    assert!(bright < most, "{bright} dB at {frequency} Hz");
}

/// A tone through two effects.
fn two_effects(first: NodeSpec, second: NodeSpec) -> Vec<Change> {
    vec![
        add(1, mono(source::NAME)),
        add(3, first),
        add(4, second),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 4)),
        edge(12, way(4, 2)),
    ]
}

/// Tones for which what is above 6 kHz can say something, and how much of it a fade alone makes.
const TONES: [(f64, f64); 3] = [(60.0, -85.0), (1000.0, -80.0), (5000.0, -50.0)];

#[test]
fn no_sound_goes_around_one_of_two_effects_that_change_places() {
    let level = |level| NodeSpec::new("level").with_value(LEVEL, Ratio(level));
    let swap = [
        lead(10, way(1, 4)),
        lead(11, way(4, 3)),
        lead(12, way(3, 2)),
    ];
    for (first, second) in [
        (level(1.0), level(0.01)),
        (level(2.0), level(0.125)),
        (NodeSpec::new("damp"), level(-2.0)),
        (NodeSpec::new("damp"), NodeSpec::new("echo")),
    ] {
        for (tone, most) in TONES {
            goes_over(
                tone,
                &two_effects(first.clone(), second.clone()),
                &swap,
                most,
            );
        }
    }
}

#[test]
fn an_echo_that_is_inserted_repeats_no_click() {
    let before = [
        add(1, mono(source::NAME)),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 2)),
    ];
    let insert = [node(3, "echo"), edge(11, way(1, 3)), lead(10, way(3, 2))];
    let after: Vec<_> = before.iter().chain(&insert).cloned().collect();
    let clear = [clear(3)];
    for (tone, most) in TONES {
        goes_over(tone, &before, &insert, most);
        goes_over(tone, &after, &clear, most);
    }
}

#[test]
fn a_source_that_brings_the_same_in_another_layout_is_not_heard() {
    let before = [
        add(1, mono(source::NAME)),
        node(2, sink::NAME),
        edge(10, way(1, 2)),
    ];
    let stereo = NodeSpec::new(source::NAME);
    let edits = vec![(1000, vec![replace(SOURCE, stereo)])];
    let [heard, always] = [edits, vec![]].map(|edits| {
        let device = play_with(&graph(before.clone()), 2000, edits);
        device.of(SINK).to_vec()
    });
    for (place, (heard, always)) in heard.iter().zip(&always).enumerate() {
        assert!(
            (heard - always).abs() < 1e-6,
            "{heard} at {place}, not {always}"
        );
    }
}

#[test]
fn cv_fades_in_the_unit_in_which_it_moves_a_parameter() {
    let wave = NodeSpec::new("wave")
        .with_setting(CARRIES, Carried::Hertz)
        .with_value(DEPTH, Ratio(0.0))
        .with_value(HEIGHT, Ratio(2.0));
    let graph = graph([
        add(3, wave),
        node(4, "gauge"),
        add(2, mono(sink::NAME)),
        edge(10, way(4, 2)),
    ]);
    let cutoff = Target::parameter(NodeId::new(4), CUTOFF, CvAction::Replaces);
    // Between 100 and 1600 Hz it is as many octaves from one end as from the other at the middle of
    // each fade, where a control step ends. No number of octaves leads to 0.
    for (gain, expected) in [(800.0, 400.0), (0.0, 50.0)] {
        let cv = Edge::new((NodeId::new(3), CV_OUT), cutoff.clone()).with_gain(Ratio(gain));
        let comes = vec![edge(11, cv)];
        let goes = vec![Change::RemoveEdge {
            id: EdgeId::new(11),
        }];
        let device = play_with(&graph, 2000, vec![(656, comes), (1296, goes)]);
        for middle in [656, 1296].map(|time| device.of(SINK)[time + FADE / 2 - 1]) {
            assert!((middle - expected).abs() < 0.1, "{middle}");
        }
    }
}

#[test]
fn cv_that_goes_is_there_until_it_has_faded_out() {
    let wave = NodeSpec::new("wave")
        .with_value(DEPTH, Ratio(0.0))
        .with_value(HEIGHT, Ratio(2.0));
    let cv = Edge::new((NodeId::new(3), CV_OUT), (NodeId::new(4), PLAIN_CVS.at(0)));
    let graph = graph([
        add(3, wave),
        node(4, "gauge"),
        add(2, mono(sink::NAME)),
        edge(10, way(4, 2)),
        edge(11, cv),
    ]);
    let id = EdgeId::new(11);
    // The second edit takes along what the first one has left.
    let edits = vec![(640, vec![Change::RemoveEdge { id }]), (800, vec![])];
    let device = play_with(&graph, 2000, edits);
    let sound = device.of(SINK);
    assert_eq!(sound[639], 100.0 + 1002.0);
    assert!((sound[640 + FADE / 2 - 1] - 100.0 - 1001.0).abs() < 1e-3);
    assert_eq!(sound[640 + FADE - 1], 100.0 + 1000.0);
    assert_eq!(sound[640 + FADE], 100.0);
}

/// Gives 1 for each sample, and keeps what comes back.
struct Ones(Vec<f64>);

impl AudioIo<f64> for Ones {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f64>) -> usize {
        for channel in sound.channels_mut() {
            channel.fill(1.0);
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f64>) {
        self.0.extend(sound.channels().flatten());
    }
}

#[test]
fn a_value_stands_still_to_the_last_digit_while_one_cv_of_nothing_replaces_another() {
    let level = 0.9;
    let cv = |from: u64| {
        let level = Target::parameter(NodeId::new(4), LEVEL, CvAction::Moves);
        Edge::new((NodeId::new(from), CV_OUT), level).with_gain(Ratio(0.0))
    };
    let graph = graph([
        add(1, mono(source::NAME)),
        node(3, "wave"),
        node(6, "wave"),
        add(4, NodeSpec::new("level").with_value(LEVEL, Ratio(level))),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 4)),
        edge(11, way(4, 2)),
        edge(12, cv(3)),
    ]);
    // At this rate a fade has 441 samples, so that no share of it is a short number.
    let rate = SampleRate::new(44_100).expect("a valid rate");
    let core = Core::<f64>::new(Session::new(rate), registry());
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut ones = Ones(Vec::new());
    audio.compute(960, &mut ones);
    let edit = control.preparer().expect("nothing is withdrawn");
    let edit = edit.prepare(Edit::new([lead(12, cv(6))]));
    let edit = edit.expect("a right edit");
    control.send_edit(edit, When::Now).expect("there is room");
    audio.compute(640, &mut ones);
    // By then the sound has faded in.
    assert_eq!(ones.0[920..], [level; 680]);
}

#[test]
fn nothing_is_heard_of_what_the_next_edit_at_the_same_time_takes_back() {
    let back = edge(12, into_mix(4, 5, 0));
    let more = edge(15, into_mix(6, 5, 2));
    let pairs = [
        // An effect in between and one beside it, an instrument, and more of what was there.
        (
            vec![
                node(6, "echo"),
                edge(15, way(4, 6)),
                lead(12, into_mix(6, 5, 0)),
            ],
            vec![remove(6), back],
        ),
        (
            vec![node(6, "damp"), edge(16, way(1, 6)), more.clone()],
            vec![remove(6)],
        ),
        (vec![add(6, mono("tone")), more], vec![remove(6)]),
        (
            vec![edge(15, into_mix(1, 5, 2))],
            vec![Change::RemoveEdge {
                id: EdgeId::new(15),
            }],
        ),
    ];
    let expected = play_with(&studio(), 2600, vec![]);
    for (comes, mut goes) in pairs {
        // Something else fades later than what goes.
        goes.extend([node(7, "damp"), edge(17, way(1, 7))]);
        let device = play_with(&studio(), 2600, vec![(1010, comes), (1010, goes)]);
        let sounds = device.of(SINK).iter().zip(expected.of(SINK));
        for (heard, expected) in sounds {
            assert!((heard - expected).abs() < 1e-6, "{heard}, not {expected}");
        }
    }
}

/// What comes in its place has nothing to do with it, and can be exchanged as well before the sink is silent.
#[test]
fn a_sink_fades_out_once_whatever_takes_its_place() {
    let first = (1000, vec![replace(SINK, NodeSpec::new("damp"))]);
    let next = (1200, vec![replace(SINK, NodeSpec::new("damp"))]);
    let once = play_with(&studio(), 2600, vec![first.clone()]);
    let twice = play_with(&studio(), 2600, vec![first, next]);
    assert_eq!(differing(once.of(SINK), twice.of(SINK)), []);
}

#[test]
fn what_takes_a_place_that_was_cleared_at_the_same_time_fades_in() {
    let graph = graph([
        add(1, mono(source::NAME)),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 2)),
    ]);
    // The samples of a source come one control step late, and an effect hears its input fade in.
    let source = vec![add(3, mono(source::NAME)), edge(12, way(3, 2))];
    let effect = vec![node(3, "damp"), edge(11, way(1, 3)), edge(12, way(3, 2))];
    for comes in [source, effect] {
        let goes = vec![Change::RemoveEdge {
            id: EdgeId::new(10),
        }];
        let device = play_with(&graph, 2400, vec![(1000, goes), (1000, comes)]);
        let heard = above_6_khz(&device.of(SINK)[500..]);
        assert!(heard < -85.0, "{heard} dB");
    }
}

#[test]
fn an_effect_that_hears_a_new_instrument_and_old_sound_fades_in() {
    let more = vec![
        add(30, mono("tone")),
        node(31, "mix"),
        edge(32, into_mix(30, 31, 0)),
        edge(33, into_mix(1, 31, 1)),
        edge(34, into_mix(31, 5, 7)),
    ];
    stays_clean(1000.0, &[more], -85.0);
}

#[test]
fn what_stays_does_not_notice() {
    // Beside the studio, something that has nothing to do with it.
    let mut graph = studio();
    let beside = [
        node(20, "damp"),
        add(21, mono(sink::NAME)),
        edge(30, way(1, 20)),
        edge(31, way(20, 21)),
    ];
    apply(beside, &mut graph);
    let expected = play_with(&graph, 4000, vec![]);
    let changes = changes_of_a_studio().into_iter();
    let edits = (0..).map(|place| 1100 + 90 * place).zip(changes);
    let device = play_with(&graph, 4000, edits.collect());
    let other = NodeId::new(21);
    assert_eq!(device.of(other), expected.of(other));
    assert_eq!(device.of(SINK)[..1100], expected.of(SINK)[..1100]);
}

/// CV and sound that were there before an instrument, and a mix that hears them.
fn before_the_instrument() -> Vec<Change> {
    vec![
        add(1, mono(source::NAME)),
        node(3, "wave"),
        node(5, "mix"),
        add(2, mono(sink::NAME)),
        edge(10, into_mix(1, 5, 0)),
        edge(11, way(5, 2)),
    ]
}

/// An instrument whose pitch moves with CV, and whose effect listens to the source.
fn instrument() -> Vec<Change> {
    let pitch = Target::parameter(NodeId::new(4), PITCH, CvAction::Moves);
    let moves = Edge::new((NodeId::new(3), CV_OUT), pitch);
    let sidechain = Edge::new((SOURCE, OUT), (NodeId::new(6), SIDECHAIN));
    vec![
        add(4, mono("tone")),
        node(6, "duck"),
        edge(20, moves.with_gain(Semitones(2.0))),
        edge(21, way(4, 6)),
        edge(22, sidechain),
        edge(23, into_mix(6, 5, 1)),
    ]
}

#[test]
fn an_instrument_that_is_added_with_its_first_note_is_heard_as_if_it_had_always_been_there() {
    let end_of_note = 1300;
    let play = |time: usize, is_there: bool| {
        let mut changes = before_the_instrument();
        if is_there {
            changes.extend(instrument());
        }
        let (mut control, mut audio) = core().start(&graph(changes)).expect("a right graph");
        let mut device = Device::new(1000.0);
        // Not at the beginning of a call, and not of anything that plays.
        device.play(&mut audio, 300);
        if !is_there {
            send(&mut control, at(time), instrument());
        }
        let id = NodeId::new(4);
        control
            .send_note(id, at(time), start(1, 60.0))
            .expect("room");
        let up = control.send_value(id, PITCH, at(time + 40), Hertz(900.0));
        up.expect("room");
        control
            .send_note(id, at(end_of_note), end(1))
            .expect("room");
        device.play(&mut audio, 1600);
        device
    };
    let without = play_with(&graph(before_the_instrument()), 1600, vec![]);
    // At the beginning of a control step, in the middle and at its last sample.
    for time in [704, 705, 717, 735] {
        let (added, always) = (play(time, false), play(time, true));
        assert_eq!(added.of(SINK), always.of(SINK));
        // The note is there, from its first sample.
        let heard = differing(always.of(SINK), without.of(SINK));
        assert_eq!(heard.first(), Some(&(time + LATENCY)));
    }
}

#[test]
fn an_instrument_that_sounds_without_a_note_fades_in() {
    let hum = |effect: &str| {
        vec![
            node(30, "hum"),
            node(31, effect),
            edge(32, way(30, 31)),
            edge(33, into_mix(31, 5, 7)),
        ]
    };
    let alone = vec![node(30, "hum"), edge(33, into_mix(30, 5, 7))];
    for changes in [alone, hum("level"), hum("echo")] {
        // Without a note, with one at the same time, and with one that comes later.
        for note in [None, Some(1610), Some(1620), Some(1700)] {
            let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
            send(&mut control, at(1610), changes.clone());
            if let Some(note) = note {
                let sent = control.send_note(NodeId::new(30), at(note), start(1, 60.0));
                sent.expect("it is there by then");
            }
            let mut device = Device::new(1000.0);
            device.play(&mut audio, 3000);
            let sound = device.of(SINK);
            let before = play_with(&studio(), 3000, vec![]);
            let heard = differing(sound, before.of(SINK));
            assert_eq!(heard.first(), Some(&(1610 + LATENCY)));
            let clicks = above_6_khz(&sound[1100..]);
            assert!(clicks < -85.0, "{clicks} dB with a note at {note:?}");
        }
    }
}

/// Plays drum machines at 120 beats a minute, with an edit around the second beat, which is at sample
/// 24,000.
fn play_kicks(first: NodeSpec, time: usize, changes: Vec<Change>) -> Vec<f32> {
    let graph = graph([add(3, first), add(2, mono(sink::NAME)), edge(10, way(3, 2))]);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let tempo = Tempo::from_bpm(120).expect("not 0");
    let transport = Transport::new(rate(), tempo, Meter::new(4, 4).expect("a valid meter"));
    let started = control.send_transport(transport.started(at(0)));
    started.expect("room");
    send(&mut control, at(time), changes);
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 26_000);
    device.of(SINK)[23_000..].to_vec()
}

#[test]
fn a_drum_machine_that_is_exchanged_around_a_beat_gives_that_beat_once() {
    const BEAT: usize = 24_000;
    let kicks = || NodeSpec::new("kicks");
    let (always, machine) = (play_kicks(kicks(), 100, vec![]), NodeId::new(3));
    let changes = [
        vec![clear(3)],
        vec![replace(machine, kicks())],
        vec![remove(3), add(4, kicks()), edge(11, way(4, 2))],
        vec![
            remove(3),
            add(4, kicks()),
            node(5, "echo"),
            edge(11, way(4, 5)),
            edge(12, way(5, 2)),
        ],
    ];
    for changes in changes {
        for time in BEAT - 40..=BEAT + 32 {
            let heard = play_kicks(kicks(), time, changes.clone());
            let apart = heard
                .iter()
                .zip(&always)
                .map(|(a, b)| f64::from((a - b).abs()));
            // Before the first echo.
            let apart = apart.take(BEAT - 23_000 + 1500).fold(0.0, math::max);
            // A stroke begins with a sample of 0. So right after that one, it looks as if the new
            // machine began with the edit, and both are heard while the old one fades out.
            let most = if time == BEAT + 1 { 0.8 } else { 0.01 };
            assert!(apart < most, "{apart} with an edit at {time}");
        }
    }
    // Without another one in its place, a machine gives no beat from then on.
    let silent = play_kicks(kicks(), BEAT, vec![remove(3)]);
    let loudest = silent.iter().map(|sample| f64::from(sample.abs()));
    assert!(loudest.fold(0.0, math::max) < 0.001);
}

#[test]
fn a_drum_machine_that_goes_hears_the_transport_start_only_before_the_edit() {
    let graph = graph([
        node(3, "kicks"),
        add(2, mono(sink::NAME)),
        edge(10, way(3, 2)),
    ]);
    // All in one control step.
    for (begin, is_heard) in [(1605, true), (1609, true), (1610, false), (1615, false)] {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let tempo = Tempo::from_bpm(120).expect("not 0");
        let transport = Transport::new(rate(), tempo, Meter::new(4, 4).expect("a valid meter"));
        let started = control.send_transport(transport.started(at(begin)));
        started.expect("room");
        send(&mut control, at(1610), [remove(3)]);
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 2400);
        let was_heard = device.of(SINK).iter().any(|x| x.abs() > 0.01);
        assert_eq!(was_heard, is_heard, "with a start at {begin}");
    }
}

#[test]
fn an_instrument_keeps_its_first_attack_only_if_it_was_silent_before() {
    const BEAT: usize = 24_000;
    let level = |sound: &[f32]| {
        let attack = &sound[BEAT - 23_000..][..96];
        let sum: f64 = attack.iter().map(|sample| f64::from(sample * sample)).sum();
        10.0 * math::log10(sum)
    };
    let with = |hiss| NodeSpec::new("kicks").with_setting(HISS, Ratio(hiss));
    let expected = level(&play_kicks(with(0.0), 100, vec![]));
    for time in [BEAT, BEAT - 1, BEAT - 13, BEAT - 31] {
        let exchanged = |hiss| {
            let changes = vec![replace(NodeId::new(3), with(hiss))];
            level(&play_kicks(with(0.0), time, changes)) - expected
        };
        // Nobody hears a tone at -120 dB.
        let faint = exchanged(1e-6);
        assert!(faint.abs() < 0.3, "{faint} dB with an edit at {time}");
        // One that can be heard has to fade in, and the attack with it.
        let heard = exchanged(1e-2);
        assert!(heard < -12.0, "{heard} dB with an edit at {time}");
    }
}

#[test]
fn an_echo_behind_what_already_sounds_repeats_no_click() {
    // On the first sample of a control step, on its last one and in between.
    for time in [1600, 1610, 1631] {
        let comes = vec![
            node(30, "hum"),
            node(31, "echo"),
            edge(32, way(30, 31)),
            edge(33, into_mix(31, 5, 7)),
        ];
        let source = vec![
            add(30, mono(source::NAME)),
            node(31, "echo"),
            edge(32, way(30, 31)),
            edge(33, into_mix(31, 5, 7)),
        ];
        for comes in [comes, source] {
            let device = play_with(&studio(), 6000, vec![(time, comes)]);
            let clicks = above_6_khz(&device.of(SINK)[1100..]);
            assert!(clicks < -85.0, "{clicks} dB with an edit at {time}");
        }
    }
}

#[test]
fn a_mute_takes_no_longer_if_its_effect_begins_again_with_it() {
    let play = |time: usize, changes: Vec<Change>| {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        send(&mut control, at(time), changes);
        let sent = control.send_value(NodeId::new(4), LEVEL, at(time), Ratio(0.0));
        sent.expect("room");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 3000);
        device.of(SINK).to_vec()
    };
    for time in [1600, 1610, 1631] {
        let [cleared, alone] = [vec![clear(4)], vec![]].map(|changes| play(time, changes));
        for (at, (cleared, alone)) in cleared.iter().zip(&alone).enumerate() {
            let apart = (cleared - alone).abs();
            assert!(apart < 1e-6, "{cleared}, not {alone} at {at} of {time}");
        }
    }
}

#[test]
fn a_note_at_the_start_is_heard_under_the_fade_of_the_sink() {
    let song = || {
        vec![
            add(1, mono(source::NAME)),
            add(4, mono("tone")),
            node(5, "mix"),
            add(2, mono(sink::NAME)),
            edge(10, into_mix(1, 5, 0)),
            edge(11, into_mix(4, 5, 1)),
            edge(12, way(5, 2)),
        ]
    };
    let play = |notes: &[usize]| {
        let (mut control, mut audio) = core().start(&graph(song())).expect("a right graph");
        for time in notes {
            let sent = control.send_note(NodeId::new(4), at(*time), start(1, 60.0));
            sent.expect("room");
        }
        // The source is silent, so that only the note is heard.
        let mut device = Device::new(0.0);
        device.play(&mut audio, 1000);
        device.of(SINK)[LATENCY..].to_vec()
    };
    // The same note, long after the sink has faded in.
    let whole = {
        let (mut control, mut audio) = core().start(&graph(song())).expect("a right graph");
        let sent = control.send_note(NodeId::new(4), at(4800), start(1, 60.0));
        sent.expect("room");
        let mut device = Device::new(0.0);
        device.play(&mut audio, 5800);
        device.of(SINK)[4800 + LATENCY..].to_vec()
    };
    assert_eq!(whole.iter().position(|sample| *sample != 0.0), Some(0));
    for (at, (heard, whole)) in play(&[0]).iter().zip(&whole).enumerate() {
        let done = f64::from(u32::try_from(at + 1).expect("a short time")) / 480.0;
        let done = math::min(done, 1.0);
        let expected = f64::from(*whole) * done * done * (3.0 - 2.0 * done);
        let apart = (f64::from(*heard) - expected).abs();
        assert!(apart < 1e-3, "{heard}, not {expected} at {at}");
    }
}

#[test]
fn notes_that_were_sent_ahead_play_on_what_takes_the_place_of_an_instrument() {
    let voice = NodeId::new(4);
    let play = |first: NodeSpec| {
        let mut changes = before_the_instrument();
        let is_replaced = first.type_name == "beats";
        changes.extend([
            add(4, first),
            edge(21, Edge::new((voice, OUT), (NodeId::new(5), INS.at(1)))),
        ]);
        let (mut control, mut audio) = core().start(&graph(changes)).expect("a right graph");
        // Both hear notes, but only the second one has a pitch.
        control
            .send_note(voice, at(900), start(1, 72.0))
            .expect("room");
        let to_pitch = |control: &mut ControlSide<f32>| {
            control.send_value(voice, PITCH, at(950), Hertz(700.0))
        };
        if is_replaced {
            let refused = to_pitch(&mut control).expect_err("it has none");
            assert!(matches!(refused, SendError::Value { .. }), "{refused}");
            send(&mut control, at(600), [replace(voice, mono("tone"))]);
        }
        to_pitch(&mut control).expect("it is there by then");
        control.send_note(voice, at(1500), end(1)).expect("room");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 1700);
        assert_eq!(
            control.take_conditions().len(),
            if is_replaced { 2 } else { 0 }
        );
        device
    };
    let (replaced, always) = (play(NodeSpec::new("beats")), play(mono("tone")));
    // The first one has faded out by then.
    let sounds = [&replaced, &always].map(|device| &device.of(SINK)[600 + FADE..]);
    assert_eq!(sounds[0], sounds[1]);
}

#[test]
fn an_instrument_that_goes_plays_no_note_that_comes_too_late() {
    let voice = NodeId::new(4);
    let mut changes = before_the_instrument();
    changes.extend([
        add(4, mono("tone")),
        edge(21, Edge::new((voice, OUT), (NodeId::new(5), INS.at(1)))),
    ]);
    let play = |note: Option<usize>| {
        let mut graph = Graph::default();
        apply(changes.clone(), &mut graph);
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 960);
        // Both are late, and the edit needs a control step more. So they apply at the same sample,
        // and the note was meant for the instrument as it was before the edit.
        send(&mut control, at(500), [clear(4)]);
        device.play(&mut audio, 992);
        if let Some(note) = note {
            let sent = control.send_note(voice, at(note), start(1, 72.0));
            sent.expect("there is room");
        }
        device.play(&mut audio, 3000);
        device.of(SINK).to_vec()
    };
    let [without, before, after] = [None, Some(400), Some(600)].map(play);
    assert_eq!(differing(&before, &without), []);
    assert_ne!(differing(&after, &without), [], "it is for the other one");
}

#[test]
fn filters_that_come_and_go_leave_nothing_behind() {
    let mut control_and_audio = core().start(&studio()).expect("a right graph");
    let (control, audio) = (&mut control_and_audio.0, &mut control_and_audio.1);
    let mut device = Device::new(1000.0);
    let ids = 100..160;
    let comes = |id| {
        let after = if id == 100 { 3 } else { id - 1 };
        vec![node(id, "damp"), edge(id + 100, way(after, id))]
    };
    let mut round = || {
        let mut come: Vec<_> = ids.clone().flat_map(comes).collect();
        come.push(edge(300, into_mix(159, 5, 7)));
        send(control, When::Now, come);
        device.play(audio, device.first + 1000);
        let gone = ids.clone().map(|id| Change::RemoveNode {
            id: NodeId::new(id),
        });
        send(control, When::Now, gone.collect::<Vec<_>>());
        device.play(audio, device.first + 1000);
        assert_eq!(control.take_conditions().len(), 4);
        for taken in device.taken.values_mut() {
            taken.clear();
            taken.reserve(20_000);
        }
    };
    round();
    // Every second one finds the places of the one before it still in use.
    round();
    let used = allocation_counter::measure(|| {
        round();
        round();
    });
    assert!(used.count_total > 0);
    assert_eq!((used.count_current, used.bytes_current), (0, 0));
}

/// What a condition of an edit says, with its numbers and times as samples.
fn of_edits(conditions: Vec<Condition>) -> Vec<(&'static str, u64, u64)> {
    let sample = |time: Flicks| time.sample(rate());
    let all = conditions.into_iter().map(|condition| match condition {
        Condition::Late {
            to: Recipient::Edit(edit),
            count: 1,
            by,
            ..
        } => ("late", edit.get(), sample(by)),
        Condition::EditApplied { edit, at, .. } => ("applied", edit.get(), sample(at)),
        Condition::EditOver { edit, .. } => ("over", edit.get(), 0),
        Condition::EditsWithdrawn { from, applied, .. } => {
            ("withdrawn", from.get(), applied.map_or(0, EditNumber::get))
        }
        other => panic!("{other:?}"),
    });
    all.collect()
}

#[test]
fn an_application_learns_when_an_edit_applied_and_when_its_fade_is_over() {
    // So long after the moment of an edit the sink hears nothing more of what it takes away.
    const SILENT: usize = LATENCY + FADE;
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 100);
    let level = |id| Change::ClearNode {
        id: NodeId::new(id),
    };
    // One in the middle of a control step, one that comes too late, and one that changes nothing.
    let first = send(&mut control, at(100), [level(3)]);
    let second = send(&mut control, at(330), [level(3)]);
    let third = send(&mut control, at(340), []);
    assert!(first < second && second < third);
    // That is how a log names them.
    assert_eq!(Recipient::Edit(third).to_string(), "edit 3");
    let [first, second, third] = [first, second, third].map(EditNumber::get);
    let mut until = |sample| {
        device.play(&mut audio, sample);
        of_edits(control.take_conditions())
    };
    assert_eq!(until(128), []);
    // Its new filter runs for a control step before anything is heard of it.
    assert_eq!(until(129), [("late", first, 60), ("applied", first, 160)]);
    let both = [("applied", second, 330), ("applied", third, 340)];
    assert_eq!(until(160 + SILENT), both);
    // A control step finds what is over at its beginning.
    assert_eq!(until(160 + SILENT + 1), [("over", first, 0)]);
    assert_eq!(until((340 + SILENT).next_multiple_of(32)), []);
    let both = [("over", second, 0), ("over", third, 0)];
    assert_eq!(until((340 + SILENT).next_multiple_of(32) + 1), both);
}

#[test]
fn an_edit_that_is_sent_says_when_it_applies_and_when_its_fades_begin_and_end() {
    const TIME: usize = 1610;
    let instrument = || {
        vec![
            node(30, "kicks"),
            node(31, "echo"),
            edge(32, way(30, 31)),
            edge(33, into_mix(31, 5, 7)),
        ]
    };
    let source = || replace(SOURCE, mono(source::NAME));
    let swap = || swaps().swap_remove(0);
    // How far the core has played by then, the edit, when it applies and how long its fades take.
    let cases = [
        (0, vec![clear(4)], TIME, FADE),
        (0, vec![source(), clear(3), clear(4)], TIME, FADE),
        (0, instrument(), TIME, FADE),
        (0, swap(), TIME, FADE),
        // Its nodes run for a whole control step first, for which 1,568 is the last beginning.
        (1568, vec![clear(4)], TIME, FADE),
        (1569, vec![clear(4)], 1632, FADE),
        (2000, swap(), 2048, FADE),
    ];
    for (played, changes, applies, length) in cases {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, played);
        let is_instrument = changes == instrument();
        let edit = prepare(&mut control, changes);
        let sent = control.send_edit(edit, at(TIME)).expect("there is room");
        assert_eq!(sent.at, at(applies));
        // The sound of its moment reaches everything behind the source later, but not the echo of a
        // new instrument.
        let end = applies + LATENCY + length;
        let begin = if is_instrument {
            applies
        } else {
            applies + LATENCY
        };
        assert_eq!((sent.begins, sent.ends), (at(begin), at(end)));
        // The audio side does as it says.
        device.play(&mut audio, 3000);
        let told = of_edits(control.take_conditions());
        let applied = ("applied", sent.number.get(), applies as u64);
        assert!(told.contains(&applied), "{told:?}");
    }
}

#[test]
fn what_is_sent_for_the_nodes_of_a_late_edit_waits_with_it() {
    const TIME: usize = 980;
    let mut graph = two_senders();
    let mix = [
        lead(6, into_mix(4, 9, 0)),
        node(9, "mix"),
        edge(24, way(9, 2)),
    ];
    apply(mix, &mut graph);
    let [new, effect] = [20, 22].map(NodeId::new);
    let quiet = Curve::new(at(TIME), [Point::new(at(1300), Ratio(0.1), Shape::Linear)]);
    let quiet = quiet.expect("a possible curve");
    // It is in time, or too late.
    for (played, applies) in [(900, TIME), (1000, 1056)] {
        let play = |level: f64, note: Option<usize>, messages: bool| {
            let (mut control, mut audio) = core().start(&graph).expect("a right graph");
            let mut device = Device::new(1000.0);
            device.play(&mut audio, played);
            let changes = [
                add(20, mono("tone")),
                add(22, NodeSpec::new("level").with_value(LEVEL, Ratio(level))),
                edge(23, way(20, 22)),
                edge(21, into_mix(22, 9, 1)),
            ];
            let edit = prepare(&mut control, changes);
            let sent = control.send_edit(edit, at(TIME)).expect("there is room");
            if let Some(note) = note {
                let sent = control.send_note(new, at(note), start(1, 60.0));
                sent.expect("the edit brings it");
            }
            if messages {
                let sent = control.send_value(effect, LEVEL, at(TIME), Ratio(0.5));
                sent.expect("the edit brings it");
                let sent = control.send_curve(effect, LEVEL, &quiet);
                sent.expect("the edit brings it");
                let gain = Value::from(Ratio(0.5));
                let sent = control.send_gain(EdgeId::new(21), at(TIME), gain);
                sent.expect("the edit brings it");
            }
            device.play(&mut audio, 2000);
            for condition in control.take_conditions() {
                let is_lost = matches!(condition, Condition::NotFound { .. });
                assert!(!is_lost, "{condition:?}");
            }
            (sent.at, device.of(SINK).to_vec())
        };
        let (_, silent) = play(1.0, None, false);
        let (applied, heard) = play(1.0, Some(TIME), false);
        assert_eq!(applied, at(applies));
        let first = differing(&silent, &heard).first().copied();
        assert_eq!(first.map(at), Some(applied));
        // All else arrives as well.
        let (_, moved) = play(1.0, Some(TIME), true);
        let last = 1900..2000;
        for (moved, heard) in moved[last.clone()].iter().zip(&heard[last]) {
            assert!((moved - 0.05 * heard).abs() < 1e-3, "{moved} for {heard}");
        }
    }
}

#[test]
fn a_note_waits_for_its_instrument_also_if_a_later_edit_is_on_its_way() {
    let mut graph = studio();
    apply([node(6, "damp")], &mut graph);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let mut device = Device::new(0.0);
    device.play(&mut audio, 1000);
    // Both are too late, and the application learns of both before the first one applies.
    let instrument = [add(20, mono("tone")), edge(21, into_mix(20, 5, 3))];
    send(&mut control, at(980), instrument);
    send(&mut control, at(1020), [remove(6)]);
    device.play(&mut audio, 1025);
    assert_eq!(control.take_conditions().len(), 4);
    let sent = control.send_note(NodeId::new(20), at(990), start(1, 60.0));
    sent.expect("an edit brings it");
    device.play(&mut audio, 1100);
    let heard = device.of(SINK).iter().position(|sample| *sample != 0.0);
    assert_eq!(heard, Some(1056 + LATENCY));
}

#[test]
fn a_value_that_goes_on_in_another_node_stays_in_the_range_of_that_one() {
    let bounded = |most| NodeSpec::new("bounded").with_setting(MOST, Hertz(most));
    let start = [
        add(3, bounded(20_000.0)),
        add(2, mono(sink::NAME)),
        edge(10, way(3, 2)),
    ];
    let edit = Change::ChangeSettings {
        id: NodeId::new(3),
        settings: Values::default().with(MOST, Hertz(500.0)),
    };
    let (mut control, mut audio) = core().start(&graph(start)).expect("a right graph");
    let sent = control.send_value(NodeId::new(3), CUTOFF, at(100), Hertz(9000.0));
    sent.expect("there is room");
    send(&mut control, at(1610), [edit]);
    // The node itself says if it gets a value that it cannot take.
    Device::new(1000.0).play(&mut audio, 3000);
}

#[test]
fn a_parameter_with_another_unit_is_another_one_under_the_same_name() {
    let id = NodeId::new(3);
    let start = [
        add(3, NodeSpec::new("steady")),
        add(2, mono(sink::NAME)),
        edge(10, way(3, 2)),
    ];
    let settings = |in_hertz| Values::default().with(IN_HERTZ, in_hertz);
    let play = |settings: Values| {
        let (mut control, mut audio) = core().start(&graph(start.clone())).expect("a right graph");
        for (time, amount) in [(100, 0.5), (4000, 0.75)] {
            let amount = Value::from(Ratio(amount));
            let sent = control.send_value_by_name(id, AMOUNT, 0, at(time), &amount);
            sent.expect("there is room");
        }
        send(
            &mut control,
            at(1610),
            [Change::ChangeSettings { id, settings }],
        );
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 5000);
        let sound = device.of(SINK);
        let lost = control.take_conditions().into_iter();
        let lost = lost.filter_map(|condition| match condition {
            Condition::NotFound { to, count, .. } => Some((to, count)),
            _ => None,
        });
        (
            [1600, 3900, 4900].map(|sample| sound[sample]),
            lost.collect::<Vec<_>>(),
        )
    };
    assert_eq!(play(settings(false)), ([0.5, 0.5, 0.75], vec![]));
    // It begins anew, and what still waits for the one before finds nobody.
    let (sound, lost) = play(settings(true));
    assert_eq!(sound, [0.5, 0.25, 0.25]);
    assert_eq!(lost.len(), 1, "{lost:?}");
}

#[test]
fn an_edit_counts_on_an_earlier_one_whose_fade_is_over_when_it_applies() {
    let half = |from, to, number| into_mix(from, to, number).with_gain(Ratio(0.5));
    // The first mix is heard twice, once through two effects that are computed in between.
    let start = graph([
        add(1, mono(source::NAME)),
        node(5, "mix"),
        node(3, "damp"),
        node(4, "damp"),
        node(6, "mix"),
        add(2, mono(sink::NAME)),
        edge(10, half(1, 5, 0)),
        edge(11, half(1, 5, 1)),
        edge(12, way(5, 3)),
        edge(13, way(3, 4)),
        edge(14, into_mix(5, 6, 0)),
        edge(15, into_mix(4, 6, 1)),
        edge(16, way(6, 2)),
    ]);
    // The mix loses one of its sounds. The second edit has nothing to do with it, and is sent before
    // the core has begun with the first.
    let id = EdgeId::new(10);
    let first = || (1610, vec![Change::RemoveEdge { id }]);
    let alone = play_with(&start, 4000, vec![first()]);
    for time in [1610 + FADE, 1610 + FADE + 32, 3000] {
        let both = play_with(&start, 4000, vec![first(), (time, vec![node(8, "damp")])]);
        assert_eq!(differing(both.of(SINK), alone.of(SINK)), []);
    }
}

#[test]
fn an_edit_on_its_way_that_still_knows_of_old_nodes_leaves_the_next_ones_alone() {
    // An effect begins again, goes and fades out. If an edit was sent before that, it still counts on the old
    // nodes when the next one brings two others, and nobody gets the empty places. If it is sent afterwards,
    // the others come into them. Both have to sound the same.
    let play = |is_early: bool, time: usize| {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        let mut device = Device::new(1000.0);
        send(&mut control, at(1000), [clear(4), clear(3)]);
        send(&mut control, at(1010), [remove(4), remove(3)]);
        if is_early {
            send(&mut control, at(1700), []);
        }
        device.play(&mut audio, 1600);
        if !is_early {
            send(&mut control, at(1700), []);
        }
        let _ = control.take_conditions();
        let comes = [
            node(20, "damp"),
            add(21, NodeSpec::new("kicks").with_setting(HISS, Ratio(0.5))),
            edge(22, way(1, 20)),
            edge(23, into_mix(20, 5, 3)),
            edge(24, into_mix(21, 5, 4)),
        ];
        send(&mut control, at(time), comes);
        device.play(&mut audio, 4000);
        device.of(SINK).to_vec()
    };
    // Its nodes run for the first time before the other edit applies, in that step and after it.
    for time in [1700, 1720, 1740, 1800] {
        assert_eq!(differing(&play(true, time), &play(false, time)), []);
    }
}

#[test]
fn an_edit_that_changes_nothing_takes_one_fade() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 960);
    let _ = control.take_conditions();
    send(&mut control, When::Now, []);
    device.play(&mut audio, 992 + FADE);
    assert_eq!(of_edits(control.take_conditions()), [("applied", 1, 992)]);
    device.play(&mut audio, 992 + FADE + 1);
    assert_eq!(of_edits(control.take_conditions()), [("over", 1, 0)]);
}

/// Sends everything for a while of music, and says what that was.
fn send_music(control: &mut ControlSide<f32>, from: usize) {
    let voice = NodeId::new(4);
    for (place, pitch) in (0..).zip([60.0, 64.0, 67.0]) {
        let time = from + 100 * usize::try_from(place).expect("a few");
        control
            .send_note(voice, at(time), start(place, pitch))
            .expect("room");
        control
            .send_note(voice, at(time + 80), end(place))
            .expect("room");
    }
    let up = Curve::new(
        at(from + 50),
        [Point::new(at(from + 300), Hertz(2000.0), Shape::Linear)],
    );
    let up = up.expect("a possible curve");
    control.send_curve(voice, PITCH, &up).expect("room");
    control
        .send_gain(EdgeId::new(21), at(from + 120), Ratio(0.25))
        .expect("room");
    let transport = Transport::new(
        rate(),
        Tempo::from_bpm(90).expect("not 0"),
        Meter::new(3, 4).expect("a valid meter"),
    );
    control
        .send_transport(transport.started(at(from + 200)))
        .expect("room");
}

/// The instrument beside a node that hears the transport.
fn band() -> Graph {
    let mut changes = before_the_instrument();
    changes.extend(instrument());
    changes.extend([node(8, "beats"), edge(24, into_mix(8, 5, 2))]);
    graph(changes)
}

#[test]
fn what_is_withdrawn_and_sent_again_sounds_as_if_it_was_sent_once() {
    let play = |detour: bool| {
        let (mut control, mut audio) = core().start(&band()).expect("a right graph");
        let mut device = Device::new(1000.0);
        if detour {
            send_music(&mut control, 430);
        }
        device.play(&mut audio, 400);
        if detour {
            control
                .withdraw(Selection::Everything, at(400))
                .expect("room");
        }
        send_music(&mut control, 700);
        device.play(&mut audio, 1500);
        assert_eq!(control.take_conditions(), []);
        device
    };
    let (once, again) = (play(false), play(true));
    assert_eq!(again.of(SINK), once.of(SINK));
}

#[test]
fn each_kind_of_thing_can_be_withdrawn_on_its_own() {
    let voice = NodeId::new(4);
    let gain = EdgeId::new(21);
    let play = |sent: &[usize], withdrawn: Option<Selection<'static>>| {
        let (mut control, mut audio) = core().start(&band()).expect("a right graph");
        let mut device = Device::new(1000.0);
        let up = |value| {
            let points = [Point::new(at(900), value, Shape::Linear)];
            Curve::new(at(500), points).expect("a possible curve")
        };
        for what in sent {
            let sent = match what {
                // At the very time from which on it is withdrawn.
                0 => control.send_note(voice, at(450), start(1, 60.0)),
                1 => control.send_value(voice, PITCH, at(510), Hertz(700.0)),
                2 => control.send_gain_curve(gain, &up(Ratio(0.1))),
                3 => control.send_curve(NodeId::new(3), HEIGHT, &up(Ratio(0.1))),
                // That of the source, which is heard without the voice as well.
                _ => control.send_gain(EdgeId::new(10), at(520), Ratio(0.5)),
            };
            sent.expect("room");
        }
        if let Some(what) = withdrawn {
            control.withdraw(what, at(450)).expect("room");
        }
        device.play(&mut audio, 1200);
        assert_eq!(control.take_conditions(), []);
        device.taken[&SINK].clone()
    };
    let all = [0, 1, 2, 3, 4];
    for (what, others) in [
        (Selection::Everything, &[][..]),
        (Selection::Node(voice), &[2, 3, 4]),
        (Selection::parameter(voice, PITCH), &[0, 2, 3, 4]),
        (Selection::Gain(gain), &[0, 1, 3, 4]),
        (Selection::parameter(NodeId::new(3), HEIGHT), &[0, 1, 2, 4]),
        // Nobody has a parameter with this name.
        (Selection::parameter(voice, LEVEL), &all),
        // This one has it, but nothing was sent there.
        (Selection::parameter(NodeId::new(3), DEPTH), &all),
    ] {
        assert_eq!(play(&all, Some(what)), play(others, None), "{what:?}");
    }
    for each in all {
        let others: Vec<_> = all.into_iter().filter(|one| *one != each).collect();
        assert_ne!(play(&all, None), play(&others, None), "{each} is not heard");
    }
}

#[test]
fn only_so_many_withdrawals_can_be_on_their_way() {
    let core = core().with_queue_size(2);
    let (mut control, mut audio) = core.start(&band()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let voice = NodeId::new(4);
    let note = control.send_note(voice, at(2000), start(1, 60.0));
    note.expect("room");
    // A full queue has room for them all the same.
    let edit = send(&mut control, at(2000), []);
    control.withdraw_edits(edit).expect("room");
    for _ in 0..15 {
        let sent = control.withdraw(Selection::Node(voice), at(90_000));
        sent.expect("room");
    }
    let full = control.withdraw(Selection::Node(voice), at(90_000));
    assert_eq!(full, Err(SendError::Full));
    // Their time does not matter.
    audio.compute(0, &mut device);
    for _ in 0..16 {
        let sent = control.withdraw(Selection::Node(voice), at(90_000));
        sent.expect("room");
    }
}

#[test]
fn many_parameters_can_be_withdrawn_from_a_time_far_ahead() {
    const LEVELS: u64 = 40;
    let effects = 100..100 + LEVELS;
    let mut changes = vec![
        add(1, mono(source::NAME)),
        add(2, mono(sink::NAME)),
        edge(10, way(1, effects.start)),
        edge(11, way(effects.end - 1, 2)),
    ];
    changes.extend(effects.clone().map(|id| node(id, "level")));
    let ways = effects.clone().skip(1);
    let ways = ways.map(|id| edge(100 + id, way(id - 1, id)));
    changes.extend(ways);
    let (mut control, mut audio) = core().start(&graph(changes)).expect("a right graph");
    let mut device = Device::new(1000.0);
    for id in effects.clone().map(NodeId::new) {
        let points = [Point::new(at(9600), Ratio(0.98), Shape::Linear)];
        let down = Curve::new(at(0), points).expect("a possible curve");
        control.send_curve(id, LEVEL, &down).expect("room");
        let sent = control.send_value(id, LEVEL, at(6000), Ratio(0.5));
        sent.expect("room");
    }
    device.play(&mut audio, 480);
    let effects: Vec<_> = effects.map(NodeId::new).collect();
    for some in effects.chunks(16) {
        for &id in some {
            let sent = control.withdraw(Selection::parameter(id, LEVEL), at(4800));
            sent.expect("room");
        }
        device.play(&mut audio, device.first + 96);
    }
    // They have stopped by then.
    let sent = control.withdraw(Selection::Everything, at(7200));
    sent.expect("room");
    device.play(&mut audio, 10_000);
    let sound = &device.of(SINK)[9900..9996];
    let peak = f64::from(sound.iter().copied().fold(0.0, math::max));
    // Each is half way down.
    let expected: f64 = effects.iter().map(|_| 0.99).product();
    assert!((peak - expected).abs() < 1e-3, "{peak}");
}

#[test]
fn what_is_to_apply_now_can_be_withdrawn_before_it_does() {
    // From now on, and from a time that is still to come.
    for (from, is_heard) in [(64, false), (1000, true)] {
        let (mut control, mut audio) = core().start(&band()).expect("a right graph");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 64);
        let sent = control.send_note(NodeId::new(4), When::Now, start(1, 60.0));
        sent.expect("room");
        control
            .withdraw(Selection::Everything, at(from))
            .expect("room");
        device.play(&mut audio, 1100);
        let (_, mut audio) = core().start(&band()).expect("a right graph");
        let mut without = Device::new(1000.0);
        without.play(&mut audio, 1100);
        let heard = differing(device.of(SINK), without.of(SINK));
        assert_eq!(!heard.is_empty(), is_heard, "from {from}");
    }
}

#[test]
fn a_curve_in_progress_stops_where_it_is_when_it_is_withdrawn() {
    let (first, second, gain) = (NodeId::new(3), NodeId::new(4), EdgeId::new(10));
    let graph = graph([
        add(1, mono(source::NAME)),
        node(3, "level"),
        node(4, "level"),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 4)),
        edge(12, way(4, 2)),
    ]);
    // All three go down from 1, and are half way there at the time at which some of them stop.
    let cases = [
        (None, 0.5 * 0.2 * 0.1),
        (Some(Selection::parameter(first, LEVEL)), 0.75 * 0.2 * 0.1),
        (Some(Selection::Node(second)), 0.5 * 0.6 * 0.1),
        (Some(Selection::Gain(gain)), 0.5 * 0.2 * 0.55),
        (Some(Selection::Everything), 0.75 * 0.6 * 0.55),
    ];
    // It is the same if they have not begun when they are withdrawn, and if that comes too late.
    let times = [(0, 800), (500, 800), (800, 500)];
    let cases = cases.iter();
    let cases = cases.flat_map(|&(what, peak)| times.map(|times| (times, what, peak)));
    for ((withdrawn, from), what, expected) in cases {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let mut device = Device::new(1000.0);
        let down = |to| {
            let points = [Point::new(at(1312), Ratio(to), Shape::Linear)];
            Curve::new(at(288), points).expect("a possible curve")
        };
        control.send_curve(first, LEVEL, &down(0.5)).expect("room");
        control.send_curve(second, LEVEL, &down(0.2)).expect("room");
        control.send_gain_curve(gain, &down(0.1)).expect("room");
        device.play(&mut audio, withdrawn);
        if let Some(what) = what {
            control.withdraw(what, at(from)).expect("room");
        }
        device.play(&mut audio, 2000);
        // Two waves, of which one has its greatest value at a sample.
        let sound = &device.of(SINK)[1900..1996];
        let peak = f64::from(sound.iter().copied().fold(0.0, math::max));
        assert!(
            (peak - expected).abs() < 1e-3,
            "{withdrawn}, {what:?}: {peak}"
        );
    }
}

fn clear(id: u64) -> Change {
    Change::ClearNode {
        id: NodeId::new(id),
    }
}

fn remove(id: u64) -> Change {
    Change::RemoveNode {
        id: NodeId::new(id),
    }
}

/// Sends an edit that is refused, and gives it back with the reason.
fn refused(
    control: &mut ControlSide<f32>,
    edit: PreparedEdit<f32>,
    when: impl Into<When>,
) -> (PreparedEdit<f32>, EditErrorReason) {
    let error = control.send_edit(edit, when).expect_err("it is refused");
    (*error.edit, error.reason)
}

#[test]
fn an_edit_that_is_refused_can_be_sent_later() {
    let core = core().with_queue_size(2);
    let (mut control, mut audio) = core.start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let changes = vec![clear(3)];
    let edit = prepare(&mut control, changes.clone());

    send(&mut control, at(640), [clear(4)]);
    let (edit, reason) = refused(&mut control, edit, at(639));
    assert_eq!(reason, EditErrorReason::BeforeLastEdit(at(640)));
    let text = format!("the last edit is for a later time: {}", at(640).get());
    assert_eq!(chain(&reason), text);
    assert_eq!(edit.edit().changes, changes);
    // The same sample is not before it.
    let other = send(&mut control, at(640), [clear(5)]);

    let (edit, reason) = refused(&mut control, edit, at(700));
    assert_eq!(chain(&reason), "the queue is full");
    let late = control.send_note(NodeId::new(3), at(0), start(1, 60.0));
    assert_eq!(late, Err(SendError::NoNotes(NodeId::new(3))));
    let note = control.send_gain(EdgeId::new(10), at(0), Ratio(1.0));
    assert_eq!(note, Err(SendError::Full));

    // There is always room to take something back.
    control.withdraw_edits(other).expect("room");
    let again = control.withdraw_edits(other);
    assert_eq!(again, Err(SendError::Withdrawing));
    let error = control
        .send_edit(edit, at(700))
        .expect_err("nobody has answered");
    assert_eq!(chain(&error), "edits are being withdrawn");
    let edit = *error.edit;

    // The audio side can answer without a device.
    audio.compute(0, &mut device);
    let last = control.send_edit(edit, at(700)).expect("there is room");
    let last = last.number;
    assert_eq!(of_edits(control.take_conditions()), [("withdrawn", 2, 0)]);
    assert!(last > other);
    device.play(&mut audio, 1800);
    let conditions = of_edits(control.take_conditions());
    let expected = [
        ("applied", 1, 640),
        ("applied", 3, 700),
        ("over", 1, 0),
        ("over", 3, 0),
    ];
    assert_eq!(conditions, expected);
}

#[test]
fn an_edit_fits_the_graph_that_others_have_changed_since() {
    let (mut control, _audio) = core().start(&studio()).expect("a right graph");
    let preparer = control.preparer().expect("nothing is withdrawn");
    let more = |id, from| {
        Edit::new([
            node(id, "damp"),
            edge(id + 1, way(from, id)),
            edge(
                id + 2,
                into_mix(id, 5, u32::try_from(id).expect("a small number")),
            ),
        ])
    };
    let [first, second, third] = [more(40, 3), more(50, 3), more(60, 4)]
        .map(|edit| preparer.prepare(edit).expect("it makes sense"));
    control.send_edit(first, When::Now).expect("it fits");
    control.send_edit(second, When::Now).expect("it still fits");
    send(&mut control, When::Now, [remove(4), node(50 + 11, "damp")]);

    // It hears a node that is gone, and an id is taken.
    let (third, reason) = refused(&mut control, third, When::Now);
    let EditErrorReason::Refused(refusals) = reason else {
        panic!("{reason}");
    };
    assert_eq!(
        refusals.reasons(),
        [Refusal::IdInUse(Id::Edge(EdgeId::new(61)))]
    );
    assert_eq!(*third.edit(), more(60, 4));
    assert_eq!(third.into_edit(), more(60, 4));

    // An application can show the same reasons without sending.
    let preparer = control.preparer().expect("nothing is withdrawn");
    let error = preparer.prepare(more(40, 3));
    let error = error.expect_err("the first one is there");
    assert_eq!(error.edit, more(40, 3));
    let first = format!("the id of node {} is in use; ", NodeId::new(40));
    assert!(chain(&error).starts_with(&first), "{error}");
}

#[test]
fn an_edit_can_be_prepared_on_another_thread_and_come_back() {
    // `Sync` as well, which the usual types for all errors ask for.
    const fn can_go<T: Send + Sync + 'static>() {}
    can_go::<Preparer<f32>>();
    can_go::<PreparedEdit<f32>>();
    can_go::<PrepareError>();
    can_go::<EditError<f32>>();
}

#[test]
fn edits_that_build_on_each_other_can_be_prepared_before_any_is_sent() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let preparer = control.preparer().expect("nothing is withdrawn");
    let first = Edit::new([node(40, "damp"), edge(41, way(3, 40))]);
    let first = preparer.prepare(first).expect("it makes sense");
    let second = Edit::new([edge(42, into_mix(40, 5, 7))]);
    let error = preparer.prepare(second.clone());
    error.expect_err("there is no such node yet");
    let second = preparer.after(&first).prepare(second);
    let second = second.expect("the first one brings it");

    // In the wrong order it does not fit.
    let (second, reason) = refused(&mut control, second, at(320));
    assert!(matches!(reason, EditErrorReason::Refused(_)), "{reason}");
    control.send_edit(first, at(320)).expect("room");
    control.send_edit(second, at(320)).expect("room");
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 2000);
    let both = [
        node(40, "damp"),
        edge(41, way(3, 40)),
        edge(42, into_mix(40, 5, 7)),
    ];
    let expected = play_with(&studio(), 2000, vec![(320, both.into())]);
    assert_eq!(device.of(SINK)[1400..], expected.of(SINK)[1400..]);
}

#[test]
fn a_preparer_says_which_graph_its_edits_change() {
    let first = studio();
    let (mut control, mut audio) = core().start(&first).expect("a right graph");
    let preparer = control.preparer().expect("nothing is withdrawn");
    assert_eq!(**preparer.graph(), first);
    let edit = Edit::new([node(40, "damp"), edge(41, way(3, 40))]);
    let ready = preparer.prepare(edit).expect("it makes sense");
    let next = preparer.after(&ready);
    let sent = control.send_edit(ready, at(320)).expect("room");
    assert_eq!(next.graph(), &sent.graph);
    // One that waits counts, and no longer once it has come back.
    let present = control.preparer().expect("nothing is withdrawn");
    assert_eq!(present.graph(), &sent.graph);
    control.withdraw_edits(sent.number).expect("room");
    let error = control.preparer().expect_err("nobody knows it yet");
    assert_eq!(error, SendError::Withdrawing);
    Device::new(1000.0).play(&mut audio, 100);
    let present = control.preparer().expect("all has come back");
    assert_eq!(**present.graph(), first);
}

#[test]
fn an_edit_that_was_prepared_for_another_core_is_refused() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let (mut other, _audio) = core().start(&studio()).expect("a right graph");
    let edit = prepare(&mut other, [clear(3)]);
    let (edit, reason) = refused(&mut control, edit, When::Now);
    assert_eq!(reason, EditErrorReason::OtherCore);
    assert_eq!(chain(&reason), "the edit was prepared for another core");
    other.send_edit(edit, When::Now).expect("it is its own");
    audio.compute(32, &mut Device::new(1000.0));
    assert_eq!(control.take_conditions(), []);
}

#[test]
fn nothing_is_prepared_for_a_graph_that_is_being_withdrawn() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let first = send(&mut control, at(320), [node(40, "damp")]);
    control.withdraw_edits(first).expect("room");
    let error = control.preparer().expect_err("nobody has answered");
    assert_eq!(error, SendError::Withdrawing);
    audio.compute(0, &mut Device::new(1000.0));
    // The id is free again, also if the application has not asked what happened.
    send(&mut control, at(320), [node(40, "damp")]);
}

#[test]
fn edits_that_wait_can_be_taken_back_and_sent_again() {
    let changes = || changes_of_a_studio().into_iter().take(4);
    let play = |detour: bool| {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        let mut device = Device::new(1000.0);
        let mut numbers = Vec::new();
        for (time, changes) in [500, 700, 800, 900].into_iter().zip(changes()) {
            numbers.push(send(&mut control, at(time), changes));
        }
        device.play(&mut audio, 730);
        if detour {
            // The second one has applied, and so it stays.
            control.withdraw_edits(numbers[1]).expect("room");
            audio.compute(0, &mut device);
            let mut conditions = of_edits(control.take_conditions());
            assert_eq!(conditions.pop(), Some(("withdrawn", 2, 2)));
            for (time, changes) in [800, 900].into_iter().zip(changes().skip(2)) {
                send(&mut control, at(time), changes);
            }
        }
        device.play(&mut audio, 1500);
        device
    };
    assert_eq!(play(true).of(SINK), play(false).of(SINK));
}

#[test]
fn what_waits_for_a_node_that_never_comes_finds_nobody() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let (id, own) = (NodeId::new(70), EdgeId::new(71));
    let voice = [add(70, mono("tone")), edge(71, into_mix(70, 5, 4))];
    let edit = send(&mut control, at(320), voice.clone());
    // Before that time there is no such node.
    let early = control.send_note(id, at(319), start(1, 60.0));
    assert_eq!(early, Err(SendError::NoNode(id)));
    let early = control.send_gain(own, at(319), Ratio(1.0));
    assert_eq!(early, Err(SendError::NoEdge(own)));

    control
        .send_note(id, at(330), start(1, 60.0))
        .expect("room");
    control
        .send_value(id, PITCH, at(330), Hertz(500.0))
        .expect("room");
    let points = [Point::new(at(900), Hertz(900.0), Shape::Linear)];
    let up = Curve::new(at(331), points).expect("a possible curve");
    control.send_curve(id, PITCH, &up).expect("room");
    control.send_gain(own, at(330), Ratio(0.5)).expect("room");
    control.withdraw_edits(edit).expect("room");
    device.play(&mut audio, 1000);
    let lost = control
        .take_conditions()
        .into_iter()
        .filter_map(|condition| match condition {
            Condition::NotFound { to, count, .. } => Some((to, count)),
            _ => None,
        });
    assert_eq!(lost.collect::<Vec<_>>(), [(id.into(), 3), (own.into(), 1)]);
    // Everything has given its room back, and the ids are free.
    send(&mut control, at(1056), voice);
    device.play(&mut audio, 2000);
    assert_eq!(control.take_conditions().len(), 2);
}

/// The level of a constant sound behind an effect, long after everything has settled.
fn level_after(first: NodeSpec, values: &[f64], change: Change) -> f64 {
    let effect = NodeId::new(3);
    let graph = graph([
        add(1, mono(source::NAME)),
        add(3, first),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 2)),
    ]);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    // A quarter of a wave is 12 samples long.
    let mut device = Device::new(1000.0);
    for value in values {
        let sent = control.send_value(effect, LEVEL, at(300), Ratio(*value));
        sent.expect("room");
    }
    send(&mut control, at(600), [change]);
    device.play(&mut audio, 2200);
    let peak = device.of(SINK)[1700..].iter().copied().fold(0.0, math::max);
    f64::from(peak)
}

#[test]
fn values_stay_unless_a_node_is_replaced() {
    let effect = NodeId::new(3);
    let half = || NodeSpec::new("level").with_value(LEVEL, Ratio(0.5));
    let stays = |sent: &[f64], change, expected: f64| {
        let level = level_after(half(), sent, change);
        assert!(
            (level - expected).abs() < 1e-3,
            "{level} and not {expected}"
        );
    };
    let settings = half().settings;
    let same = Change::ChangeSettings {
        id: effect,
        settings,
    };
    stays(&[], clear(3), 0.5);
    stays(&[0.3], clear(3), 0.3);
    stays(&[0.3], same, 0.3);
    stays(&[0.3], replace(effect, half()), 0.5);
    stays(&[0.3], remove(3), 0.0);
}

#[test]
fn a_curve_goes_on_through_another_node_under_the_same_id() {
    let play = |changes: &[Change]| {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        let mut device = Device::new(1000.0);
        let points = [Point::new(at(1500), Ratio(-1.5), Shape::SShaped)];
        let down = Curve::new(at(200), points).expect("a possible curve");
        let level = NodeId::new(4);
        control.send_curve(level, LEVEL, &down).expect("room");
        for (place, change) in (0..).zip(changes) {
            send(&mut control, at(500 + 100 * place), [change.clone()]);
        }
        device.play(&mut audio, 2000);
        device
    };
    let (cleared, left) = (play(&[clear(4), clear(4)]), play(&[]));
    for (at, (cleared, left)) in cleared.of(SINK).iter().zip(left.of(SINK)).enumerate() {
        assert!(
            (cleared - left).abs() < 1e-6,
            "{cleared}, not {left} at {at}"
        );
    }
}

/// Ends the other thread, also when a check fails.
#[cfg(not(target_family = "wasm"))]
struct Ends<'a>(&'a AtomicBool);

#[cfg(not(target_family = "wasm"))]
impl Drop for Ends<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[test]
#[cfg(not(target_family = "wasm"))]
#[expect(clippy::disallowed_methods, reason = "an application has threads")]
fn two_threads_exchange_notes_and_edits_through_a_queue_that_fills() {
    const ROUNDS: u64 = 100;
    let core = core().with_queue_size(8);
    let mut changes = before_the_instrument();
    changes.extend(instrument());
    let (mut control, mut audio) = core.start(&graph(changes)).expect("a right graph");

    let is_done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let playing = scope.spawn(|| {
            let mut device = Device::new(1000.0);
            while !is_done.load(Ordering::Acquire) {
                device.play(&mut audio, device.first + 96);
                // Longer than any machine should need.
                assert!(device.first < 5_000_000, "an edit never ends");
                for taken in device.taken.values() {
                    let mut last = taken.iter().rev().take(96);
                    assert!(last.all(|sample| sample.is_finite()));
                }
                std::thread::sleep(std::time::Duration::from_micros(50));
            }
        });
        let ends = Ends(&is_done);
        // An edit is prepared on this thread, while the last one waits or fades.
        let (mut refused, mut conditions) = (0, Vec::new());
        let mut wait = |control: &mut ControlSide<f32>| {
            refused += 1;
            conditions.extend(control.take_conditions());
            assert!(!playing.is_finished(), "nobody makes room any more");
            std::thread::yield_now();
        };
        for round in 0..ROUNDS {
            // More than there is room for.
            for action in (0..10).flat_map(|id| [start(id, 60.0), end(id)]) {
                while let Err(error) = control.send_note(NodeId::new(4), When::Now, action) {
                    assert_eq!(error, SendError::Full);
                    wait(&mut control);
                }
            }
            let mut edit = prepare(&mut control, [clear(4 + 2 * (round % 2))]);
            while let Err(error) = control.send_edit(edit, When::Now) {
                assert_eq!(error.reason, EditErrorReason::Full);
                edit = *error.edit;
                wait(&mut control);
            }
        }
        assert!(refused > 0);
        let is_over = |conditions: &[Condition]| {
            let over = |condition: &&Condition| matches!(condition, Condition::EditOver { edit, .. } if edit.get() == ROUNDS);
            conditions.iter().any(|condition| over(&condition))
        };
        while !is_over(&conditions) {
            assert!(!playing.is_finished(), "nobody ends the fades");
            conditions.extend(control.take_conditions());
            std::thread::yield_now();
        }
        drop(ends);
        playing.join().expect("it played on");

        // Each one was told, in the order in which they were sent.
        let told = |what| {
            let conditions = of_edits(conditions.clone()).into_iter();
            let own = conditions.filter(move |(kind, ..)| *kind == what);
            own.map(|(_, edit, _)| edit).collect::<Vec<_>>()
        };
        let all: Vec<_> = (1..=ROUNDS).collect();
        assert_eq!(told("applied"), all);
        assert_eq!(told("over"), all);
        assert_eq!(told("late"), []);
    });
}

#[test]
fn an_audio_side_goes_on_alone() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    for (time, changes) in (0..)
        .map(|place| 300 + 40 * place)
        .zip(changes_of_a_studio())
    {
        send(&mut control, at(time), changes);
    }
    // More than it can tell anybody.
    for _ in 0..500 {
        control
            .send_gain(EdgeId::new(10), at(200), Ratio(1.0))
            .expect("room");
    }
    drop(control);
    // The device looks for allocations.
    device.play(&mut audio, 1500);
    let last = NodeId::new(7);
    assert!(device.of(last)[1200..].iter().any(|sample| *sample != 0.0));
}

#[test]
fn a_control_side_can_be_left_alone() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    send(&mut control, at(100), [clear(3)]);
    let last = send(&mut control, at(5000), [clear(3)]);
    device.play(&mut audio, 200);
    drop(audio);
    // Nobody will answer, but nothing here waits for it.
    control.withdraw_edits(last).expect("room");
    let told = of_edits(control.take_conditions());
    assert_eq!(told, [("applied", 1, 100)]);
}

#[test]
fn a_group_comes_and_is_replaced_as_a_whole() {
    let id = GroupId::new(80);
    let effects = |level: f64| {
        let inside = graph([
            node(81, "damp"),
            add(82, NodeSpec::new("level").with_value(LEVEL, Ratio(level))),
            edge(83, way(81, 82)),
        ]);
        let mut group = Group {
            graph: inside,
            ..Group::default()
        };
        let ends = [(NodeId::new(81), IN.name()), (NodeId::new(82), OUT.name())];
        let [into, out] = ends.map(|(node, name)| End::new(node, name));
        group.inputs.insert("sound".into(), into);
        group.outputs.insert("sound".into(), out);
        group
    };
    let around = || {
        let into = Edge::new((SOURCE, OUT), (id, Key::<AudioInput>::new("sound")));
        let out = Edge::new(End::new(id, "sound"), (NodeId::new(5), INS.at(6)));
        [edge(84, into), edge(85, out)]
    };
    let comes = |level| {
        let mut changes = vec![Change::AddGroup {
            id,
            group: effects(level),
            parent: None,
        }];
        changes.extend(around());
        changes
    };
    let play = |edits: &[(usize, Vec<Change>)]| play_with(&studio(), 5000, edits.to_vec());

    let group = effects(-0.7);
    let replaced = Change::ReplaceGroup { id, group };
    let device = play(&[(1100, comes(0.4)), (2200, vec![replaced])]);
    let expected = play(&[(1100, comes(-0.7))]);
    let gone = play(&[(1100, comes(0.4)), (2200, vec![Change::RemoveGroup { id }])]);
    let pairs = device.of(SINK).iter().zip(expected.of(SINK)).skip(3400);
    // The memory of the filters differs in the last digits.
    assert!(pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-6));
    assert!(above_6_khz(&device.of(SINK)[1100..]) < -85.0);
    let never = play(&[]);
    assert_eq!(
        gone.of(SINK)[2700 + LATENCY..],
        never.of(SINK)[2700 + LATENCY..]
    );
}

#[test]
fn nodes_for_cv_can_change_places() {
    let graph = graph([
        node(1, "to audio"),
        node(3, "cv mix"),
        node(4, "cv mix"),
        add(2, mono(sink::NAME)),
        node(5, "wave"),
        edge(10, way(1, 2)),
        edge(
            11,
            Edge::new((NodeId::new(5), CV_OUT), (NodeId::new(3), CV)),
        ),
        edge(
            12,
            Edge::new((NodeId::new(3), CV_OUT), (NodeId::new(4), CV)),
        ),
        edge(13, Edge::new((NodeId::new(4), CV_OUT), (SOURCE, PLAIN_CV))),
    ]);
    let swapped = vec![
        lead(
            11,
            Edge::new((NodeId::new(5), CV_OUT), (NodeId::new(4), CV)),
        ),
        lead(
            12,
            Edge::new((NodeId::new(4), CV_OUT), (NodeId::new(3), CV)),
        ),
        lead(13, Edge::new((NodeId::new(3), CV_OUT), (SOURCE, PLAIN_CV))),
    ];
    let left = play_with(&graph, 2000, vec![]);
    let changed = play_with(&graph, 2000, vec![(640, swapped)]);
    // Both only hand on what they hear, so that nothing differs.
    let both = changed.of(SINK).iter().zip(left.of(SINK));
    for (at, (changed, left)) in both.enumerate() {
        assert!(
            (changed - left).abs() < 1e-6,
            "{changed} for {left} at {at}"
        );
    }
}

#[test]
fn a_sink_that_goes_stays_until_what_faded_there_is_over() {
    let id = EdgeId::new(14);
    let first = || {
        let mut changes = swaps().swap_remove(0);
        changes.push(Change::RemoveEdge { id });
        (640, changes)
    };
    let left = play_with(&studio(), 2000, vec![first()]);
    let gone = play_with(&studio(), 2000, vec![first(), (640, vec![remove(2)])]);
    let gone = gone.of(SINK);
    assert_eq!(gone.len(), 640 + LATENCY + FADE);
    assert_eq!(differing(gone, left.of(SINK)), []);
}

fn half(id: u64) -> Change {
    add(id, NodeSpec::new("level").with_value(LEVEL, Ratio(0.5)))
}

/// Three effects in a row.
fn chain_of_halves() -> Graph {
    graph([
        add(1, mono(source::NAME)),
        half(3),
        half(4),
        half(5),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 4)),
        edge(12, way(4, 5)),
        edge(13, way(5, 2)),
    ])
}

#[test]
fn an_effect_that_is_gone_is_on_a_loop_until_it_has_faded_out() {
    // The first edit takes 4 away, which 3 led to and 5 heard. The second one leads from 5 to 3.
    let first = vec![remove(4), edge(14, way(1, 5))];
    let back = vec![lead(10, way(5, 3)), lead(13, way(3, 2))];
    // Another effect under the id of the old one makes no difference.
    let through_the_next = vec![
        half(4),
        edge(15, way(5, 4)),
        lead(10, way(4, 3)),
        lead(13, way(3, 2)),
    ];
    let over = 1120 + LATENCY + FADE;
    for (second, level) in [(back, 0.25), (through_the_next, 0.125)] {
        for (time, renewed) in [
            (over, vec![]),
            (over - 1, vec![NodeId::new(3), NodeId::new(5)]),
        ] {
            let graph = chain_of_halves();
            let (mut control, mut audio) = core().start(&graph).expect("a right graph");
            send(&mut control, at(1120), first.clone());
            let prepared = prepare(&mut control, second.clone());
            assert_eq!(prepared.renewed(), []);
            let sent = control.send_edit(prepared, at(time)).expect("room");
            assert_eq!((sent.at, sent.renewed), (at(time), renewed));
            let mut flat = Flat {
                first: 0,
                taken: vec![0.0; 3000],
            };
            audio.compute(3000, &mut flat);
            let after = &flat.taken[time + LATENCY + FADE..];
            for sample in after {
                assert_eq!(*sample, level);
            }
            // At the beginning it is as quiet as it ever gets.
            let quietest = flat.taken[1000..].iter().copied().fold(1.0, math::min);
            assert!(quietest > 0.125 - 1e-6, "{quietest}");
        }
    }
}

#[test]
fn what_an_old_fade_leaves_behind_takes_nothing_from_a_later_edit() {
    let (mut control, mut audio) = core().start(&band()).expect("a right graph");
    let mut device = Device::new(1000.0);
    // The second one takes along the fade of the first.
    send(&mut control, at(320), [clear(6)]);
    send(&mut control, at(1000), []);
    device.play(&mut audio, 1376);
    let told = of_edits(control.take_conditions());
    assert!(told.contains(&("over", 1, 0)) && !told.contains(&("over", 2, 0)));
    // By now nothing fades but the second one, and this one is heard at once.
    let voice = [add(90, mono("tone")), edge(91, into_mix(90, 5, 9))];
    send(&mut control, at(1410), voice);
    let sent = control.send_note(NodeId::new(90), at(1416), start(1, 60.0));
    sent.expect("room");
    device.play(&mut audio, 2800);

    let (mut control, mut audio) = core().start(&band()).expect("a right graph");
    let mut without = Device::new(1000.0);
    send(&mut control, at(320), [clear(6)]);
    without.play(&mut audio, 2800);
    let heard = differing(device.of(SINK), without.of(SINK));
    // It goes through 0 at times.
    assert!(
        heard
            .first()
            .is_some_and(|first| (1416..1426).contains(&(first - LATENCY)))
    );
    assert!(heard.len() > 1000, "{}", heard.len());
}

#[test]
fn what_finds_nobody_is_told_later_if_there_is_no_room() {
    let core = core().with_queue_size(2000);
    let (mut control, mut audio) = core.start(&band()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let voice = NodeId::new(4);
    for _ in 0..1000 {
        control
            .send_note(voice, at(330), start(1, 60.0))
            .expect("room");
    }
    // Sent later, it applies before all of them.
    send(&mut control, at(320), [remove(4)]);
    device.play(&mut audio, 352);
    let lost = |control: &mut ControlSide<f32>| {
        let conditions = control.take_conditions().into_iter();
        let lost = conditions.filter_map(|condition| match condition {
            Condition::NotFound { to, count, .. } => Some((to, count)),
            _ => None,
        });
        lost.collect::<Vec<_>>()
    };
    let [(to, first)] = lost(&mut control)[..] else {
        panic!("one line for all of the same kind");
    };
    assert_eq!(to, voice.into());
    device.play(&mut audio, 384);
    assert_eq!(lost(&mut control), [(voice.into(), 1000 - first)]);
}

/// Counts how often each source is asked for sound, and each sink gives some.
#[derive(Default)]
struct Counting(BTreeMap<NodeId, usize>);

impl AudioIo<f32> for Counting {
    fn read(&mut self, id: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        *self.0.entry(id).or_default() += sound.frames();
        sound.silence();
        sound.frames()
    }

    fn write(&mut self, id: NodeId, _: usize, sound: Audio<'_, f32>) {
        *self.0.entry(id).or_default() += sound.frames();
    }
}

#[test]
fn a_device_hears_nothing_of_a_source_or_a_sink_that_has_faded_out() {
    let mut graph = studio();
    let more = [
        add(30, mono(source::NAME)),
        add(31, mono(sink::NAME)),
        edge(32, way(30, 31)),
    ];
    apply(more, &mut graph);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let mut device = Counting::default();
    send(&mut control, at(992), [remove(30), remove(31)]);
    // While this one fades, the places of both are still taken.
    send(&mut control, at(1152), [clear(3)]);
    audio.compute(2200, &mut device);
    let gone = [30, 31].map(|id| device.0[&NodeId::new(id)]);
    assert_eq!(gone, [992 + LATENCY + FADE; 2]);
    assert_eq!([SOURCE, SINK].map(|id| device.0[&id]), [2200; 2]);
    // Nothing was missing at any time.
    assert_eq!(of_edits(control.take_conditions()).len(), 4);
}

#[test]
fn a_curve_that_is_sent_after_others_were_withdrawn_goes_on() {
    let gain = EdgeId::new(10);
    let play = |is_withdrawn: bool| {
        let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
        if is_withdrawn {
            control
                .withdraw(Selection::Gain(gain), at(800))
                .expect("room");
        }
        // It is in progress at that time.
        let points = [Point::new(at(1300), Ratio(0.2), Shape::Linear)];
        let down = Curve::new(at(500), points).expect("a possible curve");
        control.send_gain_curve(gain, &down).expect("room");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 1500);
        device
    };
    assert_eq!(play(true).of(SINK), play(false).of(SINK));
}

#[test]
fn cv_goes_from_one_edge_to_the_other_by_the_same_curve_as_sound() {
    let source =
        |gain: f64| Edge::new((NodeId::new(5), CV_OUT), (SOURCE, PLAIN_CV)).with_gain(Ratio(gain));
    let graph = graph([
        node(1, "to audio"),
        add(2, mono(sink::NAME)),
        node(5, "wave"),
        edge(10, way(1, 2)),
        edge(11, source(0.5)),
    ]);
    let left = play_with(&graph, 1000, vec![]);
    let changed = play_with(&graph, 1000, vec![(490, vec![lead(11, source(2.0))])]);
    let pairs = left.of(SINK).iter().zip(changed.of(SINK)).enumerate();
    // A control value holds at the last sample of each step.
    let ends = pairs.skip(31).step_by(32);
    let mut most = 0.0;
    for (sample, (left, changed)) in ends.map(|(at, (a, b))| (at, (f64::from(*a), f64::from(*b)))) {
        let done = f64::from(u32::try_from((sample + 1).saturating_sub(490)).expect("a few"));
        let x = math::min(done / 480.0, 1.0);
        let share = x * x * (3.0 - 2.0 * x);
        let expected = left * (1.0 + 3.0 * share);
        assert!(
            (changed - expected).abs() < 1e-5,
            "{sample}: {changed}, {expected}"
        );
        most = math::max(most, expected.abs());
    }
    assert!(most > 5.0);
}

/// A source of a constant sound, as loud as its setting and its type say. It counts its nodes.
struct Constant {
    name: &'static str,
    times: f64,
    made: Arc<AtomicUsize>,
}

const SIZE: Key<Ratio> = Key::new("size");

impl NodeType for Constant {
    type Settings = f64;

    fn name(&self) -> &'static str {
        self.name
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Ratio(0.0)..=Ratio(1.0);
        let size = Description::number(SIZE, "Size", range, Ratio(1.0))?;
        Ok(Descriptions::settings([size])?)
    }

    fn read(&self, settings: &Values) -> Result<f64, NodeError> {
        Ok(settings.get(SIZE)?.0)
    }

    fn describe(&self, _: &f64, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_listening_input(
                SIDECHAIN,
                "The sound to which it only listens.",
                Channels::Own,
            )
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            ))
    }
}

impl<S: Sample> MakeNode<S> for Constant {
    fn make(&self, size: &f64, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        self.made.fetch_add(1, Ordering::Relaxed);
        let output = start.place(OUT)?;
        let value = S::from_f64(size * self.times);
        Ok(ConstantNode { output, value })
    }
}

struct ConstantNode<S> {
    output: Place<AudioOutput>,
    value: S,
}

impl<S: Sample> Node<S> for ConstantNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut output = stretch.output(self.output);
        for channel in output.channels_mut() {
            channel.fill(self.value);
        }
    }
}

#[test]
fn a_node_is_made_once_and_again_only_if_it_has_become_another_one() {
    let made = Arc::new(AtomicUsize::new(0));
    let mut types = registry();
    for (name, times) in [("low", 0.25), ("high", 1.0)] {
        let made = Arc::clone(&made);
        types
            .insert(Constant { name, times, made })
            .expect("an unused name");
    }
    let session = Session::new(rate());
    let constant = |name: &str, size| NodeSpec::new(name).with_setting(SIZE, Ratio(size));
    let id = NodeId::new(1);
    let resize = |size| {
        let settings = constant("", size).settings;
        [Change::ChangeSettings { id, settings }]
    };
    let changes = Edit::new([
        add(1, constant("low", 1.0)),
        add(3, constant("low", 0.0)),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 2)),
    ]);
    let mut graph = Graph::default();
    let applied = changes.apply(&mut graph, &types, &session);
    applied.expect("they make sense");
    let core = Core::<f32>::new(session, types);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut device = Device::new(1000.0);
    let count = || made.swap(0, Ordering::Relaxed);
    assert_eq!(count(), 2);

    // Nothing has changed between preparing and sending.
    send(&mut control, When::Now, resize(0.5));
    assert_eq!(count(), 1);
    device.play(&mut audio, 1000);
    assert_eq!(device.of(SINK)[999], 0.125);

    // The first edit makes a node of another type, with other settings than the graph had.
    let cleared = prepare(&mut control, [clear(1)]);
    assert_eq!(count(), 1);
    send(&mut control, When::Now, resize(0.8));
    assert_eq!(count(), 1);
    control.send_edit(cleared, When::Now).expect("it fits");
    assert_eq!(count(), 1);
    device.play(&mut audio, 2000);
    assert_eq!(device.of(SINK)[1999], 0.2);

    let cleared = prepare(&mut control, [clear(1)]);
    send(
        &mut control,
        When::Now,
        [replace(id, constant("high", 0.8))],
    );
    assert_eq!(count(), 2);
    control.send_edit(cleared, When::Now).expect("it fits");
    assert_eq!(count(), 1);
    device.play(&mut audio, 3000);
    assert_eq!(device.of(SINK)[2999], 0.8);
}

#[test]
fn a_prepared_node_is_only_used_if_its_layouts_still_fit() {
    let made = Arc::new(AtomicUsize::new(0));
    let mut types = registry();
    let (name, times) = ("constant", 1.0);
    let counted = Arc::clone(&made);
    types
        .insert(Constant {
            name,
            times,
            made: counted,
        })
        .expect("an unused name");
    let listens = Edge::new((SOURCE, OUT), (NodeId::new(3), SIDECHAIN));
    let changes = Edit::new([
        add(1, mono(source::NAME)),
        node(3, name),
        add(2, mono(sink::NAME)),
        edge(10, way(3, 2)),
        edge(11, listens),
    ]);
    let (mut graph, session) = (Graph::default(), Session::new(rate()));
    let applied = changes.apply(&mut graph, &types, &session);
    applied.expect("they make sense");
    let (mut control, _audio) = Core::new(session, types)
        .start(&graph)
        .expect("it is right");
    let count = || made.swap(0, Ordering::Relaxed);
    assert_eq!(count(), 1);

    let early = [(); 3].map(|()| prepare(&mut control, [clear(3)]));
    assert_eq!(count(), 3);
    let [first, second, third] = early;
    // The second one was prepared for another graph, but its node is the same in this one.
    control.send_edit(first, When::Now).expect("it fits");
    control.send_edit(second, When::Now).expect("it fits");
    assert_eq!(count(), 0);
    // This edit does not name the node.
    let wider = prepare(&mut control, [replace(SOURCE, NodeSpec::new(source::NAME))]);
    assert_eq!(wider.renewed(), [NodeId::new(3)]);
    control.send_edit(wider, When::Now).expect("it fits");
    assert_eq!(count(), 1);
    control.send_edit(third, When::Now).expect("it fits");
    assert_eq!(count(), 1);
}

#[test]
fn a_graph_that_brings_no_layouts_gets_them_at_the_start() {
    let mut graph = graph([
        add(1, mono(source::NAME)),
        node(3, "level"),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 2)),
    ]);
    for spec in graph.nodes.values_mut() {
        spec.layouts = None;
    }
    let (mut control, _audio) = core().start(&graph).expect("a right graph");
    let edit = prepare(&mut control, [node(4, "level")]);
    // Otherwise all that plays would be exchanged by the first edit.
    assert_eq!(edit.renewed(), []);
}

#[test]
fn the_answer_says_what_an_edit_did_in_the_end() {
    let mut graph = graph([
        add(1, mono(source::NAME)),
        node(3, "level"),
        node(2, sink::NAME),
        edge(10, way(1, 3)),
        edge(11, way(3, 2)),
    ]);
    let (mut control, _audio) = core().start(&graph).expect("a right graph");
    let wider = [replace(SOURCE, NodeSpec::new(source::NAME))];
    let prepared = prepare(&mut control, wider.clone());
    assert_eq!(prepared.renewed(), [NodeId::new(3)]);

    let longer = [node(4, "level"), edge(12, way(3, 4))];
    let first = prepare(&mut control, longer.clone());
    let first = control.send_edit(first, When::Now).expect("room");
    apply(longer, &mut graph);
    assert_eq!((&*first.graph, &first.renewed), (&graph, &Vec::new()));

    let second = control.send_edit(prepared, When::Now).expect("room");
    apply(wider, &mut graph);
    let both = vec![NodeId::new(3), NodeId::new(4)];
    assert_eq!((&*second.graph, second.renewed), (&graph, both));
    assert!(second.number > first.number);
}

#[test]
fn an_edit_names_the_nodes_that_it_exchanges_in_order_also_those_in_groups() {
    let mut inside = Graph::default();
    inside.nodes.insert(NodeId::new(9), NodeSpec::new("level"));
    let group = Group {
        graph: inside,
        ..Group::default()
    };
    let (id, parent) = (GroupId::new(20), None);
    let graph = graph([
        add(3, mono(source::NAME)),
        node(4, "level"),
        Change::AddGroup { id, group, parent },
        node(5, sink::NAME),
        edge(30, way(3, 9)),
        edge(31, way(9, 4)),
        edge(32, way(4, 5)),
    ]);
    let (mut control, _audio) = core().start(&graph).expect("it makes sense");
    let id = NodeId::new(3);
    let settings = NodeSpec::new(source::NAME).settings;
    let wider = prepare(&mut control, [Change::ChangeSettings { id, settings }]);
    assert_eq!(wider.renewed(), [4, 9].map(NodeId::new));
}

#[test]
fn nobody_hears_that_nodes_get_a_larger_layout() {
    let graph = graph([
        add(1, mono(source::NAME)),
        node(3, "mix"),
        node(4, "level"),
        node(2, sink::NAME),
        edge(10, into_mix(1, 3, 0)),
        edge(11, way(3, 4)),
        edge(12, way(4, 2)),
    ]);
    let play = |changes: Vec<Change>| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let level = NodeId::new(4);
        let sent = control.send_value(level, LEVEL, at(100), Ratio(0.25));
        sent.expect("room");
        let is_empty = changes.is_empty();
        let edit = prepare(&mut control, changes);
        let expected = [NodeId::new(3), level];
        assert_eq!(edit.renewed(), if is_empty { &[] } else { &expected[..] });
        control.send_edit(edit, at(1000)).expect("there is room");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 2000);
        device
    };
    // An instrument in stereo that plays nothing.
    let wider = play(vec![node(5, "tone"), edge(13, into_mix(5, 3, 1))]);
    let steady = play(Vec::new());
    let both = wider.of(SINK).iter().zip(steady.of(SINK));
    for (place, (heard, expected)) in both.enumerate() {
        assert!((heard - expected).abs() < 1e-6, "{heard} at {place}");
    }
}

/// From an output for notes to one number of an input.
fn notes(from: u64, output: Key<NoteOutput>, to: u64, number: u32) -> Edge {
    Edge::new(
        (NodeId::new(from), output),
        (NodeId::new(to), QUIET.at(number)),
    )
}

#[test]
fn there_is_room_for_all_notes_that_can_come_in_one_step() {
    const VOICE: u64 = 3;
    const FIRST: u64 = 100;
    const OTHER: u64 = 99;
    let mut changes = vec![add(2, mono(sink::NAME)), add(VOICE, mono("tone"))];
    changes.extend([edge(4, way(VOICE, 2)), node(FIRST, "harmony")]);
    for number in 1..=12 {
        let id = FIRST + u64::from(number);
        let from_first = Edge::new((NodeId::new(FIRST), NOTES_OUT), (NodeId::new(id), NOTES));
        changes.extend([node(id, "harmony"), edge(id + 100, from_first)]);
        changes.push(edge(id + 200, notes(id, NOTES_OUT, VOICE, number)));
    }
    let graph = graph(changes);
    let mut with_other = graph.clone();
    apply([node(OTHER, "harmony")], &mut with_other);
    // The device counts what is allocated.
    let mut device = Device::new(1000.0);
    let session = Session::new(rate()).with_note_events(2);
    let core = || Core::<f32>::new(session.clone(), types()).with_queue_size(8);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    // Each output gives as much as it can, and the end of all.
    for action in [start(1, 60.0), end(1)] {
        let sent = control.send_note(NodeId::new(FIRST), at(10), action);
        sent.expect("room");
    }
    device.play(&mut audio, 32);
    let dropped = control.take_conditions();
    assert_eq!(dropped.len(), 13, "{dropped:?}");

    // Within one step, others take the places of all edges and give as much.
    let session = Session::new(rate()).with_note_events(1);
    let core = || Core::<f32>::new(session.clone(), types()).with_queue_size(8);
    let (mut control, mut audio) = core().start(&with_other).expect("a right graph");
    for (id, time) in [(FIRST, 325), (OTHER, 345)] {
        for note in 1..=2 {
            let sent = control.send_note(NodeId::new(id), at(time), start(note, 60.0));
            sent.expect("room");
        }
    }
    for note in 0..3 {
        let sent = control.send_note(NodeId::new(VOICE), at(325), start(note, 60.0));
        sent.expect("room");
    }
    let others = (1..=12).map(|number| {
        let id = FIRST + u64::from(number) + 200;
        lead(id, notes(OTHER, NOTES_OUT, VOICE, number))
    });
    send(&mut control, at(340), others.collect::<Vec<_>>());
    Device::new(1000.0).play(&mut audio, 400);

    // Edges that go end their notes, in the same step in which many notes were sent.
    let ids: Vec<_> = (1..=12)
        .map(|number| EdgeId::new(FIRST + number + 200))
        .collect();
    for each in [12, 6] {
        let cuts = ids.chunks(each);
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let mut device = Device::new(1000.0);
        for note in 0..8 - cuts.len() as u64 {
            let sent = control.send_note(NodeId::new(VOICE), at(330), start(note, 60.0));
            sent.expect("room");
        }
        for cut in cuts {
            let gone = cut.iter().map(|&id| Change::RemoveEdge { id });
            send(&mut control, at(320), gone.collect::<Vec<_>>());
        }
        device.play(&mut audio, 400);
        assert!(device.of(SINK)[340..].iter().any(|sample| *sample != 0.0));
    }
}

#[test]
fn notes_end_with_the_edge_that_brought_them() {
    let graph = graph([
        add(2, mono(sink::NAME)),
        node(3, "harmony"),
        add(4, mono("tone")),
        edge(5, notes(3, NOTES_OUT, 4, 1)),
        edge(6, way(4, 2)),
    ]);
    let play = |changes: Vec<Change>| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let mut device = Device::new(1000.0);
        let sent = control.send_note(NodeId::new(3), at(400), start(1, 60.0));
        sent.expect("room");
        send(&mut control, at(640), changes);
        device.play(&mut audio, 1500);
        device.of(SINK)[1000..].to_vec()
    };
    let is_silent = |sound: Vec<f32>| sound.iter().all(|sample| *sample == 0.0);
    assert!(!is_silent(play(vec![])));
    let id = EdgeId::new(5);
    assert!(is_silent(play(vec![Change::RemoveEdge { id }])));
    // Another edge ends them as well, although the same notes could come through it.
    let other = lead(5, notes(3, SECONDS, 4, 1));
    assert!(is_silent(play(vec![other])));
}

/// Two nodes that hand on notes, and an instrument that hears the first of them.
fn two_senders() -> Graph {
    graph([
        add(2, mono(sink::NAME)),
        node(3, "harmony"),
        node(5, "harmony"),
        add(4, mono("tone")),
        edge(6, way(4, 2)),
        edge(7, notes(3, NOTES_OUT, 4, 1)),
    ])
}

/// Plays with notes that are sent to nodes at times.
fn play_notes(
    graph: &Graph,
    edits: &[(usize, Vec<Change>)],
    notes: &[(u64, usize, NoteAction)],
) -> Vec<f32> {
    let (mut control, mut audio) = core().start(graph).expect("a right graph");
    for (time, changes) in edits {
        send(&mut control, at(*time), changes.clone());
    }
    for (node, time, action) in notes {
        let sent = control.send_note(NodeId::new(*node), at(*time), *action);
        sent.expect("it is there");
    }
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 1500);
    device.of(SINK).to_vec()
}

#[test]
fn notes_go_the_old_way_until_the_sample_of_an_edit_and_the_new_one_from_then_on() {
    let to = |from| vec![lead(7, notes(from, NOTES_OUT, 4, 1))];
    let all = NoteAction::AllEnd;
    // Three edits, of which two lie in one control step.
    let edits = [(1000, to(5)), (1010, to(3)), (1040, to(5))];
    let sent = [
        // Before, at the last sample, and then too late for this edge.
        (3, 700, start(1, 50.0)),
        (3, 999, start(2, 60.0)),
        (3, 1000, start(3, 70.0)),
        // Too early for the other one, just in time, and too late.
        (5, 999, start(4, 80.0)),
        (5, 1000, start(5, 90.0)),
        (5, 1010, start(6, 100.0)),
        (3, 1010, start(7, 40.0)),
        (3, 1039, start(8, 45.0)),
        (5, 1040, start(9, 55.0)),
        (5, 1200, start(10, 65.0)),
    ];
    let heard = [
        (3, 700, start(1, 50.0)),
        (3, 999, start(2, 60.0)),
        (3, 1000, all),
        (3, 1000, start(5, 90.0)),
        (3, 1010, all),
        (3, 1010, start(7, 40.0)),
        (3, 1039, start(8, 45.0)),
        (3, 1040, all),
        (3, 1040, start(9, 55.0)),
        (3, 1200, start(10, 65.0)),
    ];
    let graph = two_senders();
    assert_eq!(
        differing(
            &play_notes(&graph, &edits, &sent),
            &play_notes(&graph, &[], &heard)
        ),
        []
    );
}

#[test]
fn an_edge_that_comes_ends_no_notes_where_there_was_none() {
    // The node between them hands on whatever it hears, without where that came from.
    let way = || Edge::new((NodeId::new(3), NOTES_OUT), (NodeId::new(5), NOTES));
    let first = edge(8, way());
    let mut graph = two_senders();
    apply([first, lead(7, notes(5, NOTES_OUT, 4, 1))], &mut graph);
    let gone = Change::RemoveEdge { id: EdgeId::new(8) };
    let again = edge(9, way());
    let sent = [(5, 1200, start(1, 60.0))];
    // The application does not learn in between that the first edge is gone for good.
    let edits = [(700, vec![gone]), (1410, vec![again])];
    let without = play_notes(&graph, &edits[..1], &sent);
    assert!(without[1450..].iter().any(|sample| *sample != 0.0));
    assert_eq!(differing(&play_notes(&graph, &edits, &sent), &without), []);
}

#[test]
fn notes_end_with_their_edge_whatever_else_changes_in_that_step() {
    let mut start_with = two_senders();
    let effects = [
        node(10, "level"),
        node(11, "level"),
        add(12, mono(sink::NAME)),
        edge(13, way(10, 11)),
        edge(14, way(11, 12)),
    ];
    apply(effects, &mut start_with);
    // The effects change places, so that others come in the same step.
    let gone = Change::RemoveEdge { id: EdgeId::new(7) };
    let swap = vec![gone, lead(13, way(11, 10)), lead(14, way(10, 12))];
    let play = |after: Option<Change>| {
        let (mut control, mut audio) = core().start(&start_with).expect("a right graph");
        let mut device = Device::new(1000.0);
        let sent = control.send_note(NodeId::new(3), at(100), start(1, 60.0));
        sent.expect("it is there");
        device.play(&mut audio, FADE - 1);
        send(&mut control, at(512), swap.clone());
        // Before the next edit, the control side learns that the fades of the start are over.
        device.play(&mut audio, 512);
        after.map(|change| send(&mut control, at(516), [change]));
        device.play(&mut audio, 2000);
        device.of(SINK).to_vec()
    };
    let ended = play(None);
    assert_eq!(differing(&play(Some(node(20, "level"))), &ended), []);
    assert!(ended[400..500].iter().any(|sample| *sample != 0.0));
    assert_eq!(ended[1900..], [0.0; 100]);
}

#[test]
fn an_instrument_that_goes_hears_no_note_from_then_on() {
    let other = || add(4, mono("tone"));
    let graph = two_senders();
    let gone = [(1010, vec![remove(4), other()])];
    let play = |notes: &[(u64, usize, NoteAction)]| play_notes(&graph, &gone, notes);
    // What sounds in it fades out with it.
    let sounding = [(3, 1009, start(1, 60.0))];
    let both = [sounding[0], (3, 1010, start(2, 64.0))];
    assert_eq!(differing(&play(&sounding), &play(&both)), []);
    let heard = differing(&play(&sounding), &play(&[]));
    assert_eq!(heard.first(), Some(&1009));
    assert!(heard.last().is_some_and(|last| *last > 1300));
    // Also if another edit at the same time leads its edge elsewhere.
    let moved = (1010, vec![lead(7, notes(5, NOTES_OUT, 4, 1))]);
    let edits = [moved, gone[0].clone()];
    let moved = play_notes(&graph, &edits, &sounding);
    assert_eq!(differing(&moved, &play(&sounding)), []);
}

/// From one node for notes to another.
fn hands_on(from: u64, to: u64) -> Edge {
    let from = (NodeId::new(from), NOTES_OUT);
    Edge::new(from, (NodeId::new(to), NOTES))
}

#[test]
fn an_edit_by_which_nodes_for_notes_change_places_keeps_its_time() {
    let mut graph = two_senders();
    apply([edge(8, hands_on(5, 3))], &mut graph);
    let swap = vec![lead(8, hands_on(3, 5)), lead(7, notes(5, NOTES_OUT, 4, 1))];
    let quieter = || vec![lead(6, way(4, 2).with_gain(Ratio(0.5)))];
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    for (time, changes) in [(970, quieter()), (980, swap), (985, quieter())] {
        send(&mut control, at(time), changes);
    }
    Device::new(1000.0).play(&mut audio, 1200);
    let told = of_edits(control.take_conditions()).into_iter();
    let applied = told.filter(|(what, ..)| *what == "applied");
    let applied: Vec<_> = applied.map(|(.., at)| at).collect();
    assert_eq!(applied, [970, 980, 985]);
}

#[test]
fn no_note_is_lost_where_nodes_for_notes_are_exchanged_and_change_places() {
    let mut before = two_senders();
    apply([edge(8, hands_on(5, 3))], &mut before);
    let swap = vec![lead(8, hands_on(3, 5)), lead(7, notes(5, NOTES_OUT, 4, 1))];
    let mut after = before.clone();
    apply(swap.clone(), &mut after);
    for swapped in [416, 430, 447] {
        // Right before that, one of them is replaced.
        for replaced in [8, 400, 416, swapped] {
            let again = vec![replace(NodeId::new(3), NodeSpec::new("harmony"))];
            let edits = [(replaced, again), (swapped, swap.clone())];
            // Those from then on sound as if it had always been so, whichever node hears them.
            for node in [3, 5] {
                for time in [swapped, swapped + 1, 448, 505, 900] {
                    let sent = [(node, time, start(1, 60.0)), (node, 1300, end(1))];
                    let expected = play_notes(&after, &[], &sent);
                    assert!(
                        expected[time + 40..1200]
                            .iter()
                            .any(|sample| *sample != 0.0)
                    );
                    let heard = play_notes(&before, &edits, &sent);
                    let place = format!("{node} at {time}, {replaced} and {swapped}");
                    let differs = differing(&heard, &expected);
                    assert_eq!(differs.first(), None, "{place}");
                }
            }
            // One from before that sounds up to there.
            for time in [replaced.max(200).min(swapped - 1), swapped - 1] {
                let sent = [(5, time, start(1, 60.0))];
                let until = [sent[0], (5, swapped, end(1))];
                let expected = play_notes(&before, &edits[..1], &until);
                let heard = play_notes(&before, &edits, &sent);
                assert_eq!(differing(&heard, &expected), [], "at {time}");
            }
        }
    }
}

#[test]
fn the_end_of_all_notes_leaves_alone_only_what_comes_after_it_from_the_same_place() {
    let graph = two_senders();
    let all = (3, 500, NoteAction::AllEnd);
    let note = (3, 500, start(1, 60.0));
    let play = |sent: &[_]| play_notes(&graph, &[], sent);
    let after = play(&[note, all]);
    assert_eq!(differing(&after, &play(&[note, (3, 500, end(1))])), []);
    let before = play(&[all, note]);
    assert_eq!(differing(&before, &play(&[note])), []);
    assert_ne!(differing(&before, &after), []);
}

#[test]
fn an_edit_says_which_nodes_it_exchanges_because_places_change() {
    let gone = |id| Change::RemoveEdge {
        id: EdgeId::new(id),
    };
    // Notes go from 3 to 5 and on to 9, which also hands them to the instrument.
    let mut graph = two_senders();
    let chain = [
        node(9, "harmony"),
        edge(20, hands_on(3, 5)),
        edge(21, hands_on(5, 9)),
        lead(7, notes(9, NOTES_OUT, 4, 1)),
    ];
    apply(chain, &mut graph);
    let renewed = |edits: &[(usize, Vec<Change>)]| {
        let (mut control, _audio) = core().start(&graph).expect("a right graph");
        let mut renewed = Vec::new();
        for (time, changes) in edits {
            let edit = prepare(&mut control, changes.clone());
            let known = edit.renewed().to_vec();
            let sent = control.send_edit(edit, at(*time)).expect("room");
            assert_eq!(sent.at, at(*time));
            renewed = [known, sent.renewed]
                .map(|nodes| nodes.into_iter().map(NodeId::get).collect::<Vec<_>>())
                .into();
        }
        renewed
    };
    let back = |from, to| vec![edge(22, hands_on(from, to))];
    let reversed = |id, from, to| vec![gone(id), edge(22, hands_on(from, to))];
    // The first one on the loop stays.
    assert_eq!(renewed(&[(980, reversed(20, 5, 3))]), [[5], [5]]);
    assert_eq!(renewed(&[(980, reversed(20, 9, 3))]), [[5, 9], [5, 9]]);
    // An edit before it in the same step has taken the edge away, right then or for good.
    let cut = |time| (time, vec![gone(20)]);
    assert_eq!(renewed(&[cut(970), (980, back(5, 3))]), [vec![], vec![5]]);
    for time in [960, 900] {
        let none: [Vec<u64>; 2] = Default::default();
        assert_eq!(renewed(&[cut(time), (980, back(5, 3))]), none);
    }
    // One that comes and goes at the same moment counts itself, as the second of these edits can come
    // late.
    let come_and_go = [
        cut(900),
        (980, vec![edge(23, hands_on(3, 5))]),
        (980, vec![gone(23), edge(22, hands_on(5, 3))]),
    ];
    assert_eq!(renewed(&come_and_go), [[5], [5]]);
}

/// The nodes that an edit of a graph exchanges without naming them, before it is sent and after.
fn exchanged(graph: &Graph, changes: impl Into<Vec<Change>>) -> [Vec<u64>; 2] {
    let (mut control, _audio) = core().start(graph).expect("a right graph");
    let edit = prepare(&mut control, changes);
    let known = edit.renewed().to_vec();
    let sent = control.send_edit(edit, at(980)).expect("room");
    [known, sent.renewed].map(|nodes| nodes.into_iter().map(NodeId::get).collect())
}

#[test]
fn every_instrument_stays_whose_own_loop_has_nothing_else_that_stays() {
    // Three of them go into a mix, and one hands its notes to another.
    let follows = |id, to| {
        let pitch = Target::parameter(NodeId::new(to), PITCH, CvAction::Moves);
        let edge = Edge::new((NodeId::new(8), CV_OUT), pitch);
        self::edge(id, edge.with_gain(Semitones(0.0)))
    };
    let before = graph([
        add(1, mono(source::NAME)),
        add(2, mono(sink::NAME)),
        add(3, mono("tone")),
        add(4, mono("tone")),
        add(5, mono("tone")),
        node(7, "mix"),
        node(8, "follower"),
        edge(10, into_mix(3, 7, 0)),
        edge(11, into_mix(4, 7, 1)),
        edge(12, into_mix(5, 7, 2)),
        edge(13, way(7, 8)),
        edge(14, way(7, 2)),
    ]);
    // The level of the mix has done nothing, and that of the source now moves all of them.
    let changes = [
        lead(13, way(1, 8)),
        follows(15, 3),
        follows(16, 4),
        follows(17, 5),
    ];
    assert_eq!(exchanged(&before, changes), [[7, 8], [7, 8]]);
}

#[test]
fn an_instrument_to_which_sound_leads_until_the_edit_does_not_stay() {
    let before = graph([
        add(1, mono(source::NAME)),
        add(2, mono(sink::NAME)),
        add(3, mono("tone")),
        node(4, "level"),
        node(5, "level"),
        edge(10, way(1, 4)),
        edge(11, way(4, 5)),
        edge(
            12,
            Edge::new((NodeId::new(5), OUT), (NodeId::new(3), SIDECHAIN)),
        ),
        edge(13, way(3, 2)),
    ]);
    let gone = Change::RemoveEdge {
        id: EdgeId::new(12),
    };
    let changes = [gone, lead(10, way(3, 4)), lead(13, way(5, 2))];
    assert_eq!(exchanged(&before, changes), [[3, 4, 5], [3, 4, 5]]);
}

/// Gives 1 for each sample, and adds up what all sinks give in their first channel.
struct Flat {
    first: usize,
    taken: Vec<f32>,
}

impl AudioIo<f32> for Flat {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        sound.channels_mut().for_each(|channel| channel.fill(1.0));
        sound.frames()
    }

    fn write(&mut self, _: NodeId, first: usize, sound: Audio<'_, f32>) {
        let channel = sound.channel(0).expect("a sink has sound");
        for (sum, sample) in self.taken[self.first + first..].iter_mut().zip(channel) {
            *sum += sample;
        }
    }
}

#[test]
fn a_sound_keeps_its_level_whatever_is_exchanged_along_its_way() {
    const TIME: usize = 1610;
    let stereo = |name: &str| NodeSpec::new(name).with_setting(LAYOUT, Layout::stereo());
    let group = || Group {
        graph: graph([
            node(21, "level"),
            node(22, "mix"),
            edge(23, into_mix(21, 22, 0)),
        ]),
        inputs: [("in".into(), End::new(NodeId::new(21), IN.name()))].into(),
        outputs: [("out".into(), End::new(NodeId::new(22), OUT.name()))].into(),
        ..Group::default()
    };
    let id = GroupId::new(20);
    let start = graph([
        add(1, stereo(source::NAME)),
        node(3, "level"),
        Change::AddGroup {
            id,
            group: group(),
            parent: None,
        },
        add(2, stereo(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, Edge::new((NodeId::new(3), OUT), (id, IN))),
        edge(12, Edge::new((id, OUT), (SINK, IN))),
    ]);
    let source = || replace(SOURCE, stereo(source::NAME));
    let again = |id| replace(NodeId::new(id), NodeSpec::new("level"));
    let large = |id, name: &str| {
        let layout = Layout::surround_5_1();
        replace(id, NodeSpec::new(name).with_setting(LAYOUT, layout))
    };
    let groups = || Change::ReplaceGroup { id, group: group() };
    let cases = [
        vec![again(3)],
        vec![source(), again(3)],
        vec![again(3), groups()],
        vec![source(), again(3), groups()],
        // All between them gets another layout as well.
        vec![large(SOURCE, source::NAME), large(SINK, sink::NAME)],
        // A sink beside the old one, together with all that leads there.
        vec![source(), again(3), groups(), large(SINK, sink::NAME)],
        vec![
            remove(2),
            add(30, stereo(sink::NAME)),
            edge(31, Edge::new((id, OUT), (NodeId::new(30), IN))),
        ],
        vec![
            remove(1),
            remove(3),
            Change::RemoveGroup { id },
            remove(2),
            add(41, stereo(source::NAME)),
            node(43, "level"),
            add(42, stereo(sink::NAME)),
            edge(44, way(41, 43)),
            edge(45, way(43, 42)),
        ],
    ];
    for (place, changes) in cases.into_iter().enumerate() {
        let (mut control, mut audio) = core().start(&start).expect("a right graph");
        send(&mut control, at(TIME), changes);
        let mut flat = Flat {
            first: 0,
            taken: vec![0.0; 3000],
        };
        for _ in 0..30 {
            audio.compute(100, &mut flat);
            flat.first += 100;
        }
        for (at, sample) in flat.taken.iter().enumerate().skip(LATENCY + FADE) {
            assert!(
                (sample - 1.0).abs() < 1e-6,
                "{sample} at {at} in case {place}"
            );
        }
    }
}

#[test]
fn sound_keeps_its_level_while_effects_change_places() {
    let level = || NodeSpec::new("level").with_value(LEVEL, Ratio(1.0));
    let start = graph(two_effects(level(), level()));
    // On the first sample of a control step, on its last one and in between.
    for time in [1600, 1610, 1631] {
        let swap = [
            lead(10, way(1, 4)),
            lead(11, way(4, 3)),
            lead(12, way(3, 2)),
        ];
        let (mut control, mut audio) = core().start(&start).expect("a right graph");
        send(&mut control, at(time), swap);
        let mut flat = Flat {
            first: 0,
            taken: vec![0.0; 3000],
        };
        audio.compute(3000, &mut flat);
        for (at, sample) in flat.taken.iter().enumerate().skip(LATENCY + FADE) {
            assert!((sample - 1.0).abs() < 1e-6, "{sample} at {at}, not {time}");
        }
    }
}

#[test]
fn a_source_is_there_to_the_end_of_its_fade_while_effects_change_places() {
    let source = |layout| NodeSpec::new(source::NAME).with_setting(LAYOUT, layout);
    let stereo = || NodeSpec::new(sink::NAME).with_setting(LAYOUT, Layout::stereo());
    // The hum and its effects have nothing to do with the source. But they are computed before the
    // last sink, and could write over the source if that were not needed any more.
    let start = graph([
        add(1, source(Layout::mono())),
        add(2, stereo()),
        node(3, "hum"),
        node(4, "level"),
        node(5, "level"),
        add(6, mono(sink::NAME)),
        add(7, stereo()),
        edge(10, way(1, 2)),
        edge(11, way(3, 4)),
        edge(12, way(4, 5)),
        edge(13, way(5, 6)),
        edge(14, way(1, 7).with_gain(Ratio(0.5))),
    ]);
    let changes = [
        replace(SOURCE, source(Layout::stereo())),
        lead(11, way(3, 5)),
        lead(12, way(5, 4)),
        lead(13, way(4, 6)),
    ];
    // Also in the middle of a control step, as its fade then ends in one in which others go on.
    for time in [1600, 1601, 1610, 1631] {
        let play = |changes: &[Change]| {
            let device = play_with(&start, 3000, vec![(time, changes.to_vec())]);
            device.of(NodeId::new(7)).to_vec()
        };
        assert_eq!(differing(&play(&changes), &play(&changes[..1])), []);
    }
}

#[test]
fn a_fade_has_a_whole_number_of_samples_at_every_rate_and_begins_at_its_own() {
    // The last two have no whole number in 10 ms.
    for (hz, length) in [
        (48_000, 480),
        (8000, 80),
        (96_000, 960),
        (44_100, 441),
        (11_025, 111),
    ] {
        let start = graph([
            add(1, mono(source::NAME)),
            add(2, mono(sink::NAME)),
            edge(10, way(1, 2)),
        ]);
        for begin in [2000, 2001, 2015, 2047] {
            let rate = SampleRate::new(hz).expect("a valid rate");
            let session = Session::new(rate);
            let latency = session.step().samples();
            let core = Core::<f64>::new(session, registry());
            let (mut control, mut audio) = core.start(&start).expect("a right graph");
            let edit = control.preparer().expect("nothing is withdrawn");
            let edit = edit.prepare(Edit::new([lead(10, way(1, 2).with_gain(Ratio(0.25)))]));
            let time = Flicks::from_sample(begin as u64, rate);
            let sent = control.send_edit(edit.expect("a right edit"), time);
            sent.expect("there is room");
            let mut ones = Ones(Vec::new());
            audio.compute(4000, &mut ones);
            for (at, sample) in ones.0.iter().enumerate().skip(1500) {
                let done = (at + 1).saturating_sub(begin + latency).min(length);
                let [done, length] = [done, length]
                    .map(|count| f64::from(u32::try_from(count).expect("a short time")));
                let x = done / length;
                let share = x * x * (3.0 - 2.0 * x);
                let expected = 1.0 - share + 0.25 * share;
                assert!(
                    (sample - expected).abs() < 1e-12,
                    "{sample} and not {expected} at {at} of {begin}, {hz} Hz"
                );
            }
        }
    }
}

#[test]
fn a_value_goes_on_from_where_it_is_when_its_node_is_made_again() {
    let graph = graph([
        node(4, "gauge"),
        add(2, mono(sink::NAME)),
        edge(10, way(4, 2)),
    ]);
    let gauge = NodeId::new(4);
    let play = |edits: &[usize]| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        for time in edits {
            send(&mut control, at(*time), [clear(4)]);
        }
        // Two values before the edits, in the same control step and in the one before.
        for (time, value) in [(985, 300.0), (1000, 500.0)] {
            let sent = control.send_value(gauge, CUTOFF, at(time), Hertz(value));
            sent.expect("room");
        }
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 2000);
        device.of(SINK).to_vec()
    };
    let left = play(&[]);
    for edits in [&[1010][..], &[1005, 1010, 1020], &[1024]] {
        let made_again = play(edits);
        assert_eq!(differing(&made_again[..edits[0]], &left[..edits[0]]), []);
        for (at, (sample, left)) in made_again.iter().zip(&left).enumerate() {
            assert!((sample - left).abs() < 1e-3, "{sample}, not {left} at {at}");
        }
    }
}

#[test]
fn a_curve_goes_on_in_both_nodes_until_the_old_one_has_faded_out() {
    let graph = graph([
        node(4, "gauge"),
        add(2, mono(sink::NAME)),
        edge(10, way(4, 2)),
    ]);
    // The value rises by 5 with each sample.
    let up = Curve::new(
        at(900),
        [Point::new(at(2900), Hertz(10_100.0), Shape::Linear)],
    );
    let up = up.expect("a possible curve");
    let value = |sample: usize| {
        let since = u32::try_from(sample.saturating_sub(900)).expect("a short time");
        100.0 + 5.0 * f64::from(since)
    };
    for time in [992, 1010, 1023] {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let sent = control.send_curve(NodeId::new(4), CUTOFF, &up);
        sent.expect("room");
        send(&mut control, at(time), [clear(4)]);
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 1500);
        for (at, sample) in device.of(SINK).iter().enumerate().skip(992) {
            let (sample, expected) = (f64::from(*sample), value(at));
            assert!(
                (sample - expected).abs() < 0.1,
                "{sample} and not {expected} at {at} of {time}"
            );
        }
    }
}

#[test]
fn a_value_that_changes_only_its_unit_does_so_in_both_nodes() {
    let swing = NodeId::new(4);
    let graph = graph([
        add(
            4,
            NodeSpec::new("swing").with_value(TIME, Time::QuarterNotes(1.0)),
        ),
        node(2, sink::NAME),
        edge(10, way(4, 2)),
    ]);
    let play = |changes: Vec<Change>| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        send(&mut control, at(1610), changes);
        // Twice as long at the tempo of the start, although it is the same number.
        let sent = control.send_value(swing, TIME, at(1700), Time::Seconds(1.0));
        sent.expect("room");
        let mut device = Device::new(1000.0);
        device.play(&mut audio, 2500);
        device
    };
    let (once, both) = (play(vec![]), play(vec![clear(4)]));
    let (before, after) = (once.of(SINK)[1600], once.of(SINK)[2400]);
    assert!((after - before).abs() > 0.1, "from {before} to {after}");
    for (at, (both, once)) in both.of(SINK).iter().zip(once.of(SINK)).enumerate() {
        assert!((both - once).abs() < 1e-5, "{both} and not {once} at {at}");
    }
}

#[test]
fn how_a_loop_is_cut_does_not_depend_on_when_the_application_asks() {
    let way_out = |id| add(id, NodeSpec::new("level").with_value(LEVEL, Ratio(0.9)));
    let graph = graph([
        add(1, mono(source::NAME)),
        node(3, "damp"),
        node(4, "damp"),
        way_out(5),
        add(2, mono(sink::NAME)),
        edge(10, way(1, 3)),
        edge(11, way(3, 4)),
        edge(12, way(4, 5)),
        edge(13, way(5, 2)),
    ]);
    let play = |asks: bool| {
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        let mut device = Device::new(1000.0);
        let first = [lead(11, way(1, 4))];
        // Together with the edge that this one takes away, the first one had formed a loop. But
        // nothing is heard through it any more.
        let second = [lead(12, way(1, 5)), lead(10, way(5, 3))];
        send(&mut control, at(1100), first);
        if asks {
            device.play(&mut audio, 1640);
            assert_eq!(control.take_conditions().len(), 2);
        }
        send(&mut control, at(1702), second);
        device.play(&mut audio, 2800);
        device
    };
    let (told, untold) = (play(true), play(false));
    assert_eq!(differing(told.of(SINK), untold.of(SINK)), []);
}

#[test]
fn a_sink_in_another_layout_gives_its_sound_beside_the_old_one_while_they_fade() {
    /// The number of channels in each stretch.
    #[derive(Default)]
    struct Layouts(Vec<usize>);

    impl AudioIo<f32> for Layouts {
        fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
            self.0.push(sound.channels().len());
        }
    }

    let graph = graph([add(1, mono(sink::NAME)), add(2, mono(sink::NAME))]);
    let (mut control, mut audio) = core().start(&graph).expect("a right graph");
    let mut layouts = Layouts::default();
    // The place of a sink that is gone is free for the next one.
    send(&mut control, at(32), [remove(1)]);
    audio.compute(640, &mut layouts);
    let told = of_edits(control.take_conditions());
    assert_eq!(told, [("applied", 1, 32), ("over", 1, 0)]);
    let stereo = NodeSpec::new(sink::NAME).with_setting(LAYOUT, Layout::stereo());
    send(&mut control, When::Now, [replace(SINK, stereo)]);
    audio.compute(32, &mut layouts);
    layouts.0.clear();
    audio.compute(32, &mut layouts);
    // In any order.
    layouts.0.sort_unstable();
    assert_eq!(layouts.0, [1, 2]);
}

#[test]
fn as_many_edits_as_there_is_room_for_can_apply_before_the_application_asks() {
    // They leave a quarter of the room to messages.
    const MOST: u64 = 48;
    let core = core().with_queue_size(64);
    let (mut control, mut audio) = core.start(&studio()).expect("a right graph");
    for _ in 0..MOST {
        send(&mut control, When::Now, []);
    }
    let more = prepare(&mut control, []);
    assert_eq!(
        refused(&mut control, more, When::Now).1,
        EditErrorReason::Full
    );
    for _ in 0..16 {
        let sent = control.send_value(NodeId::new(4), LEVEL, When::Now, Ratio(1.0));
        sent.expect("room");
    }
    // What it withdraws has room beside them.
    for _ in 0..8 {
        control
            .withdraw(Selection::Everything, at(0))
            .expect("room");
    }
    Device::new(1000.0).play(&mut audio, 1000);
    let told = of_edits(control.take_conditions());
    assert_eq!(told.len(), 2 * 48);
}

#[test]
fn a_curve_that_is_withdrawn_gives_its_room_back_when_it_stops() {
    let core = core().with_queue_size(1);
    let (mut control, mut audio) = core.start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let points = [Point::new(at(90_000), Ratio(1.0), Shape::Linear)];
    let long = Curve::new(at(0), points).expect("a possible curve");
    let effect = NodeId::new(4);
    control.send_curve(effect, LEVEL, &long).expect("room");
    let sent = control.withdraw(Selection::Everything, at(640));
    sent.expect("room");
    device.play(&mut audio, 640);
    let full = control.send_curve(effect, LEVEL, &long);
    assert_eq!(full, Err(SendError::Full));
    device.play(&mut audio, 672);
    control.send_curve(effect, LEVEL, &long).expect("room");
}

#[test]
fn a_curve_that_goes_with_its_node_gives_its_room_back() {
    let core = core().with_queue_size(2);
    let (mut control, mut audio) = core.start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    let effect = NodeId::new(4);
    let points = [Point::new(at(90_000), Ratio(1.0), Shape::Linear)];
    let long = Curve::new(at(0), points).expect("a possible curve");
    for _ in 0..3 {
        control.send_curve(effect, LEVEL, &long).expect("room");
        device.play(&mut audio, device.first + 64);
        let again = [replace(effect, NodeSpec::new("level"))];
        send(&mut control, When::Now, again);
        let refused = control.send_curve(effect, LEVEL, &long);
        assert_eq!(refused, Err(SendError::Full));
        device.play(&mut audio, device.first + 1100);
    }
    for _ in 0..2 {
        control.send_curve(effect, LEVEL, &long).expect("room");
    }
}

#[test]
fn a_curve_that_goes_with_an_edge_for_notes_gives_its_room_back() {
    let graph = graph([
        add(2, mono(sink::NAME)),
        node(3, "harmony"),
        add(4, mono("tone")),
        edge(10, way(4, 2)),
        edge(11, notes(3, NOTES_OUT, 4, 1)),
    ]);
    let core = core().with_queue_size(2);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 640);
    let points = [Point::new(at(90_000), Ratio(0.5), Shape::Linear)];
    let long = Curve::new(at(0), points).expect("a possible curve");
    let gain = EdgeId::new(11);
    control.send_gain_curve(gain, &long).expect("room");
    send(&mut control, at(960), [Change::RemoveEdge { id: gain }]);
    device.play(&mut audio, 2000);
    for _ in 0..2 {
        control
            .send_gain(EdgeId::new(10), at(9000), Ratio(0.5))
            .expect("room");
    }
}

#[test]
fn an_edit_that_comes_too_late_applies_also_after_one_with_a_later_time() {
    let (mut control, mut audio) = core().start(&studio()).expect("a right graph");
    let mut device = Device::new(1000.0);
    device.play(&mut audio, 640);
    send(&mut control, When::Now, [clear(3)]);
    device.play(&mut audio, 1280);
    // The one before has applied long ago, so nothing is out of order.
    let late = prepare(&mut control, [clear(3)]);
    let sent = control.send_edit(late, at(600));
    let sent = sent.map_err(|error| error.reason).expect("it may come");
    drop(control.take_conditions());
    device.play(&mut audio, 1920);
    let conditions = control.take_conditions();
    let applied = |told: &Condition| matches!(told, Condition::EditApplied { edit, .. } if *edit == sent.number);
    assert!(conditions.iter().any(applied), "{conditions:?}");
}

#[test]
fn an_instrument_keeps_its_attack_if_an_effect_has_just_come_behind_it() {
    let before = graph([
        add(2, mono(sink::NAME)),
        add(4, mono("tone")),
        edge(10, way(4, 2)),
    ]);
    // What is heard of the first note of an instrument that replaces another, which sounds.
    let note = |has_effect: bool| -> Vec<f32> {
        let [with, without] = [true, false].map(|has_note| {
            let (mut control, mut audio) = core().start(&before).expect("a right graph");
            let send_note = |control: &mut ControlSide<f32>, id, time, note| {
                let sent = control.send_note(NodeId::new(id), at(time), start(note, 60.0));
                sent.expect("room");
            };
            send_note(&mut control, 4, 100, 1);
            let into = if has_effect { 11 } else { 10 };
            if has_effect {
                let effect = [node(6, "level"), edge(11, way(4, 6)), lead(10, way(6, 2))];
                send(&mut control, at(704), effect);
            }
            let to = if has_effect { 6 } else { 2 };
            let other = [add(7, mono("tone")), lead(into, way(7, to)), remove(4)];
            send(&mut control, at(720), other);
            if has_note {
                send_note(&mut control, 7, 720, 2);
            }
            let mut device = Device::new(1000.0);
            device.play(&mut audio, 1600);
            device.of(SINK).to_vec()
        });
        with.iter().zip(&without).map(|(a, b)| a - b).collect()
    };
    let (through_effect, alone) = (note(true), note(false));
    let largest = *alone.iter().max_by(|a, b| a.total_cmp(b)).expect("sound");
    assert!(largest > 100.0);
    let mut both = through_effect.iter().zip(&alone);
    assert!(both.all(|(a, b)| (a - b).abs() < 1e-3 * largest));
}

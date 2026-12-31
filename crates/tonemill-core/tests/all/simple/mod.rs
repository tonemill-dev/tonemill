//! The simplest nodes that use everything that a stretch offers.
//!
//! What they compute follows from the clock and from what reaches them, sample by sample, so that a
//! test can compute the same without a graph.

use std::collections::VecDeque;

use tonemill_core::node::{
    Activity, AudioInput, AudioInputs, AudioOutput, Channels, Controls, CvInput, CvInputs,
    CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, NoteInput, NoteInputs,
    NoteOutput, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Reading, Values};
use tonemill_core::registry::Registry;
use tonemill_core::unit::{
    AnyQuantity, Hertz, Plain, QuarterNotes, Rate, Ratio, Seconds, Time, Unit,
};
use tonemill_core::{
    Flicks, Layout, Layouts, Note, NoteAction, NoteEvent, NoteId, Pitch, Sample, SampleRate,
    Transport, math,
};

/// All of them, each as this makes it.
macro_rules! all_types {
    ($made:path) => {{
        let mut types = Registry::new();
        types.insert($made(Level)).expect("a new name");
        types.insert($made(Leveler)).expect("a new name");
        types.insert($made(Mix)).expect("a new name");
        types.insert($made(Split)).expect("a new name");
        types.insert($made(Tone)).expect("a new name");
        types.insert($made(Harmony)).expect("a new name");
        types.insert($made(Beats)).expect("a new name");
        types.insert($made(Wave)).expect("a new name");
        types.insert($made(CvMix)).expect("a new name");
        types.insert($made(Follower)).expect("a new name");
        types.insert($made(ToAudio)).expect("a new name");
        types.insert($made(Swing)).expect("a new name");
        types.insert($made(Late)).expect("a new name");
        types.insert($made(Behind)).expect("a new name");
        types.insert($made(Strip)).expect("a new name");
        types.insert($made(Knob)).expect("a new name");
        types
    }};
}

pub(crate) fn registry<S: Sample>() -> Registry<S> {
    all_types!(std::convert::identity)
}

/// The same, but none of the nodes ever rests.
pub(crate) fn restless<S: Sample>() -> Registry<S> {
    all_types!(Restless)
}

pub(crate) const IN: Key<AudioInput> = Key::new("in");
pub(crate) const INS: Key<AudioInputs> = Key::new("ins");
pub(crate) const SIDECHAIN: Key<AudioInput> = Key::new("sidechain");
pub(crate) const OUT: Key<AudioOutput> = Key::new("out");
pub(crate) const SIDE: Key<AudioOutput> = Key::new("side");
/// How many cycles fit into a quarter note, or 0 without a length of a cycle.
pub(crate) const PACE: Key<AudioOutput> = Key::new("pace");
/// These carry what a setting says.
pub(crate) const CV: Key<CvInput<f64>> = Key::new("cv");
pub(crate) const CVS: Key<CvInputs<f64>> = Key::new("cvs");
pub(crate) const CV_OUT: Key<CvOutput<f64>> = Key::new("cv out");
pub(crate) const TURNED: Key<CvOutput<f64>> = Key::new("turned");
/// The same names where the unit is certain.
pub(crate) const PLAIN_CV: Key<CvInput<Plain>> = Key::new("cv");
pub(crate) const PLAIN_CV_OUT: Key<CvOutput<Plain>> = Key::new("cv out");
pub(crate) const NOTES: Key<NoteInput> = Key::new("notes");
pub(crate) const QUIET: Key<NoteInputs> = Key::new("quiet notes");
pub(crate) const NOTES_OUT: Key<NoteOutput> = Key::new("notes out");
pub(crate) const SECONDS: Key<NoteOutput> = Key::new("second notes");

/// Of a source, a sink and a [`Tone`].
pub(crate) const LAYOUT: Key<Layout> = Key::new("layout");
pub(crate) const SUPPORTS: Key<Supported> = Key::new("supports");
pub(crate) const CARRIES: Key<Carried> = Key::new("carries");
/// Of a [`Late`].
pub(crate) const BY: Key<By> = Key::new("by");

pub(crate) const LEVEL: Key<Ratio> = Key::new("level");
pub(crate) const WIDE: Key<bool> = Key::new("wide");
pub(crate) const PITCH: Key<Hertz> = Key::new("pitch");
pub(crate) const DEPTH: Key<Ratio> = Key::new("depth");
pub(crate) const HEIGHT: Key<Ratio> = Key::new("height");
pub(crate) const TIME: Key<Time> = Key::new("time");
pub(crate) const RATE: Key<Rate> = Key::new("rate");

/// What a CV signal carries, as a setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Carried {
    Plain,
    Semitones,
    Hertz,
    Octaves,
    Seconds,
    QuarterNotes,
}

impl Choice for Carried {
    const ALL: &'static [Self] = &[
        Self::Plain,
        Self::Semitones,
        Self::Hertz,
        Self::Octaves,
        Self::Seconds,
        Self::QuarterNotes,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Semitones => "semitones",
            Self::Hertz => "hertz",
            Self::Octaves => "octaves",
            Self::Seconds => "seconds",
            Self::QuarterNotes => "quarter notes",
        }
    }
}

impl Carried {
    pub(crate) const fn unit(self) -> Unit {
        match self {
            Self::Plain => Unit::Plain,
            Self::Semitones => Unit::Semitones,
            Self::Hertz => Unit::Hertz,
            Self::Octaves => Unit::Octaves,
            Self::Seconds => Unit::Seconds,
            Self::QuarterNotes => Unit::QuarterNotes,
        }
    }
}

/// Which layouts a node supports, as a setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Supported {
    Every,
    MonoAndStereo,
    Stereo,
    /// Everything but mono.
    FromStereo,
    /// 5.1 only.
    Large,
    MonoAndLarge,
}

impl Choice for Supported {
    const ALL: &'static [Self] = &[
        Self::Every,
        Self::MonoAndStereo,
        Self::Stereo,
        Self::FromStereo,
        Self::Large,
        Self::MonoAndLarge,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Every => "every",
            Self::MonoAndStereo => "mono and stereo",
            Self::Stereo => "stereo",
            Self::FromStereo => "from stereo",
            Self::Large => "large",
            Self::MonoAndLarge => "mono and large",
        }
    }
}

impl Supported {
    fn layouts(self) -> Layouts {
        let (mono, stereo) = (Layout::mono(), Layout::stereo());
        match self {
            Self::Every => Layouts::every(),
            Self::MonoAndStereo => Layouts::only([mono, stereo]),
            Self::Stereo => Layouts::only([stereo]),
            Self::FromStereo => Layouts::only([stereo]).and_every_surround(),
            Self::Large => Layouts::only([Layout::surround_5_1()]),
            Self::MonoAndLarge => Layouts::only([mono, Layout::surround_5_1()]),
        }
    }
}

/// By how many samples a node gives everything later, as a setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum By {
    One,
    Twenty,
    TwoSteps,
    Hundred,
    MoreThanAFade,
}

impl Choice for By {
    const ALL: &'static [Self] = &[
        Self::One,
        Self::Twenty,
        Self::TwoSteps,
        Self::Hundred,
        Self::MoreThanAFade,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::One => "1",
            Self::Twenty => "20",
            Self::TwoSteps => "64",
            Self::Hundred => "100",
            Self::MoreThanAFade => "530",
        }
    }
}

impl By {
    pub(crate) const fn samples(self) -> usize {
        match self {
            Self::One => 1,
            Self::Twenty => 20,
            Self::TwoSteps => 64,
            Self::Hundred => 100,
            Self::MoreThanAFade => 530,
        }
    }
}

fn supports() -> Result<Descriptions, NodeError> {
    let supports = Description::choice(SUPPORTS, "Supports", Supported::Every)?;
    Ok(Descriptions::settings([supports])?)
}

fn carries() -> Result<Descriptions, NodeError> {
    let carries = Description::choice(CARRIES, "Carries", Carried::Plain)?;
    Ok(Descriptions::settings([carries])?)
}

/// A ratio from -2 to 2 that begins at 1.
fn ratio(key: Key<Ratio>) -> Result<Description, NodeError> {
    Ok(Description::number(
        key,
        "What it does.",
        Ratio(-2.0)..=Ratio(2.0),
        Ratio(1.0),
    )?)
}

/// The way of a parameter or of CV through a stretch. No control step of the tests is longer.
fn line<S: Sample, Q: AnyQuantity>(stretch: &Stretch<'_, S>, reading: Reading<Q>) -> [S; 64] {
    let mut values = [S::ZERO; 64];
    assert!(stretch.frames() <= values.len());
    stretch.write_line(reading, &mut values);
    values
}

/// What a node has read. It reads again only when the core says that something may have moved.
struct Kept<T>(Option<T>);

impl<T: Copy> Kept<T> {
    fn read<S: Sample>(&mut self, controls: &Controls<'_, S>, read: impl FnOnce() -> T) -> T {
        if !controls.are_still() {
            self.0 = Some(read());
        }
        self.0.expect("nothing is still for a new node")
    }
}

/// Declares a node type whose nodes are made of its places, and of what they [keep](Kept), with names for
/// what the compiler does not need to be told each time.
macro_rules! node_type {
    (
        $(#[$doc:meta])*
        $name:ident as $text:literal, $settings:ty: $list:expr, $read:expr;
        $describe:expr;
        $running:ident { $($field:ident: $kind:ty = $key:expr,)* }
        $(keeps $kept:ty)?
    ) => {
        $(#[$doc])*
        pub(crate) struct $name;

        impl NodeType for $name {
            type Settings = $settings;

            fn name(&self) -> &'static str {
                $text
            }

            fn text(&self) -> &'static str {
                "Does what a test needs."
            }

            fn settings(&self) -> Result<Descriptions, NodeError> {
                $list
            }

            fn read(&self, settings: &Values) -> Result<$settings, NodeError> {
                let read: fn(&Values) -> Result<$settings, NodeError> = $read;
                read(settings)
            }

            fn describe(
                &self,
                settings: &$settings,
                _: &Session,
            ) -> Result<NodeDescription, NodeError> {
                let describe: fn($settings) -> Result<NodeDescription, NodeError> = $describe;
                describe(*settings)
            }
        }

        impl<S: Sample> MakeNode<S> for $name {
            fn make(&self, _: &$settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
                Ok($running { $($field: start.place($key)?,)* $(kept: Kept::<$kept>(None))? })
            }
        }

        struct $running {
            $($field: Place<$kind>,)*
            $(kept: Kept<$kept>,)?
        }
    };
}

node_type! {
    /// An effect: its input with a level.
    Level as "level", Supported: supports(), |settings| Ok(settings.get(SUPPORTS)?);
    |supported| {
        let description = NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
            .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode)
            .with_layouts(supported.layouts());
        Ok(description.with_parameters(Descriptions::parameters([ratio(LEVEL)?])?))
    };
    LevelNode { input: AudioInput = IN, output: AudioOutput = OUT, level: Ratio = LEVEL, }
    keeps Reading<Ratio>
}

impl<S: Sample> Node<S> for LevelNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let read = || stretch.parameter(self.level);
        let level = line(stretch, self.kept.read(&stretch.controls(), read));
        // It fills its output with zeros where a silent input could spare it that, which must make
        // no difference.
        for (output, input) in stretch
            .output(self.output)
            .channels_mut()
            .zip(input.channels())
        {
            for ((output, input), level) in output.iter_mut().zip(input).zip(level) {
                *output = level * *input;
            }
        }
    }
}

/// An effect that follows a level: the louder the sound was, the quieter it is.
pub(crate) struct Leveler;

impl NodeType for Leveler {
    type Settings = Supported;

    fn name(&self) -> &'static str {
        "leveler"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        supports()
    }

    fn read(&self, settings: &Values) -> Result<Supported, NodeError> {
        Ok(settings.get(SUPPORTS)?)
    }

    fn describe(&self, supported: &Supported, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
            .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode)
            .with_layouts(supported.layouts()))
    }
}

impl<S: Sample> MakeNode<S> for Leveler {
    fn make(&self, _: &Supported, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(LevelerNode {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            level: S::ZERO,
        })
    }
}

struct LevelerNode<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    level: S,
}

/// The gain of a [`Leveler`] after another sample, of which this is the loudest channel.
pub(crate) fn next_gain<S: Sample>(level: &mut S, loudest: S) -> S {
    *level = math::max(*level * S::from_f64(0.99), loudest);
    S::ONE / (S::ONE + *level)
}

/// What a [`Leveler`] still knows of its level after a control step.
pub(crate) fn left_over<S: Sample>(level: S) -> S {
    if level < S::from_f64(1e-4) {
        S::ZERO
    } else {
        level
    }
}

impl<S: Sample> Node<S> for LevelerNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for at in 0..input.frames() {
            let sizes = input.channels().map(|channel| channel[at].abs());
            let gain = next_gain(&mut self.level, sizes.fold(S::ZERO, math::max));
            for (output, input) in output.channels_mut().zip(input.channels()) {
                output[at] = input[at] * gain;
            }
        }
    }

    fn go_on_from(&mut self, old: &Self) {
        self.level = math::max(self.level, old.level);
    }

    fn end_step(&mut self) -> Activity {
        self.level = left_over(self.level);
        if self.level == S::ZERO {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}

node_type! {
    /// The sum of its inputs, each of which counts by its number as well.
    Mix as "mix", Supported: supports(), |settings| Ok(settings.get(SUPPORTS)?);
    |supported| Ok(NodeDescription::new()
        .with_audio_inputs(INS, "The sound that it hears.", Channels::OfNode)
        .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode)
        .with_layouts(supported.layouts()));
    MixNode { inputs: AudioInputs = INS, output: AudioOutput = OUT, }
}

impl<S: Sample> Node<S> for MixNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut inputs = stretch.sounding(self.inputs).peekable();
        if inputs.peek().is_none() {
            return;
        }
        let mut output = stretch.output(self.output);
        output.silence();
        for (number, input) in inputs {
            let weight = weight(number);
            for (output, input) in output.channels_mut().zip(input.channels()) {
                for (output, input) in output.iter_mut().zip(input) {
                    *output += *input * weight;
                }
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

/// By how much an input with this number counts in a mix.
pub(crate) fn weight<S: Sample>(number: u32) -> S {
    S::ONE / S::from_f64(f64::from(number) + 1.0)
}

node_type! {
    /// The sum of left and right, and beside it their difference if that is wanted.
    Split as "split", (): Ok(Descriptions::default()), |_| Ok(());
    |()| Ok(NodeDescription::new()
        .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
        .with_audio_output(OUT, "The sound that it gives.", Channels::Fixed(Layout::mono()))
        .with_audio_output(SIDE, "The sound that it gives.", Channels::Fixed(Layout::mono()))
        .with_layouts(Layouts::only([Layout::stereo()]))
        .with_parameters(Descriptions::parameters([Description::switch(WIDE, "What it does.", false)])?));
    SplitNode {
        input: AudioInput = IN,
        sum: AudioOutput = OUT,
        side: AudioOutput = SIDE,
        wide: bool = WIDE,
    }
}

impl<S: Sample> Node<S> for SplitNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if stretch.is_silent(self.input) {
            return;
        }
        let input = stretch.input(self.input);
        let [left, right] = input.channel_array().expect("stereo");
        let pairs = left.iter().zip(right);
        if stretch.parameter(self.wide).now {
            let [mut side, mut sum] = stretch.outputs([self.side, self.sum]);
            let [side] = side.channel_array_mut().expect("mono");
            let [sum] = sum.channel_array_mut().expect("mono");
            for ((side, sum), (left, right)) in side.iter_mut().zip(sum).zip(pairs) {
                (*side, *sum) = (*left - *right, *left + *right);
            }
        } else {
            let mut sum = stretch.output(self.sum);
            let [sum] = sum.channel_array_mut().expect("mono");
            for (sum, (left, right)) in sum.iter_mut().zip(pairs) {
                *sum = *left + *right;
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

/// An instrument: every note that sounds gives a wave with corners. Those through one of its inputs
/// are quieter, and all are where there is sound in the first channel of the sidechain. Only the
/// first channel follows the pitch.
pub(crate) struct Tone;

/// Notes that a [`Tone`] can play at the same time. Further ones are left out.
const VOICES: usize = 16;

impl NodeType for Tone {
    type Settings = Layout;

    fn name(&self) -> &'static str {
        "tone"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let layout = Description::layout(LAYOUT, "Layout", Layout::stereo());
        Ok(Descriptions::settings([layout])?)
    }

    fn read(&self, settings: &Values) -> Result<Layout, NodeError> {
        Ok(settings.get(LAYOUT)?)
    }

    fn describe(&self, layout: &Layout, _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Hertz(20.0)..=Hertz(20_000.0);
        let pitch = Description::number(PITCH, "What it does.", range, Hertz(440.0))?;
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes that it hears.")
            .with_note_inputs(QUIET, "The notes that it hears.")
            .with_listening_input(
                SIDECHAIN,
                "The sound to which it only listens.",
                Channels::Own,
            )
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(layout.clone()),
            )
            .with_parameters(Descriptions::parameters([pitch])?))
    }
}

impl<S: Sample> MakeNode<S> for Tone {
    fn make(&self, _: &Layout, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(ToneNode {
            output: start.place(OUT)?,
            notes: start.place(NOTES)?,
            quiet: start.place(QUIET)?,
            sidechain: start.place(SIDECHAIN)?,
            pitch: start.place(PITCH)?,
            voices: Voices::new(),
        })
    }
}

struct ToneNode {
    output: Place<AudioOutput>,
    notes: Place<NoteInput>,
    quiet: Place<NoteInputs>,
    sidechain: Place<AudioInput>,
    pitch: Place<Hertz>,
    voices: Voices,
}

impl<S: Sample> Node<S> for ToneNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (rate, step) = (stretch.session().rate(), stretch.session().step());
        let pitch = stretch.parameter(self.pitch);
        let quiet = self.quiet.origin(3);
        assert_ne!(self.notes.origin(), quiet);
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            assert_eq!(piece.time(), Flicks::from_sample(piece.sample(), rate));
            for event in piece.notes() {
                assert_eq!(event.sample, piece.sample());
                self.voices.hear(event, event.origin == quiet, rate, step);
            }
            if self.voices.0.is_empty() {
                continue;
            }
            let (pitch, sample) = (line(&piece, pitch), piece.sample());
            let sidechain = piece.input(self.sidechain);
            let sidechain = sidechain.channel(0).expect("every layout has one");
            let mut output = piece.output(self.output);
            for (place, channel) in output.channels_mut().enumerate() {
                let samples = channel.iter_mut().zip(sidechain).zip(pitch);
                for (sample, ((output, sidechain), pitch)) in (sample..).zip(samples) {
                    let wave = S::from_f64(self.voices.at(sample)) * (S::ONE - *sidechain);
                    *output = if place == 0 { pitch * wave } else { wave };
                }
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        // Also in the step in which the last note ends, up to which it is to be heard.
        if self.voices.0.is_empty() {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}

/// The notes that sound, in the order in which they began.
#[derive(Clone)]
pub(crate) struct Voices(Vec<(Note, u64, f64)>);

impl Voices {
    pub(crate) fn new() -> Self {
        Self(Vec::with_capacity(VOICES))
    }

    pub(crate) fn hear(
        &mut self,
        event: &NoteEvent,
        is_quiet: bool,
        rate: SampleRate,
        step: tonemill_core::ControlStep,
    ) {
        self.0
            .retain_mut(|(note, ..)| note.hear(event, rate, step).is_none());
        if self.0.len() < VOICES {
            let level = if is_quiet { 0.25 } else { 1.0 };
            self.0
                .extend(Note::start(event).map(|note| (note, event.sample, level)));
        }
    }

    /// The sound at a sample.
    pub(crate) fn at(&self, sample: u64) -> f64 {
        let voices = self.0.iter().map(|(note, start, level)| {
            let wave = f64::from(u8::try_from((sample - start) % 23).expect("below 23")) / 23.0;
            let pitch = note.pitch(sample).semitones() / 128.0;
            level * note.velocity().get() * (wave + pitch + note.pressure(sample).get())
        });
        voices.sum()
    }
}

node_type! {
    /// Hands on what it hears, and gives each note a second one above it. The second ones come once
    /// more on their own and later, as far as the control step goes.
    Harmony as "harmony", (): Ok(Descriptions::default()), |_| Ok(());
    |()| Ok(NodeDescription::new().with_note_input(NOTES, "The notes that it hears.").with_note_output(NOTES_OUT, "The notes that it gives.").with_note_output(SECONDS, "The notes that it gives."));
    HarmonyNode { output: NoteOutput = NOTES_OUT, seconds: NoteOutput = SECONDS, }
}

impl<S: Sample> Node<S> for HarmonyNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        for event in stretch.notes() {
            stretch.send_note(self.output, *event);
            if let Some(second) = harmony(event) {
                stretch.send_note(self.output, second);
                // This one has no latency, so it cannot be later than its own control step.
                let last = stretch.sample() + stretch.frames() as u64 - 1;
                let sample = last.min(second.sample + LATER);
                stretch.send_note(self.seconds, NoteEvent::new(sample, second.action));
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

/// By how many samples the second notes on their own are later.
pub(crate) const LATER: u64 = 5;

/// What happens to the second note, if anything.
pub(crate) fn harmony(event: &NoteEvent) -> Option<NoteEvent> {
    let other = |id: NoteId| NoteId(!id.0);
    let mut second = *event;
    match &mut second.action {
        NoteAction::Start { id, pitch, .. } => {
            *id = other(*id);
            *pitch = Pitch::new(pitch.semitones() + 7.0)?;
        }
        NoteAction::End { id, .. } | NoteAction::Change { id, .. } => *id = other(*id),
        _ => return None,
    }
    Some(second)
}

node_type! {
    /// A click on every beat and wherever the music jumps, over a level that says where it is. Notes
    /// cut its stretch and do nothing else.
    Beats as "beats", (): Ok(Descriptions::default()), |_| Ok(());
    |()| Ok(NodeDescription::new().with_note_input(NOTES, "The notes that it hears.").with_audio_output(OUT, "The sound that it gives.", Channels::Fixed(Layout::mono())));
    BeatsNode { output: AudioOutput = OUT, }
}

impl<S: Sample> Node<S> for BeatsNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let (first, transport) = (piece.sample(), piece.transport());
            let changes = piece.transports().changes;
            assert!(changes.iter().all(|change| change.sample == first));
            let (jumps, frames) = (piece.begins_with_jump(), piece.frames());
            let mut output = piece.output(self.output);
            let [output] = output.channel_array_mut().expect("mono");
            assert_eq!(output.len(), frames);
            let end = first + frames as u64;
            for (output, sample) in output.iter_mut().zip(first..) {
                *output = S::from_f64(place(transport, sample));
            }
            output[0] += if jumps { S::ONE } else { S::ZERO };
            for (_, sample) in transport.beats(first..end) {
                let frame = usize::try_from(sample - first).expect("within the piece");
                output[frame] += S::ONE;
            }
        }
    }
}

/// Where the music is at a sample, as a small number.
pub(crate) fn place(transport: Transport, sample: u64) -> f64 {
    let time = Flicks::from_sample(sample, transport.rate());
    transport.position(time).as_quarter_notes_f64() / 1024.0
}

node_type! {
    /// CV that goes up and down with the clock, and beside it the same upside down.
    Wave as "wave", Carried: carries(), |settings| Ok(settings.get(CARRIES)?);
    |carried| Ok(NodeDescription::new()
        .with_cv_output_in(carried.unit(), CV_OUT, "The value that it gives.")
        .with_cv_output_in(carried.unit(), TURNED, "The value that it gives.")
        .with_parameters(Descriptions::parameters([ratio(DEPTH)?, ratio(HEIGHT)?])?));
    WaveNode {
        output: CvOutput<f64> = CV_OUT,
        turned: CvOutput<f64> = TURNED,
        depth: Ratio = DEPTH,
        height: Ratio = HEIGHT,
    }
}

impl<S: Sample> Node<S> for WaveNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let depth = stretch.parameter(self.depth).now;
        let height = stretch.parameter(self.height).now;
        let step = stretch.sample() / stretch.session().step().samples() as u64;
        if let Some(value) = wave(step) {
            let value = value * depth.0 + height.0;
            stretch.set_cv(self.output, value);
            stretch.set_cv(self.turned, -value);
        }
    }
}

/// The value at the end of a control step. In some it stays where it was.
pub(crate) fn wave(step: u64) -> Option<f64> {
    let place = u8::try_from(step % 11).expect("below 11");
    (place != 4).then(|| f64::from(place) - 5.0)
}

node_type! {
    /// The sum of its inputs, each of which counts by its number as well.
    CvMix as "cv mix", Carried: carries(), |settings| Ok(settings.get(CARRIES)?);
    |carried| Ok(NodeDescription::new()
        .with_cv_input_in(carried.unit(), CV, "The value that it hears.")
        .with_cv_inputs_in(carried.unit(), CVS, "The value that it hears.")
        .with_cv_output_in(carried.unit(), CV_OUT, "The value that it gives."));
    CvMixNode { input: CvInput<f64> = CV, inputs: CvInputs<f64> = CVS, output: CvOutput<f64> = CV_OUT, }
}

impl<S: Sample> Node<S> for CvMixNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut sum = S::from_f64(stretch.cv(self.input).now);
        for (number, value) in stretch.cvs(self.inputs) {
            sum += S::from_f64(value.now) * weight(number);
        }
        stretch.set_cv(self.output, sum.into());
    }
}

node_type! {
    /// CV with the sum of a control step of sound.
    Follower as "follower", (): Ok(Descriptions::default()), |_| Ok(());
    |()| Ok(NodeDescription::new()
        .with_audio_input(IN, "The sound that it hears.", Channels::Fixed(Layout::mono()))
        .with_cv_output(PLAIN_CV_OUT, "The value that it gives."));
    FollowerNode { input: AudioInput = IN, output: CvOutput<Plain> = PLAIN_CV_OUT, }
}

impl<S: Sample> Node<S> for FollowerNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let mut sum = S::ZERO;
        for sample in input.channels().flatten() {
            sum += *sample;
        }
        stretch.set_cv(self.output, Plain(sum.into()));
    }
}

node_type! {
    /// The straight lines of CV as sound.
    ToAudio as "to audio", (): Ok(Descriptions::default()), |_| Ok(());
    |()| Ok(NodeDescription::new()
        .with_cv_input(PLAIN_CV, "The value that it hears.")
        .with_audio_output(OUT, "The sound that it gives.", Channels::Fixed(Layout::mono())));
    ToAudioNode { input: CvInput<Plain> = PLAIN_CV, output: AudioOutput = OUT, }
}

impl<S: Sample> Node<S> for ToAudioNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let line = line(stretch, stretch.cv(self.input));
        for channel in stretch.output(self.output).channels_mut() {
            channel.copy_from_slice(&line[..channel.len()]);
        }
    }
}

/// A slow oscillator: CV that rises from 0 to 1 in each cycle. A cycle in quarter notes follows the
/// bars. One in hertz goes on from where the last one is, and so does one whose length moves.
///
/// Beside it, its time and its rate as sound.
pub(crate) struct Swing;

impl NodeType for Swing {
    type Settings = ();

    fn name(&self) -> &'static str {
        "swing"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let time = Description::time(
            TIME,
            "What it does.",
            Seconds(0.05)..=Seconds(4.0),
            QuarterNotes(0.0)..=QuarterNotes(16.0),
            Time::QuarterNotes(1.0),
        )?;
        let rate = Description::rate(
            RATE,
            "What it does.",
            Hertz(0.0)..=Hertz(8.0),
            QuarterNotes(0.25)..=QuarterNotes(16.0),
            Rate::Cycle(QuarterNotes(4.0)),
        )?;
        Ok(NodeDescription::new()
            .with_audio_output(
                OUT,
                "The sound that it gives.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_audio_output(
                PACE,
                "The sound that it gives.",
                Channels::Fixed(Layout::mono()),
            )
            .with_cv_output(PLAIN_CV_OUT, "The value that it gives.")
            .with_parameters(Descriptions::parameters([time, rate])?))
    }
}

impl<S: Sample> MakeNode<S> for Swing {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(SwingNode {
            sound: start.place(OUT)?,
            pace: start.place(PACE)?,
            output: start.place(PLAIN_CV_OUT)?,
            time: start.place(TIME)?,
            rate: start.place(RATE)?,
            kept: Kept(None),
            phase: S::ZERO,
            cycle: None,
        })
    }
}

pub(crate) struct SwingNode<S> {
    sound: Place<AudioOutput>,
    pace: Place<AudioOutput>,
    output: Place<CvOutput<Plain>>,
    time: Place<Time>,
    rate: Place<Rate>,
    kept: Kept<(Reading<Seconds>, Reading<Hertz>, Option<QuarterNotes>)>,
    /// At the end of the last control step.
    phase: S,
    cycle: Option<QuarterNotes>,
}

impl<S: Sample> Node<S> for SwingNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (time, rate, cycle) = self.kept.read(&stretch.controls(), || {
            let (time, rate) = (stretch.parameter(self.time), stretch.parameter(self.rate));
            (time, rate, stretch.cycle(self.rate))
        });
        let ways = [line(stretch, time), line(stretch, rate)];
        let last = stretch.sample() + stretch.frames() as u64 - 1;
        let before = std::mem::replace(&mut self.cycle, cycle);
        self.phase = S::from_f64(match cycle {
            Some(cycle) if before.is_none_or(|before| before == cycle) => {
                phase(*stretch.transports().at_end(), last, cycle)
            }
            _ => next_phase(self.phase.into(), rate.now, stretch.session()),
        });
        stretch.set_cv(self.output, Plain(self.phase.into()));
        let mut pace_out = stretch.output(self.pace);
        let pace = S::from_f64(pace(cycle));
        pace_out
            .channels_mut()
            .for_each(|channel| channel.fill(pace));
        let mut sound = stretch.output(self.sound);
        for (channel, way) in sound.channels_mut().zip(ways) {
            channel.copy_from_slice(&way[..channel.len()]);
        }
    }
}

/// Gives everything that it hears so many samples later, and says so: sound with a level, notes, and
/// CV on its straight lines.
pub(crate) struct Late;

impl NodeType for Late {
    type Settings = By;

    fn name(&self) -> &'static str {
        "late"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let by = Description::choice(BY, "By", By::Hundred)?;
        Ok(Descriptions::settings([by])?)
    }

    fn read(&self, settings: &Values) -> Result<By, NodeError> {
        Ok(settings.get(BY)?)
    }

    fn describe(&self, by: &By, _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = || Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", mono())
            .with_note_input(NOTES, "The notes that it hears.")
            .with_cv_input(PLAIN_CV, "The value that it hears.")
            .with_audio_output(OUT, "The sound that it gives.", mono())
            .with_note_output(NOTES_OUT, "The notes that it gives.")
            .with_cv_output(PLAIN_CV_OUT, "The value that it gives.")
            .with_parameters(Descriptions::parameters([ratio(LEVEL)?])?)
            .with_latency(by.samples()))
    }
}

impl<S: Sample> MakeNode<S> for Late {
    fn make(&self, by: &By, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let by = by.samples();
        Ok(LateNode {
            input: start.place(IN)?,
            cv: start.place(PLAIN_CV)?,
            output: start.place(OUT)?,
            notes_out: start.place(NOTES_OUT)?,
            cv_out: start.place(PLAIN_CV_OUT)?,
            level: start.place(LEVEL)?,
            sound: std::iter::repeat_n(S::ZERO, by).collect(),
            values: std::iter::repeat_n(S::ZERO, by).collect(),
            events: VecDeque::with_capacity(4096),
            by,
            kept: Kept(None),
            has_begun: false,
        })
    }
}

struct LateNode<S> {
    input: Place<AudioInput>,
    cv: Place<CvInput<Plain>>,
    output: Place<AudioOutput>,
    notes_out: Place<NoteOutput>,
    cv_out: Place<CvOutput<Plain>>,
    level: Place<Ratio>,
    /// All that is on its way. There is never room for more.
    sound: VecDeque<S>,
    values: VecDeque<S>,
    events: VecDeque<NoteEvent>,
    by: usize,
    kept: Kept<(Reading<Ratio>, Reading<Plain>)>,
    has_begun: bool,
}

impl<S: Sample> Node<S> for LateNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let step = stretch.session().step().samples();
        assert_eq!(
            stretch.frames(),
            step,
            "a node that gives CV computes whole steps"
        );
        let (level, mut cv) = self.kept.read(&stretch.controls(), || {
            (stretch.parameter(self.level), stretch.cv(self.cv))
        });
        let level = line(stretch, level);
        if !std::mem::replace(&mut self.has_begun, true) {
            // What there is at the end of its first control step has always been there.
            cv.before = cv.now;
            self.values
                .iter_mut()
                .for_each(|value| *value = S::from_f64(cv.now.0));
        }
        let values = line(stretch, cv);
        let mut last = S::ZERO;
        for value in &values[..stretch.frames()] {
            last = go_through(&mut self.values, *value);
        }
        stretch.set_cv(self.cv_out, Plain(last.into()));
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        let [output] = output.channel_array_mut().expect("mono");
        let [input] = input.channel_array().expect("mono");
        for ((output, input), level) in output.iter_mut().zip(input).zip(level) {
            *output = go_through(&mut self.sound, level * *input);
        }
        let (by, rate) = (self.by as u64, stretch.session().rate());
        for event in stretch.notes() {
            assert!(self.events.len() < 4096, "a test has fewer");
            self.events.push_back(event.later(by, rate));
        }
        let end = stretch.sample() + stretch.frames() as u64;
        while self.events.front().is_some_and(|event| event.sample < end) {
            let event = self.events.pop_front().expect("it was seen");
            stretch.send_note(self.notes_out, event);
        }
    }
}

node_type! {
    /// CV that stands where its parameter does.
    Knob as "knob", Carried: carries(), |settings| Ok(settings.get(CARRIES)?);
    |carried| Ok(NodeDescription::new()
        .with_cv_output_in(carried.unit(), CV_OUT, "The value that it gives.")
        .with_parameters(Descriptions::parameters([ratio(LEVEL)?])?));
    KnobNode { output: CvOutput<f64> = CV_OUT, level: Ratio = LEVEL, }
}

impl<S: Sample> Node<S> for KnobNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        stretch.set_cv(self.output, stretch.parameter(self.level).now.0);
    }
}

/// Gives its sound and its notes so many samples later, and says so. Each note that begins says where
/// all its values stand. Nothing else shows them, so it rests as soon as nothing is on its way.
pub(crate) struct Strip;

impl NodeType for Strip {
    type Settings = By;

    fn name(&self) -> &'static str {
        "strip"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Late.settings()
    }

    fn read(&self, settings: &Values) -> Result<By, NodeError> {
        Late.read(settings)
    }

    fn describe(&self, by: &By, _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = || Channels::Fixed(Layout::mono());
        let time = Description::time(
            TIME,
            "What it does.",
            Seconds(0.0)..=Seconds(1.0),
            QuarterNotes(0.0)..=QuarterNotes(16.0),
            Time::QuarterNotes(1.0),
        )?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", mono())
            .with_note_input(NOTES, "The notes that it hears.")
            .with_cv_input(PLAIN_CV, "The value that it hears.")
            .with_audio_output(OUT, "The sound that it gives.", mono())
            .with_note_output(NOTES_OUT, "The notes that it gives.")
            .with_cv_output(PLAIN_CV_OUT, "How loud its last note was.")
            .with_parameters(Descriptions::parameters([ratio(LEVEL)?, time])?)
            .with_latency(by.samples()))
    }
}

impl<S: Sample> MakeNode<S> for Strip {
    fn make(&self, by: &By, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let by = by.samples();
        Ok(StripNode {
            input: start.place(IN)?,
            cv: start.place(PLAIN_CV)?,
            output: start.place(OUT)?,
            notes_out: start.place(NOTES_OUT)?,
            cv_out: start.place(PLAIN_CV_OUT)?,
            level: start.place(LEVEL)?,
            time: start.place(TIME)?,
            sound: std::iter::repeat_n(S::ZERO, by).collect(),
            events: VecDeque::with_capacity(4096),
            by,
            velocity: 0.0,
        })
    }
}

struct StripNode<S> {
    input: Place<AudioInput>,
    cv: Place<CvInput<Plain>>,
    output: Place<AudioOutput>,
    notes_out: Place<NoteOutput>,
    cv_out: Place<CvOutput<Plain>>,
    level: Place<Ratio>,
    time: Place<Time>,
    /// All that is on its way.
    sound: VecDeque<S>,
    events: VecDeque<NoteEvent>,
    by: usize,
    velocity: f64,
}

impl<S: Sample> StripNode<S> {
    fn is_silent(&self) -> bool {
        self.sound.iter().all(|sample| *sample == S::ZERO)
    }
}

impl<S: Sample> Node<S> for StripNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let level = line(stretch, stretch.parameter(self.level));
        let (cv, time) = (stretch.cv(self.cv), stretch.parameter(self.time));
        let values = [cv.before.0, cv.now.0, time.before.0, time.now.0];
        let weights = [1.0, 0.1, 0.01, 0.001];
        let sum: f64 = values.iter().zip(weights).map(|(own, by)| own * by).sum();
        let mut sound = [S::ZERO; 64];
        let sound = &mut sound[..stretch.frames()];
        let input = stretch.input(self.input);
        let [input] = input.channel_array().expect("mono");
        for ((sound, input), level) in sound.iter_mut().zip(input).zip(level) {
            *sound = *input * level;
        }
        let (by, rate) = (self.by as u64, stretch.session().rate());
        for event in stretch.notes() {
            if let NoteAction::Start { velocity, .. } = event.action {
                let place = usize::try_from(event.sample - stretch.sample()).expect("small");
                sound[place] += level[place] + S::from_f64(sum);
                self.velocity = velocity.get();
            }
            assert!(self.events.len() < 4096, "a test has fewer");
            self.events.push_back(event.later(by, rate));
        }
        stretch.set_cv(self.cv_out, Plain(self.velocity));
        if !self.is_silent() || sound.iter().any(|sample| *sample != S::ZERO) {
            let mut output = stretch.output(self.output);
            let [output] = output.channel_array_mut().expect("mono");
            for (output, sound) in output.iter_mut().zip(sound) {
                *output = go_through(&mut self.sound, *sound);
            }
        }
        let end = stretch.sample() + stretch.frames() as u64;
        while self.events.front().is_some_and(|event| event.sample < end) {
            let event = self.events.pop_front().expect("it was seen");
            stretch.send_note(self.notes_out, event);
        }
    }

    fn end_step(&mut self) -> Activity {
        if self.events.is_empty() && self.is_silent() {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}

/// A type whose nodes always say that they still sound, so that they are never left out.
pub(crate) struct Restless<T>(T);

impl<T: NodeType> NodeType for Restless<T> {
    type Settings = T::Settings;

    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn text(&self) -> &'static str {
        self.0.text()
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        self.0.settings()
    }

    fn read(&self, settings: &Values) -> Result<T::Settings, NodeError> {
        self.0.read(settings)
    }

    fn describe(
        &self,
        settings: &T::Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        self.0.describe(settings, session)
    }
}

impl<S: Sample, T: MakeNode<S>> MakeNode<S> for Restless<T> {
    fn make(&self, settings: &T::Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(RestlessNode(self.0.make(settings, start)?))
    }
}

struct RestlessNode<N>(N);

impl<S: Sample, N: Node<S>> Node<S> for RestlessNode<N> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.0.begin_step(controls);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        self.0.compute(stretch);
    }

    fn end_step(&mut self) -> Activity {
        let _ = self.0.end_step();
        Activity::Sounding
    }

    fn go_on_from(&mut self, old: &Self) {
        self.0.go_on_from(&old.0);
    }
}

/// Gives sound so many samples later, and says so. It can be called with stretches of any length.
pub(crate) struct Behind;

impl NodeType for Behind {
    type Settings = By;

    fn name(&self) -> &'static str {
        "behind"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Late.settings()
    }

    fn read(&self, settings: &Values) -> Result<By, NodeError> {
        Late.read(settings)
    }

    fn describe(&self, by: &By, _: &Session) -> Result<NodeDescription, NodeError> {
        let mono = || Channels::Fixed(Layout::mono());
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", mono())
            .with_audio_output(OUT, "The sound that it gives.", mono())
            .with_latency(by.samples()))
    }
}

impl<S: Sample> MakeNode<S> for Behind {
    fn make(&self, by: &By, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(BehindNode {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            sound: std::iter::repeat_n(S::ZERO, by.samples()).collect(),
        })
    }
}

struct BehindNode<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    sound: VecDeque<S>,
}

impl<S: Sample> BehindNode<S> {
    fn is_silent(&self) -> bool {
        self.sound.iter().all(|sample| *sample == S::ZERO)
    }
}

impl<S: Sample> Node<S> for BehindNode<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if stretch.is_silent(self.input) && self.is_silent() {
            return;
        }
        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        let [output] = output.channel_array_mut().expect("mono");
        let [input] = input.channel_array().expect("mono");
        for (output, input) in output.iter_mut().zip(input) {
            *output = go_through(&mut self.sound, *input);
        }
    }

    fn end_step(&mut self) -> Activity {
        if self.is_silent() {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}

/// Puts one behind all others, and takes the first one out.
fn go_through<S: Sample>(all: &mut VecDeque<S>, one: S) -> S {
    let first = all.pop_front().expect("there is always one");
    all.push_back(one);
    first
}

/// See [`PACE`].
pub(crate) fn pace(cycle: Option<QuarterNotes>) -> f64 {
    cycle.map_or(0.0, |cycle| 1.0 / cycle.0)
}

/// How far a cycle is that follows the bars.
pub(crate) fn phase(transport: Transport, sample: u64, cycle: QuarterNotes) -> f64 {
    let time = Flicks::from_sample(sample, transport.rate());
    let cycles = transport.position(time).as_quarter_notes_f64() / cycle.0;
    cycles - cycles.floor()
}

/// How far one is that goes on for a control step.
pub(crate) fn next_phase(phase: f64, rate: Hertz, session: &Session) -> f64 {
    let frames = u32::try_from(session.step().samples()).expect("a short step");
    let cycles = phase + rate.0 * f64::from(frames) / f64::from(session.rate().hz());
    cycles - cycles.floor()
}

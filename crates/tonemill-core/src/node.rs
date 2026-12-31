//! What the author of a node writes.
//!
//! A [`NodeType`] says what its nodes have and how they are set. It is a value and can hold what
//! they share, such as tables. [`MakeNode`] makes a [`Node`] for one sample type, and the node
//! fills one [`Stretch`] of sound after the other.
//!
//! An effect with one parameter:
//!
//! ```
//! use tonemill_core::Sample;
//! use tonemill_core::node::{
//!     Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
//!     NodeType, Place, Session, Start, Stretch,
//! };
//! use tonemill_core::parameter::{Description, Descriptions, Key, Values};
//! use tonemill_core::unit::Decibels;
//!
//! pub const IN: Key<AudioInput> = Key::new("in");
//! pub const OUT: Key<AudioOutput> = Key::new("out");
//! pub const LEVEL: Key<Decibels> = Key::new("level");
//!
//! #[derive(Debug)]
//! pub struct Level;
//!
//! impl NodeType for Level {
//!     type Settings = ();
//!
//!     fn name(&self) -> &'static str {
//!         "level"
//!     }
//!
//!     fn text(&self) -> &'static str {
//!         "Makes a sound louder or quieter."
//!     }
//!
//!     fn read(&self, _: &Values) -> Result<(), NodeError> {
//!         Ok(())
//!     }
//!
//!     fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
//!         let range = Decibels(f64::NEG_INFINITY)..=Decibels(12.0);
//!         let text = "Above 0 the sound gets louder, and below 0 quieter.";
//!         let level = Description::number(LEVEL, text, range, Decibels(0.0))?;
//!         Ok(NodeDescription::new()
//!             .with_audio_input(IN, "The sound to change.", Channels::OfNode)
//!             .with_audio_output(OUT, "The changed sound.", Channels::OfNode)
//!             .with_parameters(Descriptions::parameters([level])?))
//!     }
//! }
//!
//! impl<S: Sample> MakeNode<S> for Level {
//!     fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
//!         Ok(Running {
//!             gains: vec![S::ZERO; start.session().step().samples()],
//!             input: start.place(IN)?,
//!             output: start.place(OUT)?,
//!             level: start.place(LEVEL)?,
//!         })
//!     }
//! }
//!
//! struct Running<S> {
//!     input: Place<AudioInput>,
//!     output: Place<AudioOutput>,
//!     level: Place<Decibels>,
//!     /// One for each sample of a stretch.
//!     gains: Vec<S>,
//! }
//!
//! impl<S: Sample> Node<S> for Running<S> {
//!     fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
//!         let input = stretch.input(self.input);
//!         stretch.write_line(stretch.parameter(self.level), &mut self.gains);
//!         for (output, input) in stretch.output(self.output).channels_mut().zip(input.channels()) {
//!             for ((output, input), gain) in output.iter_mut().zip(input).zip(&self.gains) {
//!                 *output = *input * *gain;
//!             }
//!         }
//!     }
//!
//!     fn end_step(&mut self) -> Activity {
//!         // It remembers nothing, so it stays silent until sound comes again, and is not called.
//!         Activity::Resting
//!     }
//! }
//! ```
//!
//! An instrument takes its stretch in [pieces](Stretch::pieces), between which notes begin and end.

use std::any::Any;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

use crate::chance::Chance;
use crate::data::{DataHandle, DataId, DataStore};
use crate::graph::NodeId;
use crate::parameter::{
    DescriptionError, Descriptions, Key, Name, ParameterType, Reading, Repeats, ValueError, Values,
    is_blank,
};
use crate::preset::Preset;
use crate::profile::Profile;
use crate::schedule::{AudioOut, CvOut, Inputs, Playing};
use crate::unit::{AnyQuantity, Quantity, QuarterNotes, Rate, Unit};
use crate::{
    Audio, AudioBuffer, AudioMut, ControlStep, Flicks, Layout, Layouts, Line, NoteBuffer,
    NoteEvent, NoteOrigin, Sample, SampleRate, Transport, TransportChange, Transports,
};

/// A kind of node, such as an equalizer or a synthesizer.
///
/// It is a value, and whatever its nodes share belongs into it. Cores that are given copies of the
/// same value share it as well.
pub trait NodeType: Send + Sync + 'static {
    /// The settings of a node in a type of the author's own.
    type Settings: Send + 'static;

    /// The permanent name by which graphs call it.
    fn name(&self) -> &'static str;

    /// A sentence for people that says what its nodes do, which an application can show as help.
    /// Inputs, outputs, settings and parameters have one as well. No [`Registry`] takes a type
    /// without it.
    ///
    /// [`Registry`]: crate::registry::Registry
    fn text(&self) -> &'static str;

    /// The settings that a graph can give, with their defaults. There are none unless a type says
    /// so.
    ///
    /// # Errors
    ///
    /// If a description makes no sense, which is a mistake in the type.
    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::default())
    }

    /// Turns settings from a graph into the author's own type. They are
    /// [complete](Descriptions::complete), so only data can be missing.
    ///
    /// # Errors
    ///
    /// If they do not go together.
    fn read(&self, settings: &Values) -> Result<Self::Settings, NodeError>;

    /// What a node with these settings has in this session.
    ///
    /// # Errors
    ///
    /// If there can be no such node.
    fn describe(
        &self,
        settings: &Self::Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError>;

    /// Whether a node works with what its inputs got. This is for a node that supports each of
    /// these layouts, but not all of them together.
    ///
    /// # Errors
    ///
    /// If it does not, with the reason.
    #[expect(unused_variables, reason = "their names are for authors")]
    fn check_layouts(
        &self,
        settings: &Self::Settings,
        layouts: EndLayouts<'_>,
    ) -> Result<(), NodeError> {
        Ok(())
    }

    /// Values that are good places to start from. There are none unless a type says so.
    ///
    /// Their ids are as permanent as the names of parameters. Nothing here checks them, so a test of
    /// the type should: no two are the same, and each has the form that
    /// [`id`](crate::preset::Preset::id) describes. All the rest may change. A graph has a copy of the
    /// values, and names, categories and texts are for people only.
    ///
    /// The list is made each time and takes memory, so the audio side never asks for it.
    fn presets(&self) -> Vec<Preset> {
        Vec::new()
    }
}

/// Makes the nodes of a [`NodeType`] for a sample type.
///
/// It is a trait of its own because everything else is the same in `f32` and in `f64`.
pub trait MakeNode<S: Sample>: NodeType {
    /// Makes a node, with all the memory that it will ever need. It exchanges its keys for places
    /// here.
    ///
    /// # Errors
    ///
    /// If the node cannot be made, as when data is missing.
    fn make(&self, settings: &Self::Settings, start: &Start<'_>)
    -> Result<impl Node<S>, NodeError>;
}

/// What runs in a graph.
pub trait Node<S: Sample>: Send + 'static {
    /// Begins a control step, before the first of its stretches. What a node does once for each step
    /// has its place here, such as to work out where its parameters lead. Once it has arrived
    /// there, it can leave that out while [nothing moves it](Controls::are_still).
    ///
    /// The core leaves out the steps in which a node [rests](Activity::Resting), so the last one that
    /// a node has seen can be long ago.
    #[expect(unused_variables, reason = "their names are for authors")]
    fn begin_step(&mut self, controls: &Controls<'_, S>) {}

    /// Computes the outputs for one stretch.
    ///
    /// It runs on the audio side, where nothing may allocate, free, wait or panic. The samples have
    /// to be the same however a control step is cut into stretches.
    fn compute(&mut self, stretch: &mut Stretch<'_, S>);

    /// Ends a control step, after all of its stretches. Here a node forgets what is no longer heard,
    /// so that it makes no difference how the step was cut.
    ///
    /// A node that never says [`Activity::Resting`] works as well, but is computed in silence too.
    fn end_step(&mut self) -> Activity {
        Activity::Sounding
    }

    /// Takes over the level that a node follows from the one in whose place it comes. For a node that
    /// follows none, such as a filter, an echo or an instrument, doing nothing is right.
    ///
    /// An edit makes another node when a [setting](NodeType::settings) or a layout changes, and when
    /// effects change places. What rang in the old one fades out. But a compressor that began as after
    /// silence would let the next drum through much too loud. `old` is of the same type and under the
    /// same id. A node that an edit adds, replaces or clears gets no such call.
    ///
    /// The core calls this before each control step from that of the edit until the input of this node
    /// has faded in or `old` is gone. By then `old` has heard everything up to this step, and as loud as
    /// it is. This node has heard silence, then the same sound as far as it has faded in, or another one
    /// if both have changed places. So one call would not be enough: the level would sink again while the
    /// input is still soft.
    ///
    /// Take the higher level of both, or the lower gain. Then nothing is lost that this node has found
    /// out itself, as at the first stroke of an instrument that comes with the same edit. One call more
    /// or less makes no jump, and at the end of the fade the node goes on from where it is.
    ///
    /// The settings, the latency and the layouts of `old` can be others. So take over what means the same
    /// in all of them, such as a power or a gain, and from other channels that of the loudest one. What
    /// `old` does not have begins as after silence.
    ///
    /// It runs on the audio side, like [`compute`](Self::compute), and has to be short: a few numbers, and
    /// not the sound that a node remembers. `old` can [rest](Activity::Resting), as its state holds then
    /// as well. This node does not rest in the step after a call, and is not told there that it
    /// [stands still](Controls::are_still).
    ///
    /// ```
    /// # use tonemill_core::math;
    /// # use tonemill_core::node::{Node, Stretch};
    /// struct Leveler {
    ///     power: f64,
    /// }
    ///
    /// impl Node<f32> for Leveler {
    ///     fn compute(&mut self, stretch: &mut Stretch<'_, f32>) {
    ///         // Follows the power of the sound, and makes loud sound quieter.
    ///     }
    ///
    ///     fn go_on_from(&mut self, old: &Self) {
    ///         self.power = math::max(self.power, old.power);
    ///     }
    /// }
    /// ```
    #[expect(unused_variables, reason = "their names are for authors")]
    fn go_on_from(&mut self, old: &Self)
    where
        Self: Sized,
    {
    }
}

/// A [`Node`] whose type the core does not know.
pub(crate) trait AnyNode<S: Sample>: Node<S> {
    fn as_any(&self) -> &dyn Any;

    /// Goes on from another one, if that is of the same type.
    fn go_on_from_any(&mut self, old: &dyn Any);
}

impl<S: Sample, N: Node<S>> AnyNode<S> for N {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn go_on_from_any(&mut self, old: &dyn Any) {
        if let Some(old) = old.downcast_ref() {
            self.go_on_from(old);
        }
    }
}

/// Whether a node has something to do after a control step.
///
/// It says nothing of the step itself: what the node wrote to its outputs is heard, and an output
/// that it did not ask for is silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[must_use]
pub enum Activity {
    /// It goes on, or may do so without anything reaching it.
    Sounding,
    /// Until sound, a note or a change of the transport reaches it, its audio outputs are silent and
    /// its state does not move. Its CV outputs stay where they are, so a node whose CV still moves is
    /// [`Sounding`](Self::Sounding).
    ///
    /// So the core does not call it until then. A node that remembers nothing always rests, and is
    /// called in every step in which one of these reaches it.
    Resting,
}

/// What holds from the start of a core to its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    rate: SampleRate,
    step: ControlStep,
    profile: Profile,
    note_events: usize,
    delay_memory: usize,
    cv_loop_edits: usize,
}

impl Session {
    /// A session with this rate, the [usual control step](ControlStep::for_rate), the profile
    /// *render*, 64 [events for notes](Self::with_note_events), up to 256 MiB of
    /// [memory for delays](Self::with_delay_memory), and room for 16
    /// [overlapping edits](Self::with_cv_loop_edits) of a loop delay for CV.
    #[must_use]
    pub fn new(rate: SampleRate) -> Self {
        Self {
            rate,
            step: ControlStep::for_rate(rate),
            profile: Profile::render(),
            note_events: 64,
            delay_memory: 256 << 20,
            cv_loop_edits: 16,
        }
    }

    /// The same with another control step.
    #[must_use]
    pub fn with_step(self, step: ControlStep) -> Self {
        Self { step, ..self }
    }

    /// The same with another quality profile.
    #[must_use]
    pub fn with_profile(self, profile: Profile) -> Self {
        Self { profile, ..self }
    }

    /// The same with another number of events that a note output can give in one control step.
    ///
    /// Behind [latency](NodeDescription::latency), 16 times as many can be on their way from an output
    /// to whoever hears it later. What comes on top of that is lost, which a
    /// [condition](crate::condition::Condition::NotesDropped) reports.
    #[must_use]
    pub fn with_note_events(self, note_events: usize) -> Self {
        Self {
            note_events,
            ..self
        }
    }

    /// The same with another limit for the memory, in bytes, with which the core lines up paths of
    /// different [latency](NodeDescription::latency). It takes no more than a graph needs, and refuses
    /// a graph that needs more than this.
    ///
    /// What a graph needs is counted closely, but not to the byte. After an edit, the memory of the
    /// graph before it is there as well for as long as somebody can look back to it, which is about as
    /// long as the latency. So edits that change long delays in a short time take several times as much as
    /// this allows, and more time in each control step than one of them. Once they have brought four times
    /// as much, the next edit is [refused](crate::control::EditErrorReason::DelayMemory) until some of it
    /// has come back.
    #[must_use]
    pub fn with_delay_memory(self, bytes: usize) -> Self {
        Self {
            delay_memory: bytes,
            ..self
        }
    }

    /// The same with room for another number of overlapping edits of a
    /// [loop delay for CV](crate::nodes::loop_delay::CV_NAME). An edit that changes how long it holds
    /// everything takes a while to fade in, and this is how many of them can do so at the same time. The
    /// usual 16 is enough for nearly every application.
    ///
    /// With more of them than this, what the loop delay stores while they overlap can have wrong values. That is heard
    /// when it comes out, and again if the loop brings it back. Everything stored after the fades is right. So a small
    /// number is for an application that seldom changes such lengths. At least one edit has room, so 0 is the same
    /// as 1.
    ///
    /// Each edit takes memory for every control step that such a loop delay holds, 16 bytes with samples of 32
    /// bits and 24 with 64, whether it is ever used or not. That counts towards the
    /// [memory for delays](Self::with_delay_memory).
    #[must_use]
    pub fn with_cv_loop_edits(self, edits: usize) -> Self {
        Self {
            cv_loop_edits: edits.max(1),
            ..self
        }
    }

    /// How many events a note output can give in one control step.
    #[must_use]
    pub const fn note_events(&self) -> usize {
        self.note_events
    }

    /// The most memory for delays, in bytes.
    #[must_use]
    pub const fn delay_memory(&self) -> usize {
        self.delay_memory
    }

    /// How many edits that change how long a loop delay holds CV can overlap.
    #[must_use]
    pub const fn cv_loop_edits(&self) -> usize {
        self.cv_loop_edits
    }

    /// The sample rate.
    #[must_use]
    pub const fn rate(&self) -> SampleRate {
        self.rate
    }

    /// The control step.
    #[must_use]
    pub const fn step(&self) -> ControlStep {
        self.step
    }

    /// The quality profile.
    #[must_use]
    pub const fn profile(&self) -> &Profile {
        &self.profile
    }
}

/// How an audio input or output comes to its layout.
#[derive(Debug, Clone, PartialEq)]
pub enum Channels {
    /// It has the layout of the node. That is the largest one that reaches any such input, or the
    /// next larger one that the node [supports](NodeDescription::with_layouts). An output can only
    /// have it if there is such an input.
    OfNode,
    /// The input takes what reaches it, and that means nothing for the node. This is for another
    /// sound, such as that of a sidechain. An output cannot have it.
    Own,
    /// It always has this one. Only sound that fits into it can lead to such an input. The output of a
    /// node that no sound reaches, such as an instrument, has to have it.
    Fixed(Layout),
}

/// The layouts that a node got.
///
/// A [graph](crate::graph::NodeSpec::layouts) holds them, so that a node keeps its layout when
/// nothing reaches it any more.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeLayouts {
    /// The one of the node.
    pub node: Layout,
    /// Those of the inputs that have one of their [own](Channels::Own), by name.
    pub inputs: BTreeMap<String, Layout>,
}

impl NodeLayouts {
    /// That of an input or an output. `None` if it carries no sound.
    pub(crate) fn of<'a>(&'a self, end: &'a EndDescription) -> Option<&'a Layout> {
        match end.channels.as_ref()? {
            Channels::OfNode => Some(&self.node),
            Channels::Own => self.inputs.get(&*end.name),
            Channels::Fixed(layout) => Some(layout),
        }
    }
}

/// The layouts that the inputs and outputs of a node got, for its author.
#[derive(Debug, Clone, Copy)]
pub struct EndLayouts<'a> {
    description: &'a NodeDescription,
    layouts: &'a NodeLayouts,
}

impl<'a> EndLayouts<'a> {
    pub(crate) const fn new(description: &'a NodeDescription, layouts: &'a NodeLayouts) -> Self {
        Self {
            description,
            layouts,
        }
    }

    /// That of an input or an output for sound.
    ///
    /// # Errors
    ///
    /// If the description has nothing with this name and this type.
    pub fn of<T: AudioKey>(&self, key: Key<T>) -> Result<&'a Layout, NodeError> {
        let place = T::place(key, self.description);
        let layout = place.and_then(|place| self.layouts.of(T::end(place, self.description)));
        layout.ok_or(NodeError::Undeclared(key.name().into()))
    }
}

/// What an input or an output carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    /// Sound.
    Audio,
    /// A value in this unit for each control step.
    Cv(Unit),
    /// Notes and chords.
    Notes,
}

impl Signal {
    /// The unit of CV.
    pub(crate) const fn unit(self) -> Option<Unit> {
        match self {
            Self::Cv(unit) => Some(unit),
            Self::Audio | Self::Notes => None,
        }
    }
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Audio => f.write_str("audio"),
            Self::Cv(unit) => write!(f, "CV in {unit}"),
            Self::Notes => f.write_str("notes"),
        }
    }
}

macro_rules! ends {
    ($(
        $(#[$doc:meta])*
        $name:ident $(<$unit:ident>)?: $key:ident $list:ident $signal:pat $(if $fits:expr)?, $repeats:expr;
    )*) => {$(
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name $(<$unit>)?(Infallible $(, PhantomData<$unit>)?);

        impl $(<$unit: AnyQuantity>)? $key for $name $(<$unit>)? {}
        impl $(<$unit: AnyQuantity>)? sealed::Placed for $name $(<$unit>)? {
            fn place(key: Key<Self>, description: &NodeDescription) -> Option<usize> {
                // A node asks for all numbers of an input at once.
                (key.place() == 0).then(|| <Self as sealed::End>::find(key.name(), description))?
            }
        }
        impl $(<$unit: AnyQuantity>)? sealed::End for $name $(<$unit>)? {
            fn find(name: &str, description: &NodeDescription) -> Option<usize> {
                description.$list.iter().find_map(|(at, end)| {
                    let fits = end.name == name
                        && matches!(end.signal, $signal $(if $fits)?)
                        && end.repeats == $repeats;
                    fits.then_some(*at)
                })
            }
        }
        impl $(<$unit: AnyQuantity>)? Placed for $name $(<$unit>)? {}
    )*};
}

/// A [`Key`] with one of these names an input: [`AudioInput`], [`AudioInputs`], [`CvInput`],
/// [`CvInputs`], [`NoteInput`] or [`NoteInputs`].
pub trait InputKey: Placed {}

/// A [`Key`] with one of these names an output: [`AudioOutput`], [`CvOutput`] or [`NoteOutput`].
pub trait OutputKey: Placed {}

/// A [`Key`] with one of these names an input or an output for sound: [`AudioInput`],
/// [`AudioInputs`] or [`AudioOutput`].
pub trait AudioKey: Placed + sealed::Audio {}

/// What a node can exchange a [`Key`] of for a [`Place`]: an input, an output or a parameter.
pub trait Placed: sealed::Placed {}

mod sealed {
    use super::{EndDescription, Key, NodeDescription};

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait Placed: Sized {
        /// Where the description has it. `None` if it is not there, or something else.
        fn place(key: Key<Self>, description: &NodeDescription) -> Option<usize>;
    }

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait End: Sized {
        /// The same for an input or an output, whose name can be found out while the program runs.
        fn find(name: &str, description: &NodeDescription) -> Option<usize>;
    }

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait Audio {
        /// The one at a place that was found.
        fn end(place: usize, description: &NodeDescription) -> &EndDescription;
    }
}

ends! {
    /// Names an input for sound.
    AudioInput: InputKey inputs Signal::Audio, false;
    /// Names an input for sound that repeats as often as needed.
    AudioInputs: InputKey inputs Signal::Audio, true;
    /// Names an input for CV in a unit, as in `Key<CvInput<Hertz>>`, or in any with `f64`.
    CvInput<Q>: InputKey inputs Signal::Cv(unit) if Q::counts(unit), false;
    /// Names an input for CV that repeats as often as needed.
    CvInputs<Q>: InputKey inputs Signal::Cv(unit) if Q::counts(unit), true;
    /// Names an input for notes.
    NoteInput: InputKey inputs Signal::Notes, false;
    /// Names an input for notes that repeats as often as needed.
    NoteInputs: InputKey inputs Signal::Notes, true;
    /// Names an output for sound.
    AudioOutput: OutputKey outputs Signal::Audio, false;
    /// Names an output for CV in a unit, as in `Key<CvOutput<Decibels>>`, or in any with `f64`.
    CvOutput<Q>: OutputKey outputs Signal::Cv(unit) if Q::counts(unit), false;
    /// Names an output for notes.
    NoteOutput: OutputKey outputs Signal::Notes, false;
}

impl AudioKey for AudioInput {}
impl sealed::Audio for AudioInput {
    fn end(place: usize, description: &NodeDescription) -> &EndDescription {
        description.audio_input(place)
    }
}

impl AudioKey for AudioInputs {}
impl sealed::Audio for AudioInputs {
    fn end(place: usize, description: &NodeDescription) -> &EndDescription {
        description.audio_input(place)
    }
}

impl AudioKey for AudioOutput {}
impl sealed::Audio for AudioOutput {
    fn end(place: usize, description: &NodeDescription) -> &EndDescription {
        description.audio_output(place)
    }
}

impl Repeats for AudioInputs {}
impl<Q> Repeats for CvInputs<Q> {}
impl Repeats for NoteInputs {}

impl<T: ParameterType> sealed::Placed for T {
    fn place(key: Key<Self>, description: &NodeDescription) -> Option<usize> {
        description.parameters.position(key)
    }
}
impl<T: ParameterType> Placed for T {}

impl sealed::Placed for f64 {
    fn place(key: Key<Self>, description: &NodeDescription) -> Option<usize> {
        description.parameters.position_of_number(key)
    }
}
impl Placed for f64 {}

/// Where a node finds one of its inputs, outputs or parameters.
///
/// [`Start::place`] gives it in exchange for a key, once and for all, so nothing can be missing on
/// the audio side. It means nothing to any other node.
pub struct Place<T> {
    index: usize,
    kind: PhantomData<fn() -> T>,
}

// Derived ones would ask the same of `T`.
impl<T> Clone for Place<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Place<T> {}

impl<T> fmt::Debug for Place<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Place({})", self.index)
    }
}

impl Place<NoteInput> {
    /// The [origin](NoteEvent::origin) of the events that come through this input.
    #[must_use]
    pub fn origin(self) -> NoteOrigin {
        Place::<NoteInputs>::origin(
            Place {
                index: self.index,
                kind: PhantomData,
            },
            0,
        )
    }
}

impl Place<NoteInputs> {
    /// The [origin](NoteEvent::origin) of the events that come through this input with this number.
    #[must_use]
    pub fn origin(self, number: u32) -> NoteOrigin {
        NoteOrigin::Input {
            input: u16::try_from(self.index).unwrap_or(u16::MAX),
            number,
        }
    }
}

/// An input or an output, as its type declares it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EndDescription {
    /// The permanent name.
    pub name: Cow<'static, str>,
    /// A sentence for people that says what belongs here or what comes from here.
    pub text: Cow<'static, str>,
    /// What it carries.
    pub signal: Signal,
    /// How it comes to its layout. `None` if it carries no sound.
    pub channels: Option<Channels>,
    /// Whether it repeats as often as needed, as only an input can.
    pub repeats: bool,
    /// Whether the node only listens to it, as a compressor does to a sidechain: sound at this input
    /// alone leaves the node silent.
    pub listens: bool,
    /// The value at which CV begins, before the node has set any. It is 0 for all other signals.
    pub first: f64,
}

/// What a node has, for given settings.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NodeDescription {
    /// Each with its place among the inputs that carry the same.
    inputs: Vec<(usize, EndDescription)>,
    /// Each with its place among the outputs that carry the same.
    outputs: Vec<(usize, EndDescription)>,
    parameters: Descriptions,
    latency: usize,
    layouts: Layouts,
    whole_steps: bool,
}

impl NodeDescription {
    /// A node that has nothing. What it gets comes with a [text](EndDescription::text) for people.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same with an input for sound.
    #[must_use]
    pub fn with_audio_input(
        self,
        key: Key<AudioInput>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_audio_input_named(Name(key.name()), text, channels)
    }

    /// The same with an input for sound whose name is found out while the program runs.
    #[must_use]
    pub fn with_audio_input_named(
        self,
        Name(name): Name<impl Into<Cow<'static, str>>>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_input(
            name.into(),
            text.into(),
            Signal::Audio,
            Some(channels),
            false,
        )
    }

    /// The same with an input for sound that repeats as often as needed.
    #[must_use]
    pub fn with_audio_inputs(
        self,
        key: Key<AudioInputs>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_input(
            key.name().into(),
            text.into(),
            Signal::Audio,
            Some(channels),
            true,
        )
    }

    /// The same with an input for sound to which the node only
    /// [listens](EndDescription::listens).
    #[must_use]
    pub fn with_listening_input(
        self,
        key: Key<AudioInput>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_audio_input(key, text, channels).listening()
    }

    /// The same with an input that repeats, and to which the node only
    /// [listens](EndDescription::listens).
    #[must_use]
    pub fn with_listening_inputs(
        self,
        key: Key<AudioInputs>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_audio_inputs(key, text, channels).listening()
    }

    /// The same with an input for CV.
    #[must_use]
    pub fn with_cv_input<Q: Quantity>(
        self,
        key: Key<CvInput<Q>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_input(
            key.name().into(),
            text.into(),
            Signal::Cv(Q::UNIT),
            None,
            false,
        )
    }

    /// The same with an input for CV whose unit is found out while the program runs.
    #[must_use]
    pub fn with_cv_input_in(
        self,
        unit: Unit,
        key: Key<CvInput<f64>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_input(
            key.name().into(),
            text.into(),
            Signal::Cv(unit),
            None,
            false,
        )
    }

    /// The same with an input for CV that repeats as often as needed.
    #[must_use]
    pub fn with_cv_inputs<Q: Quantity>(
        self,
        key: Key<CvInputs<Q>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_input(
            key.name().into(),
            text.into(),
            Signal::Cv(Q::UNIT),
            None,
            true,
        )
    }

    /// The same with an input for CV that repeats, and whose unit is found out while the program
    /// runs.
    #[must_use]
    pub fn with_cv_inputs_in(
        self,
        unit: Unit,
        key: Key<CvInputs<f64>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_input(key.name().into(), text.into(), Signal::Cv(unit), None, true)
    }

    /// The same with an input for notes. An application can send notes to every node that has one.
    #[must_use]
    pub fn with_note_input(self, key: Key<NoteInput>, text: impl Into<Cow<'static, str>>) -> Self {
        self.with_input(key.name().into(), text.into(), Signal::Notes, None, false)
    }

    /// The same with an input for notes that repeats as often as needed.
    #[must_use]
    pub fn with_note_inputs(
        self,
        key: Key<NoteInputs>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_input(key.name().into(), text.into(), Signal::Notes, None, true)
    }

    /// The same with an output for sound.
    #[must_use]
    pub fn with_audio_output(
        self,
        key: Key<AudioOutput>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_audio_output_named(Name(key.name()), text, channels)
    }

    /// The same with an output for sound whose name is found out while the program runs.
    #[must_use]
    pub fn with_audio_output_named(
        self,
        Name(name): Name<impl Into<Cow<'static, str>>>,
        text: impl Into<Cow<'static, str>>,
        channels: Channels,
    ) -> Self {
        self.with_output(name.into(), text.into(), Signal::Audio, Some(channels))
    }

    /// The same with an output for CV, which begins at 0.
    #[must_use]
    pub fn with_cv_output<Q: Quantity>(
        self,
        key: Key<CvOutput<Q>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_cv_output_from(key, text, Q::from(0.0))
    }

    /// The same with an output for CV that begins at this value. In decibels 0 is full level, so a
    /// node that shows one begins at minus infinity.
    #[must_use]
    pub fn with_cv_output_from<Q: Quantity>(
        self,
        key: Key<CvOutput<Q>>,
        text: impl Into<Cow<'static, str>>,
        first: Q,
    ) -> Self {
        let mut described =
            self.with_output(key.name().into(), text.into(), Signal::Cv(Q::UNIT), None);
        if let Some((_, end)) = described.outputs.last_mut() {
            end.first = first.into();
        }
        described
    }

    /// The same with an output for CV whose unit is found out while the program runs.
    #[must_use]
    pub fn with_cv_output_in(
        self,
        unit: Unit,
        key: Key<CvOutput<f64>>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_output(key.name().into(), text.into(), Signal::Cv(unit), None)
    }

    /// The same with an output for notes.
    #[must_use]
    pub fn with_note_output(
        self,
        key: Key<NoteOutput>,
        text: impl Into<Cow<'static, str>>,
    ) -> Self {
        self.with_output(key.name().into(), text.into(), Signal::Notes, None)
    }

    /// The same with these parameters.
    #[must_use]
    pub fn with_parameters(self, parameters: Descriptions) -> Self {
        Self { parameters, ..self }
    }

    /// The same for a node that supports these layouts, and not [every one](Layouts::every).
    #[must_use]
    pub fn with_layouts(self, layouts: Layouts) -> Self {
        Self { layouts, ..self }
    }

    /// The same for a node whose sound comes so many samples later than what it hears, and its CV and
    /// notes as well.
    ///
    /// The core delays every path that arrives early by as much as it has to, so that all of them
    /// meet as if there were no latency. What is sent to the nodes behind it, the transport and edits
    /// reach them as much later as their sound does.
    ///
    /// The node itself holds everything back for so long. Two things are easy to miss:
    ///
    /// - A note event waits until the stretch that has its sample, as an output takes none for others. It
    ///   is then given [later](NoteEvent::later), which also moves the time of the next chord.
    /// - CV goes in a straight line through each control step. Unless the latency is a whole number of
    ///   these, the value at the end of one lies between two that the node has heard.
    ///
    /// This node gives notes and a value later than it hears them:
    ///
    /// ```
    /// # use tonemill_core::node::{CvInput, CvOutput, Node, NoteOutput, Place, Stretch};
    /// # use tonemill_core::unit::Plain;
    /// # use tonemill_core::{NoteEvent, Sample};
    /// use std::collections::VecDeque;
    ///
    /// struct Later {
    ///     latency: usize,
    ///     notes_out: Place<NoteOutput>,
    ///     value: Place<CvInput<Plain>>,
    ///     value_out: Place<CvOutput<Plain>>,
    ///     /// Those on their way, with room for all that there can be.
    ///     events: VecDeque<NoteEvent>,
    ///     /// The values at the ends of control steps: as many as fit into the latency, and one more.
    ///     values: VecDeque<f64>,
    /// }
    ///
    /// impl<S: Sample> Node<S> for Later {
    ///     fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
    ///         let (rate, frames) = (stretch.session().rate(), stretch.frames());
    ///         for event in stretch.notes() {
    ///             self.events.push_back(event.later(self.latency as u64, rate));
    ///         }
    ///         let end = stretch.sample() + frames as u64;
    ///         while self.events.front().is_some_and(|event| event.sample < end) {
    ///             let event = self.events.pop_front().expect("it was seen");
    ///             stretch.send_note(self.notes_out, event);
    ///         }
    ///
    ///         self.values.push_back(stretch.cv(self.value).now.0);
    ///         let before = self.values.pop_front().expect("one was added");
    ///         let back = (self.latency % frames) as f64 / frames as f64;
    ///         let value = self.values[0] + (before - self.values[0]) * back;
    ///         stretch.set_cv(self.value_out, Plain(value));
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn with_latency(self, latency: usize) -> Self {
        Self { latency, ..self }
    }

    /// The same for a node that is always called with whole control steps. In a loop, others can be
    /// called with shorter stretches, down to one sample.
    ///
    /// Every loop that such a node is part of needs a [loop delay](crate::nodes::loop_delay) of at
    /// least a control step, or the graph is [refused](crate::edit::Refusal::LoopTooShort). A node with
    /// an output for CV is always such a node, and does not have to say so.
    #[must_use]
    pub fn with_whole_steps(self) -> Self {
        Self {
            whole_steps: true,
            ..self
        }
    }

    /// The last input becomes one to which the node only listens.
    fn listening(mut self) -> Self {
        if let Some((_, end)) = self.inputs.last_mut() {
            end.listens = true;
        }
        self
    }

    fn with_input(
        mut self,
        name: Cow<'static, str>,
        text: Cow<'static, str>,
        signal: Signal,
        channels: Option<Channels>,
        repeats: bool,
    ) -> Self {
        let place = count(self.inputs(), signal);
        let end = EndDescription {
            name,
            text,
            signal,
            channels,
            repeats,
            listens: false,
            first: 0.0,
        };
        self.inputs.push((place, end));
        self
    }

    fn with_output(
        mut self,
        name: Cow<'static, str>,
        text: Cow<'static, str>,
        signal: Signal,
        channels: Option<Channels>,
    ) -> Self {
        let place = count(self.outputs(), signal);
        let end = EndDescription {
            name,
            text,
            signal,
            channels,
            repeats: false,
            listens: false,
            first: 0.0,
        };
        self.outputs.push((place, end));
        self
    }

    /// Its inputs.
    pub fn inputs(&self) -> impl Iterator<Item = &EndDescription> {
        self.inputs.iter().map(|(_, end)| end)
    }

    /// Its outputs.
    pub fn outputs(&self) -> impl Iterator<Item = &EndDescription> {
        self.outputs.iter().map(|(_, end)| end)
    }

    /// Its parameters.
    #[must_use]
    pub const fn parameters(&self) -> &Descriptions {
        &self.parameters
    }

    /// The layouts that it supports.
    #[must_use]
    pub const fn layouts(&self) -> &Layouts {
        &self.layouts
    }

    /// How many samples later than what it hears its sound comes.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// Whether the node is always called with [whole control steps](Self::with_whole_steps).
    #[must_use]
    pub fn needs_whole_steps(&self) -> bool {
        self.whole_steps || self.outputs().any(|end| end.signal.unit().is_some())
    }

    /// The same without its outputs, for the half of a loop delay that stores.
    pub(crate) fn without_outputs(&self) -> Self {
        Self {
            outputs: Vec::new(),
            ..self.clone()
        }
    }

    /// The same without its inputs, for the half of a loop delay that gives.
    pub(crate) fn without_inputs(&self) -> Self {
        Self {
            inputs: Vec::new(),
            ..self.clone()
        }
    }

    pub(crate) fn hears_notes(&self) -> bool {
        self.inputs().any(|end| end.signal == Signal::Notes)
    }

    /// Whether the node only listens to an input, by its place among those for audio.
    pub(crate) fn only_listens(&self, input: usize) -> bool {
        self.audio_input(input).listens
    }

    /// An input for sound, by its place among those.
    pub(crate) fn audio_input(&self, input: usize) -> &EndDescription {
        let mut audio = self.inputs().filter(|end| end.signal == Signal::Audio);
        audio.nth(input).expect("only its own places are asked for")
    }

    /// An output for sound, by its place among those.
    pub(crate) fn audio_output(&self, output: usize) -> &EndDescription {
        let mut audio = self.outputs().filter(|end| end.signal == Signal::Audio);
        audio
            .nth(output)
            .expect("only its own places are asked for")
    }

    /// The input with this name, and its place among those that carry the same.
    pub(crate) fn input(&self, name: &str) -> Option<&(usize, EndDescription)> {
        self.inputs.iter().find(|(_, end)| end.name == name)
    }

    /// The output with this name, and its place among those that carry the same.
    pub(crate) fn output(&self, name: &str) -> Option<&(usize, EndDescription)> {
        self.outputs.iter().find(|(_, end)| end.name == name)
    }

    /// Finds what makes no sense: two inputs or two outputs with the same name, one without a text,
    /// CV that begins at what is no value, and layouts that say too little.
    pub(crate) fn check<S: Sample>(&self) -> Result<(), NodeError> {
        for ends in [&self.inputs, &self.outputs] {
            for (index, (_, end)) in ends.iter().enumerate() {
                if ends[..index]
                    .iter()
                    .any(|(_, other)| other.name == end.name)
                {
                    return Err(NodeError::Twice(end.name.clone()));
                }
                if is_blank(&end.text) {
                    return Err(NodeError::Text(end.name.clone()));
                }
            }
        }
        let of_node = Some(Channels::OfNode);
        let has_layout = self.inputs().any(|end| end.channels == of_node);
        for end in self.outputs() {
            let takes = |unit: Unit| unit.takes(S::from_f64(end.first).into());
            if !end.signal.unit().is_none_or(takes) {
                return Err(NodeError::First(end.name.clone()));
            }
            if end.channels == Some(Channels::Own) || (end.channels == of_node && !has_layout) {
                return Err(NodeError::OutputLayout(end.name.clone()));
            }
        }
        if self.layouts.is_clear() {
            Ok(())
        } else {
            Err(NodeError::Layouts)
        }
    }
}

/// How many of these ends carry the same kind of signal.
fn count<'a>(ends: impl Iterator<Item = &'a EndDescription>, signal: Signal) -> usize {
    let kind = std::mem::discriminant(&signal);
    ends.filter(|end| std::mem::discriminant(&end.signal) == kind)
        .count()
}

/// Why there can be no such node.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum NodeError {
    /// A setting is missing or does not fit.
    Setting(ValueError),
    /// A description of a setting or a parameter makes no sense.
    Description(DescriptionError),
    /// Two inputs or two outputs have this name.
    Twice(Cow<'static, str>),
    /// The input or the output with this name has no text for people.
    Text(Cow<'static, str>),
    /// The node asked for the place of something with this name and type that its description does
    /// not have.
    Undeclared(Cow<'static, str>),
    /// The CV output with this name begins at what is no value in its unit.
    First(Cow<'static, str>),
    /// The output with this name is to have a layout of its [own](Channels::Own), or that of a
    /// [node](Channels::OfNode) that has no input for it.
    OutputLayout(Cow<'static, str>),
    /// The type supports no layout, or it does not support stereo but several larger ones, so that
    /// nobody could say which of them takes the place of stereo.
    Layouts,
    /// The author does not take a setting, although its value fits the description.
    /// [`refused`](Self::refused) makes one of these.
    Refused {
        /// The name of the setting.
        setting: &'static str,
        /// Its place, for one that repeats.
        place: u32,
        /// What is wrong with it.
        reason: String,
    },
    /// Nobody handed over the data with this id.
    Data(DataId),
    /// A reason of the author's own, for something that is no setting.
    Other(String),
}

impl NodeError {
    /// Refuses a setting, for settings that do not go together.
    ///
    /// ```
    /// use tonemill_core::node::NodeError;
    /// use tonemill_core::parameter::Key;
    ///
    /// const SHORTEST: Key<u32> = Key::new("shortest");
    ///
    /// fn check(shortest: u32, longest: u32) -> Result<(), NodeError> {
    ///     if shortest > longest {
    ///         let reason = format!("{shortest} is longer than the longest, {longest}");
    ///         return Err(NodeError::refused(SHORTEST, reason));
    ///     }
    ///     Ok(())
    /// }
    ///
    /// let error = check(3, 2).expect_err("3 is more than 2").to_string();
    /// assert_eq!(error, "\"shortest\", place 0: 3 is longer than the longest, 2");
    /// ```
    #[must_use]
    pub fn refused<T>(setting: Key<T>, reason: impl Into<String>) -> Self {
        Self::Refused {
            setting: setting.name(),
            place: setting.place(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setting(_) => f.write_str("a setting does not fit"),
            Self::Description(_) => f.write_str("the type describes itself wrongly"),
            Self::Twice(name) => {
                write!(
                    f,
                    "the type gives the name \"{name}\" to two inputs or outputs"
                )
            }
            Self::Text(name) => {
                write!(
                    f,
                    "the input or output \"{name}\" has no text that says what it is for"
                )
            }
            Self::Undeclared(name) => {
                write!(
                    f,
                    "the node uses \"{name}\", which its type does not declare"
                )
            }
            Self::First(name) => {
                write!(f, "the CV output \"{name}\" begins at what is no value")
            }
            Self::OutputLayout(name) => {
                write!(
                    f,
                    "the output \"{name}\" has a layout that no input gives it"
                )
            }
            Self::Layouts => f.write_str("the type does not name one layout for sound in stereo"),
            Self::Refused {
                setting,
                place,
                reason,
            } => write!(f, "\"{setting}\", place {place}: {reason}"),
            Self::Data(id) => write!(f, "there is no data with the id {}", id.get()),
            Self::Other(reason) => f.write_str(reason),
        }
    }
}

impl Error for NodeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Setting(error) => Some(error),
            Self::Description(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ValueError> for NodeError {
    fn from(error: ValueError) -> Self {
        Self::Setting(error)
    }
}

impl From<DescriptionError> for NodeError {
    fn from(error: DescriptionError) -> Self {
        Self::Description(error)
    }
}

/// What a node can ask for when it is made.
#[derive(Debug)]
pub struct Start<'a> {
    session: &'a Session,
    ends: EndLayouts<'a>,
    data: &'a DataStore,
}

impl<'a> Start<'a> {
    pub(crate) const fn new(
        session: &'a Session,
        ends: EndLayouts<'a>,
        data: &'a DataStore,
    ) -> Self {
        Self {
            session,
            ends,
            data,
        }
    }

    /// What holds for the whole session.
    #[must_use]
    pub const fn session(&self) -> &'a Session {
        self.session
    }

    /// The layout that an input or an output for sound got.
    ///
    /// # Errors
    ///
    /// If the description has nothing with this name and this type.
    pub fn layout<T: AudioKey>(&self, key: Key<T>) -> Result<&'a Layout, NodeError> {
        self.ends.of(key)
    }

    /// The place of an input, an output or a parameter. An input that repeats has one place for all
    /// its numbers.
    ///
    /// # Errors
    ///
    /// If the description has nothing with this name and this type.
    pub fn place<T: Placed>(&self, key: Key<T>) -> Result<Place<T>, NodeError> {
        let index =
            T::place(key, self.ends.description).ok_or(NodeError::Undeclared(key.name().into()))?;
        Ok(Place {
            index,
            kind: PhantomData,
        })
    }

    /// The place of an input or an output whose name was found out while the program runs.
    ///
    /// # Errors
    ///
    /// As for [`place`](Self::place).
    pub fn place_named<T: sealed::End>(&self, name: &str) -> Result<Place<T>, NodeError> {
        let index = T::find(name, self.ends.description);
        Ok(Place {
            index: index.ok_or_else(|| NodeError::Undeclared(name.to_owned().into()))?,
            kind: PhantomData,
        })
    }

    /// The data that a setting names. A node keeps the handle for as long as it reads the data.
    ///
    /// # Errors
    ///
    /// If nobody handed it over.
    pub fn data(&self, id: DataId) -> Result<DataHandle, NodeError> {
        self.data.get(id).ok_or(NodeError::Data(id))
    }
}

/// The samples that a node computes in one go, and everything that it can ask for them.
///
/// It is a control step or a part of one.
#[derive(Debug)]
pub struct Stretch<'a, S> {
    heard: Heard<'a, S>,
    audio: &'a mut [AudioOut<S>],
    cv: &'a mut [CvOut<S>],
    notes: &'a mut [NoteBuffer],
}

/// What moves a node, but for sound and notes: its parameters, CV and the transport.
///
/// It is that of a whole control step in [`Node::begin_step`], and that of a stretch if it comes from
/// [there](Stretch::controls).
#[derive(Debug, Clone, Copy)]
pub struct Controls<'a, S> {
    heard: Heard<'a, S>,
}

impl<'a, S: Sample> Controls<'a, S> {
    /// What holds for the whole session.
    #[must_use]
    pub const fn session(&self) -> &'a Session {
        self.heard.session
    }

    /// The chance of the node, which follows from the seed of the core and the id of the node. It is
    /// always the same, also after the node was cleared or another one took its place.
    #[must_use]
    pub const fn chance(&self) -> Chance {
        self.heard.chance.of(self.heard.node.get())
    }

    /// The first sample for which this holds, on the clock: that at which the control step begins, or
    /// the stretch.
    #[must_use]
    pub const fn sample(&self) -> u64 {
        self.heard
            .step_start
            .saturating_add(self.heard.offset as u64)
    }

    /// The transport at that sample, and all changes from there to the end of the control step, or of
    /// the stretch.
    #[must_use]
    pub const fn transports(&self) -> Transports<'a> {
        Transports {
            at_start: *self.heard.transport,
            changes: self.heard.changes,
        }
    }

    /// The value of a CV input in this control step. Without an edge it is 0.
    #[must_use]
    pub fn cv<Q: AnyQuantity>(&self, place: Place<CvInput<Q>>) -> Reading<Q> {
        let edge = self.heard.inputs.cv[place.index].last();
        let line = edge.and_then(|edge| edge.heard);
        line.map_or(
            Reading {
                before: Q::from(0.0),
                now: Q::from(0.0),
            },
            read,
        )
    }

    /// The values of all inputs of one for CV that repeats, each with its number and in the order of
    /// these.
    pub fn cvs<Q: AnyQuantity>(
        &self,
        place: Place<CvInputs<Q>>,
    ) -> impl Iterator<Item = (u32, Reading<Q>)> + use<'a, S, Q> {
        let edges = self.heard.inputs.cv[place.index].iter();
        edges.filter_map(|edge| Some((edge.number, read(edge.heard?))))
    }

    /// The value of a parameter in this control step. A [`Time`](crate::unit::Time) is read in
    /// seconds and a [`Rate`] in hertz, whatever was sent.
    #[must_use]
    pub fn parameter<T: ParameterType>(&self, place: Place<T>) -> Reading<T::Read> {
        Reading::of(self.number_at(place.index))
    }

    /// The length of one cycle at the end of this control step, if the rate comes from a length in
    /// quarter notes and not from hertz.
    ///
    /// It says the same as the rate, at the tempo of that moment: CV that moves the one moves the
    /// other, and where the rate is kept within its range in hertz, a cycle lasts as long as that
    /// takes. So the length can be shorter or longer than what can be sent.
    ///
    /// With it, what repeats can follow the bars. While the length stands still, the phase is the
    /// [position](crate::Transport::position) divided by the length, which is right after every jump.
    /// While the length moves, that would run through many cycles far into a piece: from 4 to 5
    /// quarter notes at the 1000th, the quotient falls from 250 to 200. So as long as the length is not
    /// the one of the last control step, the phase goes on from where it is, by the rate in hertz. When
    /// it stands still again, the phase goes back to the bars, by less than a cycle.
    #[must_use]
    pub fn cycle(&self, place: Place<Rate>) -> Option<QuarterNotes> {
        self.heard.parameters[place.index].value.cycle()
    }

    /// The value of a parameter that is a number, but whose unit is found out while the program
    /// runs.
    #[must_use]
    pub fn number(&self, place: Place<f64>) -> Reading<f64> {
        self.number_at(place.index)
    }

    /// Whether all parameters and CV inputs stand where they stood in the last control step that the
    /// node has computed, and nothing changed the transport since. A node can then keep what it worked
    /// out from them. One that never asks works it out again and gets the same.
    ///
    /// Ask in every control step, as a move is told only once.
    ///
    /// Do not keep what follows from the time, such as the position. Music that plays on is no change,
    /// so that moves all the same, and so does a tempo that is on its way to another one.
    ///
    /// Where the core is not sure, as with CV or during an edit, this is false although nothing moves. It
    /// is also false in the step after the node [has gone on from another one](Node::go_on_from).
    #[must_use]
    pub const fn are_still(&self) -> bool {
        self.heard.is_still
    }

    fn number_at(&self, index: usize) -> Reading<f64> {
        self.heard.parameters[index].value.reading()
    }
}

/// What a node only reads. All parts of a stretch share it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Heard<'a, S> {
    pub(crate) session: &'a Session,
    /// That of the core.
    pub(crate) chance: Chance,
    pub(crate) node: NodeId,
    pub(crate) inputs: &'a Inputs<S>,
    pub(crate) buffers: &'a [AudioBuffer<S>],
    pub(crate) parameters: &'a [Playing],
    /// Those of the stretch.
    pub(crate) notes: &'a [NoteEvent],
    /// The one at the first sample of the stretch.
    pub(crate) transport: &'a Transport,
    /// Those of the stretch.
    pub(crate) changes: &'a [TransportChange],
    /// The sample of the clock at which the control step begins.
    pub(crate) step_start: u64,
    /// The first sample of the stretch, counted from there.
    pub(crate) offset: usize,
    pub(crate) frames: usize,
    /// Whether nothing has moved the node since the last control step that it computed.
    pub(crate) is_still: bool,
}

impl<'a, S: Sample> Stretch<'a, S> {
    pub(crate) const fn new(
        heard: Heard<'a, S>,
        audio: &'a mut [AudioOut<S>],
        cv: &'a mut [CvOut<S>],
        notes: &'a mut [NoteBuffer],
    ) -> Self {
        Self {
            heard,
            audio,
            cv,
            notes,
        }
    }

    /// Samples in the stretch.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.heard.frames
    }

    /// Where the stretch begins in its control step.
    #[must_use]
    pub const fn offset(&self) -> usize {
        self.heard.offset
    }

    /// The sample of the clock at which it begins.
    #[must_use]
    pub const fn sample(&self) -> u64 {
        self.controls().sample()
    }

    /// The time of its first sample.
    #[must_use]
    pub fn time(&self) -> Flicks {
        Flicks::from_sample(self.sample(), self.heard.session.rate)
    }

    /// What holds for the whole session.
    #[must_use]
    pub const fn session(&self) -> &'a Session {
        self.heard.session
    }

    /// The chance of the node, as [`Controls::chance`] gives it. It is the same in every stretch, so
    /// what differs from sample to sample takes the [sample](Self::sample) as a name.
    #[must_use]
    pub const fn chance(&self) -> Chance {
        self.controls().chance()
    }

    /// The transport at its first sample.
    #[must_use]
    pub const fn transport(&self) -> Transport {
        *self.heard.transport
    }

    /// The transport at its first sample, and all changes in it.
    #[must_use]
    pub const fn transports(&self) -> Transports<'a> {
        self.controls().transports()
    }

    /// Whether the music jumps at the first sample.
    #[must_use]
    pub fn begins_with_jump(&self) -> bool {
        let change = self.heard.changes.first();
        change.is_some_and(|change| change.is_jump && change.sample == self.sample())
    }

    /// The part of it that is neither sound nor notes.
    #[must_use]
    pub const fn controls(&self) -> Controls<'a, S> {
        self.heard.controls()
    }

    /// The value of a CV input, as [`Controls::cv`] gives it.
    #[must_use]
    pub fn cv<Q: AnyQuantity>(&self, place: Place<CvInput<Q>>) -> Reading<Q> {
        self.controls().cv(place)
    }

    /// The values of a CV input that repeats, as [`Controls::cvs`] gives them.
    pub fn cvs<Q: AnyQuantity>(
        &self,
        place: Place<CvInputs<Q>>,
    ) -> impl Iterator<Item = (u32, Reading<Q>)> + use<'a, S, Q> {
        self.controls().cvs(place)
    }

    /// The value of a parameter, as [`Controls::parameter`] gives it.
    #[must_use]
    pub fn parameter<T: ParameterType>(&self, place: Place<T>) -> Reading<T::Read> {
        self.controls().parameter(place)
    }

    /// The length of one cycle, as [`Controls::cycle`] gives it.
    #[must_use]
    pub fn cycle(&self, place: Place<Rate>) -> Option<QuarterNotes> {
        self.controls().cycle(place)
    }

    /// The value of a parameter, as [`Controls::number`] gives it.
    #[must_use]
    pub fn number(&self, place: Place<f64>) -> Reading<f64> {
        self.controls().number(place)
    }

    /// The sound of an input. All of it is zero if the input is silent.
    #[must_use]
    pub fn input(&self, place: Place<AudioInput>) -> Audio<'a, S> {
        let input = &self.heard.inputs.audio[place.index];
        let buffer = input.edges.last().and_then(|edge| edge.heard);
        self.heard
            .sound(buffer.map_or(&*input.silence, |buffer| &self.heard.buffers[buffer]))
    }

    /// Whether an input is known to be silent, so that a node can leave out the work.
    #[must_use]
    pub fn is_silent(&self, place: Place<AudioInput>) -> bool {
        let input = &self.heard.inputs.audio[place.index];
        input.edges.last().is_none_or(|edge| edge.heard.is_none())
    }

    /// The inputs that sound, of one that repeats, each with its number and in the order of these.
    ///
    /// A node keeps nothing for a single one of them, as they come and go.
    pub fn sounding(
        &self,
        place: Place<AudioInputs>,
    ) -> impl Iterator<Item = (u32, Audio<'a, S>)> + use<'a, S> {
        let heard = self.heard;
        let edges = heard.inputs.audio[place.index].edges.iter();
        edges.filter_map(move |edge| {
            let buffer = &heard.buffers[edge.heard?];
            Some((edge.number, heard.sound(buffer)))
        })
    }

    /// What reaches the node of notes, in the order of time. At the same sample, ends of
    /// [all notes](crate::NoteAction::AllEnd) come first, so that they can be handed on without a look
    /// at where they came from. Then comes what the application sent, and then one input after the
    /// other. What comes from one place keeps its order.
    ///
    /// Notes from different [origins](NoteEvent::origin) have nothing to do with each other.
    #[must_use]
    pub const fn notes(&self) -> &'a [NoteEvent] {
        self.heard.notes
    }

    /// Writes the way of a parameter or of CV through this stretch, with one value for each sample.
    /// What `values` holds beyond that stays as it is, so it can be as long as a control step.
    ///
    /// Levels become ratios, which are what sound is multiplied by. A bare `f64` stays what it is.
    pub fn write_line<Q: AnyQuantity>(&self, reading: Reading<Q>, values: &mut [S]) {
        let frames = self.heard.frames.min(values.len());
        let line = reading.line::<S>(self.heard.session.step);
        line.write(self.heard.offset, &mut values[..frames]);
    }

    /// The memory of an output, which the node fills completely. An output that it does not ask
    /// for is silent.
    pub fn output(&mut self, place: Place<AudioOutput>) -> AudioMut<'_, S> {
        self.heard.fill(&mut self.audio[place.index])
    }

    /// The memory of several outputs at once.
    ///
    /// # Panics
    ///
    /// If one of them is given twice.
    pub fn outputs<const N: usize>(
        &mut self,
        places: [Place<AudioOutput>; N],
    ) -> [AudioMut<'_, S>; N] {
        let mut found = [(); N].map(|()| None);
        for (index, output) in self.audio.iter_mut().enumerate() {
            if let Some(wanted) = places.iter().position(|place| place.index == index) {
                found[wanted] = Some(self.heard.fill(output));
            }
        }
        found.map(|output| output.expect("each output is given once"))
    }

    /// Sets the value of a CV output at the end of this control step, to which it goes in a
    /// straight line. It stays where it is if nothing is set.
    pub fn set_cv<Q: AnyQuantity>(&mut self, place: Place<CvOutput<Q>>, value: Q) {
        let output = &mut self.cv[place.index];
        let value = S::from_f64(value.into());
        output.line = Line::new(output.line.start(), value, self.heard.session.step);
    }

    /// Sends a note event for a sample of the stretch. One for another sample comes at the nearest one in
    /// the stretch, and the application [learns](crate::condition::Condition::NotesMisplaced) of that. What
    /// is to come later waits in the node, as [`NodeDescription::with_latency`] shows.
    ///
    /// An output takes a limited number of events in one control step, as
    /// [`NoteBuffer`] says.
    pub fn send_note(&mut self, place: Place<NoteOutput>, event: NoteEvent) {
        let first = self.sample();
        let last = first.saturating_add(self.heard.frames as u64 - 1);
        self.notes[place.index].push_within([first, last], &event);
    }

    /// Cuts the stretch wherever notes or the transport change, for nodes that make sound.
    ///
    /// Each piece is a stretch itself, whose [notes](Self::notes) and change of the
    /// [transport](Self::transports) all lie at its first sample. A stretch without changes is one
    /// piece. So a node needs only one loop, for sound that nothing interrupts:
    ///
    /// ```
    /// # use tonemill_core::node::{Activity, AudioOutput, Node, Place, Stretch};
    /// # use tonemill_core::{NoteEvent, Sample};
    /// # struct Instrument { output: Place<AudioOutput> }
    /// # impl Instrument {
    /// # fn hear(&mut self, _: &NoteEvent) {}
    /// # fn sing<S>(&mut self, _: &mut [S]) {}
    /// # fn sounds(&self) -> bool { true }
    /// # }
    /// # impl<S: Sample> Node<S> for Instrument {
    /// fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
    ///     let mut pieces = stretch.pieces();
    ///     while let Some(mut piece) = pieces.next_piece() {
    ///         for event in piece.notes() {
    ///             self.hear(event);
    ///         }
    ///         for channel in piece.output(self.output).channels_mut() {
    ///             self.sing(channel);
    ///         }
    ///     }
    /// }
    ///
    /// fn end_step(&mut self) -> Activity {
    ///     if self.sounds() { Activity::Sounding } else { Activity::Resting }
    /// }
    /// # }
    /// ```
    pub fn pieces(&mut self) -> Pieces<'_, 'a, S> {
        Pieces {
            later: self.heard,
            stretch: self,
        }
    }
}

/// A CV signal with its unit.
fn read<S: Sample, Q: AnyQuantity>(line: Line<S>) -> Reading<Q> {
    let [before, now] = [line.start(), line.end()].map(|value| Q::from(value.into()));
    Reading { before, now }
}

impl<'a, S: Sample> Heard<'a, S> {
    pub(crate) const fn controls(&self) -> Controls<'a, S> {
        Controls { heard: *self }
    }

    /// Whether anything is there that ends the rest of a node.
    pub(crate) fn wakes(&self) -> bool {
        let mut edges = self.inputs.audio.iter().flat_map(|input| &input.edges);
        !self.notes.is_empty() || !self.changes.is_empty() || edges.any(|edge| edge.heard.is_some())
    }

    fn sound(&self, buffer: &'a AudioBuffer<S>) -> Audio<'a, S> {
        buffer.read(self.offset..self.offset + self.frames)
    }

    fn fill<'b>(&self, output: &'b mut AudioOut<S>) -> AudioMut<'b, S> {
        // A node that asks for one piece only leaves the others silent, as whole outputs.
        if !output.asked && self.frames < self.session.step.samples() {
            output.taken.write(0..self.session.step.samples()).silence();
        }
        output.asked = true;
        output.taken.write(self.offset..self.offset + self.frames)
    }
}

/// The parts of a stretch between which something changes, from [`Stretch::pieces`].
///
/// It lends one at a time, so it is no [`Iterator`].
#[derive(Debug)]
pub struct Pieces<'s, 'a, S> {
    stretch: &'s mut Stretch<'a, S>,
    /// What no piece has had yet.
    later: Heard<'a, S>,
}

impl<S: Sample> Pieces<'_, '_, S> {
    /// The next piece, until there is none.
    pub fn next_piece(&mut self) -> Option<Stretch<'_, S>> {
        let later = self.later;
        if later.frames == 0 {
            return None;
        }
        let sample = later.step_start.saturating_add(later.offset as u64);
        let due = later
            .changes
            .partition_point(|change| change.sample <= sample);
        let (changes, changes_later) = later.changes.split_at(due);
        let due = later.notes.partition_point(|event| event.sample <= sample);
        let (notes, notes_later) = later.notes.split_at(due);

        let next = [
            changes_later.first().map(|change| change.sample),
            notes_later.first().map(|event| event.sample),
        ];
        let frames = next.into_iter().flatten().fold(later.frames, |end, next| {
            usize::try_from(next - sample).map_or(end, |frames| end.min(frames))
        });
        let transport = changes
            .last()
            .map_or(later.transport, |last| &last.transport);
        self.later = Heard {
            notes: notes_later,
            transport,
            changes: changes_later,
            offset: later.offset + frames,
            frames: later.frames - frames,
            ..later
        };
        let heard = Heard {
            notes,
            transport,
            changes,
            frames,
            ..later
        };
        Some(Stretch {
            heard,
            audio: &mut *self.stretch.audio,
            cv: &mut *self.stretch.cv,
            notes: &mut *self.stretch.notes,
        })
    }
}

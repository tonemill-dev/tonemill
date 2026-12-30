//! What a node type says about its parameters and settings, and the values that they take.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::ops::RangeInclusive;

use crate::curve::{Curve, Point};
use crate::data::{Content, DataId};
use crate::unit::{
    AnyQuantity, Decibels, Degrees, Hertz, Movement, Octaves, Plain, Quantity, QuarterNotes, Rate,
    Ratio, Seconds, Semitones, Time, Unit,
};
use crate::{ControlStep, Flicks, Layout, Line, Sample};

/// The value of a parameter or a setting, for programs that do not know the node.
///
/// Those that do write it with its type: `Value::from(Hertz(440.0))`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// A number and what it counts.
    Number {
        /// The number.
        number: f64,
        /// What it counts.
        unit: Unit,
    },
    /// A whole number.
    Whole(i64),
    /// The name of the chosen value.
    Choice(String),
    /// On or off.
    Switch(bool),
    /// The id of data. Only a setting can have it.
    Data(DataId),
    /// A layout. Only a setting can have it.
    Layout(Layout),
}

/// The values that an author gives to a parameter, usually an enum.
///
/// ```
/// use tonemill_core::parameter::{Choice, Description, Key};
///
/// #[derive(Debug, Clone, Copy, PartialEq)]
/// enum Wave {
///     Sine,
///     Saw,
/// }
///
/// impl Choice for Wave {
///     const ALL: &'static [Self] = &[Self::Sine, Self::Saw];
///
///     fn name(self) -> &'static str {
///         match self {
///             Self::Sine => "sine",
///             Self::Saw => "saw",
///         }
///     }
/// }
///
/// const WAVE: Key<Wave> = Key::new("wave");
/// let text = "A saw sounds bright, and a square hollow.";
/// let wave = Description::choice(WAVE, text, Wave::Saw)?;
/// # Ok::<(), tonemill_core::parameter::DescriptionError>(())
/// ```
pub trait Choice: Copy + 'static {
    /// Every value, in the order in which people see them. There is at least one.
    const ALL: &'static [Self];

    /// The permanent name of a value, different from all others.
    #[must_use]
    fn name(self) -> &'static str;
}

/// The type of a parameter or a setting: a [`Quantity`], a [`Time`], a [`Rate`], a [`WholeNumber`], a
/// switch as `bool`, a [`Choice`], or a [`DataId`] or a [`Layout`] for a setting.
#[diagnostic::on_unimplemented(
    message = "a parameter or a setting cannot be of type `{Self}`",
    note = "it is a quantity such as `Hertz`, `Time`, `Rate`, `i32`, `u32`, `bool`, `DataId`, `Layout`, or an enum that implements `Choice`"
)]
pub trait ValueType: sealed::FromValue + Clone + Into<Value> {}

/// The type of a parameter, which is every [`ValueType`] that can change while a node plays.
pub trait ParameterType: ValueType + Copy {
    /// What a node reads: seconds of a [`Time`], hertz of a [`Rate`], and of all others the type
    /// itself.
    type Read: sealed::FromBase + Copy;
}

/// A whole number: `u32` for what is counted, and `i32` for what can be below zero.
pub trait WholeNumber: ParameterType + Into<i64> + Into<f64> + sealed::Whole {}

mod sealed {
    use super::{Kind, Value, ValueErrorKind};

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait FromValue: Sized {
        fn from_value(value: &Value) -> Result<Self, ValueErrorKind>;

        /// Whether a node can read a parameter of this kind as this type, if its values are right.
        fn reads(kind: &Kind) -> bool {
            !matches!(kind, Kind::Time { .. } | Kind::Rate { .. })
        }
    }

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait FromBase {
        /// The value that a parameter holds as this number. See [`super::Kind::range`].
        fn from_base(base: f64) -> Self;
    }

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait Whole {}
}

macro_rules! quantity_values {
    ($($name:ident)*) => {$(
        impl From<$name> for Value {
            fn from(quantity: $name) -> Self {
                Self::Number { number: quantity.into(), unit: $name::UNIT }
            }
        }

        impl sealed::FromValue for $name {
            fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
                match *value {
                    Value::Number { number, unit: $name::UNIT } => Ok(number.into()),
                    Value::Number { unit, .. } => Err(ValueErrorKind::Unit {
                        expected: $name::UNIT,
                        or: None,
                        given: unit,
                    }),
                    _ => Err(ValueErrorKind::Kind),
                }
            }
        }

        impl sealed::FromBase for $name {
            fn from_base(base: f64) -> Self {
                base.into()
            }
        }

        impl ValueType for $name {}
        impl ParameterType for $name {
            type Read = Self;
        }
    )*};
}

quantity_values! {
    Plain Hertz Decibels Seconds QuarterNotes Semitones Octaves Degrees Ratio
}

macro_rules! values_in_two_units {
    ($($name:ident: $own:ident, $length:ident;)*) => {$(
        impl From<$name> for Value {
            fn from(value: $name) -> Self {
                match value {
                    $name::$own(number) => $own(number).into(),
                    $name::$length(length) => QuarterNotes::from(length).into(),
                }
            }
        }

        impl sealed::FromValue for $name {
            fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
                match *value {
                    Value::Number { number, unit: $own::UNIT } => Ok(Self::$own(number)),
                    Value::Number { number, unit: Unit::QuarterNotes } => {
                        Ok(QuarterNotes(number).into())
                    }
                    Value::Number { unit, .. } => Err(ValueErrorKind::Unit {
                        expected: $own::UNIT,
                        or: Some(Unit::QuarterNotes),
                        given: unit,
                    }),
                    _ => Err(ValueErrorKind::Kind),
                }
            }

            fn reads(kind: &Kind) -> bool {
                matches!(kind, Kind::$name { .. })
            }
        }

        impl ValueType for $name {}
        impl ParameterType for $name {
            type Read = $own;
        }
    )*};
}

values_in_two_units! {
    Time: Seconds, QuarterNotes;
    Rate: Hertz, Cycle;
}

macro_rules! whole_values {
    ($($number:ident: $($lint:ident)*;)*) => {$(
        impl From<$number> for Value {
            fn from(number: $number) -> Self {
                Self::Whole(number.into())
            }
        }

        impl sealed::FromValue for $number {
            fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
                match *value {
                    Value::Whole(number) => {
                        Self::try_from(number).map_err(|_| ValueErrorKind::Whole(number))
                    }
                    _ => Err(ValueErrorKind::Kind),
                }
            }
        }

        impl sealed::FromBase for $number {
            #[expect($(clippy::$lint,)* reason = "it is a whole number, or ends at the limits")]
            fn from_base(base: f64) -> Self {
                base as Self
            }
        }

        impl sealed::Whole for $number {}
        impl ValueType for $number {}
        impl ParameterType for $number {
            type Read = Self;
        }
        impl WholeNumber for $number {}
    )*};
}

whole_values! {
    i32: cast_possible_truncation;
    u32: cast_possible_truncation cast_sign_loss;
}

impl From<bool> for Value {
    fn from(on: bool) -> Self {
        Self::Switch(on)
    }
}

impl sealed::FromValue for bool {
    fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
        match *value {
            Value::Switch(on) => Ok(on),
            _ => Err(ValueErrorKind::Kind),
        }
    }
}

impl sealed::FromBase for bool {
    fn from_base(base: f64) -> Self {
        base > 0.0
    }
}

impl ValueType for bool {}
impl ParameterType for bool {
    type Read = Self;
}

impl From<DataId> for Value {
    fn from(id: DataId) -> Self {
        Self::Data(id)
    }
}

impl sealed::FromValue for DataId {
    fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
        match *value {
            Value::Data(id) => Ok(id),
            _ => Err(ValueErrorKind::Kind),
        }
    }
}

impl ValueType for DataId {}

impl From<Layout> for Value {
    fn from(layout: Layout) -> Self {
        Self::Layout(layout)
    }
}

impl sealed::FromValue for Layout {
    fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
        match value {
            Value::Layout(layout) => Ok(layout.clone()),
            _ => Err(ValueErrorKind::Kind),
        }
    }
}

impl ValueType for Layout {}

impl<C: Choice> From<C> for Value {
    fn from(choice: C) -> Self {
        Self::Choice(choice.name().to_owned())
    }
}

impl<C: Choice> sealed::FromValue for C {
    fn from_value(value: &Value) -> Result<Self, ValueErrorKind> {
        match value {
            Value::Choice(name) => C::ALL
                .iter()
                .copied()
                .find(|choice| choice.name() == name)
                .ok_or_else(|| ValueErrorKind::Choice(name.clone())),
            _ => Err(ValueErrorKind::Kind),
        }
    }
}

impl<C: Choice> sealed::FromBase for C {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the base is a place in the list"
    )]
    fn from_base(base: f64) -> Self {
        const { assert!(!C::ALL.is_empty(), "a choice needs values") };
        C::ALL[(base as usize).min(C::ALL.len() - 1)]
    }
}

impl<C: Choice> ValueType for C {}
impl<C: Choice> ParameterType for C {
    type Read = C;
}

/// The name of a parameter or a setting together with its type.
///
/// The author of a node declares each one once as a constant. The description, the node and
/// applications that know the node all use it, so the compiler finds a value of another type:
///
/// ```compile_fail,E0308
/// use tonemill_core::parameter::{Key, Values};
/// use tonemill_core::unit::{Decibels, Hertz};
///
/// const CUTOFF: Key<Hertz> = Key::new("cutoff");
/// let values = Values::new().with(CUTOFF, Decibels(800.0));
/// ```
///
/// ```
/// # use tonemill_core::parameter::{Key, Values};
/// # use tonemill_core::unit::{Decibels, Hertz};
/// # const CUTOFF: Key<Hertz> = Key::new("cutoff");
/// let values = Values::new().with(CUTOFF, Hertz(800.0));
/// ```
pub struct Key<T> {
    name: &'static str,
    place: u32,
    value: PhantomData<fn() -> T>,
}

impl<T> Key<T> {
    /// The key for a permanent name, which never changes its meaning in later versions of the
    /// node.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            place: 0,
            value: PhantomData,
        }
    }

    /// The name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The place, which is 0 for a parameter that does not repeat.
    #[must_use]
    pub const fn place(self) -> u32 {
        self.place
    }
}

/// A name that is found out while the program runs, so that no [`Key`] can hold it.
///
/// A text for people stands beside it, and both are strings. With this, the compiler finds the two
/// in the wrong order:
///
/// ```compile_fail,E0308
/// use tonemill_core::node::{Channels, NodeDescription};
/// use tonemill_core::parameter::Name;
///
/// let text = "The left channel alone.";
/// NodeDescription::new().with_audio_output_named(text, Name("left"), Channels::OfNode);
/// ```
///
/// ```
/// # use tonemill_core::node::{Channels, NodeDescription};
/// # use tonemill_core::parameter::Name;
/// # let text = "The left channel alone.";
/// NodeDescription::new().with_audio_output_named(Name("left"), text, Channels::OfNode);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name<N>(pub N);

impl<T: Repeats> Key<T> {
    /// The key for one place of a parameter that repeats, counted from 0, or for one of the numbers
    /// of an input that does.
    #[must_use]
    pub const fn at(self, place: u32) -> Self {
        Self { place, ..self }
    }
}

/// What can be there several times under one name: a parameter, a setting, or an input that repeats.
///
/// An output cannot:
///
/// ```compile_fail,E0599
/// tonemill_core::nodes::source::OUT.at(1);
/// ```
pub trait Repeats {}

impl<T: ValueType> Repeats for T {}
impl Repeats for f64 {}

// Derived ones would ask the same of `T`.
impl<T> Clone for Key<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Key<T> {}

impl<T> fmt::Debug for Key<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Key")
            .field("name", &self.name)
            .field("place", &self.place)
            .finish()
    }
}

/// What a node reads of one parameter for one control step.
///
/// The parameter moves in a straight line from one value to the other, also through the stretches
/// into which a step can be cut. [`line`](Reading::line) gives that line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading<T> {
    /// The value at the end of the step before.
    pub before: T,
    /// The value at the end of this step.
    pub now: T,
}

impl Reading<f64> {
    /// A gain that changes nothing.
    pub(crate) const ONE: Self = Self {
        before: 1.0,
        now: 1.0,
    };
}

impl<T> Reading<T> {
    /// What follows from both values, such as a gain from a level.
    ///
    /// ```
    /// use tonemill_core::parameter::Reading;
    /// use tonemill_core::unit::{Decibels, Ratio};
    ///
    /// let level = Reading { before: Decibels(-6.0), now: Decibels(0.0) };
    /// let share = level.map(|Decibels(level)| Ratio(1.0 + level / 60.0));
    /// assert_eq!(share, Reading { before: Ratio(0.9), now: Ratio(1.0) });
    /// ```
    ///
    /// Between both, a line through the result is straight, even where that of the parameter would
    /// have led it along a bend.
    #[must_use]
    pub fn map<U>(self, mut follows: impl FnMut(T) -> U) -> Reading<U> {
        Reading {
            before: follows(self.before),
            now: follows(self.now),
        }
    }
}

impl<T: PartialEq> Reading<T> {
    /// Whether nothing moves in this step, so that what was computed for the last one still
    /// holds.
    #[must_use]
    pub fn is_still(&self) -> bool {
        self.before == self.now
    }
}

impl<Q: AnyQuantity> Reading<Q> {
    /// The line through the control step, in the sample type of the node. A node writes it with
    /// [`Stretch::write_line`](crate::node::Stretch::write_line).
    ///
    /// Levels become ratios, which are what sound is multiplied by. No line of decibels leads to
    /// silence.
    ///
    /// ```
    /// use tonemill_core::parameter::Reading;
    /// use tonemill_core::unit::Decibels;
    /// use tonemill_core::{ControlStep, Line};
    ///
    /// let step = ControlStep::new(32).expect("a power of two");
    /// let before = Decibels(f64::NEG_INFINITY);
    /// let fade_in = Reading { before, now: Decibels(0.0) };
    /// assert_eq!(fade_in.line::<f32>(step), Line::new(0.0, 1.0, step));
    /// ```
    #[must_use]
    pub fn line<S: Sample>(self, step: ControlStep) -> Line<S> {
        let before = self.before.on_line();
        let now = if self.is_still() {
            before
        } else {
            self.now.on_line()
        };
        Line::new(S::from_f64(before), S::from_f64(now), step)
    }
}

impl<T: ParameterType> Key<T> {
    /// Gives the numbers of the audio side the type of this key, which has to be that of the
    /// parameter.
    #[must_use]
    pub fn read(self, reading: Reading<f64>) -> Reading<T::Read> {
        Reading::of(reading)
    }
}

impl<T: sealed::FromBase> Reading<T> {
    /// The numbers of the audio side with the type of their parameter.
    pub(crate) fn of(reading: Reading<f64>) -> Self {
        Self {
            before: T::from_base(reading.before),
            now: T::from_base(reading.now),
        }
    }
}

/// Settings of a node, or the first values of its parameters, by name and place.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Values(BTreeMap<String, BTreeMap<u32, Value>>);

impl Values {
    /// No values, which leaves everything at its default.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The same values and one more, or another one in its place.
    #[must_use]
    pub fn with<T: ValueType>(mut self, key: Key<T>, value: T) -> Self {
        self.insert(key, value);
        self
    }

    /// Sets a value, and returns the one that was there.
    pub fn insert<T: ValueType>(&mut self, key: Key<T>, value: T) -> Option<Value> {
        self.insert_by_name(key.name, key.place, value.into())
    }

    /// Sets a value by name, and returns the one that was there.
    pub fn insert_by_name(&mut self, name: &str, place: u32, value: Value) -> Option<Value> {
        self.0
            .entry(name.to_owned())
            .or_default()
            .insert(place, value)
    }

    /// Removes a value, and returns it. Two lists with the same values are equal, whatever was removed from
    /// them.
    pub fn remove<T: ValueType>(&mut self, key: Key<T>) -> Option<Value> {
        self.remove_by_name(key.name, key.place)
    }

    /// Removes a value by name, and returns it.
    pub fn remove_by_name(&mut self, name: &str, place: u32) -> Option<Value> {
        let places = self.0.get_mut(name)?;
        let value = places.remove(&place);
        if places.is_empty() {
            self.0.remove(name);
        }
        value
    }

    /// The value for a key.
    ///
    /// # Errors
    ///
    /// If there is none, or one of another type. Neither happens with settings that were
    /// [completed](Descriptions::complete), except that data can be missing.
    pub fn get<T: ValueType>(&self, key: Key<T>) -> Result<T, ValueError> {
        self.by_name(key.name, key.place)
            .ok_or(ValueErrorKind::Missing)
            .and_then(T::from_value)
            .map_err(|kind| ValueError::new(key.name, key.place, kind))
    }

    /// The value for a name and a place.
    #[must_use]
    pub fn by_name(&self, name: &str, place: u32) -> Option<&Value> {
        self.0.get(name)?.get(&place)
    }

    /// All values with their names and places, in the order of these.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u32, &Value)> {
        self.0.iter().flat_map(|(name, places)| {
            places
                .iter()
                .map(move |(&place, value)| (name.as_str(), place, value))
        })
    }
}

/// Whether the way of a control for a number should follow the number or its logarithm.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Scale {
    /// Equal ways are equal differences.
    #[default]
    Linear,
    /// Equal ways are equal ratios, as people hear frequencies.
    Logarithmic,
}

/// What a node type declares for a number.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Number {
    /// What it counts.
    pub unit: Unit,
    /// The lowest value. For a level it can be silence, which is minus infinity.
    pub low: f64,
    /// The highest value.
    pub high: f64,
    /// The unit in which CV moves it.
    pub moved_by: Unit,
    /// How a control for it should look.
    pub scale: Scale,
    /// The amount by which a control for it should move, if the node suggests one. For quarter notes
    /// without one there are [the note values](crate::unit::NoteValue::ALL).
    ///
    /// Nothing holds a value to it. Everything between can be sent, and curves and CV pass through it.
    pub step: Option<Step>,
}

/// An amount by which a control moves a number.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Step {
    /// How much it is.
    pub size: f64,
    /// What this counts: the unit of the number, or one that moves it, such as semitones for hertz.
    pub unit: Unit,
}

/// The kind of a parameter or a setting, with what belongs to it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Kind {
    /// A number with a unit. It moves along curves and by CV, as a time and a rate do. All others
    /// change at once.
    Number(Number),
    /// A time that is sent in seconds or in quarter notes. The node reads seconds.
    #[non_exhaustive]
    Time {
        /// What it is in seconds.
        seconds: Number,
        /// What it is in quarter notes.
        quarter_notes: Number,
    },
    /// How often something repeats, sent in hertz or as the length of one cycle in quarter notes. The
    /// node reads hertz.
    #[non_exhaustive]
    Rate {
        /// What it is in hertz.
        hertz: Number,
        /// What the length of one cycle is in quarter notes.
        quarter_notes: Number,
    },
    /// A whole number.
    #[non_exhaustive]
    Whole {
        /// The lowest value.
        low: i64,
        /// The highest value.
        high: i64,
    },
    /// One of several values.
    #[non_exhaustive]
    Choice {
        /// The names of all values.
        names: Vec<String>,
    },
    /// On or off.
    Switch,
    /// Data that the application hands over. Only a setting can have it.
    Data(Content),
    /// Any layout, also one of the application's own. Only a setting can have it.
    Layout,
}

/// What a node type declares for one parameter or one setting.
///
/// What it contains can depend on the settings of a node:
///
/// ```
/// use tonemill_core::parameter::{Description, Descriptions, DescriptionError, Key, Values};
/// use tonemill_core::unit::{Hertz, Seconds};
///
/// const LONGEST: Key<Seconds> = Key::new("longest");
/// const TIME: Key<Seconds> = Key::new("time");
/// const DAMPING: Key<Hertz> = Key::new("damping");
///
/// fn parameters(settings: &Values) -> Result<Descriptions, DescriptionError> {
///     let longest = settings.get(LONGEST)?;
///     let time = "How long after the sound its echo comes.";
///     let damping = "The echo loses what lies above this, so less is darker.";
///     Descriptions::parameters([
///         Description::number(TIME, time, Seconds(0.0)..=longest, longest)?,
///         Description::number(DAMPING, damping, Hertz(20.0)..=Hertz(20_000.0), Hertz(6000.0))?
///             .logarithmic()?,
///     ])
/// }
///
/// let short = parameters(&Values::new().with(LONGEST, Seconds(0.5)))?;
/// assert!(short.complete(&Values::new().with(TIME, Seconds(1.0))).is_err());
/// # Ok::<(), DescriptionError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Description {
    name: String,
    text: Cow<'static, str>,
    kind: Kind,
    count: Option<u32>,
    /// `None` for data.
    default: Option<Value>,
    /// Defaults of the first places that differ from that one.
    of_places: Vec<Value>,
}

impl Description {
    fn new(
        name: &str,
        text: impl Into<Cow<'static, str>>,
        kind: Kind,
        default: Value,
    ) -> Result<Self, DescriptionError> {
        let description = Self {
            name: name.to_owned(),
            text: text.into(),
            kind,
            count: None,
            default: None,
            of_places: Vec::new(),
        };
        description.check_default(0, &default)?;
        Ok(Self {
            default: Some(default),
            ..description
        })
    }

    fn check_default(&self, place: u32, default: &Value) -> Result<(), DescriptionError> {
        self.kind
            .check(default)
            .map_err(|error| self.error(DescriptionErrorKind::Default { place, error }))
    }

    fn error(&self, kind: DescriptionErrorKind) -> DescriptionError {
        DescriptionError::new(&self.name, kind)
    }

    /// A number, with a [text](Self::text) for people. A control for it is linear, and it is moved by
    /// [the usual unit](Unit::moved_by).
    ///
    /// # Errors
    ///
    /// If the range is empty or endless, or the default is not in it. Only a level may begin at
    /// minus infinity, which is silence.
    pub fn number<Q: Quantity>(
        key: Key<Q>,
        text: impl Into<Cow<'static, str>>,
        range: RangeInclusive<Q>,
        default: Q,
    ) -> Result<Self, DescriptionError> {
        let (low, high) = range.into_inner();
        Self::number_in(
            Q::UNIT,
            Name(key.name),
            text,
            low.into()..=high.into(),
            default.into(),
        )
    }

    /// A number whose unit is found out while the program runs, as when a setting decides it.
    ///
    /// # Errors
    ///
    /// As for [`number`](Self::number).
    pub fn number_in(
        unit: Unit,
        Name(name): Name<&str>,
        text: impl Into<Cow<'static, str>>,
        range: RangeInclusive<f64>,
        default: f64,
    ) -> Result<Self, DescriptionError> {
        let number = Number::new(unit, name, range)?;
        let default = Value::Number {
            number: default,
            unit,
        };
        Self::new(name, text, Kind::Number(number), default)
    }

    /// A time, with one range for each unit in which it can be sent. A control for it is linear, and
    /// it is moved by octaves.
    ///
    /// ```
    /// use tonemill_core::parameter::{Description, Key};
    /// use tonemill_core::unit::{QuarterNotes, Seconds, Time};
    ///
    /// const TIME: Key<Time> = Key::new("time");
    ///
    /// let seconds = Seconds(0.001)..=Seconds(2.0);
    /// let quarter_notes = QuarterNotes(0.125)..=QuarterNotes(8.0);
    /// let default = Time::QuarterNotes(0.5);
    /// let text = "How long after the sound its echo comes.";
    /// let time = Description::time(TIME, text, seconds, quarter_notes, default)?;
    /// # Ok::<(), tonemill_core::parameter::DescriptionError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// If a range is empty or endless or begins below zero, or if the default is not in that of its
    /// unit.
    pub fn time(
        key: Key<Time>,
        text: impl Into<Cow<'static, str>>,
        seconds: RangeInclusive<Seconds>,
        quarter_notes: RangeInclusive<QuarterNotes>,
        default: Time,
    ) -> Result<Self, DescriptionError> {
        let kind = Kind::Time {
            seconds: Number::from_zero(key.name, seconds)?,
            quarter_notes: Number::from_zero(key.name, quarter_notes)?,
        };
        Self::new(key.name, text, kind, default.into())
    }

    /// A rate, with a range in hertz and one for the length of a cycle in quarter notes. A control
    /// for it is linear, and it is moved by octaves: one more is twice the speed in both units.
    ///
    /// # Errors
    ///
    /// As for [`time`](Self::time), and if a cycle could be as short as nothing.
    pub fn rate(
        key: Key<Rate>,
        text: impl Into<Cow<'static, str>>,
        hertz: RangeInclusive<Hertz>,
        quarter_notes: RangeInclusive<QuarterNotes>,
        default: Rate,
    ) -> Result<Self, DescriptionError> {
        let hertz = Number {
            moved_by: Unit::Octaves,
            ..Number::from_zero(key.name, hertz)?
        };
        let quarter_notes = Number::from_zero(key.name, quarter_notes)?;
        if quarter_notes.low <= 0.0 {
            return Err(DescriptionError::new(key.name, DescriptionErrorKind::Cycle));
        }
        let kind = Kind::Rate {
            hertz,
            quarter_notes,
        };
        Self::new(key.name, text, kind, default.into())
    }

    /// A whole number.
    ///
    /// # Errors
    ///
    /// If the range is empty or the default is not in it.
    pub fn whole<N: WholeNumber>(
        key: Key<N>,
        text: impl Into<Cow<'static, str>>,
        range: RangeInclusive<N>,
        default: N,
    ) -> Result<Self, DescriptionError> {
        let (low, high) = range.into_inner();
        let kind = Kind::Whole {
            low: low.into(),
            high: high.into(),
        };
        let (low, high): (f64, f64) = (low.into(), high.into());
        if low > high {
            let kind = DescriptionErrorKind::Range { low, high };
            return Err(DescriptionError::new(key.name, kind));
        }
        Self::new(key.name, text, kind, default.into())
    }

    /// One of the values of an enum.
    ///
    /// # Errors
    ///
    /// If two values have the same name, or the default is not in the list.
    pub fn choice<C: Choice>(
        key: Key<C>,
        text: impl Into<Cow<'static, str>>,
        default: C,
    ) -> Result<Self, DescriptionError> {
        let names: Vec<_> = C::ALL.iter().map(|choice| choice.name()).collect();
        if let Some(twice) = first_twice(names.iter().copied()) {
            let kind = DescriptionErrorKind::Choice(twice.to_owned());
            return Err(DescriptionError::new(key.name, kind));
        }
        let names = names.into_iter().map(str::to_owned).collect();
        Self::new(key.name, text, Kind::Choice { names }, default.into())
    }

    /// Something that is on or off.
    #[must_use]
    pub fn switch(key: Key<bool>, text: impl Into<Cow<'static, str>>, default: bool) -> Self {
        Self {
            name: key.name.to_owned(),
            text: text.into(),
            kind: Kind::Switch,
            count: None,
            default: Some(default.into()),
            of_places: Vec::new(),
        }
    }

    /// A setting that names data. It has no default, so the node has to do without data or refuse
    /// to be made.
    #[must_use]
    pub fn data(key: Key<DataId>, text: impl Into<Cow<'static, str>>, content: Content) -> Self {
        Self {
            name: key.name.to_owned(),
            text: text.into(),
            kind: Kind::Data(content),
            count: None,
            default: None,
            of_places: Vec::new(),
        }
    }

    /// A setting that names a layout, for a node whose layout does not follow from its input.
    #[must_use]
    pub fn layout(key: Key<Layout>, text: impl Into<Cow<'static, str>>, default: Layout) -> Self {
        Self {
            name: key.name.to_owned(),
            text: text.into(),
            kind: Kind::Layout,
            count: None,
            default: Some(default.into()),
            of_places: Vec::new(),
        }
    }

    /// The same with a logarithmic control, for a time and a rate in both units.
    ///
    /// # Errors
    ///
    /// If it is not a number, a time or a rate, or if a range does not begin above zero.
    pub fn logarithmic(self) -> Result<Self, DescriptionError> {
        self.with_numbers(|number| {
            let low = number.low;
            if low <= 0.0 {
                return Err(DescriptionErrorKind::Logarithm { low });
            }
            number.scale = Scale::Logarithmic;
            Ok(())
        })
    }

    /// The same, but moved by another unit. A time and a rate are always moved by octaves.
    ///
    /// # Errors
    ///
    /// If it is not a number, or if this unit [cannot move it](Unit::can_be_moved_by).
    pub fn moved_by(self, by: Unit) -> Result<Self, DescriptionError> {
        self.with_numbers(|number| {
            let unit = number.unit;
            if !unit.can_be_moved_by(by) {
                return Err(DescriptionErrorKind::Movement { unit, by });
            }
            number.moved_by = by;
            Ok(())
        })
    }

    /// The same with a [step](Number::step) for controls. It counts what the number counts, or what
    /// can move it. A time and a rate have one in each unit that it fits.
    ///
    /// ```
    /// use tonemill_core::parameter::{Description, Key};
    /// use tonemill_core::unit::{Hertz, Semitones};
    ///
    /// let range = Hertz(20.0)..=Hertz(20_000.0);
    /// let text = "Sound above this gets quieter, so less is darker.";
    /// let cutoff = Description::number(Key::new("cutoff"), text, range, Hertz(1_000.0))?
    ///     .logarithmic()?
    ///     .in_steps_of(Semitones(1.0))?;
    /// # Ok::<(), tonemill_core::parameter::DescriptionError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// If it is not a number, a time or a rate, if the unit does not fit, or if the step is not above
    /// zero or larger than the range.
    pub fn in_steps_of<Q: Quantity>(mut self, step: Q) -> Result<Self, DescriptionError> {
        let step = Step {
            size: step.into(),
            unit: Q::UNIT,
        };
        let mut result = Err(DescriptionErrorKind::OnlyForNumbers);
        for number in self.kind.numbers_mut() {
            match number.width_in(step.unit) {
                Some(width) if step.size > 0.0 && step.size.is_finite() && step.size <= width => {
                    number.step = Some(step);
                    result = Ok(());
                }
                Some(_) => {
                    let Step { size, unit } = step;
                    result = Err(DescriptionErrorKind::Step { size, unit });
                    break;
                }
                // The other unit may fit.
                None if result.is_ok() => {}
                None => {
                    let (unit, by) = (number.unit, step.unit);
                    result = Err(DescriptionErrorKind::Movement { unit, by });
                }
            }
        }
        self.or_refused(result)
    }

    /// Changes the number in each unit.
    fn with_numbers(
        mut self,
        change: impl Fn(&mut Number) -> Result<(), DescriptionErrorKind>,
    ) -> Result<Self, DescriptionError> {
        let result = if self.kind.numbers().next().is_some() {
            self.kind.numbers_mut().try_for_each(change)
        } else {
            Err(DescriptionErrorKind::OnlyForNumbers)
        };
        self.or_refused(result)
    }

    fn or_refused(
        self,
        result: Result<(), DescriptionErrorKind>,
    ) -> Result<Self, DescriptionError> {
        match result {
            Ok(()) => Ok(self),
            Err(kind) => Err(self.error(kind)),
        }
    }

    /// The same as often as given, such as the level of each band. Each has a [place](Key::at),
    /// and all have the same default.
    #[must_use]
    pub fn repeated(mut self, count: u32) -> Self {
        self.count = Some(count);
        self
    }

    /// The same once for each of these defaults, such as the frequencies at which the bands of an
    /// equalizer begin.
    ///
    /// # Errors
    ///
    /// If a default is not a possible value.
    pub fn repeated_with<T: ValueType>(
        mut self,
        defaults: impl IntoIterator<Item = T>,
    ) -> Result<Self, DescriptionError> {
        let defaults: Vec<_> = defaults.into_iter().map(Into::into).collect();
        for (place, default) in (0..).zip(&defaults) {
            self.check_default(place, default)?;
        }
        self.count = Some(u32::try_from(defaults.len()).unwrap_or(u32::MAX));
        self.of_places = defaults;
        Ok(self)
    }

    /// The permanent name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A sentence for people that says what one hears or gets when the value changes. An
    /// application can show it as help, and the [name](Self::name) beside the control.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The kind, with its range.
    #[must_use]
    pub const fn kind(&self) -> &Kind {
        &self.kind
    }

    /// How often it repeats. `None` if it stands alone, which is not the same as once: whoever
    /// shows it does not number it then.
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        self.count
    }

    /// The value of a place until something else is sent. `None` for data, and for a place that
    /// does not exist.
    #[must_use]
    pub fn default_value(&self, place: u32) -> Option<&Value> {
        if place >= self.places() {
            return None;
        }
        let own = usize::try_from(place)
            .ok()
            .and_then(|place| self.of_places.get(place));
        own.or(self.default.as_ref())
    }

    fn places(&self) -> u32 {
        self.count.unwrap_or(1)
    }
}

impl Kind {
    /// The numbers that can be sent for it, one for each unit: one for a number, two for a time and a
    /// rate, and none for all others. The node reads the unit of the first one.
    ///
    /// A program that draws a control for a number can draw one for each of them. That for a rate in
    /// quarter notes goes the other way: it is the length of a cycle, so a higher number is slower, and
    /// CV that moves the rate up by an octave halves it.
    pub fn numbers(&self) -> impl Iterator<Item = &Number> {
        let (own, other) = match self {
            Self::Number(number) => (Some(number), None),
            Self::Time {
                seconds: own,
                quarter_notes,
            }
            | Self::Rate {
                hertz: own,
                quarter_notes,
            } => (Some(own), Some(quarter_notes)),
            _ => (None, None),
        };
        own.into_iter().chain(other)
    }

    fn numbers_mut(&mut self) -> impl Iterator<Item = &mut Number> {
        let (own, other) = match self {
            Self::Number(number) => (Some(number), None),
            Self::Time {
                seconds: own,
                quarter_notes,
            }
            | Self::Rate {
                hertz: own,
                quarter_notes,
            } => (Some(own), Some(quarter_notes)),
            _ => (None, None),
        };
        own.into_iter().chain(other)
    }

    /// The number in this unit.
    fn number_in(&self, given: Unit) -> Result<&Number, ValueErrorKind> {
        let mut numbers = self.numbers();
        if let Some(number) = numbers.find(|number| number.unit == given) {
            return Ok(number);
        }
        let mut units = self.numbers().map(|number| number.unit);
        let expected = units.next().ok_or(ValueErrorKind::Kind)?;
        let or = units.next();
        Err(ValueErrorKind::Unit {
            expected,
            or,
            given,
        })
    }

    /// The lowest and the highest number as which the audio side holds a value. A whole number is
    /// held as it is, a choice as its place in the list, and a switch as 0 or 1. A time is held in
    /// seconds, and a rate in hertz.
    pub(crate) fn range(&self) -> (f64, f64) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "whole numbers have at most 33 bits, and lists are short"
        )]
        match self {
            Self::Number(number)
            | Self::Time {
                seconds: number, ..
            }
            | Self::Rate { hertz: number, .. } => (number.low, number.high),
            Self::Whole { low, high } => (*low as f64, *high as f64),
            Self::Choice { names } => (0.0, names.len().saturating_sub(1) as f64),
            Self::Switch => (0.0, 1.0),
            Self::Data(_) | Self::Layout => (0.0, 0.0),
        }
    }

    /// Checks a value. That data of this id exists, and holds the right thing, is not known here.
    fn check(&self, value: &Value) -> Result<(), ValueErrorKind> {
        match (self, value) {
            (Self::Data(_), Value::Data(_)) | (Self::Layout, Value::Layout(_)) => Ok(()),
            _ => self.base(value).map(drop),
        }
    }

    /// The number as which the audio side holds a value. No parameter is data or a layout.
    fn base(&self, value: &Value) -> Result<CheckedValue, ValueErrorKind> {
        let number = match (self, value) {
            (_, &Value::Number { number, unit }) => {
                self.number_in(unit)?.check(number)?;
                return Ok(CheckedValue { number, unit });
            }
            #[expect(clippy::cast_precision_loss, reason = "exact within the range")]
            (Self::Whole { .. }, &Value::Whole(number)) => number as f64,
            (Self::Choice { names }, Value::Choice(name)) => names
                .iter()
                .zip(0_u32..)
                .find_map(|(known, place)| (known == name).then_some(place.into()))
                .ok_or_else(|| ValueErrorKind::Choice(name.clone()))?,
            (Self::Switch, &Value::Switch(on)) => on.into(),
            _ => return Err(ValueErrorKind::Kind),
        };
        check_range(number, self.range())?;
        let unit = Unit::Plain;
        Ok(CheckedValue { number, unit })
    }

    fn check_curve(&self, curve: &Curve) -> Result<(), ValueErrorKind> {
        let kind = self.number_in(curve.unit()).map_err(|error| match error {
            ValueErrorKind::Kind => ValueErrorKind::Curve,
            error => error,
        })?;
        for (point, values) in curve.points().iter().map(Point::values).enumerate() {
            for number in values {
                kind.check(number).map_err(|_| ValueErrorKind::Point {
                    point,
                    number,
                    low: kind.low,
                    high: kind.high,
                })?;
            }
        }
        Ok(())
    }
}

fn check_range(number: f64, (low, high): (f64, f64)) -> Result<(), ValueErrorKind> {
    if (low..=high).contains(&number) {
        Ok(())
    } else {
        Err(ValueErrorKind::Range { number, low, high })
    }
}

impl Number {
    /// One with a linear control that is moved by the usual unit. The name is for the error.
    fn new(unit: Unit, name: &str, range: RangeInclusive<f64>) -> Result<Self, DescriptionError> {
        let (low, high) = range.into_inner();
        let number = Self {
            unit,
            low,
            high,
            moved_by: unit.moved_by(),
            scale: Scale::Linear,
            step: None,
        };
        if unit.takes(low) && high.is_finite() && low <= high {
            Ok(number)
        } else {
            Err(number.no_range(name))
        }
    }

    /// The same for what is never below zero.
    fn from_zero<Q: Quantity>(
        name: &str,
        range: RangeInclusive<Q>,
    ) -> Result<Self, DescriptionError> {
        let (low, high) = range.into_inner();
        let number = Self::new(Q::UNIT, name, low.into()..=high.into())?;
        if number.low < 0.0 {
            return Err(number.no_range(name));
        }
        Ok(number)
    }

    fn no_range(&self, name: &str) -> DescriptionError {
        let (low, high) = (self.low, self.high);
        DescriptionError::new(name, DescriptionErrorKind::Range { low, high })
    }

    /// How far it is from the lowest to the highest value in this unit. `None` if the unit neither
    /// counts it nor moves it. Nothing is that far from 0 or silence, which is no number then.
    fn width_in(&self, unit: Unit) -> Option<f64> {
        let movement = if unit == self.unit {
            Movement::Sum
        } else {
            self.unit.movement(unit)?
        };
        Some(movement.between(self.low, self.high))
    }

    fn check(&self, number: f64) -> Result<(), ValueErrorKind> {
        check_range(number, (self.low, self.high))
    }
}

/// A value that a parameter can take. [`Descriptions::check`] makes it.
///
/// The audio side takes only values and curves that were checked, so that no node reads one that
/// makes no sense.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckedValue {
    number: f64,
    /// [`Unit::Plain`] for what is not a number.
    unit: Unit,
}

impl CheckedValue {
    pub(crate) const fn get(self) -> f64 {
        self.number
    }

    pub(crate) const fn unit(self) -> Unit {
        self.unit
    }
}

/// A curve that a parameter can follow. [`Descriptions::check_curve`] makes it.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedCurve(Curve);

impl CheckedCurve {
    pub(crate) fn into_curve(self) -> Curve {
        self.0
    }

    /// Lets it stop at a time, unless it does so before.
    pub(crate) fn end_at(&mut self, time: Flicks) {
        self.0.end_at(time);
    }

    /// The time of its first point.
    pub(crate) fn first_target(&self) -> Option<Flicks> {
        Some(self.0.points().first()?.time)
    }
}

/// Whether nobody could read anything in a text.
pub(crate) fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// The first name that was there before.
fn first_twice<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut known = BTreeSet::new();
    names.into_iter().find(|&name| !known.insert(name))
}

/// Everything that a node type declares about its parameters, or about its settings.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Descriptions(Vec<Description>);

impl Descriptions {
    /// The parameters of a node, in the order in which people should see them.
    ///
    /// # Errors
    ///
    /// If a name appears twice, if one of them has no text, or if one is data or a layout, which can
    /// only be settings.
    pub fn parameters(
        descriptions: impl IntoIterator<Item = Description>,
    ) -> Result<Self, DescriptionError> {
        let all = Self::settings(descriptions)?;
        let is_fixed = |one: &&Description| matches!(one.kind, Kind::Data(_) | Kind::Layout);
        match all.iter().find(is_fixed) {
            Some(fixed) => Err(fixed.error(DescriptionErrorKind::OnlyASetting)),
            None => Ok(all),
        }
    }

    /// The settings of a node, in the order in which people should see them.
    ///
    /// # Errors
    ///
    /// If a name appears twice, or if one of them has no text.
    pub fn settings(
        descriptions: impl IntoIterator<Item = Description>,
    ) -> Result<Self, DescriptionError> {
        let descriptions: Vec<_> = descriptions.into_iter().collect();
        if let Some(twice) = first_twice(descriptions.iter().map(Description::name)) {
            return Err(DescriptionError::new(twice, DescriptionErrorKind::Name));
        }
        match descriptions.iter().find(|one| is_blank(&one.text)) {
            Some(silent) => Err(silent.error(DescriptionErrorKind::Text)),
            None => Ok(Self(descriptions)),
        }
    }

    /// The one with this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Description> {
        self.iter().find(|description| description.name == name)
    }

    /// All of them.
    pub fn iter(&self) -> std::slice::Iter<'_, Description> {
        self.0.iter()
    }

    /// Checks values and adds the defaults of all that are missing.
    ///
    /// # Errors
    ///
    /// If values do not fit. The error has all of them.
    pub fn complete(&self, values: &Values) -> Result<Values, ValuesError> {
        let errors: Vec<_> = values
            .iter()
            .filter_map(|(name, place, value)| {
                let checked = self.find(name, place).and_then(|one| one.kind.check(value));
                Some(ValueError::new(name, place, checked.err()?))
            })
            .collect();
        if !errors.is_empty() {
            return Err(ValuesError(errors));
        }
        let mut complete = values.clone();
        for description in self {
            for place in 0..description.places() {
                if let Some(default) = description.default_value(place) {
                    let places = complete.0.entry(description.name.clone()).or_default();
                    places.entry(place).or_insert_with(|| default.clone());
                }
            }
        }
        Ok(complete)
    }

    /// Checks a value that is sent for a parameter while its node plays.
    ///
    /// # Errors
    ///
    /// If there is no such parameter, or if it cannot take the value.
    pub fn check(&self, name: &str, place: u32, value: &Value) -> Result<CheckedValue, ValueError> {
        self.find(name, place)
            .and_then(|one| one.kind.base(value))
            .map_err(|kind| ValueError::new(name, place, kind))
    }

    /// The error for a value whose parameter is not there.
    pub(crate) fn missing(&self, name: &str, place: u32) -> Option<ValuesError> {
        let kind = self.find(name, place).err()?;
        Some(ValuesError(vec![ValueError::new(name, place, kind)]))
    }

    /// Checks a curve that is sent for a parameter while its node plays.
    ///
    /// # Errors
    ///
    /// If there is no such parameter, if it cannot follow a curve or not one in this unit, or if a
    /// point or a control point is out of its range.
    pub fn check_curve(
        &self,
        name: &str,
        place: u32,
        curve: Curve,
    ) -> Result<CheckedCurve, ValueError> {
        self.find(name, place)
            .and_then(|one| one.kind.check_curve(&curve))
            .map_err(|kind| ValueError::new(name, place, kind))?;
        Ok(CheckedCurve(curve))
    }

    /// Where a parameter is if all places of all parameters are counted from 0. `None` if there is
    /// none with this name, place and type.
    pub(crate) fn position<T: ValueType>(&self, key: Key<T>) -> Option<usize> {
        let description = self.get(key.name)?;
        T::from_value(description.default_value(key.place)?).ok()?;
        if !T::reads(description.kind()) {
            return None;
        }
        self.position_by_name(key.name, key.place)
    }

    /// The same for a number in any unit.
    pub(crate) fn position_of_number(&self, key: Key<f64>) -> Option<usize> {
        let Kind::Number(_) = self.get(key.name)?.kind() else {
            return None;
        };
        self.position_by_name(key.name, key.place)
    }

    /// The same for one whose type is not known.
    pub(crate) fn position_by_name(&self, name: &str, place: u32) -> Option<usize> {
        self.find(name, place).ok()?;
        let before = self.iter().take_while(|one| one.name != name);
        let places = before.map(Description::places).chain([place]);
        places.map(|places| usize::try_from(places).ok()).sum()
    }

    /// Every place of every parameter, in the order of [`position`](Self::position).
    pub(crate) fn all_places(&self) -> impl Iterator<Item = (&Description, u32)> {
        self.iter()
            .flat_map(|one| (0..one.places()).map(move |place| (one, place)))
    }

    fn find(&self, name: &str, place: u32) -> Result<&Description, ValueErrorKind> {
        let description = self.get(name).ok_or(ValueErrorKind::Name)?;
        let count = description.places();
        if place < count {
            Ok(description)
        } else {
            Err(ValueErrorKind::Place { count })
        }
    }
}

impl<'a> IntoIterator for &'a Descriptions {
    type Item = &'a Description;
    type IntoIter = std::slice::Iter<'a, Description>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A description that makes no sense.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DescriptionError {
    /// The name of the parameter or setting.
    pub name: String,
    /// What is wrong with it.
    pub kind: DescriptionErrorKind,
}

impl DescriptionError {
    fn new(name: &str, kind: DescriptionErrorKind) -> Self {
        Self {
            name: name.to_owned(),
            kind,
        }
    }
}

/// What is wrong with a description.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DescriptionErrorKind {
    /// The range is empty or endless. That of a time or a rate can also be too low.
    Range {
        /// Its lowest value.
        low: f64,
        /// Its highest value.
        high: f64,
    },
    /// The cycle of a rate could last no time at all. The range of its length has to begin above
    /// zero.
    Cycle,
    /// A default is not a possible value.
    Default {
        /// The place that has it, which is 0 for what does not repeat.
        place: u32,
        /// Why it is not possible.
        error: ValueErrorKind,
    },
    /// A logarithmic control needs a range above zero.
    Logarithm {
        /// The lowest value.
        low: f64,
    },
    /// The number cannot be moved by this unit.
    Movement {
        /// The unit of the number.
        unit: Unit,
        /// The unit that was to move it.
        by: Unit,
    },
    /// A step for controls is not above zero, or larger than the range.
    Step {
        /// How much it is.
        size: f64,
        /// What this counts.
        unit: Unit,
    },
    /// Only a number, a time and a rate have a scale and are moved.
    OnlyForNumbers,
    /// Two of its choices have this name.
    Choice(String),
    /// Another one has the same name.
    Name,
    /// It has no text for people.
    Text,
    /// A parameter cannot be data or a layout. Only a setting can.
    OnlyASetting,
    /// It depends on this setting, which could not be read.
    Setting(ValueErrorKind),
}

impl fmt::Display for DescriptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\": ", self.name)?;
        match &self.kind {
            DescriptionErrorKind::Range { low, high } => {
                write!(f, "{low} to {high} is not a range")
            }
            DescriptionErrorKind::Cycle => {
                f.write_str("the range of quarter notes for a cycle must begin above zero")
            }
            DescriptionErrorKind::Default { place, error } => {
                write!(f, "the default of place {place} is not possible: {error}")
            }
            DescriptionErrorKind::Logarithm { low } => write!(
                f,
                "a logarithmic control needs a range above zero, not one from {low}"
            ),
            DescriptionErrorKind::Movement { unit, by } => write!(f, "{by} cannot move {unit}"),
            DescriptionErrorKind::Step { size, unit } => {
                write!(f, "no control can move in steps of {size} {unit} here")
            }
            DescriptionErrorKind::OnlyForNumbers => {
                f.write_str("only a number, a time and a rate have a scale and are moved")
            }
            DescriptionErrorKind::Choice(name) => write!(f, "two choices are called \"{name}\""),
            DescriptionErrorKind::Name => f.write_str("the name appears twice"),
            DescriptionErrorKind::Text => f.write_str("there is no text that says what it does"),
            DescriptionErrorKind::OnlyASetting => {
                f.write_str("data and layouts can only be settings")
            }
            DescriptionErrorKind::Setting(error) => write!(f, "the setting is not usable: {error}"),
        }
    }
}

impl Error for DescriptionError {}

/// For descriptions that depend on a setting.
impl From<ValueError> for DescriptionError {
    fn from(error: ValueError) -> Self {
        Self {
            name: error.name,
            kind: DescriptionErrorKind::Setting(error.kind),
        }
    }
}

/// A value or a curve that does not fit a parameter or a setting.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ValueError {
    /// The name for which it was given.
    pub name: String,
    /// The place for which it was given.
    pub place: u32,
    /// Why it does not fit.
    pub kind: ValueErrorKind,
}

impl ValueError {
    fn new(name: &str, place: u32, kind: ValueErrorKind) -> Self {
        Self {
            name: name.to_owned(),
            place,
            kind,
        }
    }
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\", place {}: {}", self.name, self.place, self.kind)
    }
}

impl Error for ValueError {}

/// All values that do not fit, of which there is at least one.
#[derive(Debug, Clone, PartialEq)]
pub struct ValuesError(Vec<ValueError>);

impl ValuesError {
    /// One error for each value.
    #[must_use]
    pub fn errors(&self) -> &[ValueError] {
        &self.0
    }
}

impl fmt::Display for ValuesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.0.iter().enumerate() {
            let separator = if index == 0 { "" } else { "; " };
            write!(f, "{separator}{error}")?;
        }
        Ok(())
    }
}

impl Error for ValuesError {}

/// Why a value or a curve does not fit.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ValueErrorKind {
    /// Nothing has this name.
    Name,
    /// It does not repeat that often.
    Place {
        /// How many places it has.
        count: u32,
    },
    /// There is no value.
    Missing,
    /// The value is of another kind, such as a switch for a number.
    Kind,
    /// The number counts something else.
    Unit {
        /// The unit that belongs there.
        expected: Unit,
        /// The other one that fits, for a time and a rate.
        or: Option<Unit>,
        /// The unit of the number.
        given: Unit,
    },
    /// The number is out of range, or not a number.
    Range {
        /// The number.
        number: f64,
        /// The lowest value.
        low: f64,
        /// The highest value.
        high: f64,
    },
    /// The type of the key cannot be this whole number.
    Whole(i64),
    /// There is no choice with this name.
    Choice(String),
    /// Only a number, a time and a rate can follow a curve.
    Curve,
    /// A point of a curve, or a control point on the way to it, is out of range.
    Point {
        /// The point, counted from 0.
        point: usize,
        /// Its number.
        number: f64,
        /// The lowest value.
        low: f64,
        /// The highest value.
        high: f64,
    },
}

impl fmt::Display for ValueErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => f.write_str("unknown name"),
            Self::Place { count } => write!(f, "the number of places is {count}"),
            Self::Missing => f.write_str("there is no value"),
            Self::Kind => f.write_str("the value is of another kind"),
            Self::Unit {
                expected,
                or,
                given,
            } => {
                write!(f, "expected {expected}")?;
                or.map_or(Ok(()), |other| write!(f, " or {other}"))?;
                write!(f, " and not {given}")
            }
            Self::Range { number, low, high } => {
                write!(f, "{number} is not between {low} and {high}")
            }
            Self::Whole(number) => write!(f, "{number} does not fit the type of the key"),
            Self::Choice(name) => write!(f, "there is no choice \"{name}\""),
            Self::Curve => f.write_str("only a number, a time and a rate can follow a curve"),
            Self::Point {
                point,
                number,
                low,
                high,
            } => write!(
                f,
                "{number} at point {point} is not between {low} and {high}"
            ),
        }
    }
}

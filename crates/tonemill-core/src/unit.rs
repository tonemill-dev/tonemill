//! Units of parameters and of CV, and numbers that carry one.
//!
//! [`Unit`] is a value, for programs that find out while they run what a node has. The other types
//! are numbers whose unit the compiler knows, so that hertz cannot be taken for decibels. [`Time`] and
//! [`Rate`] are for what can be said in two units.
//!
//! ```compile_fail,E0308
//! use tonemill_core::unit::{Decibels, Hertz};
//!
//! fn boost(level: Decibels) {}
//! boost(Hertz(800.0));
//! ```
//!
//! ```
//! # use tonemill_core::unit::{Decibels, Hertz};
//! # fn boost(level: Decibels) {}
//! boost(Decibels(-6.0));
//! ```

use std::error::Error;
use std::fmt;
use std::str::FromStr;

use crate::math;
use crate::parameter::{Choice, ParameterType};

/// What a number counts.
///
/// The list belongs to the core and can grow. A unit that is not in it is [`Plain`](Unit::Plain).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Unit {
    /// No unit. A signal without one usually goes from -1 to 1.
    #[default]
    Plain,
    /// A frequency.
    Hertz,
    /// A level. Minus infinity is silence.
    Decibels,
    /// A time on the clock.
    Seconds,
    /// A time in the music.
    QuarterNotes,
    /// An interval, a twelfth of an octave.
    Semitones,
    /// A doubling. Minus one is half.
    Octaves,
    /// A phase, 360 to a cycle.
    Degrees,
    /// How many times as much, such as a gain.
    Ratio,
}

impl Unit {
    /// The unit by which a number in this one is moved, unless its parameter says otherwise:
    /// semitones for a frequency, octaves for a time, and for all others the unit itself.
    #[must_use]
    pub const fn moved_by(self) -> Self {
        match self {
            Self::Hertz => Self::Semitones,
            Self::Seconds | Self::QuarterNotes => Self::Octaves,
            own => own,
        }
    }

    /// Whether a number in this unit can be moved by an amount in the other.
    ///
    /// ```
    /// use tonemill_core::unit::Unit;
    ///
    /// assert!(Unit::Hertz.can_be_moved_by(Unit::Octaves));
    /// // 500 Hz are nothing at the top and a siren at the bottom.
    /// assert!(!Unit::Hertz.can_be_moved_by(Unit::Hertz));
    /// ```
    #[must_use]
    pub const fn can_be_moved_by(self, by: Self) -> bool {
        self.movement(by).is_some()
    }

    /// Whether a value in this unit can be this number: a finite one, or the silence of a level.
    pub(crate) fn takes(self, number: f64) -> bool {
        number.is_finite() || (self == Self::Decibels && number == f64::NEG_INFINITY)
    }

    /// How an amount in the other unit moves a number in this one. `None` if it cannot.
    pub(crate) const fn movement(self, by: Self) -> Option<Movement> {
        match (self, by) {
            (Self::Hertz, Self::Semitones) => Some(Movement::Semitones),
            (Self::Hertz | Self::Seconds | Self::QuarterNotes, Self::Octaves) => {
                Some(Movement::Octaves)
            }
            (Self::Hertz | Self::Seconds | Self::QuarterNotes, _) => None,
            // The derived `==` cannot be used in a constant function.
            _ if self as u8 == by as u8 => Some(Movement::Sum),
            _ => None,
        }
    }
}

/// For a setting that says in which unit a node works.
impl Choice for Unit {
    const ALL: &'static [Self] = &[
        Self::Plain,
        Self::Hertz,
        Self::Decibels,
        Self::Seconds,
        Self::QuarterNotes,
        Self::Semitones,
        Self::Octaves,
        Self::Degrees,
        Self::Ratio,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain number",
            Self::Hertz => "hertz",
            Self::Decibels => "decibels",
            Self::Seconds => "seconds",
            Self::QuarterNotes => "quarter notes",
            Self::Semitones => "semitones",
            Self::Octaves => "octaves",
            Self::Degrees => "degrees",
            Self::Ratio => "ratio",
        }
    }
}

impl fmt::Display for Unit {
    /// The name in plain words, such as "quarter notes".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

/// How an amount moves a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Movement {
    Sum,
    Semitones,
    Octaves,
}

impl Movement {
    /// The number after the movement. An amount of zero gives it back bit for bit. It stays where
    /// it is if there is no result, as for an amount that is not a number.
    pub(crate) fn apply(self, number: f64, amount: f64) -> f64 {
        let moved = match self {
            Self::Sum => number + amount,
            Self::Semitones => number * math::semitones_to_ratio(amount),
            Self::Octaves => number * math::exp2(amount),
        };
        if moved.is_nan() { number } else { moved }
    }

    /// The amount that leads from one number to a higher one.
    pub(crate) fn between(self, low: f64, high: f64) -> f64 {
        match self {
            Self::Sum => high - low,
            Self::Semitones => 12.0 * math::log2(high / low),
            Self::Octaves => math::log2(high / low),
        }
    }
}

/// A number whose unit the compiler knows, such as [`Hertz`].
///
/// The core implements it for each [`Unit`], and nobody else can.
pub trait Quantity: AnyQuantity + ParameterType {
    /// The unit of the number.
    const UNIT: Unit;
}

/// A [`Quantity`], or an `f64` for a number whose unit is found out while the program runs, as when
/// a setting decides it.
pub trait AnyQuantity:
    sealed::AnyQuantity + Copy + fmt::Debug + PartialOrd + Send + Sync + 'static + From<f64> + Into<f64>
{
}

mod sealed {
    use super::Unit;

    #[expect(unnameable_types, reason = "a name would let others implement it")]
    pub trait AnyQuantity {
        /// Whether it counts this.
        fn counts(unit: Unit) -> bool;

        /// The number as it moves in a straight line: a level as a ratio, all others as they are.
        fn on_line(self) -> f64;
    }
}

impl AnyQuantity for f64 {}

impl sealed::AnyQuantity for f64 {
    fn counts(_: Unit) -> bool {
        true
    }

    fn on_line(self) -> f64 {
        self
    }
}

macro_rules! quantities {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Default, Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(pub f64);

        impl Quantity for $name {
            const UNIT: Unit = Unit::$name;
        }

        impl AnyQuantity for $name {}

        impl From<f64> for $name {
            fn from(number: f64) -> Self {
                Self(number)
            }
        }

        impl From<$name> for f64 {
            fn from(quantity: $name) -> Self {
                quantity.0
            }
        }
    )*};
}

macro_rules! straight {
    ($($name:ident)*) => {$(
        impl sealed::AnyQuantity for $name {
            fn counts(unit: Unit) -> bool {
                unit == Self::UNIT
            }

            fn on_line(self) -> f64 {
                self.0
            }
        }
    )*};
}

straight! { Plain Hertz Seconds QuarterNotes Semitones Octaves Degrees Ratio }

impl sealed::AnyQuantity for Decibels {
    fn counts(unit: Unit) -> bool {
        unit == Self::UNIT
    }

    fn on_line(self) -> f64 {
        math::db_to_gain(self.0)
    }
}

/// The gain of a level: 1 for 0 dB, and 0 for silence.
///
/// So the gain of an edge can be written in decibels. An
/// [exponential](crate::curve::Shape::Exponential) way between two such gains is a straight line in
/// decibels.
impl From<Decibels> for Ratio {
    fn from(level: Decibels) -> Self {
        Self(math::db_to_gain(level.0))
    }
}

/// The level of a gain: 0 dB for 1, and silence for 0. A gain below 0 turns a sound over, which is as
/// loud as without the sign.
impl From<Ratio> for Decibels {
    fn from(gain: Ratio) -> Self {
        Self(math::gain_to_db(gain.0.abs()))
    }
}

quantities! {
    /// A number without a unit.
    Plain;
    /// A frequency.
    Hertz;
    /// A level. Minus infinity is silence.
    Decibels;
    /// A time on the clock.
    Seconds;
    /// A time in the music.
    QuarterNotes;
    /// An interval, a twelfth of an octave.
    Semitones;
    /// A doubling. Minus one is half.
    Octaves;
    /// A phase, 360 to a cycle.
    Degrees;
    /// How many times as much, such as a gain.
    Ratio;
}

/// How long something takes, on the clock or in the music.
///
/// It is the type of a parameter that takes both. The node always reads [`Seconds`]: the core turns
/// quarter notes into them at the tempo of the moment.
///
/// ```
/// use tonemill_core::parameter::{Key, Values};
/// use tonemill_core::unit::{QuarterNotes, Time};
///
/// const TIME: Key<Time> = Key::new("time");
///
/// // A dotted eighth, written in two ways.
/// let one = Values::new().with(TIME, Time::QuarterNotes(0.75));
/// let other = Values::new().with(TIME, QuarterNotes(0.75).into());
/// assert_eq!(one, other);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Time {
    /// In seconds.
    Seconds(f64),
    /// In quarter notes.
    QuarterNotes(f64),
}

/// How often something repeats, on the clock or in the music.
///
/// It is the type of a parameter that takes both. The node reads [`Hertz`], and can ask for the
/// [length of a cycle](crate::node::Stretch::cycle) in quarter notes if that is what was sent.
///
/// ```
/// use tonemill_core::unit::{Hertz, QuarterNotes, Rate};
///
/// // Three times a second, and once in a bar of four quarter notes.
/// let on_the_clock = Rate::Hertz(3.0);
/// let in_the_music = Rate::Cycle(QuarterNotes(4.0));
/// # assert_eq!((on_the_clock, in_the_music), (Hertz(3.0).into(), QuarterNotes(4.0).into()));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rate {
    /// In hertz.
    Hertz(f64),
    /// By the length of one cycle in the music. A smaller number is faster.
    Cycle(QuarterNotes),
}

impl From<Seconds> for Time {
    fn from(time: Seconds) -> Self {
        Self::Seconds(time.0)
    }
}

impl From<QuarterNotes> for Time {
    fn from(time: QuarterNotes) -> Self {
        Self::QuarterNotes(time.0)
    }
}

impl From<Hertz> for Rate {
    fn from(rate: Hertz) -> Self {
        Self::Hertz(rate.0)
    }
}

impl From<QuarterNotes> for Rate {
    fn from(cycle: QuarterNotes) -> Self {
        Self::Cycle(cycle)
    }
}

/// A fraction of a whole note, as musicians write lengths.
///
/// [`ALL`](Self::ALL) are those that have a name: from a whole note to a 64th, each also dotted and
/// as a triplet. They are the steps for a control of anything in [`QuarterNotes`]. Other fractions can
/// be written too, such as "5/16".
///
/// ```
/// use tonemill_core::unit::{NoteValue, QuarterNotes, Rate, Time};
///
/// let dotted: NoteValue = "1/8D".parse()?;
/// assert_eq!(dotted.length(), QuarterNotes(0.75));
/// assert_eq!("3/16".parse(), Ok(dotted));
/// let time = Time::from(dotted.length());
/// let rate = Rate::Cycle(dotted.length());
///
/// // For a control that shows what was sent.
/// let name = NoteValue::of(QuarterNotes(1.0 / 6.0)).map(|value| value.to_string());
/// assert_eq!(name.as_deref(), Some("1/16T"));
/// assert_eq!(NoteValue::of(QuarterNotes(0.8)), None);
/// # Ok::<(), tonemill_core::unit::NoteValueError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoteValue {
    /// These two have no common divisor.
    part: u32,
    whole: u32,
}

impl NoteValue {
    /// Those that have a name, from the shortest to the longest.
    pub const ALL: [Self; 21] = [
        Self::triplet(64),
        Self::plain(64),
        Self::triplet(32),
        Self::dotted(64),
        Self::plain(32),
        Self::triplet(16),
        Self::dotted(32),
        Self::plain(16),
        Self::triplet(8),
        Self::dotted(16),
        Self::plain(8),
        Self::triplet(4),
        Self::dotted(8),
        Self::plain(4),
        Self::triplet(2),
        Self::dotted(4),
        Self::plain(2),
        Self::triplet(1),
        Self::dotted(2),
        Self::plain(1),
        Self::dotted(1),
    ];

    const fn plain(whole: u32) -> Self {
        Self { part: 1, whole }
    }

    /// Half as long again.
    const fn dotted(whole: u32) -> Self {
        Self {
            part: 3,
            whole: 2 * whole,
        }
    }

    /// Three in the time of two.
    const fn triplet(whole: u32) -> Self {
        if whole == 1 {
            Self { part: 2, whole: 3 }
        } else {
            Self {
                part: 1,
                whole: whole / 2 * 3,
            }
        }
    }

    /// The one with a name that is so long, to the last digit. `None` for any other length.
    #[must_use]
    pub fn of(length: QuarterNotes) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.length() == length)
    }

    /// How long it is.
    #[must_use]
    pub fn length(self) -> QuarterNotes {
        QuarterNotes(4.0 * f64::from(self.part) / f64::from(self.whole))
    }
}

impl fmt::Display for NoteValue {
    /// The name, such as "1/8", "1/8D" and "1/16T", or a fraction for one that has none.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for whole in [1, 2, 4, 8, 16, 32, 64] {
            let kinds = [
                (Self::plain(whole), ""),
                (Self::dotted(whole), "D"),
                (Self::triplet(whole), "T"),
            ];
            if let Some((_, sign)) = kinds.iter().find(|(value, _)| value == self) {
                return f.pad(&format!("1/{whole}{sign}"));
            }
        }
        f.pad(&format!("{}/{}", self.part, self.whole))
    }
}

impl FromStr for NoteValue {
    type Err = NoteValueError;

    /// Reads a name or any other fraction, which can also be dotted or a triplet.
    fn from_str(text: &str) -> Result<Self, NoteValueError> {
        let (fraction, [more, less]) = match text.strip_suffix('D') {
            Some(dotted) => (dotted, [3, 2]),
            None => text
                .strip_suffix('T')
                .map_or((text, [1, 1]), |of| (of, [2, 3])),
        };
        let read = |digits: &str, times: u32| {
            let number: u32 = digits.parse().ok()?;
            number.checked_mul(times).filter(|number| *number > 0)
        };
        let value = fraction.split_once('/').and_then(|(part, whole)| {
            let (part, whole) = (read(part, more)?, read(whole, less)?);
            let (mut divisor, mut rest) = (part, whole);
            while rest > 0 {
                (divisor, rest) = (rest, divisor % rest);
            }
            Some(Self {
                part: part / divisor,
                whole: whole / divisor,
            })
        });
        value.ok_or(NoteValueError)
    }
}

/// A text that is no [`NoteValue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteValueError;

impl fmt::Display for NoteValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a note value is a fraction such as 1/8, 1/8D for a dotted one or 1/8T for a triplet",
        )
    }
}

impl Error for NoteValueError {}

//! What nodes share whose unit is a setting.

use tonemill_core::node::{CvOutput, NodeError, Place, Stretch};
use tonemill_core::parameter::{Description, DescriptionError, Key, Name};
use tonemill_core::unit::{
    Decibels, Degrees, Hertz, Octaves, Plain, Quantity, Ratio, Seconds, Semitones, Unit,
};
use tonemill_core::{Sample, math};

/// The setting for the unit of the CV, which begins at plain numbers.
pub const UNIT: Key<Unit> = Key::new("unit");

/// Describes [`UNIT`].
pub(super) fn unit(text: &'static str) -> Result<Description, NodeError> {
    Ok(Description::choice(UNIT, text, Unit::Plain)?)
}

/// Describes a value in a unit, with all that usually occurs in it.
pub(super) fn value(
    unit: Unit,
    name: &'static str,
    text: &'static str,
) -> Result<Description, NodeError> {
    let (range, step) = match unit {
        Unit::Hertz => {
            let range = Hertz(0.01)..=Hertz(40_000.0);
            let value = Description::number(Key::new(name), text, range, Hertz(440.0))?;
            return Ok(value.logarithmic()?.in_steps_of(Semitones(1.0))?);
        }
        Unit::Decibels => ([f64::NEG_INFINITY, 24.0], 0.1),
        Unit::Seconds => ([0.0, 60.0], 0.001),
        Unit::QuarterNotes => ([0.0, 64.0], 0.0),
        Unit::Semitones => ([-48.0, 48.0], 1.0),
        Unit::Octaves => ([-10.0, 10.0], 0.1),
        Unit::Degrees => ([-360.0, 360.0], 1.0),
        Unit::Ratio => ([-4.0, 4.0], 0.01),
        _ => ([-1.0, 1.0], 0.01),
    };
    linear(unit, name, text, range, step, 0.0)
}

/// Describes an amount in a unit, below zero as well as above, for what is multiplied or added.
pub(super) fn amount(
    unit: Unit,
    name: &'static str,
    text: &'static str,
    default: f64,
) -> Result<Description, NodeError> {
    let (most, step) = match unit {
        Unit::Hertz => (40_000.0, 1.0),
        Unit::Degrees => (360.0, 1.0),
        _ => (100.0, 0.01),
    };
    linear(unit, name, text, [-most, most], step, default)
}

/// Describes how much 1 in a unit becomes as a plain number, which begins at 1. It can be below zero as
/// well.
pub(super) fn share(
    unit: Unit,
    name: &'static str,
    text: &'static str,
) -> Result<Description, NodeError> {
    let (most, step) = match unit {
        Unit::Hertz => (1.0, 0.000_01),
        Unit::Decibels | Unit::Semitones | Unit::Degrees => (10.0, 0.001),
        Unit::Seconds => (1_000.0, 0.01),
        _ => (100.0, 0.01),
    };
    linear(Unit::Plain, name, text, [-most, most], step, 1.0)
}

fn linear(
    unit: Unit,
    name: &'static str,
    text: &'static str,
    range: [f64; 2],
    step: f64,
    default: f64,
) -> Result<Description, NodeError> {
    fn of<Q: Quantity>(value: Description, step: f64) -> Result<Description, DescriptionError> {
        value.in_steps_of(Q::from(step))
    }
    let in_steps = match unit {
        Unit::Hertz => of::<Hertz>,
        Unit::Decibels => of::<Decibels>,
        Unit::Seconds => of::<Seconds>,
        // The lengths of notes are not evenly spaced.
        Unit::QuarterNotes => |value, _| Ok(value),
        Unit::Semitones => of::<Semitones>,
        Unit::Octaves => of::<Octaves>,
        Unit::Degrees => of::<Degrees>,
        Unit::Ratio => of::<Ratio>,
        _ => of::<Plain>,
    };
    let [low, high] = range;
    let value = Description::number_in(unit, Name(name), text, low..=high, default)?;
    Ok(in_steps(value, step)?)
}

/// Gives CV in a unit that a setting decides. What gets too large for the sample type is held at the
/// largest number there is, and only a level can be silent.
pub(super) fn give<S: Sample>(
    stretch: &mut Stretch<'_, S>,
    output: Place<CvOutput<f64>>,
    unit: Unit,
    value: f64,
) {
    let is_silence = unit == Unit::Decibels && value == f64::NEG_INFINITY;
    let most = S::MAX.into();
    stretch.set_cv(
        output,
        if is_silence {
            value
        } else {
            math::clamp(value, -most, most)
        },
    );
}

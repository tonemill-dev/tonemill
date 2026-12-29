//! A node that gives one value.

use tonemill_core::Sample;
use tonemill_core::node::{
    CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Quantity, Unit};

use super::units;
pub use super::units::UNIT;

/// The name of the type.
pub const NAME: &str = "constant";
/// The output for the value, in the unit that is set.
pub const OUT: Key<CvOutput<f64>> = Key::new("out");

const VALUE: &str = "value";

/// The parameter for the value, in the unit that is set. It begins at 0, or at 440 Hz.
///
/// | Unit | From | To |
/// |---|---|---|
/// | Plain number | -1 | 1 |
/// | Hertz | 0.01 | 40,000 |
/// | Decibels | Silence | 24 |
/// | Seconds | 0 | 60 |
/// | Quarter notes | 0 | 64 |
/// | Semitones | -48 | 48 |
/// | Octaves | -10 | 10 |
/// | Degrees | -360 | 360 |
/// | Ratio | -4 | 4 |
///
/// The gain of an edge takes it further.
///
/// ```
/// use tonemill_core::graph::NodeSpec;
/// use tonemill_core::unit::{Hertz, Unit};
/// use tonemill_nodes::control::constant;
///
/// let concert_pitch = NodeSpec::new(constant::NAME)
///     .with_setting(constant::UNIT, Unit::Hertz)
///     .with_value(constant::value(), Hertz(442.0));
/// ```
#[must_use]
pub const fn value<Q: Quantity>() -> Key<Q> {
    Key::new(VALUE)
}

/// Gives one value as CV, for as many parameters as edges lead to.
///
/// So one knob turns all of them, and a curve moves them together.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Constant;

impl NodeType for Constant {
    type Settings = Unit;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Gives one value, so that a single knob can turn several others."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([units::unit(
            "What the value counts, such as hertz or decibels.",
        )?])?)
    }

    fn read(&self, settings: &Values) -> Result<Unit, NodeError> {
        Ok(settings.get(UNIT)?)
    }

    fn describe(&self, unit: &Unit, _: &Session) -> Result<NodeDescription, NodeError> {
        let value: Description = units::value(*unit, VALUE, "The value that it gives.")?;
        Ok(NodeDescription::new()
            .with_cv_output_in(*unit, OUT, "The value that it gives.")
            .with_parameters(Descriptions::parameters([value])?))
    }
}

impl<S: Sample> MakeNode<S> for Constant {
    fn make(&self, _: &Unit, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            value: start.place(Key::<f64>::new(VALUE))?,
            output: start.place(OUT)?,
        })
    }
}

/// A [`Constant`] in a graph.
#[derive(Debug)]
struct Running {
    value: Place<f64>,
    output: Place<CvOutput<f64>>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        stretch.set_cv(self.output, stretch.number(self.value).now);
    }
}

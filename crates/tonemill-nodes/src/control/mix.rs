//! A node that adds up CV.

use tonemill_core::Sample;
use tonemill_core::node::{
    CvInputs, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session,
    Start, Stretch,
};
use tonemill_core::parameter::{Descriptions, Key, Values};
use tonemill_core::unit::Unit;

use super::units;
pub use super::units::UNIT;

/// The name of the type.
pub const NAME: &str = "cv mix";
/// The values that it adds up. There can be any number of them, each at a [place](Key::at) of its own.
pub const IN: Key<CvInputs<f64>> = Key::new("in");
/// The output for the sum, in the unit that is set.
pub const OUT: Key<CvOutput<f64>> = Key::new("out");

/// Adds up CV, in the order of the numbers of its inputs.
///
/// The gain of an edge that leads to it says how much each counts. Without any input the sum is 0.
/// Levels in decibels are added as numbers, as when gains follow each other: once one of them is
/// silent, the sum is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MixCv;

impl NodeType for MixCv {
    type Settings = Unit;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Adds up several values, so that all of them move the same thing."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([units::unit(
            "What the values count, which is the same for all of them.",
        )?])?)
    }

    fn read(&self, settings: &Values) -> Result<Unit, NodeError> {
        Ok(settings.get(UNIT)?)
    }

    fn describe(&self, unit: &Unit, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_cv_inputs_in(*unit, IN, "One of any number of values to add up.")
            .with_cv_output_in(*unit, OUT, "The sum of all values."))
    }
}

impl<S: Sample> MakeNode<S> for MixCv {
    fn make(&self, unit: &Unit, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            unit: *unit,
            inputs: start.place(IN)?,
            output: start.place(OUT)?,
        })
    }
}

/// A [`MixCv`] in a graph.
#[derive(Debug)]
struct Running {
    unit: Unit,
    inputs: Place<CvInputs<f64>>,
    output: Place<CvOutput<f64>>,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let values = stretch.cvs(self.inputs);
        let sum = values.fold(0.0, |sum, (_, value)| sum + value.now);
        // Levels so large that their sum is infinite still end at one that is silent.
        let sum = if sum.is_nan() { f64::NEG_INFINITY } else { sum };
        units::give(stretch, self.output, self.unit, sum);
    }
}

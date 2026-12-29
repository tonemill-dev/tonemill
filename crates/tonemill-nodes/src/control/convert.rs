//! A node that brings CV into another unit.

use tonemill_core::node::{
    CvInput, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session, Start,
    Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Quantity, Ratio, Semitones, Unit};
use tonemill_core::{Flicks, Sample, math};

use super::units;

/// The name of the type.
pub const NAME: &str = "cv convert";
/// The value to convert, in the unit [`FROM`].
pub const IN: Key<CvInput<f64>> = Key::new("in");
/// The output for the converted value, in the unit [`TO`].
pub const OUT: Key<CvOutput<f64>> = Key::new("out");
/// The setting for the unit of what comes in, which begins at plain numbers.
pub const FROM: Key<Unit> = Key::new("from");
/// The setting for the unit of what comes out, which begins at plain numbers.
pub const TO: Key<Unit> = Key::new("to");
/// The parameter for the frequency that counts as 0 semitones, from 1 Hz to 20 kHz. It begins at
/// 440 Hz, and is there between hertz and semitones only.
pub const REFERENCE: Key<Hertz> = Key::new("reference");

const SCALE: &str = "scale";
const OFFSET: &str = "offset";

/// What silence counts as where it has to become a finite number, in decibels. A
/// [follower](super::follower) gives no lower level but silence.
const SILENCE: f64 = -300.0;

/// The parameter for how much a value of 1 becomes, in the unit of what comes out. It begins at 1, and
/// is there where plain numbers come in or go out, as is [`offset`].
///
/// From plain numbers both go from -100 to 100, in hertz from -40,000 to 40,000, and in degrees from
/// -360 to 360. Into plain numbers, an offset goes from -100 to 100 too, and a scale as far as the unit
/// of what comes in asks for:
///
/// | A value of 1 | The scale goes up to, below zero as well |
/// |---|---|
/// | Hertz | 1 |
/// | Decibels, semitones, degrees | 10 |
/// | Seconds | 1,000 |
/// | Any other | 100 |
#[must_use]
pub const fn scale<Q: Quantity>() -> Key<Q> {
    Key::new(SCALE)
}

/// The parameter for what a value of 0 becomes, in the unit of what comes out. It begins at 0.
#[must_use]
pub const fn offset<Q: Quantity>() -> Key<Q> {
    Key::new(OFFSET)
}

/// Brings CV into another unit.
///
/// | From | To | |
/// |---|---|---|
/// | Hertz | Semitones | The interval above a [reference](REFERENCE), and back |
/// | Decibels | Ratio | The gain of a level, and back |
/// | Seconds | Quarter notes | At the tempo of the moment, and back |
/// | Plain number | Any unit | By a [`scale`] and an [`offset`], and back in the same way |
///
/// All other pairs are refused.
///
/// A plain number needs no scale to move a parameter: the gain of the edge says how far 1 moves it, in
/// the unit by which it is moved, such as semitones for a frequency. A scale and an offset say which
/// values become 0 and 1. For a filter that opens with a sound, a level becomes a plain number by a
/// scale of 0.025 and an offset of 1: 0 at -40 dB, and 1 at 0 dB. A gain of 24 semitones on the edge to
/// the cutoff then opens it by two octaves.
///
/// On the way into a plain number, silence counts as -300 dB, as does every level below that. So the
/// filter closes as far as it can. Where silence should leave it at its own value, the level becomes a
/// ratio first, which is 0 then.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ConvertCv;

/// The settings of a [`ConvertCv`].
#[derive(Debug, Clone)]
pub struct Settings {
    from: Unit,
    to: Unit,
    way: Way,
}

/// How a value gets from one unit into the other.
#[derive(Debug, Clone, Copy)]
enum Way {
    HertzToSemitones,
    SemitonesToHertz,
    DecibelsToRatio,
    RatioToDecibels,
    SecondsToQuarterNotes,
    QuarterNotesToSeconds,
    Scaled,
}

impl Way {
    fn between(from: Unit, to: Unit) -> Option<Self> {
        Some(match (from, to) {
            (Unit::Plain, _) | (_, Unit::Plain) => Self::Scaled,
            (Unit::Hertz, Unit::Semitones) => Self::HertzToSemitones,
            (Unit::Semitones, Unit::Hertz) => Self::SemitonesToHertz,
            (Unit::Decibels, Unit::Ratio) => Self::DecibelsToRatio,
            (Unit::Ratio, Unit::Decibels) => Self::RatioToDecibels,
            (Unit::Seconds, Unit::QuarterNotes) => Self::SecondsToQuarterNotes,
            (Unit::QuarterNotes, Unit::Seconds) => Self::QuarterNotesToSeconds,
            _ => return None,
        })
    }
}

impl NodeType for ConvertCv {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Brings a value into another unit, such as decibels into a ratio."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let unit = |key, text| Description::choice(key, text, Unit::Plain);
        Ok(Descriptions::settings([
            unit(FROM, "What the value counts that comes in.")?,
            unit(TO, "What the value counts that comes out.")?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let (from, to) = (settings.get(FROM)?, settings.get(TO)?);
        let way = Way::between(from, to).ok_or_else(|| {
            NodeError::refused(TO, format!("there is no way from {from} to {to}"))
        })?;
        Ok(Settings { from, to, way })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let Settings { from, to, way } = *settings;
        let parameters = match way {
            Way::HertzToSemitones | Way::SemitonesToHertz => {
                let range = Hertz(1.0)..=Hertz(20_000.0);
                let text = "The frequency that counts as 0 semitones.";
                let reference = Description::number(REFERENCE, text, range, Hertz(440.0))?;
                vec![reference.logarithmic()?.in_steps_of(Semitones(1.0))?]
            }
            Way::Scaled => {
                let text = "How much a value of 1 becomes.";
                let scale = if to == Unit::Plain {
                    units::share(from, SCALE, text)?
                } else {
                    units::amount(to, SCALE, text, 1.0)?
                };
                let offset = units::amount(to, OFFSET, "What a value of 0 becomes.", 0.0)?;
                vec![scale, offset]
            }
            _ => Vec::new(),
        };
        Ok(NodeDescription::new()
            .with_cv_input_in(from, IN, "The value to convert.")
            .with_cv_output_in(to, OUT, "The same value in the other unit.")
            .with_parameters(Descriptions::parameters(parameters)?))
    }
}

impl<S: Sample> MakeNode<S> for ConvertCv {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let conversion = match settings.way {
            Way::HertzToSemitones => Conversion::HertzToSemitones(start.place(REFERENCE)?),
            Way::SemitonesToHertz => Conversion::SemitonesToHertz(start.place(REFERENCE)?),
            Way::DecibelsToRatio => Conversion::DecibelsToRatio,
            Way::RatioToDecibels => Conversion::RatioToDecibels,
            Way::SecondsToQuarterNotes => Conversion::SecondsToQuarterNotes,
            Way::QuarterNotesToSeconds => Conversion::QuarterNotesToSeconds,
            Way::Scaled => Conversion::Scaled {
                scale: start.place(Key::<f64>::new(SCALE))?,
                offset: start.place(Key::<f64>::new(OFFSET))?,
                lowest: if settings.from == Unit::Decibels {
                    SILENCE
                } else {
                    f64::MIN
                },
            },
        };
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            unit: settings.to,
            conversion,
        })
    }
}

/// A [`Way`] with the parameters that it takes.
#[derive(Debug, Clone, Copy)]
enum Conversion {
    HertzToSemitones(Place<Hertz>),
    SemitonesToHertz(Place<Hertz>),
    DecibelsToRatio,
    RatioToDecibels,
    SecondsToQuarterNotes,
    QuarterNotesToSeconds,
    Scaled {
        scale: Place<f64>,
        offset: Place<f64>,
        /// What every lower value counts as.
        lowest: f64,
    },
}

/// A [`ConvertCv`] in a graph.
#[derive(Debug)]
struct Running {
    input: Place<CvInput<f64>>,
    output: Place<CvOutput<f64>>,
    /// That of what comes out.
    unit: Unit,
    conversion: Conversion,
}

impl<S: Sample> Node<S> for Running {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let value = stretch.cv(self.input).now;
        let converted = match self.conversion {
            Conversion::HertzToSemitones(reference) => {
                let Hertz(reference) = stretch.parameter(reference).now;
                // Nothing is infinitely far below, so what is not above 0 Hz is only very far.
                let ratio = math::max(value / reference, f64::MIN_POSITIVE);
                math::ratio_to_semitones(ratio)
            }
            Conversion::SemitonesToHertz(reference) => {
                let Hertz(reference) = stretch.parameter(reference).now;
                reference * math::semitones_to_ratio(value)
            }
            Conversion::DecibelsToRatio => Ratio::from(Decibels(value)).into(),
            Conversion::RatioToDecibels => Decibels::from(Ratio(value)).into(),
            Conversion::SecondsToQuarterNotes => value / quarter_note(stretch),
            Conversion::QuarterNotesToSeconds => value * quarter_note(stretch),
            Conversion::Scaled {
                scale,
                offset,
                lowest,
            } => math::max(value, lowest) * stretch.number(scale).now + stretch.number(offset).now,
        };
        units::give(stretch, self.output, self.unit, converted);
    }
}

/// How many seconds a quarter note lasts at the end of a stretch.
fn quarter_note<S: Sample>(stretch: &Stretch<'_, S>) -> f64 {
    let end = stretch.sample() + stretch.frames() as u64;
    let transports = stretch.transports();
    let tempo = transports
        .at_end()
        .tempo(Flicks::from_sample(end, stretch.session().rate()));
    60_000.0 / f64::from(tempo.milli_bpm())
}

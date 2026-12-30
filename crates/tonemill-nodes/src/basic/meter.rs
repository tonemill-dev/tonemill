//! A node that tells how loud sound is.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, CvOutput, MakeNode, Node,
    NodeDescription, NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Seconds};
use tonemill_core::{Sample, math};

pub use crate::common::{IN, OUT};
use crate::common::{activity, count, steps_per_second};
use crate::dynamics::decibels;
use crate::tools::{MeanLevel, Memory, QUIETEST};

/// The name of the type.
pub const NAME: &str = "meter";
/// The output for the peak: the highest sample of all channels.
pub const PEAK: Key<CvOutput<Decibels>> = Key::new("peak");
/// The output for the mean level of the loudest channel. A sine at full scale has 0 dB.
pub const MEAN: Key<CvOutput<Decibels>> = Key::new("mean");
/// The setting for the time in which the mean level goes 63% of the way to a new one: 0.3 seconds
/// unless a graph says otherwise.
pub const MEAN_TIME: Key<Seconds> = Key::new("mean time");
/// The parameter for the time in which the peak falls by 20 dB. It begins at 1.7 seconds.
pub const FALL: Key<Seconds> = Key::new("fall");

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);
/// The lowest tone whose mean level stands still, in hertz.
const LOWEST_TONE: f64 = 30.0;

/// Passes sound on unchanged, and gives its peak and its mean level as CV.
///
/// The peak rises at once and falls slowly, as eyes need it. The wave between the samples can be
/// higher than all of them: [`TruePeak`](crate::tools::TruePeak) finds that. In silence both levels
/// go down to minus infinity.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Meter;

/// The settings of a [`Meter`].
#[derive(Debug, Clone)]
pub struct Settings {
    mean_time: Seconds,
}

impl NodeType for Meter {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Tells how loud sound is, and passes it on unchanged."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Seconds(0.01)..=Seconds(10.0);
        let mean_time = Description::number(
            MEAN_TIME,
            "A longer time makes the average level calmer, and a shorter one lets it move \
             faster.",
            range,
            Seconds(0.3),
        )?
        .in_steps_of(Seconds(0.01))?;
        Ok(Descriptions::settings([mean_time.logarithmic()?])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            mean_time: settings.get(MEAN_TIME)?,
        })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Seconds(0.1)..=Seconds(10.0);
        let fall = Description::number(
            FALL,
            "How long the peak level takes to drop by 20 dB, which is easier to read when it \
             is longer.",
            range,
            Seconds(1.7),
        )?
        .in_steps_of(Seconds(0.1))?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to measure.", Channels::OfNode)
            .with_audio_output(OUT, "The same sound, unchanged.", Channels::OfNode)
            .with_cv_output_from(
                PEAK,
                "The highest level of all channels, which rises at once and falls slowly.",
                SILENCE,
            )
            .with_cv_output_from(
                MEAN,
                "The average level of the loudest channel, which is close to how loud it seems.",
                SILENCE,
            )
            .with_parameters(Descriptions::parameters([fall.logarithmic()?])?))
    }
}

impl<S: Sample> MakeNode<S> for Meter {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let channels = count(start, IN)?;
        let Seconds(mean_time) = settings.mean_time;
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            peak_output: start.place(PEAK)?,
            mean_output: start.place(MEAN)?,
            fall: start.place(FALL)?,
            peak: S::ZERO,
            mean: MeanLevel::new(channels, session.rate(), mean_time, LOWEST_TONE),
            levels: vec![S::ZERO; session.step().samples()].into(),
        })
    }
}

/// A [`Meter`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    peak_output: Place<CvOutput<Decibels>>,
    mean_output: Place<CvOutput<Decibels>>,
    fall: Place<Seconds>,
    peak: S,
    mean: MeanLevel,
    /// The mean power at each sample of a stretch.
    levels: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let Seconds(fall) = controls.parameter(self.fall).now;
        let steps = fall * steps_per_second(controls.session());
        self.peak *= S::from_f64(math::db_to_gain(-20.0 / steps));
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        if !stretch.is_silent(self.input) {
            let mut output = stretch.output(self.output);
            for (output, input) in output.channels_mut().zip(input.channels()) {
                output.copy_from_slice(input);
                self.peak = input
                    .iter()
                    .fold(self.peak, |peak, sample| math::max(sample.abs(), peak));
            }
        }
        let levels = &mut self.levels[..input.frames()];
        self.mean.process(input.channels(), levels);
        // The level in decibels doubles it, and that has to be a number as well.
        let mean = math::min(levels[levels.len() - 1], S::MAX * S::from_f64(0.5));
        // What is forgotten at the end of the step is silence already, as the node may rest then. The
        // mean is kept with more digits, so what lies just below the limit can be rounded up to it.
        let shown = |level: S, least: f64| {
            if level <= S::from_f64(least) {
                0.0
            } else {
                level.into()
            }
        };
        let peak = shown(self.peak, QUIETEST);
        stretch.set_cv(self.peak_output, Decibels(math::gain_to_db(peak)));
        stretch.set_cv(self.mean_output, decibels(shown(mean, QUIETEST * QUIETEST)));
    }

    fn go_on_from(&mut self, old: &Self) {
        self.peak = math::max(self.peak, old.peak);
        self.mean.go_on_from(&old.mean);
    }

    fn end_step(&mut self) -> Activity {
        let is_silent = self.mean.end_step() && self.peak.into() < QUIETEST;
        if is_silent {
            self.peak = S::ZERO;
        }
        activity(is_silent)
    }
}

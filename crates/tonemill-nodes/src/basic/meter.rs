//! A node that tells how loud sound is.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, CvOutput, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Seconds};
use tonemill_core::{Sample, math};

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{activity, count, describe_layout, steps_per_second};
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
    channels: Channels,
    mean_time: Seconds,
}

impl NodeType for Meter {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Seconds(0.01)..=Seconds(10.0);
        let mean_time = Description::number(MEAN_TIME, "Mean over", range, Seconds(0.3))?;
        Ok(Descriptions::settings([
            describe_layout()?,
            mean_time.logarithmic()?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            channels: settings.get(LAYOUT)?,
            mean_time: settings.get(MEAN_TIME)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let range = Seconds(0.1)..=Seconds(10.0);
        let fall = Description::number(FALL, "Peak falls 20 dB in", range, Seconds(1.7))?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, settings.channels)
            .with_cv_output_from(PEAK, SILENCE)
            .with_cv_output_from(MEAN, SILENCE)
            .with_parameters(Descriptions::parameters([fall.logarithmic()?])?))
    }
}

impl<S: Sample> MakeNode<S> for Meter {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let channels = count(settings.channels, session);
        let Seconds(mean_time) = settings.mean_time;
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            peak_output: start.place(PEAK)?,
            mean_output: start.place(MEAN)?,
            fall: start.place(FALL)?,
            peak: S::ZERO,
            mean: MeanLevel::new(channels, session.rate(), mean_time),
            levels: vec![S::ZERO; session.step().samples()].into(),
            is_silent: true,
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
    is_silent: bool,
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if self.is_silent && stretch.is_silent(self.input) {
            return;
        }
        self.is_silent = false;
        if stretch.offset() == 0 {
            let Seconds(fall) = stretch.parameter(self.fall).now;
            let steps = fall * steps_per_second(stretch.session());
            self.peak *= S::from_f64(math::db_to_gain(-20.0 / steps));
        }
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
        // What is forgotten at the end of the step is silence already, as the node may rest then.
        let shown = |level: S, least: f64| {
            let level = level.into();
            if level < least { 0.0 } else { level }
        };
        let peak = shown(self.peak, QUIETEST);
        stretch.set_cv(self.peak_output, Decibels(math::gain_to_db(peak)));
        stretch.set_cv(self.mean_output, decibels(shown(mean, QUIETEST * QUIETEST)));
    }

    fn end_step(&mut self) -> Activity {
        if !self.is_silent {
            self.is_silent = self.mean.end_step() && self.peak.into() < QUIETEST;
            if self.is_silent {
                self.peak = S::ZERO;
            }
        }
        activity(self.is_silent)
    }
}

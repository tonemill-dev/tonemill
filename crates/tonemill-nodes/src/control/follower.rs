//! A node that follows how loud sound is.

use std::f64::consts::SQRT_2;

use tonemill_core::node::{
    Activity, AudioInput, Channels, Controls, CvOutput, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Seconds};
use tonemill_core::{Sample, math};

pub use crate::common::IN;
use crate::common::{Latest, activity, count, steps_per_second};
use crate::dynamics::{MEAN_TIME, kept};
pub use crate::tools::Detector;
use crate::tools::{MeanLevel, Memory, QUIETEST};

/// The name of the type.
pub const NAME: &str = "follower";
/// The output for the level. A sine at full scale has 0 dB, and silence minus infinity.
pub const LEVEL: Key<CvOutput<Decibels>> = Key::new("level");
/// The setting for the kind of level that it follows, which begins as [`Detector::MeanLevel`].
pub const DETECTOR: Key<Detector> = Key::new("detector");
/// The parameter for the time in which it goes 63% of the way up to a louder sound, from 0.1 ms to 1
/// second. It begins at 0.01.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for the time in which it goes 63% of the way down, from 1 ms to 10 seconds. It begins
/// at 0.2. Down to silence, a level falls evenly by 8.7 dB in this time.
pub const RELEASE: Key<Seconds> = Key::new("release");

/// The lowest tone whose mean level stands still, in hertz.
const LOWEST_TONE: f64 = 30.0;

/// Gives the level of a sound in any layout as CV in decibels, by its loudest channel.
///
/// Attack and release move the level itself and not its decibels, as in a circuit. So it rises fast out
/// of silence, and falls evenly in decibels.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Follower;

/// The settings of a [`Follower`].
#[derive(Debug, Clone)]
pub struct Settings {
    detector: Detector,
}

impl NodeType for Follower {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Follows how loud a sound is, so that this can move something else."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let detector = Description::choice(
            DETECTOR,
            "The mean level is close to how loud a sound seems, and peaks show each stroke.",
            Detector::default(),
        )?;
        Ok(Descriptions::settings([detector])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            detector: settings.get(DETECTOR)?,
        })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let seconds = |key, text, low, high, default, step| -> Result<_, NodeError> {
            let range = Seconds(low)..=Seconds(high);
            let time = Description::number(key, text, range, Seconds(default))?;
            Ok(time.logarithmic()?.in_steps_of(Seconds(step))?)
        };
        let attack = seconds(
            ATTACK,
            "How fast it follows a sound that gets louder.",
            0.0001,
            1.0,
            0.01,
            0.0001,
        )?;
        let release = seconds(
            RELEASE,
            "How fast it follows a sound that gets quieter.",
            0.001,
            10.0,
            0.2,
            0.001,
        )?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to follow.", Channels::OfNode)
            .with_cv_output_from(
                LEVEL,
                "How loud the loudest channel is.",
                Decibels(f64::NEG_INFINITY),
            )
            .with_parameters(Descriptions::parameters([attack, release])?))
    }
}

impl<S: Sample> MakeNode<S> for Follower {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let mean = match settings.detector {
            Detector::MeanLevel => {
                let channels = count(start, IN)?;
                Some(MeanLevel::new(
                    channels,
                    session.rate(),
                    MEAN_TIME,
                    LOWEST_TONE,
                ))
            }
            Detector::Peaks => None,
        };
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(LEVEL)?,
            attack: start.place(ATTACK)?,
            release: start.place(RELEASE)?,
            mean,
            powers: vec![S::ZERO; session.step().samples()].into(),
            paces: Latest::new([Seconds(0.0); 2], |_| [0.0; 2]),
            peak: S::ZERO,
            level: 0.0,
            next: 0.0,
        })
    }
}

/// A [`Follower`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<CvOutput<Decibels>>,
    attack: Place<Seconds>,
    release: Place<Seconds>,
    /// `None` if it follows peaks.
    mean: Option<MeanLevel>,
    /// The mean power at each sample of a stretch.
    powers: Box<[S]>,
    /// What is kept in a control step of the way up and of the way down.
    paces: Latest<[Seconds; 2], [f64; 2]>,
    /// The highest sample of this control step, if it follows peaks.
    peak: S,
    /// The level at the end of the control step before, and of this one. A sine at full scale has 1.
    level: f64,
    next: f64,
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let steps = steps_per_second(controls.session());
        let times = [self.attack, self.release].map(|place| controls.parameter(place).now);
        self.paces
            .get(times, |times| times.map(|Seconds(time)| kept(time, steps)));
        self.peak = S::ZERO;
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let input = stretch.input(self.input);
        let heard = if let Some(mean) = &mut self.mean {
            let powers = &mut self.powers[..input.frames()];
            mean.process(input.channels(), powers);
            let power = powers.last().copied().unwrap_or(S::ZERO);
            // Half of the square of the peak of a sine. Twice as much could be too large.
            SQRT_2 * math::min(power, S::MAX).into().sqrt()
        } else {
            for channel in input.channels() {
                self.peak = math::max(self.peak, highest(channel));
            }
            self.peak.into()
        };
        let [attack, release] = self.paces.value();
        let kept = if heard > self.level { attack } else { release };
        let next = heard + (self.level - heard) * kept;
        self.next = if next < QUIETEST { 0.0 } else { next };
        stretch.set_cv(self.output, Decibels(math::gain_to_db(self.next)));
    }

    fn go_on_from(&mut self, old: &Self) {
        if let (Some(own), Some(old)) = (&mut self.mean, &old.mean) {
            own.go_on_from(old);
        }
        self.level = math::max(self.level, old.level);
    }

    fn end_step(&mut self) -> Activity {
        self.level = self.next;
        let is_forgotten = self.mean.as_mut().is_none_or(MeanLevel::end_step);
        activity(is_forgotten && self.level == 0.0)
    }
}

/// The highest sample of a sound. Four lanes let the compiler compute them side by side.
fn highest<S: Sample>(sound: &[S]) -> S {
    let mut lanes = [S::ZERO; 4];
    let chunks = sound.chunks_exact(4);
    let rest = chunks.remainder();
    for samples in chunks {
        for (lane, sample) in lanes.iter_mut().zip(samples) {
            *lane = math::max(*lane, sample.abs());
        }
    }
    let all = lanes.iter().chain(rest);
    all.fold(S::ZERO, |highest, sample| math::max(highest, sample.abs()))
}

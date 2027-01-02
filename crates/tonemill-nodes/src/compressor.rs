//! An effect that evens out levels.

#[cfg(feature = "presets")]
mod presets;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, CvOutput, MakeNode, Node,
    NodeDescription, NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, DescriptionError, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{AudioBuffer, Sample, math};

use crate::common::{Delayed, Steering, activity, count, samples};
pub use crate::common::{IN, OUT};
use crate::dynamics::{Follower, MEAN_TIME, Pace, Threshold, gain, kept};
pub use crate::tools::Detector;
use crate::tools::{Band, Filter, FilterKind, MeanLevel, Memory, MovingBand, PeakLevel};

/// The name of the type.
pub const NAME: &str = "compressor";
/// Another sound that the compressor can listen to, in any layout.
pub const SIDECHAIN: Key<AudioInput> = Key::new("sidechain");
/// The gain that the reduction takes, in decibels: 0 without any, and below it otherwise. The
/// make-up gain and the mix are not in it.
pub const REDUCTION: Key<CvOutput<Decibels>> = Key::new("reduction");
/// The setting for how far ahead it hears the sound, from 0 to 20 ms. It begins at 0. The sound is
/// late by as much. So a pad can make room before a kick begins.
pub const LOOK_AHEAD: Key<Seconds> = Key::new("look ahead");
/// The setting for the kind of level it goes by, which begins as [`Detector::MeanLevel`]. It is that of
/// the loudest channel but those for low effects. Finding peaks takes some time, by which the sound is
/// late.
pub const DETECTOR: Key<Detector> = Key::new("detector");
/// The parameter for the level from which on sound is reduced, from -60 to 0 dB. It begins at -18.
/// A sine at full scale has 0.
pub const THRESHOLD: Key<Decibels> = Key::new("threshold");
/// The parameter for how many decibels more have to come in for one more to come out, from 1 to 20.
/// It begins at 2.
pub const RATIO: Key<Plain> = Key::new("ratio");
/// The parameter for the width of the bend around the threshold, from 0 to 24 dB. It begins at 6.
pub const KNEE: Key<Decibels> = Key::new("knee");
/// The parameter for the time in which 63% of a reduction is reached, from 0.1 to 500 ms. It begins
/// at 10 ms.
///
/// The level that it goes by takes a while as well. At 0.1 ms, a tone of 1 kHz that begins is
/// reduced by 63% after 2 ms with [`Detector::MeanLevel`], and after 0.5 ms with
/// [`Detector::Peaks`]. Where the first moment of a stroke matters, as for drums that are mixed with
/// a flattened copy, peaks are the right ones.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for the time in which 63% of a reduction is gone, from 10 ms to 5 s. It begins at
/// 100 ms.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// The parameter for the gain that makes up for the reduction, from 0 to 24 dB. It begins at 0.
pub const MAKE_UP: Key<Decibels> = Key::new("make-up");
/// The parameter for how much of the sound is compressed. The rest stays as it came. It begins with
/// all of it. Where another sound pushes this one down, it sets how deep: with half of it, never by
/// more than 6 dB.
pub const MIX: Key<Ratio> = Key::new("mix");
/// The parameter for the frequency from which down it hears less, from 5 Hz, where it begins, to
/// 1 kHz. What it gives out keeps its lows.
pub const SIDECHAIN_LOW_CUT: Key<Hertz> = Key::new("sidechain low cut");
/// The parameter that lets it listen to the [`SIDECHAIN`]. It begins switched off, also where
/// something is connected there.
pub const EXTERNAL: Key<bool> = Key::new("external");
/// The parameter that adds a slow stage, which takes over what a lasting sound asks for. It begins
/// switched off.
pub const SLOW_STAGE: Key<bool> = Key::new("slow stage");
/// The parameter for the time in which the slow stage takes over 63%, from 0.1 to 10 s. It begins
/// at 1.5 s.
pub const SLOW_STAGE_ATTACK: Key<Seconds> = Key::new("slow stage attack");
/// The parameter for the time in which it lets go of 63%, from 0.1 to 30 s. It begins at 12 s.
pub const SLOW_STAGE_RELEASE: Key<Seconds> = Key::new("slow stage release");

/// Reduces loud sound, to even out levels, to make room for another sound, or to hold a mix
/// together.
///
/// Every channel gets the same gain, so that the image does not move. One for low effects, as in 5.1,
/// gets it too, but its own level counts for nothing, here as in a sidechain. Sound below the knee
/// passes bit for bit, only later by the latency, as long as there is no make-up gain. Its defaults
/// are gentle and not neutral.
///
/// The gain bends sound as little as it can: with an attack of 1 ms and a ratio of 4, a steady tone
/// or a burst leaves no false tone above -100 dB, but for one within 50 Hz of a tone at a quarter of
/// the rate, below -90 dB, if it listens to peaks. The shorter its times are, the more it bends bass.
/// These are the strongest harmonics of a tone from 40 Hz on, in *draft* as in *render*. Above 48 kHz
/// they can be 3 dB stronger:
///
/// | Attack | Release | Mean level | Peaks |
/// |---|---|---|---|
/// | 10 ms | 100 ms | -127 dB | -107 dB |
/// | 1 ms | 100 ms | -115 dB | -94 dB |
/// | 1 ms | 10 ms | -97 dB | -77 dB |
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Compressor;

/// The settings of a [`Compressor`].
#[derive(Debug, Clone)]
pub struct Settings {
    look_ahead: Seconds,
    detector: Detector,
}

impl Settings {
    /// By how many samples the sound is late.
    fn latency(&self, session: &Session) -> usize {
        let of_level = match self.detector {
            Detector::MeanLevel => 0,
            Detector::Peaks => PeakLevel::<f32>::latency_with(session.profile().fidelity()),
        };
        samples(self.look_ahead, session.rate()) + of_level
    }
}

/// What can change while it plays.
fn parameters() -> Result<Descriptions, DescriptionError> {
    let decibels = |from, to| Decibels(from)..=Decibels(to);
    let time = |key, text, from, to, default, step| {
        Description::number(key, text, Seconds(from)..=Seconds(to), Seconds(default))?
            .logarithmic()?
            .in_steps_of(Seconds(step))
    };
    let threshold = decibels(-60.0, 0.0);
    let ratio = Plain(1.0)..=Plain(20.0);
    let low_cut = Hertz(5.0)..=Hertz(1_000.0);
    Descriptions::parameters([
        Description::number(
            THRESHOLD,
            "Sound that is louder than this is turned down, so less compresses more.",
            threshold,
            Decibels(-18.0),
        )?
        .in_steps_of(Decibels(0.1))?,
        Description::number(
            RATIO,
            "More holds loud sound down more firmly, and 1 does nothing.",
            ratio,
            Plain(2.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.1))?,
        Description::number(
            KNEE,
            "More lets the compression set in more gently around the threshold.",
            decibels(0.0, 24.0),
            Decibels(6.0),
        )?
        .in_steps_of(Decibels(0.1))?,
        time(
            ATTACK,
            "More lets the beginning of each stroke through before the sound is turned down.",
            0.000_1,
            0.5,
            0.01,
            0.000_1,
        )?,
        time(
            RELEASE,
            "More keeps the sound down for longer after a loud moment.",
            0.01,
            5.0,
            0.1,
            0.001,
        )?,
        Description::number(
            MAKE_UP,
            "More makes the result louder, to win back what was turned down.",
            decibels(0.0, 24.0),
            Decibels(0.0),
        )?
        .in_steps_of(Decibels(0.1))?,
        Description::number(
            MIX,
            "How much of the sound is compressed, while the rest stays as it came.",
            Ratio(0.0)..=Ratio(1.0),
            Ratio(1.0),
        )?
        .in_steps_of(Ratio(0.01))?,
        Description::number(
            SIDECHAIN_LOW_CUT,
            "More keeps bass from causing the compression, while the bass itself stays in the \
             sound.",
            low_cut,
            Hertz(5.0),
        )?
        .logarithmic()?
        .in_steps_of(Semitones(1.0))?,
        Description::switch(
            EXTERNAL,
            "When on, the sidechain causes the compression instead of the sound itself.",
            false,
        ),
        Description::switch(
            SLOW_STAGE,
            "When on, a slower stage evens out long loud passages, so that the fast one has \
             less to do.",
            false,
        ),
        time(
            SLOW_STAGE_ATTACK,
            "More lets a loud passage last longer before the slow stage has taken over.",
            0.1,
            10.0,
            1.5,
            0.1,
        )?,
        time(
            SLOW_STAGE_RELEASE,
            "More lets the slow stage hold on for longer after a loud passage.",
            0.1,
            30.0,
            12.0,
            0.1,
        )?,
    ])
}

impl NodeType for Compressor {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Turns loud sound down, to even out levels or to make room for another sound."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let times = Seconds(0.0)..=Seconds(0.02);
        Ok(Descriptions::settings([
            Description::number(
                LOOK_AHEAD,
                "More turns the sound down before a loud moment comes, and makes everything later \
                 by as much.",
                times,
                Seconds(0.0),
            )?
            .in_steps_of(Seconds(0.000_1))?,
            Description::choice(
                DETECTOR,
                "Mean level goes by how loud the sound seems, and peaks also catches short \
                 strokes.",
                Detector::default(),
            )?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            look_ahead: settings.get(LOOK_AHEAD)?,
            detector: settings.get(DETECTOR)?,
        })
    }

    fn describe(
        &self,
        settings: &Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to even out.", Channels::OfNode)
            .with_audio_input(
                SIDECHAIN,
                "Another sound to react to, such as a kick that pushes a bass down.",
                Channels::Own,
            )
            .with_audio_output(OUT, "The evened out sound.", Channels::OfNode)
            .with_cv_output(
                REDUCTION,
                "How far the sound is turned down at the moment, where 0 is not at all.",
            )
            .with_parameters(parameters()?)
            .with_latency(settings.latency(session)))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

impl<S: Sample> MakeNode<S> for Compressor {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (channels, step) = (count(start, IN)?, session.step().samples());
        let latency = settings.latency(session);
        let steering = Steering::new(start, SIDECHAIN)?;
        let listened = steering.channels();
        let ear = Ear::new(settings.detector, listened, session);
        Ok(Running {
            input: start.place(IN)?,
            steering,
            output: start.place(OUT)?,
            reduction: start.place(REDUCTION)?,
            parameters: Parameters {
                threshold: start.place(THRESHOLD)?,
                ratio: start.place(RATIO)?,
                knee: start.place(KNEE)?,
                attack: start.place(ATTACK)?,
                release: start.place(RELEASE)?,
                make_up: start.place(MAKE_UP)?,
                mix: start.place(MIX)?,
                low_cut: start.place(SIDECHAIN_LOW_CUT)?,
                external: start.place(EXTERNAL)?,
                slow_stage: start.place(SLOW_STAGE)?,
                slow_attack: start.place(SLOW_STAGE_ATTACK)?,
                slow_release: start.place(SLOW_STAGE_RELEASE)?,
            },
            sound: Delayed::new(channels, latency, step),
            low_cut: MovingBand::new(
                Band::cut(FilterKind::LowCut, 5.0),
                session.rate(),
                session.step(),
            ),
            filter: Filter::new(listened),
            levels: vec![S::ZERO; step * ear.levels()].into(),
            ear,
            follower: Follower::default(),
            begun: Begun::default(),
            heard: AudioBuffer::new(listened, step),
            gains: vec![S::ZERO; step].into(),
            others: vec![S::ZERO; step].into(),
        })
    }
}

/// The lowest tone whose mean level stands still, in hertz. With 20 Hz, a tone of 60 Hz would be heard
/// 5 ms later.
const LOWEST_TONE: f64 = 30.0;

/// Samples of which the reductions are found in one go. Longer stretches are cut.
const LONGEST: usize = 32;
/// The most levels that an [`Ear`] finds for each sample.
const MOST_LEVELS: usize = 2;

/// What finds the level.
#[derive(Debug)]
enum Ear<S> {
    Mean(MeanLevel),
    Peaks(PeakLevel<S>),
}

impl<S: Sample> Ear<S> {
    fn new(detector: Detector, channels: usize, session: &Session) -> Self {
        let rate = session.rate();
        match detector {
            Detector::MeanLevel => {
                Self::Mean(MeanLevel::new(channels, rate, MEAN_TIME, LOWEST_TONE))
            }
            Detector::Peaks => {
                Self::Peaks(PeakLevel::new(channels, rate, session.profile().fidelity()))
            }
        }
    }

    /// How many levels there are for each sample.
    const fn levels(&self) -> usize {
        match self {
            Self::Mean(_) => 1,
            Self::Peaks(_) => MOST_LEVELS,
        }
    }

    fn process<'a>(&mut self, sound: impl IntoIterator<Item = &'a [S]>, levels: &mut [S]) {
        match self {
            Self::Mean(level) => level.process(sound, levels),
            Self::Peaks(level) => level.process(sound, levels),
        }
    }

    /// The power that a level stands for.
    fn power(&self, level: S) -> f64 {
        let level = level.into();
        match self {
            Self::Mean(_) => level,
            // That of a sine with this peak.
            Self::Peaks(_) => 0.5 * level * level,
        }
    }
}

impl<S: Sample> Memory for Ear<S> {
    fn reset(&mut self) {
        match self {
            Self::Mean(level) => level.reset(),
            Self::Peaks(level) => level.reset(),
        }
    }

    fn end_step(&mut self) -> bool {
        match self {
            Self::Mean(level) => level.end_step(),
            Self::Peaks(level) => level.end_step(),
        }
    }
}

#[derive(Debug)]
struct Parameters {
    threshold: Place<Decibels>,
    ratio: Place<Plain>,
    knee: Place<Decibels>,
    attack: Place<Seconds>,
    release: Place<Seconds>,
    make_up: Place<Decibels>,
    mix: Place<Ratio>,
    low_cut: Place<Hertz>,
    external: Place<bool>,
    slow_stage: Place<bool>,
    slow_attack: Place<Seconds>,
    slow_release: Place<Seconds>,
}

/// What a control step does.
#[derive(Debug, Default, Clone, Copy)]
struct Begun {
    pace: Pace,
    /// At the end of the step before, and at that of this one.
    thresholds: [Threshold; 2],
    /// By how many decibels a sound is reduced for each one that it is too loud, likewise.
    slopes: [f64; 2],
    /// The highest power that is not too loud anywhere in the step.
    quiet: f64,
}

/// A [`Compressor`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    steering: Steering,
    output: Place<AudioOutput>,
    reduction: Place<CvOutput<Decibels>>,
    parameters: Parameters,
    sound: Delayed<S>,
    low_cut: MovingBand,
    filter: Filter,
    ear: Ear<S>,
    follower: Follower,
    begun: Begun,
    /// For a stretch: what the ear gets, its levels, the gains, and a parameter for each sample.
    heard: AudioBuffer<S>,
    levels: Box<[S]>,
    gains: Box<[S]>,
    others: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// Finds the reduction for each sample of a stretch, as a gain. The stretch begins at sample
    /// `first` of its control step, which has `step` samples.
    #[expect(clippy::cast_precision_loss, reason = "a control step is short")]
    fn reduce(&mut self, first: usize, step: usize, frames: usize) {
        let Begun {
            pace,
            thresholds: [threshold_before, threshold],
            slopes: [slope_before, slope],
            quiet,
        } = self.begun;
        let count = self.ear.levels();
        let levels = self.levels.chunks(count * LONGEST);
        for (part, (gains, levels)) in self.gains[..frames]
            .chunks_mut(LONGEST)
            .zip(levels)
            .enumerate()
        {
            let shares: [f64; LONGEST] = std::array::from_fn(|index| {
                (first + part * LONGEST + index + 1) as f64 / step as f64
            });
            // One loop after the other, as the compiler can compute several places of the first and
            // the last one side by side. The values are powers first, then by how many decibels each
            // is too loud, and then what the follower makes of that.
            let mut values = [0.0; MOST_LEVELS * LONGEST];
            let values = &mut values[..count * gains.len()];
            for (value, level) in values.iter_mut().zip(levels) {
                *value = self.ear.power(*level);
            }
            if values.iter().all(|power| *power <= quiet) {
                values.fill(0.0);
            } else {
                for (values, share) in values.chunks_exact_mut(count).zip(shares) {
                    let threshold = threshold_before.toward(threshold, share);
                    for value in values {
                        let excess = threshold.excess(*value);
                        *value = if *value <= quiet { 0.0 } else { excess };
                    }
                }
            }
            for value in &mut *values {
                *value = self.follower.follow(*value, &pace);
            }
            for ((wanted, values), share) in
                gains.iter_mut().zip(values.chunks_exact(count)).zip(shares)
            {
                let slope = slope_before + (slope - slope_before) * share;
                let sum: f64 = values
                    .iter()
                    .map(|excess| gain(Decibels(-slope * excess)))
                    .sum();
                *wanted = S::from_f64(sum / count as f64);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let parameters = &self.parameters;
        let (level, knee) = (
            controls.parameter(parameters.threshold),
            controls.parameter(parameters.knee),
        );
        let threshold = |level: Decibels, knee: Decibels| Threshold {
            level: level.0,
            knee: knee.0,
        };
        let thresholds = [
            threshold(level.before, knee.before),
            threshold(level.now, knee.now),
        ];
        let ratio = controls.parameter(parameters.ratio);
        let slopes = ratio.map(|Plain(ratio)| 1.0 - 1.0 / ratio);
        let [before, now] = thresholds.map(Threshold::quiet);

        #[expect(clippy::cast_precision_loss, reason = "there are one or two")]
        let rate = f64::from(controls.session().rate().hz()) * self.ear.levels() as f64;
        let pace = |place: Place<Seconds>| kept(controls.parameter(place).now.0, rate);
        let has_slow_stage = controls.parameter(parameters.slow_stage).now;
        let slow = [parameters.slow_attack, parameters.slow_release];
        self.begun = Begun {
            pace: Pace {
                attack: pace(parameters.attack),
                release: pace(parameters.release),
                slow: has_slow_stage.then(|| slow.map(pace)),
            },
            thresholds,
            slopes: [slopes.before, slopes.now],
            quiet: math::min(before, now),
        };

        let hertz = controls.parameter(parameters.low_cut);
        let cuts = hertz.map(|Hertz(hertz)| Band::cut(FilterKind::LowCut, hertz));
        self.low_cut.begin(cuts.before, cuts.now);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let is_external = stretch.parameter(self.parameters.external).now;
        let (first, frames) = (stretch.offset(), stretch.frames());
        let mut heard = self.heard.write(0..frames);
        self.steering.listen(stretch, is_external, &mut heard);
        self.filter
            .process(self.low_cut.line(), first, heard.channels_mut());
        let levels = &mut self.levels[..frames * self.ear.levels()];
        self.ear
            .process(self.heard.read(0..frames).channels(), levels);
        self.reduce(first, stretch.session().step().samples(), frames);

        if !self.sound.is_silent() || !stretch.is_silent(self.input) {
            let (gains, others) = (&mut self.gains[..frames], &mut self.others[..frames]);
            stretch.write_line(stretch.parameter(self.parameters.make_up), others);
            for (gain, make_up) in gains.iter_mut().zip(&*others) {
                *gain *= *make_up;
            }
            stretch.write_line(stretch.parameter(self.parameters.mix), others);
            for (gain, mix) in gains.iter_mut().zip(&*others) {
                // Exactly 1 without a reduction and a make-up gain, whatever the mix is.
                *gain = S::ONE + *mix * (*gain - S::ONE);
            }
            let input = stretch.input(self.input);
            let mut output = stretch.output(self.output);
            self.sound.process(input, &mut output, gains);
        }
        let [_, slope] = self.begun.slopes;
        let reduction = 0.0 - slope * self.follower.heard();
        stretch.set_cv(self.reduction, Decibels(reduction));
    }

    fn go_on_from(&mut self, old: &Self) {
        if let (Ear::Mean(own), Ear::Mean(old)) = (&mut self.ear, &old.ear) {
            own.go_on_from(old);
        }
        self.follower.go_on_from(&old.follower);
    }

    fn end_step(&mut self) -> Activity {
        let parts: &mut [&mut dyn Memory] = &mut [
            &mut self.sound,
            &mut self.filter,
            &mut self.ear,
            &mut self.follower,
        ];
        activity(parts.end_step())
    }
}

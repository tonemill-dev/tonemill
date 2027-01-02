//! An effect that keeps peaks below a ceiling.

#[cfg(feature = "presets")]
mod presets;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, CvOutput, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Seconds};
use tonemill_core::{Sample, SampleRate, math};

use crate::common::{Delayed, activity, count, samples};
pub use crate::common::{IN, OUT};
use crate::dynamics::kept;
use crate::tools::{Memory, TruePeak};

/// The name of the type.
pub const NAME: &str = "limiter";
/// The gain that the reduction takes, in decibels: 0 without any, and below it otherwise.
pub const REDUCTION: Key<CvOutput<Decibels>> = Key::new("reduction");
/// The setting for how long before a peak the gain begins to fall, from 0.5 to 20 ms. It begins at
/// 5 ms. The sound is late by as much, and by the time that finding the peaks takes. At low rates it
/// is at least 16 samples.
pub const LOOK_AHEAD: Key<Seconds> = Key::new("look ahead");
/// The parameter for the highest level that comes out, from -24 to 0 dB. It begins at -1.
pub const CEILING: Key<Decibels> = Key::new("ceiling");
/// The parameter for the time in which 63% of a reduction is gone, from 10 ms to 3 s. It begins at
/// 100 ms.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// The parameter that adds a slow stage, which keeps the gain down between dense peaks. It begins
/// switched off, where the gain comes back after every peak.
///
/// It is what other limiters call an automatic release. The [release](RELEASE) still brings the gain
/// nearly back after a short single peak. The longer or denser the loud parts are, the more of the
/// reduction stays with the slow stage. So a short release goes well with it.
pub const SLOW_STAGE: Key<bool> = Key::new("slow stage");

/// How long after a peak the gain waits before it rises again. The peaks of a bass from 33 Hz on
/// come faster than this, so the gain stands still for it and does not bend it.
const HOLD: Seconds = Seconds(0.015);

/// The time in which the slow stage takes over 63% of a reduction, and lets go of as much once a loud
/// passage is over. With less, a few peaks are enough to keep the sound down. With more, the sound
/// dips at more peaks before it gets steady, and comes back later.
const SETTLING: Seconds = Seconds(0.3);
/// The time in which the slow stage lets go of 63% between the peaks of a passage. With more, the
/// sound moves less from peak to peak and is quieter. With less, it dips more and is louder.
const RISE: Seconds = Seconds(1.5);
/// How long nothing has to ask for the reduction of the slow stage until a loud passage counts as
/// over. Where beats are further apart than this, the sound begins to swell before each. With more,
/// slower beats are held together too, and what follows a loud passage stays quiet for longer.
const PAUSE: Seconds = Seconds(0.9);

/// Keeps peaks below a ceiling, also those between the samples.
///
/// In *render*, sound below 0.9 of Nyquist passes the ceiling by at most 0.05 dB, and in *draft* by
/// 0.1 dB. Every channel gets the same gain, so that the image does not move. The loudest of all
/// channels decides, those for low effects included, as none of them may pass the ceiling. Sound that
/// stays below it passes bit for bit, only later by the latency.
///
/// A ceiling that moves holds for the sound that comes in from then on.
///
/// It has no drive of its own: the gain of the edge that leads to it is that, and can be written in
/// decibels. Each decibel more there makes all that stays below the ceiling louder by one, and takes one
/// more off the peaks above it.
///
/// Where a mix is dense and the sound dips at every stroke, the [slow stage](SLOW_STAGE) with a short
/// release makes it steadier, and somewhat quieter. Sound that has only single peaks does not need
/// it. Going into the limiter less loud helps more than any release. An
/// [`equalizer`](crate::equalizer) before it, with a low shelf that reacts, lets a kick turn down the
/// lows alone.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Limiter;

/// The settings of a [`Limiter`].
#[derive(Debug, Clone)]
pub struct Settings {
    look_ahead: Seconds,
}

impl Settings {
    /// The samples in which the gain falls.
    ///
    /// Where a few samples take it down, it moves so much from one to the next that what lies between two of them
    /// passes the ceiling.
    fn ahead(&self, session: &Session) -> usize {
        const LEAST: usize = 16;
        samples(self.look_ahead, session.rate()).max(LEAST)
    }

    /// By how many samples the sound is late.
    fn latency(&self, session: &Session) -> usize {
        // A peak lies between two samples, and the gain has to be down at the first of them.
        TruePeak::<f32>::latency_with(session.profile().fidelity()) + self.ahead(session) + 1
    }
}

impl NodeType for Limiter {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Holds peaks below a ceiling, so that nothing clips."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let times = Seconds(0.000_5)..=Seconds(0.02);
        let look_ahead = Description::number(
            LOOK_AHEAD,
            "More turns the sound down more gently before a peak, and makes everything later \
             by as much.",
            times,
            Seconds(0.005),
        )?
        .in_steps_of(Seconds(0.000_1))?;
        Ok(Descriptions::settings([look_ahead.logarithmic()?])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            look_ahead: settings.get(LOOK_AHEAD)?,
        })
    }

    fn describe(
        &self,
        settings: &Settings,
        session: &Session,
    ) -> Result<NodeDescription, NodeError> {
        let ceiling = Decibels(-24.0)..=Decibels(0.0);
        let release = Seconds(0.01)..=Seconds(3.0);
        let parameters = [
            Description::number(
                CEILING,
                "The highest level that comes out, so less holds more peaks down.",
                ceiling,
                Decibels(-1.0),
            )?
            .in_steps_of(Decibels(0.1))?,
            Description::number(
                RELEASE,
                "More brings the level back more smoothly after a peak, and less keeps the sound \
                 louder.",
                release,
                Seconds(0.1),
            )?
            .logarithmic()?
            .in_steps_of(Seconds(0.001))?,
            Description::switch(
                SLOW_STAGE,
                "When on, the sound stays down between dense peaks instead of coming back after \
                 each, so that it moves less.",
                false,
            ),
        ];
        Ok(NodeDescription::new()
            .with_audio_input(
                IN,
                "The sound whose peaks may be too high.",
                Channels::OfNode,
            )
            .with_audio_output(
                OUT,
                "The sound with no peak above the ceiling.",
                Channels::OfNode,
            )
            .with_cv_output(
                REDUCTION,
                "How far the sound is turned down at the moment, where 0 is not at all.",
            )
            .with_parameters(Descriptions::parameters(parameters)?)
            .with_latency(settings.latency(session)))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

impl<S: Sample> MakeNode<S> for Limiter {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let channels = count(start, IN)?;
        let step = session.step().samples();
        let latency = settings.latency(session);
        let ahead = settings.ahead(session);
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            reduction: start.place(REDUCTION)?,
            ceiling: start.place(CEILING)?,
            release: start.place(RELEASE)?,
            has_slow_stage: start.place(SLOW_STAGE)?,
            sound: Delayed::new(channels, latency, step),
            peaks: TruePeak::new(channels, session.profile().fidelity()),
            lowest: Lowest::new(ahead + 2 + samples(HOLD, session.rate())),
            slow_stage: SlowStage::new(session.rate()),
            released: Gain::ONE,
            smooth: Smooth::new(ahead + 1),
            gain: 1.0,
            highest: vec![S::ZERO; step].into(),
            gains: vec![S::ZERO; step].into(),
        })
    }
}

/// A gain from 0 to 1 as a whole number, so that adding up many of them and taking them away again
/// leaves no rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Gain(u64);

impl Gain {
    const ONE: Self = Self(1 << 32);

    /// The next lower one, so that nothing passes a ceiling by rounding.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is held in the range"
    )]
    fn new(gain: f64) -> Self {
        // Something that is no number becomes 0.
        Self((gain * Self::ONE.get()) as u64).min(Self::ONE)
    }

    #[expect(clippy::cast_precision_loss, reason = "it has at most 33 bits")]
    const fn get(self) -> f64 {
        self.0 as f64
    }
}

/// The lowest of the latest gains.
///
/// They come in parts, each as long as the window. So the window always holds the end of one part and
/// the beginning of the next, and the lowest gain of both is known without a search.
#[derive(Debug, Clone)]
struct Lowest {
    /// Before `place`, the gains of the part that is running. From `place` on, each entry is the
    /// lowest gain from there to the end of the part before.
    gains: Box<[Gain]>,
    place: usize,
    /// The lowest gain of the part that is running.
    running: Gain,
}

impl Lowest {
    /// The lowest of so many gains, which all were 1 until now.
    fn new(samples: usize) -> Self {
        Self {
            gains: vec![Gain::ONE; samples].into(),
            place: 0,
            running: Gain::ONE,
        }
    }

    fn next(&mut self, gain: Gain) -> Gain {
        self.running = self.running.min(gain);
        self.gains[self.place] = gain;
        self.place += 1;
        if let Some(before) = self.gains.get(self.place) {
            return self.running.min(*before);
        }
        let mut lowest = Gain::ONE;
        for gain in self.gains.iter_mut().rev() {
            lowest = lowest.min(*gain);
            *gain = lowest;
        }
        self.place = 0;
        self.running = Gain::ONE;
        lowest
    }
}

/// Follows the lowest gain slowly, and holds on to it as long as a passage is loud.
#[derive(Debug, Clone)]
struct SlowStage {
    gain: Gain,
    /// For so many samples has nothing asked for as low a gain.
    unasked: usize,
    pause: usize,
    /// What is left of a distance after a sample.
    settling: f64,
    rise: f64,
}

impl SlowStage {
    fn new(rate: SampleRate) -> Self {
        let kept = |Seconds(time)| kept(time, rate.hz().into());
        Self {
            gain: Gain::ONE,
            unasked: 0,
            pause: samples(PAUSE, rate),
            settling: kept(SETTLING),
            rise: kept(RISE),
        }
    }

    /// The gain up to which the release may rise.
    fn next(&mut self, lowest: Gain) -> Gain {
        // A held tone comes to stand at the gain itself, and still asks for it.
        self.gain = if lowest <= self.gain && lowest < Gain::ONE {
            self.unasked = 0;
            Gain(lowest.0 + left(self.gain.0 - lowest.0, self.settling))
        } else {
            self.unasked = self.unasked.saturating_add(1);
            let is_over = self.unasked > self.pause;
            let kept = if is_over { self.settling } else { self.rise };
            Gain(lowest.0 - left(lowest.0 - self.gain.0, kept))
        };
        lowest.min(self.gain)
    }

    const fn forget(&mut self) {
        self.gain = Gain::ONE;
    }

    /// Takes over the gain of another one if that is lower, and how long it has held on to it.
    fn go_on_from(&mut self, old: &Self) {
        if old.gain < self.gain {
            (self.gain, self.unasked) = (old.gain, old.unasked);
        }
    }
}

/// The sum of the latest numbers.
#[derive(Debug, Clone)]
struct Sum {
    latest: Box<[u64]>,
    place: usize,
    total: u64,
}

impl Sum {
    fn new(samples: usize, value: u64) -> Self {
        Self {
            latest: vec![value; samples].into(),
            place: 0,
            total: value * samples as u64,
        }
    }

    fn next(&mut self, value: u64) -> u64 {
        let oldest = std::mem::replace(&mut self.latest[self.place], value);
        self.total = self.total - oldest + value;
        self.place += 1;
        if self.place == self.latest.len() {
            self.place = 0;
        }
        self.total
    }
}

/// A mean over the latest gains, which begins and ends gently: the mean of means. A single one
/// would leave corners, which make false tones.
#[derive(Debug, Clone)]
struct Smooth {
    first: Sum,
    second: Sum,
    /// The sum of a gain that has been 1 for long.
    all: u64,
}

impl Smooth {
    /// The mean over so many gains, at least two, which all were 1 until now.
    fn new(samples: usize) -> Self {
        let first = Sum::new(samples.div_ceil(2), Gain::ONE.0);
        // Together they reach over one less than their lengths.
        let second = Sum::new(samples / 2 + 1, first.total);
        Self {
            // 32 bits, and twice 11 for 20 ms at the highest rates.
            all: second.total,
            first,
            second,
        }
    }

    /// Whether all gains that it remembers are 1.
    const fn is_open(&self) -> bool {
        self.second.total == self.all
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "rounded in the last bit, and exact for 1"
    )]
    fn next(&mut self, gain: Gain) -> f64 {
        self.second.next(self.first.next(gain.0)) as f64 / self.all as f64
    }
}

/// A [`Limiter`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    reduction: Place<CvOutput<Decibels>>,
    ceiling: Place<Decibels>,
    release: Place<Seconds>,
    has_slow_stage: Place<bool>,
    sound: Delayed<S>,
    peaks: TruePeak<S>,
    lowest: Lowest,
    slow_stage: SlowStage,
    /// The lowest gain, which rises with the release.
    released: Gain,
    smooth: Smooth,
    /// What came out of it last.
    gain: f64,
    /// For each sample of a stretch: the highest point of the wave, and the ceiling, which then
    /// becomes the gain.
    highest: Box<[S]>,
    gains: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let frames = stretch.frames();
        let input = stretch.input(self.input);
        let highest = &mut self.highest[..frames];
        self.peaks.process(input.channels(), highest);

        let Seconds(release) = stretch.parameter(self.release).now;
        let kept = kept(release, stretch.session().rate().hz().into());
        let has_slow_stage = stretch.parameter(self.has_slow_stage).now;
        if !has_slow_stage {
            self.slow_stage.forget();
        }
        let gains = &mut self.gains[..frames];
        stretch.write_line(stretch.parameter(self.ceiling), gains);
        #[expect(
            clippy::needless_bitwise_bool,
            reason = "without an early end, the compiler compares several at once"
        )]
        let is_too_high = highest
            .iter()
            .zip(&*gains)
            .fold(false, |is, (highest, ceiling)| is | (highest > ceiling));
        // The released gain is no higher than any that `lowest` and the slow stage remember. So all of
        // them stay at 1. One that comes from another limiter is not in the smooth gain yet.
        let is_open = self.released == Gain::ONE && self.smooth.is_open();
        if is_open && !is_too_high {
            gains.fill(S::ONE);
        } else {
            for (gain, highest) in gains.iter_mut().zip(highest) {
                let needed = if *highest > *gain {
                    Gain::new((*gain).into() / (*highest).into())
                } else {
                    Gain::ONE
                };
                let mut lowest = self.lowest.next(needed);
                if has_slow_stage {
                    lowest = self.slow_stage.next(lowest);
                }
                self.released = if lowest <= self.released {
                    lowest
                } else {
                    let distance = lowest.0 - self.released.0;
                    Gain(lowest.0 - left(distance, kept))
                };
                self.gain = self.smooth.next(self.released);
                *gain = S::from_f64(self.gain);
            }
        }

        if !self.sound.is_silent() || !stretch.is_silent(self.input) {
            let gains = &self.gains[..frames];
            let mut output = stretch.output(self.output);
            self.sound.process(input, &mut output, gains);
        }
        stretch.set_cv(self.reduction, Decibels(math::gain_to_db(self.gain)));
    }

    fn go_on_from(&mut self, old: &Self) {
        self.slow_stage.go_on_from(&old.slow_stage);
        self.released = self.released.min(old.released);
    }

    fn end_step(&mut self) -> Activity {
        let parts: &mut [&mut dyn Memory] = &mut [&mut self.sound, &mut self.peaks];
        // The gain rises to 1 when nothing below is left in any memory of it, or less than the last
        // digit of an `f64`.
        activity(parts.end_step() && self.gain >= 1.0)
    }
}

/// What is left of the distance to a gain after a sample. It is rounded down, so nothing is left at
/// last.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it has at most 33 bits, and only gets smaller"
)]
fn left(distance: u64, kept: f64) -> u64 {
    (distance as f64 * kept) as u64
}

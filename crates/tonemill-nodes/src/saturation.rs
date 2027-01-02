//! An effect that bends sound, for warmth and distortion.

#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::TAU;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Reading, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio};
use tonemill_core::{AudioMut, ControlStep, Line, Sample, math};

pub use crate::common::{IN, OUT};
use crate::common::{Latest, activity, count, hold};
use crate::tools::{
    Band, ChangeOversampler, DelayLine, Factor, Filter, FilterKind, Memory, MovingBand, QUIETEST,
    SoftSaturation, settle,
};

/// The name of the type.
pub const NAME: &str = "saturation";
/// The parameter for how far sound is driven into the curve, from 0 to 24 dB. It begins at 0, where
/// nothing is bent, but for what the hard curve cuts above full scale.
pub const DRIVE: Key<Decibels> = Key::new("drive");
/// The parameter for the curve, which begins as [`Curve::Soft`].
pub const CURVE: Key<Curve> = Key::new("curve");
/// The parameter for how far sound is moved away from the middle of the curve, from -1 to 1. That
/// adds even harmonics. It begins at 0.
///
/// It needs a drive: at 0 dB the soft and the cubic curve bend nothing, wherever the sound lies. At
/// 6 dB, a bias of 0.5 gives sound with peaks at -12 dB a second harmonic of -19 dB. The hard curve
/// only cuts one side earlier than the other.
pub const BIAS: Key<Plain> = Key::new("bias");
/// The parameter for how much louder highs are than lows on the way into the curve, from -12 to
/// 12 dB. It begins at 0.
///
/// It tilts the whole spectrum around 800 Hz: 12 dB make 50 Hz 6 dB quieter and 12 kHz 6 dB louder.
/// So the curve bends the highs more, and the bass less.
pub const TILT_BEFORE: Key<Decibels> = Key::new("tilt before");
/// The same for the sound that comes out of it. The opposite of the tilt before takes that back.
pub const TILT_AFTER: Key<Decibels> = Key::new("tilt after");
/// The parameter that keeps the level as the drive rises, for sound with peaks at -12 dB. It begins
/// switched on.
///
/// Quieter sound still gets louder, and louder sound quieter. By so much does the soft curve change
/// the level of a sine with this peak:
///
/// | Drive | -24 dB | -12 dB | 0 dB |
/// |---|---|---|---|
/// | 6 dB | +0.8 dB | +0.2 dB | -3.7 dB |
/// | 12 dB | +2.7 dB | +0.7 dB | -7.0 dB |
/// | 24 dB | +9.9 dB | +2.0 dB | -9.0 dB |
///
/// The place where a curve comes to rest gets lower as well. The hard one cuts at -6 dB with a drive
/// of 6 dB, and at -12 dB from 12 dB on.
///
/// So sound of another level needs a [`gain`](crate::basic::gain) before, which brings its peaks to
/// -12 dB, and one after that takes this back.
pub const KEEP_LEVEL: Key<bool> = Key::new("keep level");
/// The parameter for how much of the sound goes through the curve and the tilts. The rest stays as it
/// came. It begins with all of it.
pub const MIX: Key<Ratio> = Key::new("mix");

/// The peak of the sound whose level is kept: -12 dB.
const KEPT: f64 = 0.25;
/// The frequency at which the tilt controls change nothing, in hertz.
const PIVOT: f64 = 800.0;
/// Below this, in hertz, what a bias adds is taken away.
const LOWEST: f64 = 5.0;
/// Samples that are heard again in one go after a rest, at most.
const PART: usize = 32;

/// How loud sound is bent.
///
/// Each curve leaves quiet sound as it is and comes to rest at full scale. The false tones are
/// measured with sines at full scale up to 20 kHz, driven by 24 dB in *render*, at 44.1 kHz. They
/// are those below 20 kHz: above that, harmonics from just beyond Nyquist fold back at up to -56 dB.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Curve {
    /// Bends early and never quite arrives. False tones stay below -100 dB.
    #[default]
    Soft,
    /// Bends late and arrives smoothly, by a polynomial of third order. False tones stay below
    /// -100 dB.
    Cubic,
    /// Cuts everything off at full scale, whatever the drive is, unless [`KEEP_LEVEL`] lowers that.
    /// False tones stay below -100 dB for sines up to 15 kHz, and below -90 dB for higher ones.
    Hard,
}

impl Choice for Curve {
    const ALL: &'static [Self] = &[Self::Soft, Self::Cubic, Self::Hard];

    fn name(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Cubic => "cubic",
            Self::Hard => "hard",
        }
    }
}

impl Curve {
    fn at(self, x: f64) -> f64 {
        match self.polynomial() {
            Some(polynomial) => polynomial.at(x),
            None => x / (1.0 + x * x).sqrt(),
        }
    }

    /// The curves that arrive at full scale, and not the one that a tool has.
    const fn polynomial(self) -> Option<Polynomial> {
        match self {
            Self::Soft => None,
            Self::Cubic => Some(Polynomial {
                end: 1.5,
                cube: 4.0 / 27.0,
            }),
            Self::Hard => Some(Polynomial {
                end: 1.0,
                cube: 0.0,
            }),
        }
    }
}

/// The curve `x - cube * x³`, which arrives at full scale at a place and stays there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Polynomial {
    end: f64,
    cube: f64,
}

impl Polynomial {
    fn at(self, x: f64) -> f64 {
        let x = math::clamp(x, -self.end, self.end);
        x - self.cube * x * x * x
    }

    /// The integral of the curve from 0 on.
    fn integral(self, x: f64) -> f64 {
        let inside = math::min(x.abs(), self.end);
        let square = inside * inside;
        square * (0.5 - 0.25 * self.cube * square) + (x.abs() - inside)
    }

    /// The mean of the curve between two places, of which the integrals are known.
    #[inline]
    fn mean(self, from: (f64, f64), to: (f64, f64)) -> f64 {
        let way = to.0 - from.0;
        let quotient = (to.1 - from.1) / way;
        // For so short a way the quotient would lose its digits. This is off by less than -200 dB.
        // Both are computed, as without a branch several samples are computed side by side.
        let middle = self.at(half_way(from.0, to.0));
        // Where the hard curve is straight, the middle is the mean, and exact. Then sound below full
        // scale passes bit for bit without a drive.
        let is_straight =
            (self.cube == 0.0) & (from.0.abs() <= self.end) & (to.0.abs() <= self.end);
        if (way.abs() < 1e-5) | is_straight {
            middle
        } else {
            quotient
        }
    }
}

/// Bends sound and makes it louder, for warmth and distortion.
///
/// Without a drive and without tilt controls it is neutral: the sound passes bit for bit, only
/// later by the latency of the oversampler. With a drive, sound is mixed with its bent copy, which
/// soon takes over: at 6 dB it is three quarters of the sound, and at 12 dB 94%. The hard curve is
/// all there is from the start, and leaves what stays below full scale as it is, also between the
/// samples.
///
/// A bias moves the sound away from the middle of the curve. The constant part that this adds is
/// taken away again.
///
/// Values to begin with, and every other parameter as it begins:
///
/// | Sound | For sound with peaks at | Values |
/// |---|---|---|
/// | Like tape: a little denser, and still clean | -14 dB | [`DRIVE`] 7.5 dB |
/// | Like a tube: fuller, by even harmonics | -14 dB | [`DRIVE`] 6 dB, [`BIAS`] 0.5 |
/// | Strong: strokes lose their peaks and get a crunch | -6 dB | [`DRIVE`] 18 dB, [`CURVE`] hard, [`MIX`] 0.8 |
///
/// How much is bent depends on the level. For sound of another level, a [`gain`](crate::basic::gain)
/// before brings its peaks to that of the table, and one after takes this back. Chords need less
/// drive than single notes, because their notes bend each other, which adds tones between them. A
/// [tilt before](TILT_BEFORE) that raises the highs makes chords hazy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Saturation;

impl NodeType for Saturation {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Bends loud sound, for warmth and distortion."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), session: &Session) -> Result<NodeDescription, NodeError> {
        let drive = Decibels(0.0)..=Decibels(24.0);
        let tilt = Decibels(-12.0)..=Decibels(12.0);
        let parameters = [
            Description::number(
                DRIVE,
                "More adds warmth at first, and then distortion.",
                drive,
                Decibels(0.0),
            )?
            .in_steps_of(Decibels(0.1))?,
            Description::choice(
                CURVE,
                "Soft bends early, cubic bends late, and hard cuts peaks off, which is the \
                 harshest.",
                Curve::default(),
            )?,
            Description::number(
                BIAS,
                "Further from 0 there are more even harmonics, which make the sound fuller, as \
                 long as there is some drive.",
                Plain(-1.0)..=Plain(1.0),
                Plain(0.0),
            )?
            .in_steps_of(Plain(0.01))?,
            Description::number(
                TILT_BEFORE,
                "Above 0 the highs are bent more and the bass less, and below 0 it is the other \
                 way round.",
                tilt.clone(),
                Decibels(0.0),
            )?
            .in_steps_of(Decibels(0.1))?,
            Description::number(
                TILT_AFTER,
                "Above 0 the result is brighter, and below 0 it is darker.",
                tilt,
                Decibels(0.0),
            )?
            .in_steps_of(Decibels(0.1))?,
            Description::switch(
                KEEP_LEVEL,
                "When on, the sound stays about as loud when it is driven harder.",
                true,
            ),
            Description::number(
                MIX,
                "How much of the sound is bent, while the rest stays as it came.",
                Ratio(0.0)..=Ratio(1.0),
                Ratio(1.0),
            )?
            .in_steps_of(Ratio(0.01))?,
        ];
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to bend.", Channels::OfNode)
            .with_audio_output(OUT, "The bent sound.", Channels::OfNode)
            .with_parameters(Descriptions::parameters(parameters)?)
            .with_latency(latency::<f32>(session)))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

fn oversampler<S: Sample>(session: &Session) -> ChangeOversampler<S> {
    let (profile, late) = (session.profile(), SoftSaturation::<S>::LATE);
    ChangeOversampler::new(factor(session), profile.fidelity(), late)
}

fn latency<S: Sample>(session: &Session) -> usize {
    let (profile, late) = (session.profile(), SoftSaturation::<S>::LATE);
    ChangeOversampler::<S>::latency_with(factor(session), profile.fidelity(), late)
}

/// As much as the profile allows.
fn factor(session: &Session) -> Factor {
    Factor::at_most(session.profile().oversampling())
}

impl<S: Sample> MakeNode<S> for Saturation {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let factor = factor(session);
        let step = factor.step(session.step());
        let step = step.ok_or_else(|| NodeError::Other("the control step is too long".into()))?;
        let raised = step.samples();
        let count = count(start, IN)?;
        let latency = latency::<S>(session);
        let channel = Channel {
            oversampler: oversampler(session),
            bent: [Bender::new(Curve::Soft); 2],
            latest: [S::ZERO; 2],
            constant: [0.0; 2],
            rising: 0.0,
        };
        let still = Line::new(S::ZERO, S::ZERO, step);
        let buffer = vec![S::ZERO; raised].into_boxed_slice();
        let hertz = f64::from(session.rate().hz());
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            drive: start.place(DRIVE)?,
            curve: start.place(CURVE)?,
            bias: start.place(BIAS)?,
            keep_level: start.place(KEEP_LEVEL)?,
            mix: start.place(MIX)?,
            dry: vec![DelayLine::new(latency, session.step().samples()); count].into(),
            latency,
            tilts: [
                Tilt::new(start.place(TILT_BEFORE)?, session, count),
                Tilt::new(start.place(TILT_AFTER)?, session, count),
            ],
            memory: channel.oversampler.memory(),
            channels: vec![channel; count].into(),
            is_silent: true,
            unchanged: 0,
            is_passing: false,
            factor: factor.get(),
            shape: Latest::new((Decibels(0.0), Plain(0.0), Curve::Soft, false), Shape::new),
            begun: Begun {
                step,
                drive: still,
                bias: still,
                level: still,
                share: still,
                is_changing: false,
                has_bias: false,
            },
            follow: 1.0 - math::exp(-TAU * LOWEST / hertz),
            resting: [Bender::new(Curve::Soft); 2],
            biases: buffer.clone(),
            straight: [buffer.clone(), buffer.clone()],
            shares: [buffer.clone(), buffer.clone()],
            replaced: buffer.clone(),
            other: buffer,
            gains: vec![S::ZERO; session.step().samples()].into(),
            came: vec![S::ZERO; session.step().samples()].into(),
        })
    }
}

/// How sound is bent, at the end of a control step: a share of it is replaced by
/// `level * curve(drive * x + bias)`.
#[derive(Debug, Clone, Copy)]
struct Shape {
    drive: f64,
    bias: f64,
    level: f64,
    share: f64,
}

impl Shape {
    fn new((drive, bias, curve, keeps): (Decibels, Plain, Curve, bool)) -> Self {
        let drive = math::db_to_gain(drive.0);
        let bent_part = match curve {
            // Below full scale it changes nothing, and a cut is a cut whatever the drive is.
            Curve::Hard => 1.0,
            // Nothing without a drive.
            Curve::Soft | Curve::Cubic => 1.0 - 1.0 / (drive * drive),
        };
        let louder = if keeps {
            // How much louder the curve makes such sound.
            let bent = |sound: f64| curve.at(drive * sound + bias.0);
            0.5 * (bent(KEPT) - bent(-KEPT)) / KEPT
        } else {
            1.0
        };
        // A gain over everything brings that back. The part of it over the straight sound belongs
        // into the share, so that each of these numbers can go straight to its next value without
        // anything getting loud on the way.
        Self {
            drive,
            bias: bias.0,
            level: 1.0 / louder,
            share: bent_part * louder / (1.0 - bent_part + bent_part * louder),
        }
    }
}

/// What a control step does, in lines of the raised rate.
#[derive(Debug, Clone, Copy)]
struct Begun<S> {
    /// Its length in raised samples.
    step: ControlStep,
    drive: Line<S>,
    bias: Line<S>,
    level: Line<S>,
    share: Line<S>,
    /// Whether one curve fades into another one.
    is_changing: bool,
    has_bias: bool,
}

/// A [`Saturation`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    drive: Place<Decibels>,
    curve: Place<Curve>,
    bias: Place<Plain>,
    keep_level: Place<bool>,
    mix: Place<Ratio>,
    /// The sound as it came, on its way to the mix.
    dry: Box<[DelayLine<S>]>,
    latency: usize,
    /// Before the curve, and after it.
    tilts: [Tilt; 2],
    channels: Box<[Channel<S>]>,
    is_silent: bool,
    /// The samples of whole control steps since the sound was last changed, and how many of them the
    /// filters remember.
    unchanged: usize,
    memory: usize,
    /// Whether the sound only passes, delayed, as nothing changes it.
    is_passing: bool,
    factor: usize,
    shape: Latest<(Decibels, Plain, Curve, bool), Shape>,
    begun: Begun<S>,
    /// How far each low pass for the constant part goes with each sample.
    follow: f64,
    /// What becomes of the bias alone, by the curve and by the one before.
    resting: [Bender<S>; 2],
    /// For each raised sample of a stretch: the bias in front of the drive, what is taken away for it by both curves, and
    /// how much there is of both.
    biases: Box<[S]>,
    straight: [Box<[S]>; 2],
    shares: [Box<[S]>; 2],
    /// The same for one channel: the part of the straight sound in whose place the bent one comes, and
    /// what the curve before makes of the sound.
    replaced: Box<[S]>,
    other: Box<[S]>,
    /// For each sample of a stretch: a gain, and the sound of a channel as it came.
    gains: Box<[S]>,
    came: Box<[S]>,
}

#[derive(Debug, Clone)]
struct Channel<S> {
    oversampler: ChangeOversampler<S>,
    /// By the curve, and by the one before while they change.
    bent: [Bender<S>; 2],
    /// The latest raised samples on their way into the curve.
    latest: [S; 2],
    /// The constant part that a bias adds, on its way through two low passes. With a single one,
    /// high harmonics that fold back here would be heard at -87 dB.
    constant: [f64; 2],
    /// The sum of the latest raised samples, each with the weight that it has in the mean that the next sample
    /// gives to these low passes.
    rising: f64,
}

impl<S: Sample> Running<S> {
    /// Computes what all channels share in a stretch that begins at raised sample `first`.
    fn prepare(&mut self, first: usize, raised: usize) {
        let begun = &self.begun;
        let [shares, shares_before] = &mut self.shares;
        begun.share.write(first, &mut shares[..raised]);
        if begun.is_changing {
            // This memory is free until the biases come.
            let fade = &mut self.biases[..raised];
            Line::new(S::ZERO, S::ONE, begun.step).write(first, fade);
            for ((share, before), fade) in shares.iter_mut().zip(shares_before).zip(fade) {
                *before = *share * (S::ONE - *fade);
                *share *= *fade;
            }
        }
        if begun.has_bias {
            let biases = &mut self.biases[..raised];
            begun.bias.write(first, biases);
            // They are added in front of the drive.
            let drives = &mut self.straight[0][..raised];
            begun.drive.write(first, drives);
            for (bias, drive) in biases.iter_mut().zip(drives) {
                *bias /= *drive;
            }
            for index in 0..if begun.is_changing { 2 } else { 1 } {
                let straight = &mut self.straight[index][..raised];
                straight.copy_from_slice(biases);
                self.resting[index].change(straight, begun.drive, begun.level, first);
            }
        }
    }
}

impl<S: Sample> Running<S> {
    /// Decides whether this step only delays the sound, as the curve changes nothing. `curve` is the
    /// one that there was until now.
    ///
    /// A mix of 0 is no reason to rest: the filters are full of bent sound then, which is heard when
    /// the mix rises.
    fn rest_or_go_on(&mut self, curve: Curve) {
        let share = self.begun.share;
        let is_straight = [share.start(), share.end()] == [S::ZERO; 2];
        // What is left of a bias takes longer than the filters to go.
        let has_constant = self.channels.iter().any(Channel::has_constant);
        if has_constant || !is_straight {
            if self.is_passing {
                self.catch_up(curve);
            }
            self.is_passing = false;
            self.unchanged = 0;
        } else if self.unchanged < self.memory {
            self.unchanged += self.came.len();
        } else if !self.is_passing {
            self.is_passing = true;
            for channel in &mut self.channels {
                channel.oversampler.forget();
                channel.latest = [S::ZERO; 2];
                channel.bent.iter_mut().for_each(Bender::reset);
            }
        }
    }

    /// Brings all that has rested to where it would be if it had gone on, with the values that the
    /// parameters had until now.
    fn catch_up(&mut self, curve: Curve) {
        let begun = self.begun;
        self.begun = begun.before();
        self.resting[0] = self.begun.settled(curve, [S::ZERO; 2]);
        let samples = self.came.len().min(PART);
        self.prepare(0, samples * self.factor);
        let shared = Shared {
            begun: &self.begun,
            first: 0,
            factor: self.factor,
            follow: self.follow,
            biases: &self.biases,
            straight: &self.straight,
            shares: &self.shares,
        };
        for channel in &mut self.channels {
            channel.bent[0] = self.resting[0];
            channel.catch_up(samples, &shared, &mut self.replaced, &mut self.other);
        }
        self.begun = begun;
    }
}

impl<S: Sample> Begun<S> {
    /// All values as they were until now.
    fn before(&self) -> Self {
        let still = |line: Line<S>| Line::new(line.start(), line.start(), self.step);
        Self {
            step: self.step,
            drive: still(self.drive),
            bias: still(self.bias),
            level: still(self.level),
            share: still(self.share),
            is_changing: false,
            has_bias: self.bias.start() != S::ZERO,
        }
    }

    /// A bender that has heard these samples last, at the values that the parameters had until now.
    fn settled(&self, curve: Curve, latest: [S; 2]) -> Bender<S> {
        let before = self.before();
        let mut bender = Bender::new(curve);
        let bias = self.bias.start() / self.drive.start();
        let mut sound = latest.map(|sample| sample + bias);
        bender.change(&mut sound, before.drive, before.level, 0);
        bender
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let (drive, bias) = (
            controls.parameter(self.drive),
            controls.parameter(self.bias),
        );
        let curve = controls.parameter(self.curve);
        let keeps = controls.parameter(self.keep_level);
        let wanted = Reading {
            before: (drive.before, bias.before, curve.before, keeps.before),
            now: (drive.now, bias.now, curve.now, keeps.now),
        };
        let shapes = wanted.map(|wanted| self.shape.get(wanted, Shape::new));
        let step = self.begun.step;
        let line = |value: fn(&Shape) -> f64| {
            let ends = shapes.map(|shape| S::from_f64(value(&shape)));
            Line::new(ends.before, ends.now, step)
        };
        if !self.begun.has_bias {
            self.resting[0] = Bender::new(curve.before);
        }
        self.begun = Begun {
            step,
            drive: line(|shape| shape.drive),
            bias: line(|shape| shape.bias),
            level: line(|shape| shape.level),
            share: line(|shape| shape.share),
            is_changing: !curve.is_still(),
            has_bias: bias
                != Reading {
                    before: Plain(0.0),
                    now: Plain(0.0),
                },
        };

        let begun = &self.begun;
        if self.is_silent {
            // As if it had heard silence for long, at the values that the parameters had until now.
            // So nothing depends on whether the core left the node out.
            self.resting[0] = begun.settled(curve.before, [S::ZERO; 2]);
            for channel in &mut self.channels {
                channel.bent[0] = self.resting[0];
            }
        }
        self.rest_or_go_on(curve.before);

        let begun = &self.begun;
        if begun.is_changing {
            self.resting = [begun.settled(curve.now, [S::ZERO; 2]), self.resting[0]];
            for channel in &mut self.channels {
                let new = begun.settled(curve.now, channel.latest);
                channel.bent = [new, channel.bent[0]];
            }
        }
        for tilt in &mut self.tilts {
            tilt.begin(controls);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (first, frames) = (stretch.offset(), stretch.frames());
        let raised = frames * self.factor;
        if !self.is_passing {
            self.prepare(first * self.factor, raised);
        }

        let mix = stretch.parameter(self.mix);
        let is_mixed = !mix.is_still() || mix.now != Ratio(1.0);
        let [mix_before, mix] = [mix.before, mix.now].map(|Ratio(mix)| S::from_f64(mix));
        let mix_line = Line::new(mix_before, mix, stretch.session().step());

        let input = stretch.input(self.input);
        let mut output = stretch.output(self.output);
        for (output, input) in output.channels_mut().zip(input.channels()) {
            output.copy_from_slice(input);
        }
        let [before, after] = &mut self.tilts;
        let gains = &mut self.gains[..frames];
        before.process(&mut output, first, gains);
        let shared = Shared {
            begun: &self.begun,
            first: first * self.factor,
            factor: self.factor,
            follow: self.follow,
            biases: &self.biases,
            straight: &self.straight,
            shares: &self.shares,
        };
        for (sound, channel) in output.channels_mut().zip(&mut self.channels) {
            if self.is_passing {
                channel.oversampler.pass(sound);
            } else {
                channel.process(sound, &shared, &mut self.replaced, &mut self.other);
            }
        }
        after.process(&mut output, first, gains);

        mix_line.write(first, gains);
        let dry = &mut self.came[..frames];
        let channels = output.channels_mut().zip(input.channels());
        for ((output, input), line) in channels.zip(&mut self.dry) {
            line.write(input);
            if is_mixed {
                line.read(self.latency, dry);
                for ((sample, dry), mix) in output.iter_mut().zip(&*dry).zip(&*gains) {
                    *sample = *dry + (*sample - *dry) * *mix;
                }
            }
            line.advance(frames);
        }
        hold(&mut output);
    }

    fn end_step(&mut self) -> Activity {
        self.resting.iter_mut().for_each(Bender::end_step);
        // Each of them has to end its step.
        self.is_silent = self.channels.end_step() & self.tilts.end_step() & self.dry.end_step();
        activity(self.is_silent)
    }
}

/// What all channels need for a stretch.
struct Shared<'a, S> {
    begun: &'a Begun<S>,
    /// The raised sample of the control step at which the stretch begins.
    first: usize,
    factor: usize,
    follow: f64,
    biases: &'a [S],
    straight: &'a [Box<[S]>; 2],
    shares: &'a [Box<[S]>; 2],
}

impl<S: Sample> Channel<S> {
    fn has_constant(&self) -> bool {
        self.constant.iter().any(|part| *part != 0.0)
    }

    /// Hears again what has only passed during a rest, up to so many samples in one go, and at most
    /// [`PART`]. The values of the parameters stand still. The memory is as for
    /// [`process`](Self::process).
    fn catch_up(
        &mut self,
        samples: usize,
        shared: &Shared<'_, S>,
        replaced: &mut [S],
        other: &mut [S],
    ) {
        let mut left = self.oversampler.memory();
        self.oversampler.rewind();
        let mut sound = [S::ZERO; PART];
        while left > 0 {
            let sound = &mut sound[..left.min(samples)];
            self.oversampler.replay(sound);
            self.process(sound, shared, replaced, other);
            left -= sound.len();
        }
    }

    /// `replaced` and `other` are memory for it.
    fn process(
        &mut self,
        sound: &mut [S],
        shared: &Shared<'_, S>,
        replaced: &mut [S],
        other: &mut [S],
    ) {
        let begun = shared.begun;
        let Self {
            oversampler,
            bent,
            latest,
            constant,
            rising,
        } = self;
        oversampler.process(sound, |place, raised| {
            let part = place..place + raised.len();
            if let [.., one, two] = *raised {
                *latest = [one, two];
            }
            let has_constant = begun.has_bias || constant.iter().any(|part| *part != 0.0);
            if has_constant {
                replaced[..raised.len()].fill(S::ZERO);
                let count = if begun.is_changing { 2 } else { 1 };
                for shares in &shared.shares[..count] {
                    let samples = raised.iter().zip(&shares[part.clone()]);
                    for (replaced, (sample, share)) in replaced.iter_mut().zip(samples) {
                        *replaced += *sample * *share;
                    }
                }
            }
            if begun.has_bias {
                for (sample, bias) in raised.iter_mut().zip(&shared.biases[part.clone()]) {
                    *sample += *bias;
                }
            }
            let other = &mut other[..raised.len()];
            if begun.is_changing {
                other.copy_from_slice(raised);
            }
            let ways = [&mut *raised, &mut *other].into_iter().zip(&mut *bent);
            let count = if begun.is_changing { 2 } else { 1 };
            for (index, (sound, bender)) in ways.enumerate().take(count) {
                bender.change(sound, begun.drive, begun.level, shared.first + place);
                if begun.has_bias {
                    let straight = &shared.straight[index][part.clone()];
                    for (sample, straight) in sound.iter_mut().zip(straight) {
                        *sample -= *straight;
                    }
                }
                for (sample, share) in sound.iter_mut().zip(&shared.shares[index][part.clone()]) {
                    *sample *= *share;
                }
            }
            if begun.is_changing {
                for (sample, other) in raised.iter_mut().zip(other) {
                    *sample += *other;
                }
            }
            if has_constant {
                let holds = begun.bias.end() != S::ZERO;
                let replaced = replaced.chunks_exact(shared.factor);
                for (samples, replaced) in raised.chunks_exact_mut(shared.factor).zip(replaced) {
                    // Of the bent sound alone. In the change is also the straight one, with its bass.
                    //
                    // The weights rise through one sample and fall through the next. In an even mean over a
                    // single one, the harmonics close to the rate would fold back loud enough to be heard.
                    #[expect(clippy::cast_precision_loss, reason = "at most 32")]
                    let factor = shared.factor as f64;
                    let [rises, falls] = rise_and_fall(samples, replaced, factor);
                    let mean = if holds {
                        (std::mem::replace(rising, rises) + falls) / factor
                    } else {
                        *rising = 0.0;
                        0.0
                    };
                    let mut goal = mean;
                    for constant in constant.iter_mut() {
                        *constant += (goal - *constant) * shared.follow;
                        goal = *constant;
                    }
                    for sample in samples {
                        *sample -= S::from_f64(goal);
                    }
                }
            }
        });
    }
}

impl<S: Sample> Memory for Channel<S> {
    fn reset(&mut self) {
        self.oversampler.reset();
        self.bent.iter_mut().for_each(Bender::reset);
        self.latest = [S::ZERO; 2];
        self.constant = [0.0; 2];
        self.rising = 0.0;
    }

    /// What was bent last does not as it follows from the latest samples.
    fn end_step(&mut self) -> bool {
        self.bent.iter_mut().for_each(Bender::end_step);
        self.oversampler.end_step()
            & settle(&mut self.latest, QUIETEST)
            & settle(&mut self.constant, QUIETEST)
            & settle(std::slice::from_mut(&mut self.rising), QUIETEST)
    }
}

/// A tilt control: a shelf for the highs, and a gain that lowers everything by half of it.
#[derive(Debug)]
struct Tilt {
    place: Place<Decibels>,
    step: ControlStep,
    band: MovingBand,
    filter: Filter,
    gain: Latest<Decibels, f64>,
    gains: Reading<f64>,
}

impl Tilt {
    fn new(place: Place<Decibels>, session: &Session, channels: usize) -> Self {
        Self {
            place,
            step: session.step(),
            band: MovingBand::new(Self::shelf(Decibels(0.0)), session.rate(), session.step()),
            filter: Filter::new(channels),
            gain: Latest::new(Decibels(0.0), Self::half),
            gains: Reading {
                before: 1.0,
                now: 1.0,
            },
        }
    }

    const fn shelf(Decibels(gain): Decibels) -> Band {
        Band {
            kind: FilterKind::HighShelf,
            hertz: PIVOT,
            q: 0.5,
            gain,
        }
    }

    fn half(Decibels(tilt): Decibels) -> f64 {
        math::db_to_gain(-0.5 * tilt)
    }

    fn begin<S: Sample>(&mut self, controls: &Controls<'_, S>) {
        let tilt = controls.parameter(self.place);
        self.gains = tilt.map(|tilt| self.gain.get(tilt, Self::half));
        self.band
            .begin(Self::shelf(tilt.before), Self::shelf(tilt.now));
    }

    /// `gains` is memory for the stretch, which begins at sample `first`.
    fn process<S: Sample>(&mut self, sound: &mut AudioMut<'_, S>, first: usize, gains: &mut [S]) {
        let line = self.band.line();
        self.filter.process(line, first, sound.channels_mut());
        self.gains.line(self.step).write(first, gains);
        for channel in sound.channels_mut() {
            for (sample, gain) in channel.iter_mut().zip(&*gains) {
                *sample *= *gain;
            }
        }
    }
}

impl Memory for Tilt {
    fn reset(&mut self) {
        self.filter.reset();
    }

    fn end_step(&mut self) -> bool {
        self.filter.end_step()
    }
}

/// The sum of some sound in two parts, with weights that rise evenly to 1, and with what is left of 1.
/// Both parts of the sound have `factor` samples, which is even.
#[inline]
fn rise_and_fall<S: Sample>(one: &[S], other: &[S], factor: f64) -> [f64; 2] {
    // Two at a time. A sum of the sums so far has each sample once for every later pair and its own.
    let (mut sums, mut sums_of_sums) = ([0.0; 2], [0.0; 2]);
    for (one, other) in one.chunks_exact(2).zip(other.chunks_exact(2)) {
        for lane in 0..2 {
            let sample: f64 = (one[lane] + other[lane]).into();
            sums[lane] += sample;
            sums_of_sums[lane] += sums[lane];
        }
    }
    let sum = sums[0] + sums[1];
    let falls = (2.0 * (sums_of_sums[0] + sums_of_sums[1]) - sum - sums[1]) / factor;
    [sum - falls, falls]
}

/// Turns sound into what has to be added to bend it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bender<S> {
    Soft(SoftSaturation<S>),
    /// The same for the other curves, computed in the same way: the mean of two means, each between
    /// two samples.
    Other {
        curve: Polynomial,
        heard: Heard,
    },
}

/// `f64::midpoint` takes several times longer, as it is made for the largest numbers as well.
#[inline]
fn half_way(from: f64, to: f64) -> f64 {
    0.5 * from + 0.5 * to
}

/// The latest sample that a curve has bent.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Heard {
    /// As it came, and after the drive.
    sound: f64,
    driven: f64,
    /// Its mean with the one before, straight and bent.
    straight: f64,
    bent: f64,
}

impl<S: Sample> Bender<S> {
    /// One that has heard only silence.
    fn new(curve: Curve) -> Self {
        match curve.polynomial() {
            None => Self::Soft(SoftSaturation::default()),
            Some(curve) => Self::Other {
                curve,
                heard: Heard::default(),
            },
        }
    }

    /// As [`SoftSaturation::change`].
    fn change(&mut self, sounds: &mut [S], drive: Line<S>, level: Line<S>, first: usize) {
        const PART: usize = 32;
        let (curve, heard) = match self {
            Self::Soft(saturation) => return saturation.change(sounds, drive, level, first),
            Self::Other { curve, heard } => (*curve, heard),
        };
        let [mut drive_values, mut level_values] = [[S::ZERO; PART]; 2];
        for (part, sounds) in sounds.chunks_mut(PART).enumerate() {
            let samples = sounds.len();
            drive.write(first + part * PART, &mut drive_values[..samples]);
            level.write(first + part * PART, &mut level_values[..samples]);

            // Each begins with what came before.
            let mut sound = [heard.sound; PART + 1];
            let mut driven = [heard.driven; PART + 1];
            let places = sound[1..].iter_mut().zip(&mut driven[1..]);
            let samples_in = drive_values.iter().zip(sounds.iter());
            for ((sound, driven), (drive, sample)) in places.zip(samples_in) {
                *sound = (*sample).into();
                *driven = *sound * (*drive).into();
            }
            let integral = driven.map(|driven| curve.integral(driven));
            let mut straight = [heard.straight; PART + 1];
            for (straight, sound) in straight[1..].iter_mut().zip(sound.windows(2)) {
                *straight = half_way(sound[0], sound[1]);
            }
            let mut bent = [heard.bent; PART + 1];
            let ways = driven.windows(2).zip(integral.windows(2));
            for (bent, (driven, integral)) in bent[1..].iter_mut().zip(ways) {
                *bent = curve.mean((driven[0], integral[0]), (driven[1], integral[1]));
            }
            let means = bent.windows(2).zip(straight.windows(2));
            for ((sample, level), (bent, straight)) in
                sounds.iter_mut().zip(&level_values).zip(means)
            {
                let bent = half_way(bent[0], bent[1]) * (*level).into();
                *sample = S::from_f64(bent - half_way(straight[0], straight[1]));
            }
            *heard = Heard {
                sound: sound[samples],
                driven: driven[samples],
                straight: straight[samples],
                bent: bent[samples],
            };
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Soft(saturation) => saturation.reset(),
            Self::Other { heard, .. } => *heard = Heard::default(),
        }
    }

    /// Lets a bad sample go.
    fn end_step(&mut self) {
        match self {
            Self::Soft(saturation) => {
                saturation.end_step();
            }
            Self::Other { heard, .. } => {
                let mut values = [heard.sound, heard.driven, heard.straight, heard.bent];
                settle(&mut values, QUIETEST);
                [heard.sound, heard.driven, heard.straight, heard.bent] = values;
            }
        }
    }
}

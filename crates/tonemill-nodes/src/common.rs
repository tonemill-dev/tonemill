//! What nodes share: names, and the way from a session and its parameters to what a tool needs.

use std::f64::consts::FRAC_1_SQRT_2;

use tonemill_core::node::{AudioInput, AudioOutput, Channels, Session, Stretch};
use tonemill_core::parameter::{Description, DescriptionError, Key, Reading};
use tonemill_core::unit::Seconds;
use tonemill_core::{
    Audio, AudioMut, Channel, ControlStep, Layout, Line, Sample, SampleRate, math,
};

use crate::tools::{Band, DelayLine, FilterKind, Memory};

/// The sound that a node hears.
pub const IN: Key<AudioInput> = Key::new("in");
/// The sound that it gives.
pub const OUT: Key<AudioOutput> = Key::new("out");
/// The setting for its layout, which is that of the project unless a graph says otherwise.
pub const LAYOUT: Key<Channels> = Key::new("layout");

pub(crate) fn describe_layout() -> Result<Description, DescriptionError> {
    Description::choice(LAYOUT, "Layout", Channels::Project)
}

/// How many channels a layout has in this session.
pub(crate) fn count(channels: Channels, session: &Session) -> usize {
    channels.layout(session).channels().len()
}

/// The places of left and right. Mono has none.
pub(crate) fn pair(layout: &Layout) -> Option<[usize; 2]> {
    let place = |wanted| layout.channels().iter().position(|one| *one == wanted);
    Some([place(Channel::Left)?, place(Channel::Right)?])
}

/// Whether a channel is one for low effects.
///
/// Players make it 10 dB louder than the others, so only what was made for it may go there. It is the
/// only channel that a mix to stereo leaves out.
pub(crate) fn carries_low_effects(channel: Channel) -> bool {
    let (left, right) = channel.shares();
    is(left, 0.0) && is(right, 0.0)
}

/// The samples that come closest to a time.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a time that a description allows is a small number above zero"
)]
pub(crate) fn samples(time: Seconds, rate: SampleRate) -> usize {
    (time.0 * f64::from(rate.hz())).round() as usize
}

/// How many control steps there are in a second.
#[expect(clippy::cast_precision_loss, reason = "a control step is short")]
pub(crate) fn steps_per_second(session: &Session) -> f64 {
    f64::from(session.rate().hz()) / session.step().samples() as f64
}

/// Whether this stretch is the last one of its control step.
pub(crate) fn ends_step<S: Sample>(stretch: &Stretch<'_, S>) -> bool {
    stretch.offset() + stretch.frames() == stretch.session().step().samples()
}

/// Fills a channel with another one behind a gain for each sample.
pub(crate) fn scale<S: Sample>(output: &mut [S], input: &[S], gains: &[S]) {
    for ((output, input), gain) in output.iter_mut().zip(input).zip(gains) {
        *output = *input * *gain;
    }
}

/// Lets a sound fade into another one, by a share of the other one for each sample. Where that is 1,
/// it is the other one bit for bit, and two that are the same stay so all the way.
pub(crate) fn fade<S: Sample>(sound: &mut [S], other: &[S], shares: &[S]) {
    for ((sample, other), share) in sound.iter_mut().zip(other).zip(shares) {
        *sample = if *share == S::ONE {
            *other
        } else {
            *sample + (*other - *sample) * *share
        };
    }
}

/// Puts the sound as it came beside what a node made of it, which gets a share. With a share of 0
/// or 1, every bit of one of them stays.
///
/// `first` is the place of the stretch in the control step, and `shares` is memory for it.
pub(crate) fn mix<S: Sample>(
    input: Audio<'_, S>,
    output: &mut AudioMut<'_, S>,
    share: Gliding,
    step: ControlStep,
    first: usize,
    shares: &mut [S],
) {
    if share.stands_at(1.0) {
        return;
    }
    let shares = &mut shares[..input.frames()];
    share.line(step).write(first, shares);
    for (output, input) in output.channels_mut().zip(input.channels()) {
        if share.stands_at(0.0) {
            output.copy_from_slice(input);
            continue;
        }
        for ((sample, input), share) in output.iter_mut().zip(input).zip(&*shares) {
            *sample = *input * (S::ONE - *share) + *sample * *share;
        }
    }
}

/// A number that goes where it is wanted, but not further in a control step than sound can follow
/// without a tick.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Gliding {
    /// Its value at the end of the control step before, and of this one.
    way: [f64; 2],
}

impl Gliding {
    /// Its value at the end of this control step.
    pub(crate) const fn value(self) -> f64 {
        self.way[1]
    }

    /// Whether it stands exactly at this number for all of this control step.
    pub(crate) fn stands_at(self, value: f64) -> bool {
        self.way.iter().all(|end| is(*end, value))
    }

    /// Begins a control step and goes on by no more than `most`. Without a limit, as when nothing is
    /// heard, it is there at once.
    pub(crate) fn begin(&mut self, wanted: f64, most: Option<f64>) {
        let before = self.value();
        self.way = match most {
            Some(most) => [before, math::clamp(wanted, before - most, before + most)],
            None => [wanted; 2],
        };
    }

    /// Its value at the end of the control step before, and of this one.
    pub(crate) const fn ends(self) -> [f64; 2] {
        self.way
    }

    pub(crate) fn line<S: Sample>(self, step: ControlStep) -> Line<S> {
        line(self.way, step)
    }
}

/// Whether two numbers are the same to the bit, where one was set to the other.
#[expect(clippy::float_cmp, reason = "what is close by is still on its way")]
pub(crate) fn is(one: f64, other: f64) -> bool {
    one == other
}

/// The way of a number from the end of a control step to that of the next one.
pub(crate) fn line<S: Sample>(ends: [f64; 2], step: ControlStep) -> Line<S> {
    let [before, now] = ends.map(S::from_f64);
    Line::new(before, now, step)
}

/// Goes from one frequency of a filter toward another one, as far as sound can follow within a
/// control step.
///
/// A filter that leaps further reaches its end almost within a sample, and what it raises or takes
/// away ticks. This limit holds that below -50 dB for low sound at -4.5 dB, measured above 4 kHz.
/// The narrower a filter is, the sooner it has passed a tone, so it has to move slower.
pub(crate) fn toward_hertz(from: f64, wanted: f64, q: f64) -> f64 {
    let most = math::exp(math::min(0.08 / q.sqrt(), 0.16));
    math::clamp(wanted, from / most, from * most)
}

/// A low or a high cut without a bump.
pub(crate) const fn cut(kind: FilterKind, hertz: f64) -> Band {
    Band {
        kind,
        hertz,
        q: FRAC_1_SQRT_2,
        gain: 0.0,
    }
}

/// Holds sound that has become too large for its type at the largest number there is.
///
/// Where two such sounds cancelled each other, nothing is known of what is left, and it becomes 0.
/// A tool forgets them with the end of the control step.
pub(crate) fn hold<S: Sample>(sound: &mut AudioMut<'_, S>) {
    let largest = largest::<S>();
    for channel in sound.channels_mut() {
        for sample in channel {
            *sample = if sample.abs() <= largest {
                *sample
            } else if *sample > S::ZERO {
                largest
            } else if *sample < S::ZERO {
                -largest
            } else {
                S::ZERO
            };
        }
    }
}

/// The largest number of a type.
pub(crate) fn largest<S: Sample>() -> S {
    let largest = S::from_f64(f64::MAX);
    if largest.into().is_finite() {
        largest
    } else {
        S::from_f64(f32::MAX.into())
    }
}

/// The sound of a node that looks ahead: it comes out later, behind a gain that all channels share.
#[derive(Debug)]
pub(crate) struct Delayed<S> {
    /// One for each channel.
    lines: Box<[DelayLine<S>]>,
    latency: usize,
    is_silent: bool,
}

impl<S: Sample> Delayed<S> {
    /// Sound that comes so many samples later, for stretches of up to `step` samples.
    pub(crate) fn new(channels: usize, latency: usize, step: usize) -> Self {
        Self {
            lines: vec![DelayLine::new(latency, step); channels].into(),
            latency,
            is_silent: true,
        }
    }

    /// Whether nothing was left on the way at the end of the latest control step.
    pub(crate) const fn is_silent(&self) -> bool {
        self.is_silent
    }

    pub(crate) fn process(
        &mut self,
        input: Audio<'_, S>,
        output: &mut AudioMut<'_, S>,
        gains: &[S],
    ) {
        let channels = output.channels_mut().zip(input.channels());
        for ((output, input), line) in channels.zip(&mut self.lines) {
            line.write(input);
            line.read(self.latency, output);
            line.advance(input.len());
            for (sample, gain) in output.iter_mut().zip(gains) {
                *sample *= *gain;
            }
        }
        hold(output);
    }
}

impl<S: Sample> Memory for Delayed<S> {
    fn reset(&mut self) {
        self.lines.reset();
        self.is_silent = true;
    }

    fn end_step(&mut self) -> bool {
        self.is_silent = self.lines.end_step();
        self.is_silent
    }
}

/// A result with what it was computed from, for something that seldom moves.
///
/// It is no state: with or without it, a node computes the same.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Latest<K, V> {
    key: K,
    value: V,
}

impl<K: Copy + PartialEq, V: Copy> Latest<K, V> {
    pub(crate) fn new(key: K, compute: impl Fn(K) -> V) -> Self {
        Self {
            key,
            value: compute(key),
        }
    }

    pub(crate) const fn value(&self) -> V {
        self.value
    }

    pub(crate) fn get(&mut self, key: K, compute: impl Fn(K) -> V) -> V {
        if key != self.key {
            *self = Self::new(key, compute);
        }
        self.value
    }

    /// The results for the value of the step before and for that of this one.
    pub(crate) fn both(&mut self, reading: Reading<K>, compute: impl Fn(K) -> V) -> [V; 2] {
        [reading.before, reading.now].map(|key| self.get(key, &compute))
    }
}

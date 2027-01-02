//! What nodes share: names, and the way from a session and its parameters to what a tool needs.

use std::any::Any;
use std::sync::{Arc, PoisonError};

use tonemill_core::node::{
    Activity, AudioInput, AudioKey, AudioOutput, Controls, NodeError, NoteInput, Place, Session,
    Start, Stretch,
};
use tonemill_core::parameter::{Description, Key};
use tonemill_core::unit::{Decibels, Hertz, Octaves, QuarterNotes, Ratio, Seconds, Semitones};
use tonemill_core::{
    Audio, AudioBuffer, AudioMut, Channel, ControlStep, Flicks, Line, Sample, SampleRate, math,
};

use crate::tools::{Band, DelayLine, Filter, FilterKind, Memory, MovingBand, QUIETEST, number};

/// The sound that a node hears.
pub const IN: Key<AudioInput> = Key::new("in");
/// The notes that an instrument plays.
pub const NOTES: Key<NoteInput> = Key::new("notes");
/// The sound that it gives.
pub const OUT: Key<AudioOutput> = Key::new("out");

/// How many channels an input or an output of a node got.
pub(crate) fn count<T: AudioKey>(start: &Start<'_>, key: Key<T>) -> Result<usize, NodeError> {
    Ok(start.layout(key)?.channels().len())
}

/// What a node goes by whose gain follows a level: its own sound, or that of a sidechain, which has a
/// layout of its own.
#[derive(Debug)]
pub(crate) struct Steering {
    own: Heard,
    sidechain: Heard,
}

/// One of these sounds.
#[derive(Debug)]
struct Heard {
    input: Place<AudioInput>,
    /// The places of the channels whose level counts.
    channels: Box<[usize]>,
}

impl Steering {
    pub(crate) fn new(start: &Start<'_>, sidechain: Key<AudioInput>) -> Result<Self, NodeError> {
        let heard = |key| -> Result<Heard, NodeError> {
            Ok(Heard {
                input: start.place(key)?,
                channels: that_steer(start.layout(key)?.channels()),
            })
        };
        Ok(Self {
            own: heard(IN)?,
            sidechain: heard(sidechain)?,
        })
    }

    /// How many channels count at most.
    pub(crate) fn channels(&self) -> usize {
        self.own.channels.len().max(self.sidechain.channels.len())
    }

    /// Copies the channels that count. What is left over hears silence, so the loudest one stays the
    /// same.
    pub(crate) fn listen<S: Sample>(
        &self,
        stretch: &Stretch<'_, S>,
        is_external: bool,
        heard: &mut AudioMut<'_, S>,
    ) {
        let source = if is_external {
            &self.sidechain
        } else {
            &self.own
        };
        let sound = stretch.input(source.input);
        let mut places = source.channels.iter();
        for heard in heard.channels_mut() {
            match places.next().and_then(|place| sound.channel(*place)) {
                Some(sound) => heard.copy_from_slice(sound),
                None => heard.fill(S::ZERO),
            }
        }
    }
}

/// The places of the channels whose level counts: all but those for low effects. Bass that is mixed
/// for the subwoofer, where players make it 10 dB louder, would otherwise turn down everything else
/// with each stroke. Every layout has others.
fn that_steer(channels: &[Channel]) -> Box<[usize]> {
    let places = channels.iter().enumerate();
    let places = places.filter(|(_, one)| !one.is_for_low_effects());
    places.map(|(place, _)| place).collect()
}

/// Describes a level from silence up.
pub(crate) fn level(
    key: Key<Decibels>,
    text: &'static str,
    highest: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Decibels(f64::NEG_INFINITY)..=Decibels(highest);
    let level = Description::number(key, text, range, Decibels(default))?;
    Ok(level.in_steps_of(Decibels(0.1))?)
}

/// Describes a share, or how much of something there is.
pub(crate) fn ratio(
    key: Key<Ratio>,
    text: &'static str,
    [low, high]: [f64; 2],
    default: f64,
) -> Result<Description, NodeError> {
    let ratio = Description::number(key, text, Ratio(low)..=Ratio(high), Ratio(default))?;
    Ok(ratio.in_steps_of(Ratio(0.01))?)
}

/// Describes an interval.
pub(crate) fn semitones(
    key: Key<Semitones>,
    text: &'static str,
    [low, high]: [f64; 2],
    step: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Semitones(low)..=Semitones(high);
    let interval = Description::number(key, text, range, Semitones(default))?;
    Ok(interval.in_steps_of(Semitones(step))?)
}

/// Describes how many decibels something changes.
pub(crate) fn decibels(
    key: Key<Decibels>,
    text: &'static str,
    highest: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Decibels(0.0)..=Decibels(highest);
    let number = Description::number(key, text, range, Decibels(default))?;
    Ok(number.in_steps_of(Decibels(0.1))?)
}

/// Describes how many octaves something moves.
pub(crate) fn octaves(
    key: Key<Octaves>,
    text: &'static str,
    range: [f64; 2],
    default: f64,
) -> Result<Description, NodeError> {
    let range = Octaves(range[0])..=Octaves(range[1]);
    let number = Description::number(key, text, range, Octaves(default))?;
    Ok(number.in_steps_of(Octaves(0.1))?)
}

/// Describes a time.
pub(crate) fn seconds(
    key: Key<Seconds>,
    text: &'static str,
    range: [f64; 2],
    step: f64,
    default: f64,
) -> Result<Description, NodeError> {
    let range = Seconds(range[0])..=Seconds(range[1]);
    let number = Description::number(key, text, range, Seconds(default))?;
    Ok(number.logarithmic()?.in_steps_of(Seconds(step))?)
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

/// Where the bars say that something is at the end of a control step that repeats with a cycle of this
/// length: in cycles from the start of the music. `None` without a length, and while the music stands
/// still.
pub(crate) fn cycles_by_bars<S: Sample>(
    cycle: Option<QuarterNotes>,
    controls: &Controls<'_, S>,
) -> Option<f64> {
    let QuarterNotes(length) = cycle?;
    let session = controls.session();
    let end = controls.sample() + session.step().samples() as u64;
    let transports = controls.transports();
    let transport = transports.at_end();
    let position = transport.position(Flicks::from_sample(end, session.rate()));
    (transport.is_running() && length > 0.0).then_some(position.as_quarter_notes_f64() / length)
}

/// What a node says at the end of a control step that left nothing but silence, or something else.
pub(crate) const fn activity(is_silent: bool) -> Activity {
    if is_silent {
        Activity::Resting
    } else {
        Activity::Sounding
    }
}

/// Whether a sound is all zeros. Those that nobody announces count too, as silence is a matter of what
/// is heard.
pub(crate) fn is_zero<S: Sample>(sound: Audio<'_, S>) -> bool {
    let mut channels = sound.channels();
    channels.all(|channel| channel.iter().all(|sample| *sample == S::ZERO))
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

/// Lets the sound of all channels [`fade`] into another one.
pub(crate) fn fade_all<S: Sample>(
    sound: &mut AudioMut<'_, S>,
    other: &mut AudioMut<'_, S>,
    shares: &[S],
) {
    for (sound, other) in sound.channels_mut().zip(other.channels_mut()) {
        fade(sound, other, shares);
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

/// Lets levels follow others so softly that nothing ticks, whenever they leap.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Following {
    /// The part of its way that a level still has before it after a control step.
    late: f64,
}

impl Following {
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        /// The seconds after which 37% of the way are left. A leap would tick.
        const GLIDE: f64 = 0.01;

        let samples = GLIDE * f64::from(rate.hz());
        Self {
            late: math::exp(-number(step.samples()) / samples),
        }
    }

    /// Goes on for a control step. If nothing can tick it is there at once.
    pub(crate) fn go(self, level: f64, wanted: f64, at_once: bool) -> f64 {
        let late = if at_once { 0.0 } else { self.late };
        let away = (level - wanted) * late;
        if away.abs() < QUIETEST {
            wanted
        } else {
            wanted + away
        }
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

/// How much of the way that a leap may go in a control step is left for one of this length: all in one that is as
/// long as usual or longer, and less in a shorter one, so that the leap takes the same time.
///
/// In a longer one it goes no further, as a filter would tick on so long a way in one line.
pub(crate) fn share_of_step(rate: SampleRate, step: ControlStep) -> f64 {
    math::min(
        number(step.samples()) / number(ControlStep::for_rate(rate).samples()),
        1.0,
    )
}

/// Goes from one frequency of a filter toward another one, as far as sound can follow within a
/// control step that has this share of it, as [`share_of_step`] says.
///
/// A filter that leaps further reaches its end almost within a sample, and what it raises or takes
/// away ticks. This limit holds that below -50 dB for low sound at -4.5 dB, measured above 4 kHz.
/// The narrower a filter is, the sooner it has passed a tone, so it has to move slower.
pub(crate) fn toward_hertz(from: f64, wanted: f64, q: f64, share_of_step: f64) -> f64 {
    let most = math::exp(math::min(0.08 / q.sqrt(), 0.16) * share_of_step);
    math::clamp(wanted, from / most, from * most)
}

/// The frequencies in hertz at which the control of a cut switches it off.
pub(crate) const NO_LOW_CUT: f64 = 20.0;
pub(crate) const NO_HIGH_CUT: f64 = 40_000.0;

/// A low or a high cut that has a share of the sound. Without one, the sound passes bit for bit.
#[derive(Debug)]
pub(crate) struct Cut {
    kind: FilterKind,
    /// Where it is at the end of the control step.
    hertz: f64,
    share_of_step: f64,
    band: MovingBand,
    filter: Filter,
    share: Gliding,
}

impl Cut {
    /// One without a share.
    pub(crate) fn new(kind: FilterKind, channels: usize, session: &Session) -> Self {
        let band = Band::cut(kind, NO_LOW_CUT);
        Self {
            kind,
            hertz: band.hertz,
            share_of_step: share_of_step(session.rate(), session.step()),
            band: MovingBand::new(band, session.rate(), session.step()),
            filter: Filter::new(channels),
            share: Gliding::default(),
        }
    }

    /// Begins a control step in which it goes toward a frequency and a share. The share goes no
    /// further than `most`. Without a limit, as when nothing is heard, both are there at once.
    pub(crate) fn begin(&mut self, Hertz(wanted): Hertz, share: f64, most: Option<f64>) {
        if most.is_none() || self.share.value() == 0.0 {
            self.hertz = wanted;
            self.filter.reset();
        }
        self.share.begin(share, most);
        let before = Band::cut(self.kind, self.hertz);
        self.hertz = toward_hertz(before.hertz, wanted, before.q, self.share_of_step);
        if !self.share.stands_at(0.0) {
            self.band.begin(before, Band::cut(self.kind, self.hertz));
        }
    }

    /// The same for one with a control, which switches it off at the end of its way.
    pub(crate) fn begin_at(&mut self, Hertz(wanted): Hertz, most: Option<f64>) {
        // A control with a logarithmic scale can miss its end by the last bits.
        let is_on = match self.kind {
            FilterKind::LowCut => wanted > 1.000_1 * NO_LOW_CUT,
            _ => wanted < NO_HIGH_CUT / 1.000_1,
        };
        self.begin(Hertz(wanted), if is_on { 1.0 } else { 0.0 }, most);
    }

    /// Takes away what it cuts from a stretch that begins at sample `first` of a control step.
    /// `memory` and `shares` are memory for that.
    pub(crate) fn process<S: Sample>(
        &mut self,
        sound: &mut AudioMut<'_, S>,
        step: ControlStep,
        first: usize,
        memory: &mut AudioBuffer<S>,
        shares: &mut [S],
    ) {
        if self.share.stands_at(0.0) {
            return;
        }
        let band = self.band.line();
        if self.share.stands_at(1.0) {
            self.filter.process(band, first, sound.channels_mut());
            return;
        }
        let frames = sound.frames();
        let mut other = memory.write(0..frames);
        for (other, sound) in other.channels_mut().zip(sound.channels_mut()) {
            other.copy_from_slice(sound);
        }
        self.filter.process(band, first, other.channels_mut());
        let shares = &mut shares[..frames];
        self.share.line(step).write(first, shares);
        fade_all(sound, &mut other, shares);
    }
}

impl Memory for Cut {
    fn reset(&mut self) {
        self.filter.reset();
    }

    fn end_step(&mut self) -> bool {
        self.filter.end_step()
    }
}

/// Holds sound that has become too large for its type at the largest number there is.
///
/// Where two such sounds cancelled each other, nothing is known of what is left, and it becomes 0.
/// A tool forgets them with the end of the control step.
pub(crate) fn hold<S: Sample>(sound: &mut AudioMut<'_, S>) {
    for channel in sound.channels_mut() {
        // Without an early end, the compiler checks several at once.
        if channel
            .iter()
            .fold(true, |is, sample| is & (sample.abs() <= S::MAX))
        {
            continue;
        }
        for sample in channel {
            *sample = if sample.abs() <= S::MAX {
                *sample
            } else if *sample > S::ZERO {
                S::MAX
            } else if *sample < S::ZERO {
                -S::MAX
            } else {
                S::ZERO
            };
        }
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
}

/// Something for a sample rate, in one sample type or the other.
type Known = (SampleRate, Arc<dyn Any + Send + Sync>);

/// What nodes of a type share that takes long to compute, for all rates and sample types in use.
///
/// It is only for what follows from the rate and the sample type, as it finds it by nothing else. The
/// value of a node type owns it together with its clones, and what is in it stays for as long as one of
/// them does. So it is computed once for a node that comes and goes with the music. It is locked while
/// something is computed: a node with another rate waits for that, and `make` must not ask the same
/// library for anything.
#[derive(Debug, Default, Clone)]
pub(crate) struct Library {
    #[expect(
        clippy::disallowed_types,
        reason = "only who makes a node locks it, and never the audio side"
    )]
    all: Arc<std::sync::Mutex<Vec<Known>>>,
}

impl Library {
    /// What there is for a rate, or what `make` makes of it.
    pub(crate) fn get<T: Any + Send + Sync>(
        &self,
        rate: SampleRate,
        make: impl FnOnce() -> T,
    ) -> Arc<T> {
        // Whoever failed while it was locked has left a list that still holds.
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        let known = all.iter().filter(|(other, _)| *other == rate);
        let mut known = known.filter_map(|(_, one)| Arc::clone(one).downcast().ok());
        if let Some(one) = known.next() {
            return one;
        }
        let one = Arc::new(make());
        let known: Arc<T> = Arc::clone(&one);
        all.push((rate, known));
        one
    }
}

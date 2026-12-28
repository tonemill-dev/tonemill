//! Raising a sample rate and lowering it again.

use tonemill_core::{ControlStep, Sample, SampleRate};

use super::Quality;
use super::halfband::{Doubler, Halver};
use super::line::DelayLine;
use super::memory::Memory;
use super::past::WithPast;

/// Samples of the lower rate that are computed in one go. Longer stretches are cut.
const LONGEST: usize = 32;

/// How many times higher the raised rate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Factor {
    /// Twice the rate.
    X2,
    /// Four times the rate.
    X4,
    /// Eight times the rate.
    X8,
    /// Sixteen times the rate.
    X16,
    /// 32 times the rate.
    X32,
}

impl Factor {
    /// The factor as a number.
    #[must_use]
    pub const fn get(self) -> usize {
        1 << self.stages()
    }

    /// The raised rate. `None` if there is no such rate.
    ///
    /// Whatever has a value for each raised sample, such as an [`Envelope`](super::Envelope) of a
    /// voice, counts its time at this rate.
    #[must_use]
    pub fn rate(self, rate: SampleRate) -> Option<SampleRate> {
        SampleRate::new(rate.hz().checked_mul(1 << self.stages())?)
    }

    /// A control step in raised samples, for lines with a value for each of them. `None` if it has
    /// 2^32 or more.
    #[must_use]
    pub fn step(self, step: ControlStep) -> Option<ControlStep> {
        ControlStep::new(step.samples().checked_mul(self.get())?)
    }

    const fn stages(self) -> usize {
        match self {
            Self::X2 => 1,
            Self::X4 => 2,
            Self::X8 => 3,
            Self::X16 => 4,
            Self::X32 => 5,
        }
    }
}

/// The filters between a rate and `factor` times that rate, the lowest first: how many points each
/// has at one side of its centre, and up to where it passes, in parts of its lower rate.
///
/// The first one passes 20 kHz at 44.1 kHz. All others only have to pass what the first one left,
/// which takes fewer points the higher the rate is.
fn filters(factor: Factor, quality: Quality) -> impl DoubleEndedIterator<Item = (usize, f64)> {
    const EDGES: [f64; 5] = [20.0 / 44.1, 0.25, 0.125, 0.0625, 0.03125];
    // 159, 27, 15, 11 and 7 points, or 127 and 23 for the first two.
    let counts = match quality {
        Quality::Render => [40, 7, 4, 3, 2],
        Quality::Draft => [32, 6, 4, 3, 2],
    };
    counts.into_iter().zip(EDGES).take(factor.stages())
}

/// The delay of these filters one way, in samples of the raised rate.
fn delay(factor: Factor, quality: Quality) -> usize {
    filters(factor, quality).fold(0, |delay, (count, _)| 2 * delay + 2 * count - 1)
}

/// Room in which sound at the raised rate waits after filters with this delay in samples of that
/// rate, so that the whole delay is a whole number of samples of the lower rate. The second result
/// is that number.
fn waiting<S: Sample>(delay: usize, factor: Factor) -> (WithPast<S>, usize) {
    let latency = delay.div_ceil(factor.get());
    let wait = latency * factor.get() - delay;
    (WithPast::new(wait, LONGEST * factor.get()), latency)
}

fn doublers<S: Sample>(factor: Factor, quality: Quality) -> Vec<Doubler<S>> {
    let longest = (0..).map(|stage| LONGEST << stage);
    filters(factor, quality)
        .zip(longest)
        .map(|((count, edge), longest)| Doubler::new(count, edge, longest))
        .collect()
}

/// Raises at most `LONGEST` samples.
fn raise<S: Sample>(doublers: &mut [Doubler<S>], sound: &[S], raised: &mut [S]) {
    let mut samples = sound.len();
    let mut doublers = doublers.iter_mut().peekable();
    if let Some(first) = doublers.peek_mut() {
        first.input(samples).copy_from_slice(sound);
    }
    while let Some(doubler) = doublers.next() {
        samples *= 2;
        match doublers.peek_mut() {
            Some(next) => doubler.run(next.input(samples)),
            None => doubler.run(raised),
        }
    }
}

/// Raises the rate of one channel, for what only has to be looked at there, such as peaks between
/// samples.
///
/// ```
/// # use tonemill_nodes::tools::{Factor, Quality, Raiser};
/// let mut raiser = Raiser::new(Factor::X8, Quality::Render);
/// let mut raised = [0.0_f32; 8 * 32];
/// raiser.process(&[0.5; 32], &mut raised);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Raiser<S> {
    doublers: Vec<Doubler<S>>,
    raised: WithPast<S>,
    factor: Factor,
    latency: usize,
}

impl<S: Sample> Raiser<S> {
    /// A raiser that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, quality: Quality) -> Self {
        let (raised, latency) = waiting(delay(factor, quality), factor);
        Self {
            doublers: doublers(factor, quality),
            raised,
            factor,
            latency,
        }
    }

    /// How much later the raised sound comes, in samples of the lower rate: the sample that goes in
    /// at place `n` comes out at place `(n + latency) * factor`.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// Raises a stretch into `raised`, which is longer by the factor.
    ///
    /// # Panics
    ///
    /// If the lengths do not fit.
    pub fn process(&mut self, sound: &[S], raised: &mut [S]) {
        let factor = self.factor.get();
        assert_eq!(
            raised.len(),
            sound.len() * factor,
            "samples of raised sound"
        );
        for (sound, raised) in sound
            .chunks(LONGEST)
            .zip(raised.chunks_mut(LONGEST * factor))
        {
            let samples = raised.len();
            raise(&mut self.doublers, sound, self.raised.stretch(samples));
            raised.copy_from_slice(&self.raised.all()[..samples]);
            self.raised.end(samples);
        }
    }
}

impl<S: Sample> Memory for Raiser<S> {
    fn reset(&mut self) {
        self.doublers.reset();
        self.raised.reset();
    }

    fn end_step(&mut self) -> bool {
        self.doublers.end_step() & self.raised.end_step()
    }
}

/// Lowers the rate of one channel that was made at a higher one, such as the sum of some voices.
#[derive(Debug, Clone, PartialEq)]
pub struct Lowerer<S> {
    /// From the lowest rate to the highest.
    halvers: Vec<Halver<S>>,
    raised: WithPast<S>,
    factor: Factor,
    latency: usize,
}

impl<S: Sample> Lowerer<S> {
    /// A lowerer that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, quality: Quality) -> Self {
        Self::after(0, factor, quality)
    }

    /// For sound that is late already, by so many samples of the raised rate.
    fn after(late: usize, factor: Factor, quality: Quality) -> Self {
        let (raised, latency) = waiting(late + delay(factor, quality), factor);
        let longest = (0..).map(|stage| LONGEST << stage);
        Self {
            halvers: filters(factor, quality)
                .zip(longest)
                .map(|((count, edge), longest)| Halver::new(count, edge, longest))
                .collect(),
            raised,
            factor,
            latency,
        }
    }

    /// How much later the lowered sound comes, in samples of the lower rate: the sample that goes
    /// in at place `n * factor` comes out at place `n + latency`.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// Lowers `raised` into `sound`, which is shorter by the factor.
    ///
    /// # Panics
    ///
    /// If the lengths do not fit.
    pub fn process(&mut self, raised: &[S], sound: &mut [S]) {
        let factor = self.factor.get();
        assert_eq!(
            raised.len(),
            sound.len() * factor,
            "samples of raised sound"
        );
        for (raised, sound) in raised
            .chunks(LONGEST * factor)
            .zip(sound.chunks_mut(LONGEST))
        {
            self.raised.stretch(raised.len()).copy_from_slice(raised);
            self.lower(sound);
        }
    }

    /// Lowers what is in the input, at most `LONGEST` samples of the lower rate.
    fn lower(&mut self, sound: &mut [S]) {
        let samples = sound.len() * self.factor.get();
        let raised = &mut self.raised.all_mut()[..samples];
        let mut left = samples;
        for halver in self.halvers.iter_mut().rev() {
            halver.run(&mut raised[..left]);
            left /= 2;
        }
        sound.copy_from_slice(&raised[..left]);
        self.raised.end(samples);
    }
}

impl<S: Sample> Memory for Lowerer<S> {
    fn reset(&mut self) {
        self.halvers.reset();
        self.raised.reset();
    }

    fn end_step(&mut self) -> bool {
        self.halvers.end_step() & self.raised.end_step()
    }
}

/// Lets something compute one channel at a higher rate, so that the new frequencies it makes do
/// not fold back.
///
/// Up to 20 kHz at 44.1 kHz, or 0.907 of Nyquist at any rate, the filters change no level by more
/// than 0.0001 dB in the best quality. Above that they take highs away. Where that matters, only
/// [the change](ChangeOversampler) goes through them.
///
/// ```
/// # use tonemill_nodes::tools::{Factor, Oversampler, Quality, Side};
/// // Multiplies two sounds, which makes sums and differences of their frequencies.
/// let mut oversampler = Oversampler::new(Factor::X2, Quality::Render);
/// let mut side = Side::new(Factor::X2, Quality::Render);
///
/// let (mut sound, other) = ([0.5_f32; 32], [0.25; 32]);
/// let mut others = [0.0; 2 * 32];
/// side.process(&other, &mut others);
/// oversampler.process(&mut sound, |place, raised| {
///     for (sample, other) in raised.iter_mut().zip(&others[place..]) {
///         *sample *= *other;
///     }
/// });
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Oversampler<S> {
    doublers: Vec<Doubler<S>>,
    lowerer: Lowerer<S>,
}

impl<S: Sample> Oversampler<S> {
    /// An oversampler that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, quality: Quality) -> Self {
        Self::with_late(0, factor, quality)
    }

    /// For a computation that is late by so many samples of the raised rate.
    fn with_late(late: usize, factor: Factor, quality: Quality) -> Self {
        Self {
            doublers: doublers(factor, quality),
            lowerer: Lowerer::after(late + delay(factor, quality), factor, quality),
        }
    }

    /// The delay of the sound in samples, the same for every frequency. It is shorter than that of
    /// a [`Raiser`] and a [`Lowerer`] together.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.lowerer.latency
    }

    /// Raises the sound, lets `compute` change it there, and lowers it again.
    ///
    /// `compute` is called for one part of the stretch after the other, with the place of the part
    /// in the stretch, in samples of the raised rate.
    pub fn process(&mut self, sound: &mut [S], mut compute: impl FnMut(usize, &mut [S])) {
        let factor = self.lowerer.factor.get();
        for (part, sound) in sound.chunks_mut(LONGEST).enumerate() {
            let raised = self.lowerer.raised.stretch(sound.len() * factor);
            raise(&mut self.doublers, sound, raised);
            compute(part * LONGEST * factor, raised);
            self.lowerer.lower(sound);
        }
    }
}

impl<S: Sample> Memory for Oversampler<S> {
    fn reset(&mut self) {
        self.doublers.reset();
        self.lowerer.reset();
    }

    fn end_step(&mut self) -> bool {
        self.doublers.end_step() & self.lowerer.end_step()
    }
}

/// Raises a second sound so that it lines up with the one that an [`Oversampler`] of the same factor
/// and quality raises. A [`Raiser`] would delay it by a little more, up to a whole sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Side<S> {
    doublers: Vec<Doubler<S>>,
    factor: Factor,
}

impl<S: Sample> Side<S> {
    /// One that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, quality: Quality) -> Self {
        Self {
            doublers: doublers(factor, quality),
            factor,
        }
    }

    /// Raises a stretch into `raised`, which is longer by the factor.
    ///
    /// # Panics
    ///
    /// If the lengths do not fit.
    pub fn process(&mut self, sound: &[S], raised: &mut [S]) {
        let factor = self.factor.get();
        assert_eq!(
            raised.len(),
            sound.len() * factor,
            "samples of raised sound"
        );
        for (sound, raised) in sound
            .chunks(LONGEST)
            .zip(raised.chunks_mut(LONGEST * factor))
        {
            raise(&mut self.doublers, sound, raised);
        }
    }
}

impl<S: Sample> Memory for Side<S> {
    fn reset(&mut self) {
        self.doublers.reset();
    }

    fn end_step(&mut self) -> bool {
        self.doublers.end_step()
    }
}

/// An [`Oversampler`] for what a computation adds to the sound. Only that goes through the
/// filters, and the sound itself is just delayed.
///
/// So what is not changed passes bit for bit, up to Nyquist. The filters pass the change up to 0.907
/// of Nyquist, and take it away from there on: at Nyquist a quarter of it is left. So close to
/// Nyquist, the sound stays more and more as it came, whatever the computation does. A drive does
/// not make it louder there, and a level does not make it as quiet as the rest. Strong sound in
/// this range meets its mirror image in the filters, which makes false tones, almost all of them up
/// there as well.
///
/// ```
/// # use tonemill_core::{ControlStep, Line};
/// # use tonemill_nodes::tools::{ChangeOversampler, Factor, Quality, SoftSaturation};
/// let late = SoftSaturation::<f32>::LATE;
/// let mut oversampler = ChangeOversampler::new(Factor::X32, Quality::Render, late);
/// assert_eq!(oversampler.latency(), 89);
///
/// // Both stand still during this control step of 32 samples, which are 1,024 at the raised rate.
/// let step = ControlStep::new(32 * 32).expect("a power of two");
/// let (drive, level) = (Line::new(4.0, 4.0, step), Line::new(0.5, 0.5, step));
/// let mut saturation = SoftSaturation::default();
/// let mut sound = [0.5_f32; 32];
/// oversampler.process(&mut sound, |place, raised| {
///     saturation.change(raised, drive, level, place);
/// });
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeOversampler<S> {
    oversampler: Oversampler<S>,
    /// The sound as it came in.
    original: DelayLine<S>,
}

impl<S: Sample> ChangeOversampler<S> {
    /// One that has heard only silence, for a computation whose result is `late` by so many samples
    /// of the raised rate.
    #[must_use]
    pub fn new(factor: Factor, quality: Quality, late: usize) -> Self {
        let oversampler = Oversampler::with_late(late, factor, quality);
        Self {
            original: DelayLine::new(oversampler.latency(), LONGEST),
            oversampler,
        }
    }

    /// The delay of the sound in samples, the same for every frequency.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.oversampler.latency()
    }

    /// Raises the sound, lets `change` replace it by what is to be added to the sound as it came in,
    /// lowers only that, and adds it.
    ///
    /// `change` is called for one part of the stretch after the other, with the place of the part in
    /// the stretch, in samples of the raised rate.
    pub fn process(&mut self, sound: &mut [S], mut change: impl FnMut(usize, &mut [S])) {
        let factor = self.oversampler.lowerer.factor.get();
        let mut original = [S::ZERO; LONGEST];
        for (part, sound) in sound.chunks_mut(LONGEST).enumerate() {
            let original = &mut original[..sound.len()];
            self.original.write(sound);
            self.original.read(self.latency(), original);
            self.original.advance(sound.len());
            let start = part * LONGEST * factor;
            self.oversampler
                .process(sound, |_, raised| change(start, raised));
            for (sound, original) in sound.iter_mut().zip(original) {
                // Adding nothing would turn a negative zero into a positive one.
                *sound = if *sound == S::ZERO {
                    *original
                } else {
                    *original + *sound
                };
            }
        }
    }
}

impl<S: Sample> Memory for ChangeOversampler<S> {
    fn reset(&mut self) {
        self.oversampler.reset();
        self.original.reset();
    }

    fn end_step(&mut self) -> bool {
        self.oversampler.end_step() & self.original.end_step()
    }
}

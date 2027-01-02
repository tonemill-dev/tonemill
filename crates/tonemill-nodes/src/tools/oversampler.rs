//! Raising a sample rate and lowering it again.

use tonemill_core::profile::Fidelity;
use tonemill_core::{ControlStep, Sample, SampleRate};

use super::allpass::{Chains, Sections};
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

    /// The highest factor that is not above this one, such as what a
    /// [`Profile`](tonemill_core::profile::Profile) allows. The lowest is [`Self::X2`]: without any
    /// oversampling, new frequencies would fold back at full level.
    #[must_use]
    pub const fn at_most(factor: u32) -> Self {
        match factor {
            0..=3 => Self::X2,
            4..=7 => Self::X4,
            8..=15 => Self::X8,
            16..=31 => Self::X16,
            _ => Self::X32,
        }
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

/// How the filters between two rates delay a sound, in the words of equalizers and converters.
///
/// Both kinds change no level in the range that they pass, and stop what would fold into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhaseResponse {
    /// Every frequency by the same time, so that waves keep their shape: 1.7 ms at 48 kHz for both
    /// ways together with full fidelity. The tools give it as their latency, a whole number of
    /// samples.
    ///
    /// This is for effects. A sound that did not go through the filters, within the effect or on
    /// another way through the graph, can wait for as long, and both then line up.
    ///
    /// Its filters add samples up before they weigh them. So sound above a tenth of the largest
    /// number of its type can come out as something that is no number.
    Linear,
    /// Each frequency as little as such a filter can, highs more than lows, with a latency of 0. At
    /// 48 kHz the way down takes 0.04 to 0.07 ms up to 10 kHz and 0.16 ms at 20 kHz, and the way up
    /// at most a sample more.
    ///
    /// A latency of 0 only means that nothing has to wait, and not that the sound lines up with what
    /// went in: it still comes later by these times. Where the same sound also comes another way, as
    /// a dry path beside it or in a crossfade between both, the two cancel each other's highs, and
    /// no delay can mend it.
    ///
    /// So this is for what makes a sound, as the voices of an instrument. Loud edges overshoot by
    /// more than with linear phase, as all of their ringing comes after them.
    Minimum,
}

/// The filters with linear phase between a rate and `factor` times that rate, the lowest first: how
/// many points each has at one side of its centre, and up to where it passes, in parts of its lower
/// rate.
///
/// The first one passes 20 kHz at 44.1 kHz. All others only have to pass what the first one left,
/// which takes fewer points the higher the rate is.
fn filters(factor: Factor, fidelity: Fidelity) -> impl Iterator<Item = (usize, f64)> {
    const EDGES: [f64; 5] = [20.0 / 44.1, 0.25, 0.125, 0.0625, 0.03125];
    // 159, 27, 15, 11 and 7 points, or 127 and 23 for the first two.
    let counts = match fidelity {
        Fidelity::Full => [40, 7, 4, 3, 2],
        Fidelity::Reduced => [32, 6, 4, 3, 2],
    };
    counts.into_iter().zip(EDGES).take(factor.stages())
}

/// The same with minimum phase: how many sections each filter has in both of its chains, and up to
/// where it passes.
///
/// The first one stops at -130 dB, or -104 dB with reduced fidelity, and all together at -125 or
/// -98 dB.
fn recursive_filters(factor: Factor, fidelity: Fidelity) -> impl Iterator<Item = (Sections, f64)> {
    use Sections::{Five, Four, One, Two};

    let sections = match fidelity {
        Fidelity::Full => [Five, Two, Two, One, One],
        Fidelity::Reduced => [Four, Two, One, One, One],
    };
    let edges = std::iter::successors(Some(20.0 / 44.1), |edge| Some(edge / 2.0));
    sections.into_iter().zip(edges).take(factor.stages())
}

/// The delay of the filters one way, in samples of the raised rate.
fn delay(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> usize {
    match phase {
        PhaseResponse::Linear => {
            filters(factor, fidelity).fold(0, |delay, (count, _)| 2 * delay + 2 * count - 1)
        }
        PhaseResponse::Minimum => 0,
    }
}

/// Room in which sound at the raised rate waits after filters with this delay in samples of that
/// rate, so that the whole delay is a whole number of samples of the lower rate. The second result
/// is that number.
fn waiting<S: Sample>(delay: usize, factor: Factor) -> (WithPast<S>, usize) {
    let latency = whole(delay, factor);
    let wait = latency * factor.get() - delay;
    (WithPast::new(wait, LONGEST * factor.get()), latency)
}

/// The samples of the lower rate in which a delay of the raised rate is over.
const fn whole(delay: usize, factor: Factor) -> usize {
    delay.div_ceil(factor.get())
}

/// All filters of one way, from the lowest rate to the highest. `L` is one with linear phase.
#[derive(Debug, Clone, PartialEq)]
enum Filters<L> {
    Linear(Vec<L>),
    Minimum(Vec<Chains>),
}

impl<L> Filters<L> {
    /// `linear` makes a filter from its count, its edge and the longest stretch of its lower rate.
    fn new(
        factor: Factor,
        fidelity: Fidelity,
        phase: PhaseResponse,
        linear: impl Fn(usize, f64, usize) -> L,
    ) -> Self {
        match phase {
            PhaseResponse::Linear => Self::Linear(
                filters(factor, fidelity)
                    .zip((0..).map(|stage| LONGEST << stage))
                    .map(|((count, edge), longest)| linear(count, edge, longest))
                    .collect(),
            ),
            PhaseResponse::Minimum => Self::Minimum(
                recursive_filters(factor, fidelity)
                    .map(|(sections, edge)| Chains::new(sections, edge))
                    .collect(),
            ),
        }
    }
}

impl<S: Sample> Filters<Doubler<S>> {
    /// Raises at most `LONGEST` samples.
    fn raise(&mut self, sound: &[S], raised: &mut [S]) {
        let mut samples = sound.len();
        match self {
            Self::Linear(doublers) => {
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
            Self::Minimum(chains) => {
                let end = raised.len();
                raised[end - samples..].copy_from_slice(sound);
                for chains in chains {
                    samples *= 2;
                    chains.double(&mut raised[end - samples..]);
                }
            }
        }
    }
}

impl<S: Sample> Filters<Halver<S>> {
    /// Lowers at most `LONGEST` samples of the lowest rate in place, to the start of `raised`.
    fn lower(&mut self, raised: &mut [S]) {
        let mut samples = raised.len();
        let mut stretch = || {
            let stretch = samples;
            samples /= 2;
            stretch
        };
        match self {
            Self::Linear(halvers) => {
                for halver in halvers.iter_mut().rev() {
                    halver.run(&mut raised[..stretch()]);
                }
            }
            Self::Minimum(chains) => {
                for chains in chains.iter_mut().rev() {
                    chains.halve(&mut raised[..stretch()]);
                }
            }
        }
    }
}

impl<L: Memory> Memory for Filters<L> {
    fn reset(&mut self) {
        match self {
            Self::Linear(filters) => filters.reset(),
            Self::Minimum(filters) => filters.reset(),
        }
    }

    fn end_step(&mut self) -> bool {
        match self {
            Self::Linear(filters) => filters.end_step(),
            Self::Minimum(filters) => filters.end_step(),
        }
    }
}

/// Raises the rate of one channel, for what only has to be looked at there, such as peaks between
/// samples.
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_nodes::tools::{Factor, PhaseResponse, Raiser};
/// let mut raiser = Raiser::new(Factor::X8, Fidelity::Full, PhaseResponse::Linear);
/// let mut raised = [0.0_f32; 8 * 32];
/// raiser.process(&[0.5; 32], &mut raised);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Raiser<S> {
    doublers: Filters<Doubler<S>>,
    raised: WithPast<S>,
    factor: Factor,
    latency: usize,
}

impl<S: Sample> Raiser<S> {
    /// A raiser that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        let (raised, latency) = waiting(delay(factor, fidelity, phase), factor);
        Self {
            doublers: Filters::new(factor, fidelity, phase, Doubler::new),
            raised,
            factor,
            latency,
        }
    }

    /// How much later the raised sound comes, in samples of the lower rate. With linear phase, the
    /// sample that goes in at place `n` comes out at place `(n + latency) * factor`.
    ///
    /// With [minimum phase](PhaseResponse::Minimum) it is 0, but the sound does not line up with
    /// what went in. A path beside it, or a crossfade with it, cancels highs.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// The [latency](Self::latency) of one that is made like this, without making it.
    pub(crate) fn latency_with(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> usize {
        whole(delay(factor, fidelity, phase), factor)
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
            self.doublers.raise(sound, self.raised.stretch(samples));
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
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_nodes::tools::{Factor, Lowerer, PhaseResponse};
/// // Nothing else plays these voices, so nothing has to line up with them.
/// let mut lowerer = Lowerer::new(Factor::X2, Fidelity::Full, PhaseResponse::Minimum);
/// assert_eq!(lowerer.latency(), 0);
/// let (voices, mut sound) = ([0.5_f32; 2 * 32], [0.0; 32]);
/// lowerer.process(&voices, &mut sound);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Lowerer<S> {
    halvers: Filters<Halver<S>>,
    raised: WithPast<S>,
    factor: Factor,
    latency: usize,
}

impl<S: Sample> Lowerer<S> {
    /// A lowerer that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        Self::after(0, factor, fidelity, phase)
    }

    /// For sound that is late already, by so many samples of the raised rate.
    fn after(late: usize, factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        let (raised, latency) = waiting(late + delay(factor, fidelity, phase), factor);
        Self {
            halvers: Filters::new(factor, fidelity, phase, Halver::new),
            raised,
            factor,
            latency,
        }
    }

    /// How much later the lowered sound comes, in samples of the lower rate. With linear phase, the
    /// sample that goes in at place `n * factor` comes out at place `n + latency`.
    ///
    /// With [minimum phase](PhaseResponse::Minimum) it is 0, but the sound does not line up with
    /// what went in. A path beside it, or a crossfade with it, cancels highs.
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
        self.halvers.lower(raised);
        sound.copy_from_slice(&raised[..sound.len()]);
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
/// than 0.0001 dB with full fidelity. Above that they take highs away. Where that matters, only
/// [the change](ChangeOversampler) goes through them, always with linear phase.
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_nodes::tools::{Factor, Oversampler, PhaseResponse, Side};
/// // Multiplies two sounds, which makes sums and differences of their frequencies.
/// let phase = PhaseResponse::Linear;
/// let mut oversampler = Oversampler::new(Factor::X2, Fidelity::Full, phase);
/// let mut side = Side::new(Factor::X2, Fidelity::Full, phase);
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
    doublers: Filters<Doubler<S>>,
    lowerer: Lowerer<S>,
}

impl<S: Sample> Oversampler<S> {
    /// An oversampler that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        Self::with_late(0, factor, fidelity, phase)
    }

    /// For a computation that is late by so many samples of the raised rate.
    fn with_late(late: usize, factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        Self {
            doublers: Filters::new(factor, fidelity, phase, Doubler::new),
            lowerer: Lowerer::after(
                late + delay(factor, fidelity, phase),
                factor,
                fidelity,
                phase,
            ),
        }
    }

    /// The delay of the sound in samples. With linear phase it is the same for every frequency, and
    /// shorter than that of a [`Raiser`] and a [`Lowerer`] together.
    ///
    /// With [minimum phase](PhaseResponse::Minimum) it is 0, but the sound does not line up with
    /// what went in. A path beside it, or a crossfade with it, cancels highs.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.lowerer.latency
    }

    /// The [latency](Self::latency) of one that is made like this, without making it.
    #[must_use]
    pub fn latency_with(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> usize {
        whole(2 * delay(factor, fidelity, phase), factor)
    }

    /// Raises the sound, lets `compute` change it there, and lowers it again.
    ///
    /// `compute` is called for one part of the stretch after the other, with the place of the part
    /// in the stretch, in samples of the raised rate.
    pub fn process(&mut self, sound: &mut [S], mut compute: impl FnMut(usize, &mut [S])) {
        let factor = self.lowerer.factor.get();
        for (part, sound) in sound.chunks_mut(LONGEST).enumerate() {
            let raised = self.lowerer.raised.stretch(sound.len() * factor);
            self.doublers.raise(sound, raised);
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

/// Raises a second sound so that it lines up with the one that an [`Oversampler`] of the same
/// factor, fidelity and phase raises. A [`Raiser`] with linear phase would delay it by a little more,
/// up to a whole sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Side<S> {
    doublers: Filters<Doubler<S>>,
    factor: Factor,
}

impl<S: Sample> Side<S> {
    /// One that has heard only silence.
    #[must_use]
    pub fn new(factor: Factor, fidelity: Fidelity, phase: PhaseResponse) -> Self {
        Self {
            doublers: Filters::new(factor, fidelity, phase, Doubler::new),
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
            self.doublers.raise(sound, raised);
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
/// filters, and the sound itself is just delayed. Both have to line up, so the phase is linear.
///
/// So what is not changed passes bit for bit, up to Nyquist. The filters pass the change up to 0.907
/// of Nyquist, and take it away from there on: at Nyquist a quarter of it is left. So close to
/// Nyquist, the sound stays more and more as it came, whatever the computation does. A drive does
/// not make it louder there, and a level does not make it as quiet as the rest. Strong sound in
/// this range meets its mirror image in the filters, which makes false tones, almost all of them up
/// there as well.
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_core::{ControlStep, Line};
/// # use tonemill_nodes::tools::{ChangeOversampler, Factor, SoftSaturation};
/// let late = SoftSaturation::<f32>::LATE;
/// let mut oversampler = ChangeOversampler::new(Factor::X32, Fidelity::Full, late);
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
    pub fn new(factor: Factor, fidelity: Fidelity, late: usize) -> Self {
        let oversampler = Oversampler::with_late(late, factor, fidelity, PhaseResponse::Linear);
        Self {
            original: DelayLine::new(Self::memory_with(oversampler.latency()), LONGEST),
            oversampler,
        }
    }

    /// The delay of the sound in samples, the same for every frequency.
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.oversampler.latency()
    }

    /// The [latency](Self::latency) of one that is made like this, without making it.
    #[must_use]
    pub fn latency_with(factor: Factor, fidelity: Fidelity, late: usize) -> usize {
        let both_ways = 2 * delay(factor, fidelity, PhaseResponse::Linear);
        whole(late + both_ways, factor)
    }

    /// The samples after which nothing that was heard before them is left in the filters, for this
    /// latency. Each filter is symmetric, so it remembers twice as many as it delays by. Two more are
    /// for the parts of a sample at both ends.
    const fn memory_with(latency: usize) -> usize {
        2 * latency + 2
    }

    /// After so many samples without a change, [`pass`](Self::pass) gives the same as
    /// [`process`](Self::process).
    pub(crate) const fn memory(&self) -> usize {
        Self::memory_with(self.latency())
    }

    /// Lets the filters forget all that they have heard, but not the sound that is still to come out.
    pub(crate) fn forget(&mut self) {
        self.oversampler.reset();
    }

    /// Only delays the sound. The filters do not hear it, so it has to be
    /// [heard again](Self::rewind) before there is a change.
    pub(crate) fn pass(&mut self, sound: &mut [S]) {
        for sound in sound.chunks_mut(LONGEST) {
            self.original.write(sound);
            self.original.read(self.latency(), sound);
            self.original.advance(sound.len());
        }
    }

    /// Goes back by as many samples as the filters remember. When all that [`replay`](Self::replay)
    /// gives until then has gone through [`process`](Self::process), the filters are as if they had
    /// heard all the sound that has only passed.
    pub(crate) fn rewind(&mut self) {
        self.original.rewind(self.memory());
    }

    /// The next stretch after [`rewind`](Self::rewind), as it came in.
    pub(crate) fn replay(&self, sound: &mut [S]) {
        self.original.replay(sound);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// After a rest the filters are as they would be if they had heard all of the sound.
    #[test]
    fn a_rest_leaves_no_trace() {
        let square = |_: usize, raised: &mut [f64]| {
            for sample in raised {
                *sample *= *sample;
            }
        };
        let sound: Vec<f64> = (0..2_000_u32)
            .map(|place| f64::from(place * place % 1_009) / 1_009.0 - 0.5)
            .collect();
        for factor in [Factor::X2, Factor::X4, Factor::X8, Factor::X16, Factor::X32] {
            for fidelity in [Fidelity::Full, Fidelity::Reduced] {
                let mut awake = ChangeOversampler::new(factor, fidelity, 1);
                let mut rested = awake.clone();
                awake.process(&mut sound.clone(), square);

                rested.pass(&mut sound.clone());
                rested.rewind();
                let mut left = rested.memory();
                while left > 0 {
                    let mut again = [0.0; LONGEST];
                    let again = &mut again[..left.min(LONGEST)];
                    rested.replay(again);
                    rested.process(again, square);
                    left -= again.len();
                }
                assert_eq!(awake.oversampler, rested.oversampler, "{factor:?}");
                let [mut one, mut other] = [[0.25; LONGEST]; 2];
                awake.process(&mut one, square);
                rested.process(&mut other, square);
                assert_eq!(one, other, "{factor:?}");
            }
        }
    }
}

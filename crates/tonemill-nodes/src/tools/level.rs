//! How loud sound is, from sample to sample.

use std::f64::consts::{PI, TAU};

use tonemill_core::profile::Fidelity;
use tonemill_core::{Sample, SampleRate, math};

use super::channels::Channels;
use super::memory::{Memory, QUIETEST, settle};
use super::number;
use super::oversampler::{Factor, PhaseResponse, Raiser};
use super::past::WithPast;

/// What counts as the level of a sound.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Detector {
    /// The mean power over about 5 ms. This is close to how loud something seems.
    #[default]
    MeanLevel,
    /// The peaks, which show each stroke.
    Peaks,
}

/// Samples that are computed in one go. Longer stretches are cut.
const LONGEST: usize = 32;

/// Two copies of the sound, one a quarter of a cycle behind the other at every frequency from 20 Hz
/// up to 20 Hz below Nyquist. For a steady tone, the sum of their squares stands still.
///
/// The copies are made by filters that let every frequency pass at the same level and only turn it.
/// Together they are the two halves of an elliptic filter that takes one half of all frequencies
/// away. Moved by a quarter of the rate, it takes away all that turn backwards (R. Ansari,
/// 1987). At worst, at the ends of the range, -67 dB of those is left at 48 kHz, and so much the sum
/// still moves. At higher rates the lowest frequency is a smaller part of the rate. One more pair of
/// filters makes up for that, and a sound that begins takes as long to be noticed as at 48 kHz.
#[derive(Debug, Clone, PartialEq)]
struct QuarterTurn {
    /// The filters come in pairs, one for each copy.
    points: Box<[[f64; 2]]>,
    /// Two channels are computed side by side.
    channels: Box<[TwoChannels]>,
}

/// The state of each filter, for the next sample and the one after it. In each, there is the first
/// copy of both channels, and then the second one.
#[derive(Debug, Clone, Default, PartialEq)]
struct TwoChannels {
    states: [[[f64; 4]; 2]; QuarterTurn::MOST_PAIRS],
    /// The second copy is late by one sample.
    late: [f64; 2],
}

impl QuarterTurn {
    /// At rates up to 48 kHz, and at higher ones.
    const PAIRS: usize = 6;
    const MOST_PAIRS: usize = 7;
    /// The lowest frequency, in hertz.
    const LOWEST: f64 = 20.0;

    /// One for sound that comes at so many times the rate of the session.
    fn new(channels: usize, rate: SampleRate, times: f64) -> Self {
        let pairs = if rate.hz() > 48_000 {
            Self::MOST_PAIRS
        } else {
            Self::PAIRS
        };
        let mut points = vec![[0.0; 2]; pairs].into_boxed_slice();
        let turned = turning_points(2 * pairs, Self::LOWEST / (times * f64::from(rate.hz())));
        for (point, turned) in points.as_flattened_mut().iter_mut().zip(turned) {
            *point = turned;
        }
        Self {
            points,
            channels: vec![TwoChannels::default(); channels.div_ceil(2)].into(),
        }
    }
}

impl Memory for QuarterTurn {
    fn reset(&mut self) {
        self.channels.fill(TwoChannels::default());
    }

    fn end_step(&mut self) -> bool {
        self.channels.iter_mut().fold(true, |is_silent, channels| {
            let states = channels.states.as_flattened_mut().as_flattened_mut();
            settle(states, QUIETEST) & settle(&mut channels.late, QUIETEST) & is_silent
        })
    }
}

impl TwoChannels {
    /// The power of the next sample of both channels: the mean of the squares of both copies. That
    /// of a steady tone is half the square of its peak.
    #[expect(
        clippy::inline_always,
        reason = "for both levels, which take half as long again if it stays a call"
    )]
    #[inline(always)]
    fn next(&mut self, points: &[[f64; 2]], sound: [f64; 2]) -> [f64; 2] {
        let mut copies = [sound[0], sound[1], sound[0], sound[1]];
        for (state, points) in self.states.iter_mut().zip(points) {
            let points = [points[0], points[0], points[1], points[1]];
            let input = copies;
            for lane in 0..4 {
                copies[lane] = input[lane] * points[lane] + state[0][lane];
                state[0][lane] = state[1][lane];
                state[1][lane] = copies[lane] * points[lane] - input[lane];
            }
        }
        let late = std::mem::replace(&mut self.late, [copies[2], copies[3]]);
        std::array::from_fn(|channel| {
            let (first, second) = (copies[channel], late[channel]);
            let sum = first * first + second * second;
            0.5 * sum
        })
    }
}

/// The points of so many filters that turn sound, from the lowest. `edge` is the lowest frequency
/// as a part of the sample rate.
///
/// They are the squares of the poles of an elliptic half-band filter, by the series of Jacobi (R. A.
/// Valenzuela and A. G. Constantinides, 1983).
fn turning_points(count: usize, edge: f64) -> impl Iterator<Item = f64> {
    let mean = |mut a: f64, mut b: f64| {
        // It doubles the exact digits each time.
        for _ in 0..8 {
            (a, b) = (f64::midpoint(a, b), (a * b).sqrt());
        }
        a
    };
    let selectivity = math::tan(PI * (0.25 - edge));
    let selectivity = selectivity * selectivity;
    let other = (1.0 - selectivity * selectivity).sqrt();
    let nome = math::exp(-PI * mean(1.0, other) / mean(1.0, selectivity));

    (1..=count).map(move |index| {
        let angle = PI * number(index) / number(2 * count + 1);
        let (mut above, mut below) = (0.0, 0.5);
        let mut sign = 1.0;
        for n in 0..12 {
            let n = f64::from(n);
            above += sign * math::powf(nome, n * (n + 1.0)) * math::sin((2.0 * n + 1.0) * angle);
            sign = -sign;
            let n = n + 1.0;
            below += sign * math::powf(nome, n * n) * math::cos(2.0 * n * angle);
        }
        let ratio = above / below;
        let ratio = ratio * ratio * nome.sqrt();
        let root = ((1.0 - ratio * selectivity) * (1.0 - ratio / selectivity)).sqrt();
        let root = root / (1.0 + ratio);
        (1.0 - root) / (1.0 + root)
    })
}

/// The mean power of the loudest channel. So the same sound reads the same on one side and on both.
///
/// The square of a tone swings at twice its frequency. A gain that follows this swing bends the
/// tone, which makes harmonics, and false tones where they fold back. So it takes the squares of the
/// sound and of a copy that is turned by a quarter of a cycle: for a steady tone their sum stands
/// still.
///
/// What turns the copy also delays the bass. So it takes the smoothed squares as well, lowered so
/// far that their swing stays below the steady level of any tone from the lowest one up, and as far
/// below Nyquist, and uses the higher of both. The lower that tone, the less the squares count, and
/// the later a bass is heard.
///
/// With 5 ms and a lowest tone of 30 Hz, those are the squares lowered by 1.9 dB. A tone that begins
/// reaches 63% of its power after so many milliseconds:
///
/// | 30 Hz | 60 Hz | 100 Hz | 1 kHz |
/// |---|---|---|---|
/// | 8.4 | 6.5 | 9.1 | 5.4 |
///
/// The last 1.9 dB of a bass come later: 60 Hz has 80% after 15 ms.
///
/// The squares are computed in `f64`. They have room for every `f32`, and for an `f64` up to 1e153.
/// The level of louder sound means nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct MeanLevel {
    channels: usize,
    turn: QuarterTurn,
    /// How much of the distance to a new power the level goes with each sample, and the same for each
    /// of two stages that take as long together.
    share: f64,
    share_of_stage: f64,
    /// What the smoothed squares count beside a turned copy.
    early: f64,
    means: Box<[Means]>,
}

/// The mean powers of two channels: from the turned copy, and from the squares after one and after
/// two stages.
#[derive(Debug, Clone, Default, PartialEq)]
struct Means {
    turned: [f64; 2],
    stages: [[f64; 2]; 2],
}

/// Goes a share of the way to new values, as a condenser follows a voltage.
#[inline]
fn follow(values: &mut [f64; 2], to: [f64; 2], share: f64) {
    for (value, to) in values.iter_mut().zip(to) {
        *value += (to - *value) * share;
    }
}

impl MeanLevel {
    /// A level that has heard only silence, for so many channels. It goes 63% of the way to a
    /// new level within about `seconds`. The level of a steady tone stands still from `lowest` up,
    /// in hertz. Below 20 Hz none does.
    #[must_use]
    pub fn new(channels: usize, rate: SampleRate, seconds: f64, lowest: f64) -> Self {
        let hertz = f64::from(rate.hz());
        let share = |seconds: f64| 1.0 - math::exp(-1.0 / (seconds * hertz));
        // The square of a tone swings by all of its mean. This is what both stages leave of it.
        let angle = TAU * lowest * seconds;
        let swing = 1.0 / (1.0 + angle * angle);
        Self {
            channels,
            turn: QuarterTurn::new(channels, rate, 1.0),
            share: share(seconds),
            share_of_stage: share(seconds / 2.0),
            early: 1.0 / (1.0 + swing),
            means: vec![Means::default(); channels.div_ceil(2)].into(),
        }
    }

    /// Fills `levels` with the power at each sample: the highest one of all channels, each with the
    /// mean of its squares. That of a tone is half the square of its peak.
    ///
    /// # Panics
    ///
    /// If there are not as many channels as this level was made for, or if they are not as long as
    /// `levels`.
    pub fn process<'a, S: Sample>(
        &mut self,
        channels: impl IntoIterator<Item = &'a [S]>,
        levels: &mut [S],
    ) {
        levels.fill(S::ZERO);
        let mut channels = Channels::with_length(levels.len(), channels);
        for (pair, means) in self.means.iter_mut().enumerate() {
            let sound = [
                channels.next(),
                // The second one of the last pair may be missing.
                if 2 * pair + 1 < self.channels {
                    channels.next()
                } else {
                    &[]
                },
            ];
            for (place, level) in levels.iter_mut().enumerate() {
                let samples =
                    sound.map(|sound| sound.get(place).copied().unwrap_or(S::ZERO).into());
                let squares = samples.map(|sample| sample * sample);
                let [first, second] = &mut means.stages;
                follow(first, squares, self.share_of_stage);
                follow(second, *first, self.share_of_stage);
                let power = self.turn.channels[pair].next(&self.turn.points, samples);
                follow(&mut means.turned, power, self.share);
                let [first, second]: [f64; 2] = std::array::from_fn(|channel| {
                    math::max(self.early * second[channel], means.turned[channel])
                });
                *level = math::max(S::from_f64(math::max(first, second)), *level);
            }
        }
        channels.end();
    }

    /// Takes over what another one has heard if that is louder, as a node does that
    /// [goes on from another one](tonemill_core::node::Node::go_on_from). Both can be made for other
    /// channels and times. As the level is that of the loudest channel, all begin there.
    pub fn go_on_from(&mut self, old: &Self) {
        let loudest = |values: fn(&Means) -> [f64; 2]| {
            let values = old.means.iter().flat_map(values);
            values.fold(0.0, math::max)
        };
        let turned = loudest(|means| means.turned);
        let stages = [
            loudest(|means| means.stages[0]),
            loudest(|means| means.stages[1]),
        ];
        for means in &mut self.means {
            means.turned = means.turned.map(|own| math::max(own, turned));
            for (own, stage) in means.stages.iter_mut().zip(stages) {
                *own = own.map(|own| math::max(own, stage));
            }
        }
    }
}

impl Memory for MeanLevel {
    fn reset(&mut self) {
        self.turn.reset();
        self.means.fill(Means::default());
    }

    fn end_step(&mut self) -> bool {
        let is_silent = self.turn.end_step();
        self.means.iter_mut().fold(is_silent, |is_silent, means| {
            settle(&mut means.turned, QUIETEST * QUIETEST)
                & settle(means.stages.as_flattened_mut(), QUIETEST * QUIETEST)
                & is_silent
        })
    }
}

/// The envelope of the loudest channel, found at twice the rate and without a swing: for a steady
/// tone it stands still at its peak, although the tone crosses zero.
///
/// It is the peak only of one tone at a time. Where many frequencies meet, it takes them as if
/// they met in another way, since its filters delay each by another time. A click reads 1.8 dB too
/// low, and a kick 1 dB too high. Steady noise reads up to 1.6 dB too high, a saw 2.5 dB and a
/// square 5 dB. Constant sound reads 3 dB too high. Where no peak may be missed, as in a limiter,
/// [`TruePeak`] is the right one.
///
/// Whatever follows the peaks makes sharp corners, as they rise and fall at once. So the
/// levels come at twice the rate, and what turns them into a gain should compute there as well.
///
/// As with a [`MeanLevel`], sound in `f64` has a level up to 1e153, and sound in `f32` up to a tenth of
/// the largest number. That of louder sound means nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakLevel<S> {
    raisers: Vec<Raiser<S>>,
    turn: QuarterTurn,
}

impl<S: Sample> PeakLevel<S> {
    /// A level that has heard only silence, for so many channels.
    #[must_use]
    pub fn new(channels: usize, rate: SampleRate, fidelity: Fidelity) -> Self {
        Self {
            raisers: vec![Raiser::new(Factor::X2, fidelity, PhaseResponse::Linear); channels],
            turn: QuarterTurn::new(channels, rate, 2.0),
        }
    }

    /// How much later than the sound its level comes, in samples of the sound.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.raisers.first().map_or(0, Raiser::latency)
    }

    /// The [latency](Self::latency) of one with this fidelity, without making it.
    #[must_use]
    pub fn latency_with(fidelity: Fidelity) -> usize {
        Raiser::<S>::latency_with(Factor::X2, fidelity, PhaseResponse::Linear)
    }

    /// Fills `levels` with the peak at each sample and halfway to the next one, so there are two
    /// for each sample of the channels.
    ///
    /// # Panics
    ///
    /// If there are not as many channels as this level was made for, or if they are not half as long
    /// as `levels`.
    pub fn process<'a>(&mut self, channels: impl IntoIterator<Item = &'a [S]>, levels: &mut [S]) {
        assert!(levels.len() % 2 == 0, "two levels for each sample");
        levels.fill(S::ZERO);
        let mut channels = Channels::with_length(levels.len() / 2, channels);
        for (pair, raisers) in self.raisers.chunks_mut(2).enumerate() {
            let mut sound = [&[][..]; 2];
            for sound in &mut sound[..raisers.len()] {
                *sound = channels.next();
            }
            let turned = &mut self.turn.channels[pair];
            for (part, levels) in levels.chunks_mut(2 * LONGEST).enumerate() {
                let start = part * LONGEST;
                let mut raised = [[S::ZERO; 2 * LONGEST]; 2];
                for ((sound, raised), raiser) in sound.iter().zip(&mut raised).zip(&mut *raisers) {
                    let sound = &sound[start..start + levels.len() / 2];
                    raiser.process(sound, &mut raised[..levels.len()]);
                }
                // Two loops, as the compiler can compute several of the second one side by side.
                let mut powers = [[0.0; 2]; 2 * LONGEST];
                let sound = raised[0].iter().zip(&raised[1]);
                for (power, (left, right)) in powers[..levels.len()].iter_mut().zip(sound) {
                    *power = turned.next(&self.turn.points, [(*left).into(), (*right).into()]);
                }
                for (level, [first, second]) in levels.iter_mut().zip(powers) {
                    let peak = S::from_f64((2.0 * math::max(first, second)).sqrt());
                    *level = math::max(peak, *level);
                }
            }
        }
        channels.end();
    }
}

impl<S: Sample> Memory for PeakLevel<S> {
    fn reset(&mut self) {
        self.raisers.reset();
        self.turn.reset();
    }

    fn end_step(&mut self) -> bool {
        self.raisers.end_step() & self.turn.end_step()
    }
}

/// The highest point of the wave between the samples, over all channels: what a converter makes of
/// the sound, and what a limiter has to keep below its ceiling.
///
/// The wave is computed at eight times the rate, or four times with reduced fidelity, and a
/// parabola through three points finds the crest between them. For sound below 0.9 of Nyquist it
/// reads at most 0.01 dB too low, or 0.07 dB with reduced fidelity.
#[derive(Debug, Clone, PartialEq)]
pub struct TruePeak<S> {
    channels: Vec<Wave<S>>,
    factor: Factor,
}

#[derive(Debug, Clone, PartialEq)]
struct Wave<S> {
    raiser: Raiser<S>,
    /// The raised sound, after the last two points of the past.
    points: WithPast<S>,
}

impl<S: Sample> TruePeak<S> {
    /// A meter that has heard only silence, for so many channels.
    #[must_use]
    pub fn new(channels: usize, fidelity: Fidelity) -> Self {
        let factor = Self::factor(fidelity);
        let wave = Wave {
            raiser: Raiser::new(factor, fidelity, PhaseResponse::Linear),
            points: WithPast::new(2, LONGEST * factor.get()),
        };
        Self {
            channels: vec![wave; channels],
            factor,
        }
    }

    /// How much later than the sound its peaks come, in samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.channels
            .first()
            .map_or(0, |wave| wave.raiser.latency())
    }

    /// The [latency](Self::latency) of one with this fidelity, without making it.
    #[must_use]
    pub fn latency_with(fidelity: Fidelity) -> usize {
        Raiser::<S>::latency_with(Self::factor(fidelity), fidelity, PhaseResponse::Linear)
    }

    const fn factor(fidelity: Fidelity) -> Factor {
        match fidelity {
            Fidelity::Full => Factor::X8,
            Fidelity::Reduced => Factor::X4,
        }
    }

    /// Fills `peaks` with the highest point of the wave between the sample before and each sample.
    ///
    /// # Panics
    ///
    /// If there are not as many channels as this meter was made for, or if they are not as long as
    /// `peaks`.
    pub fn process<'a>(&mut self, channels: impl IntoIterator<Item = &'a [S]>, peaks: &mut [S]) {
        peaks.fill(S::ZERO);
        let factor = self.factor.get();
        let mut crests = [S::ZERO; LONGEST * Factor::X8.get()];
        let mut channels = Channels::with_length(peaks.len(), channels);
        for wave in &mut self.channels {
            let channel = channels.next();
            for (peaks, sound) in peaks.chunks_mut(LONGEST).zip(channel.chunks(LONGEST)) {
                let points = sound.len() * factor;
                wave.raiser.process(sound, wave.points.stretch(points));
                let windows = wave.points.all().windows(3);
                for (crest, points) in crests[..points].iter_mut().zip(windows) {
                    *crest = crest_near(points);
                }
                for (peak, crests) in peaks.iter_mut().zip(crests.chunks_exact(factor)) {
                    // Four at a time. The compiler does not do this by itself, because the order
                    // makes a difference to what is not a number.
                    let mut highest = [*peak; 4];
                    for crests in crests.chunks_exact(4) {
                        for (highest, crest) in highest.iter_mut().zip(crests) {
                            *highest = math::max(*crest, *highest);
                        }
                    }
                    *peak = highest.into_iter().fold(*peak, math::max);
                }
                wave.points.end(points);
            }
        }
        channels.end();
    }
}

impl<S: Sample> Memory for TruePeak<S> {
    fn reset(&mut self) {
        self.channels.reset();
    }

    fn end_step(&mut self) -> bool {
        self.channels.end_step()
    }
}

impl<S: Sample> Memory for Wave<S> {
    fn reset(&mut self) {
        self.raiser.reset();
        self.points.reset();
    }

    fn end_step(&mut self) -> bool {
        self.raiser.end_step() & self.points.end_step()
    }
}

/// How far the wave goes near the middle one of three points: up to the crest of a parabola if that
/// point is the farthest, and to the point otherwise.
#[expect(
    clippy::needless_bitwise_bool,
    reason = "without a branch, the compiler computes several side by side"
)]
#[inline]
fn crest_near<S: Sample>(points: &[S]) -> S {
    let (before, point, after) = (points[0], points[1], points[2]);
    let farthest = (point.abs() >= before.abs()) & (point.abs() >= after.abs());
    let bend = before - point - point + after;
    let slope = after - before;
    if farthest & (bend != S::ZERO) {
        // The square of a slope has no number where sound is close to the largest one.
        (point - slope * (slope / (S::from_f64(8.0) * bend))).abs()
    } else {
        point.abs()
    }
}

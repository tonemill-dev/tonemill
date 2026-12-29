//! Filters that double or halve a sample rate, with linear phase. Those with minimum phase are in
//! [`allpass`](super::allpass).
//!
//! Every second point of such a filter is zero, except for the one in the centre, which is a half.
//! So raising a rate keeps the samples that are there and computes only those between them.

use std::f64::consts::PI;

use tonemill_core::{Sample, math};

use super::memory::Memory;
use super::number;
use super::past::WithPast;

/// Outputs that are computed side by side.
const LANES: usize = 16;

/// The points on one side of the centre that are not zero, from the centre outwards. The filter
/// has `4 * count - 1` points.
///
/// It passes frequencies up to `edge` times the lower rate and stops their mirror images. Both
/// errors are the same, and about the smallest that so many points allow. In `y`, the cosine of
/// the frequency, the response is a half and an odd polynomial that has to stay close to a half
/// wherever the filter passes. The slope of such a polynomial is close to a Chebyshev polynomial of
/// the second kind over that range (P. Zahradnik, M. Vlcek and R. Unbehauen, "Almost equiripple FIR
/// half-band filters", 1999). So here one is written as a sum of cosines, which is easy to
/// integrate, and scaled.
fn points(count: usize, edge: f64) -> Vec<f64> {
    let square = |x: f64| x * x;
    let edge = square(math::cos(PI * edge));

    // More places than cosines, so that the sums below are exact.
    let places = 4 * count;
    let slope: Vec<(f64, f64)> = (0..places)
        .map(|place| {
            let angle = PI * (number(place) + 0.5) / number(places);
            let x = (2.0 * square(math::cos(angle)) - 1.0 - edge) / (1.0 - edge);
            let (mut before, mut value) = (0.0, 1.0);
            for _ in 1..count {
                (before, value) = (value, 2.0 * x * value - before);
            }
            (angle, value)
        })
        .collect();
    let cosines: Vec<f64> = (0..=count)
        .map(|n| {
            // One more than there are, which has to be zero.
            let share = |&(angle, value): &(f64, f64)| value * math::cos(2.0 * number(n) * angle);
            if n < count {
                slope.iter().map(share).sum()
            } else {
                0.0
            }
        })
        .collect();
    let side: Vec<f64> = (0..count)
        .map(|n| (cosines[n] - cosines[n + 1]) / number(2 * n + 1))
        .collect();

    // The response swings between its value at 0 Hz and that at the next turn. Their mean becomes
    // the half that is missing.
    let turn = math::cos(PI / number(count));
    let square_of_turn = f64::midpoint((1.0 - edge) * turn, 1.0 + edge);
    let (mut before, mut cosine) = (square_of_turn.sqrt(), square_of_turn.sqrt());
    let mut sum = 0.0;
    for point in &side {
        sum += point * (1.0 + cosine);
        (before, cosine) = (cosine, 2.0 * (2.0 * square_of_turn - 1.0) * cosine - before);
    }
    side.iter().map(|point| point / (2.0 * sum)).collect()
}

/// Adds up `LANES` outputs of the filter without its centre. The window begins with the oldest
/// sample that the first output needs, and has `LANES + 2 * points.len() - 1` samples.
#[expect(
    clippy::inline_always,
    reason = "a call hands the outputs over in memory, which costs much where there are few points"
)]
#[inline(always)]
fn sums<S: Sample, const LANES: usize>(points: &[S], window: &[S]) -> [S; LANES] {
    let count = points.len();
    let mut sums = [S::ZERO; LANES];
    // The samples of the same distance from the centre have the same point.
    let earlier = window[..LANES + count - 1].windows(LANES).rev();
    let later = window[count..].windows(LANES);
    for ((point, earlier), later) in points.iter().zip(earlier).zip(later) {
        for ((sum, earlier), later) in sums.iter_mut().zip(earlier).zip(later) {
            *sum += (*earlier + *later) * *point;
        }
    }
    sums
}

/// Adds up one output of the filter without its centre.
#[inline]
fn sum<S: Sample, const COUNT: usize>(points: &[S; COUNT], window: &[S]) -> S {
    let mut sum = S::ZERO;
    for (distance, point) in points.iter().enumerate() {
        sum += (window[COUNT - 1 - distance] + window[COUNT + distance]) * *point;
    }
    sum
}

/// Doubles a rate, and delays by `2 * count - 1` samples of the higher one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Doubler<S> {
    points: Box<[S]>,
    sound: WithPast<S>,
}

impl<S: Sample> Doubler<S> {
    /// Computes at most `longest` samples of the lower rate at a time.
    pub(super) fn new(count: usize, edge: f64, longest: usize) -> Self {
        Self {
            // Twice as large, as every second sample of the higher rate is missing at first.
            points: points(count, edge)
                .iter()
                .map(|point| S::from_f64(2.0 * point))
                .collect(),
            sound: WithPast::new(2 * count - 1, longest),
        }
    }

    /// Where the next stretch belongs before [`run`](Self::run).
    pub(super) fn input(&mut self, samples: usize) -> &mut [S] {
        self.sound.stretch(samples)
    }

    /// Doubles the rate of the stretch in the input, half as long as `raised`.
    pub(super) fn run(&mut self, raised: &mut [S]) {
        let samples = raised.len() / 2;
        match *self.points {
            [a, b] => self.short([a, b], raised),
            [a, b, c] => self.short([a, b, c], raised),
            [a, b, c, d] => self.short([a, b, c, d], raised),
            _ => self.long(raised),
        }
        self.sound.end(samples);
    }

    /// Most samples come from filters with few points. With a number of them that the compiler knows,
    /// it computes several samples at once, but only in a function of its own.
    #[inline(never)]
    fn short<const COUNT: usize>(&self, points: [S; COUNT], raised: &mut [S]) {
        let windows = self.sound.all().windows(2 * COUNT);
        for (pair, window) in raised.chunks_exact_mut(2).zip(windows) {
            pair[0] = sum(&points, window);
            pair[1] = window[COUNT];
        }
    }

    fn long(&self, raised: &mut [S]) {
        let mut blocks = raised.chunks_exact_mut(2 * LANES);
        let mut place = 0;
        for block in &mut blocks {
            self.block::<LANES>(place, block);
            place += LANES;
        }
        for pair in blocks.into_remainder().chunks_exact_mut(2) {
            self.block::<1>(place, pair);
            place += 1;
        }
    }

    #[inline]
    fn block<const LANES: usize>(&self, place: usize, raised: &mut [S]) {
        let count = self.points.len();
        let window = &self.sound.all()[place..place + LANES + 2 * count - 1];
        let between = sums::<S, LANES>(&self.points, window);
        // With slices of a known length, the compiler writes several samples at once.
        let (centre, raised) = (&window[count..count + LANES], &mut raised[..2 * LANES]);
        for place in 0..LANES {
            raised[2 * place] = between[place];
            raised[2 * place + 1] = centre[place];
        }
    }
}

impl<S: Sample> Memory for Doubler<S> {
    fn reset(&mut self) {
        self.sound.reset();
    }

    fn end_step(&mut self) -> bool {
        self.sound.end_step()
    }
}

/// Halves a rate, and delays by `2 * count - 1` samples of the higher one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Halver<S> {
    points: Box<[S]>,
    /// The first sample of each pair.
    first: WithPast<S>,
    /// The second sample of each pair, of which only that in the centre counts.
    second: WithPast<S>,
}

impl<S: Sample> Halver<S> {
    /// Computes at most `longest` samples of the lower rate at a time.
    pub(super) fn new(count: usize, edge: f64, longest: usize) -> Self {
        Self {
            points: points(count, edge).into_iter().map(S::from_f64).collect(),
            first: WithPast::new(2 * count - 1, longest),
            second: WithPast::new(count, longest),
        }
    }

    /// Halves the rate of a stretch in place: the first half of `sound` is the result.
    pub(super) fn run(&mut self, sound: &mut [S]) {
        let samples = sound.len() / 2;
        let pairs = sound.chunks_exact(2);
        let stretches = (self.first.stretch(samples).iter_mut()).zip(self.second.stretch(samples));
        for (pair, (first, second)) in pairs.zip(stretches) {
            *first = pair[0];
            *second = pair[1];
        }

        let lowered = &mut sound[..samples];
        match *self.points {
            [a, b] => self.short([a, b], lowered),
            [a, b, c] => self.short([a, b, c], lowered),
            [a, b, c, d] => self.short([a, b, c, d], lowered),
            _ => self.long(lowered),
        }
        self.first.end(samples);
        self.second.end(samples);
    }

    /// As [`Doubler::short`].
    #[inline(never)]
    fn short<const COUNT: usize>(&self, points: [S; COUNT], lowered: &mut [S]) {
        let half = S::from_f64(0.5);
        let windows = self.first.all().windows(2 * COUNT);
        for ((lowered, centre), window) in lowered.iter_mut().zip(self.second.all()).zip(windows) {
            *lowered = sum(&points, window) + *centre * half;
        }
    }

    fn long(&self, lowered: &mut [S]) {
        let mut blocks = lowered.chunks_exact_mut(LANES);
        let mut place = 0;
        for block in &mut blocks {
            self.block::<LANES>(place, block);
            place += LANES;
        }
        for sample in blocks.into_remainder().chunks_exact_mut(1) {
            self.block::<1>(place, sample);
            place += 1;
        }
    }

    #[inline]
    fn block<const LANES: usize>(&self, place: usize, lowered: &mut [S]) {
        let half = S::from_f64(0.5);
        let window = &self.first.all()[place..place + LANES + 2 * self.points.len() - 1];
        let sides = sums::<S, LANES>(&self.points, window);
        // As above.
        let centre = &self.second.all()[place..place + LANES];
        let lowered = &mut lowered[..LANES];
        for place in 0..LANES {
            lowered[place] = sides[place] + centre[place] * half;
        }
    }
}

impl<S: Sample> Memory for Halver<S> {
    fn reset(&mut self) {
        self.first.reset();
        self.second.reset();
    }

    fn end_step(&mut self) -> bool {
        self.first.end_step() & self.second.end_step()
    }
}

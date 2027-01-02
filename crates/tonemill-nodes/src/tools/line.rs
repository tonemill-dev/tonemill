//! Lines that delay.

use std::f64::consts::PI;

use tonemill_core::{Line, Sample, math};

use super::memory::{Memory, QUIETEST, settle};
use super::{number, whole};

/// Samples from which an [`Interpolator`] computes one between them.
const POINTS: usize = 32;
/// The same on one side.
const HALF: f64 = 16.0;
/// How much wider it reaches at most, to take highs away.
const WIDEST: f64 = 4.0;
/// Samples from which it then computes one.
const MOST_POINTS: usize = 136;
/// Points that are added up side by side. All numbers of points are multiples of this.
const LANES: usize = 8;

/// The past of one channel, for echoes and everything else that is late.
///
/// Every stretch, of at most a set number of samples, goes through three calls. Sound that is only delayed is written and then read:
///
/// ```
/// # use tonemill_nodes::tools::DelayLine;
/// let mut line = DelayLine::new(48_000, 32);
/// let mut sound = [0.5_f32; 32];
/// line.write(&sound);
/// line.read(1_000, &mut sound);
/// line.advance(32);
/// ```
///
/// In a loop, the sound that is written depends on what was read. So it is read first, and the
/// delay has to be at least as long as the stretch.
#[derive(Debug, Clone, PartialEq)]
pub struct DelayLine<S> {
    /// A ring, whose length is a power of two.
    samples: Box<[S]>,
    /// The place in the ring at which the stretch begins.
    now: usize,
    longest: usize,
    stretch: usize,
    /// Samples since the last end of a control step.
    unsettled: usize,
    /// The latest samples before the last end of a control step that are all 0.
    silent: usize,
}

impl<S: Sample> DelayLine<S> {
    /// A line full of silence, for delays of up to `longest` samples and stretches of up to
    /// `stretch` samples.
    #[must_use]
    pub fn new(longest: usize, stretch: usize) -> Self {
        let samples = (Self::reach(longest) + stretch).next_power_of_two();
        Self {
            samples: vec![S::ZERO; samples].into(),
            now: 0,
            longest,
            stretch,
            unsettled: 0,
            silent: samples,
        }
    }

    /// How many samples ago the oldest one was that can be read. The widest filter of an
    /// [`Interpolator`] needs samples on both sides of a delay, and holds a shorter one where it has
    /// them.
    fn reach(longest: usize) -> usize {
        longest.max(whole(HALF * WIDEST)) + MOST_POINTS / 2
    }

    /// Writes the sound of this stretch.
    ///
    /// # Panics
    ///
    /// If the stretch is longer than this line was made for.
    pub fn write(&mut self, sound: &[S]) {
        assert!(sound.len() <= self.stretch, "the stretch is too long");
        let (first, second) = self.samples.split_at_mut(self.now);
        let (at_end, at_start) = sound.split_at(sound.len().min(second.len()));
        second[..at_end.len()].copy_from_slice(at_end);
        first[..at_start.len()].copy_from_slice(at_start);
    }

    /// Moves on to the next stretch, after one of so many samples.
    pub fn advance(&mut self, samples: usize) {
        self.now = self.index(samples);
        self.unsettled += samples;
    }

    /// Goes back by so many samples, at most the longest delay, so that they can be read with
    /// [`replay`](Self::replay) and written once more.
    pub(crate) fn rewind(&mut self, samples: usize) {
        self.now = self.index(0_usize.wrapping_sub(samples));
        // They count again when they are written.
        self.silent = self.silent.saturating_sub(samples);
    }

    /// Reads what was written for this stretch before [`rewind`](Self::rewind).
    pub(crate) fn replay(&self, sound: &mut [S]) {
        self.copy(0, 0, sound);
    }

    /// Reads what was written `delay` samples before each sample of the stretch, bit for bit. A
    /// delay above the longest one is held there.
    pub fn read(&self, delay: usize, sound: &mut [S]) {
        self.copy(0, delay.min(self.longest), sound);
    }

    /// The same behind a gain, which saves the copy in between.
    pub(crate) fn read_with_gain(&self, delay: usize, gain: S, sound: &mut [S]) {
        let start = self.index(0_usize.wrapping_sub(delay.min(self.longest)));
        let past = &self.samples[start..];
        let (first, second) = sound.split_at_mut(sound.len().min(past.len()));
        for (sound, past) in [(first, past), (second, &*self.samples)] {
            for (sample, past) in sound.iter_mut().zip(past) {
                *sample = *past * gain;
            }
        }
    }

    /// Reads between the samples, while the delay in samples moves along a line. `first` is the
    /// place of the stretch in the control step of that line.
    ///
    /// The delay is held between 16 samples, for which the interpolator needs to look ahead, and the
    /// longest one. In a loop it has to be 16 samples longer than the stretch.
    ///
    /// A delay that gets shorter raises the pitch. What would then come out above Nyquist is
    /// filtered out, up to 3.7 times the pitch at which it was written. For this the interpolator
    /// looks further ahead, by up to 64 samples. A delay that stands still at a whole number of
    /// samples gives the same bits as [`read`](Self::read).
    pub fn read_between(
        &self,
        interpolator: &Interpolator<S>,
        delay: Line<f64>,
        first: usize,
        sound: &mut [S],
    ) {
        let mut next = [0.0];
        delay.write(0, &mut next);
        let speed = 1.0 - (next[0] - delay.start());
        let width = Interpolator::<S>::width(speed);

        let mut delays = [0.0; 32];
        let mut weights = [S::ZERO; MOST_POINTS];
        for (part, sound) in sound.chunks_mut(delays.len()).enumerate() {
            let start = part * delays.len();
            let delays = &mut delays[..sound.len()];
            delay.write(first + start, delays);
            for ((sample, delay), place) in sound.iter_mut().zip(delays).zip(start..) {
                let points = interpolator.weigh(*delay, width, self.longest, &mut weights);
                *sample = self.sum(place, points, &weights);
            }
        }
    }

    /// The same along a path, which many lines can share. `early` is by how many samples the path
    /// lies later for this line. It may be no more than what the path keeps free ahead of it.
    pub fn read_along(&self, path: &Path<S>, early: usize, sound: &mut [S]) {
        let points = path.points.iter().zip(&path.weights);
        for (place, (sample, (points, weights))) in sound.iter_mut().zip(points).enumerate() {
            *sample = self.sum(place.wrapping_add(early), *points, weights);
        }
    }

    /// Adds up the samples around one place before the one at `place` in the stretch.
    #[inline]
    fn sum(&self, place: usize, points: Points, weights: &[S; MOST_POINTS]) -> S {
        let weights = &weights[..points.count];
        let start = self.index(place.wrapping_sub(points.oldest));
        if let Some(past) = self.samples.get(start..start + points.count) {
            weighted(past, weights)
        } else {
            let mut past = [S::ZERO; MOST_POINTS];
            self.copy(place, points.oldest, &mut past[..points.count]);
            weighted(&past, weights)
        }
    }

    /// Copies what follows a sample that is `delay` samples older than the one at `place` in the
    /// stretch.
    #[inline]
    fn copy(&self, place: usize, delay: usize, sound: &mut [S]) {
        let start = self.index(place.wrapping_sub(delay));
        let at_end = sound.len().min(self.samples.len() - start);
        let (first, second) = sound.split_at_mut(at_end);
        first.copy_from_slice(&self.samples[start..start + at_end]);
        second.copy_from_slice(&self.samples[..second.len()]);
    }

    /// The index of a place in the stretch, or before it if the place has wrapped around.
    fn index(&self, place: usize) -> usize {
        // The length is a power of two.
        self.now.wrapping_add(place) & (self.samples.len() - 1)
    }
}

impl<S: Sample> Memory for DelayLine<S> {
    /// Takes longer the longer the line is.
    fn reset(&mut self) {
        self.samples.fill(S::ZERO);
        self.now = 0;
        self.unsettled = 0;
        self.silent = self.samples.len();
    }

    /// Comes after [`advance`](Self::advance), and looks only at the samples of this step. The line
    /// is silent once nothing that can still be read is anything but 0.
    fn end_step(&mut self) -> bool {
        let ring = self.samples.len();
        let latest = self.unsettled.min(ring);
        self.unsettled = 0;
        let start = self.index(0_usize.wrapping_sub(latest));
        let at_end = latest.min(ring - start);
        let is_silent = settle(&mut self.samples[start..start + at_end], QUIETEST)
            & settle(&mut self.samples[..latest - at_end], QUIETEST);
        self.silent = if is_silent {
            ring.min(self.silent + latest)
        } else {
            0
        };
        self.silent >= Self::reach(self.longest)
    }
}

/// Adds up samples, each with its weight. There is a multiple of [`LANES`] of them.
#[inline]
fn weighted<S: Sample>(samples: &[S], weights: &[S]) -> S {
    let mut sums = [S::ZERO; LANES];
    for (samples, weights) in samples.chunks_exact(LANES).zip(weights.chunks_exact(LANES)) {
        for (lane, sum) in sums.iter_mut().enumerate() {
            *sum += samples[lane] * weights[lane];
        }
    }
    sums.into_iter().fold(S::ZERO, |all, sum| all + sum)
}

/// The samples from which one between them is computed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Points {
    /// How many samples ago the first one was.
    oldest: usize,
    count: usize,
}

/// Where a stretch is read in the past while the delay goes any way: which samples count for each of
/// its own, and how much. It is worked out once for all [`DelayLine`]s that are read there.
#[derive(Debug, Clone, PartialEq)]
pub struct Path<S> {
    longest: usize,
    points: Box<[Points]>,
    weights: Box<[[S; MOST_POINTS]]>,
}

impl<S: Sample> Path<S> {
    /// Memory for lines with delays of up to `longest` samples and stretches of up to `stretch`
    /// samples.
    #[must_use]
    pub fn new(longest: usize, stretch: usize) -> Self {
        Self {
            longest,
            points: vec![Points::default(); stretch].into(),
            weights: vec![[S::ZERO; MOST_POINTS]; stretch].into(),
        }
    }

    /// Goes along these delays in samples for the next stretch. They begin with that of the sample
    /// before it, and there is one more for each sample.
    ///
    /// The interpolator looks as far ahead as the speed of each sample asks for, and each delay is
    /// held as in [`read_between`](DelayLine::read_between).
    pub fn follow(&mut self, interpolator: &Interpolator<S>, delays: &[f64]) {
        let all = self.points.iter_mut().zip(&mut self.weights);
        for ((points, weights), pair) in all.zip(delays.windows(2)) {
            let width = Interpolator::<S>::width(1.0 - (pair[1] - pair[0]));
            *points = interpolator.weigh(pair[1], width, self.longest, weights);
        }
    }
}

/// Computes sound between samples, for a [`DelayLine`] whose delay moves.
///
/// It is a table, and many lines can share one. Up to 0.8 of Nyquist its error is below -85 dB, and
/// below -98 dB up to half of Nyquist. Sound above that range loses level between the samples,
/// and gains false tones close to Nyquist while the delay moves.
#[derive(Debug, Clone, PartialEq)]
pub struct Interpolator<S> {
    /// The weights of all points, from the oldest to the latest, for delays that lie further and
    /// further from one whole number of samples to the next.
    rows: Box<[[S; POINTS]]>,
    /// The same weights one after the other, from the end of the filter to its middle, each with the
    /// next one.
    slope: Box<[[S; 2]]>,
}

impl<S: Sample> Interpolator<S> {
    /// Delays between two samples for which there is a row. Between them, weights lie on straight
    /// lines, with an error of -115 dB.
    const ROWS: usize = 512;

    /// Computes the table.
    #[must_use]
    pub fn new() -> Self {
        let row = |row: usize| {
            let share = number(row) / number(Self::ROWS);
            std::array::from_fn(|point| S::from_f64(shape(HALF - number(point) - share)))
        };
        let weight = |place: usize| S::from_f64(shape(HALF - number(place) / number(Self::ROWS)));
        let middle = Self::ROWS * POINTS / 2;
        Self {
            rows: (0..=Self::ROWS).map(row).collect(),
            slope: (0..=middle)
                .map(|place| [weight(place), weight(place + 1)])
                .collect(),
        }
    }

    /// Works out the weights of the samples around a delay, for a filter that is `width` times as wide.
    /// The delay is held where all that it needs is there.
    #[inline]
    fn weigh(
        &self,
        delay: f64,
        width: f64,
        longest: usize,
        weights: &mut [S; MOST_POINTS],
    ) -> Points {
        let nearest = HALF * width;
        let farthest = math::max(number(longest), nearest);
        let delay = math::clamp(delay, nearest, farthest);
        if width > 1.0 {
            return self.weigh_wide(delay, width, weights);
        }
        let samples = delay.floor();
        let place = (delay - samples) * number(Self::ROWS);
        let row = whole(place);
        let share = S::from_f64(place - number(row));
        let rows = self.rows[row].iter().zip(&self.rows[row + 1]);
        for (weight, (this, next)) in weights.iter_mut().zip(rows) {
            *weight = *this + (*next - *this) * share;
        }
        Points {
            oldest: whole(samples) + POINTS / 2,
            count: POINTS,
        }
    }

    /// The same with more points, `width` times as far apart in the shape of the filter.
    fn weigh_wide(&self, delay: f64, width: f64, weights: &mut [S; MOST_POINTS]) -> Points {
        let latest = whole((delay - HALF * width).ceil());
        let oldest = whole((delay + HALF * width).floor());
        let count = (oldest - latest + 1).next_multiple_of(LANES);
        let oldest = latest + count - 1;

        // Places in the table, from one end of the filter to the other.
        let apart = number(Self::ROWS) / width;
        let first = (delay - number(oldest)) * apart;
        let level = S::from_f64(1.0 / width);
        let steps: [f64; LANES] = std::array::from_fn(|lane| number(lane) * apart);
        for (part, weights) in weights[..count].chunks_exact_mut(LANES).enumerate() {
            let first = first + number(part * LANES) * apart;
            let places = steps.map(|step| {
                let distance = (first + step).abs();
                math::max(HALF * number(Self::ROWS) - distance, 0.0)
            });
            let wholes = places.map(whole);
            let shares: [S; LANES] =
                std::array::from_fn(|lane| S::from_f64(places[lane] - number(wholes[lane])));
            for ((weight, whole), share) in weights.iter_mut().zip(wholes).zip(shares) {
                let [this, next] = self.slope[whole.min(self.slope.len() - 1)];
                *weight = (this + (next - this) * share) * level;
            }
        }
        Points { oldest, count }
    }

    /// How much wider the filter has to be for a line that is read at `speed` times the speed at
    /// which it is written.
    ///
    /// Its slope takes 0.17 of Nyquist on both sides of its middle. What folds back from this
    /// slope may only reach down to 0.9 of Nyquist, and so the middle has to lie at 0.93. Up to
    /// a speed of 1.1, nothing that the line holds can fold further down than that. So close below,
    /// the filter begins to move, and jumps nowhere.
    fn width(speed: f64) -> f64 {
        const MIDDLE: f64 = 0.93;
        const START: f64 = 1.05;
        const ALL: f64 = 1.1;
        let speed = speed.abs();
        let slope = (ALL / MIDDLE - 1.0) / (ALL - START);
        let width = math::min(1.0 + (speed - START) * slope, speed / MIDDLE);
        // In this order, what is not a number becomes the widest, and a wild path leads nowhere else.
        math::max(math::min(width, WIDEST), 1.0)
    }
}

impl<S: Sample> Default for Interpolator<S> {
    fn default() -> Self {
        Self::new()
    }
}

/// The weight of a sample at this distance: a sinc under a Kaiser window.
fn shape(distance: f64) -> f64 {
    /// Trades the width of the slope at Nyquist for the error below it.
    const BETA: f64 = 9.0;
    /// The height of the window before it is brought to 1.
    const HIGHEST: f64 = bessel(BETA);

    let inside = 1.0 - (distance / HALF) * (distance / HALF);
    if distance == 0.0 {
        1.0
    } else if distance.fract() == 0.0 || inside <= 0.0 {
        // Exactly, so that whole delays leave every bit as it was.
        0.0
    } else {
        let sinc = math::sin(PI * distance) / (PI * distance);
        sinc * bessel(BETA * inside.sqrt()) / HIGHEST
    }
}

/// The modified Bessel function of order 0, as its power series.
const fn bessel(x: f64) -> f64 {
    let quarter = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    let mut n = 1.0;
    while n < 40.0 {
        term *= quarter / (n * n);
        sum += term;
        n += 1.0;
    }
    sum
}

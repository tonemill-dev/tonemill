//! Filters with minimum phase that double or halve a sample rate, by feeding back.
//!
//! Such a filter is the mean of two chains of allpass sections, one of which is late by a sample.
//! Up to a quarter of the higher rate both turn a sound alike, and add up. Above that they come to
//! differ by half a turn, and cancel. The sections only look at every second sample. So each chain
//! runs at the lower rate, on one sample of each pair.

use std::f64::consts::PI;

use tonemill_core::{Sample, math};

use super::memory::{Memory, QUIETEST, settle};
use super::number;

/// Samples of the lower rate that are computed in one go. Longer stretches are cut.
const LONGEST: usize = 32;

/// A number for each of the two chains, which are computed side by side.
type Both = [f64; 2];

/// A section of each chain.
///
/// With the point `a`, its formula is `y[n] = x[n - 1] + a * (x[n] - y[n - 1])`. Put into itself,
/// that becomes `y[n] = a * (x[n] - x[n - 2]) + (1 - a²) * x[n - 1] + a² * y[n - 2]`, which does not
/// wait for the output before. So a processor can work on two of them at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Section {
    point: Both,
    square: Both,
    rest: Both,
}

impl Section {
    fn new(point: Both) -> Self {
        let square = point.map(|point| point * point);
        Self {
            point,
            square,
            rest: square.map(|square| 1.0 - square),
        }
    }

    /// The output from the input, the last two inputs, the latest first, and the last output but
    /// one.
    #[inline]
    fn output(&self, input: Both, [last, before]: [Both; 2], output: Both) -> Both {
        std::array::from_fn(|chain| {
            self.point[chain] * (input[chain] - before[chain])
                + self.rest[chain] * last[chain]
                + self.square[chain] * output[chain]
        })
    }
}

/// How many sections each chain has. The filters between two rates need no others, and each number
/// has code of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sections {
    One = 1,
    Two = 2,
    Four = 4,
    Five = 5,
}

/// The last two inputs of each section, the latest first. They are the outputs of the section before
/// it, so those of the last section come at the end.
type Past = [[Both; 2]];

/// The two chains without a past, for any number of sounds. They compute in `f64` for every type of
/// sample: close to the edge, `f32` would add noise.
#[derive(Debug, Clone, PartialEq)]
struct Filter {
    count: Sections,
    sections: Box<[Section]>,
}

/// The two chains for one sound.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Chains {
    filter: Filter,
    past: Box<Past>,
}

impl Chains {
    /// Chains of so many sections each. They pass frequencies up to `edge` times the lower rate and
    /// stop their mirror images.
    pub(super) fn new(count: Sections, edge: f64) -> Self {
        Self {
            filter: Filter::new(count, edge),
            past: vec![[[0.0; 2]; 2]; count as usize + 1].into(),
        }
    }

    /// Doubles the rate of a stretch in place: the second half of `sound` is what comes in.
    pub(super) fn double<S: Sample>(&mut self, sound: &mut [S]) {
        self.filter.double(&mut self.past, sound);
    }

    /// Halves the rate of a stretch in place: the first half of `sound` is the result.
    pub(super) fn halve<S: Sample>(&mut self, sound: &mut [S]) {
        self.filter.halve(&mut self.past, sound);
    }
}

impl Filter {
    fn new(count: Sections, edge: f64) -> Self {
        Self {
            count,
            sections: points(2 * count as usize, edge)
                .chunks_exact(2)
                .map(|pair| Section::new([pair[0], pair[1]]))
                .collect(),
        }
    }

    fn double<S: Sample>(&self, past: &mut Past, sound: &mut [S]) {
        let samples = sound.len() / 2;
        let mut pairs = [[0.0; 2]; LONGEST];
        for start in (0..samples).step_by(LONGEST) {
            let pairs = &mut pairs[..LONGEST.min(samples - start)];
            for (pair, sample) in pairs.iter_mut().zip(&sound[samples + start..]) {
                *pair = [(*sample).into(); 2];
            }
            self.run(past, pairs);
            // This never overwrites a sample that is still to be read.
            for (raised, pair) in sound[2 * start..].chunks_exact_mut(2).zip(pairs) {
                raised[0] = S::from_f64(pair[0]);
                raised[1] = S::from_f64(pair[1]);
            }
        }
    }

    fn halve<S: Sample>(&self, past: &mut Past, sound: &mut [S]) {
        let samples = sound.len() / 2;
        let mut pairs = [[0.0; 2]; LONGEST];
        for start in (0..samples).step_by(LONGEST) {
            let pairs = &mut pairs[..LONGEST.min(samples - start)];
            for (pair, raised) in pairs.iter_mut().zip(sound[2 * start..].chunks_exact(2)) {
                // The later sample goes through the chain that is not late.
                *pair = [raised[1].into(), raised[0].into()];
            }
            self.run(past, pairs);
            for (lowered, pair) in sound[start..].iter_mut().zip(pairs) {
                // Their sum may be too large for the type.
                *lowered = S::from_f64(0.5 * pair[0] + 0.5 * pair[1]);
            }
        }
    }

    /// Replaces the inputs of both chains by their outputs.
    fn run(&self, past: &mut Past, pairs: &mut [Both]) {
        match self.count {
            Sections::One => self.run_known::<1, 2>(past, pairs),
            Sections::Two => self.run_known::<2, 3>(past, pairs),
            Sections::Four => self.run_known::<4, 5>(past, pairs),
            Sections::Five => self.run_known::<5, 6>(past, pairs),
        }
    }

    /// The same for a number of sections that the compiler knows, and one more. So it can keep all
    /// that they remember in registers.
    fn run_known<const SECTIONS: usize, const PASTS: usize>(
        &self,
        past: &mut Past,
        pairs: &mut [Both],
    ) {
        let sections: [Section; SECTIONS] = std::array::from_fn(|place| self.sections[place]);
        let mut pasts: [[Both; 2]; PASTS] = std::array::from_fn(|place| past[place]);
        for pair in pairs {
            for (place, section) in sections.iter().enumerate() {
                let past = pasts[place];
                pasts[place] = [*pair, past[0]];
                *pair = section.output(*pair, past, pasts[place + 1][1]);
            }
            pasts[SECTIONS] = [*pair, pasts[SECTIONS][0]];
        }
        past.copy_from_slice(&pasts);
    }
}

impl Memory for Chains {
    fn reset(&mut self) {
        self.past.fill([[0.0; 2]; 2]);
    }

    fn end_step(&mut self) -> bool {
        settle(self.past.as_flattened_mut().as_flattened_mut(), QUIETEST)
    }
}

/// Raises the rate of any number of sounds that leave the upper half of what their rate allows as
/// good as empty, by up to four times.
///
/// So its filters need few sections, and delay all that is heard by the same time.
#[derive(Debug, Clone)]
pub(crate) struct VoiceRaiser(Vec<Filter>);

/// What a [`VoiceRaiser`] remembers of one sound: as much as its filters need, for each of them.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct VoiceRaiserPast([[[Both; 2]; 3]; 2]);

impl VoiceRaiser {
    /// For so many doublings of the rate. None if there is nothing to raise.
    ///
    /// # Panics
    ///
    /// If there are more than two.
    pub(crate) fn new(doublings: usize) -> Option<Self> {
        // They pass a quarter of the lower rate. The first one stops its mirror image at -118 dB, and
        // the second one what is left at -95 dB.
        let filters = [
            Filter::new(Sections::Two, 0.2466),
            Filter::new(Sections::One, 0.1233),
        ];
        (doublings > 0).then(|| Self(filters[..doublings].to_vec()))
    }

    /// Raises the rate of a stretch in place: the start of `sound`, shorter by the factor, is what
    /// comes in.
    pub(crate) fn process<S: Sample>(&self, past: &mut VoiceRaiserPast, sound: &mut [S]) {
        let end = sound.len();
        let mut samples = end >> self.0.len();
        sound.copy_within(..samples, end - samples);
        for (filter, past) in self.0.iter().zip(&mut past.0) {
            samples *= 2;
            let past = &mut past[..=filter.count as usize];
            filter.double(past, &mut sound[end - samples..]);
        }
    }
}

impl VoiceRaiserPast {
    /// Whether this past differs from another one by no more than this.
    pub(crate) fn is_close_to(&self, other: &Self, most: f64) -> bool {
        let [one, other] = [self, other].map(|past| past.0.as_flattened().as_flattened());
        let mut pairs = one.as_flattened().iter().zip(other.as_flattened());
        pairs.all(|(one, other)| (one - other).abs() <= most)
    }
}

impl Memory for VoiceRaiserPast {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn end_step(&mut self) -> bool {
        let values = self.0.as_flattened_mut().as_flattened_mut();
        settle(values.as_flattened_mut(), QUIETEST)
    }
}

/// The points of all sections, those of the two chains in turns.
///
/// They make an elliptic filter, the steepest that so many sections allow. There is a formula for
/// one that passes as much as it stops (R. A. Valenzuela and A. G. Constantinides, "Digital signal
/// processing schemes for efficient interpolation and decimation", 1983). The powers of what it
/// leaves of a tone and of its mirror image add up to 1. So where it stops at -100 dB, it passes
/// with an error of less than a billionth of a decibel.
fn points(count: usize, edge: f64) -> Vec<f64> {
    let square = |x: f64| x * x;
    // How steep the filter is: the ratio of both edges after the bilinear transform.
    let ratio = square(math::tan(PI * edge / 2.0));
    let root = (1.0 - square(ratio)).sqrt().sqrt();
    // The nome of the elliptic integral with this modulus.
    let part = 0.5 * (1.0 - root) / (1.0 + root);
    let fourth = square(square(part));
    let nome = part * (1.0 + fourth * (2.0 + fourth * (15.0 + fourth * 150.0)));

    // The elliptic sine is the ratio of two series. The nome is below 0.1, so what comes after these
    // terms is too small for the type.
    let term = |term: usize, exponent: usize| {
        let sign = if term % 2 == 0 { 1.0 } else { -1.0 };
        sign * math::powf(nome, number(exponent))
    };
    (1..=count)
        .map(|place| {
            let angle = PI * number(place) / number(2 * count + 1);
            let above: f64 = (0..5)
                .map(|n| term(n, n * (n + 1)) * math::sin(number(2 * n + 1) * angle))
                .sum();
            let below: f64 = (1..5)
                .map(|n| term(n, n * n) * math::cos(number(2 * n) * angle))
                .sum();
            let sine = square(above / (0.5 + below)) * nome.sqrt();
            let root = ((1.0 - sine * ratio) * (1.0 - sine / ratio)).sqrt() / (1.0 + sine);
            (1.0 - root) / (1.0 + root)
        })
        .collect()
}

//! The hiss over all notes.

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Line, Sample, SampleRate};

use crate::common::{Following, share_of_step, toward_hertz};
use crate::tools::{Band, Filter, FilterKind, Memory, MovingBand, level_in, white};

/// How narrow the cut is.
const FLAT: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// White noise behind a high cut, on two sides that have as much in common as the notes.
#[derive(Debug)]
pub(super) struct Hiss {
    step: ControlStep,
    following: Following,
    /// The gain that lets white noise be as strong in each hertz at every sample rate.
    even: f64,
    /// Where the cut is at the end of the control step, in hertz.
    hertz: f64,
    share_of_step: f64,
    cut: MovingBand,
    filter: Filter,
    /// At both ends of the control step: the level, and how much of its own noise each side has and of that
    /// of the other one.
    levels: [f64; 2],
    shares: [[f64; 2]; 2],
}

impl Hiss {
    pub(super) fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            step,
            following: Following::new(rate, step),
            even: (f64::from(rate.hz()) / 48_000.0).sqrt(),
            hertz: 0.0,
            share_of_step: share_of_step(rate, step),
            cut: MovingBand::new(cut(1_000.0), rate, step),
            filter: Filter::new(2),
            levels: [0.0; 2],
            shares: [[1.0, 0.0]; 2],
        }
    }

    /// Whether nothing of it is heard in this control step.
    pub(super) fn is_silent(&self) -> bool {
        self.levels.iter().all(|level| *level == 0.0)
    }

    /// Begins a control step at the end of which it has this mean level, on the way to these shares and to a cut
    /// at this frequency.
    pub(super) fn begin(&mut self, level: f64, shares: [f64; 2], hertz: f64) {
        self.levels = [self.levels[1], level];
        if self.is_silent() {
            return;
        }
        if self.levels[0] == 0.0 {
            // What came before a silence has no part in what follows.
            self.filter.reset();
            (self.hertz, self.shares[1]) = (hertz, shares);
        }
        let last = self.shares[1];
        let next = |side: usize| self.following.go(last[side], shares[side], false);
        self.shares = [last, std::array::from_fn(next)];
        let before = self.hertz;
        self.hertz = toward_hertz(before, hertz, FLAT, self.share_of_step);
        if level > 0.0 {
            // The cut may still be on its way, and lets as much through as fits where it is.
            self.levels[1] = self.even * level_in([0.0, self.hertz], level);
        }
        self.cut.begin(cut(before), cut(self.hertz));
    }

    /// Adds the next samples, the first of which has this number, and is this one of the control step.
    pub(super) fn add_to<S: Sample>(
        &mut self,
        chance: Chance,
        sample: u64,
        first: usize,
        sides: [&mut [S]; 2],
    ) {
        const AT_ONCE: usize = 32;

        if self.is_silent() {
            return;
        }
        let [left, right] = sides;
        let pieces = left.chunks_mut(AT_ONCE).zip(right.chunks_mut(AT_ONCE));
        for ((left, right), start) in pieces.zip((0..).step_by(AT_ONCE)) {
            let samples = left.len();
            let mut noises = [[S::ZERO; AT_ONCE]; 2];
            let [one, other] = noises.each_mut().map(|noise| &mut noise[..samples]);
            for ((one, other), number) in
                one.iter_mut().zip(&mut *other).zip(sample + start as u64..)
            {
                [*one, *other] = white(chance.of(number)).map(S::from_f64);
            }
            self.filter
                .process(self.cut.line(), first + start, [&mut *one, &mut *other]);

            let gains = |share: usize| {
                let ends =
                    [0, 1].map(|end| S::from_f64(self.levels[end] * self.shares[end][share]));
                let mut gains = [S::ZERO; AT_ONCE];
                Line::new(ends[0], ends[1], self.step).write(first + start, &mut gains[..samples]);
                gains
            };
            let (near, far) = (gains(0), gains(1));
            for place in 0..samples {
                let [near, far] = [near[place], far[place]];
                left[place] += near * one[place] + far * other[place];
                right[place] += near * other[place] + far * one[place];
            }
        }
    }
}

fn cut(hertz: f64) -> Band {
    Band::cut(FilterKind::HighCut, hertz)
}

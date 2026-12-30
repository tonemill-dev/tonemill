//! Sines that carry something slow: noise, another sine close by, or a level that moves.

use std::f64::consts::{PI, TAU};

use tonemill_core::{Sample, SampleRate, math};

use super::number;
use super::point::Point;

/// Samples that are computed from one state, at most.
pub(crate) const BLOCK: usize = 32;

/// For each sine, its levels on the left, a quarter of a cycle ahead there, and the same on the right.
///
/// Both parts together are a level with a phase. So something that moves both slowly, such as noise or a
/// second sine less than some hundred hertz away, costs nothing more than a level that moves.
pub(crate) type Gains<const LANES: usize> = [[f64; LANES]; 4];

/// The left and the right of a block.
pub(crate) type Block<S> = [[S; BLOCK]; 2];

/// Blocks that are computed one after the other and heard in stretches of any length.
#[derive(Debug)]
pub(crate) struct Blocks<S> {
    block: Block<S>,
    /// Samples in a block, and how many of them have been heard.
    samples: usize,
    heard: usize,
}

impl<S: Sample> Blocks<S> {
    pub(crate) const fn new(samples: usize) -> Self {
        Self {
            block: [[S::ZERO; BLOCK]; 2],
            samples,
            heard: samples,
        }
    }

    /// Leaves out so many samples, by computing them and not hearing them.
    pub(crate) fn skip(&mut self, samples: usize, mut next: impl FnMut(&mut Block<S>)) {
        for _ in 0..=samples / self.samples {
            next(&mut self.block);
        }
        self.heard = samples % self.samples;
    }

    /// Adds the next samples, each with a level.
    pub(crate) fn add_to(
        &mut self,
        [left, right]: [&mut [S]; 2],
        levels: &[S],
        mut next: impl FnMut(&mut Block<S>),
    ) {
        let mut done = 0;
        while done < levels.len() {
            if self.heard == self.samples {
                next(&mut self.block);
                self.heard = 0;
            }
            let samples = (self.samples - self.heard).min(levels.len() - done);
            let (places, heard) = (done..done + samples, self.heard..self.heard + samples);
            let levels = &levels[places.clone()];
            for (sum, block) in [&mut *left, &mut *right].into_iter().zip(&self.block) {
                let sounds = sum[places.clone()].iter_mut().zip(&block[heard.clone()]);
                for ((sum, sample), level) in sounds.zip(levels) {
                    *sum += *sample * *level;
                }
            }
            done += samples;
            self.heard += samples;
        }
    }
}

/// Sines side by side, whose pitches and [`Gains`] move in lines.
///
/// They run on by themselves, at the pitches they have. Nothing folds back, but a sine above half the
/// sample rate is not left out.
#[derive(Debug, Clone)]
pub(crate) struct Carriers<S, const LANES: usize> {
    /// The angle of one hertz in a sample.
    angle: f64,
    /// Samples in a block. It is never longer than a control step.
    block: usize,
    hertz: [f64; LANES],
    /// Where each sine is at the start of the block, and how it turns with a sample.
    points: [Point; LANES],
    turns: [Point; LANES],
    /// How the turns turn with each sample, for as many samples as are left of the way.
    changes: [Point; LANES],
    left: usize,
    /// Whether what follows is computed for the turns as they are.
    is_known: bool,
    /// The turns from the start of the block to each of its samples, and to the end.
    across: [[S; BLOCK]; LANES],
    up: [[S; BLOCK]; LANES],
    /// The number of each sample.
    since: [S; BLOCK],
    whole: [Point; LANES],
}

impl<S: Sample, const LANES: usize> Carriers<S, LANES> {
    /// Sines that stand still, computed in blocks that `most` samples can be divided into.
    pub(crate) fn new(rate: SampleRate, most: usize) -> Self {
        Self {
            angle: TAU / f64::from(rate.hz()),
            block: most.min(BLOCK),
            hertz: [0.0; LANES],
            points: [Point::ONE; LANES],
            turns: [Point::ONE; LANES],
            changes: [Point::ONE; LANES],
            left: 0,
            is_known: false,
            across: [[S::ZERO; BLOCK]; LANES],
            up: [[S::ZERO; BLOCK]; LANES],
            since: std::array::from_fn(|place| S::from_f64(number(place))),
            whole: [Point::ONE; LANES],
        }
    }

    /// Samples in a block.
    pub(crate) const fn block(&self) -> usize {
        self.block
    }

    /// The pitches in hertz, or those that it goes to.
    pub(crate) const fn hertz(&self) -> &[f64; LANES] {
        &self.hertz
    }

    /// Begins at these pitches in hertz and at these places in the cycles, from 0 to 1.
    pub(crate) fn start(&mut self, hertz: [f64; LANES], phases: [f64; LANES]) {
        self.hertz = hertz;
        self.points = phases.map(|phase| Point::at(1.0, TAU * phase));
        self.arrive();
    }

    /// Goes to other pitches in so many samples, which are whole blocks, once it has arrived at those
    /// before.
    pub(crate) fn go_to(&mut self, hertz: [f64; LANES], samples: usize) {
        let bits = |hertz: [f64; LANES]| hertz.map(f64::to_bits);
        if bits(hertz) == bits(self.hertz) {
            return;
        }
        let step = self.angle / number(samples);
        self.changes =
            std::array::from_fn(|lane| Point::at(1.0, step * (hertz[lane] - self.hertz[lane])));
        self.hertz = hertz;
        self.left = samples;
        self.is_known = false;
    }

    /// Is at other pitches at once, as nobody hears it.
    pub(crate) fn leap_to(&mut self, hertz: [f64; LANES]) {
        if self.left > 0 || hertz.map(f64::to_bits) != self.hertz.map(f64::to_bits) {
            self.hertz = hertz;
            self.arrive();
        }
    }

    /// Where they were so many blocks ago, if their pitches have not moved since.
    pub(crate) fn points(&self, blocks: usize) -> [Point; LANES] {
        let mut points = self.points;
        for _ in 0..blocks {
            for (point, whole) in points.iter_mut().zip(&self.whole) {
                *point = point.by(whole.mirrored());
            }
        }
        points
    }

    /// Goes on from these points.
    pub(crate) fn go_on_from(&mut self, points: [Point; LANES]) {
        self.points = points;
    }

    fn arrive(&mut self) {
        // Half a cycle in a sample is as fast as a sine can turn.
        let angle = |hertz: f64| math::clamp(hertz * self.angle, 0.0, PI);
        self.turns = self.hertz.map(|hertz| Point::at(1.0, angle(hertz)));
        self.left = 0;
        self.is_known = false;
    }

    /// Computes the turns of a block.
    fn prepare(&mut self) {
        let is_moving = self.left > 0;
        let mut across = [[0.0; BLOCK]; LANES];
        let mut up = [[0.0; BLOCK]; LANES];
        let mut wholes = [Point::ONE; LANES];
        for place in 0..self.block {
            for lane in 0..LANES {
                let (turn, whole) = (self.turns[lane], wholes[lane]);
                (across[lane][place], up[lane][place]) = (whole.across, whole.up);
                wholes[lane] = whole.by(turn);
                if is_moving {
                    self.turns[lane] = turn.by(self.changes[lane]);
                }
            }
        }
        self.whole = wholes;
        self.across = across.map(|lane| lane.map(S::from_f64));
        self.up = up.map(|lane| lane.map(S::from_f64));
        self.is_known = !is_moving;
    }

    /// Adds them to the next block. The gains go from one of these to the other in `samples` samples, of
    /// which `passed` have been heard.
    pub(crate) fn add_block(
        &mut self,
        [from, to]: [&Gains<LANES>; 2],
        passed: usize,
        samples: usize,
        block: &mut Block<S>,
    ) {
        if !self.is_known {
            self.prepare();
        }
        let part = 1.0 / number(samples);
        let ups = self.points.map(|point| point.up);
        let acrosses = self.points.map(|point| point.across);
        // The point is part of the gains, so that only the turns are left for each sample.
        let seen = |level: &[f64; LANES], ahead: &[f64; LANES]| -> [[S; LANES]; 2] {
            let mut one = [0.0; LANES];
            let mut other = [0.0; LANES];
            for lane in 0..LANES {
                one[lane] = level[lane] * ups[lane] + ahead[lane] * acrosses[lane];
                other[lane] = level[lane] * acrosses[lane] - ahead[lane] * ups[lane];
            }
            [one.map(S::from_f64), other.map(S::from_f64)]
        };
        let mut gains = [[0.0; LANES]; 4];
        let mut slopes = [[0.0; LANES]; 4];
        let passed = number(passed);
        for row in 0..4 {
            for lane in 0..LANES {
                let slope = (to[row][lane] - from[row][lane]) * part;
                slopes[row][lane] = slope;
                gains[row][lane] = from[row][lane] + slope * passed;
            }
        }
        // What the sines begin with on the left and on the right, and how both change with each sample.
        let shares = [
            seen(&gains[0], &gains[1]),
            seen(&gains[2], &gains[3]),
            seen(&slopes[0], &slopes[1]),
            seen(&slopes[2], &slopes[3]),
        ];
        let samples = self.block;
        let since = &self.since[..samples];
        let [left, right] = block.each_mut().map(|side| &mut side[..samples]);
        // One sine after the other, so that the compiler computes its samples side by side.
        for lane in 0..LANES {
            let shares = shares.map(|[one, other]| [one[lane], other[lane]]);
            let turns = self.across[lane][..samples]
                .iter()
                .zip(&self.up[lane][..samples]);
            let sides = left.iter_mut().zip(right.iter_mut());
            for (((left, right), (across, up)), since) in sides.zip(turns).zip(since) {
                let turned = |[one, other]: [S; 2]| *across * one + *up * other;
                *left += turned(shares[0]) + turned(shares[2]) * *since;
                *right += turned(shares[1]) + turned(shares[3]) * *since;
            }
        }
        for (point, whole) in self.points.iter_mut().zip(&self.whole) {
            *point = point.by(*whole);
        }
        if self.left > 0 {
            self.left -= self.block;
            if self.left == 0 {
                self.arrive();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u32 = 48_000;

    fn carriers() -> Carriers<f64, 2> {
        let rate = SampleRate::new(HZ).expect("a valid rate");
        let mut carriers = Carriers::new(rate, 32);
        carriers.start([440.0, 1_000.0], [0.0, 0.25]);
        carriers
    }

    /// So many blocks of the left side, with steady gains.
    fn left(carriers: &mut Carriers<f64, 2>, gains: &Gains<2>, blocks: usize) -> Vec<f64> {
        let sound = (0..blocks).flat_map(|_| {
            let mut block = [[0.0; BLOCK]; 2];
            carriers.add_block([gains, gains], 0, BLOCK, &mut block);
            block[0]
        });
        sound.collect()
    }

    #[test]
    fn steady_gains_make_sines_with_a_level_and_a_phase() {
        let gains = [[0.5, 0.0], [0.0, 0.25], [0.0; 2], [0.0; 2]];
        let sound = left(&mut carriers(), &gains, 3_000);
        for (place, heard) in sound.iter().enumerate() {
            let angle = |hertz: f64| TAU * hertz * number(place) / f64::from(HZ);
            // The second one begins a quarter of a cycle later, and is heard another quarter ahead.
            let wanted = 0.5 * math::sin(angle(440.0)) - 0.25 * math::sin(angle(1_000.0));
            assert!((heard - wanted).abs() < 1e-9, "{place}: {heard}, {wanted}");
        }
    }

    /// The angle goes on where it was, and arrives at the pitch that was asked for.
    #[test]
    fn a_pitch_moves_without_a_leap() {
        let mut carriers = carriers();
        let gains = [[1.0, 0.0], [0.0; 2], [0.0; 2], [0.0; 2]];
        let mut sound = left(&mut carriers, &gains, 2);
        carriers.go_to([880.0, 1_000.0], 4 * BLOCK);
        sound.extend(left(&mut carriers, &gains, 100));
        let step = TAU * 880.0 / f64::from(HZ);
        let steepest = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        assert!(steepest.fold(0.0, math::max) <= step * 1.000_001);
        // Of a sine, the neighbours of each sample add up to so much of it.
        for three in sound[6 * BLOCK..].windows(3) {
            let turn = 2.0 * math::cos(step) * three[1];
            assert!((three[0] + three[2] - turn).abs() < 1e-9);
        }
    }

    #[test]
    fn gains_move_in_lines() {
        let mut carriers = carriers();
        carriers.start([0.0, 0.0], [0.25, 0.0]);
        let from = [[0.5, 0.0], [0.0; 2], [0.0; 2], [0.0; 2]];
        let to = [[1.5, 0.0], [0.0; 2], [-2.0, 0.0], [0.0; 2]];
        let mut block = [[0.0; BLOCK]; 2];
        carriers.add_block([&from, &to], BLOCK, 4 * BLOCK, &mut block);
        for place in 0..BLOCK {
            let way = number(BLOCK + place) / number(4 * BLOCK);
            let wanted = [0.5 + way, -2.0 * way];
            let heard = [block[0][place], block[1][place]];
            assert!((heard[0] - wanted[0]).abs() < 1e-12 && (heard[1] - wanted[1]).abs() < 1e-12);
        }
    }
}

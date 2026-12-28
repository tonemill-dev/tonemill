//! The soundboard, through which every note is heard, and the strings that ring along.

use std::f64::consts::{PI, TAU};
use std::ops::Add;

use tonemill_core::chance::Chance;
use tonemill_core::{Sample, SampleRate, math};

use super::four::{Four, Points};
use super::grand;
use super::point::Point;
use crate::tools::number;

/// Tones that are computed side by side, in fours. With fewer the processor waits for the last sample of
/// each.
const LANES: usize = 4 * FOURS;
const FOURS: usize = 4;
/// Samples that they compute at a time.
const BLOCK: usize = 32;
/// The square of the level at which nobody hears tones any more: -120 dB.
const OVER: f64 = 1e-12;

/// Many tones that sounds set in motion, and that fade by themselves.
///
/// They are heard in the middle and at the sides. If there is a second sound, it moves them apart from
/// the first one, and what it gives in the middle is heard at the sides.
#[derive(Debug, Clone)]
pub(super) struct Bank<S, const INPUTS: usize> {
    groups: Box<[Group<S, INPUTS>]>,
    /// What is left of all tones with each sample beside their own loss.
    kept: S,
    is_silent: bool,
}

#[derive(Debug, Clone, Copy)]
struct Group<S, const INPUTS: usize> {
    /// Where each one is on its circle, for each sound, and how it turns with each sample.
    places: [[Points<S>; FOURS]; INPUTS],
    turns: [Points<S>; FOURS],
    /// How it is heard in the middle and at the sides.
    gains: [[Four<S>; FOURS]; 2],
    /// The square of the highest of these gains.
    loudest: f64,
}

/// One tone of a [`Bank`].
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Tone {
    /// Its turn with each sample.
    pub(super) turn: Point,
    /// How it is heard in the middle and at the sides.
    pub(super) gains: [f64; 2],
}

/// How something turns with each sample that has a pitch in hertz and a loss.
pub(super) fn turn(hertz: f64, loss: f64, rate: SampleRate) -> Point {
    let rate = f64::from(rate.hz());
    Point::at(math::exp(-loss / rate), hertz / rate)
}

impl<S: Sample, const INPUTS: usize> Bank<S, INPUTS> {
    pub(super) fn new(tones: &[Tone]) -> Self {
        let empty = Group {
            places: [[Points::ZERO; FOURS]; INPUTS],
            turns: [Points::ZERO; FOURS],
            gains: [[Four::ZERO; FOURS]; 2],
            loudest: 0.0,
        };
        let mut bank = Self {
            groups: vec![empty; tones.len().div_ceil(LANES)].into(),
            kept: S::ONE,
            is_silent: true,
        };
        for (group, tones) in bank.groups.iter_mut().zip(tones.chunks(LANES)) {
            for (lane, tone) in tones.iter().enumerate() {
                for (gains, gain) in group.gains.iter_mut().zip(tone.gains) {
                    gains[lane / 4].0[lane % 4] = S::from_f64(gain);
                    group.loudest = math::max(group.loudest, gain * gain);
                }
            }
        }
        bank.turn_by(tones.iter().map(|tone| tone.turn));
        bank
    }

    /// Gives the tones other turns, in their order.
    pub(super) fn turn_by(&mut self, turns: impl IntoIterator<Item = Point>) {
        let mut turns = turns.into_iter();
        for group in &mut self.groups {
            for (lane, turn) in (0..LANES).zip(turns.by_ref()) {
                group.turns[lane / 4].set(lane % 4, turn);
            }
        }
    }

    /// Adds something to the loss of all of them from now on.
    pub(super) fn damp(&mut self, loss: f64, rate: SampleRate) {
        self.kept = S::from_f64(math::exp(-loss / f64::from(rate.hz())));
    }

    /// Lets sounds move the tones, and adds what they give to the middle and to the sides.
    pub(super) fn add(&mut self, inputs: [&[S]; INPUTS], mut output: [&mut [S]; 2]) {
        let mut samples = inputs.iter().copied().flatten();
        if self.is_silent && samples.all(|sample| *sample == S::ZERO) {
            return;
        }
        self.is_silent = false;
        let frames = output[0].len();
        for from in (0..frames).step_by(BLOCK) {
            let inputs = inputs.map(|input| &input[from..frames.min(from + BLOCK)]);
            let mut sums = [[Four::ZERO; BLOCK]; 2];
            for group in &mut self.groups {
                group.add(inputs, self.kept, &mut sums);
            }
            for (output, sums) in output.iter_mut().zip(&sums) {
                for (sample, sum) in output[from..].iter_mut().zip(sums) {
                    *sample += sum.sum();
                }
            }
        }
    }

    /// Ends a control step, and tells whether all tones are over.
    pub(super) fn end_step(&mut self) -> bool {
        if !self.is_silent {
            let is_over = |group: &Group<S, INPUTS>| {
                let powers = group.places.iter().flatten().map(|place| place.power());
                let power: f64 = powers.fold(Four::ZERO, Four::add).sum().into();
                group.loudest * power < OVER
            };
            self.is_silent = self.groups.iter().all(is_over);
            if self.is_silent {
                for group in &mut self.groups {
                    group.places = [[Points::ZERO; FOURS]; INPUTS];
                }
            }
        }
        self.is_silent
    }
}

impl<S: Sample, const INPUTS: usize> Group<S, INPUTS> {
    #[inline]
    fn add(&mut self, inputs: [&[S]; INPUTS], kept: S, sums: &mut [[Four<S>; BLOCK]; 2]) {
        let kept = Four::all(kept);
        let turns = self.turns.map(|turn| Points {
            across: turn.across * kept,
            up: turn.up * kept,
        });
        let [middle_gains, side_gains] = &self.gains;
        let [middle, side] = sums;
        for (which, (input, places)) in inputs.into_iter().zip(&mut self.places).enumerate() {
            let mut now = *places;
            for ((input, middle), side) in input.iter().zip(&mut *middle).zip(&mut *side) {
                let input = Four::all(*input);
                for four in 0..FOURS {
                    now[four] = now[four].by(turns[four]);
                    now[four].across += input;
                    let up = now[four].up;
                    if which == 0 {
                        *middle += up * middle_gains[four];
                        *side += up * side_gains[four];
                    } else {
                        *side += up * middle_gains[four];
                    }
                }
            }
            *places = now;
        }
    }
}

/// The way of the waves across the soundboard. High ones run faster than low ones, so a note builds up
/// within some thousandths of a second and nothing cracks. Steady tones pass as they are.
#[derive(Debug)]
pub(super) struct Crossing<S> {
    /// How far each part of the way holds back, once and twice.
    holds: [S; 2],
    parts: [Part<S>; CROSSINGS],
}

/// The parts of the way that waves take across the soundboard. Each one turns a sound twice.
const CROSSINGS: usize = 6;

/// What went into a part of the way and came out of it last and before, in the middle and at the sides.
#[derive(Debug, Clone, Copy)]
struct Part<S> {
    came: [[S; 2]; 2],
    went: [[S; 2]; 2],
}

impl<S: Sample> Part<S> {
    const SILENT: Self = Self {
        came: [[S::ZERO; 2]; 2],
        went: [[S::ZERO; 2]; 2],
    };
}

impl<S: Sample> Crossing<S> {
    pub(super) fn new(rate: SampleRate) -> Self {
        let slope = math::tan(PI * grand::CROSSES / f64::from(rate.hz()));
        let holds = (slope - 1.0) / (slope + 1.0);
        Self {
            holds: [2.0 * holds, holds * holds].map(S::from_f64),
            parts: [Part::SILENT; CROSSINGS],
        }
    }

    pub(super) fn process(&mut self, [middle, side]: [&mut [S]; 2]) {
        let [once, twice] = self.holds;
        // Part by part, as the processor would wait for each of them with every sample otherwise.
        for part in &mut self.parts {
            let Part {
                came: [mut came, mut came_before],
                went: [mut went, mut went_before],
            } = *part;
            for (middle, side) in middle.iter_mut().zip(&mut *side) {
                let comes = [*middle, *side];
                let goes = [0, 1].map(|of| {
                    let moved = twice * comes[of] + once * came[of] + came_before[of];
                    (moved - twice * went_before[of]) - once * went[of]
                });
                (came, came_before) = (comes, came);
                (went, went_before) = (goes, went);
                [*middle, *side] = goes;
            }
            *part = Part {
                came: [came, came_before],
                went: [went, went_before],
            };
        }
    }

    /// Forgets what is left.
    pub(super) fn rest(&mut self) {
        self.parts = [Part::SILENT; CROSSINGS];
    }
}

/// The tones of the soundboard.
///
/// There are so many that they overlap, more so towards the top. This one curve decides how loud a
/// partial is, how fast it fades, by how much it is out of tune and where it is heard, and it gives the
/// knock its body.
#[derive(Debug)]
pub(super) struct Board {
    rate: SampleRate,
    tones: Box<[BoardTone]>,
}

#[derive(Debug, Clone, Copy)]
struct BoardTone {
    hertz: f64,
    loss: f64,
    /// How easily the bridge moves it, against the others.
    strength: f64,
    turn: Point,
    /// What is heard of it in the middle and at the sides.
    gains: [f64; 2],
}

/// Something of this piano that is by chance, but always the same, as from 0 to 1.
///
/// It follows from no seed of the session: one gets to know a piano, and it does not change with the
/// piece.
pub(super) fn share(of: u64, what: u64) -> f64 {
    Chance::new(grand::SEED).of(of).of(what).share()
}

impl Board {
    pub(super) fn new(rate: SampleRate) -> Self {
        /// Above this in hertz partials and knock have nothing to give.
        const HIGHEST: f64 = 9_500.0;
        let highest = math::min(HIGHEST, 0.45 * f64::from(rate.hz()));
        let mut tones = Vec::new();
        let mut place = grand::LOWEST;
        for index in 0_u32.. {
            let apart = math::max(grand::SPACING, grand::CLOSEST * place);
            if place > highest {
                break;
            }
            let of = |what| share(u64::from(index), what);
            let hertz = place + grand::SCATTER * apart * (of(0) - 0.5);
            let loss = grand::BOARD_LOSS + grand::BOARD_LOSS_RISES * hertz;
            // So that all pitches are as loud on the average. All swing the same way at first, as at the
            // bridge of a real board. If some went the other way, there would be pitches at which they
            // cancel, and a note there would fade and come back before it rings steadily.
            let level = (0.6 + 0.8 * of(1)) * (loss * apart).sqrt();
            // By turns on one side and on the other, so that no region leans.
            let side = if index % 2 == 0 { -1.0 } else { 1.0 };
            tones.push(BoardTone {
                hertz,
                loss,
                strength: 0.3 + 1.4 * of(2),
                turn: turn(hertz, loss, rate),
                gains: [level, level * side * (0.5 + of(3)) * 2.0 * grand::SPREAD],
            });
            place += apart;
        }
        let mut board = Self {
            rate,
            tones: tones.into(),
        };
        // As loud as what moves it, in the middle of its range.
        let probes = 64;
        let power: f64 = (0..probes)
            .map(|probe| {
                let hertz = 200.0 * math::exp2(3.0 * number(probe) / number(probes));
                let [middle, _] = board.gives(hertz);
                middle.level() * middle.level()
            })
            .sum();
        let usual = (power / number(probes)).sqrt();
        for tone in &mut board.tones {
            tone.gains = tone.gains.map(|gain| gain / usual);
        }
        board
    }

    /// What it gives in the middle and at the sides for a tone at a pitch in hertz.
    pub(super) fn gives(&self, hertz: f64) -> [Point; 2] {
        let back = Point::at(1.0, -hertz / f64::from(self.rate.hz()));
        let mut sum = [Point::default(); 2];
        for tone in &self.tones {
            // A tone that turns either way, as the part that is up is heard.
            let one = Point::ONE.over(Point::ONE.minus(tone.turn.by(back)));
            let other = Point::ONE.over(Point::ONE.minus(tone.turn.mirrored().by(back)));
            let gives = one.minus(other).by(Point {
                across: 0.0,
                up: -0.5,
            });
            for (sum, gain) in sum.iter_mut().zip(tone.gains) {
                *sum = sum.plus(gives.times(gain));
            }
        }
        sum
    }

    /// How easily the bridge moves at a pitch in hertz, against its average, and how far that is behind.
    /// The one lets strings fade, and the other puts them out of tune.
    pub(super) fn yields(&self, hertz: f64) -> Point {
        let mut sum = Point::default();
        for (index, tone) in self.tones.iter().enumerate() {
            let wide = tone.loss / TAU;
            let next = self.tones.get(index + 1).unwrap_or(tone).hertz;
            let last = self.tones[index.saturating_sub(1)].hertz;
            let apart = (next - last) / 2.0;
            let away = Point {
                across: 1.0,
                up: (hertz - tone.hertz) / wide,
            };
            sum = sum.plus(
                Point::ONE
                    .over(away)
                    .times(tone.strength * apart / (PI * wide)),
            );
        }
        sum
    }

    /// It as a bank for what is heard around the middle, and for what lies to the side as a whole.
    pub(super) fn bank<S: Sample>(&self) -> Bank<S, 2> {
        let tones = self.tones.iter().map(|tone| Tone {
            turn: tone.turn,
            gains: tone.gains,
        });
        Bank::new(&tones.collect::<Vec<_>>())
    }
}

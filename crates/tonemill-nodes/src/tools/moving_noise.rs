//! Noise that lasts, and whose colour can move.

use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2, TAU};

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use super::noise::white;
use super::number;

/// The parts of a [`MovingNoise`] that each have a colour, from the lowest to the highest.
pub(crate) const PARTS: usize = 8;
/// Where they begin, in hertz, and how many octaves each one has. The last one goes beyond what is
/// heard.
const LOWEST: f64 = 12.0;
const OCTAVES: f64 = 1.5;
/// Below which part of the sample rate one has to begin. Closer to the middle of it, a filter would
/// not follow the slope any more.
const HIGHEST: f64 = 0.45;

/// The lowest of the octaves in which the loudness is estimated, in hertz.
const LOWEST_HEARD: f64 = 31.25;
/// By how many decibels each of them is louder to the ear than its power says, against 1 kHz. This is
/// the weighting of ITU-R BS.1770, up to where the ear hears.
const HEARD: [f64; 10] = [-8.6, -3.4, -1.4, -0.9, -0.7, 0.0, 2.4, 3.3, 3.3, 3.4];

/// How [`MovingNoise`] sounds at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tint {
    /// How far each part falls with an octave: from 0 for not at all, as white noise does, to 1 for
    /// 6 dB, as brown noise does.
    pub(crate) falls: [f64; PARTS],
    /// The frequencies in hertz of a low and of a high cut, by 6 dB with each octave.
    pub(crate) cuts: [f64; 2],
    /// How much left and right differ, from 0 to 1.
    pub(crate) width: f64,
}

/// Noise for left and right, whose colour moves from control step to control step, each part of it on
/// its own. Its loudness stays the same meanwhile.
///
/// As in [`Noise`](super::Noise), bends down and back up again are computed as a sum, side by side. Each
/// part has one of both, and the whiter it is, the sooner it bends back up. The bends down stay where
/// they are, so only shares of a sum move, and nothing can leap or ring.
#[derive(Debug, Clone)]
pub(crate) struct MovingNoise<S> {
    bends: Bends,
    step: ControlStep,
    /// None while it is silent.
    tint: Option<Tint>,
    cuts: Cuts<S>,
    /// What is heard at both ends of the control step.
    ends: [Shares<S>; 2],
    /// The gains of both sides there, behind the cuts.
    gains: [[S; 2]; 2],
    falls: [S; PARTS],
    /// How far what both sides have in common follows with a sample.
    follows: S,
    /// What the bends hold, for the noise that both sides share, and for the one that sets them apart.
    states: [[S; PARTS]; 2],
    /// The lows of both.
    lows: [S; 2],
    /// What the high cut and the low cut of each side hold.
    held: [[S; 2]; 2],
    /// Memory for how far each sample is on the way through the control step.
    places: Box<[S]>,
}

/// The level of each bend, and beside them that of white noise.
type Levels = ([f64; PARTS], f64);

/// How much of everything is heard at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shares<S> {
    bends: [S; PARTS],
    white: S,
    /// The highs that both sides share, and those that set them apart.
    highs: [S; 2],
}

impl<S: Sample> Shares<S> {
    const NONE: Self = Self {
        bends: [S::ZERO; PARTS],
        white: S::ZERO,
        highs: [S::ZERO; 2],
    };

    fn new((bends, white): Levels, width: f64) -> Self {
        let turn = 0.25 * PI * width;
        Self {
            bends: bends.map(S::from_f64),
            white: S::from_f64(white),
            highs: [math::cos(turn), math::sin(turn)].map(S::from_f64),
        }
    }

    /// What has to be added on the whole way to another moment.
    fn way_to(&self, to: &Self) -> Self {
        Self {
            bends: std::array::from_fn(|bend| to.bends[bend] - self.bends[bend]),
            white: to.white - self.white,
            highs: std::array::from_fn(|part| to.highs[part] - self.highs[part]),
        }
    }
}

impl<S: Sample> MovingNoise<S> {
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        /// Below this frequency, in hertz, left and right have more and more in common.
        const COMMON: f64 = 200.0;

        let bends = Bends::new(rate);
        Self {
            falls: bends.falls.map(S::from_f64),
            follows: S::from_f64(follows(COMMON, rate)),
            bends,
            step,
            tint: None,
            cuts: Cuts::default(),
            ends: [Shares::NONE; 2],
            gains: [[S::ZERO; 2]; 2],
            states: [[S::ZERO; PARTS]; 2],
            lows: [S::ZERO; 2],
            held: [[S::ZERO; 2]; 2],
            places: vec![S::ZERO; step.samples()].into(),
        }
    }

    /// Begins a control step that leads to this tint and from one gain of each side to another. At a gain
    /// of 1 the noise is as loud as a sine of 1 kHz at full scale.
    pub(crate) fn begin(&mut self, tint: &Tint, gains: [[f64; 2]; 2]) {
        let was_silent = self.is_silent();
        self.gains = gains.map(|sides| sides.map(S::from_f64));
        let known = self.tint.replace(*tint);
        let [_, last] = self.ends;
        if known.map(|known| known.cuts) != Some(tint.cuts) {
            self.cuts = Cuts::new(tint.cuts, self.bends.rate);
        }
        if known != Some(*tint) {
            self.ends[1] = Shares::new(self.bends.levels(tint), tint.width);
        }
        // Nobody has heard where it was while it was silent.
        self.ends[0] = if was_silent { self.ends[1] } else { last };
    }

    /// Is silent for a control step, and forgets what was heard.
    pub(crate) fn rest(&mut self) {
        self.gains = [[S::ZERO; 2]; 2];
        self.tint = None;
        self.states = [[S::ZERO; PARTS]; 2];
        self.lows = [S::ZERO; 2];
        self.held = [[S::ZERO; 2]; 2];
    }

    /// Whether nothing is heard in this control step.
    pub(crate) fn is_silent(&self) -> bool {
        self.gains == [[S::ZERO; 2]; 2]
    }

    /// Writes a stretch that begins at sample `first` of the control step. The noise follows from the
    /// chance and from `sample`, which is the number of the first one from the start.
    pub(crate) fn process(
        &mut self,
        chance: Chance,
        sample: u64,
        first: usize,
        [left, right]: [&mut [S]; 2],
    ) {
        let [from, to] = &self.ends;
        let way = from.way_to(to);
        let [before, now] = self.gains;
        let places = &mut self.places[..left.len()];
        Line::new(S::ZERO, S::ONE, self.step).write(first, places);
        let sounds = left.iter_mut().zip(&mut *right).zip(&*places).zip(sample..);
        for (((left, right), place), sample) in sounds {
            let place = *place;
            let whites = white(chance.of(sample)).map(S::from_f64);
            let mut noises = whites.map(|white| white * (from.white + way.white * place));
            for ((noise, white), states) in noises.iter_mut().zip(whites).zip(&mut self.states) {
                let levels: [S; PARTS] =
                    std::array::from_fn(|bend| from.bends[bend] + way.bends[bend] * place);
                let heard: [S; PARTS] = std::array::from_fn(|bend| levels[bend] * states[bend]);
                *states = std::array::from_fn(|bend| {
                    states[bend] + (white - self.falls[bend] * states[bend])
                });
                let pairs: [S; PARTS / 2] =
                    std::array::from_fn(|bend| heard[bend] + heard[bend + PARTS / 2]);
                *noise += (pairs[0] + pairs[1]) + (pairs[2] + pairs[3]);
            }
            // What the lows lose on the way apart, they gain in common, so the power is the same at any
            // width.
            let mut highs = [S::ZERO; 2];
            for part in 0..2 {
                let low = &mut self.lows[part];
                *low += (noises[part] - *low) * self.follows;
                highs[part] = (noises[part] - *low) * (from.highs[part] + way.highs[part] * place);
            }
            let common = self.lows[0] + highs[0];
            *left = self.cuts.next(&mut self.held[0], common + highs[1]);
            *right = self.cuts.next(&mut self.held[1], common - highs[1]);
        }
        // Apart from the filters, so that several samples are computed at once.
        for (side, sound) in [left, right].into_iter().enumerate() {
            let (before, rise) = (before[side], now[side] - before[side]);
            for (sample, place) in sound.iter_mut().zip(&*places) {
                *sample *= before + rise * *place;
            }
        }
    }
}

/// How far a simple low-pass at a frequency in hertz moves towards its input with a sample.
fn follows(hertz: f64, rate: SampleRate) -> f64 {
    1.0 - math::exp(-TAU * hertz / f64::from(rate.hz()))
}

/// The bends at a sample rate.
///
/// Both kinds are given by the tangent of half the angle that a sample takes at their frequency, in which
/// a digital filter has exactly the slope of an analog one.
#[derive(Debug, Clone)]
struct Bends {
    rate: SampleRate,
    downs: [f64; PARTS],
    /// How far each bend down moves towards zero with a sample.
    falls: [f64; PARTS],
    /// What the share of each has to be divided by, as a factor.
    weights: [f64; PARTS],
    /// How many of them there are. A low rate has no room for all.
    count: usize,
    /// The octaves in which the loudness is estimated.
    heard: [Heard; HEARD.len()],
}

/// An octave in which the loudness is estimated.
#[derive(Debug, Default, Clone, Copy)]
struct Heard {
    /// The square of the frequency in its middle, in hertz.
    hertz_squared: f64,
    /// The square of its tangent.
    tangent_squared: f64,
    /// Its loudness with the bends down alone.
    weight: f64,
}

fn fall(tangent: f64) -> f64 {
    2.0 * tangent / (1.0 + tangent)
}

impl Bends {
    fn new(rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        let tangent = |hertz: f64| math::tan(PI * hertz / hz);
        let hertz: [f64; PARTS] =
            std::array::from_fn(|part| LOWEST * math::exp2(OCTAVES * number(part)));
        let count = hertz
            .iter()
            .take_while(|hertz| **hertz < HIGHEST * hz)
            .count();
        // The others are there without a share, at a place where they hold nothing for long.
        let downs = std::array::from_fn(|part| {
            if part < count {
                tangent(hertz[part])
            } else {
                1.0
            }
        });
        let heard = std::array::from_fn(|octave| {
            let middle = LOWEST_HEARD * math::exp2(number(octave));
            // Half the sample rate can lie within it, and then only what is below counts.
            let [low, high] = [middle * FRAC_1_SQRT_2, math::min(middle * SQRT_2, 0.5 * hz)];
            if low >= high {
                return Heard::default();
            }
            let hertz = (low * high).sqrt();
            let square = tangent(hertz) * tangent(hertz);
            // White noise that is even from -1 to 1 has a power of a third up to half the rate. A sine has
            // one of a half.
            let part = hertz * math::ln(high / low) / hz;
            let power = 4.0 / 3.0 * part * math::db_to_gain(2.0 * HEARD[octave]);
            let weight = downs[..count].iter().fold(power, |weight, down| {
                weight * (1.0 + down) * (1.0 + down) / (square + down * down)
            });
            Heard {
                hertz_squared: hertz * hertz,
                tangent_squared: square,
                weight,
            }
        });
        let falls = downs.map(fall);
        let weights = std::array::from_fn(|this| {
            if this >= count {
                return 0.0;
            }
            let others = (0..count).filter(|other| *other != this);
            others.fold(1.0, |weight, other| weight / (falls[other] - falls[this]))
        });
        Self {
            rate,
            downs,
            falls,
            weights,
            count,
            heard,
        }
    }

    /// The levels at which noise of this tint is as loud as a sine of 1 kHz at full scale.
    fn levels(&self, tint: &Tint) -> Levels {
        let mut ups = self.downs;
        for (up, fall) in ups[..self.count].iter_mut().zip(&tint.falls) {
            *up *= math::exp2(OCTAVES * fall);
        }
        let squares = ups.map(|up| up * up);
        let whole = ups[..self.count]
            .iter()
            .fold(1.0, |whole, up| whole / (1.0 + up));
        let [low, high] = tint.cuts.map(|hertz| hertz * hertz);
        let powers = self.heard.iter().map(|heard| {
            let hertz = heard.hertz_squared;
            let cut = hertz / (hertz + low) * high / (hertz + high);
            let squares = squares[..self.count].iter();
            squares.fold(heard.weight * cut, |power, up| {
                power * (heard.tangent_squared + up)
            })
        });
        let power: f64 = powers.sum();
        // At a few hertz there is no room for anything that is heard.
        let level = if power > 0.0 {
            1.0 / (whole * power.sqrt())
        } else {
            0.0
        };
        // The sum of bends down that is their product with the bends back up: partial fractions.
        let mut shares = self.weights.map(|weight| level * weight);
        for up in ups.map(fall).into_iter().take(self.count) {
            for (share, fall) in shares.iter_mut().zip(self.falls) {
                *share *= up - fall;
            }
        }
        (shares, level)
    }
}

/// A low and a high cut by 6 dB with each octave, whose curves are those of analog ones.
#[derive(Debug, Default, Clone, Copy)]
struct Cuts<S> {
    /// How much of a sample passes the high cut at once and with the next one, and how much of what comes
    /// out does so again.
    high: [S; 3],
    /// How much of the change passes the low cut, and how far what it takes away follows.
    low: [S; 2],
}

impl<S: Sample> Cuts<S> {
    fn new([low, high]: [f64; 2], rate: SampleRate) -> Self {
        // A steep tangent stands for a cut that lies above half the sample rate.
        let angle = math::min(PI * low / f64::from(rate.hz()), 0.49 * PI);
        let (low, share) = (fall(math::tan(angle)), follows(high, rate));
        // Alone, this would leave more at half the sample rate than the analog one does. An echo in the next
        // sample makes up for that.
        let above = 0.5 * f64::from(rate.hz()) / high;
        let wanted = 1.0 / (1.0 + above * above).sqrt();
        let left = wanted * (2.0 - share) / share;
        let echo = (1.0 - left) / (1.0 + left);
        let once = share / (1.0 + echo);
        Self {
            high: [once, echo * once, 1.0 - share].map(S::from_f64),
            low: [1.0 - 0.5 * low, low].map(S::from_f64),
        }
    }

    #[inline]
    fn next(&self, [dark, rumble]: &mut [S; 2], sample: S) -> S {
        let passed = sample * self.high[0] + *dark;
        *dark = sample * self.high[1] + passed * self.high[2];
        let change = passed - *rumble;
        *rumble += change * self.low[1];
        change * self.low[0]
    }
}

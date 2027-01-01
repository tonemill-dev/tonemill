//! Where the microphones are, and what follows from it for each key and for each tone of the soundboard.
//!
//! Places are in meters: to the treble, along the strings away from the hammers, and up from the soundboard on the
//! side of the strings. Zero is the left end of the soundboard at the hammers. In an upright the strings hang down, so
//! *along* is downwards there, and *up* is towards the player.
//!
//! How much of a tone each place has for itself, and from which pitch on, [`OWN_FROM`] and [`OWN_MOST`], was found by
//! measuring how the levels of partials differ between the microphones of "The bitKlavier Grand" (Princeton University, 2021,
//! <https://doi.org/10.34770/r75s-9j74>), a Steinway D, under CC BY 4.0
//! (<https://creativecommons.org/licenses/by/4.0/>). Nothing of the recordings is copied here.

use std::array::from_fn;
use std::f64::consts::{SQRT_2, TAU};
use std::sync::Arc;

use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::even::Evens;
use super::{Microphone, numbers};
use crate::common::is;
use crate::tools::{Point, number};

type Position = [f64; 3];

/// How far sound comes in a second, in the air and in the wood, in meters.
const AIR: f64 = 343.0;
const WOOD: f64 = 700.0;

/// The most seconds that one microphone of a pair hears a key later than the other, and a pair later than the other
/// one.
const APART: f64 = 0.005;
const LATEST: f64 = 0.06;

/// The seconds in which what a microphone hears gets louder or softer when it is moved.
const FOLLOWS: f64 = 0.2;
/// By how much a delay may bend the pitch meanwhile, as a part of it: 1.5 cents, and twice as much where that of a key
/// and that of a pair move at once. Nobody hears that.
const BENDS: f64 = 8.7e-4;
/// The seconds in which it begins to bend.
const BENDS_WITHIN: f64 = 0.05;

/// What is known of where things are in a kind of piano.
#[derive(Debug)]
pub(super) struct Case {
    /// Where the strings of some keys, counted from the lowest one, pull at the bridge. Those between lie on lines.
    bridge: &'static [(f64, [f64; 2])],
    /// The middle of the soundboard.
    middle: [f64; 2],
    /// The line along which hammers strike: from, to, how far along the strings and how high.
    hammers: [f64; 4],
    stand: fn(Microphone) -> Stand,
}

/// Where a pair is as a rule: what it looks at, from where, and the way from its middle to the right one.
#[derive(Debug)]
struct Stand {
    aim: Position,
    from: Position,
    apart: Position,
}

/// A Steinway D, with its bridges as Boutillon, Ege and Paulello draw them in "Comparison of the Vibroacoustical
/// Characteristics of Different Pianos" (2012).
pub(super) static GRAND: Case = Case {
    bridge: &[
        (0.0, [0.395, 1.664]),
        (12.0, [0.534, 1.405]),
        (19.0, [0.593, 1.103]),
        (20.0, [0.187, 1.460]),
        (27.0, [0.378, 0.993]),
        (39.0, [0.651, 0.458]),
        (51.0, [0.837, 0.177]),
        (63.0, [1.016, 0.035]),
        (75.0, [1.188, -0.044]),
        (87.0, [1.360, -0.092]),
    ],
    middle: [0.65, 0.75],
    hammers: [0.17, 1.38, -0.1, 0.07],
    stand: |microphone| {
        let [aim, from, apart] = match microphone {
            Microphone::Hammers => [[0.77, 0.1, 0.05], [0.0, 0.0, 0.25], [0.3, 0.0, 0.0]],
            Microphone::Strings => [[0.68, 0.55, 0.05], [0.0, 0.0, 0.45], [0.35, 0.0, 0.0]],
            Microphone::Player => [[0.72, -0.1, 0.05], [0.0, -0.7, 0.5], [0.1, 0.0, 0.0]],
            Microphone::Crook => [[0.8, 0.6, 0.05], [0.85, 0.1, 1.1], [0.0, 0.3, 0.0]],
            Microphone::Behind => [[0.7, 1.4, 0.05], [0.4, 1.8, 0.8], [-0.15, 0.0, 0.0]],
            Microphone::Front => [[0.8, 0.6, 0.05], [3.4, 0.3, 1.8], [0.0, 0.35, 0.0]],
        };
        Stand { aim, from, apart }
    },
};

/// An upright of middle size with an open top. The strings are those of the one that Fletcher measured in "Normal
/// Vibration Frequencies of a Stiff Piano String" (1964), on the bridges that fit them best. So these points are right
/// within some centimeters.
pub(super) static UPRIGHT: Case = Case {
    bridge: &[
        (0.0, [0.685, 0.78]),
        (12.0, [0.789, 0.723]),
        (29.0, [0.944, 0.654]),
        (30.0, [0.377, 0.684]),
        (36.0, [0.536, 0.563]),
        (48.0, [0.823, 0.335]),
        (60.0, [1.048, 0.165]),
        (72.0, [1.190, 0.077]),
        (87.0, [1.338, 0.044]),
    ],
    middle: [0.72, 0.45],
    hammers: [0.1, 1.31, 0.0, 0.07],
    stand: |microphone| {
        let [aim, from, apart] = match microphone {
            // Over the open top.
            Microphone::Hammers => [[0.72, 0.0, 0.07], [0.0, -0.4, 0.05], [0.3, 0.0, 0.0]],
            // With the panel under the keys off.
            Microphone::Strings => [[0.68, 0.45, 0.05], [0.0, 0.0, 0.3], [0.4, 0.0, 0.0]],
            Microphone::Player => [[0.72, 0.0, 0.05], [0.0, -0.15, 0.7], [0.1, 0.0, 0.0]],
            // Over the right shoulder of the player.
            Microphone::Crook => [[0.9, 0.2, 0.05], [0.6, -0.5, 1.1], [0.22, 0.19, 0.0]],
            // The soundboard itself, as uprights are open there.
            Microphone::Behind => [[0.68, 0.45, 0.0], [0.0, 0.0, -0.3], [0.5, 0.0, 0.0]],
            Microphone::Front => [[0.72, 0.4, 0.05], [0.9, -1.0, 2.9], [0.35, 0.0, 0.0]],
        };
        Stand { aim, from, apart }
    },
};

/// How a pair is placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Placed {
    pub(super) at: Microphone,
    /// How many meters it is moved to the treble and along the strings.
    pub(super) moved: [f64; 2],
    /// How many times as far away as usual, and as far apart as a pair that stands apart is there.
    pub(super) distance: f64,
    pub(super) spread: f64,
    /// How much each microphone hears by the direction from which sound comes, from 0, which is an omni, to 1, which is a
    /// figure of eight.
    pub(super) pattern: f64,
    /// How many degrees apart they face.
    pub(super) angle: f64,
}

impl Placed {
    /// As it is usual for a pair there: two cardioids in one point that face away from each other.
    pub(super) const fn at(at: Microphone) -> Self {
        Self {
            at,
            moved: [0.0; 2],
            distance: 1.0,
            spread: 0.0,
            pattern: CARDIOID,
            angle: CROSSED,
        }
    }

    /// How far each of them faces away from straight ahead, in radians.
    fn half_angle(&self) -> f64 {
        self.angle * (TAU / 360.0) / 2.0
    }
}

/// The pattern of a cardioid, and by how many degrees two of them that are crossed face away from each other.
pub(super) const CARDIOID: f64 = 0.5;
pub(super) const CROSSED: f64 = 110.0;

/// A level that goes to another one so softly that no step of it cracks.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Level {
    between: f64,
    pub(super) now: f64,
}

impl Level {
    pub(super) const fn at(level: f64) -> Self {
        Self {
            between: level,
            now: level,
        }
    }

    pub(super) fn go(&mut self, to: f64, share: f64) {
        self.between += share * (to - self.between);
        self.now += share * (self.between - self.now);
        // The lowest tones of the soundboard are so quiet that they hear small steps of their level.
        let near = 1e-4 * to.abs() + 1e-9;
        if (to - self.between).abs() + (to - self.now).abs() < near {
            *self = Self::at(to);
        }
    }
}

/// A delay in samples that goes to another one so slowly that nobody hears how it bends the pitch.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Delay {
    pub(super) now: f64,
    /// By how much it grows in a control step.
    speed: f64,
}

impl Delay {
    pub(super) const fn at(delay: f64) -> Self {
        Self {
            now: delay,
            speed: 0.0,
        }
    }

    pub(super) fn go(&mut self, to: f64, pace: &Pace) {
        let left = to - self.now;
        if left.abs() < pace.faster && self.speed.abs() < 2.0 * pace.faster {
            *self = Self::at(to);
            return;
        }
        // No faster than it can still stop.
        let speed = math::min(pace.fastest, (pace.faster * left.abs()).sqrt());
        let change = speed.copysign(left) - self.speed;
        self.speed += math::clamp(change, -pace.faster, pace.faster);
        self.now = math::max(self.now + self.speed, 0.0);
    }

    /// Whether it is where it was a control step before, at a whole sample. Where it turns back, it can stand
    /// still between two.
    pub(super) fn is_steady(&self, before: f64) -> bool {
        is(before, self.now) && is(self.now, self.now.floor())
    }
}

/// How fast microphones get from one place to another, for each control step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pace {
    /// The share of the way that levels go.
    pub(super) share: f64,
    /// How fast delays may grow, and how much faster each step may be than the last one.
    fastest: f64,
    faster: f64,
}

impl Pace {
    pub(super) fn new(rate: SampleRate, step: ControlStep) -> Self {
        let step = number(step.samples());
        let seconds = step / f64::from(rate.hz());
        let fastest = BENDS * step;
        Self {
            share: 1.0 - math::exp(-seconds / FOLLOWS),
            fastest,
            faster: fastest * math::min(seconds / BENDS_WITHIN, 1.0),
        }
    }
}

/// The last samples of a sound, for those who hear it later. A [`DelayLine`](crate::tools::DelayLine) reads
/// between samples only from some of them back, and here a delay begins at none.
#[derive(Debug)]
pub(super) struct Past<S> {
    samples: Box<[S]>,
    /// Where the next one goes.
    place: usize,
}

impl<S: Sample> Past<S> {
    /// For what one microphone of a pair hears later than the other.
    pub(super) fn of_pair(rate: SampleRate, step: ControlStep) -> Self {
        Self::new(APART, rate, step)
    }

    /// For what one pair hears later than the other.
    pub(super) fn of_pairs(rate: SampleRate, step: ControlStep) -> Self {
        Self::new(LATEST, rate, step)
    }

    fn new(seconds: f64, rate: SampleRate, step: ControlStep) -> Self {
        // Two more, as a sample between two others needs one behind them.
        let count = whole_of(seconds * f64::from(rate.hz())) + step.samples() + 3;
        Self {
            samples: vec![S::ZERO; count.next_power_of_two()].into(),
            place: 0,
        }
    }

    /// The samples that it holds.
    pub(super) fn count(&self) -> usize {
        self.samples.len()
    }

    pub(super) fn clear(&mut self) {
        self.samples.fill(S::ZERO);
    }

    /// Takes the next samples.
    pub(super) fn take(&mut self, sound: &[S]) {
        let all = self.samples.len();
        let (first, rest) = sound.split_at((all - self.place).min(sound.len()));
        self.samples[self.place..][..first.len()].copy_from_slice(first);
        self.samples[..rest.len()].copy_from_slice(rest);
        self.place = (self.place + sound.len()) & (all - 1);
    }

    /// So many samples that were taken last, all of them as much later, in two parts.
    pub(super) fn later(&self, count: usize, delay: f64) -> [&[S]; 2] {
        let all = self.samples.len();
        let begin = (self.place + 2 * all - count - whole_of(delay)) & (all - 1);
        let first = (all - begin).min(count);
        [
            &self.samples[begin..begin + first],
            &self.samples[..count - first],
        ]
    }

    /// The one of so many samples that were taken last which has this number, a delay later that need not be whole.
    pub(super) fn between(&self, [sample, count]: [usize; 2], delay: f64) -> S {
        let all = self.samples.len();
        let whole = whole_of(delay);
        let share = S::from_f64(delay - number(whole));
        let here = self.place + 2 * all - count + sample - whole;
        let at = |back: usize| self.samples[(here - back) & (all - 1)];
        let (one, other, after) = (at(0), at(1), at(2));
        // The one that comes next may not be there yet for who hears it at once.
        let before = if whole == 0 {
            one + one - other
        } else {
            self.samples[(here + 1) & (all - 1)]
        };
        let half = S::from_f64(0.5);
        let slope = (other - before) * half;
        let bend = before - one * S::from_f64(2.5) + other * S::from_f64(2.0) - after * half;
        let turn = (after - before) * half + (one - other) * S::from_f64(1.5);
        ((turn * share + bend) * share + slope) * share + one
    }
}

/// The whole samples in a delay.
fn whole_of(delay: f64) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a delay is small and not below 0"
    )]
    let whole = delay as usize;
    whole
}

/// So many neighbors among the tones of the soundboard are as loud together in each place.
pub(super) const TOGETHER: usize = 4;

/// How a tone of the soundboard swings in the air.
///
/// Each one has a pattern of its own, so what one microphone hears of it differs from what another one does, the
/// more so the further they are apart and the higher it is.
#[derive(Debug, Clone, Copy)]
struct Pattern {
    /// Where its waves go, and how many there are in a meter.
    way: Position,
    waves: f64,
    begin: f64,
    /// What is heard everywhere, and what comes and goes with the place.
    level: f64,
    own: f64,
}

impl Pattern {
    /// The patterns of all tones, from their pitches in hertz and their levels.
    ///
    /// Four neighbors have one way through the air, each a quarter of a wave behind the last one. So together they are as
    /// loud in each place, and no region of pitches leans to one side.
    ///
    /// The ways of neighboring fours are spread evenly over all directions. With ways by chance there would be regions
    /// that swing against each other at both microphones, and are gone in mono.
    fn all(tones: &[[f64; 2]]) -> Box<[Self]> {
        /// Steps that never come back to the same place, in one, two and three dimensions at once.
        const STEPS: [f64; 3] = [0.819_172_513_4, 0.671_043_606_7, 0.549_700_477_9];
        /// Where they begin. With some other numbers, soft notes fade and come back at the usual place.
        const BEGIN: f64 = 0.93;
        let fours = tones
            .chunks(TOGETHER)
            .enumerate()
            .flat_map(|(place, tones)| {
                let [up, turn, begin] = STEPS.map(|step| {
                    let along = BEGIN + step * number(place + 1);
                    along - along.floor()
                });
                let up = 2.0 * up - 1.0;
                let flat = (1.0 - up * up).sqrt();
                let turn = TAU * (turn - 0.5);
                let way = [flat * math::cos(turn), flat * math::sin(turn), up];
                let waves =
                    tones.iter().map(|[hertz, _]| hertz).sum::<f64>() / number(tones.len()) / AIR;
                tones.iter().enumerate().map(move |(behind, tone)| {
                    let begin = begin + number(behind) / number(TOGETHER);
                    Self::new(*tone, (way, waves), begin)
                })
            });
        fours.collect()
    }

    fn new([hertz, level]: [f64; 2], (way, waves): (Position, f64), begin: f64) -> Self {
        let of = hertz / OWN_FROM;
        let own = OF_PLACE * math::min(if of < 1.0 { of * of } else { of }, OWN_MOST);
        let level = level * LOUD / (1.0 + own).sqrt();
        Self {
            way,
            waves,
            begin,
            level,
            own: level * own.sqrt() * SQRT_2,
        }
    }

    /// What a place has of it for itself.
    fn own(&self, position: Position) -> f64 {
        let waves = self.waves * dot(self.way, position) + self.begin;
        self.own * wave(waves - waves.round())
    }
}

/// The cosine of so many turns, from -0.5 to 0.5, to about a thousandth.
fn wave(turns: f64) -> f64 {
    let up = 0.25 - turns.abs();
    let square = up * up;
    up * (6.281_3 - square * (41.09 - square * 74.0))
}

/// So that the piano is as loud as if its keys were spread out in one place.
pub(super) const LOUD: f64 = 1.25;
/// From here on in hertz, half of what a microphone at a piano hears of a tone is its own.
const OWN_FROM: f64 = 500.0;
/// And no more than this many times as much is its own as is common.
const OWN_MOST: f64 = 2.5;
/// How much of this two places have here. As much as on a real piano leaves keys too uneven on each side.
const OF_PLACE: f64 = 0.3;
/// How many times as much two directions have as two places.
const OF_DIRECTION: f64 = 1.8;
/// How much more or less of a tone one microphone can hear than both together, as a part of it. With the whole of it, high
/// keys, which have one partial or two, could be gone at one of them, or in mono.
const MOST_APART: f64 = 0.8;

/// Below this pitch in hertz, less and less is heard beside the soundboard, where sound from one side of it meets that
/// from the other.
pub(super) const LOWS_TO: f64 = 150.0;

/// Which part of the way from the bridge to the middle of the soundboard highs come from.
const INWARD: f64 = 0.35;
/// How far a microphone has to be from there before their level falls with the distance.
const SPREADS_OUT: f64 = 0.35;
/// The part of this by which a key leans to the microphone that is closer, as a power. The whole of it sounds as if each key
/// came from a point.
const LEANS: f64 = 0.5;

/// From here on in hertz, highs come from the place of a key.
pub(super) const HIGHS_FROM: f64 = 1_500.0;

/// So far from its soundboard an upright has its panels, in meters: a little of them counts from the first number on, and
/// all from the second one on.
const PANELS_AT: [f64; 2] = [0.1, 0.3];

/// How fast a filter with one pole follows, with each sample.
pub(super) fn follows(hertz: f64, rate: SampleRate) -> f64 {
    1.0 - math::exp(-TAU * hertz / f64::from(rate.hz()))
}

/// What such a filter lets through of a tone that turns back by so much with each sample.
pub(super) fn lows(hertz: f64, back: Point, rate: SampleRate) -> Point {
    let follows = follows(hertz, rate);
    (Point::ONE * follows).over(Point::ONE - back * (1.0 - follows))
}

/// What a pair of microphones hears.
#[derive(Debug)]
pub(super) struct Microphones {
    case: &'static Case,
    /// How many times as loud highs are in front of the piano as with its panels on.
    open: f64,
    rate: f64,
    pub(super) pace: Pace,
    placed: Placed,
    patterns: Box<[Pattern]>,
    /// How loud each tone of the soundboard is to become at both of them, and is.
    to: Box<[[f64; 2]]>,
    pub(super) tones: Box<[[Level; 2]]>,
    /// By how many samples later each key is to be heard at one of them than at the other.
    pub(super) delays: Box<[[f64; 2]]>,
    /// How much more there is to become of the highs of each key, and is, where 0 is as much as of the rest.
    highs_to: Box<[[f64; 2]]>,
    pub(super) highs: Box<[[Level; 2]]>,
    /// How much each of them is to face each key and to be closer to it than the other one, and does.
    faces_to: Box<[[f64; 2]]>,
    faces: Box<[[Level; 2]]>,
    evens: Arc<Evens>,
    /// How much is heard of strings and hammers themselves.
    close_to: [f64; 2],
    pub(super) close: [Level; 2],
    /// How much of the lows is lost, from 0 to 1.
    lost_to: [f64; 2],
    pub(super) lost: [Level; 2],
    /// How far what they hear is apart, from 0 to 1, which it is with half a meter between them.
    apart_to: f64,
    pub(super) apart: Level,
    /// How many samples it takes until the key that is heard soonest is there.
    pub(super) first: f64,
    is_moving: bool,
    /// Whether the last control step has changed anything.
    pub(super) has_moved: bool,
}

impl Microphones {
    /// `open` is how many times as loud highs are in front of the piano as with its panels on. `tones` are those of the
    /// soundboard, each with its pitch in hertz and its level.
    pub(super) fn new(
        (case, open): (&'static Case, f64),
        rate: SampleRate,
        step: ControlStep,
        tones: &[[f64; 2]],
        placed: Placed,
        evens: Arc<Evens>,
    ) -> Self {
        let mut all = Self {
            case,
            open,
            rate: f64::from(rate.hz()),
            pace: Pace::new(rate, step),
            placed,
            patterns: Pattern::all(tones),
            to: vec![[0.0; 2]; tones.len()].into(),
            tones: vec![[Level::default(); 2]; tones.len()].into(),
            delays: vec![[0.0; 2]; KEYS].into(),
            highs_to: vec![[0.0; 2]; KEYS].into(),
            highs: vec![[Level::default(); 2]; KEYS].into(),
            faces_to: vec![[1.0; 2]; KEYS].into(),
            faces: vec![[Level::default(); 2]; KEYS].into(),
            evens,
            close_to: [0.0; 2],
            close: Default::default(),
            lost_to: [0.0; 2],
            lost: Default::default(),
            apart_to: 0.0,
            apart: Level::default(),
            first: 0.0,
            is_moving: false,
            has_moved: false,
        };
        all.look();
        all.arrive();
        all
    }

    /// Goes on towards a place, or is there at once. Tells whether anything has changed.
    pub(super) fn go(&mut self, placed: Placed, at_once: bool) -> bool {
        if placed != self.placed {
            self.placed = placed;
            self.look();
            self.is_moving = true;
        }
        self.has_moved = self.is_moving;
        if !self.is_moving {
            return false;
        }
        if at_once {
            self.arrive();
            return true;
        }
        let share = self.pace.share;
        let mut is_moving = false;
        let mut go = |level: &mut Level, to: f64| {
            level.go(to, share);
            is_moving |= *level != Level::at(to);
        };
        let keys = self.highs.iter_mut().zip(&self.highs_to);
        let keys = keys.chain(self.faces.iter_mut().zip(&self.faces_to));
        for (levels, to) in self.tones.iter_mut().zip(&self.to).chain(keys) {
            for (level, to) in levels.iter_mut().zip(to) {
                go(level, *to);
            }
        }
        for (close, to) in self.close.iter_mut().zip(self.close_to) {
            go(close, to);
        }
        for (lost, to) in self.lost.iter_mut().zip(self.lost_to) {
            go(lost, to);
        }
        go(&mut self.apart, self.apart_to);
        self.is_moving = is_moving;
        true
    }

    /// How they hear a tone of a key at a pitch in hertz: what comes to them through the soundboard, against what that
    /// gives, and the strings themselves beside it.
    pub(super) fn hear(&self, key: usize, hertz: f64, rate: SampleRate) -> [[Point; 2]; 2] {
        let back = Point::at(1.0, -TAU * hertz / f64::from(rate.hz()));
        let highs = |from: f64| Point::ONE - lows(from, back, rate);
        [0, 1].map(|side| {
            let whole = Point::ONE + highs(HIGHS_FROM) * self.highs_to[key][side];
            let close = math::db_to_gain(numbers::CLOSE) * self.close[side].now;
            let left = Point::ONE - lows(LOWS_TO, back, rate) * self.lost[side].now;
            [
                whole.by(left),
                whole.by(highs(numbers::CLOSE_FROM)).by(left) * close,
            ]
        })
    }

    /// The gains that make a key as [even](Evens) at each of them now as in the usual place, for a stroke that is so soft,
    /// from 0 to 1. It leans from there to the one that is closer or faces it.
    pub(super) fn even(&self, key: usize, soft: f64) -> [f64; 2] {
        let even = self.evens.gains(key, soft, self);
        from_fn(|side| even[side] * self.faces[key][side].now)
    }

    /// How loud each tone is in any place, without what comes and goes with it.
    pub(super) fn common(&self) -> impl Iterator<Item = f64> {
        self.patterns.iter().map(|pattern| pattern.level)
    }

    fn arrive(&mut self) {
        let keys = self.highs.iter_mut().zip(&self.highs_to);
        let keys = keys.chain(self.faces.iter_mut().zip(&self.faces_to));
        for (levels, to) in self.tones.iter_mut().zip(&self.to).chain(keys) {
            *levels = to.map(Level::at);
        }
        self.close = self.close_to.map(Level::at);
        self.lost = self.lost_to.map(Level::at);
        self.apart = Level::at(self.apart_to);
        self.is_moving = false;
    }

    /// Where each of them faces: both to what the pair looks at, and by half the angle away from each other.
    fn axes(&self) -> (Position, [Position; 2]) {
        let Stand { from, apart, .. } = (self.case.stand)(self.placed.at);
        let ahead = unit(from.map(|from| -from));
        let across = dot(apart, ahead);
        let right = unit(from_fn(|axis| apart[axis] - across * ahead[axis]));
        let half = self.placed.half_angle();
        let (along, aside) = (math::cos(half), math::sin(half));
        let axes =
            [-aside, aside].map(|aside| from_fn(|axis| along * ahead[axis] + aside * right[axis]));
        (ahead, axes)
    }

    fn positions(&self) -> [Position; 2] {
        let Placed {
            moved: [across, along],
            distance,
            spread,
            ..
        } = self.placed;
        let stand = (self.case.stand)(self.placed.at);
        let moved = [across, along, 0.0];
        [-1.0, 1.0].map(|side| {
            let mut position: Position = from_fn(|axis| {
                stand.aim[axis]
                    + stand.from[axis] * distance
                    + moved[axis]
                    + side * spread * stand.apart[axis]
            });
            // Neither into the strings nor through the soundboard.
            position[2] = if stand.from[2] < 0.0 {
                math::min(position[2], -0.1)
            } else {
                math::max(position[2], 0.1)
            };
            position
        })
    }

    /// Works out what is heard where the microphones are to be.
    fn look(&mut self) {
        let positions = self.positions();
        let (ahead, axes) = self.axes();
        let pattern = self.placed.pattern;
        let [middle_across, middle_along] = self.case.middle;
        let mut first = f64::MAX;
        let mut loud = 0.0;
        let keys = self.delays.iter_mut().zip(&mut self.highs_to);
        for (key, ((delays, highs_to), faces)) in keys.zip(&mut self.faces_to).enumerate() {
            let bridge = self.case.bridge(key);
            let from = [
                bridge[0] + INWARD * (middle_across - bridge[0]),
                bridge[1] + INWARD * (middle_along - bridge[1]),
            ];
            let seconds = positions.map(|position| seconds(bridge, position));
            let sooner = math::min(seconds[0], seconds[1]);
            first = math::min(first, sooner);
            // A key leans by where its hammer is. The bridge of the lowest ones is elsewhere, so they would jump.
            let [low, high, ..] = self.case.hammers;
            let hammer = low + number(key) / number(KEYS - 1) * (high - low);
            let leans = hammer + INWARD * (middle_across - hammer);
            for side in [0, 1] {
                let [x, y, z] = positions[side];
                let near = |way: Position| 1.0 / (dot(way, way) + SPREADS_OUT * SPREADS_OUT).sqrt();
                let highs = near([from[0] - x, from[1] - y, -z]);
                loud += highs;
                // Whole samples, as others would cost highs.
                delays[side] = (math::min(seconds[side] - sooner, APART) * self.rate).round();
                highs_to[side] = highs;
                // A key comes from a region and not from a point. Close to it, or where the pair faces past it, some of it is
                // beside the direction that a figure of eight does not hear. So no key ever falls silent.
                let way = [leans - x, middle_along - y, -z];
                let near = near(way);
                let faced = 1.0 - pattern + pattern * dot(unit(way), axes[side]);
                let beside = pattern * SPREADS_OUT * near;
                faces[side] = (faced * faced + beside * beside).sqrt() * math::powf(near, LEANS);
            }
            // It leans, and as a whole stays as loud.
            let [left, right] = *faces;
            let both = f64::midpoint(left * left, right * right).sqrt();
            *faces = [left / both, right / both];
        }
        self.first = math::min(first, LATEST) * self.rate;
        // Highs are as loud on the average wherever the microphones are.
        let usual = loud / number(2 * KEYS);
        // What panels hold back is heard in front of them, and not behind the soundboard or over the open top.
        let front = positions.map(|[_, _, z]| {
            let [from, to] = PANELS_AT;
            1.0 + (self.open - 1.0) * math::clamp((z - from) / (to - from), 0.0, 1.0)
        });
        for (highs, front) in
            (self.highs_to.iter_mut()).flat_map(|sides| sides.iter_mut().zip(front))
        {
            *highs = *highs / usual * front - 1.0;
        }

        let mut power = 0.0;
        for (to, tone) in self.to.iter_mut().zip(&self.patterns) {
            // All sound comes from the piano, which is ahead.
            let way = dot(tone.way, ahead).signum() * pattern;
            *to = axes.map(|axis| 1.0 - pattern - way * dot(tone.way, axis));
            power += to[0] * to[0] + to[1] * to[1];
        }
        let usual = (power / number(2 * self.patterns.len())).sqrt();
        for (to, tone) in self.to.iter_mut().zip(&self.patterns) {
            let [left, right] = to.map(|faced| faced / usual);
            let [here, there] = positions.map(|position| tone.own(position));
            let place = f64::midpoint(left, right) * (here - there);
            let direction = (left - right) * f64::midpoint(here, there);
            // What one of them hears more of a tone, the other one hears less. So nothing of it is lost in mono.
            let apart = f64::midpoint(place, OF_DIRECTION * direction);
            let most = MOST_APART * tone.level;
            let apart = apart / (1.0 + (apart / most) * (apart / most)).sqrt();
            *to = [tone.level + apart, tone.level - apart];
        }
        self.lost_to = positions.map(|[x, y, z]| {
            /// From this far away on, in meters, the soundboard is no longer all around.
            const FAR: f64 = 1.6;
            let flat = length([x - middle_across, y - middle_along, 0.0]);
            let square = flat * flat + z * z;
            // All of it from behind the tail of a grand.
            math::min(1.9 * flat * flat / (square + FAR * FAR), 1.0)
        });
        let [from, to, along, high] = self.case.hammers;
        self.close_to = from_fn(|side| {
            let [x, y, z] = positions[side];
            let near = length([x - math::clamp(x, from, to), y - along, z - high]) / 0.35;
            front[side] / (1.0 + near * near)
        });
        let [left, right] = positions;
        let apart = length(from_fn(|axis| right[axis] - left[axis]));
        // Or as much as they hear more of what comes from one side than from ahead.
        let turned = pattern * math::sin(self.placed.half_angle());
        self.apart_to = math::min(apart / 0.5 + turned, 1.0);
    }
}

impl Case {
    fn bridge(&self, key: usize) -> [f64; 2] {
        let key = number(key);
        let after = self.bridge.iter().position(|(place, _)| *place >= key);
        let after = after.unwrap_or(self.bridge.len() - 1);
        let ((from, one), (to, other)) = (self.bridge[after.saturating_sub(1)], self.bridge[after]);
        let share = if to > from {
            (key - from) / (to - from)
        } else {
            1.0
        };
        from_fn(|axis| one[axis] + share * (other[axis] - one[axis]))
    }
}

pub(super) const KEYS: usize = 88;

fn dot(one: Position, other: Position) -> f64 {
    one.iter().zip(other).map(|(one, other)| one * other).sum()
}

fn length(way: Position) -> f64 {
    dot(way, way).sqrt()
}

/// The same direction, one meter long.
fn unit(way: Position) -> Position {
    let length = length(way);
    way.map(|way| way / length)
}

/// How long the first of a note takes from the bridge to a microphone: through the air, or a part of the way through
/// the wood, which is faster.
fn seconds(bridge: [f64; 2], [x, y, z]: Position) -> f64 {
    const SLOWER: f64 = AIR / WOOD;
    let flat = length([x - bridge[0], y - bridge[1], 0.0]);
    let steep = (1.0 - SLOWER * SLOWER).sqrt();
    let up = z.abs();
    if flat * steep > up * SLOWER {
        flat / WOOD + up * steep / AIR
    } else {
        length([flat, 0.0, up]) / AIR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: [Microphone; 6] = [
        Microphone::Hammers,
        Microphone::Strings,
        Microphone::Player,
        Microphone::Crook,
        Microphone::Behind,
        Microphone::Front,
    ];

    /// The tones of a soundboard, about as far apart as they are.
    fn tones() -> Vec<[f64; 2]> {
        let tones = std::iter::successors(Some(50.0), |hertz| {
            Some(hertz + math::max(22.0, 0.027 * hertz))
        });
        tones
            .take_while(|hertz| *hertz < 9_500.0)
            .map(|hertz| [hertz, 1.0])
            .collect()
    }

    fn microphones(case: &'static Case, placed: Placed) -> Microphones {
        with_highs(1.0, case, placed)
    }

    /// With highs so many times as loud in front of the piano.
    fn with_highs(open: f64, case: &'static Case, placed: Placed) -> Microphones {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let step = ControlStep::for_rate(rate);
        Microphones::new((case, open), rate, step, &tones(), placed, Arc::default())
    }

    /// If they were, that region would be gone in mono, and a listener would not know where it is. Where one of them hears
    /// all keys later than the other, some regions swing against themselves in every key. Only a pair that stands apart can
    /// do that.
    #[test]
    fn no_region_swings_against_itself_at_both_microphones() {
        for (case, at) in [&GRAND, &UPRIGHT]
            .into_iter()
            .flat_map(|case| PLACES.map(|at| (case, at)))
        {
            let wide = Placed {
                spread: 1.0,
                pattern: 0.0,
                ..Placed::at(at)
            };
            let heard = microphones(case, wide);
            // How alike a pitch swings at both on the average over all keys.
            let turned = |hertz: f64| {
                let ways = heard.delays.iter().map(|[left, right]| left - right);
                let turned = ways.map(|way| math::cos(TAU * hertz * way / heard.rate));
                turned.sum::<f64>() / number(KEYS)
            };
            // Further down there are only a few tones in an octave.
            for band in 0_u32..12 {
                let from = 250.0 * math::exp2(f64::from(band) / 3.0);
                let [mut left, mut right, mut both, mut later] = [0.0; 4];
                for ([hertz, _], tone) in tones().iter().zip(&heard.tones) {
                    if (from..2.0 * from).contains(hertz) {
                        let [one, other] = tone.map(|level| level.now);
                        left += one * one;
                        right += other * other;
                        both += one * other;
                        later += one * other * turned(*hertz);
                    }
                }
                let alike = [both, later].map(|both| both / (left * right).sqrt());
                assert!(
                    alike.iter().all(|alike| *alike > -0.4),
                    "{at:?} from {from} Hz: {alike:?}"
                );
                let leans = 10.0 * math::log10(left / right);
                assert!(leans.abs() < 3.0, "{at:?} from {from} Hz: {leans} dB");
            }
        }
    }

    /// Wherever one puts them, each key is heard, at one of them at once and at the other one little later.
    #[test]
    fn every_place_hears_every_key() {
        for (case, at) in [&GRAND, &UPRIGHT]
            .into_iter()
            .flat_map(|case| PLACES.map(|at| (case, at)))
        {
            for (moved, distance, spread) in [
                ([0.0; 2], 1.0, 1.0),
                ([-1.5, 1.5], 0.25, 0.0),
                ([1.5, -1.5], 4.0, 2.0),
            ] {
                let placed = Placed {
                    moved,
                    distance,
                    spread,
                    pattern: 0.0,
                    ..Placed::at(at)
                };
                let heard = microphones(case, placed);
                for [left, right] in &heard.delays {
                    let first = math::min(*left, *right);
                    let last = math::max(*left, *right);
                    assert!(
                        first == 0.0 && last <= APART * 48_000.0,
                        "{at:?}: {first}, {last}"
                    );
                }
                assert!(
                    heard.highs_to.iter().flatten().all(|highs| *highs > -1.0),
                    "{at:?}"
                );
                assert!(
                    heard.first >= 0.0 && heard.first <= LATEST * 48_000.0,
                    "{at:?}"
                );
            }
        }
    }

    /// Figures of eight do not hear what is beside them. But a key is not a point, so none is gone on either side, wherever
    /// they are and face.
    #[test]
    fn no_direction_silences_a_key() {
        for (case, at) in [&GRAND, &UPRIGHT]
            .into_iter()
            .flat_map(|case| PLACES.map(|at| (case, at)))
        {
            for (distance, pattern, angle) in [0.25, 1.0, 4.0]
                .into_iter()
                .flat_map(|distance| [0.5, 1.0].map(|pattern| (distance, pattern)))
                .flat_map(|(distance, pattern)| {
                    [0.0, 90.0, 180.0].map(|angle| (distance, pattern, angle))
                })
            {
                let heard = microphones(
                    case,
                    Placed {
                        distance,
                        pattern,
                        angle,
                        ..Placed::at(at)
                    },
                );
                let least = heard.faces_to.iter().flatten().copied();
                let least = least.fold(f64::MAX, math::min);
                assert!(
                    least > 0.25,
                    "{at:?}, {distance}, {pattern}, {angle}: {least}"
                );
            }
        }
    }

    /// What is behind an upright is the other side of its soundboard, and what is over its hammers is beyond the ends of
    /// its strings.
    #[test]
    fn places_mean_something_else_on_an_upright() {
        let both =
            |at| [&GRAND, &UPRIGHT].map(|case| microphones(case, Placed::at(at)).positions());
        let [grand, upright] = both(Microphone::Behind);
        for (grand, upright) in grand.iter().zip(upright) {
            assert!(grand[2] > 0.0 && upright[2] < 0.0);
        }
        let [grand, upright] = both(Microphone::Hammers);
        for (grand, upright) in grand.iter().zip(upright) {
            assert!(grand[1] > -0.2 && upright[1] < -0.2);
        }
        // Players sit in front of the strings of an upright, and before the end of those of a grand.
        let [grand, upright] = both(Microphone::Player);
        for (grand, upright) in grand.iter().zip(upright) {
            assert!(grand[1] < upright[1] - 0.3 && grand[2] < upright[2]);
        }
    }

    /// They come from behind the panels, as the highs of the soundboard do.
    #[test]
    fn panels_hold_back_strings_and_hammers_themselves() {
        let close = |open| with_highs(open, &UPRIGHT, Placed::at(Microphone::Player)).close_to;
        assert_eq!(close(2.0), close(1.0).map(|close| 2.0 * close));
    }

    /// What gets louder or softer in a new place does so within some tenths of a second, not at once.
    #[test]
    fn levels_take_their_time() {
        let mut heard = microphones(&GRAND, Placed::at(Microphone::Strings));
        let before = heard.tones.to_vec();
        let steps = |seconds: f64| whole_of(seconds * 1_500.0);
        // How much of the way is left on the whole.
        let mut left = Vec::new();
        for _ in 0..steps(3.0) {
            heard.go(Placed::at(Microphone::Crook), false);
            let sum = |tones: &[[Level; 2]]| -> f64 {
                let pairs = tones.iter().flatten().zip(heard.to.iter().flatten());
                pairs.map(|(level, to)| (level.now - to).abs()).sum()
            };
            left.push(sum(&heard.tones) / sum(&before));
        }
        assert!(left[steps(0.02)] > 0.9, "{}", left[steps(0.02)]);
        assert!(left[steps(1.0)] < 0.1, "{}", left[steps(1.0)]);
        assert!(left.last().is_some_and(|left| *left < 1e-4));
    }

    /// It takes its time, and then it is there and not beyond.
    #[test]
    fn a_delay_never_bends_the_pitch_by_much() {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let step = ControlStep::for_rate(rate);
        let pace = Pace::new(rate, step);
        let mut delay = Delay::at(3.0);
        for to in [90.0, 0.0, 0.4] {
            let from = delay.now;
            let mut speed = 0.0;
            for _ in 0..6_000 {
                let before = delay.now;
                delay.go(to, &pace);
                let now = delay.now - before;
                let cents = 1_200.0 * math::log2(1.0 + now.abs() / number(step.samples()));
                assert!(cents < 1.6, "{cents}");
                let faster = f64::abs(now - speed);
                assert!(faster < 4.0 * pace.faster, "{faster}");
                speed = now;
                let is_between = (math::min(from, to)..=math::max(from, to)).contains(&delay.now);
                assert!(is_between, "{} on the way from {from} to {to}", delay.now);
            }
            assert_eq!(delay, Delay::at(to));
        }
    }
}

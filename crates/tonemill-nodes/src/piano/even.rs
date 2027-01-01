//! How loud each key is in each place of the microphones, against the keys beside it.
//!
//! High keys have one partial or two. In a place where the tones of the soundboard around it nearly cancel, such a
//! key is all but gone, and in another one it stands out. A recorded piano does this as well, but not by nearly
//! as much, as its notes have many ways to a microphone. So each key gets louder or softer there, until it is as
//! even as in the usual place.
//!
//! This is done at each microphone by itself. With headphones one hears each side alone, where a key that is missing on
//! one of them is uneven, however loud it is on the other.

use std::array::from_fn;
use std::f64::consts::TAU;
use std::ops::Add;

use tonemill_core::math;

use super::board::{Board, Crossing};
use super::microphones::{Microphones, TOGETHER, lows};
use super::numbers;
use super::strings::Judged;
use crate::tools::Point;

/// The strongest partials of a key, which decide how loud it is, and the tones of the soundboard around each of them.
/// Further away, what the pattern of a place does to one tone is taken back by its neighbors.
const PARTIALS: usize = 8;
const AROUND: usize = 4 * TOGETHER;

/// The part of its usual power that is heard of a partial wherever the tones around it cancel, as it begins and
/// ends with other pitches than its own. Less makes single keys at the top stand out.
pub(super) const ALWAYS: f64 = 0.03;

/// What each key needs to be as even as in the usual place, in a middle stroke and in a soft one.
#[derive(Debug, Default)]
pub(super) struct Evens {
    keys: Box<[[Key; 2]]>,
}

#[derive(Debug)]
struct Key {
    partials: Box<[Partial]>,
    /// The power at one microphone without a pattern.
    even: f64,
    /// The power in the usual place against that without a pattern.
    usual: f64,
}

/// A partial, as its level counts for the ear.
#[derive(Debug)]
struct Partial {
    /// The first tone around it, and what each of them gives when it has crossed the soundboard.
    first: usize,
    gives: [Point; AROUND],
    /// What all others give, in any place.
    others: Point,
    /// What is heard of the strings themselves.
    close: Point,
}

impl Evens {
    pub(super) fn new(board: &Board, keys: &[Judged]) -> Self {
        let keys = keys.iter();
        let keys = keys.map(|key| {
            key.each_ref()
                .map(|partials| Key::new(board, partials.clone()))
        });
        Self {
            keys: keys.collect(),
        }
    }

    /// The gains of a key at both microphones for a stroke that is so soft, from 0 to 1, as they hear the soundboard now.
    pub(super) fn gains(&self, key: usize, soft: f64, heard: &Microphones) -> [f64; 2] {
        let gains = |key: &Key| key.against(heard).map(|side| (key.usual / side).sqrt());
        let Some([middle, softest]) = self.keys.get(key) else {
            return [1.0; 2];
        };
        if soft <= 0.0 {
            return gains(middle);
        }
        let softest = gains(softest);
        if soft < 1.0 {
            let middle = gains(middle);
            from_fn(|side| middle[side] + soft * (softest[side] - middle[side]))
        } else {
            softest
        }
    }
}

impl Key {
    fn new(board: &Board, mut partials: Vec<[f64; 2]>) -> Self {
        let usual = board.microphones();
        partials.sort_by(|[_, one], [_, other]| other.total_cmp(one));
        partials.truncate(PARTIALS);
        let even = partials.iter();
        let even = even.map(|[hertz, level]| level * level * board.gives_even(*hertz));
        let mut key = Self {
            even: even.sum(),
            partials: partials
                .into_iter()
                .map(|partial| Partial::new(board, usual, partial))
                .collect(),
            usual: 1.0,
        };
        let [left, right] = key.against(usual);
        key.usual = f64::midpoint(left, right);
        key
    }

    /// How loud it is at both microphones somewhere, as powers against how loud it is there without a pattern.
    fn against(&self, heard: &Microphones) -> [f64; 2] {
        let strings = self.partials.iter().map(|partial| partial.close.power());
        let strings: f64 = strings.sum();
        from_fn(|side| {
            let close = heard.close[side].now;
            let even = self.even + strings * close * close;
            if even <= 0.0 {
                // At a low sample rate, the highest keys have no partials at all.
                return 1.0;
            }
            (self.power(heard, side, close) + ALWAYS * even) / even
        })
    }

    fn power(&self, heard: &Microphones, side: usize, close: f64) -> f64 {
        let partials = self.partials.iter().map(|partial| {
            let tones = partial.gives.iter().zip(&heard.tones[partial.first..]);
            let sum = tones.fold(
                partial.others + partial.close * close,
                |sum, (gives, tone)| sum + *gives * tone[side].now,
            );
            sum.power()
        });
        partials.sum()
    }
}

impl Partial {
    fn new(board: &Board, usual: &Microphones, [hertz, level]: [f64; 2]) -> Self {
        let rate = board.rate();
        let tones = board.levels();
        let above = tones.partition_point(|[tone, _]| *tone < hertz);
        let first = above.saturating_sub(AROUND / 2) / TOGETHER * TOGETHER;
        let first = first.min(tones.len().saturating_sub(AROUND) / TOGETHER * TOGETHER);
        let crosses = Crossing::gives(hertz, rate) * level;
        let back = Point::at(1.0, -TAU * hertz / f64::from(rate.hz()));
        let lows = lows(numbers::CLOSE_FROM, back, rate);
        let others = usual.common().enumerate();
        let others = others.filter(|(tone, _)| !(first..first + AROUND).contains(tone));
        let others = others.map(|(tone, common)| board.gives_one(tone, hertz) * common);
        Self {
            first,
            others: others.fold(Point::ZERO, Point::add).by(crosses),
            gives: from_fn(|tone| {
                // At a low sample rate there are not so many.
                let gives = tones.get(first + tone);
                gives.map_or(Point::ZERO, |_| {
                    board.gives_one(first + tone, hertz).by(crosses)
                })
            }),
            close: (Point::ONE - lows) * (math::db_to_gain(numbers::CLOSE) * level),
        }
    }
}

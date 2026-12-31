//! What the water is like, and what chance makes of it for a single bubble.
//!
//! The pitch of a bubble by its size, and how it falls alone in still water, are those of Kees van den Doel,
//! "Physically based models for liquid sounds".

use std::f64::consts::LN_10;

use tonemill_core::chance::Chance;
use tonemill_core::math;
use tonemill_core::unit::Decibels;

use super::bubbles::Bubble;
use super::places::PLACES;
use crate::tools::number;

/// Gulps of air in a second without any flow, and how many octaves more there are with all of it.
const LEAST_GULPS: f64 = 3.0;
const GULPS_BY_FLOW: f64 = 4.0;
/// How many places there are in lively water without any flow, how many octaves more with all of it, and the exponent
/// by which there are fewer in calm water. There are never less than the least, and enough for no place to gulp more
/// often in a second than one can.
const FEW_PLACES: f64 = 7.2;
const PLACES_BY_FLOW: f64 = 1.16;
const PLACES_BY_CALM: f64 = 1.55;
const LEAST_PLACES: f64 = 3.0;
const GULPS_OF_PLACE: f64 = 6.4;
/// The speed below which gulps only get rarer. What a gulp is like, and how fast places get busy and calm, stays as it
/// is there: a gulp that took still longer would fall apart.
pub(super) const SLOWEST_PACE: f64 = 0.2;
/// The usual radius of the smallest and of the largest bubbles that one can ask for, in metres.
const RADII: [f64; 2] = [0.001, 0.006];
/// The level of the tiny bubbles of a gulp in lively water, that of those that come by themselves, and what is left of
/// both in calm water.
const TINY: f64 = 1.15;
const TRICKLE: f64 = 0.46;
const TINY_WHEN_CALM: f64 = 0.17;
/// The radius of the largest that come by themselves, in metres, where the usual bubbles have the second one, and
/// how it follows theirs.
const LARGEST_TINY: f64 = 0.002_2;
const USUAL: f64 = 0.002_3;
const TINY_BY_SIZE: f64 = 0.65;
/// By how many decibels a place gets busy and calm again, in lively water and in calm water.
const UNREST: [f64; 2] = [3.0, 4.5];
/// The exponent of the speed by which the trickle is louder, and the speed at which it is as loud as its
/// level says.
const TRICKLE_BY_SPEED: f64 = 0.25;
const USUAL_SPEED: f64 = 0.7;
/// How much of the unrest the trickle takes part in. If all of it swelled, it would sound like wind.
pub(super) const TRICKLE_UNREST: f64 = 0.35;

/// About how loud it is at a level of 0 dB, against a sine of 1 kHz at full scale on both sides.
const LOUDNESS: Decibels = Decibels(-24.5);
/// The logarithm of the power that is heard of each part at a level of 1: in the middle of the sizes, how it changes
/// with the size, and how that bends. With them the water is about equally loud, whatever its parameters say.
///
/// They follow from the numbers here, in `gulp.rs`, `places.rs` and `bubbles.rs`. The ignored test in
/// `heard.rs` finds them and says how to run it.
pub(super) const HEARD_OF_GULPS: [f64; 2] = [-6.890, 1.966];
pub(super) const HEARD_OF_TINY: [f64; 3] = [-3.448, 1.011, -0.087];
/// By which exponent of the pace there is more of each gulp, and how that changes with the size, as the loudest ones
/// are held back.
pub(super) const HEARD_OF_SPEED: [f64; 2] = [0.651, -0.417];

/// How much faster bubbles fall silent than one alone in still water, by the exponent, and how much that differs
/// from one to the next, as a logarithm. Large ones fall fastest against that.
const FALLS: f64 = 1.6;
const FALLS_APART: f64 = 0.5;
const FALLS_BY_PITCH: f64 = -0.2;
const FALLS_WITHIN: [f64; 2] = [0.7, 4.5];
/// How far the pitch of any bubble drifts up or down, in octaves, and the exponent by which it falls on the way.
const DRIFTS: f64 = 0.2;
const BENT: f64 = 2.3;
/// In how many cycles a bubble rises.
const RISES: f64 = 1.5;
/// How the level of a bubble grows with its radius, and the radius in metres at which it is 1.
const BRIGHTNESS: f64 = 0.8;
const FULL: f64 = 0.003;
/// No bubble gets louder than this, even where a few have to be as loud as many elsewhere. So two of them that meet
/// stay below full scale.
const LOUDEST: f64 = 0.54;
/// The radius of the smallest bubbles, in metres.
const SMALLEST: f64 = 0.000_3;

/// What the chance of a bubble is for. Whoever makes one has the other names.
const FALL: u64 = 1_001;
const DRIFT: u64 = 1_002;
const SIZE: u64 = 1_003;

/// Where a bubble or a gulp comes from, and what it is like for that reason.
#[derive(Debug, Clone, Copy)]
pub(super) struct Origin {
    /// The logarithm of the radius, in metres.
    pub(super) size: f64,
    pub(super) level: f64,
    /// From -1 on the left to 1 on the right.
    pub(super) side: f64,
}

/// What the water is like for the bubbles that begin.
#[derive(Debug, Clone, Copy)]
pub(super) struct Kind {
    /// How many places there are. The last one can be there in part.
    pub(super) places: f64,
    /// Gulps in a second at a place that is there in full, in the mean.
    pub(super) gulps: f64,
    /// The usual radius of a bubble, in metres.
    pub(super) radius: f64,
    /// The level of the tiny bubbles of a gulp, that of those that come by themselves, and the sizes of these.
    pub(super) tiny: f64,
    pub(super) trickle: f64,
    pub(super) tiny_sizes: Tiny,
    /// By how many decibels a place gets busy and calm again.
    pub(super) unrest: f64,
    /// How fast everything goes but the coming of the gulps, where 1 is usual.
    pub(super) pace: f64,
    /// Groups of bright bubbles in a second.
    pub(super) sparkle: f64,
    /// How far the places are from the middle, from 0 to 1.
    pub(super) width: f64,
    /// By how much everything is louder than it would be by itself.
    pub(super) gain: f64,
}

/// What the listener chooses. All of it but the speed and the gain goes from 0 to 1.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wishes {
    pub(super) flow: f64,
    pub(super) size: f64,
    pub(super) calm: f64,
    pub(super) speed: f64,
    pub(super) sparkle: f64,
    pub(super) width: f64,
    /// The gain of the tiny bubbles that come by themselves.
    pub(super) trickle: f64,
}

impl Kind {
    pub(super) fn new(wishes: &Wishes) -> Self {
        let Wishes {
            flow,
            size,
            calm,
            speed,
            sparkle,
            width,
            trickle,
        } = *wishes;
        let pace = math::max(speed, SLOWEST_PACE);
        let gulps = pace * LEAST_GULPS * math::exp2(GULPS_BY_FLOW * flow);
        let places =
            FEW_PLACES * math::exp2(PLACES_BY_FLOW * flow) * math::exp(-PLACES_BY_CALM * calm);
        let places = math::clamp(
            places,
            math::max(LEAST_PLACES, gulps / GULPS_OF_PLACE),
            number(PLACES),
        );
        let by_speed = |speed: f64| math::powf(speed, TRICKLE_BY_SPEED);
        let lively = math::exp(calm * math::ln(TINY_WHEN_CALM));
        let radius = RADII[0] * math::exp(size * math::ln(RADII[1] / RADII[0]));
        let largest_tiny = LARGEST_TINY * math::powf(radius / USUAL, TINY_BY_SIZE);
        let mut kind = Self {
            places,
            gulps: gulps / places,
            radius,
            tiny: TINY * lively,
            trickle: trickle * TRICKLE * lively * by_speed(pace / USUAL_SPEED),
            tiny_sizes: Tiny::new(largest_tiny),
            // Most of it comes with the first half of the way.
            unrest: UNREST[0] + (UNREST[1] - UNREST[0]) * calm * (2.0 - calm),
            pace,
            sparkle,
            width,
            gain: 1.0,
        };
        kind.gain = math::db_to_gain(LOUDNESS.0) / kind.power(size).sqrt();
        // Where gulps get rarer still, nothing makes up for it. Otherwise what lies between them would come up instead.
        kind.gulps *= speed / pace;
        kind.trickle *= by_speed(speed / pace);
        kind
    }

    /// About the power that is heard of all of it without a gain, with bubbles of a size from 0 to 1. The ear counts as
    /// in ITU-R BS.1770. Sparkles are too rare to count.
    fn power(&self, size: f64) -> f64 {
        let size = size - 0.5;
        let by_size = |[middle, slope]: [f64; 2]| middle + size * slope;
        let [middle, slope, bend] = HEARD_OF_TINY;
        let tiny = by_size([middle, slope]) + size * size * bend;
        let swings = self.swings();
        let pace = math::ln(self.pace);
        let gulp = math::exp(by_size(HEARD_OF_GULPS) + pace * by_size(HEARD_OF_SPEED));
        let square = |level: f64| level * level;
        self.gulps * self.places * gulp + square(self.trickle) * math::exp(tiny + swings)
    }

    /// The logarithm of how much more power the trickle has as places get busy and calm: the mean of a bell around a
    /// level. The gulps are held back when they are loudest, and have hardly more.
    pub(super) fn swings(&self) -> f64 {
        let unrest = TRICKLE_UNREST * exponent(1.0) * self.unrest;
        2.0 * unrest * unrest
    }

    /// How much there is of a place.
    pub(super) fn share(&self, place: usize) -> f64 {
        math::clamp(self.places - number(place), 0.0, 1.0)
    }

    /// A small bubble that begins at a time in seconds, and by how many octaves its pitch rises. The rest is chance.
    pub(super) fn bubble(&self, own: Chance, time: f64, origin: &Origin, rises: f64) -> Bubble {
        let radius = math::exp(origin.size);
        let hertz = 3.0 / radius;
        // How a bubble alone in still water falls.
        let alone = 0.13 / radius + 0.007_2 / (radius * radius.sqrt());
        let by_pitch = FALLS_BY_PITCH * math::ln(hertz / 2_500.0);
        let faster = FALLS * math::exp(by_pitch + FALLS_APART * bell(own.of(FALL)));
        let falls = alone * math::clamp(faster, FALLS_WITHIN[0], FALLS_WITHIN[1]);
        self.held(Bubble {
            time,
            hertz,
            level: origin.level,
            falls,
            rises: RISES / hertz,
            bends: rises + DRIFTS * bell(own.of(DRIFT)),
            bent: BENT / falls,
            side: origin.side,
        })
    }

    /// The bubble as it is heard: with the gain of all, but never too loud, nor further away than the sides are.
    pub(super) fn held(&self, bubble: Bubble) -> Bubble {
        Bubble {
            level: held(self.gain * held(bubble.level, 1.0), LOUDEST),
            side: math::clamp(bubble.side, -1.0, 1.0),
            ..bubble
        }
    }
}

/// A level that comes close to the highest one, but never beyond.
fn held(level: f64, highest: f64) -> f64 {
    let square = (level / highest) * (level / highest);
    level / (1.0 + square * square).sqrt().sqrt()
}

/// The level that a bubble has by its size, by the logarithm of its radius.
pub(super) fn by_size(size: f64) -> f64 {
    math::exp(BRIGHTNESS * (size - math::ln(FULL)))
}

/// The sizes of tiny bubbles. The smaller they are, the more there are.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tiny {
    /// The logarithm of the smallest radius, in metres, and the share of all that would be larger than the largest.
    smallest: f64,
    larger: f64,
}

impl Tiny {
    const POWER: f64 = 1.5;

    /// Those up to a radius in metres.
    pub(super) fn new(largest: f64) -> Self {
        Self {
            smallest: math::ln(SMALLEST),
            larger: math::exp(Self::POWER * math::ln(SMALLEST / largest)),
        }
    }

    /// The logarithm of the radius of one of them.
    pub(super) fn size(&self, own: Chance) -> f64 {
        let share = own.of(SIZE).share();
        self.smallest - math::ln(1.0 - share * (1.0 - self.larger)) / Self::POWER
    }
}

/// The logarithm of a gain in decibels.
pub(super) fn exponent(decibels: f64) -> f64 {
    LN_10 / 20.0 * decibels
}

const ROOT_OF_3: f64 = 1.732_050_807_568_877_2;

/// A number around 0 with a mean square of 1, which is never beyond 3.5.
#[inline]
pub(super) fn bell(chance: Chance) -> f64 {
    let bytes = chance.bits().to_be_bytes();
    let numbers = bytes
        .chunks_exact(2)
        .map(|two| u16::from_be_bytes([two[0], two[1]]));
    let sum: u32 = numbers.map(u32::from).sum();
    // If each of the four went from 0 to 1, the sum would have a mean square of a third around 2.
    (f64::from(sum) / 65_536.0 - 2.0) * ROOT_OF_3
}

/// From one number to another, evenly.
pub(super) fn evenly(chance: Chance, [low, high]: [f64; 2]) -> f64 {
    low + (high - low) * chance.share()
}

/// A number that wanders around 0 with a mean square of 1, at a time that is counted in its steps.
pub(super) fn wander(chance: Chance, time: f64) -> f64 {
    /// On the way from one step to the next, the mean square is lower. This makes up for it: the root of 35/26.
    const EVEN: f64 = 1.160_238_702_230_642_8;

    let step = time.floor();
    let way = time - step;
    let way = way * way * (3.0 - 2.0 * way);
    let [from, to] = [step, step + 1.0].map(|step| bell(chance.of(step.to_bits())));
    (from + (to - from) * way) * EVEN
}

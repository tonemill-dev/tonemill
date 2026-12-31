//! What a gulp of air sounds like: large bubbles, one or a few of them after pauses, each with a splash of
//! tiny ones and with crumbs that break off it, and more tiny ones before the first.
//!
//! When everything in it comes follows from its chance alone, so it does not matter from where on one listens.

use tonemill_core::chance::Chance;
use tonemill_core::math;

use super::bubbles::Bubble;
use super::kind::{Kind, Origin, SLOWEST_PACE, Tiny, bell, by_size, evenly};
use super::moment::Moment;
use crate::tools::{number, whole};

/// So many seconds before a gulp, its tiny bubbles begin to come. So long ahead it has to be known.
const AHEAD: f64 = 0.1;
/// How many seconds after the first large bubble the last one can come. Only in very slow water would one of a
/// hundred come later, and it is left out.
const LATEST: f64 = 5.0;
/// How long before or after its large bubble a crumb comes, in seconds.
const CRUMBS_COME: [f64; 2] = [-0.015, 0.06];
/// How long after its large bubble the last crumb or tiny bubble of the splash can come, in seconds.
const ENDS: f64 = if CRUMBS_COME[1] > SPLASHES_COME[1] {
    CRUMBS_COME[1]
} else {
    SPLASHES_COME[1]
};
/// The time in which all of a gulp has begun, in seconds.
pub(super) const LONGEST: f64 = AHEAD + LATEST + ENDS;

/// Large bubbles of one gulp, at most, and how likely there is another one after each.
const MOST: usize = 4;
const ANOTHER: f64 = 0.35;
/// The usual seconds until the second one at a speed of 1, how much longer each pause is than the one before, and how
/// much they differ, as a logarithm.
const PAUSE: f64 = 0.14;
const LONGER: f64 = 1.4;
const PAUSES_APART: f64 = 0.5;
/// The level of each against the one before.
const SOFTENS: [f64; 2] = [0.4, 0.9];
/// How much the sizes of the gulps of one place differ, as a logarithm, and those of the large bubbles of one gulp.
const SIZES_APART: f64 = 0.22;
const LARGE_APART: f64 = 0.12;
/// How much the levels of the gulps differ, as a logarithm. In slow water they are softer, by this exponent.
const LEVELS_APART: f64 = 0.6;
const SOFTER_BY_SPEED: f64 = 0.5;
/// Bubbles so many times as large as usual are softer again.
const TOO_LARGE: f64 = 1.7;
/// How likely the pitch of a large bubble bends upwards, how far that usually is, in octaves, how much it differs, as
/// a logarithm, and how far it is at most. The others drift a little, up or down.
const BENDING: f64 = 0.4;
const BEND: f64 = 0.5;
const BENDS_APART: f64 = 0.6;
const MOST_BEND: f64 = 1.3;
const DRIFTS: f64 = 0.06;
/// How long a large bubble of 600 Hz is heard at a speed of 1, in seconds, and the exponents by which higher ones and
/// those in fast water are shorter.
const LIFE: f64 = 0.028;
const SHORTER_BY_PITCH: f64 = 0.6;
const SHORTER_BY_SPEED: f64 = 0.25;
const LIVES_APART: f64 = 0.3;
/// The exponent by which it falls in that time, and the share of it in which it rises, but not in fewer cycles than
/// any other bubble.
const FALLS: f64 = 1.73;
const RISES: f64 = 0.175;
const CYCLES: f64 = 1.5;
/// How many crumbs break off a large bubble in the mean, and at most.
const CRUMBS: f64 = 2.0;
const MOST_CRUMBS: usize = 6;
/// Their radius and their level against those of the large one, how many of them rise in pitch, and how far, in
/// octaves.
const CRUMB_SIZES: [f64; 2] = [0.25, 0.7];
const CRUMB_LEVELS: [f64; 2] = [0.06, 0.28];
const CRUMBS_RISING: f64 = 0.35;
const RISE: f64 = 0.33;
/// How far bubbles are away from their place, against how far the places are apart.
const LARGE_STRAY: f64 = 0.1;
const CRUMBS_STRAY: f64 = 0.3;
const TINY_STRAY: f64 = 0.375;
/// The radius of the largest of the tiny bubbles, in metres, and how much they differ from gulp to gulp.
const LARGEST_TINY: f64 = 0.001_2;
const TINY_APART: f64 = 0.3;
/// The splash of a large bubble: so many more tiny ones around it, their level against that of the others, and when
/// they come, in seconds. Most come early.
const SPLASHES: usize = 6;
const SPLASH_LEVEL: f64 = 0.4;
const SPLASHES_COME: [f64; 2] = [-0.012, 0.06];

/// Bubbles of one sparkle, at most, how likely there is another one after each, and the seconds from one to the next.
const MOST_SPARKLING: usize = 6;
const ANOTHER_SPARKLING: f64 = 0.545;
const SPARKLING_PAUSES: [f64; 2] = [0.03, 0.12];
/// Their radius, in metres, how much it differs, as a logarithm, from one sparkle to the next and within it, and their
/// level.
const SPARKLING: f64 = 0.000_5;
const SPARKLING_APART: [f64; 2] = [0.2, 0.12];
const SPARKLING_LEVEL: f64 = 0.75;

/// What the chance of a gulp, and of each of its bubbles, is for. Whoever lets it come has the names from 100 on.
const SIZE: u64 = 0;
const LEVEL: u64 = 1;
const SIDE: u64 = 2;
const BENDS: u64 = 3;
const PAUSES: u64 = 4;
const MORE: u64 = 5;
const COUNT: u64 = 6;
const TINIES: u64 = 7;
const LARGE: u64 = 8;
const LIVES: u64 = 9;
const CRUMB: u64 = 10;
const TIME: u64 = 11;
const SPLASH: u64 = 12;

/// A gulp of air of which something is still to come. It keeps what the water was like when it was taken.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gulp {
    chance: Chance,
    kind: Kind,
    origin: Origin,
    /// When its first large bubble comes, in seconds on the clock.
    begins: f64,
    large: [Large; MOST],
    count: usize,
    /// How many tiny ones come before it.
    tiny: usize,
    /// When something comes next.
    next: f64,
}

/// One of the large bubbles.
#[derive(Debug, Default, Clone, Copy)]
struct Large {
    /// In seconds on the clock.
    time: f64,
    level: f64,
    crumbs: usize,
}

impl Gulp {
    /// One that is taken at a time in seconds, and heard a little later.
    pub(super) fn new(own: Chance, time: f64, origin: Origin, kind: &Kind) -> Self {
        let size = origin.size + SIZES_APART * bell(own.of(SIZE));
        let softer = math::exp(LEVELS_APART * (bell(own.of(LEVEL)) - 0.5 * LEVELS_APART));
        // Large ones break up into more tiny ones.
        let most = (3_000.0 * math::exp(size)).floor() + 1.0;
        let begins = time + AHEAD;
        let mut large = [Large::default(); MOST];
        let mut count = 0;
        let mut next = Large {
            time: begins,
            level: softer * math::powf(kind.pace, SOFTER_BY_SPEED),
            crumbs: 0,
        };
        let mut pause = PAUSE / kind.pace;
        for place in &mut large {
            let own = own.of(LARGE).of(number(count).to_bits());
            *place = Large {
                crumbs: crumbs(own.of(CRUMB)),
                ..next
            };
            count += 1;
            next.time += pause * math::exp(PAUSES_APART * bell(own.of(PAUSES)));
            if own.of(MORE).share() >= ANOTHER || next.time > begins + LATEST {
                break;
            }
            next.level *= evenly(own.of(LEVEL), SOFTENS);
            pause *= LONGER;
        }
        Self {
            chance: own,
            kind: *kind,
            origin: Origin { size, ..origin },
            begins,
            large,
            count,
            tiny: whole(own.of(COUNT).share() * most),
            next: time,
        }
    }

    /// Gives all that begins in a control step. Whatever would have begun before it is left out.
    pub(super) fn begin(&mut self, moment: &Moment, mut begin: impl FnMut(Bubble)) {
        if moment.is_before(self.next) {
            return;
        }
        let mut next = f64::INFINITY;
        let mut comes = |time: f64| {
            if moment.is_before(time) {
                next = math::min(next, time);
            }
            moment.place(time).is_some()
        };
        let Self { origin, kind, .. } = &*self;
        for which in 0..self.tiny {
            let own = self.chance.of(TINIES).of(which as u64);
            let time = self.begins - AHEAD * own.of(TIME).share();
            if comes(time) {
                begin(self.tiny(own, time, 1.0));
            }
        }
        for (which, large) in self.large[..self.count].iter().enumerate() {
            let own = self.chance.of(LARGE).of(number(which).to_bits());
            let size = origin.size + LARGE_APART * bell(own.of(SIZE));
            let too_large = math::exp(6.0 * (size - math::ln(TOO_LARGE * kind.radius)));
            let level = origin.level * large.level * by_size(size) / (1.0 + too_large);
            let origin = Origin {
                size,
                level,
                side: origin.side,
            };
            for which in 0..SPLASHES {
                let own = own.of(SPLASH).of(which as u64);
                let late = own.of(TIME).share();
                let [first, last] = SPLASHES_COME;
                let time = large.time + first + (last - first) * late * late;
                if comes(time) {
                    begin(self.tiny(own, time, SPLASH_LEVEL * large.level));
                }
            }
            if comes(large.time) {
                let bubble = large_bubble(own, large.time, &origin, kind);
                begin(bubble);
            }
            for which in 0..large.crumbs {
                let own = own.of(CRUMB).of(which as u64);
                let time = large.time + evenly(own.of(TIME), CRUMBS_COME);
                if comes(time) {
                    begin(crumb(own, time, &origin, kind));
                }
            }
        }
        self.next = next;
    }

    /// When the last of it can come, in seconds on the clock.
    pub(super) fn ends(&self) -> f64 {
        self.large[self.count - 1].time + ENDS
    }

    /// Whether all of it has come.
    pub(super) fn is_over(&self) -> bool {
        self.next == f64::INFINITY
    }

    /// A tiny one with a level against the usual one.
    fn tiny(&self, own: Chance, time: f64, level: f64) -> Bubble {
        let size = Tiny::new(LARGEST_TINY).size(own) + TINY_APART * bell(self.chance.of(TINIES));
        let share = own.of(LEVEL).share();
        let level =
            2.0 * level * self.kind.tiny * self.origin.level * by_size(size) * share * share;
        let origin = Origin {
            size,
            level,
            side: self.origin.side + TINY_STRAY * self.kind.width * bell(own.of(SIDE)),
        };
        self.kind.bubble(own, time, &origin, 0.0)
    }
}

/// How many crumbs there are, as chance spreads things that have nothing to do with each other.
fn crumbs(own: Chance) -> usize {
    let share = own.of(COUNT).share();
    let mut likely = math::exp(-CRUMBS);
    let mut sum = likely;
    let mut count = 0;
    while share >= sum && count < MOST_CRUMBS {
        count += 1;
        likely *= CRUMBS / number(count);
        sum += likely;
    }
    count
}

/// The one that is heard most. Its pitch bends as it comes up to the surface, around the one that its size has.
fn large_bubble(own: Chance, time: f64, origin: &Origin, kind: &Kind) -> Bubble {
    let hertz = 3.0 / math::exp(origin.size);
    let differs = bell(own.of(BENDS));
    let bends = if own.of(BENDS).of(MORE).share() < BENDING {
        math::min(BEND * math::exp(BENDS_APART * differs), MOST_BEND)
    } else {
        DRIFTS * differs
    };
    let lasts = LIFE
        * math::powf(600.0 / hertz, SHORTER_BY_PITCH)
        * math::powf(kind.pace, -SHORTER_BY_SPEED)
        * math::exp(LIVES_APART * bell(own.of(LIVES)));
    let begins = hertz * math::exp2(-0.5 * bends);
    kind.held(Bubble {
        time,
        hertz: begins,
        level: origin.level,
        falls: FALLS / lasts,
        rises: math::max(CYCLES / begins, RISES * lasts),
        bends,
        bent: lasts,
        side: origin.side + LARGE_STRAY * kind.width * bell(own.of(SIDE)),
    })
}

/// A small one that breaks off a large one.
fn crumb(own: Chance, time: f64, of: &Origin, kind: &Kind) -> Bubble {
    let origin = Origin {
        size: of.size + math::ln(evenly(own.of(SIZE), CRUMB_SIZES)),
        level: of.level * evenly(own.of(LEVEL), CRUMB_LEVELS),
        side: of.side + CRUMBS_STRAY * kind.width * bell(own.of(SIDE)),
    };
    let rises = if own.of(BENDS).share() < CRUMBS_RISING {
        RISE
    } else {
        0.0
    };
    kind.bubble(own, time, &origin, rises)
}

/// A few tiny and bright bubbles that stand out, the first of which comes at a time in seconds.
pub(super) fn sparkle(own: Chance, time: f64, kind: &Kind) -> impl Iterator<Item = Bubble> {
    let kind = *kind;
    let usual = Origin {
        size: math::ln(SPARKLING) + SPARKLING_APART[0] * bell(own.of(SIZE)),
        level: SPARKLING_LEVEL * evenly(own.of(LEVEL), [0.6, 1.0]),
        side: kind.width * (2.0 * own.of(SIDE).share() - 1.0),
    };
    let mut next = Some(time);
    (0..MOST_SPARKLING as u64).map_while(move |which| {
        let time = next?;
        let own = own.of(LARGE).of(which);
        let pause = evenly(own.of(PAUSES), SPARKLING_PAUSES) / kind.pace;
        next = (own.of(MORE).share() < ANOTHER_SPARKLING).then_some(time + pause);
        let origin = Origin {
            size: usual.size + SPARKLING_APART[1] * bell(own.of(SIZE)),
            level: usual.level * evenly(own.of(LEVEL), [0.6, 1.0]),
            side: usual.side,
        };
        Some(kind.bubble(own, time, &origin, RISE))
    })
}

/// The seconds in which all of a sparkle has begun, in the slowest water.
pub(super) const LONGEST_SPARKLE: f64 = 5.0 * SPARKLING_PAUSES[1] / SLOWEST_PACE;

#[cfg(test)]
mod tests {
    use super::super::kind::Wishes;
    use super::*;

    const HZ: f64 = 48_000.0;

    fn gulp(own: u64, speed: f64) -> Gulp {
        let kind = Kind::new(&Wishes {
            flow: 0.5,
            size: 0.5,
            calm: 0.3,
            speed,
            sparkle: 0.0,
            width: 0.5,
            trickle: 1.0,
        });
        let origin = Origin {
            size: math::ln(kind.radius),
            level: 1.0,
            side: 0.2,
        };
        Gulp::new(Chance::new(own), 1.0, origin, &kind)
    }

    /// The times of the bubbles, heard from a step on. None of them is silent.
    fn heard(mut gulp: Gulp, from: u64) -> Vec<f64> {
        let mut times = Vec::new();
        for step in from.. {
            let moment = Moment::new(32 * step, 32, HZ);
            gulp.begin(&moment, |bubble| {
                assert!(bubble.level > 0.0, "{bubble:?}");
                times.push(bubble.time);
            });
            if gulp.is_over() {
                break;
            }
        }
        times.sort_by(f64::total_cmp);
        times
    }

    #[test]
    fn all_of_a_gulp_comes_once_and_in_time() {
        for own in 0..300 {
            for speed in [SLOWEST_PACE, 1.0] {
                let gulp = gulp(own, speed);
                let crumbs: usize = gulp.large.iter().map(|large| large.crumbs).sum();
                let times = heard(gulp, 0);
                assert_eq!(
                    times.len(),
                    gulp.tiny + (1 + SPLASHES) * gulp.count + crumbs
                );
                assert!(
                    times
                        .iter()
                        .all(|time| (1.0..=1.0 + LONGEST).contains(time))
                );
            }
        }
    }

    #[test]
    fn who_listens_later_hears_the_rest_of_it() {
        for own in 0..100 {
            let all = heard(gulp(own, 0.3), 0);
            let rest = heard(gulp(own, 0.3), 1_800);
            let late = all
                .into_iter()
                .filter(|time| (time * HZ).ceil() >= 57_600.0);
            assert_eq!(rest, late.collect::<Vec<_>>());
        }
    }
}

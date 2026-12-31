//! Where the water takes in air, and when.
//!
//! All of it follows from the time and from chance, and nothing from what came before. So it is the same
//! whenever one begins to listen.

use tonemill_core::chance::Chance;
use tonemill_core::math;

use super::bubbles::{Bubble, Bubbles, FAINT};
use super::gulp::{Gulp, LONGEST, LONGEST_SPARKLE, sparkle};
use super::kind::{Kind, Origin, TRICKLE_UNREST, bell, by_size, exponent, wander};
use super::moment::Moment;
use crate::tools::{number, whole};

/// Places at which the water takes in air, at most.
pub(super) const PLACES: usize = 15;
/// Gulps that are on their way at once, at most.
const GULPS: usize = 64;

/// How much the usual sizes of the bubbles differ between the places, as a logarithm.
const SIZES_APART: f64 = 0.28;
/// How far the sizes of a place drift, and in how many seconds.
const SIZES_DRIFT: f64 = 0.16;
const DRIFT_TIME: f64 = 1.5;
/// How much the loudness of the places differs, as a logarithm.
const LEVELS_APART: f64 = 0.35;
/// In how many seconds a place gets busy or calm at the usual speed, and in how many all of them do together.
const PACE: f64 = 0.3;
const PACE_OF_ALL: f64 = 2.5;
/// By how many decibels all do.
const UNREST_OF_ALL: f64 = 1.2;
/// How much more often than usual a place takes in air when it is busiest.
const BUSIEST: f64 = 2.5;
/// Gulps that can come at one place in a second, and sparkles that can come anywhere.
const MOST_GULPS: f64 = 16.0;
const MOST_SPARKLES: f64 = 2.0;

/// How many tiny bubbles come by themselves in a second, whatever flows.
const TINY: f64 = 2_500.0;
/// How much their sizes differ beside that, as a logarithm.
const TINY_APART: f64 = 0.3;
/// How far they are away from their place, how many of them rise in pitch, and how far, in octaves.
const TINY_STRAY: f64 = 0.875;
const TINY_RISING: f64 = 0.1;
const TINY_RISES: f64 = 0.33;

/// What the chance of the water is for.
const GULP: u64 = 0;
const TINIES: u64 = 1;
const SPARKLE: u64 = 2;
const BUSY: u64 = 3;
const ALL_BUSY: u64 = 4;
const DRIFT: u64 = 5;
/// That of one gulp, tiny bubble or sparkle, whose other names are below 100.
const IS_THERE: u64 = 100;
const WHERE: u64 = 101;
const LEVEL: u64 = 102;
const SIDE: u64 = 103;
const RISE: u64 = 104;
const SIZE: u64 = 105;

/// All places, and the gulps that are on their way.
#[derive(Debug, Clone)]
pub(super) struct Places {
    all: [Spot; PLACES],
    gulps: Box<[Option<Gulp>]>,
    /// Whether nothing is known of the gulps that came before.
    is_fresh: bool,
}

/// One place at which the water takes in air.
#[derive(Debug, Clone, Copy)]
struct Spot {
    /// From -1 on the left to 1 on the right.
    side: f64,
    /// The logarithm of the size of its bubbles against the usual one.
    size: f64,
    level: f64,
}

/// How busy the places are.
#[derive(Debug, Clone, Copy)]
struct Unrest {
    chance: Chance,
    decibels: f64,
    /// Both paces between which the speed is, by the octave of each, and how much there is of them.
    paces: [(f64, f64); 2],
}

impl Unrest {
    fn new(chance: Chance, kind: &Kind) -> Self {
        // A pace that changed would leap to another time. So there are fixed ones, an octave apart, and the speed
        // fades between two of them at the same power.
        let octave = math::log2(kind.pace);
        let first = octave.floor();
        let share = octave - first;
        Self {
            chance,
            decibels: kind.unrest,
            paces: [(first, (1.0 - share).sqrt()), (first + 1.0, share.sqrt())],
        }
    }

    /// The logarithm of a gain for a place at a time in seconds.
    fn at(&self, place: usize, time: f64) -> f64 {
        let of_place = self.chance.of(BUSY).of(place as u64);
        let of_all = self.chance.of(ALL_BUSY);
        let mut busy = 0.0;
        for (octave, share) in self.paces {
            if share > 0.0 {
                let (time, name) = (time * math::exp2(octave), octave.to_bits());
                let own = self.decibels * wander(of_place.of(name), time / PACE);
                let all = UNREST_OF_ALL * wander(of_all.of(name), time / PACE_OF_ALL);
                busy += share * (own + all);
            }
        }
        exponent(busy)
    }
}

impl Spot {
    /// They are the same in every stream, so that all sound alike. However many there are, they are spread evenly,
    /// and are about as loud in the mean.
    fn new(which: usize) -> Self {
        // Close to how a bell is spread.
        let around = |share: f64| 0.6 * math::ln(share / (1.0 - share));
        // Steps that go around and around without ever coming to the same point.
        let steps = |first: f64, step: f64| (first + step * number(which)).fract();
        Self {
            side: 2.0 * mirrored(which + 1) - 1.0,
            size: SIZES_APART * around(steps(0.5, 0.618_034)),
            level: math::exp(LEVELS_APART * around(steps(0.13, 0.754_878))),
        }
    }

    /// Finds the gulps that this one of the places takes in some time, by the chance of all: for each its own chance,
    /// when it is taken, and where.
    fn take_gulps(
        &self,
        which: usize,
        chance: Chance,
        unrest: &Unrest,
        taken: &Moment,
        kind: &Kind,
        mut take: impl FnMut(Chance, f64, Origin),
    ) {
        let usual = kind.gulps * kind.share(which);
        if usual == 0.0 {
            return;
        }
        let name = which as u64;
        for (time, own) in taken.chances(chance.of(GULP).of(name), MOST_GULPS) {
            // With more flow, those that came before still come.
            let wanted = own.of(IS_THERE).share() * MOST_GULPS;
            if wanted >= usual * BUSIEST {
                continue;
            }
            let busy = unrest.at(which, time);
            if wanted >= usual * math::min(math::exp(busy), BUSIEST) {
                continue;
            }
            let drift = wander(chance.of(DRIFT).of(name), time / DRIFT_TIME);
            let origin = Origin {
                size: math::ln(kind.radius) + self.size + SIZES_DRIFT * drift,
                level: self.level * math::exp(0.5 * busy),
                side: kind.width * self.side,
            };
            take(own, time, origin);
        }
    }
}

/// Keeps a gulp until all of it has come. If there is no room for it, it is not heard.
fn keep(gulps: &mut [Option<Gulp>], gulp: &Gulp) {
    if let Some(place) = gulps.iter_mut().find(|place| place.is_none()) {
        *place = Some(*gulp);
    }
}

/// The digits of a number with base 2 in reverse, behind the point. Numbers that follow each other are far apart there.
fn mirrored(mut left: usize) -> f64 {
    let (mut share, mut digit) = (0.0, 1.0);
    while left > 0 {
        digit *= 0.5;
        share += digit * number(left % 2);
        left /= 2;
    }
    share
}

impl Places {
    pub(super) fn new() -> Self {
        Self {
            all: std::array::from_fn(Spot::new),
            gulps: vec![None; GULPS].into(),
            is_fresh: true,
        }
    }

    /// Forgets what is on its way, as nobody listens.
    pub(super) fn rest(&mut self) {
        if !self.is_fresh {
            self.gulps.fill(None);
            self.is_fresh = true;
        }
    }

    /// Begins all bubbles of a control step.
    pub(super) fn begin(
        &mut self,
        chance: Chance,
        moment: &Moment,
        kind: &Kind,
        bubbles: &mut Bubbles,
    ) {
        let unrest = Unrest::new(chance, kind);
        let taken = if self.is_fresh {
            moment.with_past(LONGEST)
        } else {
            *moment
        };
        self.is_fresh = false;
        let gulps = &mut self.gulps;
        for (which, place) in self.all.iter().enumerate() {
            place.take_gulps(which, chance, &unrest, &taken, kind, |own, time, origin| {
                let gulp = Gulp::new(own, time, origin, kind);
                // Of those in the past, most are over. They would take the room of the others.
                if !moment.is_after(gulp.ends()) {
                    keep(gulps, &gulp);
                }
            });
        }
        for place in &mut self.gulps {
            let Some(gulp) = place else { continue };
            gulp.begin(moment, |bubble| bubbles.add(&bubble, moment));
            if gulp.is_over() {
                *place = None;
            }
        }
        let sparkles = moment.with_past(LONGEST_SPARKLE);
        for (time, own) in sparkles.chances(chance.of(SPARKLE), MOST_SPARKLES) {
            if own.of(IS_THERE).share() * MOST_SPARKLES < kind.sparkle {
                sparkle(own, time, kind).for_each(|bubble| bubbles.add(&bubble, moment));
            }
        }
        for (time, own) in moment.chances(chance.of(TINIES), TINY) {
            self.tiny(own, time, &unrest, kind, |bubble| {
                bubbles.add(bubble, moment);
            });
        }
    }

    /// One of the tiny bubbles that are heard all the time.
    fn tiny(
        &self,
        own: Chance,
        time: f64,
        unrest: &Unrest,
        kind: &Kind,
        mut add: impl FnMut(&Bubble),
    ) {
        let share = own.of(LEVEL).share();
        let level = kind.trickle * share * share;
        // Most of them are too soft wherever they are.
        if 4.0 * level * kind.gain < FAINT {
            return;
        }
        let which = Self::of_tiny(own, kind);
        let size = kind.tiny_sizes.size(own) + TINY_APART * bell(own.of(SIZE));
        let level = level * math::exp(TRICKLE_UNREST * unrest.at(which, time)) * by_size(size);
        if level * kind.gain < FAINT {
            return;
        }
        let rises = if own.of(RISE).share() < TINY_RISING {
            TINY_RISES
        } else {
            0.0
        };
        let strays = TINY_STRAY * bell(own.of(SIDE));
        let origin = Origin {
            size,
            level,
            side: kind.width * (self.all[which].side + strays),
        };
        add(&kind.bubble(own, time, &origin, rises));
    }

    /// The first place that chance names and that there is. So another place takes over only some of them.
    fn of_tiny(own: Chance, kind: &Kind) -> usize {
        let named = (0..3 * PLACES as u64).map(|time| own.of(WHERE).of(time));
        let mut there = named.filter_map(|chance| {
            let which = whole(chance.share() * number(PLACES));
            (own.of(IS_THERE).of(which as u64).share() < kind.share(which)).then_some(which)
        });
        there.next().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::heard::{STEP, heard};
    use super::super::kind::Wishes;
    use super::*;

    const HZ: f64 = 48_000.0;

    fn kind(change: impl FnOnce(&mut Wishes)) -> Kind {
        let mut wishes = Wishes {
            flow: 0.5,
            size: 0.5,
            calm: 0.3,
            speed: 1.0,
            sparkle: 0.0,
            width: 0.5,
            trickle: 1.0,
        };
        change(&mut wishes);
        Kind::new(&wishes)
    }

    /// The gulps that are taken in half a minute, each with its place and its time.
    fn gulps(kind: &Kind) -> Vec<(usize, u64)> {
        let chance = Chance::new(5);
        let half_a_minute = Moment::new(0, whole(30.0 * HZ), HZ);
        let mut gulps = Vec::new();
        let unrest = Unrest::new(chance, kind);
        for which in 0..PLACES {
            let take = |_, time: f64, _| gulps.push((which, time.to_bits()));
            Spot::new(which).take_gulps(which, chance, &unrest, &half_a_minute, kind, take);
        }
        gulps
    }

    #[test]
    fn more_flow_adds_gulps_to_the_same_ones() {
        let mut last = Vec::new();
        for flow in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0] {
            let more = gulps(&kind(|wishes| wishes.flow = flow));
            assert!(last.iter().all(|gulp| more.contains(gulp)), "{flow}");
            assert!(more.len() > last.len() + 20, "{flow}: {}", more.len());
            last = more;
        }
    }

    /// Below the slowest pace a gulp stays as it is, and only the pauses grow.
    #[test]
    fn the_slowest_water_has_single_gulps_after_long_and_uneven_pauses() {
        const HOUR: f64 = 3_600.0;

        let hour = Moment::new(0, whole(HOUR * HZ), HZ);
        let times = |speed: f64| {
            let kind = kind(|wishes| (wishes.flow, wishes.speed) = (0.43, speed));
            let unrest = Unrest::new(Chance::new(5), &kind);
            let mut times = Vec::new();
            for which in 0..PLACES {
                let take = |_, time: f64, _| times.push(time);
                Spot::new(which).take_gulps(which, Chance::new(5), &unrest, &hour, &kind, take);
            }
            times.sort_by(f64::total_cmp);
            times
        };
        let [slow, slowest] = [0.2, 0.01].map(times);
        let rarer = number(slow.len()) / number(slowest.len());
        assert!((rarer / 20.0 - 1.0).abs() < 0.15, "{rarer}");
        let pauses = slowest.windows(2).map(|two| two[1] - two[0]);
        let mut pauses: Vec<_> = pauses.collect();
        pauses.sort_by(f64::total_cmp);
        let [short, long] = [1, 9].map(|tenth| pauses[pauses.len() * tenth / 10]);
        assert!(short < 2.0 && long > 15.0, "{short}, {long}");
    }

    /// Both ends of the speed go through as many ups and downs, but not in the same time.
    #[test]
    fn places_get_busy_and_calm_as_fast_as_the_speed_says() {
        let moves = |speed: f64| {
            let unrest = Unrest::new(Chance::new(2), &kind(|wishes| wishes.speed = speed));
            let courses: Vec<f64> = (0..20_000)
                .map(|at| unrest.at(1, 0.05 * f64::from(at)))
                .collect();
            let mean = |values: &mut dyn Iterator<Item = f64>| values.sum::<f64>() / 20_000.0;
            let far = mean(&mut courses.iter().map(|one| one * one)).sqrt();
            let steps = courses
                .windows(2)
                .map(|two| (two[1] - two[0]) * (two[1] - two[0]));
            (far, mean(&mut { steps }).sqrt() / far)
        };
        let [slow, middle, fast] = [0.2, 0.7, 2.0].map(moves);
        for one in [slow, fast] {
            assert!((one.0 / middle.0 - 1.0).abs() < 0.15, "{one:?}, {middle:?}");
        }
        assert!(
            2.0 * slow.1 < middle.1 && 2.0 * middle.1 < fast.1,
            "{slow:?}, {middle:?}, {fast:?}"
        );
    }

    /// What begins somewhere on the clock is what would be heard there from the start.
    #[test]
    fn it_makes_no_difference_when_one_begins_to_listen() {
        let kind = kind(|wishes| wishes.sparkle = 1.0);
        let [start, later] =
            [0, 3_000].map(|from| heard(Chance::new(1), &kind, from..7_500)[0].clone());
        // By then, what already rang has faded.
        let end = |sound: &[f64]| sound[sound.len() - 3_000 * STEP..].to_vec();
        for (one, other) in end(&start).iter().zip(end(&later)) {
            assert!((one - other).abs() < 1e-12, "{one}, {other}");
        }
    }

    /// Many gulps have come and gone in the time in which one looks back.
    #[test]
    fn a_jump_into_much_water_finds_all_that_is_under_way() {
        const JUMP: usize = 9_000;
        const TENTH: usize = 150;

        for speed in [0.2, 0.7, 2.0] {
            let kind = kind(|wishes| (wishes.flow, wishes.speed) = (1.0, speed));
            let end = JUMP + 6 * TENTH;
            let [start, later] =
                [0, JUMP].map(|from| heard(Chance::new(1), &kind, from..end)[0].clone());
            let start = &start[JUMP * STEP..];
            let power =
                |sound: &mut dyn Iterator<Item = f64>| sound.map(|one| one * one).sum::<f64>();
            for tenth in 1..6 {
                let part = tenth * TENTH * STEP..(tenth + 1) * TENTH * STEP;
                let (one, other) = (&start[part.clone()], &later[part]);
                let whole = power(&mut one.iter().copied());
                let apart = power(&mut one.iter().zip(other).map(|(one, other)| one - other));
                // Only what already rang is missing, and it fades.
                assert!(apart < 0.02 * whole, "{speed}, {tenth}: {}", apart / whole);
            }
        }
    }
}

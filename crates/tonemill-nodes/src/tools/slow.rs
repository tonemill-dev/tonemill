//! Oscillators that are too slow to be heard, and move something else.

use std::f64::consts::TAU;

use tonemill_core::chance::Chance;
use tonemill_core::math;
use tonemill_core::parameter::Reading;

use super::number;

/// How a slow oscillator moves. Steps take about 2 ms, so that they do not click.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SlowWave {
    /// Smoothly from the middle up, down and back.
    #[default]
    Sine,
    /// The same in straight lines.
    Triangle,
    /// Up in a line, and back at once.
    Rise,
    /// Down in a line, and back at once.
    Fall,
    /// High for one half of the cycle, and then low.
    Square,
    /// To another level at the start of each cycle.
    Random,
    /// To another level with each cycle as well, but smoothly all the way.
    Wander,
}

/// How long a step takes, in seconds, so that it does not click.
pub(crate) const LEAP: f64 = 0.002;

/// The phase of a slow oscillator through a control step.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SlowPhase {
    /// In cycles since it began, at both ends of the step.
    ends: [f64; 2],
    /// The same if no bars had ever led it elsewhere.
    alone: [f64; 2],
    /// The cycles that go by in the step at its rate.
    way: f64,
    /// In hertz, at the end.
    hertz: f64,
}

impl SlowPhase {
    /// Goes on by the rate for a control step of so many seconds. If the bars say where it should be
    /// at the end, it comes closer to that, and is there after about two cycles. On the way it goes
    /// at most twice as fast, and never backwards, so that it does not stand out.
    pub(crate) fn begin(&mut self, hertz: Reading<f64>, seconds: f64, bars: Option<f64>) {
        /// So close, in cycles, nobody hears the last step.
        const THERE: f64 = 1e-4;

        let start = self.ends[1];
        self.way = f64::midpoint(hertz.before, hertz.now) * seconds;
        let mut end = start + self.way;
        if let Some(bars) = bars {
            let away = bars - end;
            let away = away - away.round();
            // It keeps its own count of the cycles. A random wave would leap with another one.
            end += if away.abs() < THERE {
                // For slow cycles that can be many times the way.
                math::clamp(away, -self.way, self.way)
            } else {
                // It is half a cycle at most, and this no more than twice the way.
                away * (1.0 - math::exp(-2.0 * self.way))
            };
        }
        self.ends = [start, end];
        self.alone = [self.alone[1], self.alone[1] + self.way];
        self.hertz = hertz.now;
    }

    /// Begins anew with a note that nothing came before, after a share of the control step: at the
    /// start of a cycle, or where the bars say.
    pub(crate) fn restart(&mut self, share: f64, bars: Option<f64>) {
        // Nothing of what came before may be left, as it differs if the core has left out a rest.
        let end = bars.unwrap_or(self.way * (1.0 - share));
        self.ends = [end - self.way, end];
        self.alone = self.ends;
    }

    /// The same through a part of the control step, from one share of it to another.
    pub(crate) fn part(&self, [from, to]: [f64; 2]) -> Self {
        Self {
            ends: [self.at(from), self.at(to)],
            alone: [self.alone_at(from), self.alone_at(to)],
            way: self.way * (to - from),
            hertz: self.hertz,
        }
    }

    /// How many cycles go by in the control step at its rate.
    pub(crate) fn way(&self) -> f64 {
        self.way
    }

    /// The phase after a share of the control step.
    pub(crate) fn at(&self, share: f64) -> f64 {
        self.ends[0] + (self.ends[1] - self.ends[0]) * share
    }

    /// The same for a voice that has let it start with its note, and so does not follow the bars.
    pub(crate) fn alone_at(&self, share: f64) -> f64 {
        self.alone[0] + (self.alone[1] - self.alone[0]) * share
    }

    /// The value of a wave at a phase, from -1 to 1. Its steps take about 2 ms, so that they do not
    /// click. `chance` is for the random one.
    pub(crate) fn value(&self, wave: SlowWave, phase: f64, chance: Chance) -> f64 {
        let step = math::clamp(LEAP * self.hertz, 1e-9, 0.25);
        let cycle = phase.floor();
        let place = phase - cycle;
        // From 0 to 1 at the start of the cycle.
        let begins = math::min(place / step, 1.0);
        match wave {
            SlowWave::Sine => math::sin(TAU * place),
            SlowWave::Triangle => 1.0 - 4.0 * ((place + 0.25).fract() - 0.5).abs(),
            SlowWave::Rise => rise(place, step),
            SlowWave::Fall => -rise(place, step),
            SlowWave::Square if place < 0.5 => 2.0 * begins - 1.0,
            SlowWave::Square => 1.0 - 2.0 * math::min((place - 0.5) / step, 1.0),
            SlowWave::Random => {
                let [before, now] = [cycle - 1.0, cycle].map(|cycle| level(chance, cycle));
                before + (now - before) * begins
            }
            SlowWave::Wander => wander(
                [-2.0, -1.0, 0.0, 1.0].map(|away| level(chance, cycle + away)),
                place,
            ),
        }
    }
}

/// Slow swings of many things, such as the parts of a sound, each at a pace of its own.
///
/// All of them follow from one phase. The paces differ by up to a factor of two and have no common
/// period, so the whole never repeats.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Swings(SlowPhase);

impl Swings {
    /// Goes on for a control step of so many seconds, in which a swing of medium pace takes so many
    /// seconds in its turn.
    pub(crate) fn begin(&mut self, time: Reading<f64>, seconds: f64) {
        self.0.begin(time.map(|time| 1.0 / time), seconds, None);
    }

    /// Begins anew with a note that nothing came before.
    pub(crate) fn restart(&mut self) {
        self.0.restart(0.0, None);
    }

    /// Where one of them is at the end of the control step, from -1 to 1. Chance says where each
    /// began.
    pub(crate) fn value(&self, member: usize, chance: Chance) -> f64 {
        let pace = pace(member);
        let begin = chance.of(member as u64).share();
        let phase = self.0.at(1.0) * pace + begin;
        self.0.value(SlowWave::Sine, phase, chance)
    }
}

/// How fast one of many swings goes against the medium pace.
fn pace(member: usize) -> f64 {
    /// Neighbours among its multiples lie as far apart within 1 as they can.
    const GOLDEN: f64 = 0.618_033_988_749_894_9;

    0.7 + 0.7 * (number(member) * GOLDEN).fract()
}

/// The swings of some things that belong together, such as the partials of a note.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Group<const COUNT: usize> {
    /// Against the medium pace, and where each one began in its cycle.
    paces: [f64; COUNT],
    begins: [f64; COUNT],
}

impl<const COUNT: usize> Group<COUNT> {
    /// Chance says where each one begins. Groups with other first numbers go at other paces.
    pub(crate) fn new(first: usize, chance: Chance) -> Self {
        Self {
            paces: std::array::from_fn(|member| pace(first + member)),
            begins: std::array::from_fn(|member| chance.of(member as u64).share()),
        }
    }

    /// Where they are at the end of the control step, from -1 to 1.
    pub(crate) fn values(&self, swings: &Swings) -> [f64; COUNT] {
        let phase = swings.0.at(1.0);
        std::array::from_fn(|member| cycle(phase * self.paces[member] + self.begins[member]))
    }
}

/// The gain of something that swells and fades with a swing from -1 to 1. Its mean power is 1.
pub(crate) fn swell(depth: f64, swing: f64) -> f64 {
    let middle = 1.0 - 0.5 * depth;
    let power = middle * middle + 0.125 * depth * depth;
    (middle + 0.5 * depth * swing) / power.sqrt()
}

/// The sine of a phase in cycles, to about a thousandth and without a corner. Several are computed side by
/// side.
#[inline]
pub(crate) fn cycle(phase: f64) -> f64 {
    let place = phase - (phase + 0.5).floor();
    // A parabola for each half, and a share of its square for the shape.
    let arch = place * (8.0 - 16.0 * place.abs());
    arch * (0.775 + 0.225 * arch.abs())
}

/// From -1 to 1, and back within the step at the end.
fn rise(place: f64, step: f64) -> f64 {
    let way = place / (1.0 - step);
    if way < 1.0 {
        2.0 * way - 1.0
    } else {
        2.0 * (1.0 - place) / step - 1.0
    }
}

/// From the second of these levels to the third one, without a corner at either, and never beyond
/// both. It passes a level at the pace of the ways before and after it, and rests for a moment only
/// where it turns.
fn wander([before, from, to, after]: [f64; 4], place: f64) -> f64 {
    let speed = |came: f64, goes: f64| {
        if came * goes > 0.0 {
            2.0 * came * goes / (came + goes)
        } else {
            0.0
        }
    };
    let way = to - from;
    let [leaves, arrives] = [speed(from - before, way), speed(way, after - to)];
    let second = 3.0 * way - 2.0 * leaves - arrives;
    let third = leaves + arrives - 2.0 * way;
    from + ((third * place + second) * place + leaves) * place
}

/// The level from -1 to 1 that belongs to a cycle.
fn level(chance: Chance, cycle: f64) -> f64 {
    // Two whole numbers are never the same bits.
    2.0 * chance.of(cycle.to_bits()).share() - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::whole;

    #[test]
    fn a_cycle_is_nearly_a_sine() {
        for step in -300..300 {
            let phase = f64::from(step) / 100.0;
            let wrong = cycle(phase) - math::sin(TAU * phase);
            assert!(wrong.abs() < 0.0012, "{wrong} at {phase}");
        }
    }

    /// Also where it has nearly arrived, and for cycles of which a control step is a tiny part.
    #[test]
    fn the_way_back_to_the_bars_is_never_backwards_nor_too_fast() {
        let seconds = 32.0 / 48_000.0;
        for hertz in [0.01, 0.03, 0.2, 5.0] {
            let rate = Reading {
                before: hertz,
                now: hertz,
            };
            let way = hertz * seconds;
            for away in [-0.3, -9e-5, -3e-5, -1e-9, 1e-9, 3e-5, 9e-5, 0.3] {
                let mut slow = SlowPhase::default();
                let mut bars = away;
                for _ in 0..whole(8.0 / way) {
                    bars += way;
                    let before = slow.at(1.0);
                    slow.begin(rate, seconds, Some(bars));
                    let went = slow.at(1.0) - before;
                    assert!(
                        (-1e-12..2.0 * way + 1e-12).contains(&went),
                        "{went} instead of {way}, {away} away"
                    );
                }
                let left = bars - slow.at(1.0);
                assert!((left - left.round()).abs() < 1e-9, "{left} of {away}");
            }
        }
    }

    /// They would swell as one, or meet again and again.
    #[test]
    fn the_members_of_a_group_drift_apart() {
        let mut swings = Swings::default();
        let group = Group::<17>::new(3, Chance::new(1));
        let one = |time| Reading {
            before: time,
            now: time,
        };
        let courses: Vec<_> = (0..400)
            .map(|_| {
                swings.begin(one(1.0), 0.05);
                group.values(&swings)
            })
            .collect();
        for member in 1..17 {
            let of = |a: usize, b: usize| courses.iter().map(|all| all[a] * all[b]).sum::<f64>();
            let together = of(0, member) / (of(0, 0) * of(member, member)).sqrt();
            assert!(together.abs() < 0.6, "{member}: {together}");
        }
    }
}

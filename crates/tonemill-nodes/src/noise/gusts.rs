//! How strong a wind or a surf is from moment to moment.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use tonemill_core::chance::Chance;
use tonemill_core::math;
use tonemill_core::parameter::Reading;

use crate::tools::{SlowPhase, SlowWave};

/// How many swells make a gust, and their paces, each 2.6 times as fast as the one before. The speed of real
/// wind has no pace of its own either: with each octave there is a third less power, down to a second or so.
const SWELLS: usize = 4;
const PACES: [f64; SWELLS] = [1.0, 2.6, 6.76, 17.576];
/// The levels of these swells, which together swing by about 1 around the middle.
const LEVELS: [f64; SWELLS] = [1.30, 0.945, 0.687, 0.50];
/// The first swell that the sides can have each for itself. Slower ones are heard on both.
const APART: usize = 2;
/// By how many seconds a gust reaches one side before the other at most, and the highs after the lows.
const TRAVEL: f64 = 0.8;
const LATER: f64 = 0.5;

/// What the chance of the gusts is for.
const SWELL: u64 = 0;
const SIDES: u64 = 10;
const FROM: u64 = 20;
const STRENGTH: u64 = 30;
const PLACE: u64 = 31;
const SETS: u64 = 32;
const BRIGHT: u64 = 33;
const SUDDEN: u64 = 40;

/// Where a wind or a surf is on its way. All of it follows from one phase and from chance.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Gusts {
    phase: SlowPhase,
    hertz: f64,
}

/// How strong it is, where 0 is usual, 2 a strong gust and -2 a lull.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Strength {
    /// On the left and on the right.
    pub(super) sides: [f64; 2],
    /// For the highs of both.
    pub(super) highs: f64,
}

impl Strength {
    /// The way there from another strength, as far as it goes in so many seconds. A wind or a surf by itself is
    /// slower than this limit, but a parameter that leaps would make it leap.
    pub(super) fn after(self, last: Self, seconds: f64) -> Self {
        const FASTEST: f64 = 40.0;

        let most = FASTEST * seconds;
        let go = |last: f64, now: f64| {
            if (now - last).abs() <= most {
                now
            } else {
                last + most.copysign(now - last)
            }
        };
        Self {
            sides: std::array::from_fn(|side| go(last.sides[side], self.sides[side])),
            highs: go(last.highs, self.highs),
        }
    }
}

/// What it is that blows or breaks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Kind {
    /// How far it goes in waves instead of gusts.
    pub(super) waves: f64,
    /// How much the sides differ, from 0, where it is everywhere at once.
    pub(super) apart: f64,
    /// How many of the gusts come at once.
    pub(super) sudden: f64,
}

impl Gusts {
    /// Goes on for a control step of so many seconds, with this time from one gust to the next.
    pub(super) fn begin(&mut self, time: Reading<f64>, seconds: f64) {
        self.hertz = 1.0 / time.now;
        self.phase.begin(time.map(|time| 1.0 / time), seconds, None);
    }

    /// The strength at the end of the control step.
    pub(super) fn strength(&self, chance: Chance, kind: Kind) -> Strength {
        let Kind {
            waves,
            apart,
            sudden,
        } = kind;
        let phase = self.phase.at(1.0);
        let from = self.wander(chance.of(FROM), 0.3 * phase);
        let ago = |seconds: f64| phase - seconds * self.hertz;
        let at = |phase: f64, side: Option<usize>, is_light: bool| {
            let gust = if waves < 1.0 {
                let gust = self.gust(chance, phase, side.map(|side| (side, apart)));
                math::max(gust, self.sudden(chance.of(SUDDEN), phase, sudden))
            } else {
                0.0
            };
            let wave = if waves > 0.0 {
                wave(chance, phase, is_light)
            } else {
                0.0
            };
            // Two that have nothing in common hardly move together, so a mixture is made as strong as each.
            let calm = 1.0 - waves;
            (gust * calm + wave * waves) / (calm * calm + waves * waves).sqrt()
        };
        let travel = 0.5 * TRAVEL * apart * from;
        let left = at(ago(TRAVEL + travel), Some(0), false);
        Strength {
            sides: [
                left,
                if apart > 0.0 {
                    at(ago(TRAVEL - travel), Some(1), false)
                } else {
                    left
                },
            ],
            highs: at(ago(TRAVEL + LATER), None, true),
        }
    }

    /// How strong a wind is at a phase, for one side and how much it differs, or for both.
    fn gust(&self, chance: Chance, phase: f64, side: Option<(usize, f64)>) -> f64 {
        let swells = LEVELS.iter().zip(PACES).enumerate();
        let swells = swells.map(|(swell, (level, pace))| {
            let phase = phase * pace;
            let name = swell as u64;
            let common = self.wander(chance.of(SWELL + name), phase);
            let Some((side, apart)) = side.filter(|_| swell >= APART) else {
                return level * common;
            };
            let own = self.wander(chance.of(SIDES + name).of(side as u64), phase);
            let turn = FRAC_PI_2 * apart;
            level * (common * math::cos(turn) + own * math::sin(turn))
        });
        swells.sum()
    }

    /// How strong the last gust is that came at once, if so many of them do.
    fn sudden(&self, chance: Chance, phase: f64, share: f64) -> f64 {
        /// How long one takes to come in seconds, and how fast it fades.
        const RISES: f64 = 1.2;
        const FADES: f64 = 3.0;
        /// No gust is as weak, so it is never heard.
        const NOTHING: f64 = -4.0;

        if share <= 0.0 {
            return f64::NEG_INFINITY;
        }
        let number = phase.floor();
        let rises = RISES * self.hertz;
        // The one before may still be louder than the present one, which has only begun.
        let gusts = [number - 1.0, number].map(|number| {
            let own = chance.of(number.to_bits());
            let since = phase - number - 0.5 * own.of(PLACE).share();
            // One whose turn has just come is weak, so that nothing leaps while the share moves.
            let comes = math::clamp(8.0 * (share - 0.875 * own.of(SUDDEN).share()), 0.0, 1.0);
            let crest = 1.2 + 1.2 * own.of(STRENGTH).share();
            let rise = 0.5 - 0.5 * math::cos(PI * math::clamp(since / rises, 0.0, 1.0));
            let left = math::exp(-FADES * math::max(since - rises, 0.0));
            NOTHING + (crest - NOTHING) * rise * left * comes
        });
        math::max(gusts[0], gusts[1])
    }

    fn wander(&self, chance: Chance, phase: f64) -> f64 {
        self.phase.value(SlowWave::Wander, phase, chance)
    }
}

/// How strong a surf is at a phase, in which a wave breaks with about each whole number, or how bright.
fn wave(chance: Chance, phase: f64, is_light: bool) -> f64 {
    /// The share of the time to the next wave in which one builds up and breaks, and how fast it fades.
    const RISES: f64 = 0.22;
    const FADES: f64 = 2.2;

    // Two surfs begin at places of their own.
    let phase = phase + 133.0 * chance.of(SETS).share();
    let number = phase.floor();
    // The last one may still be louder than the present one, which has only begun.
    let waves = [number - 1.0, number, number + 1.0].map(|number| {
        let own = chance.of(number.to_bits());
        let late = 0.3 * (own.of(PLACE).share() - 0.5);
        let since = phase - number - late;
        if since < 0.0 {
            return -2.0;
        }
        // Waves come in sets of about seven, and no two sets are alike.
        let set = number / 7.0 + 0.35 * math::sin(TAU * number / 19.0);
        let height = 0.4 * math::sin(TAU * set) + 0.9 * (own.of(STRENGTH).share() - 0.5);
        let crest = 1.6 + height;
        let rise = 0.5 - 0.5 * math::cos(PI * math::min(since / RISES, 1.0));
        let left = math::exp(-FADES * math::max(since - RISES, 0.0));
        // Some waves break much brighter than the others, and are soon as dark as those.
        let bright = if is_light {
            let bright = own.of(BRIGHT).share();
            (2.8 * bright * bright - 0.2) * rise * left * left
        } else {
            0.0
        };
        -2.0 + (crest + 2.0) * rise * left + bright
    });
    waves.into_iter().fold(-2.0, math::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not even where one wave begins before the last one has run out, or at the shortest time.
    #[test]
    fn nothing_leaps_by_itself() {
        /// That of a usual control step.
        const SECONDS: f64 = 32.0 / 48_000.0;

        let time = Reading {
            before: 2.0,
            now: 2.0,
        };
        for [waves, sudden] in [[0.0, 0.0], [0.0, 1.0], [0.5, 0.5], [1.0, 0.0]] {
            let kind = Kind {
                waves,
                apart: 1.0,
                sudden,
            };
            let mut gusts = Gusts::default();
            let mut last = None;
            for _ in 0..300_000 {
                gusts.begin(time, SECONDS);
                let Strength { sides, highs } = gusts.strength(Chance::new(7), kind);
                let now = [sides[0], sides[1], highs];
                let moves = last.replace(now).unwrap_or(now).into_iter().zip(now);
                for (last, now) in moves {
                    assert!((now - last).abs() < 0.03, "{kind:?}: {last}, {now}");
                }
            }
        }
    }
}

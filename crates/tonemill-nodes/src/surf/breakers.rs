//! The waves of a surf: when each piece of one breaks, how far away it is, and how it sounds.

use std::f64::consts::{FRAC_PI_2, LN_10};

use tonemill_core::chance::Chance;
use tonemill_core::math;
use tonemill_core::parameter::Reading;

use super::bands::{BANDS, Powers, middles};
use crate::tools::{ShoreWave, SlowPhase, SlowWave, number, whole};

/// The shortest time from one wave to the next, in seconds.
pub(super) const SHORTEST: f64 = 4.0;
/// How many waves are remembered. The first of them has faded before its place is needed again, as a test
/// shows.
const WAVES: usize = 6;
/// A wave does not break everywhere at once, but in so many pieces, one after the other.
const PIECES: usize = 7;
/// The parts of the sound of each piece: the boom, the roar and the spray. After them come those of the wash,
/// which runs up the beach and drains.
const PARTS: usize = 3 * PIECES + 2;

/// How far the exponent of a power goes when it falls by one decibel.
const DECIBEL: f64 = LN_10 / 10.0;
/// How far the exponent of a power falls until nobody hears it any more: by 50 dB.
const FAINT: f64 = 11.5;
/// Air, spray and sand take the highs from what is further away: at one metre, a simple high cut would lie at
/// so many hertz.
const DULL: f64 = 126_000.0;
/// The level of the surf in the distance, beside waves whose crests are at about 0.3.
const FAR: f64 = 0.05;

/// What the chance of the surf is for.
const TIMES: u64 = 0;
const DISTANCE: u64 = 1;
/// Those of one wave.
const COMES: u64 = 0;
const ENDS: u64 = 1;
const SIDES: u64 = 3;
const DRAINS: u64 = 5;
const PIECE: u64 = 100;

/// What the waves that begin are like.
#[derive(Debug, Clone, Copy)]
pub(super) struct Kind {
    /// From 0 to 1.
    pub(super) size: f64,
    /// How many seconds a wave takes to break from its first piece to its last one.
    pub(super) crash: f64,
    /// In metres, in the middle.
    pub(super) distance: f64,
    /// How far each wave comes closer or goes away while it breaks, from 0 to 1.
    pub(super) movement: f64,
    /// How far each wave goes from one side to the other, from 0 to 1.
    pub(super) sideways: f64,
    /// The gain of the wash.
    pub(super) wash: f64,
}

/// All waves on their way.
#[derive(Debug, Clone)]
pub(super) struct Breakers {
    /// The middle of each band, in hertz.
    middles: [f64; BANDS],
    phase: SlowPhase,
    waves: [Breaker; WAVES],
    /// Of the surf in the distance, and its power in each hertz.
    far: SlowPhase,
    steady: [f64; BANDS],
}

/// One wave that breaks.
#[derive(Debug, Default, Clone, Copy)]
struct Breaker {
    /// Its number among the waves. None before the first one has come.
    number: Option<f64>,
    /// How many seconds ago it came.
    age: f64,
    parts: [Part; PARTS],
}

/// A part of the sound of a wave: noise that swells and fades.
#[derive(Debug, Default, Clone, Copy)]
struct Part {
    /// In seconds, from when the wave came.
    starts: f64,
    rises: f64,
    /// How fast its power fades, by the exponent for a second.
    fades: f64,
    /// Its power in each hertz at its crest.
    powers: [f64; BANDS],
    /// How much of it comes straight from its place. The rest comes from everywhere.
    direct: f64,
    /// Where it is, from -1 on the left to 1 on the right.
    side: f64,
}

/// Noise that is even within two frequencies in hertz, by the same power in each octave, and falls by 12 dB
/// with each octave beyond.
#[derive(Debug, Clone, Copy)]
struct Colour {
    low: f64,
    high: f64,
}

/// From -1 to 1.
fn swing(chance: Chance) -> f64 {
    2.0 * chance.share() - 1.0
}

/// From one number to another.
fn between(chance: Chance, low: f64, high: f64) -> f64 {
    low + (high - low) * chance.share()
}

impl Colour {
    /// The power in each hertz at these frequencies, for a mean power of 1 in all.
    fn powers(self, middles: &[f64; BANDS]) -> [f64; BANDS] {
        let fourth = |share: f64| (share * share) * (share * share);
        let octaves = math::ln(self.high / self.low) / (1.0 - fourth(self.low / self.high));
        middles.map(|hertz| {
            let edges = (1.0 + fourth(self.low / hertz)) * (1.0 + fourth(hertz / self.high));
            1.0 / (octaves * hertz * edges)
        })
    }
}

impl Part {
    /// The share of its power that is heard now.
    fn strength(&self, age: f64) -> f64 {
        let since = age - self.starts;
        if since <= 0.0 {
            return 0.0;
        }
        if since < self.rises {
            let rise = math::sin(FRAC_PI_2 * since / self.rises);
            return (rise * rise) * (rise * rise);
        }
        let faded = self.fades * (since - self.rises);
        if faded > FAINT {
            0.0
        } else {
            math::exp(-faded)
        }
    }
}

/// What the waves of one kind have in common, and one of them its own.
struct Making<'a> {
    kind: &'a Kind,
    /// The middle of each band, in hertz.
    middles: &'a [f64; BANDS],
    chance: Chance,
    /// From about 0.5 to 0.95.
    height: f64,
    /// How large the waves are, against the usual ones, and how much longer everything takes.
    large: f64,
    slow: f64,
}

impl Breaker {
    /// A wave that came so many seconds ago.
    fn new(wave: &ShoreWave, age: f64, kind: &Kind, middles: &[f64; BANDS]) -> Self {
        // At both ends of the range, waves are half and twice as large as usual.
        let large = math::exp2(2.0 * kind.size - 1.0);
        let making = Making {
            kind,
            middles,
            chance: wave.chance,
            height: 0.715 + 0.27 * wave.height(),
            large,
            slow: large.sqrt(),
        };
        let mut parts = [Part::default(); PARTS];
        let (crash, wash) = parts.split_at_mut(3 * PIECES);
        making.crash(crash);
        making.wash(wash);
        Self {
            number: Some(wave.number),
            age,
            parts,
        }
    }
}

impl Making<'_> {
    /// The boom, the roar and the spray of each piece.
    fn crash(&self, parts: &mut [Part]) {
        let Kind {
            crash,
            distance,
            movement,
            sideways,
            ..
        } = *self.kind;
        let (chance, height, large, slow) = (self.chance, self.height, self.large, self.slow);

        // At the full movement, the far end is up to four times as far away as the near one.
        let reach = math::exp2(movement);
        let ends = chance.of(ENDS);
        let near = distance / reach * between(ends.of(0), 1.0, 1.0 + 0.25 * movement);
        let far = distance * reach * between(ends.of(1), 1.0 - 0.15 * movement, 1.0);
        let comes = chance.of(COMES).share() < 0.5;
        let way = if comes { [far, near] } else { [near, far] };
        let side = chance.of(SIDES);
        let goes = if side.of(0).share() < 0.5 {
            sideways
        } else {
            -sideways
        };
        let sides = [
            -goes * between(side.of(1), 0.5, 1.0),
            goes * between(side.of(2), 0.5, 1.0),
        ];
        let at = |[from, to]: [f64; 2], place: f64| from + (to - from) * place;

        let place = |piece: usize| {
            let late = 0.3 * swing(chance.of(PIECE + piece as u64).of(0));
            (number(piece) + late) / number(PIECES - 1)
        };
        // These levels were found by ear. Large waves would be louder by their boom.
        let usual = 0.784 * math::powf(large, -0.35) * height;
        let shares = [
            0.121 * math::powf(height, 0.6) * math::powf(large, 0.7),
            0.186,
            0.0714 * math::powf(large, -0.6),
        ];
        // A piece fades by no more than 6 dB until the next one comes. Otherwise a long crash of small waves would
        // fall apart.
        let fastest = 6.0 * number(PIECES - 1) / crash;
        let first = place(0);
        for (piece, parts) in parts.chunks_exact_mut(3).enumerate() {
            let own = chance.of(PIECE + piece as u64);
            let place = math::clamp(place(piece) - first, 0.0, 1.0);
            let metres = at(way, place);
            // The first one is softer and slower, so that no wave comes out of nothing.
            let (soft, late) = if piece == 0 { (0.8, 1.35) } else { (1.0, 1.0) };
            let rises = between(own.of(1), 0.2, 0.34) * late * slow;
            let fades = math::min(between(own.of(2), 12.0, 15.0) / slow, fastest) * DECIBEL;
            let level = usual * soft * math::exp(0.5 * swing(own.of(3))) * distance / metres;
            let shifts = [4, 5, 6].map(|part| math::exp(0.3 * swing(own.of(part))));
            let colours = [
                [50.0, 210.0].map(|hertz| hertz * shifts[0] / slow),
                [200.0, 700.0 + 900.0 * height].map(|hertz| hertz * shifts[1] / slow),
                [1_300.0 * shifts[2], 6_500.0],
            ];
            for (which, (part, [low, high])) in parts.iter_mut().zip(colours).enumerate() {
                // The higher a part is, the later it comes and the longer it lasts.
                let (after, longer, slower) =
                    [(0.02, 1.0, 1.0), (0.05, 1.2, 0.75), (0.12, 1.5, 0.6)][which];
                let level = level * shares[which];
                *part = Part {
                    starts: crash * place + after,
                    rises: rises * longer,
                    fades: fades * slower,
                    powers: self.heard(Colour { low, high }, level * level, metres),
                    direct: math::clamp(1.0 - metres / 100.0, 0.15, 0.9),
                    side: at(sides, place),
                };
            }
        }
    }

    /// The water that runs up the beach, closer than where the wave broke, and then drains.
    fn wash(&self, parts: &mut [Part]) {
        let Kind {
            crash,
            distance,
            wash,
            ..
        } = *self.kind;
        let drains = between(self.chance.of(DRAINS), 3.0, 3.6);
        let runs = 0.6 * crash + 0.7;
        let sounds = [
            (0.02, 1.3, 0.055, [1_300.0, 6_500.0]),
            (drains, 1.9, 0.022, [2_500.0, 9_000.0]),
        ];
        for (part, (after, rises, level, [low, high])) in parts.iter_mut().zip(sounds) {
            let level = level * self.height * wash;
            *part = Part {
                starts: runs + after,
                rises,
                fades: 4.0 * DECIBEL,
                powers: self.heard(Colour { low, high }, level * level, 0.5 * distance),
                direct: 0.0,
                side: 0.0,
            };
        }
    }

    /// Noise of a power from so many metres away, in each hertz.
    fn heard(&self, colour: Colour, power: f64, metres: f64) -> [f64; BANDS] {
        let powers = colour.powers(self.middles);
        std::array::from_fn(|band| {
            let dull = self.middles[band] * metres / DULL;
            power * powers[band] / (1.0 + dull * dull)
        })
    }
}

/// The power in each hertz of the surf in the distance, which has lost its highs, for a mean power of 1.
fn far_away(middles: &[f64; BANDS]) -> [f64; BANDS] {
    const LOW: f64 = 60.0;
    const HIGH: f64 = 1_600.0;

    let octaves = math::ln(HIGH / LOW);
    middles.map(|hertz| {
        let [low, high] = [LOW / hertz, hertz / HIGH].map(|share| share * share);
        1.0 / (octaves * hertz * (1.0 + low * low) * (1.0 + high))
    })
}

impl Breakers {
    pub(super) fn new() -> Self {
        let middles = middles();
        Self {
            middles,
            phase: SlowPhase::default(),
            waves: [Breaker::default(); WAVES],
            far: SlowPhase::default(),
            steady: far_away(&middles),
        }
    }

    /// Goes on for a control step of so many seconds, with this time from one wave to the next. The waves
    /// that come in it are of the kind that `kind` says.
    pub(super) fn begin(
        &mut self,
        chance: Chance,
        time: Reading<f64>,
        seconds: f64,
        kind: impl Fn() -> Kind,
    ) {
        /// How long the surf in the distance takes to get louder or softer, in seconds.
        const FAR_TIME: f64 = 5.0;

        for wave in &mut self.waves {
            wave.age += seconds;
        }
        self.phase.begin(time.map(|time| 1.0 / time), seconds, None);
        let still = Reading {
            before: 1.0 / FAR_TIME,
            now: 1.0 / FAR_TIME,
        };
        self.far.begin(still, seconds, None);
        for wave in ShoreWave::around(chance.of(TIMES), self.phase.at(1.0)) {
            if wave.since < 0.0 {
                continue;
            }
            let place = wave.number.rem_euclid(number(WAVES));
            let place = &mut self.waves[whole(place)];
            if place.number != Some(wave.number) {
                // At the start, waves are on their way already.
                *place = Breaker::new(&wave, wave.since * time.now, &kind(), &self.middles);
            }
        }
    }

    /// What is heard at the end of the control step, with a gain for the surf in the distance.
    pub(super) fn powers(&self, chance: Chance, far: f64) -> Powers {
        let moves = self
            .far
            .value(SlowWave::Wander, self.far.at(1.0), chance.of(DISTANCE));
        let level = far * FAR * math::db_to_gain(2.0 * moves);
        let mut powers = Powers::default();
        let steady = self.steady.map(|power| power * level * level);
        powers.sides = [steady; 2];
        powers.apart = steady.map(|power| 0.5 * power);
        for wave in &self.waves {
            for part in &wave.parts {
                let strength = part.strength(wave.age);
                if strength == 0.0 {
                    continue;
                }
                let sides =
                    [-part.side, part.side].map(|side| strength * (1.0 + part.direct * side));
                let apart = 0.5 * strength * (1.0 - part.direct);
                for (band, power) in part.powers.iter().enumerate() {
                    powers.sides[0][band] += sides[0] * power;
                    powers.sides[1][band] += sides[1] * power;
                    powers.apart[band] += apart * power;
                }
            }
        }
        powers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: Kind = Kind {
        size: 0.5,
        crash: 2.0,
        distance: 28.0,
        movement: 1.0,
        sideways: 0.0,
        wash: 1.0,
    };

    /// The same wave of a thousand surfs.
    fn waves(kind: Kind) -> impl Iterator<Item = [Part; PARTS]> {
        let middles = middles();
        (0..1_000).map(move |seed| {
            let [wave, ..] = ShoreWave::around(Chance::new(seed), 0.0);
            Breaker::new(&wave, 0.0, &kind, &middles).parts
        })
    }

    fn sum(part: &Part) -> f64 {
        part.powers.iter().sum()
    }

    fn mean(values: impl Iterator<Item = f64>) -> f64 {
        let values: Vec<_> = values.collect();
        values.iter().sum::<f64>() / number(values.len())
    }

    /// Else a wave would be cut off, by itself or by the one that takes its place.
    #[test]
    fn every_wave_has_faded_before_its_place_is_needed_again() {
        let shortest = (number(WAVES) - 0.3) * SHORTEST;
        for size in [0.0, 1.0] {
            let kind = Kind {
                size,
                crash: 3.0,
                ..USUAL
            };
            for part in waves(kind).flatten() {
                let strengths = (0..).map(|step| part.strength(0.01 * number(step)));
                let after = part.starts + part.rises;
                let heard = strengths.skip(whole(100.0 * after) + 1);
                let heard: Vec<_> = heard.take_while(|strength| *strength > 0.0).collect();
                assert!(heard[0] > 0.9 && heard[heard.len() - 1] < 2e-5, "{part:?}");
                assert_eq!(part.strength(shortest), 0.0, "{size}: {part:?}");
            }
        }
    }

    #[test]
    fn pieces_come_one_after_the_other_and_never_evenly() {
        for parts in waves(USUAL) {
            let starts: Vec<_> = parts
                .chunks(3)
                .take(PIECES)
                .map(|piece| piece[0].starts)
                .collect();
            let ways: Vec<_> = starts.windows(2).map(|two| two[1] - two[0]).collect();
            assert!(ways.iter().all(|way| *way > 0.05), "{starts:?}");
            let longest = ways.iter().copied().fold(0.0, math::max);
            let shortest = ways.iter().copied().fold(1.0, math::min);
            assert!(longest > shortest + 0.03, "{starts:?}");
            assert!((1.5..2.1).contains(&starts[PIECES - 1]), "{starts:?}");
            for piece in parts.chunks(3).take(PIECES) {
                assert!(piece.iter().all(|part| sum(part) > 0.0), "{piece:?}");
                // The boom, then the roar, then the spray.
                let is_later = |one: &Part, other: &Part| {
                    other.starts + other.rises > one.starts + one.rises && other.fades < one.fades
                };
                assert!(is_later(&piece[0], &piece[1]) && is_later(&piece[1], &piece[2]));
            }
        }
        let rises = |piece: usize| mean(waves(USUAL).map(|parts| parts[3 * piece].rises));
        assert!(rises(0) > 1.2 * rises(1));
    }

    /// Two thirds of the pieces come before the wash, and it drains long after it has come.
    #[test]
    fn the_wash_follows_the_crash_and_then_drains() {
        for crash in [0.5, 3.0] {
            for parts in waves(Kind { crash, ..USUAL }) {
                let [runs, drains] = [&parts[PARTS - 2], &parts[PARTS - 1]];
                assert!(runs.starts > 0.6 * crash && drains.starts > runs.starts + 2.5);
                assert!(sum(drains) > 0.05 * sum(runs) && sum(drains) < sum(runs));
            }
        }
        let high = waves(USUAL).map(|parts| sum(&parts[PARTS - 2]));
        let (low, high) = high.fold((1.0, 0.0), |(low, high), one| {
            (math::min(low, one), math::max(high, one))
        });
        assert!(high > 2.0 * low, "all waves are equally high");
    }

    #[test]
    fn what_comes_closer_gets_louder_and_brighter_and_has_more_of_a_place() {
        let mut ways = [0.0; 2].map(|_| Vec::new());
        for parts in waves(USUAL) {
            let [first, last] = [0, PIECES - 1].map(|piece| &parts[3 * piece..][..3]);
            let comes = last[0].direct > first[0].direct;
            let (far, near) = if comes { (first, last) } else { (last, first) };
            assert!(near[0].direct > far[0].direct + 0.2);
            // Of the roar, whose colour is the same but for the distance and some chance.
            let bright = |piece: &[Part]| piece[2].powers[BANDS - 1] / sum(&piece[2]);
            ways[usize::from(comes)]
                .push([sum(&near[1]) / sum(&far[1]), bright(near) / bright(far)]);
        }
        for ways in &ways {
            assert!((400..600).contains(&ways.len()), "{}", ways.len());
            let [louder, brighter] = [0, 1].map(|which| mean(ways.iter().map(|way| way[which])));
            assert!(louder > 5.0, "{louder}");
            assert!(brighter > 1.3, "{brighter}");
        }
    }

    #[test]
    fn the_boom_of_large_waves_is_deeper() {
        let lowest = |size| {
            let share = |part: &Part| (part.powers[0] + part.powers[1]) / sum(part);
            mean(waves(Kind { size, ..USUAL }).map(|parts| share(&parts[3])))
        };
        let [small, usual, large] = [0.0, 0.5, 1.0].map(lowest);
        assert!(
            usual > small + 0.02 && large > usual + 0.02,
            "{small}, {usual}, {large}"
        );
    }
}

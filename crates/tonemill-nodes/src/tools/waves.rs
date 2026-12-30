//! When waves come to a shore, and how high they are.

use std::f64::consts::TAU;

use tonemill_core::chance::Chance;
use tonemill_core::math;

/// What the chance of a wave is for.
const STRENGTH: u64 = 30;
const PLACE: u64 = 31;
/// The same for all waves together.
const SETS: u64 = 32;

/// A wave that comes to a shore.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShoreWave {
    /// Its place among all waves, which are counted by whole numbers.
    pub(crate) number: f64,
    /// What chance says of this wave alone. The names 30 and 31 are taken.
    pub(crate) chance: Chance,
    /// How long ago it came, where 1 is the usual time from one wave to the next. Below 0 it has not come yet.
    pub(crate) since: f64,
}

impl ShoreWave {
    /// The three waves around a phase, in which one comes with about each whole number. An older one than
    /// these came at least 1.85 ago.
    pub(crate) fn around(chance: Chance, phase: f64) -> [Self; 3] {
        // Two surfs begin at places of their own.
        let phase = phase + 133.0 * chance.of(SETS).share();
        let number = phase.floor();
        [number - 1.0, number, number + 1.0].map(|number| {
            let own = chance.of(number.to_bits());
            let late = 0.3 * (own.of(PLACE).share() - 0.5);
            Self {
                number,
                chance: own,
                since: phase - number - late,
            }
        })
    }

    /// How high it is, from -0.85 to 0.85 around the usual height.
    pub(crate) fn height(&self) -> f64 {
        // Waves come in sets of about seven, and no two sets are alike.
        let set = self.number / 7.0 + 0.35 * math::sin(TAU * self.number / 19.0);
        0.4 * math::sin(TAU * set) + 0.9 * (self.chance.of(STRENGTH).share() - 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_come_in_uneven_sets_of_about_seven() {
        // The mean over many surfs, in which each wave has a chance of its own, leaves what the sets do. They
        // repeat after 133 waves.
        let heights: Vec<f64> = (0..133)
            .map(|wave| {
                let wave = f64::from(wave);
                let heights = (0..1_000).map(|seed| {
                    let chance = Chance::new(seed).of(wave.to_bits());
                    let (number, since) = (wave, 0.0);
                    ShoreWave {
                        number,
                        chance,
                        since,
                    }
                    .height()
                });
                heights.sum::<f64>() / 1_000.0
            })
            .collect();
        let begins = heights.windows(2).enumerate();
        let begins = begins.filter(|(_, two)| two[0] < 0.0 && two[1] >= 0.0);
        let begins: Vec<_> = begins.map(|(wave, _)| wave).collect();
        assert!((17..=20).contains(&begins.len()), "{begins:?}");
        let lengths = begins.windows(2).map(|two| two[1] - two[0]);
        let [shortest, longest] = [lengths.clone().min(), lengths.max()].map(Option::unwrap);
        assert!(shortest <= 5 && longest >= 9, "{begins:?}");
        // And chance makes neighbours differ, beside the sets.
        let own = |seed| ShoreWave::around(Chance::new(seed), 0.0).map(|wave| wave.height());
        let differ = (0..1_000).map(|seed| {
            let [one, next, _] = own(seed);
            (one - next).abs()
        });
        assert!(differ.sum::<f64>() / 1_000.0 > 0.2);
    }

    #[test]
    fn two_surfs_begin_at_places_of_their_own() {
        let begins = (0..100).map(|seed| ShoreWave::around(Chance::new(seed), 0.0)[0].number);
        let begins: std::collections::BTreeSet<_> =
            begins.map(|begin| format!("{begin}")).collect();
        assert!(begins.len() > 40, "{}", begins.len());
    }
}

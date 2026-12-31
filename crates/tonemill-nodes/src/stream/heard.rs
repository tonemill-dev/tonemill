//! What is heard of the water without a graph around it, and how loud each part of it is by itself.

use std::ops::Range;

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, SampleRate, math};

use super::bubbles::Bubbles;
use super::kind::{self, Kind, Wishes};
use super::moment::Moment;
use super::places::Places;
use crate::tools::{Band, Filter, FilterKind, MovingBand, number};

pub(super) const HZ: u32 = 48_000;
pub(super) const STEP: usize = 32;

/// Left and right from one control step up to another, for somebody who begins to listen there.
pub(super) fn heard(chance: Chance, kind: &Kind, steps: Range<usize>) -> [Vec<f64>; 2] {
    let rate = SampleRate::new(HZ).expect("a valid rate");
    let step = ControlStep::for_rate(rate);
    let (mut places, mut bubbles) = (Places::new(), Bubbles::new(rate, step));
    let mut sides = [0, 1].map(|_| vec![0.0; steps.len() * STEP]);
    let [left, right] = &mut sides;
    let parts = left.chunks_mut(STEP).zip(right.chunks_mut(STEP));
    for (number, (left, right)) in steps.zip(parts) {
        let sample = (number * STEP) as u64;
        let moment = Moment::new(sample, STEP, f64::from(HZ));
        bubbles.begin_step();
        places.begin(chance, &moment, kind, &mut bubbles);
        bubbles.add_to(0, [left, right]);
    }
    sides
}

/// The power of both sides as the ear counts it, by ITU-R BS.1770. That of a sine of 1 kHz at full scale is 1.
fn power(sides: &[Vec<f64>; 2]) -> f64 {
    let rate = SampleRate::new(HZ).expect("a valid rate");
    let step = ControlStep::for_rate(rate);
    let bands = [
        (FilterKind::HighShelf, 1_682.0, 0.71, 4.0),
        (FilterKind::LowCut, 38.0, 0.5, 0.0),
    ];
    let mut sides = sides.clone();
    for (kind, hertz, q, gain) in bands {
        let band = MovingBand::new(
            Band {
                kind,
                hertz,
                q,
                gain,
            },
            rate,
            step,
        );
        let mut filter = Filter::new(2);
        let [left, right] = &mut sides;
        for (left, right) in left.chunks_mut(STEP).zip(right.chunks_mut(STEP)) {
            filter.process(band.line(), 0, [left, right]);
        }
    }
    let mean = |side: &Vec<f64>| side.iter().map(|one| one * one).sum::<f64>() / number(side.len());
    math::exp(kind::exponent(2.0 * -0.691)) * sides.iter().map(mean).sum::<f64>()
}

/// The factors with which the sum of some numbers comes closest to another one, over many rows of them.
fn fit<const COUNT: usize>(rows: &[([f64; COUNT], f64)]) -> [f64; COUNT] {
    let mut sums = [[0.0; COUNT]; COUNT];
    let mut found = [0.0; COUNT];
    for (row, wanted) in rows {
        for (one, value) in row.iter().enumerate() {
            found[one] += value * wanted;
            for (sum, other) in sums[one].iter_mut().zip(row) {
                *sum += value * other;
            }
        }
    }
    // Takes each factor out of all other rows.
    for one in 0..COUNT {
        let (own, own_found) = (sums[one], found[one]);
        for other in (0..COUNT).filter(|other| *other != one) {
            let share = sums[other][one] / own[one];
            for (sum, own) in sums[other].iter_mut().zip(own) {
                *sum -= share * own;
            }
            found[other] -= share * own_found;
        }
    }
    std::array::from_fn(|one| found[one] / sums[one][one])
}

/// All kinds of water that are measured, each with its size against the middle.
fn kinds() -> Vec<(f64, Kind)> {
    let mut kinds = Vec::new();
    for flow in [0.0, 0.43, 1.0] {
        for size in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for calm in [0.0, 0.5, 1.0] {
                for speed in [0.2, 0.7, 2.0] {
                    let wishes = Wishes {
                        flow,
                        size,
                        calm,
                        speed,
                        sparkle: 0.0,
                        width: 0.4,
                        trickle: 1.0,
                    };
                    kinds.push((size - 0.5, Kind::new(&wishes)));
                }
            }
        }
    }
    kinds
}

/// Finds the numbers in `kind.rs` that say how loud each part of the water is, and compares them.
///
/// Whoever changes a number of `kind.rs`, `gulp.rs`, `places.rs` or `bubbles.rs` that makes a part
/// louder or softer runs it, and copies what it prints:
///
/// ```sh
/// cargo test --release -p tonemill-nodes --lib stream::heard -- --ignored
/// ```
///
/// How far the loudest bubbles are held back depends on the gain, which follows from these numbers. So where they move
/// far, a second round finds them better.
#[test]
#[ignore = "it takes minutes, and matters only to whoever changes the water"]
fn the_loudness_of_each_part_is_known() {
    const SECONDS: usize = 240;

    let sound = |kind: &Kind| heard(Chance::new(1), kind, 0..SECONDS * HZ as usize / STEP);
    // What makes the difference between two waters.
    let part = |with: &Kind, without: &Kind| {
        let [mut with, without] = [with, without].map(sound);
        for (with, without) in with.iter_mut().flatten().zip(without.iter().flatten()) {
            *with -= without;
        }
        with
    };
    let square = |level: f64| math::ln(level * level);
    let (mut gulps, mut tiny) = (vec![], vec![]);
    for (size, kind) in kinds() {
        let only_tiny = Kind { gulps: 0.0, ..kind };
        let heard = |sound: [Vec<f64>; 2]| math::ln(power(&sound)) - square(kind.gain);
        let often = math::ln(kind.gulps * kind.places);
        let pace = math::ln(kind.pace);

        let of_gulps = heard(part(&kind, &only_tiny)) - often;
        gulps.push(([1.0, size, pace, pace * size], of_gulps));
        let of_tiny = heard(sound(&only_tiny)) - square(kind.trickle) - kind.swings();
        tiny.push(([1.0, size, size * size], of_tiny));
    }
    let [middle, slope, by_speed, by_both] = fit(&gulps);
    let checks: [(&str, &[f64], &[f64]); 3] = [
        ("HEARD_OF_GULPS", &[middle, slope], &kind::HEARD_OF_GULPS),
        ("HEARD_OF_TINY", &fit(&tiny), &kind::HEARD_OF_TINY),
        (
            "HEARD_OF_SPEED",
            &[by_speed, by_both],
            &kind::HEARD_OF_SPEED,
        ),
    ];
    let away = checks
        .iter()
        .flat_map(|(_, found, known)| found.iter().zip(*known));
    let is_known = away
        .into_iter()
        .all(|(found, known)| (found - known).abs() < 0.05);
    let lines = checks.map(|(name, found, _)| format!("{name}: {found:.3?}\n"));
    assert!(is_known, "these are the numbers:\n{}", lines.concat());
}

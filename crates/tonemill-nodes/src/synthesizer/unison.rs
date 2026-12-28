//! The copies of an oscillator that sound in unison: how far apart they are in pitch, and between left
//! and right.

use tonemill_core::math;
use tonemill_core::unit::Plain;

use super::moment::Oscillator;
use crate::basic::pan::Law;
use crate::tools::number;

/// Copies of an oscillator in unison, at most.
pub(super) const UNISON: usize = 9;

/// How the copies of one oscillator in unison lie beside each other at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Unison {
    of: (usize, f64, f64),
    /// By how much each one is higher than the note.
    pub(super) ratios: [f64; UNISON],
    /// How loud it is on the left and on the right.
    pub(super) sides: [[f64; 2]; UNISON],
}

impl Unison {
    pub(super) fn new(count: usize, detune: f64, spread: f64) -> Self {
        let gain = 1.0 / number(count).sqrt();
        let mut unison = Self {
            of: (count, detune, spread),
            ratios: [1.0; UNISON],
            sides: [[gain; 2]; UNISON],
        };
        if count == 1 {
            return unison;
        }
        let places = unison.ratios.iter_mut().zip(&mut unison.sides);
        for (copy, (ratio, sides)) in places.enumerate().take(count) {
            let place = 2.0 * number(copy) / number(count - 1) - 1.0;
            // With equal distances, all of them would beat together.
            let bend = if place < 0.0 { 0.25 } else { 0.15 };
            let distance = place * (1.0 - bend * (1.0 - place.abs()));
            *ratio = math::semitones_to_ratio(detune * distance);
            // The outermost ones are at the sides, and one after the other lies across, so that
            // neither high nor low ones gather at one.
            let is_across = copy.min(count - 1 - copy) % 2 == 1;
            let side = spread * if is_across { -place } else { place };
            if spread > 0.0 {
                // In the centre it is as loud as without a spread.
                let gains = |side| Law::Minus4_5.gains(Plain(side), true);
                let [centre, _] = gains(0.0);
                *sides = gains(side).map(|near| gain * (near / centre));
            }
        }
        unison
    }

    pub(super) fn follow(&mut self, count: usize, oscillator: &Oscillator) {
        let of = (count, oscillator.detune, oscillator.spread);
        if self.of != of {
            *self = Self::new(of.0, of.1, of.2);
        }
    }

    /// Whether left and right are the same.
    pub(super) fn is_mono(&self) -> bool {
        self.of.0 == 1 || self.of.2 == 0.0
    }
}

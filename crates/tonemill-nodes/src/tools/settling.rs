//! Where partials lie so that they agree with the pitches of other notes.

use tonemill_core::math;

/// The farthest that a partial moves, in semitones. Harmonics that agree with a note of the scale are up to
/// 0.14 away. The seventh, the eleventh and the thirteenth, 0.31 to 0.49 away, stay where they are: a move
/// that far would be heard.
const FARTHEST: f64 = 0.2;

/// The multiple of a pitch that lies whole semitones from it, if one is close to this multiple. If not, it
/// stays.
///
/// The fifth harmonic lies 14 cents below the major third that other notes play, and would tremble with
/// it. In an organ whose stops share their pipes, it is that third.
pub(crate) fn tempered(ratio: f64) -> f64 {
    let semitones = 12.0 * math::log2(ratio);
    let nearest = semitones.round();
    if (semitones - nearest).abs() < FARTHEST {
        math::semitones_to_ratio(nearest)
    } else {
        ratio
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmonics_settle_on_notes_that_are_close() {
        let settled = [1.0, 2.0, 3.0, 5.0, 8.0, 10.0].map(tempered);
        let wanted = [0.0, 12.0, 19.0, 28.0, 36.0, 40.0].map(math::semitones_to_ratio);
        for (settled, wanted) in settled.iter().zip(wanted) {
            assert!((settled - wanted).abs() < 1e-12, "{settled}, {wanted}");
        }
        for far in [7.0, 11.0, 13.0, 5.11] {
            assert_eq!(tempered(far).to_bits(), far.to_bits());
        }
    }
}

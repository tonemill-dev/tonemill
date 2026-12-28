//! How long control steps are.

use tonemill_core::{ControlStep, SampleRate};

#[test]
fn the_step_for_each_rate_gives_a_thousand_values_a_second() {
    for (hz, samples) in [
        (100, 1),
        (1_999, 1),
        (8_000, 8),
        (44_100, 32),
        (48_000, 32),
        (96_000, 64),
        (192_000, 128),
    ] {
        let rate = SampleRate::new(hz).expect("a valid rate");
        assert_eq!(ControlStep::for_rate(rate).samples(), samples, "at {hz} Hz");
    }
}

#[test]
fn lengths_that_make_no_sense_are_refused() {
    assert_eq!(ControlStep::new(0), None);
    assert_eq!(ControlStep::new(48), None);
    for power in [32, 40] {
        // An address of 32 bits cannot count so far.
        let too_long = 1_usize.checked_shl(power);
        assert_eq!(too_long.and_then(ControlStep::new), None);
    }
}

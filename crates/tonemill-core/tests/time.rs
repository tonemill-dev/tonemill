//! What the promises about samples and their times mean, with known values and with random ones.

use proptest::prelude::*;
use tonemill_core::{Flicks, SampleRate};

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).expect("a valid rate")
}

#[test]
fn samples_of_the_common_rates_have_exact_times() {
    for hz in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] {
        let second = Flicks::from_sample(hz.into(), rate(hz));
        assert_eq!(second, Flicks::from_seconds(1));
        let sample = Flicks::from_sample(1, rate(hz));
        assert_eq!(sample.get() * u64::from(hz), Flicks::PER_SECOND);
    }
}

#[test]
fn what_happens_between_two_samples_waits_for_the_second() {
    let second_sample = Flicks::from_sample(1, rate(48_000));
    let after = |flicks| (second_sample + Flicks::new(flicks)).sample(rate(48_000));
    assert_eq!(after(0), 1);
    assert_eq!(after(1), 2);
}

#[test]
fn rates_that_make_no_sense_are_refused() {
    assert_eq!(SampleRate::new(0), None);
    assert_eq!(SampleRate::new(SampleRate::MAX.hz() + 1), None);
    assert_eq!(SampleRate::new(SampleRate::MAX.hz()), Some(SampleRate::MAX));
}

#[test]
fn times_stop_at_the_ends_of_the_clock() {
    let second = Flicks::from_seconds(1);
    assert_eq!(second + second - Flicks::from_seconds(2), Flicks::ZERO);
    assert_eq!(second - (second + second), Flicks::ZERO);
    assert_eq!(Flicks::MAX - second + second + second, Flicks::MAX);
    assert_eq!(Flicks::from_seconds(u64::MAX), Flicks::MAX);
    assert_eq!(Flicks::from_sample(u64::MAX, rate(48_000)), Flicks::MAX);
}

proptest! {
    #[test]
    fn a_sample_leads_to_its_time_and_back(
        sample in 0..1_u64 << 33,
        hz in 1..=SampleRate::MAX.hz(),
    ) {
        let time = Flicks::from_sample(sample, rate(hz));
        prop_assume!(time < Flicks::MAX);
        prop_assert_eq!(time.sample(rate(hz)), sample);
    }

    /// A node that looks at the clock at every sample finds each moment where the application
    /// expects it.
    #[test]
    fn the_sample_of_a_moment_is_the_first_that_has_reached_it(
        flicks in 1..=u64::MAX / 2,
        hz in 1..=SampleRate::MAX.hz(),
    ) {
        let time = Flicks::new(flicks);
        let sample = time.sample(rate(hz));
        prop_assert!(Flicks::from_sample(sample, rate(hz)) >= time);
        prop_assert!(Flicks::from_sample(sample - 1, rate(hz)) < time);
    }
}

//! Quality profiles, and the session that has one.

use tonemill_core::node::Session;
use tonemill_core::profile::{Fidelity, Profile, ProfileError, ShortestLoopDelay};
use tonemill_core::unit::Decibels;
use tonemill_core::{ControlStep, SampleRate};

#[test]
fn render_makes_no_compromise() {
    let render = Profile::default();
    assert_eq!(render, Profile::render());
    assert_eq!(render.fidelity(), Fidelity::Full);
    assert_eq!(render.rest_level(), Decibels(f64::NEG_INFINITY));
    assert_eq!(render.shortest_loop_delay(), ShortestLoopDelay::Sample);
    let draft = Profile::draft();
    assert_eq!(draft.shortest_loop_delay(), ShortestLoopDelay::ControlStep);
    assert_eq!(draft.fidelity(), Fidelity::Reduced);
    assert!(draft.oversampling() < render.oversampling());
    // Below what anybody hears, but above nothing at all.
    assert!((-200.0..-60.0).contains(&draft.rest_level().0));
}

#[test]
fn an_application_changes_single_values() {
    let own = Profile::render()
        .with_fidelity(Fidelity::Reduced)
        .with_shortest_loop_delay(ShortestLoopDelay::ControlStep)
        .with_oversampling(1)
        .and_then(|own| own.with_rest_level(Decibels(0.0)))
        .expect("possible values");
    assert_eq!(own.fidelity(), Fidelity::Reduced);
    assert_eq!(own.shortest_loop_delay(), ShortestLoopDelay::ControlStep);
    assert_eq!(own.oversampling(), 1);
    assert_eq!(own.rest_level(), Decibels(0.0));

    let rate = SampleRate::new(48_000).expect("a valid rate");
    let session = Session::new(rate);
    let step = ControlStep::new(8).expect("a power of two");
    assert_eq!(session.clone().with_step(step).step(), step);
    assert_eq!(*session.profile(), Profile::render());
    assert_eq!(*session.with_profile(own.clone()).profile(), own);
}

#[test]
fn values_that_make_no_sense_are_refused() {
    for factor in [0, 3, 33] {
        let error = Profile::render().with_oversampling(factor);
        assert_eq!(error, Err(ProfileError::Oversampling(factor)));
    }
    for level in [0.1, f64::INFINITY, f64::NAN] {
        let error = Profile::render().with_rest_level(Decibels(level));
        let error = error.expect_err("above full scale, or no number");
        let text = format!("rest below {level} dB, which is not a level up to 0 dB");
        assert_eq!(error.to_string(), text);
    }
    let text = "oversampling by 3, which is not a power of two";
    assert_eq!(ProfileError::Oversampling(3).to_string(), text);
}

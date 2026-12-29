//! What curves promise: the shape that they name, exact ends, and no value that depends on when
//! somebody asked.

use proptest::prelude::*;
use tonemill_core::curve::{Curve, CurveError, Point, Shape, TimedValue};
use tonemill_core::unit::{Decibels, Hertz, Unit};
use tonemill_core::{Flicks, math};

const SILENCE: f64 = f64::NEG_INFINITY;

fn at(time: u64) -> Flicks {
    Flicks::new(time)
}

fn control(time: u64, value: f64) -> TimedValue {
    TimedValue::new(at(time), value)
}

/// The values of a number that stood at `from` and follows points from time 0 on.
fn follow(unit: Unit, from: f64, points: &[Point]) -> impl Fn(u64) -> f64 + use<> {
    let curve = Curve::new_in(unit, at(0), points).expect("a valid curve");
    move |time| curve.value_at(control(0, from), at(time))
}

/// One way that lasts 1000 flicks.
fn way(unit: Unit, shape: Shape, from: f64, to: f64) -> impl Fn(u64) -> f64 {
    follow(unit, from, &[Point::new(at(1000), to, shape)])
}

fn assert_close(value: f64, exact: f64) {
    let error = (value - exact).abs();
    assert!(
        error <= 1e-12 * math::max(exact.abs(), 1.0),
        "{value} is not {exact}"
    );
}

#[test]
fn a_hold_stays_and_jumps_at_the_end() {
    let hold = way(Unit::Hertz, Shape::Hold, 200.0, 300.0);
    assert_eq!([0, 1, 999].map(&hold), [200.0; 3]);
    assert_eq!([1000, 5000].map(&hold), [300.0; 2]);
}

#[test]
fn an_s_shape_leaves_and_arrives_level() {
    let smooth = way(Unit::Plain, Shape::SShaped, 10.0, 20.0);
    // 3x² - 2x³ of the way.
    assert_close(smooth(250), 11.5625);
    assert_close(smooth(500), 15.0);
    assert_close(smooth(900), 19.72);
    // A straight line would have gone 0.01 in the same time.
    assert!(smooth(1) - 10.0 < 0.0001);
    assert!(20.0 - smooth(999) < 0.0001);
}

#[test]
fn an_exponential_way_between_the_smallest_and_large_numbers_stays_between_them() {
    // The ratio of these is itself no number.
    let (tiny, large) = (5e-324, 8.0);
    for (from, to) in [(tiny, large), (large, tiny), (1e308, tiny)] {
        let way = way(Unit::Hertz, Shape::Exponential, from, to);
        for time in [1, 500, 990, 999] {
            let value = way(time);
            let share = f64::from(u32::try_from(time).expect("small")) / 1000.0;
            let octaves = math::log2(from) + (math::log2(to) - math::log2(from)) * share;
            assert!(
                (math::log2(value) - octaves).abs() < 1.0,
                "{from} to {to}: {value}"
            );
        }
    }
}

#[test]
fn an_exponential_way_goes_up_by_the_same_interval_in_the_same_time() {
    let up = way(Unit::Hertz, Shape::Exponential, 100.0, 1600.0);
    assert_close(up(250), 200.0);
    assert_close(up(500), 400.0);
    assert_close(up(750), 800.0);
    let below_zero = way(Unit::Ratio, Shape::Exponential, -1.0, -0.25);
    assert_close(below_zero(500), -0.5);
}

#[test]
fn a_bezier_way_follows_its_control_points() {
    let bezier = |controls: [(u64, f64); 2]| {
        let [first, second] = controls.map(|(time, value)| control(time, value));
        way(Unit::Plain, Shape::Bezier(first, second), 0.0, 1.0)
    };
    // The curves "ease" and "ease-in-out" of CSS, which are used in every browser.
    let ease = bezier([(250, 0.1), (250, 1.0)]);
    assert_close(ease(500), 0.802_403_387_584_457_6);
    let both = bezier([(420, 0.0), (580, 1.0)]);
    assert_close(both(500), 0.5);
    // Between its ends in time it goes beyond their values.
    let beyond = bezier([(500, 2.0), (500, 2.0)]);
    assert!(beyond(700) > 1.3);
    // As steep as it can be: at half of the time nearly everything happens.
    let steep = bezier([(1000, 0.0), (0, 1.0)]);
    assert!(steep(490) < 0.4 && steep(510) > 0.6);
}

/// Newton's method alone would leave the curve here, as it hardly moves in time at first.
#[test]
fn a_bezier_way_that_leaves_at_once_is_exact_after_a_flick() {
    let shape = Shape::Bezier(control(0, 1.0 / 3.0), control(0, 2.0 / 3.0));
    let second = Point::new(at(Flicks::PER_SECOND), 1.0, shape);
    let along = follow(Unit::Plain, 0.0, &[second])(1);
    let flicks = along * along * along * 705_600_000.0;
    assert!((flicks - 1.0).abs() < 1e-9, "{flicks} is not 1");
}

#[test]
fn a_way_to_or_from_silence_follows_the_ratio() {
    let half = math::gain_to_db(0.5);
    for shape in [Shape::Linear, Shape::SShaped] {
        let up = way(Unit::Decibels, shape, SILENCE, 0.0);
        assert_eq!((up(0), up(1000)), (SILENCE, 0.0));
        assert_close(up(500), half);
        let down = way(Unit::Decibels, shape, 0.0, SILENCE);
        assert_eq!((down(0), down(1000)), (0.0, SILENCE));
        assert_close(down(500), half);
        // It fades in without a jump.
        assert!(up(1) < -55.0);
    }
    let quarter = way(Unit::Decibels, Shape::Linear, SILENCE, 0.0)(250);
    assert_close(quarter, math::gain_to_db(0.25));

    // A control point in silence is enough: 0.125 + 0.375 * 0 + 0.375 + 0.125 of the gain at half of
    // the time.
    let dip = Shape::Bezier(control(333, SILENCE), control(667, 0.0));
    let dip = way(Unit::Decibels, dip, 0.0, 0.0);
    assert_close(dip(500), math::gain_to_db(0.625));

    let silent = way(Unit::Decibels, Shape::Linear, SILENCE, SILENCE);
    assert_eq!(silent(500), SILENCE);
}

#[test]
fn between_levels_decibels_move_evenly() {
    assert_close(way(Unit::Decibels, Shape::Linear, -40.0, 0.0)(500), -20.0);
}

#[test]
fn points_at_one_time_jump_to_the_last() {
    let base = follow(
        Unit::Plain,
        0.0,
        &[
            Point::new(at(0), 1.0, Shape::Linear),
            Point::new(at(100), 2.0, Shape::Linear),
            Point::new(at(100), 5.0, Shape::Linear),
            Point::new(at(200), 6.0, Shape::Linear),
        ],
    );
    assert_eq!(base(0), 1.0);
    assert_close(base(50), 1.5);
    assert_eq!(base(100), 5.0);
    assert_close(base(150), 5.5);
}

#[test]
fn a_late_curve_arrives_at_the_next_point_in_time() {
    let points = [
        Point::new(at(200), 10.0, Shape::Linear),
        Point::new(
            at(400),
            20.0,
            Shape::Bezier(control(200, 10.0), control(400, 20.0)),
        ),
    ];
    let curve = Curve::new_in(Unit::Plain, at(100), points).expect("a valid curve");
    let from = |begin, time| curve.value_at(control(begin, 0.0), at(time));

    // Half of the first way is left, and it begins where the number stands.
    assert_eq!(from(150, 150), 0.0);
    assert_close(from(150, 175), 5.0);
    assert_eq!(from(150, 200), 10.0);

    // The first point has passed, and so has a control point.
    assert_eq!(from(300, 300), 0.0);
    let halfway = from(300, 350);
    assert!(0.0 < halfway && halfway < 20.0, "{halfway}");
    assert_eq!(from(300, 400), 20.0);

    assert_eq!(from(401, 401), 20.0);

    // Before its start, the number stays where it is.
    assert_eq!(from(40, 100), 0.0);
    assert_close(from(40, 150), 5.0);
}

#[test]
fn an_exponential_way_is_linear_if_the_number_stands_wrong() {
    for from in [0.0, -8.0] {
        let up = way(Unit::Semitones, Shape::Exponential, from, 8.0);
        assert_close(up(500), f64::midpoint(from, 8.0));
        assert_eq!(up(1000), 8.0);
    }
}

#[test]
fn a_curve_of_quantities_has_their_unit() {
    let point = |time, value, shape| Point::new(at(time), Hertz(value), shape);
    let bezier = Shape::Bezier(
        TimedValue::new(at(300), Hertz(30.0)),
        TimedValue::new(at(350), Hertz(40.0)),
    );
    let points = [
        point(100, 1.0, Shape::Hold),
        point(150, 2.0, Shape::Linear),
        point(200, 3.0, Shape::Exponential),
        point(250, 4.0, Shape::SShaped),
        point(400, 5.0, bezier),
    ];
    let curve = Curve::new(at(50), points).expect("a valid curve");
    assert_eq!((curve.unit(), curve.start()), (Unit::Hertz, at(50)));
    let expected = [
        Point::new(at(100), 1.0, Shape::Hold),
        Point::new(at(150), 2.0, Shape::Linear),
        Point::new(at(200), 3.0, Shape::Exponential),
        Point::new(at(250), 4.0, Shape::SShaped),
        Point::new(
            at(400),
            5.0,
            Shape::Bezier(control(300, 30.0), control(350, 40.0)),
        ),
    ];
    assert_eq!(curve.points(), expected);
}

#[test]
fn an_exponential_way_in_decibels_is_refused() {
    let points = [
        Point::new(at(1), Decibels(-9.0), Shape::Linear),
        Point::new(at(2), Decibels(-3.0), Shape::Exponential),
    ];
    assert_eq!(
        Curve::new(at(0), points),
        Err(CurveError::Decibels { point: 1 })
    );
}

#[test]
fn points_that_contradict_each_other_are_refused() {
    let refused = |points: &[Point]| Curve::new_in(Unit::Hertz, at(100), points).err();
    let linear = |time, value| Point::new(at(time), value, Shape::Linear);
    let exponential = |time, value| Point::new(at(time), value, Shape::Exponential);
    let bezier = |first, second| {
        let shape = Shape::Bezier(control(first, 1.0), control(second, 1.0));
        Point::new(at(300), 1.0, shape)
    };

    assert_eq!(refused(&[]), Some(CurveError::Empty));
    assert_eq!(refused(&[linear(100, 1.0), linear(100, 2.0)]), None);
    assert_eq!(
        refused(&[linear(99, 1.0)]),
        Some(CurveError::Backwards { point: 0 })
    );
    assert_eq!(
        refused(&[linear(200, 1.0), linear(199, 1.0)]),
        Some(CurveError::Backwards { point: 1 })
    );

    assert_eq!(refused(&[linear(150, 1.0), exponential(200, 3.0)]), None);
    assert_eq!(refused(&[linear(150, -1.0), exponential(200, -3.0)]), None);
    assert_eq!(
        refused(&[exponential(200, 0.0)]),
        Some(CurveError::Ratio { point: 0 })
    );
    for (from, to) in [
        (0.0, 3.0),
        (-1.0, 3.0),
        (1.0, 0.0),
        (1.0, -3.0),
        (0.0, -3.0),
        (-1.0, 0.0),
    ] {
        assert_eq!(
            refused(&[linear(150, from), exponential(200, to)]),
            Some(CurveError::Ratio { point: 1 }),
            "from {from} to {to}"
        );
    }

    let before = linear(200, 1.0);
    assert_eq!(refused(&[before, bezier(200, 300)]), None);
    assert_eq!(refused(&[before, bezier(300, 200)]), None);
    for (first, second) in [(199, 250), (301, 250), (250, 199), (250, 301)] {
        assert_eq!(
            refused(&[before, bezier(first, second)]),
            Some(CurveError::Bezier { point: 1 })
        );
    }
}

#[test]
fn only_a_level_can_be_silent_and_nothing_is_endless() {
    let refused = |unit, value, shape| {
        let point = Point::new(at(100), value, shape);
        Curve::new_in(unit, at(0), [point]).err()
    };
    let wrong_value = Some(CurveError::Value { point: 0 });
    assert_eq!(refused(Unit::Decibels, SILENCE, Shape::Linear), None);
    assert_eq!(refused(Unit::Ratio, SILENCE, Shape::Linear), wrong_value);
    for value in [f64::INFINITY, f64::NAN] {
        assert_eq!(refused(Unit::Decibels, value, Shape::Linear), wrong_value);
        for controls in [(value, 0.0), (0.0, value)] {
            let shape = Shape::Bezier(control(0, controls.0), control(100, controls.1));
            assert_eq!(refused(Unit::Decibels, 0.0, shape), wrong_value);
        }
    }
}

#[test]
fn refusals_name_the_point() {
    let point = 41;
    for refusal in [
        CurveError::Backwards { point },
        CurveError::Value { point },
        CurveError::Ratio { point },
        CurveError::Decibels { point },
        CurveError::Bezier { point },
    ] {
        let message = refusal.to_string();
        assert!(message.contains("point 41"), "{message}");
    }
}

fn any_level() -> impl Strategy<Value = f64> {
    prop_oneof![1 => Just(SILENCE), 6 => -90.0..12.0_f64]
}

/// The unit, the shape and both ends of a way. A Bézier way is not among them, as it can go beyond
/// its ends.
fn any_way() -> impl Strategy<Value = (Unit, Shape, f64, f64)> {
    let shape = prop_oneof![Just(Shape::Hold), Just(Shape::Linear), Just(Shape::SShaped)];
    let frequency = || 20.0..20_000.0_f64;
    prop_oneof![
        3 => (Just(Unit::Decibels), shape, any_level(), any_level()),
        1 => (Just(Unit::Hertz), Just(Shape::Exponential), frequency(), frequency()),
    ]
}

proptest! {
    #[test]
    fn a_way_stays_between_its_ends_and_reaches_them(
        (unit, shape, from, to) in any_way(),
        (length, time) in (1..1_u64 << 50).prop_flat_map(|length| (Just(length), 0..length)),
    ) {
        let way = follow(unit, from, &[Point::new(at(length), to, shape)]);
        let value = way(time);
        prop_assert!(math::min(from, to) <= value && value <= math::max(from, to));
        prop_assert_eq!(way(0).to_bits(), from.to_bits());
        prop_assert_eq!(way(length).to_bits(), to.to_bits());
        // The last flick before the end is no jump, unless it is meant to be one.
        if shape != Shape::Hold && to > SILENCE && length > 1 << 40 {
            prop_assert!((way(length - 1) - to).abs() < 1e-6);
        }
    }

    #[test]
    fn what_stays_level_does_not_move((unit, shape, level, _) in any_way(), time in 0..=1000_u64) {
        let value = way(unit, shape, level, level)(time);
        prop_assert_eq!(value.to_bits(), level.to_bits());
    }

    /// Any place on the curve, given by how far along it is, is found at its time.
    #[test]
    fn a_bezier_way_is_the_curve_that_its_control_points_say(
        times in (0.0..=1.0_f64, 0.0..=1.0_f64),
        values in (-1.0..1.0_f64, -1.0..1.0_f64, -1.0..1.0_f64, -1.0..1.0_f64),
        along in 0.01..0.99_f64,
    ) {
        const LENGTH: f64 = 1e15;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a time")]
        let flicks = |share: f64| (LENGTH * share) as u64;
        let back = 1.0 - along;
        let weights = [
            back * back * back,
            3.0 * back * back * along,
            3.0 * back * along * along,
            along * along * along,
        ];
        let (x1, x2) = times;
        let time = weights[1] * x1 + weights[2] * x2 + weights[3];
        // Where time nearly stands still, rounding it decides about the value.
        let slope = 3.0 * (back * back * x1 + 2.0 * back * along * (x2 - x1) + along * along * (1.0 - x2));
        if slope < 0.01 {
            return Ok(());
        }

        let (from, y1, y2, to) = values;
        let shape = Shape::Bezier(control(flicks(x1), y1), control(flicks(x2), y2));
        let base = follow(Unit::Plain, from, &[Point::new(at(flicks(1.0)), to, shape)]);
        let exact = weights[0] * from + weights[1] * y1 + weights[2] * y2 + weights[3] * to;
        let value = base(flicks(time));
        prop_assert!((value - exact).abs() < 1e-11, "{value} is not {exact}");
    }

    /// With values that go up evenly along the curve, the value tells how far along it is. So its
    /// time can be computed back, also where the curve is as steep as it can be.
    #[test]
    fn a_bezier_way_is_exact_however_steep(
        times in prop_oneof![
            Just((1.0, 0.0)),
            (0.9..=1.0_f64, 0.0..=0.1_f64),
            (0.0..=1.0_f64, 0.0..=1.0_f64),
        ],
        share in prop_oneof![0.0..=1.0_f64, 0.499..=0.501_f64],
    ) {
        const LENGTH: f64 = 1e15;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a time")]
        let flicks = |share: f64| (LENGTH * share) as u64;
        let (x1, x2) = times;
        let shape = Shape::Bezier(
            control(flicks(x1), 1.0 / 3.0),
            control(flicks(x2), 2.0 / 3.0),
        );
        let base = follow(Unit::Plain, 0.0, &[Point::new(at(flicks(1.0)), 1.0, shape)]);
        let along = base(flicks(share));
        let back = 1.0 - along;
        let time = 3.0 * back * along * (back * x1 + along * x2) + along * along * along;
        prop_assert!((time - share).abs() < 1e-14, "{time} is not {share}");
    }
}

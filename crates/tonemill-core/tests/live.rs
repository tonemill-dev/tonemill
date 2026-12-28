//! What a node hears of its parameters: base, CV and range as one value for each control step.

use proptest::prelude::*;
use tonemill_core::curve::{Curve, Point, Shape, TimedValue};
use tonemill_core::live::{Cv, LiveValue};
use tonemill_core::parameter::{Choice, Description, Descriptions, Key, Value, ValueErrorKind};
use tonemill_core::unit::{Decibels, Hertz, Quantity, Ratio, Seconds, Semitones, Unit};
use tonemill_core::{ControlStep, Flicks, Line, Meter, SampleRate, Tempo, Transport};

const CUTOFF: Key<Hertz> = Key::new("cutoff");
const LEVEL: Key<Decibels> = Key::new("level");
const WAVE: Key<Wave> = Key::new("wave");
const VOICES: Key<i32> = Key::new("voices");
const MUTE: Key<bool> = Key::new("mute");
const SILENCE: f64 = f64::NEG_INFINITY;

/// The length of the control steps in most tests.
const STEP: u64 = 100;

fn at(time: u64) -> Flicks {
    Flicks::new(time)
}

/// One that makes no difference to these parameters.
fn transport() -> Transport {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let tempo = Tempo::from_bpm(120).expect("not 0");
    Transport::new(rate, tempo, Meter::new(4, 4).expect("a valid meter"))
}

/// A parameter as its node plays it, with the descriptions that check what is sent.
#[derive(Clone)]
struct Playing {
    parameters: Descriptions,
    live: LiveValue,
}

impl Playing {
    fn new(description: Description) -> Self {
        let parameters = Descriptions::parameters([description]).expect("one name");
        let description = parameters.iter().next().expect("one parameter");
        let default = description.default_value(0).expect("a default");
        let first = parameters
            .check(description.name(), 0, default)
            .expect("a possible default");
        Self {
            live: LiveValue::new(description, first, at(0), &transport()),
            parameters,
        }
    }

    fn name(&self) -> &str {
        let mut names = self.parameters.iter().map(Description::name);
        names.next().expect("one parameter")
    }

    fn set(&mut self, value: impl Into<Value>) -> Option<Curve> {
        let value = self.parameters.check(self.name(), 0, &value.into());
        self.live.set(value.expect("a possible value"))
    }

    fn follow(&mut self, curve: Curve, earliest: u64) -> Option<Curve> {
        let curve = self.parameters.check_curve(self.name(), 0, curve);
        let curve = curve.expect("a curve in the range");
        self.live.follow(curve, at(earliest), &transport())
    }

    /// Computes a step in which no curve ends, and returns the values before and after it.
    fn step(&mut self, count: u64, cv: Option<Cv>) -> (f64, f64) {
        assert_eq!(self.compute(at(count * STEP), cv), None);
        let reading = self.live.reading();
        (reading.before, reading.now)
    }

    fn compute(&mut self, end: Flicks, cv: Option<Cv>) -> Option<Curve> {
        self.live.step(end, &transport(), cv)
    }

    fn start(&mut self, time: Flicks, cv: Option<Cv>) {
        self.live.start(time, &transport(), cv);
    }

    fn is_still(&self) -> bool {
        self.live.reading().is_still()
    }
}

fn number<Q: Quantity>(low: Q, high: Q, first: Q) -> Playing {
    let number = Description::number(Key::new("number"), "What it does.", low..=high, first);
    Playing::new(number.expect("a valid range"))
}

fn cutoff(first: f64) -> Playing {
    number(Hertz(20.0), Hertz(20_000.0), Hertz(first))
}

fn line(unit: Unit, start: u64, end: u64, to: f64) -> Curve {
    let points = [Point::new(at(end), to, Shape::Linear)];
    Curve::new_in(unit, at(start), points).expect("a valid curve")
}

#[test]
fn a_number_arrives_within_one_step() {
    let mut live = cutoff(200.0);
    assert_eq!(live.step(1, None), (200.0, 200.0));
    assert!(live.is_still());

    assert_eq!(live.set(Hertz(300.0)), None);
    assert_eq!(live.step(2, None), (200.0, 300.0));
    assert!(!live.is_still());

    for count in 3..5 {
        assert_eq!(live.step(count, None), (300.0, 300.0));
        assert!(live.is_still());
    }
}

#[test]
fn a_curve_ends_on_its_value_and_comes_back() {
    let mut live = cutoff(200.0);
    let curve = line(Unit::Hertz, 0, 250, 700.0);
    assert_eq!(live.follow(curve.clone(), 0), None);
    assert_eq!(live.step(1, None), (200.0, 400.0));
    assert_eq!(live.step(2, None), (400.0, 600.0));
    // It ends within this step, so the last value is there at its end.
    assert_eq!(live.compute(at(300), None), Some(curve));
    assert_eq!(live.live.reading().now, 700.0);
    assert_eq!(live.step(4, None), (700.0, 700.0));
    assert!(live.is_still());
}

#[test]
fn a_curve_that_ends_with_a_step_ends_in_it() {
    let mut live = cutoff(200.0);
    let _ = live.follow(line(Unit::Hertz, 0, STEP, 300.0), 0);
    assert!(live.compute(at(STEP), None).is_some());
    assert_eq!(live.live.reading().now, 300.0);
}

#[test]
fn what_is_sent_ends_the_curve_in_progress_from_its_time_on() {
    let first = line(Unit::Hertz, 0, 1000, 1200.0);
    let start = || {
        let mut live = cutoff(200.0);
        let _ = live.follow(first.clone(), 0);
        live.step(1, None);
        live
    };

    // The second curve begins where the first one stands at 150.
    let mut live = start();
    let second = line(Unit::Hertz, 150, 250, 450.0);
    let ended = live.follow(second.clone(), 100);
    assert_eq!(ended.as_ref(), Some(&first));
    assert_eq!(live.step(2, None), (300.0, 400.0));
    assert_eq!(live.compute(at(300), None), Some(second));
    assert_eq!(live.live.reading().now, 450.0);

    let mut live = start();
    assert_eq!(live.set(Hertz(1000.0)).as_ref(), Some(&first));
    assert_eq!(live.step(2, None), (300.0, 1000.0));
    assert_eq!(live.step(3, None), (1000.0, 1000.0));

    // Withdrawn from 130 on.
    let mut live = start();
    assert_eq!(live.live.stop(at(130)).as_ref(), Some(&first));
    assert_eq!(live.step(2, None), (300.0, 330.0));
    assert_eq!(live.step(3, None), (330.0, 330.0));
}

#[test]
fn an_octave_is_an_octave_wherever_the_cutoff_stands() {
    for base in [30.0, 440.0, 9000.0] {
        let mut live = cutoff(base);
        for (count, semitones, ratio) in [(1, 12.0, 2.0), (2, -7.0, 0.667_419_927), (3, 0.0, 1.0)] {
            let (_, now) = live.step(count, Some(Cv::Moves(semitones)));
            let expected = base * ratio;
            assert!((now / expected - 1.0).abs() < 1e-8, "{now}, {expected}");
        }
        // Without movement it is the base, bit for bit.
        assert_eq!(live.live.reading().now.to_bits(), base.to_bits());
    }
}

#[test]
fn times_double_and_levels_add_up() {
    let mut time = number(Seconds(0.0), Seconds(2.0), Seconds(0.25));
    assert_eq!(time.step(1, Some(Cv::Moves(1.0))).1, 0.5);
    assert_eq!(time.step(2, Some(Cv::Moves(-2.0))).1, 0.0625);
    // No time stays none, even if it is doubled without end.
    let _ = time.set(Seconds(0.0));
    assert_eq!(time.step(3, Some(Cv::Moves(3.0))).1, 0.0);
    assert_eq!(time.step(4, Some(Cv::Moves(1e9))).1, 0.0);

    let mut level = number(Decibels(SILENCE), Decibels(6.0), Decibels(-20.0));
    assert_eq!(level.step(1, Some(Cv::Moves(-3.0))).1, -23.0);
    let _ = level.set(Decibels(SILENCE));
    assert_eq!(level.step(2, Some(Cv::Moves(40.0))).1, SILENCE);
}

#[test]
fn an_author_who_says_octaves_gets_octaves() {
    let description = Description::number(
        CUTOFF,
        "What it does.",
        Hertz(20.0)..=Hertz(20_000.0),
        Hertz(500.0),
    )
    .and_then(|cutoff| cutoff.moved_by(Unit::Octaves))
    .expect("a valid description");
    let mut live = Playing::new(description);
    assert_eq!(live.step(1, Some(Cv::Moves(2.0))).1, 2000.0);
}

#[test]
fn cv_that_replaces_hides_the_base_but_does_not_stop_it() {
    let mut live = cutoff(200.0);
    let _ = live.follow(line(Unit::Hertz, 0, 250, 700.0), 0);
    let replaces = Some(Cv::Replaces(5000.0, Unit::Hertz));
    assert_eq!(live.step(1, replaces), (200.0, 5000.0));
    assert_eq!(live.step(2, replaces), (5000.0, 5000.0));
    assert!(live.is_still());
    assert_eq!(live.step(2, None), (5000.0, 600.0));
    // The curve comes back also while CV hides it.
    assert!(live.compute(at(300), replaces).is_some());
    assert_eq!(live.step(4, None), (5000.0, 700.0));
    assert_eq!(live.step(5, None), (700.0, 700.0));
}

#[test]
fn values_stay_in_the_range_whatever_moves_them() {
    let mut live = cutoff(1000.0);
    for (count, cv, end) in [
        (1, Cv::Moves(120.0), 20_000.0),
        (2, Cv::Moves(-120.0), 20.0),
        (3, Cv::Replaces(-5.0, Unit::Hertz), 20.0),
        (4, Cv::Replaces(f64::INFINITY, Unit::Hertz), 20_000.0),
    ] {
        assert_eq!(live.step(count, Some(cv)).1, end, "{cv:?}");
    }
}

#[test]
fn cv_that_is_not_a_number_does_nothing() {
    let mut live = cutoff(1000.0);
    for (count, cv) in [
        (1, Cv::Moves(f64::NAN)),
        (2, Cv::Replaces(f64::NAN, Unit::Hertz)),
        (2, Cv::Replaces(4.0, Unit::Semitones)),
    ] {
        assert_eq!(live.step(count, Some(cv)), (1000.0, 1000.0));
    }
}

#[test]
fn a_curve_and_cv_and_the_range_work_together() {
    let mut live = cutoff(1000.0);
    let _ = live.follow(line(Unit::Hertz, 0, 500, 11_000.0), 0);
    let octave = Some(Cv::Moves(12.0));
    let values: Vec<_> = (1..5).map(|count| live.step(count, octave).1).collect();
    assert_eq!(values, [6000.0, 10_000.0, 14_000.0, 18_000.0]);
    assert!(live.compute(at(500), octave).is_some());
    assert_eq!(live.live.reading().now, 20_000.0);
}

#[test]
fn a_curve_says_if_its_exponential_way_has_to_be_linear() {
    let began = |from, points: &[Point], earliest| {
        let mut live = number(Semitones(-24.0), Semitones(24.0), Semitones(from));
        let curve = Curve::new_in(Unit::Semitones, at(0), points).expect("a valid curve");
        let _ = live.follow(curve, earliest);
        live.live.began_without_ratio()
    };
    let up = Point::new(at(200), 8.0, Shape::Exponential);
    assert!(began(0.0, &[up], 0));
    assert!(began(-8.0, &[up], 0));
    assert!(!began(2.0, &[up], 0));

    // It is about the way on which the curve begins, which is the second one if it comes late.
    let linear_first = [Point::new(at(100), 1.0, Shape::Linear), up];
    assert!(!began(0.0, &linear_first, 0));
    assert!(began(0.0, &linear_first, 150));

    let stands = number(Semitones(-24.0), Semitones(24.0), Semitones(0.0));
    assert!(!stands.live.began_without_ratio());
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wave {
    Sine,
    Saw,
}

impl Choice for Wave {
    const ALL: &'static [Self] = &[Self::Sine, Self::Saw];

    fn name(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::Saw => "saw",
        }
    }
}

#[test]
fn a_node_reads_what_was_sent_with_the_type_of_the_key() {
    let mut live = cutoff(1000.0);
    let _ = live.set(Hertz(2000.0));
    live.step(1, None);
    let reading = CUTOFF.read(live.live.reading());
    assert_eq!(
        (reading.before, reading.now),
        (Hertz(1000.0), Hertz(2000.0))
    );
    assert!(!reading.is_still());

    let read = |description: Description, value: Value| {
        let mut live = Playing::new(description);
        let _ = live.set(value);
        // CV does nothing here.
        live.step(1, Some(Cv::Replaces(1.0, Unit::Hertz)));
        live.live.reading()
    };
    let wave = Description::choice(WAVE, "What it does.", Wave::Sine).expect("different names");
    let voices = Description::whole(VOICES, "What it does.", -4..=16, 1).expect("a valid range");
    let mute = Description::switch(MUTE, "What it does.", false);

    // Each has its new value at the end of the step.
    let wave = WAVE.read(read(wave, Wave::Saw.into()));
    assert_eq!((wave.before, wave.now), (Wave::Sine, Wave::Saw));
    let voices = VOICES.read(read(voices, Value::Whole(-4)));
    assert_eq!((voices.before, voices.now), (1, -4));
    let mute = MUTE.read(read(mute, true.into()));
    assert_eq!((mute.before, mute.now), (false, true));
}

#[test]
fn a_reading_becomes_the_line_through_its_step() {
    let step = ControlStep::new(32).expect("a power of two");
    let mut live = cutoff(1000.0);
    let _ = live.set(Hertz(2000.0));
    live.step(1, None);
    let way = CUTOFF.read(live.live.reading()).line::<f32>(step);
    assert_eq!(way, Line::new(1000.0, 2000.0, step));

    // Sound is multiplied by a ratio, and there is one for silence.
    let mut live = number(Decibels(SILENCE), Decibels(20.0), Decibels(20.0));
    let way = LEVEL.read(live.live.reading()).line::<f64>(step);
    assert_eq!(way, Line::new(10.0, 10.0, step));
    let _ = live.set(Decibels(SILENCE));
    live.step(1, None);
    let way = LEVEL.read(live.live.reading()).line::<f64>(step);
    assert_eq!(way, Line::new(10.0, 0.0, step));
}

#[test]
fn a_key_of_the_wrong_type_never_leads_to_a_panic() {
    for number in [20_000.0, 21.0] {
        assert_eq!(WAVE.read(cutoff(number).live.reading()).now, Wave::Saw);
    }
    let silent = number(Decibels(SILENCE), Decibels(0.0), Decibels(SILENCE));
    assert_eq!(WAVE.read(silent.live.reading()).now, Wave::Sine);
}

#[test]
fn curves_that_do_not_fit_are_refused() {
    let number = Description::number(
        CUTOFF,
        "What it does.",
        Hertz(20.0)..=Hertz(99.0),
        Hertz(20.0),
    );
    let parameters = [
        number.expect("a valid range"),
        Description::switch(MUTE, "What it does.", false),
    ];
    let parameters = Descriptions::parameters(parameters).expect("different names");
    let refused = |unit, value, control| {
        let control = TimedValue::new(at(5), control);
        let points = [
            Point::new(at(5), 50.0, Shape::Linear),
            Point::new(at(5), value, Shape::Bezier(control, control)),
        ];
        let curve = Curve::new_in(unit, at(0), points).expect("a valid curve");
        let error = parameters.check_curve("cutoff", 0, curve).err();
        error.map(|error| (error.name, error.kind))
    };
    let with_name = |kind| Some(("cutoff".to_owned(), kind));
    let point = |number| {
        with_name(ValueErrorKind::Point {
            point: 1,
            number,
            low: 20.0,
            high: 99.0,
        })
    };
    assert_eq!(refused(Unit::Hertz, 99.0, 20.0), None);
    assert_eq!(refused(Unit::Hertz, 100.0, 20.0), point(100.0));
    assert_eq!(refused(Unit::Hertz, 99.0, 19.0), point(19.0));
    let (expected, given) = (Unit::Hertz, Unit::Seconds);
    assert_eq!(
        refused(given, 50.0, 50.0),
        with_name(ValueErrorKind::Unit {
            expected,
            or: None,
            given
        })
    );

    let kind = |name, place| {
        let curve = line(Unit::Hertz, 0, 1, 50.0);
        let error = parameters.check_curve(name, place, curve);
        error.expect_err("nothing that could follow").kind
    };
    assert_eq!(kind("mute", 0), ValueErrorKind::Curve);
    assert_eq!(kind("cutoff", 1), ValueErrorKind::Place { count: 1 });
    assert_eq!(kind("resonance", 0), ValueErrorKind::Name);
}

/// An application can mix up what it checked. A node still reads only what its parameter can be.
#[test]
fn what_was_checked_for_another_parameter_stays_in_the_range() {
    let voices = Description::whole(VOICES, "What it does.", 1..=8, 4).expect("a valid range");
    let mut voices = Playing::new(voices);
    let mut level = number(Decibels(SILENCE), Decibels(6.0), Decibels(SILENCE));
    let mut gain = number(Ratio(-1.0), Ratio(1.0), Ratio(1.0));

    let frequency = cutoff(20.0).parameters;
    let high = frequency.check("number", 0, &Hertz(9000.0).into());
    let high = high.expect("a possible value");
    let _ = voices.live.set(high);
    assert_eq!(voices.step(1, None), (4.0, 8.0));

    // From one unit into the silence of another there is no way at all.
    let down = [Point::new(at(500), -0.5, Shape::Exponential)];
    let down = Curve::new_in(Unit::Ratio, at(0), down).expect("a valid curve");
    let down = gain.parameters.check_curve("number", 0, down);
    let _ = level
        .live
        .follow(down.expect("in the range"), at(0), &transport());
    let (_, now) = level.step(1, None);
    assert!(now <= 6.0, "{now}");

    let silent = line(Unit::Decibels, 0, 500, SILENCE);
    let silent = level.parameters.check_curve("number", 0, silent);
    let _ = gain
        .live
        .follow(silent.expect("in the range"), at(0), &transport());
    for count in 1..5 {
        let (_, now) = gain.step(count, None);
        assert!((-1.0..=1.0).contains(&now), "{now}");
    }
}

#[test]
fn a_node_that_joins_begins_at_base_and_cv_together() {
    let mut live = cutoff(1000.0);
    let octave = Some(Cv::Moves(12.0));
    live.start(at(0), octave);
    assert_eq!(live.step(1, octave), (2000.0, 2000.0));

    // Also in the middle of a curve.
    let _ = live.follow(line(Unit::Hertz, 100, 1100, 2000.0), 100);
    live.start(at(600), octave);
    assert_eq!(live.step(7, octave), (3000.0, 3200.0));

    // Without CV and curve it stands still from the first step on.
    let mut live = cutoff(1000.0);
    live.start(at(0), None);
    assert_eq!(live.step(1, None), (1000.0, 1000.0));
}

#[test]
fn nothing_is_allocated_or_freed_while_playing() {
    let mut live = cutoff(200.0);
    let check = |start, end, to| {
        let curve = line(Unit::Hertz, start, end, to);
        let checked = cutoff(20.0).parameters.check_curve("number", 0, curve);
        checked.expect("a curve in the range")
    };
    let curves = [
        check(0, 1000, 400.0),
        check(150, 250, 900.0),
        check(300, 900, 90.0),
    ];
    let value = live.parameters.check("number", 0, &Hertz(300.0).into());
    let value = value.expect("a possible value");

    let transport = transport();
    let live = &mut live.live;
    let mut back = Vec::with_capacity(4);
    let counted = allocation_counter::measure(|| {
        let [first, second, third] = curves;
        back.push(live.follow(first, at(0), &transport));
        back.push(live.step(at(100), &transport, Some(Cv::Moves(1.0))));
        back.push(live.follow(second, at(100), &transport));
        assert!(live.step(at(200), &transport, None).is_none());
        back.push(live.step(at(300), &transport, None));
        assert!(live.follow(third, at(300), &transport).is_none());
        assert!(
            live.step(at(400), &transport, Some(Cv::Replaces(50.0, Unit::Hertz)))
                .is_none()
        );
    });
    assert_eq!((counted.count_total, counted.count_current), (0, 0));
    // The first curve was ended by the second, and that one was over.
    assert_eq!(back.iter().flatten().count(), 2);

    let mut ended = [None, None];
    let counted = allocation_counter::measure(|| {
        ended[0] = live.stop(at(450));
        ended[1] = live.set(value);
    });
    assert_eq!((counted.count_total, counted.count_current), (0, 0));
    assert!(ended[0].is_some() && ended[1].is_none());
}

/// Two curves in one unit, each with up to six points: frequencies with all shapes, or levels, of
/// which some are silent, with all but the exponential one.
fn any_curves() -> impl Strategy<Value = [Curve; 2]> {
    let level = prop_oneof![1 => Just(SILENCE), 6 => -90.0..12.0_f64].boxed();
    let frequency = (20.0..20_000.0_f64).boxed();
    prop_oneof![
        [
            any_curve(Unit::Decibels, level.clone()),
            any_curve(Unit::Decibels, level)
        ],
        [
            any_curve(Unit::Hertz, frequency.clone()),
            any_curve(Unit::Hertz, frequency)
        ],
    ]
}

fn any_curve(unit: Unit, value: BoxedStrategy<f64>) -> impl Strategy<Value = Curve> {
    let way = (0..5000_u64).prop_flat_map(|length| (Just(length), 0..=length));
    let point = (way, value.clone(), 0..5_u8, value);
    (0..5000_u64, prop::collection::vec(point, 1..=6)).prop_map(move |(start, points)| {
        let mut time = start;
        let points: Vec<_> = points
            .into_iter()
            .map(|((length, before), value, shape, control)| {
                let control = TimedValue::new(at(time + before), control);
                time += length;
                let shape = match shape {
                    0 => Shape::Hold,
                    1 => Shape::SShaped,
                    2 => Shape::Bezier(control, control),
                    3 if unit != Unit::Decibels => Shape::Exponential,
                    _ => Shape::Linear,
                };
                Point::new(at(time), value, shape)
            })
            .collect();
        Curve::new_in(unit, at(start), points).expect("a valid curve")
    })
}

/// Sends both curves when their time has come, and computes steps that end at these times.
fn play(curves: &[Curve; 2], ends: &[u64], snapshots: bool) -> Vec<(u64, u64)> {
    let mut live = match curves[0].unit() {
        Unit::Decibels => number(Decibels(SILENCE), Decibels(12.0), Decibels(-6.0)),
        _ => cutoff(440.0),
    };
    let mut waiting = curves.iter().peekable();
    let mut start = 0;
    let mut values = Vec::new();
    for &end in ends {
        while let Some(curve) = waiting.next_if(|curve| curve.start() < at(end)) {
            let _ = live.follow(curve.clone(), start);
        }
        if snapshots {
            live = live.clone();
        }
        let _ = live.compute(at(end), None);
        values.push((end, live.live.reading().now.to_bits()));
        start = end;
    }
    values
}

proptest! {
    /// One curve ends the other. Steps of any length lead to the same bits wherever two ways of
    /// cutting meet, and a copy of the state goes on like the original.
    #[test]
    fn it_does_not_matter_where_a_curve_is_cut(
        mut curves in any_curves(),
        mut cuts in prop::collection::btree_set(1..40_000_u64, 1..60),
    ) {
        curves.sort_by_key(Curve::start);
        let coarse: Vec<_> = (1..=40).map(|count| count * 1000).collect();
        let whole = play(&curves, &coarse, false);
        cuts.extend(&coarse);
        let cuts: Vec<_> = cuts.into_iter().collect();
        let cut = play(&curves, &cuts, true);
        let common: Vec<_> = cut.into_iter().filter(|(end, _)| end % 1000 == 0).collect();
        prop_assert_eq!(common, whole);
    }

}

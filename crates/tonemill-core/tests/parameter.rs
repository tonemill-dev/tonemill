//! What descriptions promise: nothing in them contradicts itself, and only what fits is taken.

use tonemill_core::data::{Content, Data, DataId, Samples, Sound};
use tonemill_core::parameter::{
    Choice, Description, DescriptionError, DescriptionErrorKind, Descriptions, Key, Kind, Name,
    Scale, Value, ValueErrorKind, Values,
};
use tonemill_core::unit::{
    Decibels, Hertz, Octaves, Plain, QuarterNotes, Rate, Ratio, Seconds, Semitones, Time, Unit,
};
use tonemill_core::{Channel, Direction, Layout, SampleRate};

const CUTOFF: Key<Hertz> = Key::new("cutoff");
const LEVEL: Key<Decibels> = Key::new("level");
const VOICES: Key<u32> = Key::new("voices");
const WAVE: Key<Wave> = Key::new("wave");
const MUTE: Key<bool> = Key::new("mute");
const ROOM: Key<DataId> = Key::new("room");
const PARTIALS: Key<DataId> = Key::new("partials");

const TIME: Key<Time> = Key::new("time");
const RATE: Key<Rate> = Key::new("rate");

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wave {
    Sine,
    Saw,
    Square,
}

impl Choice for Wave {
    const ALL: &'static [Self] = &[Self::Sine, Self::Saw, Self::Square];

    fn name(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::Saw => "saw",
            Self::Square => "square",
        }
    }
}

/// A choice whose author gave two values one name, and forgot another one in the list.
#[derive(Debug, Clone, Copy)]
struct Careless(&'static str);

impl Choice for Careless {
    const ALL: &'static [Self] = &[Self("noise"), Self("noise")];

    fn name(self) -> &'static str {
        self.0
    }
}

fn cutoff() -> Description {
    let range = Hertz(20.0)..=Hertz(20_000.0);
    Description::number(CUTOFF, "Cutoff", range, Hertz(1000.0)).expect("a valid range")
}

/// One of each kind.
fn synthesizer() -> Descriptions {
    Descriptions::parameters([
        cutoff().repeated(2),
        Description::number(LEVEL, "Level", SILENCE..=Decibels(6.0), Decibels(0.0))
            .expect("a valid range"),
        Description::whole(VOICES, "Voices", 1..=16, 8).expect("a valid range"),
        Description::choice(WAVE, "Wave", Wave::Saw).expect("different names"),
        Description::switch(MUTE, "Mute", true),
    ])
    .expect("different names")
}

fn reverb_settings() -> [Description; 2] {
    let meaning = "Ratio and level of each".to_owned();
    [
        Description::data(ROOM, "Room", Content::Sound),
        Description::data(PARTIALS, "Partials", Content::Numbers { meaning }),
    ]
}

/// Up to 2 seconds or 8 quarter notes, from these ends.
fn time(seconds: f64, quarter_notes: f64, default: Time) -> Result<Description, DescriptionError> {
    let seconds = Seconds(seconds)..=Seconds(2.0);
    let quarter_notes = QuarterNotes(quarter_notes)..=QuarterNotes(8.0);
    Description::time(TIME, "Time", seconds, quarter_notes, default)
}

/// Up to 20 Hz, with cycles of up to 8 quarter notes, from these ends.
fn rate(hertz: f64, quarter_notes: f64) -> Result<Description, DescriptionError> {
    let hertz = Hertz(hertz)..=Hertz(20.0);
    let quarter_notes = QuarterNotes(quarter_notes)..=QuarterNotes(8.0);
    Description::rate(RATE, "Rate", hertz, quarter_notes, Rate::Hertz(1.0))
}

/// Why a description was refused.
fn wrong(result: Result<Description, DescriptionError>) -> DescriptionErrorKind {
    result.expect_err("something is wrong").kind
}

/// What the synthesizer says about a value for the parameter of this name.
fn check(name: &str, value: impl Into<Value>) -> Result<(), ValueErrorKind> {
    let mut values = Values::new();
    values.insert_by_name(name, 0, value.into());
    match synthesizer().complete(&values) {
        Ok(_) => Ok(()),
        Err(refused) => Err(refused.errors()[0].kind.clone()),
    }
}

#[test]
fn a_program_that_knows_no_node_learns_all_it_needs() {
    let description = cutoff().logarithmic().expect("a range above zero");
    assert_eq!(description.text(), "Cutoff");
    let Kind::Number(number) = description.kind() else {
        panic!("{description:?} is a number");
    };
    assert_eq!((number.low, number.high), (20.0, 20_000.0));
    assert_eq!(
        (number.unit, number.moved_by),
        (Unit::Hertz, Unit::Semitones)
    );
    assert_eq!(number.scale, Scale::Logarithmic);
    assert_eq!(description.default_value(0), Some(&Hertz(1000.0).into()));
    assert_eq!(description.default_value(1), None);

    let all = synthesizer();
    let in_order: Vec<_> = all.iter().map(|one| (one.name(), one.count())).collect();
    let expected = [
        ("cutoff", Some(2)),
        ("level", None),
        ("voices", None),
        ("wave", None),
        ("mute", None),
    ];
    assert_eq!(in_order, expected);
    let Some(Kind::Choice { names, .. }) = all.get("wave").map(Description::kind) else {
        panic!("a wave is a choice");
    };
    assert_eq!(names, &["sine", "saw", "square"]);
}

#[test]
fn an_author_chooses_what_moves_a_number() {
    let moved = cutoff().moved_by(Unit::Octaves).expect("octaves fit hertz");
    assert!(matches!(moved.kind(), Kind::Number(number) if number.moved_by == Unit::Octaves));
    let (unit, by) = (Unit::Hertz, Unit::Decibels);
    assert_eq!(
        wrong(cutoff().moved_by(by)),
        DescriptionErrorKind::Movement { unit, by }
    );
}

#[test]
fn a_range_without_end_or_without_values_is_refused() {
    let number = |low, high, default| {
        let range = Decibels(low)..=Decibels(high);
        Description::number(LEVEL, "What it does.", range, Decibels(default))
    };
    let infinity = f64::INFINITY;
    assert!(number(-1.0, -1.0, -1.0).is_ok());
    for (low, high) in [
        (1.0, 0.0),
        (0.0, infinity),
        (f64::NAN, 0.0),
        (0.0, f64::NAN),
        (-infinity, -infinity),
    ] {
        let kind = wrong(number(low, high, low));
        assert!(
            matches!(kind, DescriptionErrorKind::Range { .. }),
            "{low} to {high}: {kind:?}"
        );
    }
    for default in [-1.5, 0.5, f64::NAN] {
        let kind = wrong(number(-1.0, 0.0, default));
        assert!(
            matches!(kind, DescriptionErrorKind::Default { place: 0, .. }),
            "{default}: {kind:?}"
        );
    }

    // Only a level has a silence.
    let range = Ratio(-infinity)..=Ratio(1.0);
    let ratio = Description::number(Key::new("gain"), "What it does.", range, Ratio(1.0));
    assert!(matches!(wrong(ratio), DescriptionErrorKind::Range { .. }));

    let whole = |range, default| Description::whole(VOICES, "What it does.", range, default);
    assert!(whole(3..=3, 3).is_ok());
    #[expect(clippy::reversed_empty_ranges, reason = "it is what is refused")]
    let empty = whole(4..=3, 3);
    let (low, high) = (4.0, 3.0);
    assert_eq!(wrong(empty), DescriptionErrorKind::Range { low, high });
    let default = wrong(whole(1..=3, 4));
    assert!(matches!(default, DescriptionErrorKind::Default { .. }));
}

#[test]
fn only_numbers_above_zero_have_a_logarithm() {
    let time = |low| {
        let range = Seconds(low)..=Seconds(2.0);
        Description::number(Key::new("time"), "What it does.", range, Seconds(1.0))?.logarithmic()
    };
    assert!(time(0.001).is_ok());
    let low = 0.0;
    assert_eq!(wrong(time(low)), DescriptionErrorKind::Logarithm { low });
    let switch = Description::switch(MUTE, "What it does.", false);
    let only_for_numbers = DescriptionErrorKind::OnlyForNumbers;
    assert_eq!(wrong(switch.clone().logarithmic()), only_for_numbers);
    assert_eq!(wrong(switch.moved_by(Unit::Plain)), only_for_numbers);
}

/// The step of a number in each of its units.
fn steps(description: &Description) -> Vec<Option<(f64, Unit)>> {
    let numbers = description.kind().numbers();
    let steps = numbers.map(|number| number.step.map(|step| (step.size, step.unit)));
    steps.collect()
}

#[test]
fn a_node_can_suggest_a_step_in_a_unit_that_makes_sense() {
    assert_eq!(steps(&cutoff()), [None]);
    // A frequency is shown in hertz and moved by intervals.
    let hertz = cutoff().in_steps_of(Hertz(10.0)).expect("it fits");
    assert_eq!(steps(&hertz), [Some((10.0, Unit::Hertz))]);
    let interval = cutoff().in_steps_of(Semitones(1.0)).expect("it fits");
    assert_eq!(steps(&interval), [Some((1.0, Unit::Semitones))]);
    // From silence, and from 0, there is room for every step.
    let level = Description::number(
        LEVEL,
        "What it does.",
        SILENCE..=Decibels(6.0),
        Decibels(0.0),
    );
    let level = level.and_then(|level| level.in_steps_of(Decibels(0.1)));
    let step = Some((0.1, Unit::Decibels));
    assert_eq!(steps(&level.expect("it fits")), [step]);

    // Only the unit of the step has one, or both if it moves both.
    let time = || time(0.0, 0.0, Time::Seconds(1.0)).expect("valid ranges");
    let on_the_clock = time().in_steps_of(Seconds(0.01)).expect("it fits");
    assert_eq!(steps(&on_the_clock), [Some((0.01, Unit::Seconds)), None]);
    let in_the_music = time().in_steps_of(QuarterNotes(0.5)).expect("it fits");
    assert_eq!(
        steps(&in_the_music),
        [None, Some((0.5, Unit::QuarterNotes))]
    );
    let octave = Some((1.0, Unit::Octaves));
    let both = time().in_steps_of(Octaves(1.0)).expect("it fits");
    assert_eq!(steps(&both), [octave, octave]);
    let rate = rate(0.0, 1.0).and_then(|rate| rate.in_steps_of(Hertz(0.1)));
    let step = Some((0.1, Unit::Hertz));
    assert_eq!(steps(&rate.expect("it fits")), [step, None]);

    // Nothing holds a value to it.
    let own = Descriptions::parameters([interval]).expect("one name");
    assert!(own.check("cutoff", 0, &Hertz(1234.5).into()).is_ok());
}

#[test]
fn a_step_that_makes_no_sense_is_refused() {
    let refused = |size, unit| DescriptionErrorKind::Step { size, unit };
    for size in [0.0, -1.0, 20_000.0, f64::INFINITY] {
        let step = cutoff().in_steps_of(Hertz(size));
        assert_eq!(wrong(step), refused(size, Unit::Hertz));
    }
    let step = wrong(cutoff().in_steps_of(Semitones(f64::NAN)));
    assert!(matches!(step, DescriptionErrorKind::Step { .. }));
    // As far as the range goes, and no further. It has about 9.97 octaves.
    assert!(cutoff().in_steps_of(Hertz(19_980.0)).is_ok());
    assert!(cutoff().in_steps_of(Octaves(9.9)).is_ok());
    let too_far = wrong(cutoff().in_steps_of(Octaves(10.0)));
    assert_eq!(too_far, refused(10.0, Unit::Octaves));
    assert!(cutoff().in_steps_of(Semitones(119.0)).is_ok());
    let too_far = wrong(cutoff().in_steps_of(Semitones(120.0)));
    assert_eq!(too_far, refused(120.0, Unit::Semitones));
    let endless = Description::number(
        LEVEL,
        "What it does.",
        SILENCE..=Decibels(6.0),
        Decibels(0.0),
    );
    let endless = endless.and_then(|level| level.in_steps_of(Decibels(f64::INFINITY)));
    assert!(matches!(wrong(endless), DescriptionErrorKind::Step { .. }));

    let (unit, by) = (Unit::Hertz, Unit::Decibels);
    let other_unit = wrong(cutoff().in_steps_of(Decibels(1.0)));
    assert_eq!(other_unit, DescriptionErrorKind::Movement { unit, by });
    let time = time(0.0, 0.0, Time::Seconds(1.0)).expect("valid ranges");
    let other_unit = wrong(time.in_steps_of(Hertz(1.0)));
    assert!(matches!(other_unit, DescriptionErrorKind::Movement { .. }));
    let switch = Description::switch(MUTE, "What it does.", false).in_steps_of(Plain(1.0));
    assert_eq!(wrong(switch), DescriptionErrorKind::OnlyForNumbers);
}

#[test]
fn a_time_and_a_rate_have_a_range_in_each_unit() {
    let default = Time::QuarterNotes(0.5);
    let time = time(0.25, 0.125, default).and_then(Description::logarithmic);
    let rate = rate(0.5, 0.25);
    let (time, rate) = (time.expect("above zero"), rate.expect("valid ranges"));
    let ranges = |description: &Description| {
        let numbers = description.kind().numbers();
        let ranges = numbers.map(|number| {
            assert_eq!(number.moved_by, Unit::Octaves);
            (number.unit, number.low, number.high, number.scale)
        });
        ranges.collect::<Vec<_>>()
    };
    let logarithmic = [
        (Unit::Seconds, 0.25, 2.0, Scale::Logarithmic),
        (Unit::QuarterNotes, 0.125, 8.0, Scale::Logarithmic),
    ];
    assert_eq!(ranges(&time), logarithmic);
    let linear = [
        (Unit::Hertz, 0.5, 20.0, Scale::Linear),
        (Unit::QuarterNotes, 0.25, 8.0, Scale::Linear),
    ];
    assert_eq!(ranges(&rate), linear);
    // A number has one, and what is counted or chosen has none.
    assert_eq!(cutoff().kind().numbers().count(), 1);
    let all = synthesizer();
    let voices = all.get("voices").expect("it is there");
    assert_eq!(voices.kind().numbers().count(), 0);

    let own = Descriptions::parameters([time.repeated(2)]).expect("one name");
    let values = Values::new().with(TIME.at(1), Seconds(2.0).into());
    let values = own.complete(&values).expect("at the end of the range");
    assert_eq!(values.get(TIME), Ok(default));
    assert_eq!(values.get(TIME.at(1)), Ok(Time::Seconds(2.0)));
    let given = Unit::Hertz;
    let (expected, or) = (Unit::Seconds, Some(Unit::QuarterNotes));
    let wrong = Values::new().with(Key::new("time"), Hertz(1.0));
    let refused = own.complete(&wrong).expect_err("a time is no frequency");
    let kind = ValueErrorKind::Unit {
        expected,
        or,
        given,
    };
    assert_eq!(refused.errors()[0].kind, kind);
    assert_eq!(wrong.get(TIME).expect_err("the same").kind, kind);
    let wrong = Values::new().with(Key::new("time"), true);
    assert_eq!(
        wrong.get(TIME).expect_err("on is no time").kind,
        ValueErrorKind::Kind
    );
}

#[test]
fn a_time_and_a_rate_that_make_no_sense_are_refused() {
    let default = Time::Seconds(1.0);
    assert!(time(0.0, 0.0, default).is_ok());
    let is_range = |result, low, high| {
        assert_eq!(wrong(result), DescriptionErrorKind::Range { low, high });
    };
    is_range(time(-1.0, 0.0, default), -1.0, 2.0);
    is_range(time(0.0, -1.0, default), -1.0, 8.0);
    is_range(time(3.0, 0.0, default), 3.0, 2.0);
    is_range(time(0.0, 9.0, default), 9.0, 8.0);
    is_range(rate(-1.0, 1.0), -1.0, 20.0);
    // Something can stand still, but no cycle takes no time.
    assert!(rate(0.0, 1.0).is_ok());
    assert_eq!(wrong(rate(0.0, 0.0)), DescriptionErrorKind::Cycle);
    for default in [Time::Seconds(2.5), Time::QuarterNotes(8.5)] {
        let kind = wrong(time(0.0, 0.0, default));
        assert!(matches!(kind, DescriptionErrorKind::Default { .. }));
    }

    let low = 0.0;
    for (seconds, quarter_notes) in [(low, 1.0), (1.0, low)] {
        let time = time(seconds, quarter_notes, default).expect("valid ranges");
        let no_logarithm = DescriptionErrorKind::Logarithm { low };
        assert_eq!(wrong(time.logarithmic()), no_logarithm);
    }
    let rate = rate(0.0, 1.0).expect("valid ranges");
    assert_eq!(rate.clone().moved_by(Unit::Octaves), Ok(rate.clone()));
    let (unit, by) = (Unit::QuarterNotes, Unit::Semitones);
    let movement = DescriptionErrorKind::Movement { unit, by };
    assert_eq!(wrong(rate.moved_by(by)), movement);
}

#[test]
fn a_name_means_one_thing() {
    let twice = Description::choice(Key::new("careless"), "What it does.", Careless("noise"));
    assert_eq!(
        wrong(twice),
        DescriptionErrorKind::Choice("noise".to_owned())
    );
    let error = Descriptions::parameters([cutoff(), cutoff()]).expect_err("one name for two");
    assert_eq!(
        (error.name.as_str(), error.kind),
        ("cutoff", DescriptionErrorKind::Name)
    );
}

#[test]
fn what_does_not_explain_itself_is_refused() {
    for text in ["", " \n"] {
        let silent = || [cutoff(), Description::switch(MUTE, text, false)];
        for all in [
            Descriptions::settings(silent()),
            Descriptions::parameters(silent()),
        ] {
            let error = all.expect_err("nothing to read");
            assert_eq!(
                (error.name.as_str(), error.kind),
                ("mute", DescriptionErrorKind::Text)
            );
        }
    }
}

#[test]
fn a_default_that_is_not_in_the_list_is_refused() {
    #[derive(Debug, Clone, Copy)]
    struct Forgetful(&'static str);

    impl Choice for Forgetful {
        const ALL: &'static [Self] = &[Self("known")];

        fn name(self) -> &'static str {
            self.0
        }
    }

    let forgotten = Description::choice(
        Key::new("forgetful"),
        "What it does.",
        Forgetful("forgotten"),
    );
    let error = ValueErrorKind::Choice("forgotten".to_owned());
    assert_eq!(
        wrong(forgotten),
        DescriptionErrorKind::Default { place: 0, error }
    );
}

#[test]
fn values_at_both_ends_are_taken_and_those_beyond_refused() {
    for number in [20.0, 20_000.0] {
        assert_eq!(check("cutoff", Hertz(number)), Ok(()));
    }
    for number in [19.9, 20_000.1, f64::NAN, f64::NEG_INFINITY] {
        let refused = check("cutoff", Hertz(number));
        assert!(
            matches!(refused, Err(ValueErrorKind::Range { .. })),
            "{number}: {refused:?}"
        );
    }
    assert_eq!(check("level", SILENCE), Ok(()));
    assert_eq!(check("wave", Wave::Sine), Ok(()));
    assert_eq!(check("wave", Wave::Square), Ok(()));
    assert_eq!(check("mute", false), Ok(()));

    for number in [1_u32, 16] {
        assert_eq!(check("voices", number), Ok(()));
    }
    for number in [0, 17, i64::MIN, i64::MAX] {
        let refused = check("voices", Value::Whole(number));
        assert!(
            matches!(refused, Err(ValueErrorKind::Range { .. })),
            "{number}: {refused:?}"
        );
    }
}

#[test]
fn values_of_another_kind_or_unit_are_refused() {
    let (expected, given) = (Unit::Hertz, Unit::Decibels);
    assert_eq!(
        check("cutoff", Decibels(100.0)),
        Err(ValueErrorKind::Unit {
            expected,
            or: None,
            given
        })
    );
    assert_eq!(check("cutoff", 100_u32), Err(ValueErrorKind::Kind));
    assert_eq!(check("mute", 1_u32), Err(ValueErrorKind::Kind));
    assert_eq!(check("mute", DataId::new(1)), Err(ValueErrorKind::Kind));
    let noise = "noise".to_owned();
    assert_eq!(
        check("wave", Value::Choice(noise.clone())),
        Err(ValueErrorKind::Choice(noise))
    );
}

#[test]
fn a_setting_can_decide_the_unit() {
    let constant = Description::number_in(Unit::Octaves, Name("value"), "Value", -1.0..=1.0, 0.0);
    let constant = Descriptions::parameters(constant).expect("one name");
    let octaves = Values::new().with(Key::new("value"), Octaves(1.0));
    assert!(constant.complete(&octaves).is_ok());
    let plain = Values::new().with(Key::new("value"), Plain(1.0));
    assert!(constant.complete(&plain).is_err());
}

/// An author asks for settings with `?`, and whoever made a mistake learns which one it was.
#[test]
fn a_description_can_depend_on_settings() {
    fn parameters(settings: &Values) -> Result<Descriptions, DescriptionError> {
        Descriptions::parameters([cutoff().repeated(settings.get(VOICES)?)])
    }
    let three = parameters(&Values::new().with(VOICES, 3)).expect("a setting");
    assert_eq!(three.get("cutoff").and_then(Description::count), Some(3));
    let error = parameters(&Values::new()).expect_err("no setting");
    assert_eq!(error.name, "voices");
    assert_eq!(
        error.kind,
        DescriptionErrorKind::Setting(ValueErrorKind::Missing)
    );
}

#[test]
fn what_is_missing_takes_its_default() {
    let given = Values::new()
        .with(CUTOFF.at(1), Hertz(200.0))
        .with(WAVE, Wave::Square);
    let complete = synthesizer().complete(&given).expect("values that fit");
    assert_eq!(complete.get(CUTOFF), Ok(Hertz(1000.0)));
    assert_eq!(complete.get(CUTOFF.at(1)), Ok(Hertz(200.0)));
    assert_eq!(complete.get(LEVEL), Ok(Decibels(0.0)));
    assert_eq!(complete.get(VOICES), Ok(8));
    assert_eq!(complete.get(WAVE), Ok(Wave::Square));
    assert_eq!(complete.get(MUTE), Ok(true));
    assert_eq!(complete.iter().count(), 6);
    // Complete ones stay as they are.
    assert_eq!(synthesizer().complete(&complete), Ok(complete));
}

#[test]
fn each_band_has_a_frequency_of_its_own() {
    let bands = [Hertz(100.0), Hertz(1000.0), Hertz(8000.0)];
    let bands = cutoff().repeated_with(bands).expect("in the range");
    assert_eq!(bands.count(), Some(3));
    let bands = Descriptions::parameters([bands]).expect("one name");
    let given = Values::new().with(CUTOFF.at(1), Hertz(700.0));
    let complete = bands.complete(&given).expect("values that fit");
    let values = [0, 1, 2].map(|place| complete.get(CUTOFF.at(place)));
    assert_eq!(values, [100.0, 700.0, 8000.0].map(|hertz| Ok(Hertz(hertz))));

    let below = wrong(cutoff().repeated_with([Hertz(100.0), Hertz(0.0)]));
    assert!(
        matches!(
            below,
            DescriptionErrorKind::Default {
                place: 1,
                error: ValueErrorKind::Range { .. }
            }
        ),
        "{below:?}"
    );
    let other_unit = wrong(cutoff().repeated_with([Decibels(100.0)]));
    assert!(
        matches!(
            other_unit,
            DescriptionErrorKind::Default {
                place: 0,
                error: ValueErrorKind::Unit { .. }
            }
        ),
        "{other_unit:?}"
    );
}

#[test]
fn a_node_without_bands_has_no_values_for_them() {
    let none = Descriptions::parameters([cutoff().repeated(0)]).expect("one name");
    assert_eq!(none.complete(&Values::new()), Ok(Values::new()));
}

#[test]
fn every_value_that_does_not_fit_is_named_at_once() {
    let given = Values::new()
        .with(CUTOFF.at(1), Hertz(200.0))
        .with(CUTOFF.at(2), Hertz(200.0))
        .with(LEVEL, Decibels(7.0))
        .with(Key::new("colour"), true);
    let refused = synthesizer()
        .complete(&given)
        .expect_err("three do not fit");
    let reasons: Vec<_> = refused
        .errors()
        .iter()
        .map(|one| (one.name.as_str(), one.place, &one.kind))
        .collect();
    let level = ValueErrorKind::Range {
        number: 7.0,
        low: f64::NEG_INFINITY,
        high: 6.0,
    };
    assert_eq!(
        reasons,
        [
            ("colour", 0, &ValueErrorKind::Name),
            ("cutoff", 2, &ValueErrorKind::Place { count: 2 }),
            ("level", 0, &level),
        ]
    );
}

#[test]
fn a_value_of_another_type_does_not_look_like_a_missing_one() {
    let mut values = Values::new();
    let missing = values.get(CUTOFF.at(3)).expect_err("nothing is there");
    assert_eq!((missing.name.as_str(), missing.place), ("cutoff", 3));
    assert_eq!(missing.kind, ValueErrorKind::Missing);

    values.insert_by_name("cutoff", 0, Decibels(3.0).into());
    let (expected, given) = (Unit::Hertz, Unit::Decibels);
    assert_eq!(
        values.get(CUTOFF).expect_err("decibels").kind,
        ValueErrorKind::Unit {
            expected,
            or: None,
            given
        }
    );
    values.insert_by_name("cutoff", 0, Value::Whole(3));
    assert_eq!(
        values.get(CUTOFF).expect_err("a whole number").kind,
        ValueErrorKind::Kind
    );

    let replaced = values.insert(CUTOFF, Hertz(30.0));
    assert_eq!(replaced, Some(Value::Whole(3)));
    assert_eq!(values.get(CUTOFF), Ok(Hertz(30.0)));
    assert!(values.get(Key::<i32>::new("cutoff")).is_err());
    assert!(values.get(Key::<bool>::new("cutoff")).is_err());
    assert!(values.get(Key::<Wave>::new("cutoff")).is_err());
    assert!(values.get(Key::<DataId>::new("cutoff")).is_err());

    values.insert_by_name("wave", 0, Value::Choice("noise".to_owned()));
    assert_eq!(
        values.get(WAVE).expect_err("no such wave").kind,
        ValueErrorKind::Choice("noise".to_owned())
    );
}

#[test]
fn a_count_is_never_below_zero() {
    let transpose = Key::<i32>::new("transpose");
    let values = Values::new().with(transpose, -12).with(VOICES, u32::MAX);
    assert_eq!(values.get(transpose), Ok(-12));
    assert_eq!(values.get(VOICES), Ok(u32::MAX));
    let count = values.get(Key::<u32>::new("transpose"));
    assert_eq!(
        count.expect_err("below zero").kind,
        ValueErrorKind::Whole(-12)
    );
}

#[test]
fn only_a_setting_names_data() {
    let refused = Descriptions::parameters(reverb_settings()).expect_err("data");
    assert_eq!(
        (refused.name.as_str(), refused.kind),
        ("room", DescriptionErrorKind::OnlyASetting)
    );
    let settings = Descriptions::settings(reverb_settings()).expect("different names");
    let given = Values::new().with(ROOM, DataId::new(7));
    let complete = settings.complete(&given).expect("an id for data");
    assert_eq!(complete.get(ROOM), Ok(DataId::new(7)));
    // Data has no default.
    let missing = complete.get(PARTIALS).expect_err("nothing to read");
    assert_eq!(missing.kind, ValueErrorKind::Missing);

    let number = Values::new().with(Key::new("room"), 7_u32);
    let refused = settings.complete(&number).expect_err("a number");
    assert_eq!(refused.errors()[0].kind, ValueErrorKind::Kind);
}

#[test]
fn only_a_setting_names_a_layout() {
    const LAYOUT: Key<Layout> = Key::new("layout");
    let layout = || Description::layout(LAYOUT, "Layout", Layout::stereo());
    let refused = Descriptions::parameters([layout()]).expect_err("a layout");
    assert_eq!(
        (refused.name.as_str(), refused.kind),
        ("layout", DescriptionErrorKind::OnlyASetting)
    );
    let settings = Descriptions::settings([layout()]).expect("one name");
    let complete = |values| settings.complete(&values);
    let default = complete(Values::new()).expect("nothing is wrong");
    assert_eq!(default.get(LAYOUT), Ok(Layout::stereo()));

    let front = |azimuth| Channel::front(Direction::new(azimuth, 0.0));
    let own = Layout::new([front(45.0), front(-45.0)]).expect("a valid layout");
    let given = complete(Values::new().with(LAYOUT, own.clone())).expect("any layout");
    assert_eq!(given.get(LAYOUT), Ok(own));

    let number = Values::new().with(Key::new("layout"), 2_u32);
    let refused = complete(number).expect_err("a number");
    assert_eq!(refused.errors()[0].kind, ValueErrorKind::Kind);
}

#[test]
fn a_setting_for_data_says_what_it_should_hold() {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let sound = Sound::new(rate, Samples::Single(vec![[0.0].into()]));
    let sound = Data::Sound(sound.expect("a valid sound"));
    let numbers = Data::Numbers([1.0, 2.76].into());
    let [room, partials] = reverb_settings();
    let fits = |setting: &Description, data| match setting.kind() {
        Kind::Data(content) => content.fits(data),
        _ => false,
    };
    assert!(fits(&room, &sound) && !fits(&room, &numbers));
    assert!(fits(&partials, &numbers) && !fits(&partials, &sound));
}

#[test]
fn a_key_says_what_it_stands_for() {
    let third = CUTOFF.at(2);
    assert_eq!((third.name(), third.place()), ("cutoff", 2));
    assert_eq!(CUTOFF.place(), 0);
}

/// Whoever reads a message finds which parameter it is about, and what does not fit.
#[test]
fn messages_name_what_is_wrong() {
    let contains = |message: String, parts: &[&str]| {
        for part in parts {
            assert!(message.contains(part), "{part} is not in: {message}");
        }
    };

    let values = Values::new()
        .with(CUTOFF.at(41), Hertz(200.0))
        .with(LEVEL, Decibels(7.5))
        .with(Key::new("voices"), Seconds(1.0))
        .with(Key::new("wave"), Careless("noise"));
    let refused = synthesizer().complete(&values).expect_err("none fits");
    let message = |index: usize| refused.errors()[index].to_string();
    contains(message(0), &["cutoff", "41", "2"]);
    contains(message(1), &["level", "7.5", "-inf", "6"]);
    contains(message(3), &["wave", "noise"]);
    let all: Vec<_> = refused.errors().iter().map(ToString::to_string).collect();
    assert_eq!(refused.to_string(), all.join("; "));
    contains(format!("{:?}", CUTOFF.at(3)), &["cutoff", "3"]);
    let unit = values.get(Key::<Hertz>::new("level"));
    contains(
        unit.expect_err("another unit").to_string(),
        &["level", "hertz", "decibels"],
    );
    let whole = Values::new().with(Key::new("count"), -12);
    let whole = whole.get(Key::<u32>::new("count"));
    contains(
        whole.expect_err("below zero").to_string(),
        &["count", "-12"],
    );

    let message = |result: Result<Description, DescriptionError>| {
        result.expect_err("something is wrong").to_string()
    };
    let range = Description::number(CUTOFF, "What it does.", Hertz(3.5)..=Hertz(2.5), Hertz(3.0));
    contains(message(range), &["cutoff", "3.5", "2.5"]);
    let default = cutoff().repeated_with([Hertz(30.0), Hertz(1.5)]);
    contains(message(default), &["cutoff", "place 1", "1.5"]);
    let movement = cutoff().moved_by(Unit::Decibels);
    contains(message(movement), &["cutoff", "hertz", "decibels"]);
    let twice = Description::choice(Key::new("careless"), "What it does.", Careless("noise"));
    contains(message(twice), &["careless", "noise"]);
    let setting = DescriptionError::from(values.get(MUTE).expect_err("missing"));
    contains(setting.to_string(), &["mute"]);
}

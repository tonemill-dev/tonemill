//! What a unit promises: who can move whom, and that no two are the same.

use std::collections::BTreeSet;

use tonemill_core::unit::{
    Decibels, Degrees, Hertz, NoteValue, Octaves, Plain, Quantity, QuarterNotes, Ratio, Seconds,
    Semitones, Unit,
};

const UNITS: [Unit; 9] = [
    Plain::UNIT,
    Hertz::UNIT,
    Decibels::UNIT,
    Seconds::UNIT,
    QuarterNotes::UNIT,
    Semitones::UNIT,
    Octaves::UNIT,
    Degrees::UNIT,
    Ratio::UNIT,
];

#[test]
fn every_unit_has_a_type_and_a_name_of_its_own() {
    assert_eq!(BTreeSet::from(UNITS).len(), UNITS.len());
    let names: BTreeSet<_> = UNITS.iter().map(ToString::to_string).collect();
    assert_eq!(names.len(), UNITS.len());
    assert_eq!(Unit::QuarterNotes.to_string(), "quarter notes");
}

#[test]
fn only_what_sounds_even_can_move_a_number() {
    for unit in UNITS {
        let movers: Vec<_> = UNITS
            .into_iter()
            .filter(|&by| unit.can_be_moved_by(by))
            .collect();
        let expected = match unit {
            Unit::Hertz => vec![Unit::Semitones, Unit::Octaves],
            Unit::Seconds | Unit::QuarterNotes => vec![Unit::Octaves],
            own => vec![own],
        };
        assert_eq!(movers, expected, "{unit}");
        assert_eq!(unit.moved_by(), expected[0], "{unit}");
    }
}

#[test]
fn a_level_in_decibels_is_a_gain() {
    let gain = |decibels| Ratio::from(Decibels(decibels)).0;
    assert_eq!(gain(0.0), 1.0);
    assert_eq!(gain(20.0), 10.0);
    assert!((gain(-6.0) - 0.501_187_233_627).abs() < 1e-12);
    assert_eq!(gain(f64::NEG_INFINITY), 0.0);

    let level = |gain| Decibels::from(Ratio(gain)).0;
    assert_eq!(level(1.0), 0.0);
    assert_eq!(level(10.0), 20.0);
    assert!((level(gain(-6.0)) + 6.0).abs() < 1e-12);
    assert_eq!(level(0.0), f64::NEG_INFINITY);
    // What is turned over is as loud.
    assert_eq!(level(-10.0), 20.0);
}

#[test]
fn note_values_have_the_names_that_musicians_know() {
    let names = NoteValue::ALL.map(|value| value.to_string());
    let expected = [
        "1/64T", "1/64", "1/32T", "1/64D", "1/32", "1/16T", "1/32D", "1/16", "1/8T", "1/16D",
        "1/8", "1/4T", "1/8D", "1/4", "1/2T", "1/4D", "1/2", "1/1T", "1/2D", "1/1", "1/1D",
    ];
    assert_eq!(names, expected);
    assert!(NoteValue::ALL.is_sorted_by_key(|value| value.length().0));
    for (name, length) in [
        ("1/1", 4.0),
        ("1/4", 1.0),
        ("1/64", 0.0625),
        ("1/8D", 0.75),
        ("1/1D", 6.0),
        ("1/1T", 8.0 / 3.0),
        ("1/8T", 1.0 / 3.0),
        ("1/16T", 1.0 / 6.0),
    ] {
        let value: NoteValue = name.parse().expect("a name");
        assert_eq!(value.length(), QuarterNotes(length), "{name}");
    }
}

#[test]
fn a_length_finds_its_name_and_a_name_its_length() {
    for value in NoteValue::ALL {
        assert_eq!(NoteValue::of(value.length()), Some(value));
        assert_eq!(value.to_string().parse(), Ok(value));
    }
    for length in [0.0, -1.0, 0.8, 5.0, 8.0, 0.333, f64::NAN] {
        assert_eq!(NoteValue::of(QuarterNotes(length)), None, "{length}");
    }
}

#[test]
fn other_fractions_of_a_whole_note_are_read_as_well() {
    let read = |text: &str| text.parse::<NoteValue>().expect("a fraction");
    // The same length has the same name, however it was written.
    for (text, name) in [
        ("3/16", "1/8D"),
        ("4/16", "1/4"),
        ("1/12", "1/8T"),
        ("2/4D", "1/2D"),
    ] {
        assert_eq!(read(text).to_string(), name, "{text}");
    }
    // These have none, and are written as what they are.
    for (text, length) in [
        ("5/16", 1.25),
        ("2/1", 8.0),
        ("1/128", 0.03125),
        ("7/8", 3.5),
    ] {
        let value = read(text);
        assert_eq!(value.length(), QuarterNotes(length));
        assert_eq!(value.to_string(), text);
        assert_eq!(NoteValue::of(value.length()), None);
    }
    assert_eq!(read("3/16T"), read("1/8"));

    for text in [
        "",
        "/",
        "1",
        "1/",
        "/8",
        "0/8",
        "1/0",
        "-1/8",
        "1/8d",
        "1/8DT",
        "1/8/2",
        " 1/8",
        "0.5/8",
        "D",
        "4294967295/1D",
        "1/99999999999",
    ] {
        let refused = text.parse::<NoteValue>().expect_err(text).to_string();
        assert!(refused.contains("1/8D"), "{refused}");
    }
}

//! What a unit promises: who can move whom, and that no two are the same.

use std::collections::BTreeSet;

use tonemill_core::unit::{
    Decibels, Degrees, Hertz, Octaves, Plain, Quantity, QuarterNotes, Ratio, Seconds, Semitones,
    Unit,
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

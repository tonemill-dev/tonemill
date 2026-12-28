//! What the promises about notes and chords mean.

use proptest::prelude::*;
use tonemill_core::{
    Amount, Chord, ChordError, ControlStep, Flicks, Note, NoteAction, NoteBuffer, NoteChange,
    NoteEvent, NoteId, NoteOrigin, Pitch, PitchClass, SampleRate,
};

fn pitch(semitones: f64) -> Pitch {
    Pitch::new(semitones).expect("in range")
}

fn amount(amount: f64) -> Amount {
    Amount::new(amount).expect("from 0 to 1")
}

fn start(sample: u64, id: u64) -> NoteEvent {
    let action = NoteAction::Start {
        id: NoteId(id),
        pitch: pitch(60.0),
        velocity: amount(0.75),
    };
    NoteEvent::new(sample, action)
}

fn end(sample: u64, id: u64) -> NoteEvent {
    let action = NoteAction::End {
        id: NoteId(id),
        velocity: amount(0.25),
    };
    NoteEvent::new(sample, action)
}

fn change(sample: u64, id: u64, to: NoteChange, samples: u64) -> NoteEvent {
    let action = NoteAction::Change {
        id: NoteId(id),
        to,
        over: Flicks::from_sample(samples, rate()),
    };
    NoteEvent::new(sample, action)
}

fn all_end(sample: u64) -> NoteEvent {
    NoteEvent::new(sample, NoteAction::AllEnd)
}

fn input(input: u16, number: u32) -> NoteOrigin {
    NoteOrigin::Input { input, number }
}

/// The same event, as the graph hands it to a node.
fn through(origin: NoteOrigin, mut event: NoteEvent) -> NoteEvent {
    event.origin = origin;
    event
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// The note that begins with the first event, and how it was released, if one of the others did.
fn play(events: &[NoteEvent]) -> (Note, Option<Amount>) {
    let step = ControlStep::for_rate(rate());
    let mut note = Note::start(&events[0]).expect("a start");
    let end = events[1..]
        .iter()
        .find_map(|event| note.hear(event, rate(), step));
    (note, end)
}

#[test]
fn a_note_starts_as_it_was_struck_without_pressure_and_with_a_neutral_timbre() {
    let (note, end) = play(&[start(100, 7)]);
    assert_eq!(end, None);
    assert_eq!((note.id(), note.velocity()), (NoteId(7), amount(0.75)));
    assert_eq!(note.pitch(100).semitones(), 60.0);
    assert_eq!(note.pressure(100), Amount::ZERO);
    assert_eq!(note.timbre(100), Amount::HALF);
}

#[test]
fn a_note_ends_with_its_own_end_with_that_of_all_and_with_a_second_start() {
    let released = |event| play(&[start(0, 7), event]).1;
    assert_eq!(released(end(50, 7)), Some(amount(0.25)));
    assert_eq!(released(end(50, 8)), None);
    assert_eq!(released(start(50, 7)), Some(Amount::HALF));
    assert_eq!(released(start(50, 8)), None);
    assert_eq!(released(all_end(50)), Some(Amount::HALF));
}

#[test]
fn a_note_reacts_only_to_events_from_its_own_origin() {
    let origins = [
        NoteOrigin::Application,
        input(0, 0),
        input(1, 0),
        input(1, 7),
    ];
    let press = change(50, 7, NoteChange::Pressure(amount(1.0)), 0);
    for from in origins {
        for other in origins {
            let is_own = from == other;
            for event in [end(50, 7), all_end(50), start(50, 7)] {
                let (_, end) = play(&[through(from, start(0, 7)), through(other, event)]);
                assert_eq!(end.is_some(), is_own, "{from:?} {other:?} {event:?}");
            }
            let (note, _) = play(&[through(from, start(0, 7)), through(other, press)]);
            assert_eq!(note.pressure(100) == Amount::ONE, is_own);
        }
    }
}

#[test]
fn only_a_start_starts_a_note() {
    assert_eq!(Note::start(&end(0, 7)), None);
}

#[test]
fn a_slide_goes_in_a_straight_line_and_the_next_one_from_where_it_stands() {
    let up = change(1000, 7, NoteChange::Pitch(pitch(72.0)), 1000);
    let (note, _) = play(&[start(0, 7), up]);
    assert_eq!(note.pitch(1000), pitch(60.0));
    assert_eq!(note.pitch(1250), pitch(63.0));
    assert_eq!(note.pitch(2000), pitch(72.0));
    assert_eq!(note.pitch(9999), pitch(72.0));

    let down = change(1500, 7, NoteChange::Pitch(pitch(62.0)), 400);
    let (note, _) = play(&[start(0, 7), up, down]);
    assert_eq!(note.pitch(1500), pitch(66.0));
    assert_eq!(note.pitch(1600), pitch(65.0));
    assert_eq!(note.pitch(1900), pitch(62.0));
}

#[test]
fn pressure_and_timbre_change_each_on_its_own() {
    let press = change(100, 7, NoteChange::Pressure(amount(1.0)), 100);
    let brighten = change(100, 7, NoteChange::Timbre(amount(1.0)), 200);
    let other = change(100, 8, NoteChange::Pitch(pitch(0.0)), 100);
    let (note, _) = play(&[start(0, 7), press, brighten, other]);
    assert_eq!(note.pressure(150), amount(0.5));
    assert_eq!(note.timbre(200), amount(0.75));
    assert_eq!(note.pitch(300), pitch(60.0));
}

#[test]
fn a_change_takes_a_control_step_unless_the_note_starts_with_it() {
    let to = NoteChange::Pressure(amount(1.0));
    let (note, _) = play(&[start(100, 7), change(100, 7, to, 0)]);
    assert_eq!(note.pressure(100), amount(1.0));

    for (sample, length) in [(101, 0), (100, 1)] {
        let (note, _) = play(&[start(100, 7), change(sample, 7, to, length)]);
        assert_eq!(note.pressure(sample + 8), amount(0.25));
        assert_eq!(note.pressure(sample + 32), amount(1.0));
    }
}

#[test]
fn events_are_in_the_order_of_time_and_then_of_adding() {
    let mut buffer = NoteBuffer::new(8);
    for event in [end(5, 1), start(5, 2), start(9, 3), end(5, 4), start(2, 5)] {
        buffer.push(event);
    }
    let order = [start(2, 5), end(5, 1), start(5, 2), end(5, 4), start(9, 3)];
    assert_eq!(buffer.events(), order);
    assert_eq!(buffer.dropped(), 0);

    buffer.clear();
    assert_eq!(buffer.events(), []);
}

#[test]
fn what_finds_no_room_is_counted_until_the_next_step() {
    let mut buffer = NoteBuffer::new(1);
    buffer.push(start(0, 1));
    buffer.push(start(1, 2));
    assert_eq!(buffer.events(), [start(0, 1)]);
    assert_eq!(buffer.dropped(), 1);
    buffer.clear();
    assert_eq!(buffer.dropped(), 0);
}

/// The end that takes the place of others is at the latest of them, whatever they were.
#[test]
fn ends_that_find_no_room_become_one_that_ends_all() {
    for lost in [
        [end(5, 1), end(3, 2)],
        [end(3, 2), end(5, 1)],
        [all_end(5), end(3, 2)],
    ] {
        let mut buffer = NoteBuffer::new(1);
        buffer.push(start(0, 1));
        for event in lost {
            buffer.push(event);
        }
        assert_eq!(buffer.events(), [start(0, 1), all_end(5)]);
        assert_eq!(buffer.dropped(), 2);
    }
}

/// A node hands on what came through different inputs. None of these notes hangs in the next node.
#[test]
fn what_is_sent_has_no_origin() {
    let mut buffer = NoteBuffer::new(1);
    buffer.push(through(input(1, 0), start(0, 1)));
    buffer.push(through(input(1, 0), end(5, 1)));
    assert_eq!(buffer.events(), [start(0, 1), all_end(5)]);
}

#[test]
fn pitches_and_amounts_outside_their_range_are_refused() {
    for semitones in [f64::NAN, f64::INFINITY, 1000.1, -1000.1] {
        assert_eq!(Pitch::new(semitones), None);
    }
    assert!(Pitch::new(-1000.0).is_some() && Pitch::new(1000.0).is_some());
    for wrong in [f64::NAN, -0.1, 1.1] {
        assert_eq!(Amount::new(wrong), None);
    }
    assert_eq!(Amount::new(0.0), Some(Amount::ZERO));
    assert_eq!(Amount::new(1.0), Some(Amount::ONE));
    assert_eq!(Amount::clamped(f64::NAN), Amount::ZERO);
    assert_eq!(Amount::clamped(-3.0), Amount::ZERO);
}

/// An instrument can have tables of them.
#[test]
fn pitches_and_amounts_can_be_constants() {
    const OPEN_STRING: Pitch = Pitch::new(40.0).expect("in range");
    const SOFT: Amount = Amount::new(0.25).expect("from 0 to 1");
    assert_eq!((OPEN_STRING, SOFT), (pitch(40.0), amount(0.25)));
}

#[test]
fn a_gain_leaves_an_amount_from_0_to_1() {
    assert_eq!(Amount::HALF.scaled(0.5), amount(0.25));
    assert_eq!(Amount::HALF.scaled(3.0), Amount::ONE);
    assert_eq!(Amount::HALF.scaled(-1.0), Amount::ZERO);
    assert!((amount(0.3).scaled(1.0).get() - 0.3).abs() < 1e-15);
}

#[test]
fn a_pitch_counts_semitones_around_440_hertz() {
    let hertz = |semitones| pitch(semitones).hertz();
    assert!((hertz(69.0) - 440.0).abs() < 1e-9);
    assert!((hertz(81.0) - 880.0).abs() < 1e-9);
    assert!((hertz(69.5) - 452.892_984).abs() < 1e-5);
}

fn classes<const N: usize>(semitones: [f64; N]) -> [PitchClass; N] {
    semitones.map(|semitones| pitch(semitones).into())
}

#[test]
fn a_pitch_without_its_octave_lies_within_one() {
    let class = |semitones| PitchClass::from(pitch(semitones)).semitones();
    let found = [69.0, -3.0, 60.0, 0.5, -1e-30].map(class);
    assert_eq!(found, [9.0, 9.0, 0.0, 0.5, 0.0]);
}

#[test]
fn a_chord_is_a_root_and_a_set_of_pitches() {
    let [c, e, g] = classes([60.0, 64.0, 67.0]);
    let chord = Chord::new(c, [g, c, e, g]).expect("three pitches");
    assert_eq!(chord.root(), c);
    assert_eq!(chord.pitches(), [c, e, g]);
    assert_eq!(Chord::new(c, [e, g, c]), Ok(chord));
    assert_ne!(Chord::new(e, [e, g, c]), Ok(chord));
}

#[test]
fn a_pitch_that_a_full_chord_has_already_can_come_again() {
    let octave = (0..=12).map(|semitones| pitch(f64::from(semitones)).into());
    let chord = Chord::new(pitch(0.0).into(), octave).expect("twelve different pitches");
    assert_eq!(chord.pitches().len(), Chord::MOST);
}

#[test]
fn a_chord_has_no_more_than_twelve_pitches() {
    let all: [PitchClass; 24] = classes(std::array::from_fn(|i| {
        f64::from(u8::try_from(i).expect("small")) / 2.0
    }));
    let twelve = Chord::new(all[0], all[..12].iter().copied()).expect("twelve pitches");
    assert_eq!(twelve.pitches().len(), Chord::MOST);
    let error = Chord::new(all[0], all).expect_err("too many");
    assert_eq!(error, ChordError::TooManyPitches);
    assert!(error.to_string().contains("12"));
}

proptest! {
    /// Whatever is lost, a note that has ended in what was sent has ended in what arrives.
    #[test]
    fn no_note_hangs_when_events_are_dropped(
        sent in prop::collection::vec((0..32_u64, 0..6_u64, any::<bool>()), 0..40),
        most in 0..12_usize,
    ) {
        let mut buffer = NoteBuffer::new(most);
        let mut sent: Vec<_> = sent
            .into_iter()
            .map(|(sample, id, starts)| if starts { start(sample, id) } else { end(sample, id) })
            .collect();
        for event in &sent {
            buffer.push(*event);
        }
        let dropped = sent.len().saturating_sub(most);
        prop_assert_eq!(buffer.dropped(), dropped);
        prop_assert!(buffer.events().len() <= most + 1);
        prop_assert!(buffer.events().is_sorted_by_key(|event| event.sample));

        sent.sort_by_key(|event| event.sample);
        let sounding = |events: &[NoteEvent]| {
            let mut sounding = std::collections::BTreeSet::new();
            for event in events {
                match event.action {
                    NoteAction::Start { id, .. } => { sounding.insert(id); }
                    NoteAction::End { id, .. } => { sounding.remove(&id); }
                    _ => sounding.clear(),
                }
            }
            sounding
        };
        prop_assert!(sounding(buffer.events()).is_subset(&sounding(&sent)));
    }
}

/// Somebody who hears the music later is told about the next chord as long before it as others are.
#[test]
fn an_event_that_comes_later_moves_the_next_chord_as_well() {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let time = |sample| Flicks::from_sample(sample, rate);
    let chord = |root| Chord::new(PitchClass::from(root), []).expect("few pitches");
    let told = |next| NoteAction::Chord {
        present: chord(pitch(60.0)),
        next: Some((chord(pitch(67.0)), time(next))),
    };
    let later = NoteEvent::new(640, told(6400)).later(100, rate);
    assert_eq!((later.sample, later.action), (740, told(6500)));
    // Nobody can tell it from one that was given there.
    assert_eq!(start(640, 1).later(100, rate), start(740, 1));
}

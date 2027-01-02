//! Which notes play in which voices, as an instrument sees it.

use tonemill_core::{Amount, Flicks, Note, NoteAction, NoteChange, NoteEvent, NoteId, Pitch};
use tonemill_nodes::tools::{
    GivingWay, Glide, GlideNotes, GlideTime, Memory, Playing, VoiceAction, VoiceMode, Voices,
};

use crate::support::{noise, number, rate, step};

fn pitch(semitones: f64) -> Pitch {
    Pitch::new(semitones).expect("in range")
}

/// A note whose name is its pitch.
fn start(id: u32) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id.into()),
        pitch: pitch(id.into()),
        velocity: Amount::HALF,
    }
}

fn end(id: u32) -> NoteAction {
    NoteAction::End {
        id: NoteId(id.into()),
        velocity: Amount::ONE,
    }
}

/// What sounds in a place.
#[derive(Debug, Clone, Copy)]
struct Sounding {
    note: Note,
    is_held: bool,
    /// Its first sample.
    start: u64,
    level: f64,
}

/// An instrument without sound, which checks that it can do what it is told.
struct Instrument {
    voices: Voices,
    places: Vec<Option<Sounding>>,
    /// How many places are not spare.
    most: usize,
    playing: Playing,
    /// What it was told, in short.
    told: Vec<String>,
}

impl Instrument {
    fn new(most: usize, mode: VoiceMode) -> Self {
        let voices = Voices::new(most, rate(48_000), step());
        Self {
            places: vec![None; voices.places()],
            voices,
            most: most.max(1),
            playing: Playing {
                mode,
                ..Playing::default()
            },
            told: Vec::new(),
        }
    }

    fn hear(&mut self, sample: u64, action: NoteAction) {
        self.hear_all(sample, &[action]);
    }

    /// Hears what happens at one sample.
    fn hear_all(&mut self, sample: u64, actions: &[NoteAction]) {
        let events = actions.iter().map(|action| NoteEvent::new(sample, *action));
        let events: Vec<_> = events.collect();
        let (told, most) = (&mut self.told, self.most);
        // It is asked only about voices.
        let level =
            |places: &Vec<Option<Sounding>>, place: usize| places[place].expect("a voice").level;
        self.voices.hear(
            sample,
            &events,
            self.playing,
            &mut self.places,
            level,
            |places, action| {
                let line = match action {
                    VoiceAction::Start { place, voice } => {
                        assert!(place < most && places[place].is_none(), "{action:?}");
                        assert!(voice.is_held(), "a start of a voice that is not held");
                        places[place] = Some(Sounding {
                            note: *voice.note(),
                            is_held: true,
                            start: sample,
                            level: 0.0,
                        });
                        format!("start {}", voice.note().id().0)
                    }
                    VoiceAction::Continue { place, voice } => {
                        let sounding = places[place].as_mut().expect("a voice that goes on");
                        let before = std::mem::replace(&mut sounding.note, *voice.note());
                        sounding.is_held = true;
                        format!("{} becomes {}", before.id().0, voice.note().id().0)
                    }
                    VoiceAction::Release { place, velocity } => {
                        let voice = places[place].as_mut().expect("a voice to release");
                        assert!(voice.is_held, "released twice");
                        voice.is_held = false;
                        let how = if velocity == Amount::ONE {
                            ""
                        } else {
                            ", as if"
                        };
                        format!("release {}{how}", voice.note.id().0)
                    }
                    VoiceAction::Move { from, to } => {
                        assert!(from < most && to >= most && places[to].is_none());
                        let voice = places[from].take().expect("a voice to move");
                        assert_ne!(voice.start, sample, "it has not been heard");
                        places[to] = Some(Sounding {
                            is_held: false,
                            ..voice
                        });
                        format!("fade {}", voice.note.id().0)
                    }
                    VoiceAction::Finish { place, voice } => {
                        assert!(places[most..].iter().all(Option::is_some));
                        let sounding = places[place].take().expect("a voice to finish");
                        assert_eq!(voice.note().velocity(), sounding.note.velocity());
                        format!("finish {}", voice.note().id().0)
                    }
                };
                told.push(line);
            },
        );
        let sounding = self.voices.sounding();
        let sounding: Vec<_> = sounding
            .map(|(place, voice)| (place, voice.note().id(), voice.is_held()))
            .collect();
        let places = self.places.iter().enumerate();
        let places = places.filter_map(|(place, voice)| {
            voice.map(|voice| (place, voice.note.id(), voice.is_held))
        });
        assert_eq!(sounding, places.collect::<Vec<_>>());
        for (place, voice) in self.voices.sounding() {
            assert_eq!(self.voices.voice(place), Some(voice));
        }
    }

    /// Plays a melody so slowly that every fade has ended before the next event, and gives what it
    /// was told.
    fn play(&mut self, first: u64, melody: &[NoteAction]) -> String {
        for (action, sample) in melody.iter().zip((first..).step_by(1_000)) {
            (self.most..self.places.len()).for_each(|place| self.free(place));
            self.hear(sample, *action);
        }
        std::mem::take(&mut self.told).join("; ")
    }

    fn set_level(&mut self, place: usize, level: f64) {
        self.places[place].as_mut().expect("a voice").level = level;
    }

    /// The place of a note that is not in a spare one.
    fn place(&self, id: u64) -> usize {
        let is_it = |voice: &Option<Sounding>| voice.is_some_and(|voice| voice.note.id().0 == id);
        let mut places = self.places[..self.most].iter();
        places.position(is_it).expect("a voice")
    }

    fn free(&mut self, place: usize) {
        self.places[place] = None;
        self.voices.free(place);
    }
}

#[test]
fn poly_plays_every_note() {
    let mut instrument = Instrument::new(3, VoiceMode::Poly);
    let melody = [
        start(60),
        start(64),
        end(60),
        end(99),
        start(64),
        NoteAction::AllEnd,
    ];
    assert_eq!(
        instrument.play(0, &melody),
        "start 60; start 64; release 60; release 64, as if; start 64; release 64, as if"
    );
}

#[test]
fn mono_returns_to_notes_that_are_still_held() {
    let mut instrument = Instrument::new(3, VoiceMode::Mono);
    let melody = [start(60), start(64), start(67), end(64), end(67), end(60)];
    assert_eq!(
        instrument.play(0, &melody),
        "start 60; fade 60; start 64; fade 64; start 67; fade 67; start 60; release 60"
    );
    // The last one still sounds, so it gives way.
    assert_eq!(
        instrument.play(6_000, &[start(50), end(50)]),
        "fade 60; start 50; release 50"
    );

    // Both ends and a repeated name leave nothing behind.
    let melody = [
        start(60),
        start(64),
        start(60),
        NoteAction::AllEnd,
        start(65),
        end(65),
    ];
    assert_eq!(
        instrument.play(10_000, &melody),
        "fade 50; start 60; fade 60; start 64; fade 64; start 60; release 60, as if; fade 60; \
         start 65; release 65"
    );
}

#[test]
fn a_note_that_waits_still_hears_its_changes() {
    for mode in [VoiceMode::Mono, VoiceMode::Legato] {
        let mut instrument = Instrument::new(2, mode);
        let bend = NoteAction::Change {
            id: NoteId(60),
            to: NoteChange::Pitch(pitch(61.5)),
            over: Flicks::ZERO,
        };
        instrument.play(0, &[start(60), start(64), bend, end(64)]);
        let found = pitch_at(&instrument, 60, 3_000);
        assert!((found - 61.5).abs() < 1e-9, "{mode:?}: {found}");
    }
}

#[test]
fn legato_attacks_only_after_a_pause() {
    let mut instrument = Instrument::new(1, VoiceMode::Legato);
    let melody = [start(60), start(64), start(67), end(67), end(64), end(60)];
    assert_eq!(
        instrument.play(0, &melody),
        "start 60; 60 becomes 64; 64 becomes 67; 67 becomes 64; 64 becomes 60; release 60"
    );
    assert_eq!(
        instrument.play(6_000, &[start(62), end(62)]),
        "fade 60; start 62; release 62"
    );

    // A bell that is still held has faded, so there is no voice that could go on.
    instrument.play(10_000, &[start(70)]);
    instrument.free(0);
    assert_eq!(
        instrument.play(11_000, &[start(71), end(71), end(70)]),
        "start 71; 71 becomes 70; release 70"
    );
}

/// A voice goes on once for each sample, with the note as it is when all events of that sample are heard.
#[test]
fn a_voice_goes_on_when_all_of_a_sample_is_heard() {
    let press = |id: u32| NoteAction::Change {
        id: NoteId(id.into()),
        to: NoteChange::Pressure(Amount::ONE),
        over: Flicks::ZERO,
    };
    for (events, told) in [
        (vec![start(64), press(64)], "60 becomes 64"),
        (vec![start(64), start(67), press(67)], "60 becomes 67"),
        (vec![start(64), end(64)], "60 becomes 60"),
        (
            vec![start(64), end(60), end(64)],
            "60 becomes 64; release 64",
        ),
        // Nothing overlaps the last one, so it has an attack.
        (
            vec![start(64), end(60), end(64), start(67)],
            "60 becomes 64; fade 64; start 67",
        ),
    ] {
        let mut instrument = Instrument::new(1, VoiceMode::Legato);
        instrument.hear(0, start(60));
        instrument.told.clear();
        instrument.hear_all(100, &events);
        assert_eq!(instrument.told.join("; "), told);
        for (place, voice) in instrument.voices.sounding() {
            let sounding = instrument.places[place].expect("a voice");
            let pressure = |note: &Note| note.pressure(100);
            assert_eq!(pressure(&sounding.note), pressure(voice.note()), "{told}");
        }
    }
}

#[test]
fn the_right_voice_gives_way() {
    // Of those that were released, the quietest, and of equally quiet ones the oldest.
    let mut instrument = Instrument::new(4, VoiceMode::Poly);
    instrument.play(
        0,
        &[
            start(60),
            start(62),
            start(64),
            start(66),
            end(66),
            end(64),
            end(62),
        ],
    );
    for (id, level) in [(60, 0.0), (62, 0.2), (64, 0.1), (66, 0.1)] {
        let place = instrument.place(id);
        instrument.set_level(place, level);
    }
    assert_eq!(instrument.play(10_000, &[start(70)]), "fade 64; start 70");
    assert_eq!(instrument.play(11_000, &[start(71)]), "fade 66; start 71");
    // One without a level is the quietest.
    instrument.play(12_000, &[end(71)]);
    let place = instrument.place(71);
    instrument.set_level(place, f64::NAN);
    assert_eq!(instrument.play(13_000, &[start(72)]), "fade 71; start 72");
    assert_eq!(instrument.play(14_000, &[start(73)]), "fade 62; start 73");

    // Then the oldest that is held, but the lowest one stays. That is a matter of its pitch by then.
    assert_eq!(instrument.play(15_000, &[start(74)]), "fade 70; start 74");
    let bend = NoteAction::Change {
        id: NoteId(74),
        to: NoteChange::Pitch(pitch(40.0)),
        over: Flicks::ZERO,
    };
    instrument.play(16_000, &[bend]);
    let next = [start(75), start(76), start(77), start(78), start(79)];
    assert_eq!(
        instrument.play(17_000, &next),
        "fade 60; start 75; fade 72; start 76; fade 73; start 77; fade 75; start 78; fade 76; \
         start 79"
    );

    // A single voice cannot keep its lowest one.
    let mut instrument = Instrument::new(0, VoiceMode::Poly);
    assert_eq!(
        instrument.play(0, &[start(60), start(70)]),
        "start 60; fade 60; start 70"
    );
}

#[test]
fn sounds_that_end_by_themselves_give_way_by_their_level_alone() {
    let mut instrument = Instrument::new(3, VoiceMode::Poly);
    instrument.playing.giving_way = GivingWay::Quietest;
    // Two pads that are held and almost over, and a crash whose key is up again.
    instrument.play(0, &[start(40), start(50), start(49), end(49)]);
    for (id, level) in [(40, 0.000_4), (50, 0.000_5), (49, 0.9)] {
        let place = instrument.place(id);
        instrument.set_level(place, level);
    }
    assert_eq!(instrument.play(10_000, &[start(60)]), "fade 40; start 60");
    let place = instrument.place(60);
    instrument.set_level(place, 0.5);
    assert_eq!(instrument.play(11_000, &[start(61)]), "fade 50; start 61");
    let place = instrument.place(61);
    instrument.set_level(place, 0.5);
    assert_eq!(instrument.play(12_000, &[start(62)]), "fade 60; start 62");
}

#[test]
fn a_flood_of_notes_finds_room() {
    // At one sample, those that give way are never mentioned.
    let mut instrument = Instrument::new(2, VoiceMode::Poly);
    let actions = [start(60), start(61), end(61), start(62), start(63), end(63)];
    instrument.hear_all(0, &actions);
    let told = std::mem::take(&mut instrument.told).join("; ");
    assert_eq!(told, "start 60; start 63; release 63");

    // At one after another, the quietest of the four that fade has to end.
    for (id, sample) in (64..67).zip(1..) {
        let place = instrument.place(u64::from(id) - 1);
        instrument.set_level(place, 0.5 / f64::from(id));
        instrument.hear(sample, start(id));
    }
    instrument.set_level(3, 0.0);
    instrument.set_level(2, 0.1);
    instrument.told.clear();
    (67..69)
        .zip(4..)
        .for_each(|(id, sample)| instrument.hear(sample, start(id)));
    let told = std::mem::take(&mut instrument.told).join("; ");
    assert_eq!(told, "fade 66; start 67; finish 64; fade 67; start 68");
}

#[test]
fn more_held_notes_than_there_are_keys_leave_none_hanging() {
    let mut instrument = Instrument::new(1, VoiceMode::Mono);
    let starts: Vec<_> = (0..200).map(start).collect();
    let ends: Vec<_> = (0..200).rev().map(end).collect();
    instrument.play(0, &starts);
    instrument.play(200_000, &ends);
    let mut sounding = instrument.voices.sounding();
    assert!(sounding.all(|(_, voice)| !voice.is_held()));
}

#[test]
fn a_chord_that_ends_at_once_leaves_its_top_note() {
    for (mode, taken) in [
        (VoiceMode::Mono, "start 60; fade 60; start 48"),
        (VoiceMode::Legato, "start 60; 60 becomes 48"),
    ] {
        // The order of the ends does not matter, and the sound of 48 rings on.
        for ends in [[end(48), end(60)], [end(60), end(48)]] {
            let mut instrument = Instrument::new(4, mode);
            instrument.hear(0, start(60));
            instrument.hear(1_000, start(48));
            instrument.hear_all(20_000, &ends);
            assert_eq!(instrument.told.join("; "), format!("{taken}; release 48"));
        }
    }

    // While the end and the next start of the same note still come one after the other.
    let mut instrument = Instrument::new(4, VoiceMode::Legato);
    instrument.hear(0, start(60));
    instrument.hear_all(1_000, &[end(60), start(60)]);
    instrument.hear_all(2_000, &[start(62), end(60)]);
    instrument.hear_all(3_000, &[start(64), end(64), end(62)]);
    assert_eq!(
        instrument.told.join("; "),
        "start 60; fade 60; start 60; 60 becomes 62; 62 becomes 64; release 64"
    );
}

#[test]
fn of_notes_that_start_at_once_the_last_one_plays() {
    for mode in [VoiceMode::Mono, VoiceMode::Legato] {
        let mut instrument = Instrument::new(4, mode);
        instrument.hear_all(0, &[start(72), start(76)]);
        assert_eq!(instrument.told.join("; "), "start 76");
        // The other one is held as well.
        instrument.told.clear();
        instrument.hear(1_000, end(76));
        let returns = if mode == VoiceMode::Mono {
            "fade 76; start 72"
        } else {
            "76 becomes 72"
        };
        assert_eq!(instrument.told.join("; "), returns);
    }
}

/// The pitch of a note that is held.
fn pitch_at(instrument: &Instrument, id: u64, sample: u64) -> f64 {
    let mut voices = instrument.voices.sounding();
    let voice = voices.find(|(_, voice)| voice.is_held() && voice.note().id().0 == id);
    voice.expect("a voice").1.pitch(sample).semitones()
}

#[test]
fn the_pitch_glides_from_where_it_stands() {
    let glide = |time, notes| Glide {
        seconds: 0.01, // 480 samples.
        time,
        notes,
    };
    let playing = |mode, glide| Playing {
        mode,
        glide,
        ..Playing::default()
    };
    let near =
        |found: f64, wanted: f64| assert!((found - wanted).abs() < 1e-9, "{found}, {wanted}");

    let mut instrument = Instrument::new(4, VoiceMode::Legato);
    let overlapping = glide(GlideTime::Step, GlideNotes::Overlapping);
    instrument.playing = playing(VoiceMode::Legato, overlapping);
    instrument.hear(0, start(60));
    near(pitch_at(&instrument, 60, 0), 60.0);
    instrument.hear(1_000, start(72));
    for (sample, wanted) in [
        (1_000, 60.0),
        (1_120, 63.0),
        (1_479, 71.975),
        (1_480, 72.0),
        (1 << 40, 72.0),
    ] {
        near(pitch_at(&instrument, 72, sample), wanted);
    }
    // From the middle of a glide, back to the first note.
    instrument.hear(1_240, end(72));
    near(pitch_at(&instrument, 60, 1_240), 66.0);
    near(pitch_at(&instrument, 60, 1_360), 64.5);
    // After a pause it does not glide, unless all notes do.
    instrument.hear(3_000, end(60));
    instrument.hear(3_100, start(48));
    near(pitch_at(&instrument, 48, 3_100), 48.0);
    instrument.hear(4_000, end(48));
    instrument.playing.glide.notes = GlideNotes::All;
    instrument.hear(5_000, start(50));
    near(pitch_at(&instrument, 50, 5_000), 48.0);

    // For each octave: two of them take 960 samples, up or down. A bend goes on meanwhile.
    let mut instrument = Instrument::new(4, VoiceMode::Poly);
    instrument.playing = playing(VoiceMode::Poly, glide(GlideTime::Octave, GlideNotes::All));
    instrument.hear(0, start(48));
    near(pitch_at(&instrument, 48, 0), 48.0);
    instrument.hear(1_000, start(72));
    near(pitch_at(&instrument, 72, 1_480), 60.0);
    near(pitch_at(&instrument, 72, 1_960), 72.0);
    instrument.hear(3_000, start(48));
    near(pitch_at(&instrument, 48, 3_240), 66.0);
    let bend = NoteAction::Change {
        id: NoteId(48),
        to: NoteChange::Pitch(pitch(50.0)),
        over: Flicks::from_sample(100, rate(48_000)),
    };
    instrument.hear(3_240, bend);
    near(
        pitch_at(&instrument, 48, 3_290),
        49.0 + 23.0 * 670.0 / 960.0,
    );
    near(pitch_at(&instrument, 48, 3_480), 61.0);
    near(pitch_at(&instrument, 48, 3_960), 50.0);
    // To the same pitch there is no way.
    instrument.hear(4_000, start(72));
    instrument.hear(4_980, start(72));
    near(pitch_at(&instrument, 72, 4_980), 72.0);

    // The notes of a chord all leave from the one before it.
    instrument.playing.glide = overlapping;
    instrument.hear_all(5_000, &[start(60), start(84), start(96)]);
    for id in [60_u32, 84, 96] {
        near(pitch_at(&instrument, id.into(), 5_000), 72.0);
        near(pitch_at(&instrument, id.into(), 5_480), id.into());
    }
    instrument.hear(6_000, NoteAction::AllEnd);
    instrument.hear(6_100, start(40));
    near(pitch_at(&instrument, 40, 6_100), 40.0);

    for seconds in [0.0, -1.0, f64::NAN] {
        instrument.playing.glide = Glide {
            seconds,
            ..overlapping
        };
        instrument.hear(7_000, start(70));
        near(pitch_at(&instrument, 70, 7_000), 70.0);
    }
}

#[test]
fn actions_tell_the_pitch_with_its_glide_and_its_bends() {
    let glide = Glide {
        seconds: 0.1, // 4,800 samples.
        ..Glide::default()
    };
    let bend = NoteAction::Change {
        id: NoteId(50),
        to: NoteChange::Pitch(pitch(52.0)),
        over: Flicks::ZERO,
    };
    for mode in [VoiceMode::Poly, VoiceMode::Mono, VoiceMode::Legato] {
        let playing = Playing {
            mode,
            glide,
            ..Playing::default()
        };
        let mut voices = Voices::new(1, rate(48_000), step());
        let mut told = Vec::new();
        let events: [&[_]; 7] = [
            &[start(48)],
            &[start(72)],
            &[start(50)],
            &[bend],
            &[start(60)],
            &[start(62)],
            &[start(64)],
        ];
        for (sample, actions) in (0..).step_by(24).zip(events) {
            let events = actions.iter().map(|action| NoteEvent::new(sample, *action));
            let events: Vec<_> = events.collect();
            voices.hear(
                sample,
                &events,
                playing,
                &mut told,
                |_, _| 0.0,
                |told, action| {
                    if let VoiceAction::Start { voice, .. }
                    | VoiceAction::Continue { voice, .. }
                    | VoiceAction::Finish { voice, .. } = action
                    {
                        told.push(voice.pitch(sample).semitones());
                    }
                },
            );
        }
        // 24 samples are a two-hundredth of each glide.
        let way = |from: f64, to: f64, samples: f64| from + (to - from) * samples / 4_800.0;
        let second = way(48.0, 72.0, 24.0);
        // The bend has gone three quarters of its way.
        let third = way(second, 51.5, 48.0);
        let fifth = way(third, 60.0, 24.0);
        let mut wanted = vec![48.0, 48.0, second, third, fifth, way(fifth, 62.0, 24.0)];
        if mode != VoiceMode::Legato {
            // Four voices fade, so the first one has to be finished.
            wanted.insert(5, 48.0);
        }
        assert_eq!(told.len(), wanted.len(), "{mode:?}: {told:?}");
        for (told, wanted) in told.iter().zip(&wanted) {
            assert!((told - wanted).abs() < 1e-9, "{mode:?}: {told}, {wanted}");
        }
    }
}

#[test]
fn a_glide_between_overlapping_notes_needs_a_note_that_is_held() {
    let glide = Glide {
        seconds: 0.01,
        ..Glide::default()
    };
    for mode in [VoiceMode::Poly, VoiceMode::Mono, VoiceMode::Legato] {
        let first_pitch = |melody: &[(u64, &[NoteAction])], id: u32| {
            let mut instrument = Instrument::new(4, mode);
            instrument.playing.glide = glide;
            for (sample, actions) in melody {
                instrument.hear_all(*sample, actions);
            }
            let sample = melody.last().expect("a melody").0;
            pitch_at(&instrument, id.into(), sample)
        };
        let check = |melody: &[(u64, &[NoteAction])], id: u32, wanted: u32| {
            let found = first_pitch(melody, id);
            assert!(
                (found - f64::from(wanted)).abs() < 1e-9,
                "{mode:?}: {found}, {wanted}"
            );
        };

        // Two at once, long after a note or as it ends.
        let both = [start(72), start(76)];
        check(
            &[(0, &[start(36)]), (1_000, &[end(36)]), (90_000, &both)],
            76,
            76,
        );
        let all = [end(36), start(72), start(76)];
        check(&[(0, &[start(36)]), (90_000, &all)], 76, 76);
        // With one that is held, they glide, whatever else has ended in between.
        check(&[(0, &[start(36)]), (90_000, &both)], 76, 36);
        let other: [&[NoteAction]; 2] = [&[start(50)], &[end(50)]];
        check(
            &[
                (0, &[start(36)]),
                (1_000, other[0]),
                (2_000, other[1]),
                (90_000, &both),
            ],
            76,
            36,
        );
        // From one that ends at this very sample, while another is held.
        check(
            &[
                (0, &[start(36)]),
                (1_000, other[0]),
                (90_000, &[end(50), start(76)]),
            ],
            76,
            50,
        );
    }
}

/// What each mode means, without places, glides or any thought of what comes next.
#[derive(Default)]
struct Model {
    playing: Vec<ModelNote>,
    waiting: Vec<ModelNote>,
    started: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ModelNote {
    id: u64,
    order: usize,
    is_held: bool,
    level: f64,
    /// The pitch goes from one value to another, from a sample on and for so many samples.
    pitch: (f64, f64),
    bend: (u64, u64),
    start: u64,
}

impl ModelNote {
    /// Tells apart notes that have the same name.
    fn velocity(&self) -> Amount {
        Amount::new(number(self.order) / 1e6).expect("a small number")
    }

    fn pitch(&self, sample: u64) -> f64 {
        let ((from, to), (start, samples)) = (self.pitch, self.bend);
        let passed = sample - start;
        if passed >= samples {
            return to;
        }
        let number = |count: u64| number(usize::try_from(count).expect("a small number"));
        from + (to - from) * number(passed) / number(samples)
    }
}

impl Model {
    /// Ends notes, and tells whether one of them was playing.
    fn end(&mut self, ends: impl Fn(&ModelNote) -> bool) -> bool {
        self.waiting.retain(|note| !ends(note));
        let mut has_ended = false;
        for note in self.playing.iter_mut().filter(|note| note.is_held) {
            note.is_held = !ends(note);
            has_ended |= !note.is_held;
        }
        has_ended
    }

    fn wait(&mut self, note: ModelNote) {
        self.waiting.push(note);
        self.waiting.sort_by_key(|note| note.order);
    }

    fn start(&mut self, playing: Playing, most: usize, note: ModelNote) {
        if playing.mode != VoiceMode::Poly {
            for note in std::mem::take(&mut self.playing) {
                if note.is_held {
                    self.wait(note);
                }
            }
        } else if self.playing.len() == most {
            let mut order = self.playing.clone();
            order.sort_by(|a, b| a.level.total_cmp(&b.level).then(a.order.cmp(&b.order)));
            let is_level_all = playing.giving_way == GivingWay::Quietest;
            let mut free = order.iter().filter(|note| is_level_all || !note.is_held);
            let quietest = free.next().copied();
            // Of equally low ones, the newest.
            order.sort_by_key(|note| std::cmp::Reverse(note.order));
            order.sort_by(|a, b| a.pitch(note.start).total_cmp(&b.pitch(note.start)));
            let others = order.iter().skip(1).copied();
            let oldest = others.min_by_key(|note| note.order);
            let gone = quietest.or(oldest).unwrap_or(order[0]);
            self.playing.retain(|note| note.order != gone.order);
        }
        self.playing.push(note);
    }

    /// Hears what happens at one sample.
    fn hear(&mut self, playing: Playing, most: usize, sample: u64, actions: &[NoteAction]) {
        let mut has_ended = false;
        for action in actions {
            match *action {
                NoteAction::AllEnd => has_ended |= self.end(|_| true),
                NoteAction::End { id, .. } => has_ended |= self.end(|note| note.id == id.0),
                NoteAction::Start { id, pitch, .. } => {
                    self.end(|note| note.id == id.0);
                    self.started += 1;
                    let note = ModelNote {
                        id: id.0,
                        order: self.started,
                        is_held: true,
                        // Nothing is louder than what is about to start.
                        level: f64::INFINITY,
                        pitch: (pitch.semitones(), pitch.semitones()),
                        bend: (sample, 0),
                        start: sample,
                    };
                    self.start(playing, most, note);
                }
                NoteAction::Change {
                    id,
                    to: NoteChange::Pitch(to),
                    over,
                } => {
                    let notes = self.playing.iter_mut().chain(&mut self.waiting);
                    for note in notes.filter(|note| note.is_held && note.id == id.0) {
                        let samples = over.sample(rate(48_000));
                        let at_once = samples == 0 && note.start == sample;
                        note.pitch = (note.pitch(sample), to.semitones());
                        note.bend = (sample, if at_once { 0 } else { samples.max(32) });
                    }
                }
                _ => panic!("{action:?}"),
            }
        }
        let is_any_held = self.playing.iter().any(|note| note.is_held);
        if has_ended && !is_any_held && playing.mode != VoiceMode::Poly {
            if let Some(note) = self.waiting.pop() {
                self.playing = vec![note];
            }
        }
    }
}

/// What an application may send at one sample. `next` is the number of the next note.
fn actions_by_chance(chance: &mut impl FnMut(u32) -> u32, mut next: usize) -> Vec<NoteAction> {
    let actions = 1 + chance(3) * chance(3);
    let action = |_| {
        let id = NoteId(chance(12).into());
        // A few pitches, in any relation to the names, so that some notes have the same.
        let pitch = pitch(f64::from(50 + chance(8)));
        match chance(40) {
            0 => NoteAction::AllEnd,
            1..=15 => NoteAction::End {
                id,
                velocity: Amount::ONE,
            },
            16..=22 => NoteAction::Change {
                id,
                to: NoteChange::Pitch(pitch),
                over: Flicks::from_sample([0, 10, 100, 2_000][chance(4) as usize], rate(48_000)),
            },
            _ => {
                next += 1;
                NoteAction::Start {
                    id,
                    pitch,
                    velocity: Amount::new(number(next) / 1e6).expect("a small number"),
                }
            }
        }
    };
    (0..actions).map(action).collect()
}

#[test]
fn notes_by_chance_play_as_a_simple_model_says() {
    let mut numbers = noise::<f64>(1_000_000).into_iter();
    let mut chance = |choices: u32| {
        let number = numbers.next().expect("enough of them");
        let place = f64::midpoint(number, 1.0) * f64::from(choices);
        (0..choices)
            .rfind(|choice| f64::from(*choice) <= place)
            .unwrap_or(0)
    };
    for most in [1, 2, 3, 7] {
        let mut instrument = Instrument::new(most, VoiceMode::Poly);
        let mut model = Model::default();
        let mut sample = 0;
        for round in 0..5_000 {
            if round % 50 == 0 {
                let all = [VoiceMode::Poly, VoiceMode::Mono, VoiceMode::Legato];
                instrument.playing.mode = all[chance(3) as usize];
                let both = [GivingWay::ReleasedFirst, GivingWay::Quietest];
                instrument.playing.giving_way = both[chance(2) as usize];
            }
            sample += 1 + u64::from(chance(200));
            for place in 0..instrument.places.len() {
                let Some(Sounding { note, is_held, .. }) = instrument.places[place] else {
                    continue;
                };
                let level = f64::from(chance(4)) / 4.0;
                instrument.set_level(place, level);
                // Some fall silent, a few of them while they are held.
                let ends = chance(if is_held { 100 } else { 10 }) == 0;
                if ends {
                    instrument.free(place);
                }
                let mut playing = model.playing.iter();
                let index = playing.position(|other| other.velocity() == note.velocity());
                if let Some(index) = index.filter(|_| place < most) {
                    model.playing[index].level = level;
                    if ends {
                        let note = model.playing.remove(index);
                        if is_held {
                            model.wait(note);
                        }
                    }
                }
            }
            let actions = actions_by_chance(&mut chance, model.started);
            instrument.hear_all(sample, &actions);
            model.hear(instrument.playing, most, sample, &actions);

            // Those that are held have the pitch that they should, also a little later.
            let later = sample + u64::from(chance(50));
            let round_off = |semitones: f64| (semitones * 1e6).round();
            let mut playing: Vec<_> = (0..most)
                .filter_map(|place| instrument.voices.voice(place))
                .map(|voice| {
                    let pitch = voice
                        .is_held()
                        .then(|| round_off(voice.pitch(later).semitones()));
                    (voice.note().velocity().get(), pitch)
                })
                .collect();
            let mut expected: Vec<_> = (model.playing.iter())
                .map(|note| {
                    let pitch = note.is_held.then(|| round_off(note.pitch(later)));
                    (note.velocity().get(), pitch)
                })
                .collect();
            playing.sort_by(|a, b| a.0.total_cmp(&b.0));
            expected.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(playing, expected, "{most} voices, round {round}");
        }

        // In the end nothing hangs, and no note returns.
        instrument.hear(sample, NoteAction::AllEnd);
        let mut sounding = instrument.places.iter().flatten();
        assert!(sounding.all(|voice| !voice.is_held));
        assert!(!instrument.voices.end_step());
        (0..instrument.places.len()).for_each(|place| instrument.free(place));
        assert!(instrument.voices.end_step());
        instrument.told.clear();
        instrument.playing.mode = VoiceMode::Mono;
        assert_eq!(
            instrument.play(sample, &[start(1), end(1)]),
            "start 1; release 1"
        );
        let mut voices = instrument.voices;
        voices.reset();
        assert_eq!(voices, Voices::new(most, rate(48_000), step()));
    }
}

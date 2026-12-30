//! The additive instrument: where its partials lie and how strong they are, which of them give way, that
//! nothing but the level is a volume, and how partials move.

use std::f64::consts::TAU;

use tonemill_core::node::Session;
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Plain, Ratio, Seconds};
use tonemill_core::{
    Chord, ControlStep, Layout, NoteAction, NoteChange, Pitch, PitchClass, SampleRate, math,
};
use tonemill_nodes::additive::{
    ATTACK, Additive, BEATING, BREATH, Beating, DECAY, DETUNE, HIGH_CUT, LEVEL, MOVEMENT,
    MOVEMENT_TIME, PARTIAL_DECAY, PARTIAL_LEVEL, PARTIAL_PITCH, PARTIAL_TUNING, PRESSURE_TO_LEVEL,
    PULSE, PartialTuning, RELEASE, RESONANCE, START_PHASE, SUSTAIN, SWEEP, SWEEP_TIME,
    TIMBRE_TO_HIGH_CUT, TOUCH, TOUCH_TIME, UNISON, UNISON_TIME, VELOCITY_TO_LEVEL, VOICES, WIDTH,
};
use tonemill_nodes::synthesizer::StartPhase;

use crate::every_instrument::{amount, change, end, start};
use crate::measure::{likeness, lines, tick};
use crate::rig::{NODE, Rig};
use crate::support::{db, number};

const HZ: u32 = 48_000;
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);
const PARTIALS: u32 = 16;

/// All partials of a saw, and nothing that moves or weakens them.
fn still(hz: u32) -> Rig<f64> {
    Rig::new::<Additive>(hz, Layout::stereo())
        .with(MOVEMENT, Ratio(0.0))
        .with(DETUNE, Hertz(0.0))
        .with(WIDTH, Ratio(0.0))
        .with(HIGH_CUT, Hertz(40_000.0))
        .with(ATTACK, Seconds(0.001))
}

/// The same with these partials only: the place, the multiple of the pitch and the level of each.
fn only(partials: &[(u32, f64, f64)]) -> Rig<f64> {
    with_only(still(HZ), partials)
}

fn with_only(rig: Rig<f64>, partials: &[(u32, f64, f64)]) -> Rig<f64> {
    let silent = (0..PARTIALS).fold(rig, |rig, place| rig.with(PARTIAL_LEVEL.at(place), SILENCE));
    partials.iter().fold(silent, |rig, (place, pitch, level)| {
        rig.with(PARTIAL_PITCH.at(*place), Plain(*pitch))
            .with(PARTIAL_LEVEL.at(*place), Decibels(*level))
    })
}

fn held(notes: &[(f64, f64)]) -> Vec<(usize, NoteAction)> {
    let notes = notes.iter().zip(1..);
    notes
        .map(|((pitch, velocity), id)| (0, start(id, *pitch, *velocity)))
        .collect()
}

/// Left and right between two moments in seconds.
fn heard(rig: Rig<f64>, [from, to]: [f64; 2]) -> [Vec<f64>; 2] {
    let at = |seconds: f64| samples(seconds, rig.hz());
    let (from, to) = (at(from), at(to));
    let steps = to.div_ceil(rig.step());
    let sound = rig.steps(steps).run(&[]).sound.into_iter();
    let sides = sound.map(|channel| channel[from..to].to_vec());
    sides.collect::<Vec<_>>().try_into().expect("stereo")
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a few seconds"
)]
fn samples(seconds: f64, hz: u32) -> usize {
    (seconds * f64::from(hz)).round() as usize
}

fn left(rig: Rig<f64>, ends: [f64; 2]) -> Vec<f64> {
    let [left, _] = heard(rig, ends);
    left
}

/// The mean level in decibels.
fn mean(sound: &[f64]) -> f64 {
    db((sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len())).sqrt())
}

fn hertz(pitch: f64) -> f64 {
    Pitch::new(pitch).expect("in range").hertz()
}

/// The level in decibels of a tone in a sound.
fn tone(sound: &[f64], hz: u32, hertz: f64) -> f64 {
    let length = number(sound.len());
    let mut sums = [0.0; 2];
    for (place, one) in sound.iter().enumerate() {
        let place = number(place);
        // So steep that the neighbours do not count.
        let turn = |count: f64| math::cos(TAU * count * (place + 0.5) / length);
        let window = 0.358_75 - 0.488_29 * turn(1.0) + 0.141_28 * turn(2.0) - 0.011_68 * turn(3.0);
        let angle = TAU * hertz * place / f64::from(hz);
        sums[0] += one * window * math::cos(angle);
        sums[1] += one * window * math::sin(angle);
    }
    db(2.0 * (sums[0] * sums[0] + sums[1] * sums[1]).sqrt() / (0.358_75 * length))
}

#[test]
fn partials_have_their_pitches_and_levels_at_every_rate() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        let rig = still(hz)
            .with(PARTIAL_TUNING, PartialTuning::Pure)
            .with(PARTIAL_PITCH.at(4), Plain(5.4))
            .with(PARTIAL_LEVEL.at(1), Decibels(-20.0))
            .play(held(&[(57.0, 1.0)]));
        let sound = left(rig, [1.0, 2.0]);
        let first = tone(&sound, hz, 220.0);
        for (partial, level) in [
            (1.0, 0.0),
            (2.0, -20.0),
            (3.0, -9.5),
            (5.4, -14.0),
            (13.0, -22.3),
        ] {
            let away = tone(&sound, hz, partial * 220.0) - first;
            assert!((away - level).abs() < 0.01, "{partial} at {hz}: {away} dB");
        }
        let between = tone(&sound, hz, 5.0 * 220.0) - first;
        assert!(between < -80.0, "{between} dB at {hz}");
    }
}

/// The control step may be longer than the usual one at that rate.
#[test]
fn a_note_has_its_pitch_with_every_control_step() {
    for (hz, step) in [(8_000, 32), (16_000, 64), (22_050, 32), (48_000, 256)] {
        let rate = SampleRate::new(hz).expect("a rate");
        let step = ControlStep::new(step).expect("a power of two");
        let session = Session::new(rate).with_step(step);
        let rig = Rig::in_session::<Additive>(session, Layout::stereo()).still(MOVEMENT);
        let sound = left(rig.play(held(&[(57.0, 1.0)])), [1.0, 2.0]);
        let away = tone(&sound, hz, 220.0) - mean(&sound);
        assert!(away > -6.0, "{away} dB at {hz}");
    }
}

/// By chance they would cancel each other in one note and not in the next.
#[test]
fn two_partials_at_one_pitch_add_up() {
    let level = |id| {
        let rig = only(&[(0, 1.0, 0.0), (1, 1.01, 0.0)]);
        mean(&left(rig.play([(0, start(id, 57.0, 1.0))]), [0.5, 1.0]))
    };
    let first = level(1);
    for id in 2..12 {
        let more = level(id) - first;
        assert!(more.abs() < 0.1, "note {id}: {more} dB");
    }
}

#[test]
fn nothing_folds_back() {
    for hz in [8_000, 48_000] {
        // All its partials but some are beyond the rate.
        let sound = left(still(hz).play(held(&[(107.0, 1.0)])), [1.0, 2.0]);
        let note = hertz(107.0);
        let loudest = tone(&sound, hz, note);
        for partial in 2..=16_u32 {
            let folded = f64::from(partial) * note;
            let folded = (folded - f64::from(hz) * (folded / f64::from(hz)).round()).abs();
            let is_own = 2.0 * f64::from(partial) * note < f64::from(hz);
            let level = tone(&sound, hz, folded) - loudest;
            assert!(is_own || level < -90.0, "{partial} at {hz}: {level} dB");
        }
    }
}

/// The third above another note is where the fifth partial of that is, but for 14 cents.
#[test]
fn tempered_partials_lie_on_the_notes_of_the_keyboard() {
    let level = |tuning, hertz| {
        let rig = still(HZ)
            .with(PARTIAL_TUNING, tuning)
            .play(held(&[(57.0, 1.0)]));
        tone(&left(rig, [1.0, 2.0]), HZ, hertz)
    };
    let [pure, tempered] = [5.0 * 220.0, hertz(57.0 + 28.0)];
    assert!(level(PartialTuning::Tempered, tempered) > level(PartialTuning::Tempered, pure) + 40.0);
    assert!(level(PartialTuning::Pure, pure) > level(PartialTuning::Pure, tempered) + 40.0);
    // The seventh is far from any note, and stays.
    assert!(level(PartialTuning::Tempered, 7.0 * 220.0) > -50.0);
}

/// Three equal partials, so that the third one of an A lies a semitone below the second one of an F.
fn three(beating: Beating) -> Rig<f64> {
    only(&[(0, 1.0, 0.0), (1, 2.0, 0.0), (2, 3.0, 0.0)])
        .with(BEATING, beating)
        .with(PARTIAL_TUNING, PartialTuning::Pure)
        .with(RELEASE, Seconds(0.1))
}

const A: f64 = 45.0;
const F: f64 = 53.0;

/// How strong both of these are, between two moments.
fn both(rig: Rig<f64>, ends: [f64; 2]) -> [f64; 2] {
    let sound = left(rig, ends);
    [3.0 * hertz(A), 2.0 * hertz(F)].map(|hertz| tone(&sound, HZ, hertz))
}

#[test]
fn the_weaker_of_two_partials_that_would_beat_gives_way() {
    let play = |beating, first, second| {
        both(
            three(beating).play(held(&[(A, first), (F, second)])),
            [1.0, 2.0],
        )
    };
    let [lower, higher] = play(Beating::GivesWay, 1.0, 1.0);
    assert!(higher < lower - 60.0, "the lower one stays: {higher} dB");
    let [lower, higher] = play(Beating::GivesWay, 0.8, 1.0);
    assert!(lower < higher - 60.0, "the stronger one stays: {lower} dB");
    let [lower, higher] = play(Beating::Stays, 1.0, 1.0);
    assert!((lower - higher).abs() < 2.0, "{lower} dB, {higher} dB");
}

#[test]
fn a_partial_comes_back_once_it_is_alone_and_the_first_one_never_goes() {
    let step = still(HZ).step();
    let mut notes = held(&[(A, 1.0), (F, 1.0)]);
    notes.push((3_000 * step, end(1)));
    let [_, before] = both(three(Beating::GivesWay).play(notes.clone()), [1.0, 1.9]);
    let [_, after] = both(three(Beating::GivesWay).play(notes), [8.0, 9.0]);
    assert!(after > before + 60.0, "{before} dB, then {after} dB");

    let sound = left(
        three(Beating::GivesWay).play(held(&[(A, 1.0), (A + 1.0, 0.5)])),
        [1.0, 2.0],
    );
    let [strong, weak] = [A, A + 1.0].map(|pitch| tone(&sound, HZ, hertz(pitch)));
    assert!(weak > strong - 15.0, "{strong} dB, {weak} dB");
}

/// The lower one is as strong at that moment, but goes.
#[test]
fn a_partial_does_not_give_way_to_a_note_that_has_ended() {
    let rig = || three(Beating::GivesWay).with(RELEASE, Seconds(40.0));
    let at = HZ as usize;
    let first = [(0, start(1, A, 1.0)), (at, end(1))];
    let second = [(at, start(2, F, 1.0))];
    let [_, alone] = both(rig().play(second), [1.0, 2.0]);
    let [_, after] = both(rig().play(first.into_iter().chain(second)), [1.0, 2.0]);
    assert!((after - alone).abs() < 1.0, "{after} dB, alone {alone}");
}

/// The upper note has the stronger partials, but its second one is gone by then.
#[test]
fn a_partial_that_has_faded_makes_no_other_one_give_way() {
    let rig = |notes: &[(f64, f64)]| {
        three(Beating::GivesWay)
            .with(PARTIAL_DECAY.at(1), Seconds(0.5))
            .play(held(notes))
    };
    let [alone, _] = both(rig(&[(A, 0.8)]), [6.0, 7.0]);
    let [beside, _] = both(rig(&[(A, 0.8), (F, 1.0)]), [6.0, 7.0]);
    assert!((beside - alone).abs() < 1.0, "{beside} dB, alone {alone}");
}

#[test]
fn nothing_of_a_note_is_left_after_a_silence() {
    let last = 38_400;
    let sound = |before: &[(usize, NoteAction)]| {
        let rig = three(Beating::GivesWay)
            .set(VOICES, 2)
            .with(RELEASE, Seconds(0.05))
            .with(MOVEMENT, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(1.0))
            .with(PARTIAL_DECAY.at(2), Seconds(0.2))
            .with(HIGH_CUT, Hertz(800.0))
            .with(SWEEP, Octaves(2.0))
            .with(SWEEP_TIME, Seconds(0.3))
            .with(WIDTH, Ratio(1.0))
            .with(DETUNE, Hertz(1.0))
            .with(UNISON, Ratio(1.0))
            .with(UNISON_TIME, Seconds(1.0));
        let after = [(last, start(8, A, 1.0)), (last, start(9, F, 1.0))];
        let notes = before.iter().copied().chain(after);
        rig.steps(2_000).play(notes).run(&[]).sound[0][last..].to_vec()
    };
    let used = [
        (0, start(1, 64.0, 1.0)),
        (0, start(2, 76.0, 1.0)),
        (19_200, end(1)),
        (19_200, end(2)),
    ];
    // Of these, the first one has lost its voice.
    let taken = [
        (0, start(1, A, 1.0)),
        (2_400, end(1)),
        (2_500, start(2, 64.0, 1.0)),
        (2_500, start(3, 76.0, 1.0)),
        (19_200, end(2)),
        (19_200, end(3)),
    ];
    let fresh = sound(&[]);
    assert_eq!(sound(&used), fresh, "used voices");
    assert_eq!(sound(&taken), fresh, "a voice that was taken");
}

#[test]
fn a_note_comes_and_goes_in_the_times_that_are_asked_for() {
    let rig = still(HZ)
        .with(ATTACK, Seconds(1.0))
        .with(RELEASE, Seconds(2.0))
        .play([(0, start(1, 57.0, 1.0)), (96_000, end(1))]);
    let sound = left(rig, [0.0, 3.5]);
    let at = |seconds| {
        let middle = samples(seconds, HZ);
        mean(&sound[middle - 480..middle + 480])
    };
    let full = at(1.5);
    let early = at(0.1) - full;
    assert!((-17.0..-13.0).contains(&early), "{early} dB after a tenth");
    let almost = at(0.9) - full;
    assert!(almost > -1.0, "{almost} dB after nine tenths");
    let half = at(3.0) - full;
    assert!((half + 30.0).abs() < 0.5, "{half} dB after half of it");
}

/// How often it goes through its middle tells how fast it is.
#[test]
fn movement_takes_its_time() {
    let turns = |time| {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(MOVEMENT, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(time));
        let sound = left(rig.play(held(&[(69.0, 1.0)])), [0.0, 60.0]);
        let levels: Vec<_> = sound.chunks_exact(HZ as usize / 4).map(mean).collect();
        let middle = mean(&sound) - 1.0;
        let sides = levels.windows(2);
        sides
            .filter(|ends| (ends[0] > middle) != (ends[1] > middle))
            .count()
    };
    let [slow, fast] = [30.0, 5.0].map(turns);
    assert!((2..8).contains(&slow), "{slow}");
    assert!((16..36).contains(&fast), "{fast}");
}

/// A major chord on this pitch.
fn chord(root: f64) -> NoteAction {
    let class = |pitch| PitchClass::from(Pitch::new(pitch).expect("in range"));
    let tones = [root, root + 4.0, root + 7.0].map(class);
    NoteAction::Chord {
        present: Chord::new(class(root), tones).expect("a chord"),
        next: None,
    }
}

#[test]
fn partials_give_way_to_a_chord_that_something_else_plays() {
    let play = |beating, pitch| {
        let notes = [(0, chord(F)), (0, start(1, pitch, 1.0))];
        left(three(beating).play(notes), [1.0, 2.0])
    };
    let both = [Beating::GivesWay, Beating::GivesWayToChord];
    let [alone, met] = both.map(|beating| tone(&play(beating, A), HZ, 3.0 * hertz(A)));
    assert!(met < alone - 60.0, "{met} dB, alone {alone} dB");
    // The first one carries the note, also beside a note of the chord.
    let [alone, met] = both.map(|beating| tone(&play(beating, F - 1.0), HZ, hertz(F - 1.0)));
    assert!((met - alone).abs() < 1.0, "{met} dB, alone {alone} dB");
    // Notes still meet each other.
    let notes = held(&[(A, 1.0), (F, 1.0)]);
    let [lower, higher] = self::both(three(Beating::GivesWayToChord).play(notes), [1.0, 2.0]);
    assert!(higher < lower - 60.0, "{lower} dB, {higher} dB");
}

#[test]
fn a_partial_comes_back_with_a_chord_that_it_agrees_with() {
    let at = HZ as usize;
    let notes = [(0, chord(F)), (0, start(1, A, 1.0)), (at, chord(A))];
    let sound = left(three(Beating::GivesWayToChord).play(notes), [0.0, 9.0]);
    let level = |second: usize| tone(&sound[second * at..][..at], HZ, 3.0 * hertz(A));
    assert!(level(8) > level(0) + 60.0, "{}, {}", level(0), level(8));
}

#[test]
fn a_partial_gives_way_within_about_two_seconds() {
    let at = HZ as usize;
    let notes = [(0, start(1, A, 0.8)), (at, start(2, F, 1.0))];
    let sound = left(three(Beating::GivesWay).play(notes), [0.0, 4.0]);
    let level = |from: f64| {
        let part = samples(from, HZ)..samples(from + 0.4, HZ);
        tone(&sound[part], HZ, 3.0 * hertz(A))
    };
    let [before, soon, later] = [0.5, 1.05, 3.0].map(level);
    assert!(soon > before - 6.0, "{before} dB, {soon} dB");
    assert!(later < before - 12.0, "{before} dB, {later} dB");
}

#[test]
fn partials_come_back_when_beats_may_stay() {
    let rig = three(Beating::GivesWay).play(held(&[(A, 1.0), (F, 1.0)]));
    let sound = rig.steps(12_000).run_with(&[], |step, time, control| {
        if step == 1_500 {
            let sent = control.send_value(NODE, BEATING, time, Beating::Stays);
            sent.expect("room");
        }
    });
    let level = |second: usize| {
        let at = second * HZ as usize;
        tone(&sound.sound[0][at..at + 40_000], HZ, 2.0 * hertz(F))
    };
    assert!(level(7) > level(0) + 60.0, "{}, {}", level(0), level(7));
}

/// The sweep still hides the partial for which the other one would make room.
#[test]
fn a_partial_does_not_give_way_to_what_is_not_heard_yet() {
    let level = |notes: &[(f64, f64)]| {
        let rig = three(Beating::GivesWay)
            .with(HIGH_CUT, Hertz(2_000.0))
            .with(SWEEP, Octaves(-6.0))
            .with(SWEEP_TIME, Seconds(30.0));
        let late = notes.iter().zip(2..);
        let late =
            late.map(|((pitch, velocity), id)| (samples(30.0, HZ), start(id, *pitch, *velocity)));
        let first = [(0, start(1, A, 0.9))];
        both(rig.play(first.into_iter().chain(late)), [31.0, 32.0])[0]
    };
    let [alone, beside] = [level(&[]), level(&[(F, 1.0)])];
    assert!(
        (beside - alone).abs() < 3.0,
        "{beside} dB, alone {alone} dB"
    );
}

#[test]
fn the_high_cut_takes_twelve_decibels_in_an_octave() {
    let play = |cut: f64, resonance| {
        let rig = still(HZ)
            .with(PARTIAL_TUNING, PartialTuning::Pure)
            .with(HIGH_CUT, Hertz(cut))
            .with(RESONANCE, Decibels(resonance));
        let sound = left(rig.play(held(&[(57.0, 1.0)])), [1.0, 2.0]);
        move |partial: f64| tone(&sound, HZ, partial * 220.0)
    };
    let open = play(40_000.0, 0.0);
    let cut = play(880.0, 0.0);
    let gain = |partial| cut(partial) - open(partial);
    let gains = [1.0, 4.0, 8.0, 16.0].map(gain);
    for (gain, wanted) in gains.iter().zip([0.0, -3.0, -12.3, -24.1]) {
        assert!((gain - gains[0] - wanted).abs() < 0.1, "{gains:?} dB");
    }
    let peak = play(880.0, 12.0);
    let stands_out = |partial| peak(partial) - cut(partial);
    let out = stands_out(4.0) - stands_out(16.0);
    // Two octaves above, the resonance still adds half a decibel.
    assert!((out - 11.5).abs() < 0.1, "{out}");
}

/// Each of these would be a volume as well, if nothing made up for it.
#[test]
fn only_the_level_and_the_player_change_how_loud_a_note_is() {
    type Change = fn(Rig<f64>) -> Rig<f64>;
    let changes: [(&str, Change); 9] = [
        ("one partial", |rig| {
            (1..PARTIALS).fold(rig, |rig, place| rig.with(PARTIAL_LEVEL.at(place), SILENCE))
        }),
        ("quiet partials", |rig| {
            (0..PARTIALS).fold(rig, |rig, place| {
                rig.with(PARTIAL_LEVEL.at(place), Decibels(-40.0))
            })
        }),
        ("dark", |rig| rig.with(HIGH_CUT, Hertz(100.0))),
        ("resonant", |rig| {
            rig.with(HIGH_CUT, Hertz(700.0))
                .with(RESONANCE, Decibels(18.0))
        }),
        ("wide", |rig| {
            rig.with(WIDTH, Ratio(1.0)).with(DETUNE, Hertz(1.0))
        }),
        ("unison", |rig| {
            rig.with(WIDTH, Ratio(1.0))
                .with(DETUNE, Hertz(1.0))
                .with(UNISON, Ratio(1.0))
                .with(UNISON_TIME, Seconds(1.0))
        }),
        ("breath", |rig| rig.with(BREATH, Ratio(1.0))),
        ("movement", |rig| {
            rig.with(MOVEMENT, Ratio(1.0))
                .with(MOVEMENT_TIME, Seconds(1.0))
        }),
        ("pulse", |rig| {
            rig.with(PULSE, Ratio(1.0))
                .with(MOVEMENT_TIME, Seconds(1.0))
        }),
    ];
    let level = |rig: Rig<f64>| {
        let sound = heard(rig.play(held(&[(64.0, 1.0)])), [1.0, 41.0]);
        mean(&sound.concat())
    };
    let usual = level(still(HZ));
    for (name, change) in changes {
        let away = level(change(still(HZ))) - usual;
        assert!(away.abs() < 1.5, "{name}: {away} dB");
    }
    let softer = level(still(HZ).with(LEVEL, Decibels(-20.0))) - usual;
    assert!((softer + 20.0).abs() < 1e-6, "{softer} dB");
}

#[test]
fn a_partial_fades_in_the_time_that_it_is_given() {
    let play = |ends| {
        let rig = only(&[(0, 1.0, 0.0), (1, 2.0, 0.0)])
            .with(PARTIAL_DECAY.at(1), Seconds(3.0))
            .play(held(&[(57.0, 1.0)]));
        let sound = left(rig, ends);
        [220.0, 440.0].map(|hertz| tone(&sound, HZ, hertz))
    };
    let [early, late] = [[0.2, 0.7], [1.7, 2.2]].map(play);
    assert!((early[0] - late[0]).abs() < 0.01);
    let fell = early[1] - late[1];
    assert!((fell - 30.0).abs() < 0.1, "{fell} dB in half of the time");
}

#[test]
fn a_sweep_leads_to_the_high_cut_and_leaves_the_pitch_of_the_note() {
    let play = |sweep, ends| {
        let rig = still(HZ)
            .with(HIGH_CUT, Hertz(880.0))
            .with(SWEEP, Octaves(sweep))
            .with(SWEEP_TIME, Seconds(4.0))
            .play(held(&[(57.0, 1.0)]));
        let sound = left(rig, ends);
        [1.0, 8.0].map(|partial| tone(&sound, HZ, partial * 220.0))
    };
    let begin = [0.05, 0.25];
    let [low, high] = play(0.0, begin);
    for sweep in [2.0, -2.0] {
        let [first, eighth] = play(sweep, begin);
        assert!((first - low).abs() < 0.1, "{sweep}: {first} dB, {low}");
        let more = eighth - high;
        assert!(more * sweep > 16.0, "{sweep}: {more} dB");
        let [_, end] = play(sweep, [5.0, 6.0]);
        assert!((end - high).abs() < 0.1, "{sweep}: {end} dB, {high}");
    }
}

#[test]
fn a_sweep_makes_no_note_much_louder_whatever_its_partials() {
    let partials: [&[(u32, f64, f64)]; 5] = [
        &[(3, 4.0, 0.0), (5, 6.0, -3.0), (7, 8.0, -6.0)],
        &[(0, 0.5, 0.0), (1, 1.0, 0.0)],
        &[(0, 0.25, -12.0), (1, 1.0, 0.0), (2, 2.0, 0.0)],
        &[(0, 0.25, -60.0), (1, 1.0, 0.0)],
        &[(0, 64.0, 0.0)],
    ];
    for partials in partials {
        for (cut, sweep) in [(100.0, 6.0), (200.0, 2.0), (1_200.0, -2.0), (1_200.0, -6.0)] {
            let rig = only(partials)
                .with(HIGH_CUT, Hertz(cut))
                .with(SWEEP, Octaves(sweep))
                .with(SWEEP_TIME, Seconds(2.0));
            let sound = left(rig.play(held(&[(48.0, 1.0)])), [0.0, 6.0]);
            let loudest = sound
                .chunks_exact(4_800)
                .map(mean)
                .fold(f64::MIN, math::max);
            let more = loudest - mean(&sound[5 * HZ as usize..]);
            assert!(more < 9.0, "{partials:?}, {cut} Hz, {sweep}: {more} dB");
        }
    }
}

#[test]
fn a_sweep_goes_on_at_its_pace() {
    let play = |sweep| {
        let rig = still(HZ)
            .with(HIGH_CUT, Hertz(880.0))
            .with(SWEEP, Octaves(sweep))
            .with(SWEEP_TIME, Seconds(4.0));
        let sound = left(rig.play(held(&[(57.0, 1.0)])), [0.9, 1.1]);
        tone(&sound, HZ, 8.0 * 220.0)
    };
    let more = play(2.0) - play(0.0);
    assert!((2.0..6.0).contains(&more), "{more} dB after a quarter");
}

/// How far the level of tenths of a second goes up and down, in decibels.
fn range(sound: &[f64]) -> f64 {
    let levels = sound.chunks_exact(HZ as usize / 10).map(mean);
    let ends = levels.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], level| {
        [math::min(low, level), math::max(high, level)]
    });
    ends[1] - ends[0]
}

#[test]
fn a_partial_leans_from_side_to_side_and_stays_in_the_middle_in_mono() {
    let play = |unison| {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(WIDTH, Ratio(1.0))
            .with(DETUNE, Hertz(1.0))
            .with(UNISON, Ratio(unison))
            .with(UNISON_TIME, Seconds(2.0));
        heard(rig.play(held(&[(81.0, 1.0)])), [1.0, 13.0])
    };
    let mono = |[left, right]: &[Vec<f64>; 2]| -> Vec<f64> {
        left.iter()
            .zip(right)
            .map(|(one, other)| one + other)
            .collect()
    };
    let one = play(0.0);
    assert!(range(&one[0]) > 6.0, "{}", range(&one[0]));
    assert!(range(&mono(&one)) < 0.01, "{}", range(&mono(&one)));
    let three = play(1.0);
    let moves = range(&mono(&three));
    assert!((2.0..9.0).contains(&moves), "{moves}");
}

#[test]
fn a_partial_leans_as_often_as_the_detune_says() {
    // Each at a pace of its own around it.
    let turns = |id| {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(WIDTH, Ratio(1.0))
            .with(DETUNE, Hertz(1.0));
        let sides = heard(rig.play([(0, start(id, 93.0, 1.0))]), [0.0, 20.0]);
        let [left, right] =
            sides.map(|side| -> Vec<f64> { side.chunks_exact(2_400).map(mean).collect() });
        let is_left: Vec<_> = left.iter().zip(&right).map(|(l, r)| l > r).collect();
        number(is_left.windows(2).filter(|two| two[0] != two[1]).count())
    };
    let often = (1..9).map(turns).sum::<f64>() / (8.0 * 2.0 * 20.0);
    assert!((0.8..1.2).contains(&often), "{often} Hz");
}

#[test]
fn unison_is_sharp_and_flat_and_takes_its_time() {
    let mono = |time, ends| -> Vec<f64> {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(WIDTH, Ratio(1.0))
            .with(DETUNE, Hertz(1.0))
            .with(UNISON, Ratio(1.0))
            .with(UNISON_TIME, Seconds(time));
        let [left, right] = heard(rig.play(held(&[(81.0, 1.0)])), ends);
        left.iter().zip(&right).map(|(l, r)| l + r).collect()
    };
    let sound = mono(1.0, [1.0, 21.0]);
    let power = |ends: [f64; 2]| {
        let ends = ends.map(|away| hertz(81.0) + away);
        0.5 * db(lines(&sound, HZ, ends).iter().sum())
    };
    let [flat, sharp] = [[-1.7, -0.4], [0.4, 1.7]].map(power);
    assert!((flat - sharp).abs() < 3.0, "{flat} dB, {sharp} dB");

    let [fast, slow] = [2.0, 60.0].map(|time| range(&mono(time, [1.0, 3.0])));
    assert!(fast > 2.0 * slow, "{fast} dB, {slow} dB");
}

#[test]
fn low_partials_are_near_the_middle() {
    let like = |pitch| {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(WIDTH, Ratio(1.0))
            .with(DETUNE, Hertz(1.0));
        let [left, right] = heard(rig.play(held(&[(pitch, 1.0)])), [1.0, 11.0]);
        likeness(&left, &right)
    };
    let [low, high] = [28.0, 88.0].map(like);
    assert!(low > 0.95 && high < 0.5, "{low}, {high}");
}

/// How the level of a tone goes around its mean, in quarters of a second.
fn course(sound: &[f64], hertz: f64) -> Vec<f64> {
    let parts = sound.chunks_exact(HZ as usize / 4);
    let levels = parts.map(|part| math::db_to_gain(tone(part, HZ, hertz)));
    let levels: Vec<_> = levels.collect();
    let mean = levels.iter().sum::<f64>() / number(levels.len());
    levels.iter().map(|level| level / mean - 1.0).collect()
}

#[test]
fn each_note_moves_by_itself() {
    for key in [MOVEMENT, PULSE] {
        let [one, other] = [1, 2].map(|id| {
            let rig = only(&[(0, 3.0, 0.0), (1, 1.0, 0.0)])
                .with(key, Ratio(1.0))
                .with(MOVEMENT_TIME, Seconds(4.0));
            let sound = left(rig.play([(0, start(id, 57.0, 1.0))]), [0.0, 24.0]);
            course(&sound, 3.0 * 220.0)
        });
        let together = likeness(&one, &other);
        assert!(together < 0.9, "{}: {together}", key.name());
    }
}

#[test]
fn each_partial_leans_by_itself() {
    let rig = only(&[(0, 5.0, 0.0), (1, 7.0, 0.0)])
        .with(PARTIAL_TUNING, PartialTuning::Pure)
        .with(WIDTH, Ratio(1.0))
        .with(DETUNE, Hertz(0.3));
    let sound = left(rig.play(held(&[(69.0, 1.0)])), [0.0, 30.0]);
    let [one, other] = [5.0, 7.0].map(|partial| course(&sound, partial * 440.0));
    let together = likeness(&one, &other);
    assert!(together.abs() < 0.9, "{together}");
}

#[test]
fn each_partial_swells_by_itself() {
    let play = |key: Key<Ratio>| {
        let rig = only(&[(0, 1.0, 0.0), (1, 3.0, 0.0)])
            .with(key, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(4.0))
            .play(held(&[(57.0, 1.0)]));
        let sound = left(rig, [1.0, 25.0]);
        [220.0, 3.0 * 220.0].map(|hertz| course(&sound, hertz))
    };
    for key in [MOVEMENT, PULSE] {
        let [first, third] = play(key);
        let deepest = third.iter().copied().fold(0.0, math::min);
        assert!(deepest < -0.7, "{}: {deepest}", key.name());
        let together = likeness(&first, &third);
        assert!(together.abs() < 0.9, "{}: {together}", key.name());
    }
}

/// Air around the note, but not so low that it would rumble.
#[test]
fn breath_lies_around_the_partials() {
    let air = |pitch, breath| {
        let rig = only(&[(0, 1.0, 0.0)])
            .with(BREATH, Ratio(breath))
            .play(held(&[(pitch, 1.0)]));
        let sound = left(rig, [1.0, 21.0]);
        let note = hertz(pitch);
        let around = lines(&sound, HZ, [note + 10.0, note + 60.0]);
        let whole = lines(&sound, HZ, [note - 5.0, note + 5.0]);
        0.5 * db(around.iter().sum::<f64>() / whole.iter().sum::<f64>())
    };
    assert!(air(81.0, 0.0) < -80.0);
    let [half, full] = [0.5, 1.0].map(|breath| air(81.0, breath));
    assert!((full - half - 6.0).abs() < 0.5, "{half} dB, {full} dB");
    assert!(air(33.0, 1.0) < full - 15.0);
}

#[test]
fn breath_is_as_wide_as_the_note() {
    let like = |width| {
        let play = |breath| {
            let rig = only(&[(0, 1.0, 0.0)])
                .with(WIDTH, Ratio(width))
                .with(BREATH, Ratio(breath));
            heard(rig.play(held(&[(81.0, 1.0)])), [1.0, 11.0])
        };
        let (with, without) = (play(1.0), play(0.0));
        let [left, right] = [0, 1].map(|side| -> Vec<f64> {
            let (with, without) = (&with[side], &without[side]);
            let of = |one: &[f64]| one.iter().zip(without).map(|(a, b)| a * b).sum::<f64>();
            let part = of(with) / of(without);
            let both = with.iter().zip(without);
            both.map(|(with, without)| with - part * without).collect()
        });
        likeness(&left, &right)
    };
    let [narrow, wide] = [0.0, 1.0].map(like);
    assert!(narrow > 0.95 && wide.abs() < 0.3, "{narrow}, {wide}");
}

#[test]
fn the_first_four_partials_have_breath_for_as_long_as_they_sound() {
    let air = |place, decay, ends| {
        // The other one keeps the note going, far above.
        let rig = only(&[(place, 1.0, 0.0), (15, 8.0, 0.0)])
            .with(BREATH, Ratio(1.0))
            .with(PARTIAL_DECAY.at(place), Seconds(decay));
        let sound = left(rig.play(held(&[(81.0, 1.0)])), ends);
        0.5 * db(lines(&sound, HZ, [890.0, 940.0]).iter().sum())
    };
    let four = [0, 1, 2, 3].map(|place| air(place, 1_000.0, [1.0, 11.0]));
    let first = four[0];
    assert!(four.iter().all(|one| (one - first).abs() < 2.0), "{four:?}");
    let fifth = air(4, 1_000.0, [1.0, 11.0]);
    assert!(fifth < first - 40.0, "{fifth} dB, {first} dB");
    let faded = air(0, 1.0, [2.0, 12.0]);
    assert!(faded < first - 40.0, "{faded} dB, {first} dB");
}

/// What a touch adds to both sides of a note.
fn touch(change: impl Fn(Rig<f64>) -> Rig<f64>, notes: &[(usize, NoteAction)]) -> [Vec<f64>; 2] {
    let [with, without] = [Decibels(0.0), SILENCE].map(|level| {
        let rig = change(only(&[(0, 1.0, 0.0)])).with(TOUCH, level);
        heard(rig.play(notes.to_vec()), [0.0, 1.0])
    });
    let sides = with.iter().zip(&without);
    let sides = sides.map(|(with, without)| {
        let both = with.iter().zip(without);
        both.map(|(with, without)| with - without).collect()
    });
    sides.collect::<Vec<_>>().try_into().expect("stereo")
}

/// The part of a sound between two moments in seconds.
fn between(sound: &[f64], [from, to]: [f64; 2]) -> &[f64] {
    &sound[samples(from, HZ)..samples(to, HZ)]
}

#[test]
fn a_touch_is_as_loud_as_the_note_and_fades_in_its_time() {
    let note = held(&[(69.0, 1.0)]);
    let level = |time: f64, cut: f64, part| {
        let [left, right] = touch(
            |rig| {
                rig.with(TOUCH_TIME, Seconds(time))
                    .with(HIGH_CUT, Hertz(cut))
            },
            &note,
        );
        let differs = left
            .iter()
            .zip(&right)
            .map(|(one, other)| (one - other).abs());
        assert!(differs.fold(0.0, math::max) < 1e-9, "it is in the middle");
        mean(between(&left, part))
    };
    let tone = mean(&left(only(&[(0, 1.0, 0.0)]).play(note.clone()), [0.2, 0.4]));
    for cut in [500.0, 8_000.0] {
        let start = level(5.0, cut, [0.1, 0.2]);
        assert!((start + 1.8 - tone).abs() < 2.5, "{cut}: {start}, {tone}");
    }
    let [early, late] = [[0.05, 0.1], [0.45, 0.5]].map(|part| level(1.0, 8_000.0, part));
    assert!((early - late - 24.0).abs() < 1.5, "{early}, {late}");
    assert!(level(0.07, 8_000.0, [0.3, 1.0]) < -200.0);
}

#[test]
fn a_touch_lies_below_the_high_cut_and_outlasts_a_short_note() {
    let highs = |cut: f64, sweep: f64| {
        let [left, _] = touch(
            |rig| {
                rig.with(TOUCH_TIME, Seconds(5.0))
                    .with(HIGH_CUT, Hertz(cut))
                    .with(SWEEP, Octaves(sweep))
            },
            &held(&[(69.0, 1.0)]),
        );
        let power = |ends| lines(&left, HZ, ends).iter().sum::<f64>();
        0.5 * db(power([4_000.0, 8_000.0]) / power([200.0, 400.0]))
    };
    let [dark, bright, swept] =
        [(500.0, 0.0), (8_000.0, 0.0), (500.0, 4.0)].map(|(cut, sweep)| highs(cut, sweep));
    assert!(bright > dark + 30.0, "{dark}, {bright}");
    assert!((swept - bright).abs() < 1.0, "{swept}, {bright}");

    let highs = |timbre: f64| {
        let timbre = change(1, NoteChange::Timbre(amount(timbre)));
        let [left, _] = touch(
            |rig| {
                rig.with(TOUCH_TIME, Seconds(5.0))
                    .with(HIGH_CUT, Hertz(1_000.0))
            },
            &[(0, start(1, 69.0, 1.0)), (0, timbre)],
        );
        let power = |ends| lines(&left, HZ, ends).iter().sum::<f64>();
        0.5 * db(power([4_000.0, 8_000.0]) / power([200.0, 400.0]))
    };
    let [dark, bright] = [0.0, 1.0].map(highs);
    assert!(bright > dark + 10.0, "{dark}, {bright}");

    let short = [(0, start(1, 69.0, 1.0)), (480, end(1))];
    let [left, _] = touch(
        |rig| {
            rig.with(RELEASE, Seconds(0.001))
                .with(TOUCH_TIME, Seconds(2.0))
        },
        &short,
    );
    let [early, late] = [[0.1, 0.2], [0.8, 0.9]].map(|part| mean(between(&left, part)));
    assert!((early - late - 21.0).abs() < 1.5, "{early}, {late}");
}

#[test]
fn each_note_has_a_touch_of_its_own() {
    let noise = |id| {
        let [left, _] = touch(
            |rig| rig.with(TOUCH_TIME, Seconds(5.0)),
            &[(0, start(id, 69.0, 1.0))],
        );
        left
    };
    assert_eq!(noise(1), noise(1));
    assert!(likeness(&noise(1), &noise(2)).abs() < 0.1);
}

/// Later notes have no touch, and take the voice of the first one while the touch of that still sounds.
#[test]
fn nothing_of_a_touch_is_left_in_a_voice_that_is_taken() {
    let play = |touch: Decibels| {
        let rig = only(&[(0, 1.0, 0.0)])
            .set(VOICES, 1)
            .with(TOUCH, touch)
            .with(TOUCH_TIME, Seconds(5.0));
        let notes = (0..5).map(|id| (9_600 * id, start(id as u64, 57.0, 1.0)));
        let sound = rig.play(notes).steps(3_000);
        let sound = sound.run_with(&[], |step, time, control| {
            if step == 50 {
                control
                    .send_value(NODE, TOUCH, time, SILENCE)
                    .expect("room");
            }
        });
        sound.sound.into_iter().next().expect("a side")
    };
    let (with, without) = (play(Decibels(0.0)), play(SILENCE));
    assert_ne!(with[..9_600], without[..9_600]);
    assert_eq!(with[48_000..], without[48_000..]);
}

/// Partials that nobody hears are not computed. Once they are heard again they belong to the note as it is
/// then.
#[test]
fn partials_that_were_silent_come_back_where_they_belong() {
    let silent_from = |notes: Vec<(usize, NoteAction)>, ratio: f64| {
        let rig = only(&[(0, 1.0, 0.0), (4, ratio, 0.0)]).with(PARTIAL_TUNING, PartialTuning::Pure);
        let sound = rig.play(notes).steps(3_000);
        let sound = sound.run_with(&[], |step, time, control| {
            let level = match step {
                100 => SILENCE,
                1_200 => Decibels(0.0),
                _ => return,
            };
            let sent = control.send_value(NODE, PARTIAL_LEVEL.at(4), time, level);
            sent.expect("room");
        });
        sound.sound.into_iter().next().expect("a side")
    };

    // Two notes at one pitch are in step.
    for (offset, pitch) in [(0, 57.0), (7, 57.0), (16, 69.4), (31, 69.4)] {
        let one = vec![(0, start(1, pitch, 1.0))];
        let two = vec![one[0], (32_000 + offset, start(2, pitch, 1.0))];
        let level = |notes| {
            let sound = silent_from(notes, 5.0);
            tone(&sound[60_000..90_000], HZ, 5.0 * hertz(pitch))
        };
        let more = level(two) - level(one);
        assert!((more - 6.0).abs() < 0.3, "{pitch}, {offset}: {more} dB");
    }

    // Nothing is heard of the pitch from before the silence.
    let bent = change(1, NoteChange::Pitch(Pitch::new(33.0).expect("in range")));
    let notes = vec![(0, start(1, 81.0, 1.0)), (28_800, bent)];
    let high = tick(&silent_from(notes, 8.0), HZ, 33_600);
    assert!(high < -80.0, "{high}");
}

/// Out of step, both could cancel each other.
#[test]
fn a_repeated_note_goes_on_in_step_with_the_one_that_sounds() {
    let at = 200 * still(HZ).step() + 7;
    let play = |id, over: usize| {
        let rig = still(HZ)
            .with(RELEASE, Seconds(20.0))
            .with(DETUNE, Hertz(0.3))
            .with(WIDTH, Ratio(1.0));
        let notes = [
            (0, start(1, 57.0, 1.0)),
            (at + over, end(1)),
            (at, start(id, 57.0, 1.0)),
        ];
        left(rig.play(notes), [0.0, 0.5])
    };
    for (id, over) in (2..12).zip([0, 1, 960].into_iter().cycle()) {
        let sound = play(id, over);
        let level = |ends: std::ops::Range<usize>| mean(&sound[ends]);
        let more = level(at + 240..at + 2_640) - level(at - 2_400..at);
        assert!(
            (more - 6.0).abs() < 0.6,
            "note {id}, {over} samples over: {more} dB"
        );
    }
}

#[test]
fn a_fixed_start_makes_all_attacks_the_same() {
    let play = |start_phase, first: usize| {
        let rig = still(HZ)
            .with(START_PHASE, start_phase)
            .with(DETUNE, Hertz(0.3))
            .with(WIDTH, Ratio(1.0))
            .play([(first, start(first as u64 + 1, 57.0, 1.0))]);
        let sound = left(rig, [0.0, 0.1]);
        sound[first..first + 480].to_vec()
    };
    let same = |phase| likeness(&play(phase, 0), &play(phase, 45));
    assert!(same(StartPhase::Fixed) > 0.999_9);
    assert!(same(StartPhase::Chance) < 0.99);
}

#[test]
fn a_plucked_note_falls_to_its_sustain() {
    let rig = still(HZ)
        .with(DECAY, Seconds(1.0))
        .with(SUSTAIN, Ratio(0.25))
        .play(held(&[(57.0, 1.0)]));
    let sound = left(rig, [0.0, 3.0]);
    let fell = mean(&sound[240..720]) - mean(&sound[96_000..]);
    assert!((fell - 12.0).abs() < 1.0, "{fell} dB");
}

#[test]
fn the_player_changes_level_colour_and_pitch() {
    let play = |rig: Rig<f64>, velocity, to: Option<NoteChange>| {
        let mut notes = held(&[(57.0, velocity)]);
        notes.extend(to.map(|to| (1, change(1, to))));
        left(rig.play(notes), [1.0, 2.0])
    };
    let usual = mean(&play(still(HZ), 1.0, None));
    let away = |rig, velocity, to| mean(&play(rig, velocity, to)) - usual;

    let soft = away(still(HZ).with(VELOCITY_TO_LEVEL, Decibels(12.0)), 0.5, None);
    assert!((soft + 6.0).abs() < 1e-6, "{soft} dB");
    let pressed = NoteChange::Pressure(amount(0.5));
    let rig = still(HZ).with(PRESSURE_TO_LEVEL, Decibels(12.0));
    let pressed = away(rig, 1.0, Some(pressed));
    assert!((pressed - 6.0).abs() < 0.01, "{pressed} dB");

    let bright = |timbre| {
        let rig = still(HZ)
            .with(HIGH_CUT, Hertz(880.0))
            .with(TIMBRE_TO_HIGH_CUT, Octaves(2.0));
        let sound = play(rig, 1.0, Some(NoteChange::Timbre(amount(timbre))));
        tone(&sound, HZ, 8.0 * 220.0) - tone(&sound, HZ, 220.0)
    };
    let [dark, middle, light] = [0.0, 0.5, 1.0].map(bright);
    assert!(dark < middle - 10.0, "{dark}, {middle}");
    assert!(light > middle + 6.0, "{light}, {middle}");

    let bent = NoteChange::Pitch(Pitch::new(62.0).expect("in range"));
    let sound = play(still(HZ), 1.0, Some(bent));
    assert!(tone(&sound, HZ, hertz(62.0)) > tone(&sound, HZ, 220.0) + 60.0);
}

#[test]
fn a_note_that_sounds_hears_its_parameters() {
    let rig = only(&[(0, 1.0, 0.0), (1, 2.0, 0.0)]).play(held(&[(57.0, 1.0)]));
    let sound = rig.steps(6_000).run_with(&[], |step, time, control| {
        if step == 1_500 {
            let sent = control.send_value(NODE, PARTIAL_LEVEL.at(1), time, SILENCE);
            sent.expect("room");
        }
    });
    let level = |second: usize| {
        let at = second * HZ as usize;
        tone(&sound.sound[0][at..at + 40_000], HZ, 440.0)
    };
    assert!(level(2) < level(0) - 60.0, "{}, {}", level(0), level(2));
}

/// How loud the highest octaves are at most in a short part, while a parameter leaps again and again.
fn highs<T: ParameterType>(key: Key<T>, ends: [T; 2]) -> f64 {
    highs_of(still(HZ), key, ends)
}

/// The same in a note that has more than partials.
fn highs_of<T: ParameterType>(rig: Rig<f64>, key: Key<T>, ends: [T; 2]) -> f64 {
    let dark = with_only(rig, &[(0, 1.0, 0.0), (1, 2.0, -6.0), (2, 3.0, -9.0)])
        .play(held(&[(57.0, 1.0)]))
        .steps(6_000);
    let sound = dark.run_with(&[], |step, time, control| {
        if step >= 300 && step % 50 == 0 {
            let value = ends[step / 50 % 2];
            control.send_value(NODE, key, time, value).expect("room");
        }
    });
    tick(&sound.sound[0], HZ, 12_000)
}

/// None of the partials is as high as a tick.
#[test]
fn no_parameter_ticks_when_it_leaps() {
    let ticks = [
        highs(PARTIAL_LEVEL.at(1), [Decibels(0.0), SILENCE]),
        highs(PARTIAL_PITCH.at(1), [Plain(2.0), Plain(3.0)]),
        highs(HIGH_CUT, [Hertz(40_000.0), Hertz(100.0)]),
        highs(RESONANCE, [Decibels(0.0), Decibels(18.0)]),
        highs(SWEEP, [Octaves(-6.0), Octaves(6.0)]),
        highs(MOVEMENT, [Ratio(0.0), Ratio(1.0)]),
        highs(PULSE, [Ratio(0.0), Ratio(1.0)]),
        highs(UNISON, [Ratio(0.0), Ratio(1.0)]),
        highs(DETUNE, [Hertz(0.0), Hertz(5.0)]),
        highs(WIDTH, [Ratio(0.0), Ratio(1.0)]),
    ];
    assert!(ticks.iter().all(|tick| *tick < -65.0), "{ticks:?}");
    // Breath reaches higher than the partials do.
    let step = ControlStep::new(256).expect("a power of two");
    let rate = SampleRate::new(HZ).expect("a rate");
    let session = Session::new(rate).with_step(step);
    let airy = || {
        Rig::in_session::<Additive>(session.clone(), Layout::stereo())
            .still(MOVEMENT)
            .with(HIGH_CUT, Hertz(40_000.0))
            .with(BREATH, Ratio(1.0))
    };
    let rests = highs_of(airy(), WIDTH, [Ratio(1.0); 2]);
    let leaps = highs_of(airy(), WIDTH, [Ratio(0.0), Ratio(1.0)]);
    assert!(leaps < rests + 3.0, "{leaps} dB, at rest {rests} dB");
    // It goes in a line within a control step, as in every node.
    let level = highs(LEVEL, [Decibels(0.0), SILENCE]);
    assert!(level < -45.0, "{level}");
}

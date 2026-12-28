//! The synthesizer: clean tones, exact starts, voices that give way, and what a player does.

use std::f64::consts::TAU;

use tonemill_core::control::Core;
use tonemill_core::data::{Data, DataId, DataStore};
use tonemill_core::graph::{Graph, NodeSpec};
use tonemill_core::node::Session;
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::profile::Profile;
use tonemill_core::registry::Registry;
use tonemill_core::unit::{
    Decibels, Hertz, Octaves, QuarterNotes, Rate, Ratio, Seconds, Semitones,
};
use tonemill_core::{
    Amount, Flicks, Layout, Meter, NoteAction, NoteChange, NoteId, Pitch, Position, Sample, Tempo,
    Transport, math,
};
use tonemill_nodes::synthesizer::{
    self as synth, Filtering, SlowWave, StartPhase, Synthesizer, Waveform,
};
use tonemill_nodes::tools::{GlideNotes, Slope, VoiceMode};

use crate::measure::tick;
use crate::rig::{NODE, Rig};
use crate::support::{bin, db, number, rate, spectrum};

const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
const WAVES: [Waveform; 4] = [
    Waveform::Saw,
    Waveform::Pulse,
    Waveform::Triangle,
    Waveform::Sine,
];
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);
/// The samples of a spectrum.
const SAMPLES: usize = 1 << 15;

fn synthesizer<S: Sample>(hz: u32) -> Rig<S> {
    Rig::new::<Synthesizer>(hz, Layout::mono())
}

/// One oscillator with nothing behind it, that starts at phase 0 and holds its level.
fn plain(hz: u32) -> Rig<f64> {
    bare(synthesizer(hz))
}

fn bare(rig: Rig<f64>) -> Rig<f64> {
    rig.with(synth::OSCILLATOR_LEVEL.at(0), Decibels(0.0))
        .with(synth::OSCILLATOR_LEVEL.at(1), SILENCE)
        .with(synth::FINE_TUNING.at(1), Semitones(0.0))
        .with(synth::START_PHASE, StartPhase::Fixed)
        .with(synth::FILTER, Filtering::Off)
        .with(synth::SUSTAIN, Ratio(1.0))
        .with(synth::ATTACK, Seconds(0.002))
}

fn start(id: u64, pitch: f64, velocity: f64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(pitch).expect("a pitch"),
        velocity: Amount::clamped(velocity),
    }
}

fn end(id: u64) -> NoteAction {
    let velocity = Amount::HALF;
    NoteAction::End {
        id: NoteId(id),
        velocity,
    }
}

fn change(id: u64, to: NoteChange) -> NoteAction {
    let over = Flicks::ZERO;
    NoteAction::Change {
        id: NoteId(id),
        to,
        over,
    }
}

/// So many samples, of which only `input` hears something.
fn hear<S: Sample>(rig: &Rig<S>, samples: usize, input: impl Fn(usize) -> f64) -> Vec<Vec<S>> {
    let input = (0..samples).map(|place| S::from_f64(input(place)));
    rig.run(&[&[input.collect()]]).sound
}

/// Left and right.
fn listen<S: Sample>(rig: &Rig<S>, samples: usize) -> Vec<Vec<S>> {
    hear(rig, samples, |_| 0.0)
}

fn semitones(hertz: f64) -> f64 {
    69.0 + 12.0 * math::log2(hertz / 440.0)
}

/// The peaks of the sines in a part of a sound, which may begin and end anywhere.
fn tones(sound: &[f64]) -> Vec<f64> {
    let windowed = sound.iter().enumerate().map(|(place, sample)| {
        let turn =
            |times: f64| math::cos(times * TAU * (number(place) + 0.5) / number(sound.len()));
        // Blackman and Harris.
        let window = 0.358_75 - 0.488_29 * turn(1.0) + 0.141_28 * turn(2.0) - 0.011_68 * turn(3.0);
        sample * window / 0.358_75
    });
    spectrum(&windowed.collect::<Vec<_>>())
}

/// The strongest tone below 0.9 of Nyquist that is no harmonic of the one in this bin, in decibels
/// against the strongest one.
fn false_tones(sound: &[f64], tone: usize) -> f64 {
    let tones = tones(sound);
    let loudest = tones[1..].iter().copied().fold(0.0, math::max);
    let beside = tones[..sound.len() * 9 / 20].iter().enumerate();
    // The window makes a tone nine bins wide. What is constant is not heard.
    let beside = beside.filter(|(bin, _)| (5..=tone - 5).contains(&(bin % tone)));
    db(beside.map(|(_, level)| *level).fold(0.0, math::max) / loudest)
}

/// What is left of a held note with whole cycles in a spectrum, once it has settled, and its bin.
fn held(rig: Rig<f64>, hz: u32, hertz: f64) -> (usize, Vec<f64>) {
    // About as long at every rate, so that the harmonics of low tones lie apart.
    let samples = if hz < 88_200 { SAMPLES } else { 4 * SAMPLES };
    let tone = bin(hertz / f64::from(hz), samples);
    let hertz = number(tone) / number(samples) * f64::from(hz);
    let rig = rig.play([(0, start(1, semitones(hertz), 1.0))]);
    let wait = usize::try_from(hz / 2).expect("a small number");
    let sound = listen(&rig, wait + samples);
    (tone, sound[0][wait..wait + samples].to_vec())
}

/// The level of a sound without its constant part, in decibels.
fn level(sound: &[f64]) -> f64 {
    let mean = sound.iter().sum::<f64>() / number(sound.len());
    let power = sound.iter().map(|one| (one - mean) * (one - mean));
    db((power.sum::<f64>() / number(sound.len())).sqrt())
}

/// The part of a sound above 1.5 kHz against all of it, in decibels.
fn brightness(sound: &[f64], hz: u32) -> f64 {
    let spectrum = tones(sound);
    let power = |bins: &[f64]| bins.iter().map(|one| one * one).sum::<f64>();
    let from = bin(1_500.0 / f64::from(hz), sound.len());
    0.5 * db(power(&spectrum[from..]) / power(&spectrum[5..]))
}

/// The frequency of a sine, by how often it goes up through zero.
fn frequency(sound: &[f64], hz: u32) -> f64 {
    let ups = sound
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0);
    let ups: Vec<_> = ups
        .map(|(place, pair)| number(place) + pair[0] / (pair[0] - pair[1]))
        .collect();
    number(ups.len() - 1) * f64::from(hz) / (ups[ups.len() - 1] - ups[0])
}

/// Every wave at every pitch keeps the promise of the tables: no false tone above -120 dB, and every
/// harmonic of a saw up to 0.9 of Nyquist.
#[test]
fn all_waves_are_clean() {
    for hz in RATES {
        for hertz in [20.0, 110.0, 1_000.0, 4_000.0, 10_000.0] {
            for wave in WAVES {
                let (tone, sound) = held(plain(hz).with(synth::WAVE.at(0), wave), hz, hertz);
                let false_tones = false_tones(&sound, tone);
                assert!(
                    false_tones < -120.0,
                    "{wave:?}, {hertz} at {hz} Hz: {false_tones}"
                );
                if wave != Waveform::Saw {
                    continue;
                }
                let spectrum = spectrum(&sound);
                let harmonics = (sound.len() * 9 / 20 - 1) / tone;
                for harmonic in 1..=harmonics {
                    let level = spectrum[harmonic * tone] * number(harmonic) / spectrum[tone];
                    let what = format!("harmonic {harmonic} of {hertz} at {hz} Hz");
                    assert!(db(level).abs() < 0.1, "{what}: {}", db(level));
                }
            }
        }
    }
}

/// What the design promises for a sine that modulates, and what is left with waves that have edges
/// of their own.
#[test]
fn tones_that_modulate_each_other_are_clean() {
    let modulated = |hz, depth, by| {
        plain(hz)
            .with(synth::FREQUENCY_MODULATION, Ratio(depth))
            .with(synth::WAVE.at(1), by)
    };
    for hz in RATES {
        for hertz in [440.0, 2_500.0, 5_000.0, 10_000.0] {
            for depth in [0.3, 1.0, 2.0] {
                let (tone, sound) = held(modulated(hz, depth, Waveform::Sine), hz, hertz);
                let by_sine = false_tones(&sound, tone);
                assert!(by_sine < -110.0, "{hertz} at {hz} Hz, {depth}: {by_sine}");
                let (tone, sound) = held(modulated(hz, depth, Waveform::Saw), hz, hertz);
                let by_saw = false_tones(&sound, tone);
                assert!(
                    by_saw < -95.0,
                    "{hertz} at {hz} Hz, {depth} by a saw: {by_saw}"
                );
            }
            for wave in WAVES {
                let ring = plain(hz)
                    .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
                    .with(synth::RING_LEVEL, Decibels(0.0))
                    .with(synth::WAVE, wave);
                // The product has its lowest tone at twice the pitch, and none at the pitch.
                let (tone, sound) = held(ring, hz, hertz);
                let ring = math::min(false_tones(&sound, 2 * tone), false_tones(&sound, tone));
                assert!(
                    ring < -110.0,
                    "ring of {wave:?}, {hertz} at {hz} Hz: {ring}"
                );
            }
        }
    }
}

/// The same for sound from outside, and in *draft*, which computes at a lower rate.
#[test]
fn a_sound_from_outside_modulates_all_voices() {
    let hz = 48_000;
    let tone = bin(880.0 / f64::from(hz), SAMPLES);
    let run = |session: Session, depth: f64| {
        let hertz = number(tone) / number(SAMPLES) * f64::from(hz);
        let rig = bare(Rig::in_session::<Synthesizer>(session, Layout::mono()))
            .with(synth::INPUT_MODULATION, Ratio(depth))
            .with(synth::WAVE, Waveform::Sine)
            .play([(0, start(1, semitones(hertz), 1.0))]);
        let input = |place| 0.5 * crate::support::sine(tone, SAMPLES, place);
        let sound = hear(&rig, 2 * SAMPLES, input);
        sound[0][SAMPLES..].to_vec()
    };
    let render = || Session::new(rate(hz));
    let straight = spectrum(&run(render(), 0.0));
    assert!(db(straight[2 * tone] / straight[tone]) < -120.0);
    let sound = run(render(), 1.0);
    let bent = spectrum(&sound);
    assert!(
        db(bent[2 * tone] / bent[tone]) > -20.0,
        "it is not modulated"
    );
    assert!(false_tones(&sound, tone) < -120.0);
    let draft = run(render().with_profile(Profile::draft()), 1.0);
    assert!(false_tones(&draft, tone) < -70.0);
}

/// Drive in every combination that the design wants measured.
#[test]
fn driven_voices_are_clean() {
    for hz in RATES {
        let driven = |drive| plain(hz).with(synth::DRIVE, Decibels(drive));
        for hertz in [110.0, 1_000.0, 5_000.0, 15_000.0] {
            let sine = |rig: Rig<f64>| rig.with(synth::WAVE.at(1), Waveform::Sine);
            let cases = [
                ("6 dB", driven(6.0)),
                ("24 dB", driven(24.0)),
                (
                    "modulated",
                    sine(driven(24.0)).with(synth::FREQUENCY_MODULATION, Ratio(1.0)),
                ),
                (
                    "a ring",
                    sine(driven(24.0)).with(synth::RING_LEVEL, Decibels(0.0)),
                ),
                (
                    "a filter",
                    driven(24.0)
                        .with(synth::FILTER, Filtering::Low)
                        .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
                        .with(synth::RESONANCE, Ratio(0.5)),
                ),
            ];
            for (what, rig) in cases {
                let (tone, sound) = held(rig, hz, hertz);
                let false_tones = false_tones(&sound, tone);
                assert!(
                    false_tones < -100.0,
                    "{what}, {hertz} at {hz} Hz: {false_tones}"
                );
            }
        }
    }
}

/// More drive changes the sound and not how loud it is, and the way there has no gap.
#[test]
fn drive_keeps_the_level() {
    let hz = 48_000;
    let driven = |drive| {
        let rig = plain(hz).with(synth::DRIVE, Decibels(drive));
        level(&held(rig, hz, 110.0).1)
    };
    let straight = driven(0.0);
    for drive in [1.0, 6.0, 12.0, 24.0] {
        let louder = driven(drive) - straight;
        assert!(louder.abs() < 2.0, "{drive} dB: {louder}");
    }

    let rig = plain(hz).play([(0, start(1, 57.0, 1.0))]);
    let input = [vec![0.0; 48_000]];
    // Over to another rate, and back after a while.
    let sound = rig.run_with(&[&input], |step, time, control| {
        let drive = if (200..400).contains(&step) { 0.1 } else { 0.0 };
        control
            .send_value(NODE, synth::DRIVE, time, Decibels(drive))
            .expect("room");
    });
    let cycle = 48_000 / 220;
    let levels = sound.sound[0][4_800..].chunks_exact(cycle).map(level);
    for (place, now) in levels.enumerate() {
        assert!((now - straight).abs() < 0.2, "{place}: {now}, {straight}");
    }
}

/// The first note needs no setting: it is in tune, heard at once, and leaves room for a chord.
#[test]
fn the_first_note_is_right() {
    for hz in RATES {
        let second = usize::try_from(hz).expect("a small number");
        for at in [0, 1, 777] {
            let melody = [(at, start(1, 60.0, 0.8)), (second / 2, end(1))];
            let rig = synthesizer::<f32>(hz).play(melody);
            let sound = rig.run(&[&[vec![0.0; 2 * second]]]);
            let left = &sound.sound[0];
            assert!(left[..at].iter().all(|one| *one == 0.0), "before {at}");
            assert_ne!(left[at..at + 2], [0.0; 2], "at {at}");
            let loudest = |sound: &[f32]| {
                let peak = sound.iter().copied().map(f32::abs).fold(0.0, math::max);
                db(peak.into())
            };
            let attack = loudest(&left[at..at + second / 100]);
            let all = loudest(left);
            assert!(
                attack > all - 6.0 && (-20.0..-6.0).contains(&all),
                "{attack}, {all}"
            );
            assert!(sound.awake < second * 3 / 2, "it does not rest at {hz} Hz");
            assert!(left[sound.awake..].iter().all(|one| *one == 0.0));
        }
    }
    let samples = 48_000;
    let sound = listen(
        &synthesizer::<f64>(48_000).play([(0, start(1, 60.0, 0.8))]),
        2 * samples,
    );
    let spectrum = spectrum(&sound[0][samples..samples + SAMPLES]);
    let loudest = (1..SAMPLES / 2).max_by(|a, b| spectrum[*a].total_cmp(&spectrum[*b]));
    let hertz = number(loudest.expect("a bin")) * 48_000.0 / number(SAMPLES);
    assert!((hertz - 262.2).abs() < 1.5, "{hertz}");
}

/// Without a note it is exactly silent, whatever comes into it, and costs nothing.
#[test]
fn without_notes_it_rests() {
    let rig = synthesizer::<f64>(48_000)
        .with(synth::INPUT_MODULATION, Ratio(2.0))
        .play([]);
    let input: Vec<f64> = (0..9_600).map(|place| math::sin(number(place))).collect();
    let heard = rig.run(&[&[input]]);
    assert!(heard.sound.iter().flatten().all(|one| *one == 0.0));
    assert!(heard.awake <= 64, "{}", heard.awake);
}

#[test]
fn the_same_notes_sound_the_same_in_all_blocks() {
    // More notes than voices, so that some have to go in the middle of it.
    let melody = (0..40_u64).flat_map(|note| {
        let at = usize::try_from(note).expect("a small number") * 131;
        let pitch = 40.0 + number(at % 37);
        [(at, start(note, pitch, 0.7)), (at + 900, end(note))]
    });
    let melody: Vec<_> = melody.collect();
    let run = |block| {
        let rig = synthesizer::<f32>(48_000)
            .set(synth::VOICES, 3)
            .with(synth::DRIVE, Decibels(3.0))
            .play(melody.clone());
        listen(&rig.block(block), 9_600)
    };
    let whole = run(64);
    assert!(whole[0].iter().any(|one| one.abs() > 0.05));
    for block in [1, 7, 31, 48] {
        assert!(run(block) == whole, "blocks of {block}");
    }
}

/// With a fixed phase all attacks are the same. By chance, each note has its own.
#[test]
fn attacks_repeat_if_the_phase_is_fixed() {
    let attack = |phase, at: usize, id: u64| {
        let rig = synthesizer::<f64>(48_000)
            .with(synth::START_PHASE, phase)
            .play([(at, start(id, 45.0, 1.0))]);
        listen(&rig, at + 2_000)[0][at..].to_vec()
    };
    let difference = |a: &[f64], b: &[f64]| {
        let most = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        db(most.fold(0.0, math::max))
    };
    let [first, second] = [(64, 1), (64 * 9, 2)].map(|(at, id)| attack(StartPhase::Fixed, at, id));
    assert!(difference(&first, &second) < -200.0);
    // Between two control steps, only what goes in lines between them differs.
    let between = attack(StartPhase::Fixed, 100, 3);
    assert!(difference(&first, &between) < -45.0);
    let [first, second] = [(64, 1), (64 * 9, 2)].map(|(at, id)| attack(StartPhase::Chance, at, id));
    assert!(difference(&first, &second) > -30.0);
}

/// A voice that is taken leaves no tick, also when a flood of notes takes them all again and again,
/// with every rate at which voices are computed. If the notes come even faster than voices fade, the
/// rest of a fade is still heard.
#[test]
fn giving_way_does_not_click() {
    let hz = 48_000;
    for (drive, apart) in [(0.0, 211), (0.1, 211), (0.0, 23), (0.1, 23)] {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::START_PHASE, StartPhase::Chance)
            .with(synth::ATTACK, Seconds(0.02))
            .with(synth::DRIVE, Decibels(drive));
        // Low notes, many more than can sound, each at another place in a control step. The first
        // ones are at their full level when the others come.
        let melody = (0..60_u64).map(|note| {
            let place = usize::try_from(note).expect("a small number");
            let at = if note < 2 { 100 } else { 4_800 + place * apart };
            (at, start(note, 33.0 + number(at % 5), 1.0))
        });
        let sound = listen(&rig.set(synth::VOICES, 2).play(melody), 24_000);
        let loudest = sound[0].iter().map(|one| one.abs()).fold(0.0, math::max);
        assert!(loudest > 0.1, "{drive}, {apart}");
        let tick = tick(&sound[0], hz, 0);
        assert!(tick < -65.0, "{drive}, {apart}: {tick}");
    }
}

/// Drive and modulation that begin or end while a note sounds leave no tick, though the voices are
/// computed at another rate from there on.
#[test]
fn another_rate_does_not_click() {
    let hz = 48_000;
    let switch = |key: Key<Ratio>, drive: f64, depth: f64| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .play([(0, start(1, 45.0, 1.0))]);
        let input = [vec![0.0; 72_000]];
        let sound = rig.run_with(&[&input], |step, time, control| {
            // Not where the sine is at 0.
            if step == 403 || step == 607 {
                let is_on = if step == 403 { 1.0 } else { 0.0 };
                control
                    .send_value(NODE, synth::DRIVE, time, Decibels(drive * is_on))
                    .expect("room");
                control
                    .send_value(NODE, key, time, Ratio(depth * is_on))
                    .expect("room");
            }
        });
        tick(&sound.sound[0], hz, 24_000)
    };
    for (what, tick) in [
        ("drive", switch(synth::INPUT_MODULATION, 0.1, 0.0)),
        ("modulation", switch(synth::INPUT_MODULATION, 0.0, 0.1)),
    ] {
        assert!(tick < -70.0, "{what}: {tick}");
    }
}

/// A change in the middle of a control step begins there, from where the note is.
#[test]
fn a_bend_begins_at_its_sample() {
    let hz = 48_000;
    let run = |to: f64| {
        let bend = change(1, NoteChange::Pitch(Pitch::new(to).expect("a pitch")));
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .play([(0, start(1, 81.0, 1.0)), (24_019, bend)]);
        listen(&rig, 48_000).swap_remove(0)
    };
    let (still, bent) = (run(81.0), run(105.0));
    let loudest = still.iter().map(|one| one.abs()).fold(0.0, math::max);
    let away = |place: usize| (bent[place] - still[place]).abs() / loudest;
    assert!((0..24_019).all(|place| away(place) == 0.0));
    // If it did not begin at the frequency of the note, it would be six times as far away.
    assert!(away(24_023) < 0.04, "{}", away(24_023));
    assert!(away(24_028) > 0.1, "{}", away(24_028));
}

/// What pressure did to a note does not leap back when another one takes over from it.
#[test]
fn pressure_does_not_leap_in_legato() {
    let hz = 48_000;
    let rig = plain(hz)
        .with(synth::WAVE, Waveform::Sine)
        .with(synth::MODE, VoiceMode::Legato)
        .with(synth::PRESSURE_TO_LEVEL, Decibels(12.0))
        .play([
            (0, start(1, 33.0, 1.0)),
            (100, change(1, NoteChange::Pressure(Amount::ONE))),
            (24_020, start(2, 33.0, 1.0)),
        ]);
    let sound = listen(&rig, 48_000).swap_remove(0);
    let softer = level(&sound[36_000..]) - level(&sound[12_000..24_000]);
    assert!((softer + 12.0).abs() < 0.2, "{softer}");
    let tick = tick(&sound, hz, 12_000);
    assert!(tick < -65.0, "{tick}");
}

/// A thousand notes at once sound as those that are left of them, and end with them.
#[test]
fn a_thousand_notes_at_once_are_no_more_than_the_voices() {
    let notes = 1_000_u64;
    let spread = |apart: usize| {
        let melody = (0..notes).flat_map(move |note| {
            let at = usize::try_from(note).expect("a small number") * apart;
            let pitch = 36.0 + number(usize::try_from(note % 48).expect("a small number"));
            [(100 + at, start(note, pitch, 1.0)), (6_000, end(note))]
        });
        synthesizer::<f32>(48_000).play(melody.collect::<Vec<_>>())
    };
    for apart in [0, 1] {
        let sound = spread(apart).run(&[&[vec![0.0; 48_000]]]);
        let loudest = sound.sound.iter().flatten().copied().map(f32::abs);
        let loudest = loudest.fold(0.0, math::max);
        assert!((0.2..2.0).contains(&loudest), "{loudest}");
        assert!(sound.awake < 6_000 + 24_000, "it does not rest");
    }
}

/// Chords grow by what their notes add, and stay below full scale.
#[test]
fn chords_do_not_leap_in_level() {
    let chord = |notes: usize| {
        let melody = (0..notes).map(|note| {
            let id = u64::try_from(note).expect("a small number");
            (0, start(id, 40.0 + 5.0 * number(note), 0.8))
        });
        listen(
            &synthesizer::<f64>(48_000).play(melody.collect::<Vec<_>>()),
            48_000,
        )
    };
    let alone = level(&chord(1)[0]);
    for notes in [2, 4, 8] {
        let sound = chord(notes);
        let louder = level(&sound[0]) - alone;
        let expected = 0.5 * db(number(notes));
        assert!((louder - expected).abs() < 2.0, "{notes}: {louder}");
        let peak = sound[0].iter().map(|one| one.abs()).fold(0.0, math::max);
        assert!(peak < 1.0, "{notes}: {peak}");
    }
}

/// In mono the voices in unison are as loud as one, wherever they lie.
#[test]
fn unison_keeps_its_level_in_mono() {
    let loud = |count: u32, spread: f64| {
        let power = |id: u64| {
            let rig = plain(48_000)
                .with(synth::UNISON_COUNT.at(0), count)
                .with(synth::UNISON_SPREAD.at(0), Ratio(spread))
                .with(synth::START_PHASE, StartPhase::Chance)
                .play([(0, start(id, 57.0, 1.0))]);
            let sound = listen(&rig, 96_000);
            let mono = sound[0].iter().zip(&sound[1]).map(|(a, b)| 0.5 * (a + b));
            let differ = sound[0] != sound[1];
            assert_eq!(differ, count > 1 && spread > 0.0);
            let level = level(&mono.skip(4_800).collect::<Vec<_>>());
            math::db_to_gain(2.0 * level)
        };
        0.5 * db((1..=6).map(power).sum::<f64>() / 6.0)
    };
    let alone = loud(1, 1.0);
    for count in [2, 3, 5, 7, 9] {
        for spread in [0.0, 0.5, 1.0] {
            let louder = loud(count, spread) - alone;
            // Two at the sides lose 1.5 dB. The rest is chance.
            assert!(louder.abs() < 1.6, "{count}, {spread}: {louder}");
        }
    }
}

/// Each note bends, presses and changes its timbre on its own, and a depth of 0 turns that off.
#[test]
fn a_note_does_what_the_player_does() {
    let hz = 48_000;
    let run = |rig: Rig<f64>, changes: &[NoteChange]| {
        let changes = changes.iter().map(|to| (24_000, change(1, *to)));
        let rig = rig.play([(0, start(1, 45.0, 0.5))].into_iter().chain(changes));
        listen(&rig, 24_000 + 2 * SAMPLES)[0][24_000 + SAMPLES..].to_vec()
    };
    let pure = || plain(hz).with(synth::WAVE, Waveform::Sine);
    let bent = run(
        pure(),
        &[NoteChange::Pitch(Pitch::new(52.0).expect("a pitch"))],
    );
    let hertz = 440.0 * math::semitones_to_ratio(52.0 - 69.0);
    assert!((frequency(&bent, hz) / hertz - 1.0).abs() < 1e-3);

    let filtered = || {
        plain(hz)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::CUTOFF, Hertz(600.0))
    };
    let of = |rig: Rig<f64>, changes: &[NoteChange]| {
        let sound = run(rig, changes);
        (level(&sound), brightness(&sound, hz))
    };
    let still = of(filtered(), &[]);
    let pressed = of(filtered(), &[NoteChange::Pressure(Amount::ONE)]);
    assert!(
        pressed.0 > still.0 + 5.0 && pressed.1 > still.1 + 3.0,
        "{pressed:?}, {still:?}"
    );
    let [dark, bright] =
        [Amount::ZERO, Amount::ONE].map(|to| of(filtered(), &[NoteChange::Timbre(to)]).1);
    assert!(
        dark < still.1 - 6.0 && bright > still.1 + 6.0,
        "{dark}, {bright}"
    );

    // Off, but for the width of a pulse, which only a pulse has.
    let off = || {
        filtered()
            .with(synth::PRESSURE_TO_LEVEL, Decibels(0.0))
            .with(synth::PRESSURE_TO_CUTOFF, Octaves(0.0))
            .with(synth::TIMBRE_TO_CUTOFF, Octaves(0.0))
    };
    let changes = [
        NoteChange::Pressure(Amount::ONE),
        NoteChange::Timbre(Amount::ONE),
    ];
    let difference = of(off(), &changes).0 - of(off(), &[]).0;
    assert!(difference.abs() < 1e-6, "{difference}");
    // A square has no even harmonics.
    let second = |to: Amount| {
        let sound = run(
            plain(hz).with(synth::WAVE, Waveform::Pulse),
            &[NoteChange::Timbre(to)],
        );
        let tone = bin(110.0 / f64::from(hz), SAMPLES);
        let spectrum = spectrum(&sound);
        let near = |tone: usize| {
            spectrum[tone - 2..=tone + 2]
                .iter()
                .copied()
                .fold(0.0, math::max)
        };
        db(near(2 * tone) / near(tone))
    };
    assert!(second(Amount::HALF) < -40.0 && second(Amount::ONE) > -20.0);
}

/// Hard notes are louder and brighter than soft ones.
#[test]
fn velocity_changes_level_and_colour() {
    let of = |velocity: f64| {
        let rig = synthesizer(48_000).play([(0, start(1, 45.0, velocity))]);
        let sound = listen(&rig, SAMPLES);
        (level(&sound[0]), brightness(&sound[0], 48_000))
    };
    let (soft, hard) = (of(0.2), of(1.0));
    assert!(
        (10.0..25.0).contains(&(hard.0 - soft.0)),
        "{hard:?}, {soft:?}"
    );
    assert!(hard.1 > soft.1 + 2.0, "{hard:?}, {soft:?}");
}

/// Alone, a new note takes over. In legato it does so without an attack, and glides if it is told.
#[test]
fn one_voice_can_play_a_melody() {
    let hz = 48_000;
    let run = |mode, glide: f64| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::MODE, mode)
            .with(synth::GLIDE, Seconds(glide))
            .with(synth::GLIDE_NOTES, GlideNotes::Overlapping)
            .with(synth::ATTACK, Seconds(0.05))
            .play([
                (0, start(1, 45.0, 1.0)),
                (24_000, start(2, 57.0, 1.0)),
                (72_000, end(2)),
            ]);
        listen(&rig, 96_000).swap_remove(0)
    };
    let poly = run(VoiceMode::Poly, 0.001);
    let mono = run(VoiceMode::Mono, 0.001);
    let legato = run(VoiceMode::Legato, 0.001);
    let sounds = |sound: &[f64]| level(&sound[48_000..60_000]);
    assert!(sounds(&poly) > sounds(&mono) + 2.5, "two notes against one");
    let again = |sound: &[f64]| level(&sound[24_100..24_500]) - level(&sound[60_000..70_000]);
    assert!(again(&mono) < -6.0 && again(&legato).abs() < 1.0);
    for sound in [&mono, &legato] {
        let [low, high] = [&sound[10_000..20_000], &sound[40_000..50_000]];
        assert!((frequency(low, hz) - 110.0).abs() < 0.1);
        assert!((frequency(high, hz) - 220.0).abs() < 0.1);
        // The first note is still held, and comes back.
        assert!((frequency(&sound[80_000..90_000], hz) - 110.0).abs() < 0.1);
    }
    // Half an octave after half of the time.
    let glide = run(VoiceMode::Legato, 0.5);
    let middle = frequency(&glide[35_400..36_600], hz);
    assert!((middle / 155.6 - 1.0).abs() < 0.03, "{middle}");
}

/// The filter opens with its envelope and closes again. The envelope can also move the pitch.
#[test]
fn the_filter_envelope_moves_filter_and_pitch() {
    let hz = 48_000;
    let shaped = |rig: Rig<f64>| {
        rig.with(synth::FILTER_DECAY, Seconds(0.2))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .play([(0, start(1, 45.0, 1.0))])
    };
    let rig = plain(hz)
        .with(synth::FILTER, Filtering::Low)
        .with(synth::CUTOFF, Hertz(300.0))
        .with(synth::ENVELOPE_TO_CUTOFF, Octaves(4.0));
    let sound = listen(&shaped(rig), 72_000).swap_remove(0);
    let part = |from: usize| brightness(&sound[from..from + 4_096], hz);
    assert!(part(480) > part(60_000) + 20.0);
    let rig = plain(hz)
        .with(synth::WAVE, Waveform::Sine)
        .with(synth::ENVELOPE_TO_PITCH, Semitones(24.0));
    let sound = listen(&shaped(rig), 72_000).swap_remove(0);
    let early = frequency(&sound[240..960], hz);
    assert!(early > 280.0, "{early}");
    assert!((frequency(&sound[60_000..70_000], hz) - 110.0).abs() < 0.5);
}

/// Each kind of filter leaves its part of white noise, and the steep slope takes twice as much.
#[test]
fn filters_leave_their_part() {
    let hz = 48_000;
    let bands = |filter, slope| {
        let rig = plain(hz)
            .with(synth::OSCILLATOR_LEVEL, SILENCE)
            .with(synth::NOISE_LEVEL, Decibels(0.0))
            .with(
                synth::NOISE_COLOUR,
                tonemill_nodes::tools::NoiseColour::White,
            )
            .with(synth::FILTER, filter)
            .with(synth::SLOPE, slope)
            .with(synth::CUTOFF, Hertz(1_000.0))
            .with(synth::KEY_TO_CUTOFF, Ratio(0.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
            .with(synth::RESONANCE, Ratio(0.0))
            .play([(0, start(1, 60.0, 1.0))]);
        let sound = listen(&rig, 4 * SAMPLES);
        let spectrum = tones(&sound[0][3 * SAMPLES..]);
        [60.0, 250.0, 1_000.0, 4_000.0, 16_000.0].map(|hertz| {
            let [low, high] = [0.8, 1.25].map(|by| bin(by * hertz / f64::from(hz), SAMPLES));
            let power = spectrum[low..high].iter().map(|one| one * one).sum::<f64>();
            0.5 * db(power / number(high - low))
        })
    };
    let open = bands(Filtering::Off, Slope::Db12);
    let through = |filter, slope| {
        let mut left = bands(filter, slope);
        for (left, open) in left.iter_mut().zip(open) {
            *left -= open;
        }
        left
    };
    let [low, steep, high, band] = [
        (Filtering::Low, Slope::Db12),
        (Filtering::Low, Slope::Db24),
        (Filtering::High, Slope::Db24),
        (Filtering::Band, Slope::Db12),
    ]
    .map(|(filter, slope)| through(filter, slope));
    // Two octaves away, 12 dB take 24, and 24 dB take 48.
    assert!(low[0].abs() < 2.0 && (low[3] + 24.0).abs() < 3.0, "{low:?}");
    assert!(
        steep[0].abs() < 2.0 && (steep[3] + 48.0).abs() < 4.0,
        "{steep:?}"
    );
    assert!(
        (high[1] + 48.0).abs() < 4.0 && high[4].abs() < 2.0,
        "{high:?}"
    );
    let sides = [band[1], band[3]].map(|side| side - band[2]);
    assert!(
        sides.iter().all(|side| (-18.0..-6.0).contains(side)),
        "{band:?}"
    );
}

/// With a full resonance the filter sings at its frequency, in tune with the keys, and not too loud.
#[test]
fn the_filter_can_be_played() {
    for hz in RATES {
        for pitch in [36.0, 60.0, 96.0] {
            let rig = plain(hz)
                .with(synth::OSCILLATOR_LEVEL, SILENCE)
                .with(synth::NOISE_LEVEL, Decibels(-40.0))
                .with(synth::FILTER, Filtering::Low)
                .with(synth::RESONANCE, Ratio(1.0))
                .with(synth::CUTOFF, Hertz(261.625_565))
                .with(synth::KEY_TO_CUTOFF, Ratio(1.0))
                .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
                .play([(0, start(1, pitch, 1.0))]);
            let second = usize::try_from(hz).expect("a small number");
            let sound = listen(&rig, 2 * second).swap_remove(0);
            let hertz = frequency(&sound[second..], hz);
            let away =
                1_200.0 * math::log2(hertz / (440.0 * math::semitones_to_ratio(pitch - 69.0)));
            assert!(away.abs() < 5.0, "{pitch} at {hz} Hz: {away} cents");
            let level = level(&sound[second..]);
            assert!(
                (-30.0..-10.0).contains(&level),
                "{pitch} at {hz} Hz: {level}"
            );
        }
    }
}

/// A slow oscillator goes at its rate, or with the bars while the music runs. When its length moves,
/// it finds its way back to them.
#[test]
fn a_slow_oscillator_can_follow_the_tempo() {
    let hz = 48_000;
    // The rate stays, or moves within two seconds to a cycle of so many quarter notes.
    let play = |slow: Rate, at: usize, later: Option<f64>| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::SLOW_RATE.at(0), slow)
            .with(synth::SLOW_TO_LEVEL.at(0), Decibels(20.0))
            .play([(at, start(1, 81.0, 1.0))]);
        let input = [vec![0.0; 6 * 48_000]];
        let heard = rig.run_with(&[&input], |step, time, control| {
            if step == 0 {
                let tempo = Tempo::from_bpm(120).expect("not 0");
                let meter = Meter::new(4, 4).expect("a valid meter");
                // Late in a long piece, where many cycles have gone by.
                let late = Position::from_quarter_notes(4_000);
                let transport = Transport::new(rate(hz), tempo, meter);
                let transport = transport.moved_to(time, late).started(time);
                control.send_transport(transport).expect("room");
            }
            if let (Some(later), 1_000..=4_000) = (later, step) {
                let length = 1.0 + (later - 1.0) * number(step - 1_000) / 3_000.0;
                let rate = Rate::from(QuarterNotes(length));
                control
                    .send_value(NODE, synth::SLOW_RATE.at(0), time, rate)
                    .expect("room");
            }
        });
        heard.sound.into_iter().next().expect("a channel")
    };
    // The samples around which it is louder than before and afterwards, from `at` on.
    let peaks = |sound: &[f64], at: usize| {
        let levels: Vec<_> = sound[at..].chunks_exact(600).map(level).collect();
        let around = levels.windows(3).enumerate();
        let peaks = around.filter(|(_, three)| three[1] > three[0] && three[1] >= three[2]);
        let peaks = peaks.map(|(place, _)| at + (place + 1) * 600 + 300);
        peaks.collect::<Vec<_>>()
    };
    let apart = |peaks: &[usize]| {
        number(peaks[peaks.len() - 1] - peaks[0]) / number(peaks.len() - 1) / f64::from(hz)
    };
    let by_time = Rate::Hertz(4.0);
    let first = peaks(&play(by_time, 0, None), 1_200);
    assert!((apart(&first) - 0.25).abs() < 0.01, "{first:?}");
    // With the note it goes by the hertz.
    let again = peaks(&play(by_time, 7_200, None), 8_400);
    assert_eq!(first[0] + 7_200, again[0]);

    // At 120, a quarter note is half a second. The highest point is at a quarter of it, whenever the
    // note starts.
    let in_time = QuarterNotes(1.0).into();
    let at_bars = |peaks: &[usize], length: usize| {
        let away = peaks
            .iter()
            .map(|peak| (peak % length).abs_diff(length / 4));
        away.max().expect("a peak") <= 700
    };
    for at in [0, 7_200] {
        let peaks = peaks(&play(in_time, at, None), at + 1_200);
        assert!(apart(&peaks) > 0.49 && at_bars(&peaks, 24_000), "{peaks:?}");
    }
    // It moves from sample 32,000 to 128,000, without a leap. Then it returns to the bars.
    let sound = play(in_time, 0, Some(2.0));
    let peaks = peaks(&sound, 134_400);
    assert!(at_bars(&peaks, 48_000), "{peaks:?}");
    let levels: Vec<_> = sound[33_000..126_000]
        .chunks_exact(300)
        .map(level)
        .collect();
    let steepest = levels.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    let steepest = steepest.fold(0.0, math::max);
    assert!(steepest < 2.0, "it leaps by {steepest} dB");
}

/// Every wave of a slow oscillator stays within its depth, and its edges do not click.
#[test]
fn slow_waves_move_as_far_as_they_say() {
    let hz = 48_000;
    for wave in [
        SlowWave::Sine,
        SlowWave::Triangle,
        SlowWave::Rise,
        SlowWave::Fall,
        SlowWave::Square,
        SlowWave::Random,
    ] {
        let moving = |key: Key<Decibels>, restarts| {
            let rig = plain(hz)
                .with(synth::WAVE, Waveform::Sine)
                .with(synth::SLOW_WAVE, wave)
                .with(synth::SLOW_RATE.at(0), Rate::Hertz(3.0))
                .with(synth::SLOW_RESTART, restarts)
                .with(key, Decibels(12.0))
                .play([(64, start(1, 45.0, 1.0))]);
            listen(&rig, 96_000).swap_remove(0)
        };
        let sound = moving(synth::SLOW_TO_LEVEL.at(0), false);
        let levels: Vec<_> = sound[4_800..].chunks_exact(436).map(level).collect();
        let loudest = levels.iter().copied().fold(f64::MIN, math::max);
        let quietest = levels.iter().copied().fold(f64::MAX, math::min);
        let range = loudest - quietest;
        let expected = if wave == SlowWave::Random {
            4.0..12.5
        } else {
            10.5..12.5
        };
        assert!(expected.contains(&range), "{wave:?}: {range}");
        let tick = tick(&sound, hz, 4_800);
        assert!(tick < -55.0, "{wave:?}: {tick}");
        // Alone after silence, it makes no difference whether it starts with the note.
        assert!(moving(synth::SLOW_TO_LEVEL.at(0), true) == sound || wave == SlowWave::Random);
    }
}

/// A knob that moves within half a second leaves no zipper beside a low sine.
#[test]
fn knobs_move_without_a_zipper() {
    fn sweep<T: ParameterType>(key: Key<T>, value: impl Fn(f64) -> T) -> f64 {
        let hz = 48_000;
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::UNISON_COUNT.at(0), 3_u32)
            .play([(0, start(1, 45.0, 1.0))]);
        let input = [vec![0.0; 72_000]];
        let sound = rig.run_with(&[&input], |step, time, control| {
            let share = math::clamp((number(step) - 400.0) / 375.0, 0.0, 1.0);
            control
                .send_value(NODE, key, time, value(share))
                .expect("room");
        });
        tick(&sound.sound[0], hz, 24_000)
    }
    let between = |from: f64, to: f64| move |share: f64| from + (to - from) * share;
    let ratio = |share| Ratio(share);
    let level = move |share| Decibels(between(-30.0, 6.0)(share));
    for (what, tick) in [
        (
            "cutoff",
            sweep(synth::CUTOFF, |share| {
                Hertz(100.0 * math::exp2(6.0 * share))
            }),
        ),
        (
            "resonance",
            sweep(synth::RESONANCE, move |share| Ratio(0.9 * share)),
        ),
        ("level", sweep(synth::LEVEL, level)),
        (
            "oscillator level",
            sweep(synth::OSCILLATOR_LEVEL.at(0), level),
        ),
        (
            "tuning",
            sweep(synth::TUNING.at(0), |share| Semitones(12.0 * share)),
        ),
        ("detune", sweep(synth::UNISON_DETUNE.at(0), Semitones)),
        ("spread", sweep(synth::UNISON_SPREAD.at(0), ratio)),
        (
            "sustain",
            sweep(synth::SUSTAIN, move |share| Ratio(between(1.0, 0.3)(share))),
        ),
        ("drive", sweep(synth::DRIVE, Decibels)),
    ] {
        assert!(tick < -75.0, "{what}: {tick}");
    }
}

/// An application can give a wave as the levels of its harmonics. Only their proportions count.
#[test]
fn a_wave_can_be_given() {
    let hz = 48_000;
    let id = DataId::new(7);
    let given = |levels: &[f64]| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Own)
            .set(synth::OWN_WAVE, id)
            .data(id, Data::Numbers(levels.into()));
        let (tone, sound) = held(rig, hz, 440.0);
        let spectrum = spectrum(&sound);
        let peak = sound.iter().map(|one| one.abs()).fold(0.0, math::max);
        ([1, 2, 3, 4].map(|harmonic| spectrum[harmonic * tone]), peak)
    };
    let (levels, peak) = given(&[1.0, 0.0, 0.5, 0.25]);
    let [first, second, third, fourth] = levels.map(|level| level / levels[0]);
    assert!((first - 1.0).abs() < 1e-9 && second < 1e-6, "{levels:?}");
    assert!(
        (third - 0.5).abs() < 1e-3 && (fourth - 0.25).abs() < 1e-3,
        "{levels:?}"
    );
    let (_, louder) = given(&[10.0, 0.0, 5.0, 2.5]);
    assert!((louder / peak - 1.0).abs() < 1e-6);
    // Without one it is a sine.
    let (tone, sound) = held(plain(hz).with(synth::WAVE, Waveform::Own), hz, 440.0);
    let spectrum = spectrum(&sound);
    assert!(db(spectrum[2 * tone] / spectrum[tone]) < -120.0);
}

/// Who gives a wave that cannot be played hears why.
#[test]
fn a_wave_that_makes_no_sound_is_refused() {
    let refusal = |levels: &[f64]| {
        let id = DataId::new(7);
        let mut types = Registry::<f32>::new();
        types.insert(Synthesizer::default()).expect("a new name");
        let mut data = DataStore::default();
        data.insert(id, Data::Numbers(levels.into())).expect("room");
        let mut graph = Graph::default();
        let node = NodeSpec::new(synth::NAME).with_setting(synth::OWN_WAVE, id);
        graph.nodes.insert(NODE, node);
        let core = Core::new(Session::new(rate(48_000)), types).with_data(data);
        let refused = core.start(&graph).expect_err("no such wave");
        format!("{refused:?}")
    };
    for (levels, reason) in [
        (&[1.0, f64::NAN][..], "harmonic 2 has the level NaN"),
        (&[f64::NEG_INFINITY], "harmonic 1 has the level -inf"),
        (&[], "no harmonic has a level"),
        (&[0.0, 0.0], "no harmonic has a level"),
        (&[1e-320], "too small"),
    ] {
        let refusal = refusal(levels);
        assert!(refusal.contains(reason), "{levels:?}: {refusal}");
    }
}

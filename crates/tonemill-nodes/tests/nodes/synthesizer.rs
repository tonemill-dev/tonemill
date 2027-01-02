//! The synthesizer: clean tones, exact starts, voices that give way, and what a player does.

use std::f64::consts::TAU;
use std::num::NonZeroU32;
use std::ops::Range;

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
    Amount, ControlStep, Flicks, Layout, Meter, NoteAction, NoteChange, NoteId, Pitch, Position,
    Sample, Tempo, Transport, math,
};
use tonemill_nodes::synthesizer::{
    self as synth, Filtering, SlowWave, StartPhase, Synthesizer, Waveform,
};
use tonemill_nodes::tools::{GlideNotes, GlideTime, NoiseColour, Slope, VoiceMode};

use crate::measure::tick;
use crate::rig::{NODE, Rig, Way};
use crate::struck::level_at;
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

/// Gives a synthesizer some values of its own.
type Shaped<S> = dyn Fn(Rig<S>) -> Rig<S>;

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

/// Only this oscillator is heard.
fn only(which: u32, rig: Rig<f64>) -> Rig<f64> {
    rig.with(synth::OSCILLATOR_LEVEL.at(1 - which), SILENCE)
        .with(synth::OSCILLATOR_LEVEL.at(which), Decibels(0.0))
}

/// Both oscillators play the waves with these harmonics.
fn own_waves(rig: Rig<f64>, waves: [&[f64]; 2]) -> Rig<f64> {
    let rig = rig
        .with(synth::WAVE.at(0), Waveform::Own)
        .with(synth::WAVE.at(1), Waveform::Own);
    waves
        .into_iter()
        .zip([0, 1])
        .fold(rig, |rig, (levels, which)| {
            let id = DataId::new(7 + u64::from(which));
            rig.set(synth::OWN_WAVE.at(which), id)
                .data(id, Data::Numbers(levels.into()))
        })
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
    // The window makes a tone nine bins wide.
    false_tones_beyond(sound, tone, 5)
}

/// The same for harmonics that move, which are wider: so many bins to each side.
fn false_tones_beyond(sound: &[f64], tone: usize, bins: usize) -> f64 {
    let tones = tones(sound);
    let loudest = tones[1..].iter().copied().fold(0.0, math::max);
    let beside = tones[..sound.len() * 9 / 20].iter().enumerate();
    // What is constant is not heard.
    let beside = beside.filter(|(bin, _)| (bins..=tone - bins).contains(&(bin % tone)));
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

/// The level of the tone at a frequency, in decibels.
fn harmonic(sound: &[f64], hertz: f64, hz: u32) -> f64 {
    let near = bin(hertz / f64::from(hz), sound.len());
    let peak = tones(sound)[near - 4..=near + 4]
        .iter()
        .copied()
        .fold(0.0, math::max);
    db(peak)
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
                let between = modulated(hz, depth, Waveform::Sine)
                    .with(synth::WAVE_POSITION.at(1), Ratio(0.5));
                let (tone, sound) = held(between, hz, hertz);
                let by_both = false_tones(&sound, tone);
                assert!(
                    by_both < -95.0,
                    "{hertz} at {hz} Hz, {depth} by both waves: {by_both}"
                );
            }
            let by_envelope = plain(hz)
                .with(synth::WAVE.at(1), Waveform::Saw)
                .with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(2.0))
                .with(synth::FILTER_SUSTAIN, Ratio(1.0));
            let (tone, sound) = held(by_envelope, hz, hertz);
            let by_envelope = false_tones(&sound, tone);
            assert!(
                by_envelope < -95.0,
                "{hertz} at {hz} Hz, by the envelope: {by_envelope}"
            );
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

/// It does so from the first sample of a note on, though nothing was there before that could hear it. One that
/// stands still at full level makes the note an octave higher.
#[test]
fn a_sound_from_outside_modulates_a_note_from_its_start() {
    let hz = 48_000;
    for (samples, late) in [(32, 0), (32, 17), (256, 0), (256, 100)] {
        let at = 1_024 + late;
        let run = |pitch: f64, input: f64| {
            let step = ControlStep::new(samples).expect("a power of two");
            let session = Session::new(rate(hz)).with_step(step);
            let rig = bare(Rig::in_session::<Synthesizer>(session, Layout::mono()))
                .with(synth::INPUT_MODULATION, Ratio(1.0))
                .with(synth::WAVE, Waveform::Sine)
                .play([(at, start(1, pitch, 1.0))]);
            hear(&rig, 2_048, |_| input).swap_remove(0)
        };
        let (raised, higher) = (run(69.0, 1.0), run(81.0, 0.0));
        let away = raised.iter().zip(&higher).map(|(one, other)| one - other);
        // The filter that brings the modulating sound in takes some samples to rise.
        let away = level(&away.collect::<Vec<_>>()[at..]) - level(&higher[at..]);
        assert!(away < -15.0, "{late} samples late in {samples}: {away}");
    }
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
                // How two bound waves lie makes 50 dB of difference at 15 kHz. Where they begin so that
                // nothing thumps, these tones are the strongest.
                let is_bound = what == "modulated" || what == "a ring";
                let limit = if is_bound && hertz > 5_000.0 {
                    -85.0
                } else {
                    -100.0
                };
                assert!(
                    false_tones < limit,
                    "{what}, {hertz} at {hz} Hz: {false_tones}"
                );
            }
        }
    }
}

/// All that is heard of a driven voice is as strong at every rate of the session, up to its highest
/// harmonics.
#[test]
fn a_driven_voice_is_the_same_at_every_rate() {
    let cases: [(&str, &Shaped<f64>); 4] = [
        ("a saw", &|rig| rig),
        ("a narrow pulse", &|rig| {
            rig.with(synth::WAVE.at(0), Waveform::Pulse)
                .with(synth::WIDTH.at(0), Ratio(0.2))
        }),
        ("a ring", &|rig| {
            rig.with(synth::WAVE.at(1), Waveform::Saw)
                .with(synth::RING_LEVEL, Decibels(0.0))
        }),
        ("a filter", &|rig| {
            rig.with(synth::FILTER, Filtering::Low)
                .with(synth::CUTOFF, Hertz(8_000.0))
                .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
                .with(synth::RESONANCE, Ratio(0.8))
        }),
    ];
    for (what, shaped) in cases {
        for hertz in [220.0, 1_000.0, 5_000.0] {
            let levels = |hz: u32| {
                let rig = shaped(plain(hz).with(synth::DRIVE, Decibels(24.0)));
                let rig = rig.play([(0, start(1, semitones(hertz), 1.0))]);
                // As long at every rate.
                let samples = usize::try_from(hz).expect("a small number") / 2;
                let sound = listen(&rig, 2 * samples).swap_remove(0);
                let harmonics = (1_u32..).map(|which| f64::from(which) * hertz);
                let heard = harmonics.take_while(|hertz| *hertz < 18_000.0);
                heard
                    .map(|hertz| level_at(&sound[samples..], hz, hertz))
                    .collect::<Vec<_>>()
            };
            let expected = levels(192_000);
            let loudest = expected.iter().copied().fold(f64::NEG_INFINITY, math::max);
            for hz in [44_100, 48_000, 96_000] {
                for (place, (level, expected)) in levels(hz).iter().zip(&expected).enumerate() {
                    if *expected > loudest - 60.0 {
                        assert!(
                            (level - expected).abs() < 0.1,
                            "{what} of {hertz} at {hz} Hz, harmonic {}: {level}, {expected}",
                            place + 1
                        );
                    }
                }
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
    let rig = synthesizer::<f64>(48_000).with(synth::INPUT_MODULATION, Ratio(2.0));
    let input: Vec<f64> = (0..9_600).map(|place| math::sin(number(place))).collect();
    let heard = rig.run(&[&[input]]);
    assert!(heard.sound.iter().flatten().all(|one| *one == 0.0));
    assert!(heard.awake <= 64, "{}", heard.awake);
}

/// It rests only when nothing is left: not before the end of the last note has passed the filters, and
/// not while a note is held that makes no sound for a while.
#[test]
fn it_does_not_rest_too_soon() {
    let hz = 48_000;
    for (drive, is_held) in [(0.0, false), (12.0, false), (0.0, true)] {
        let mut melody = vec![(5, start(1, 90.0, 1.0))];
        if !is_held {
            melody.push((4_800, end(1)));
        }
        let play = |way| {
            let rig = plain(hz)
                .with(synth::RELEASE, Seconds(0.001))
                .with(synth::DRIVE, Decibels(drive))
                .play(melody.clone())
                .way(way);
            let input = [vec![0.0; 24_000]];
            let heard = rig.run_with(&[&input], |step, time, control| {
                let level = match step {
                    200 => SILENCE,
                    500 => Decibels(0.0),
                    _ => return,
                };
                let level = control.send_value(NODE, synth::OSCILLATOR_LEVEL.at(0), time, level);
                level.expect("room");
            });
            heard.sound
        };
        let awake = play(Way::Awake);
        assert_eq!(awake[0][20_000] != 0.0, is_held);
        assert!(play(Way::CutAndSkipped) == awake, "{drive}, {is_held}");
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
    let switch = |rig: Rig<f64>, drive: f64, depth: f64| {
        let key = synth::INPUT_MODULATION;
        let rig = rig
            .with(synth::WAVE, Waveform::Sine)
            .play([(0, start(1, 45.0, 1.0))]);
        let input = [vec![0.0; 72_000]];
        let sound = rig.run_with(&[&input], |step, time, control| {
            // Not where the sine is at 0.
            if step == 403 || step == 607 {
                let is_on = if step == 403 { 1.0 } else { 0.0 };
                if drive > 0.0 {
                    control
                        .send_value(NODE, synth::DRIVE, time, Decibels(drive * is_on))
                        .expect("room");
                }
                control
                    .send_value(NODE, key, time, Ratio(depth * is_on))
                    .expect("room");
            }
        });
        tick(&sound.sound[0], hz, 24_000)
    };
    for (what, tick) in [
        ("drive", switch(plain(hz), 0.1, 0.0)),
        ("modulation", switch(plain(hz), 0.0, 0.1)),
        (
            "modulation under drive",
            switch(plain(hz).with(synth::DRIVE, Decibels(0.1)), 0.0, 0.1),
        ),
    ] {
        assert!(tick < -70.0, "{what}: {tick}");
    }
}

/// A driven voice that was the same on both sides goes on from there on each of them when its noise
/// gets a width, and nothing ticks. The noise is too soft to be heard, and the voice computes both sides
/// for it.
#[test]
fn a_driven_voice_opens_without_a_click() {
    let hz = 48_000;
    let input = [vec![0.0; 48_000]];
    let rig = plain(hz)
        .with(synth::WAVE, Waveform::Sine)
        .with(synth::DRIVE, Decibels(12.0))
        .with(synth::NOISE_LEVEL, Decibels(-140.0))
        .play([(0, start(1, 45.0, 1.0))]);
    let heard = rig.run_with(&[&input], |step, time, control| {
        if step == 403 {
            control
                .send_value(NODE, synth::NOISE_WIDTH, time, Ratio(1.0))
                .expect("room");
        }
    });
    let sound = heard.sound;
    assert!(sound[0] != sound[1], "it is still the same on both sides");
    for side in &sound {
        let tick = tick(side, hz, 6_000);
        assert!(tick < -90.0, "{tick}");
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

/// A pitch that falls fast folds nothing back, wherever in a control step it begins to fall.
#[test]
fn a_fall_is_clean_from_any_sample_on() {
    const LONG: usize = 256;

    let hz = 48_000;
    let step = ControlStep::new(LONG).expect("a power of two");
    let session = Session::new(rate(hz)).with_step(step);
    for late in [0, 1, 30] {
        let at = 20 * LONG + late;
        // Within the rest of the step it falls by two octaves, so nothing of it is below 2 kHz.
        let rig = bare(Rig::in_session::<Synthesizer>(
            session.clone(),
            Layout::mono(),
        ))
        .with(synth::MODE, VoiceMode::Legato)
        .with(synth::GLIDE, Seconds(0.02))
        .play([(0, start(1, 123.0, 1.0)), (at, start(2, 33.0, 1.0))]);
        let sound = listen(&rig, 30 * LONG).swap_remove(0);
        let fall = &sound[at..21 * LONG];
        let samples = number(fall.len());
        let windowed = fall.iter().enumerate().map(|(place, sample)| {
            let turn = |times: f64| math::cos(times * TAU * (number(place) + 0.5) / samples);
            sample * (0.42 - 0.5 * turn(1.0) + 0.08 * turn(2.0))
        });
        let mut windowed: Vec<_> = windowed.collect();
        windowed.resize(4_096, 0.0);
        let spectrum = spectrum(&windowed);
        let loudest = |lines: &[f64]| lines.iter().copied().fold(0.0, math::max);
        let wrong = db(loudest(&spectrum[..128]) / loudest(&spectrum));
        assert!(wrong < -50.0, "{late} samples late: {wrong}");
    }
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

/// That holds as well if the next note comes with a pressure of its own, as keyboards send it that have one for
/// each key, or if it is not the only one at its sample.
#[test]
fn what_comes_at_one_sample_counts_once_in_legato() {
    let hz = 48_000;
    let at = 24_020;
    let pressed = |id| change(id, NoteChange::Pressure(Amount::ONE));
    let loudest = |sound: &[f64]| sound.iter().map(|one| one.abs()).fold(0.0, math::max);
    for (what, events) in [
        ("its own pressure", vec![start(2, 33.0, 1.0), pressed(2)]),
        ("two", vec![start(2, 33.0, 1.0), start(3, 33.0, 1.0)]),
        ("one that ends at once", vec![start(2, 33.0, 1.0), end(2)]),
    ] {
        let before = [(0, start(1, 33.0, 1.0)), (100, pressed(1))];
        let events = events.into_iter().map(|event| (at, event));
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::MODE, VoiceMode::Legato)
            .with(synth::PRESSURE_TO_LEVEL, Decibels(12.0))
            .play(before.into_iter().chain(events));
        let sound = listen(&rig, 48_000).swap_remove(0);
        let louder = db(loudest(&sound[at..]) / loudest(&sound[12_000..at]));
        assert!(louder < 0.1, "{what}: {louder} dB");
        let tick = tick(&sound, hz, 12_000);
        assert!(tick < -65.0, "{what}: {tick}");
    }
}

/// What pressure did to the note before fades as smoothly when a fast filter envelope cuts the control step
/// into parts.
#[test]
fn what_a_note_leaves_fades_smoothly_under_a_fast_envelope() {
    let hz = 48_000;
    for samples in [32, 256] {
        let step = ControlStep::new(samples).expect("a power of two");
        let session = Session::new(rate(hz)).with_step(step);
        let rig = bare(Rig::in_session::<Synthesizer>(session, Layout::mono()))
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::MODE, VoiceMode::Legato)
            .with(synth::PRESSURE_TO_LEVEL, Decibels(24.0))
            .with(synth::FILTER, Filtering::Low)
            .with(synth::CUTOFF, Hertz(20_000.0))
            .with(synth::RESONANCE, Ratio(0.0))
            .with(synth::FILTER_ATTACK, Seconds(0.02))
            .with(synth::FILTER_DECAY, Seconds(0.001))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .play([
                (0, start(1, 57.0, 1.0)),
                (0, change(1, NoteChange::Pressure(Amount::ONE))),
                (768, start(2, 57.0, 1.0)),
            ]);
        let sound = listen(&rig, 9_600).swap_remove(0);
        let tick = tick(&sound, hz, 480);
        // The fade begins with a corner, which is all that is left.
        assert!(tick < -55.0, "{samples}: {tick}");
    }
}

/// A thousand notes at once sound as those that are left of them, and end with them.
#[test]
fn a_thousand_notes_at_once_are_no_more_than_the_voices() {
    let play = |notes: Range<usize>, apart: usize| {
        let melody = notes.flat_map(|note| {
            // The last ones are the lowest, so that no other one is kept for the bass.
            let pitch = if note < 984 {
                72 + note % 24
            } else {
                note - 984 + 36
            };
            let id = u64::try_from(note).expect("a small number");
            let start = start(id, number(pitch), 1.0);
            [(100 + note * apart, start), (6_000, end(id))]
        });
        synthesizer::<f64>(48_000)
            .play(melody.collect::<Vec<_>>())
            .run(&[&[vec![0.0; 48_000]]])
    };
    for apart in [0, 1] {
        let (all, left) = (play(0..1_000, apart), play(984..1_000, apart));
        // Those that had to give way have faded within 5 ms, and the filters of the way down ring a
        // little longer.
        let from = 100 + apart * 1_000 + if apart == 0 { 0 } else { 480 };
        for (all, left) in all.sound.iter().zip(&left.sound) {
            let away = all[from..].iter().zip(&left[from..]);
            let away = away.map(|(all, left)| (all - left).abs());
            let away = away.fold(0.0, math::max);
            assert!(away < 1e-9, "{apart} apart: {away}");
            assert!(level(&left[from..6_000]) > -30.0);
        }
        assert!(all.awake < 6_000 + 24_000, "it does not rest");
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

    // By as much as the parameters say.
    let alike = |moved: Rig<f64>, set: Rig<f64>, to| {
        let (moved, set) = (of(moved, &[NoteChange::Timbre(to)]), of(set, &[]));
        let differs = (moved.0 - set.0).abs() + (moved.1 - set.1).abs();
        assert!(differs < 0.1, "{moved:?}, not {set:?}");
    };
    for (to, hertz) in [(Amount::ZERO, 200.0), (Amount::ONE, 1_800.0)] {
        let by = Octaves(math::log2(3.0));
        let set = filtered().with(synth::CUTOFF, Hertz(hertz));
        alike(filtered().with(synth::TIMBRE_TO_CUTOFF, by), set, to);
    }
    let pulse = || plain(hz).with(synth::WAVE, Waveform::Pulse);
    for (to, width) in [(Amount::ZERO, 0.2), (Amount::ONE, 0.8)] {
        let set = pulse().with(synth::WIDTH, Ratio(width));
        alike(pulse().with(synth::TIMBRE_TO_WIDTH, Ratio(0.3)), set, to);
    }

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

/// The time of a glide is for the whole way, or for each octave of it. Notes that do not overlap glide
/// only if all do.
#[test]
fn a_glide_takes_its_time_to_the_notes_that_it_is_for() {
    let hz = 48_000;
    let after = |time, notes, ends: usize| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::MODE, VoiceMode::Mono)
            .with(synth::GLIDE, Seconds(0.5))
            .with(synth::GLIDE_TIME, time)
            .with(synth::GLIDE_NOTES, notes)
            .play([
                (0, start(1, 45.0, 1.0)),
                (ends, end(1)),
                (24_000, start(2, 69.0, 1.0)),
            ]);
        let sound = listen(&rig, 60_000).swap_remove(0);
        // How far it is after a quarter of a second, in semitones above the first note.
        semitones(frequency(&sound[35_400..36_600], hz)) - 45.0
    };
    for (time, notes, ends, expected) in [
        (GlideTime::Step, GlideNotes::Overlapping, 30_000, 12.0),
        (GlideTime::Octave, GlideNotes::Overlapping, 30_000, 6.0),
        (GlideTime::Step, GlideNotes::Overlapping, 20_000, 24.0),
        (GlideTime::Step, GlideNotes::All, 20_000, 12.0),
    ] {
        let far = after(time, notes, ends);
        assert!((far - expected).abs() < 0.3, "{time:?}, {notes:?}: {far}");
    }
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

/// Where the envelope rests, the second oscillator swings the first one as far as a parameter with the
/// sum would let it, and each oscillator has its share of the level.
#[test]
fn the_filter_envelope_moves_modulation_and_oscillators() {
    let hz = 48_000;
    let settled = |rig: Rig<f64>, rest: f64| {
        let rig = rig
            .with(synth::WAVE.at(0), Waveform::Sine)
            .with(synth::WAVE.at(1), Waveform::Sine)
            // Nothing that this makes lies on another harmonic of it.
            .with(synth::TUNING.at(1), Semitones(8.0))
            .with(synth::FILTER_DECAY, Seconds(0.2))
            .with(synth::FILTER_SUSTAIN, Ratio(rest))
            .play([(0, start(1, 69.0, 1.0))]);
        listen(&rig, 24_000 + SAMPLES)
            .swap_remove(0)
            .split_off(24_000)
    };
    let second = 440.0 * math::semitones_to_ratio(8.0);
    for (depth, envelope, rest, sum) in [
        (0.2, 0.8, 0.5, 0.6),
        (0.0, 1.0, 0.7, 0.7),
        (1.5, 1.0, 1.0, 2.0),
        (1.0, -2.0, 1.0, 0.0),
        (1.0, -1.0, 0.5, 0.5),
    ] {
        let modulated = |depth| plain(hz).with(synth::FREQUENCY_MODULATION, Ratio(depth));
        let moved = modulated(depth).with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(envelope));
        let (sound, expected) = (settled(moved, rest), settled(modulated(sum), rest));
        for hertz in [440.0, 440.0 + second, 440.0 + 2.0 * second] {
            let [is, should] = [&sound, &expected].map(|sound| harmonic(sound, hertz, hz));
            assert!(
                (is - should).abs() < 0.1 || (is < -90.0 && should < -90.0),
                "{depth} and {envelope}, {hertz} Hz: {is} dB, not {should}"
            );
        }
    }
    let both = || plain(hz).with(synth::OSCILLATOR_LEVEL.at(1), Decibels(0.0));
    let alone = settled(both(), 0.25);
    for which in [0, 1] {
        for (depth, share) in [(1.0, 0.25), (0.5, 0.625), (-1.0, 0.75), (-0.5, 0.875)] {
            let rig = both().with(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(which), Ratio(depth));
            let sound = settled(rig, 0.25);
            for (place, hertz) in [(0, 440.0), (1, second)] {
                let less = harmonic(&sound, hertz, hz) - harmonic(&alone, hertz, hz);
                let expected = if place == which { db(share) } else { 0.0 };
                assert!(
                    (less - expected).abs() < 0.05,
                    "{which} by {depth}, {hertz} Hz: {less} dB"
                );
            }
        }
    }
    // What an oscillator does to the other one does not follow its own level.
    let modulated = || both().with(synth::FREQUENCY_MODULATION, Ratio(0.5));
    let ringing = || both().with(synth::RING_LEVEL, Decibels(0.0));
    let faded =
        |rig: Rig<f64>, which| rig.with(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(which), Ratio(1.0));
    for (what, faded, whole) in [
        ("modulation", faded(modulated(), 1), modulated()),
        ("a ring", faded(ringing(), 0), ringing()),
        ("a ring", faded(ringing(), 1), ringing()),
    ] {
        let [is, should] =
            [faded, whole].map(|rig| harmonic(&settled(rig, 0.25), 440.0 + second, hz));
        assert!((is - should).abs() < 0.05, "{what}: {is} dB, not {should}");
    }
}

/// A fast envelope is as strong and as bright wherever in a control step the note begins, and with
/// control steps of any length.
#[test]
fn a_fast_filter_envelope_does_not_depend_on_the_control_step() {
    let hz = 48_000;
    let sound = |shaped: &Shaped<f64>, step: usize, place: usize| {
        let step = ControlStep::new(step).expect("a step");
        let session = Session::new(rate(hz)).with_step(step);
        let rig = bare(Rig::in_session::<Synthesizer>(session, Layout::mono()))
            .with(synth::ATTACK, Seconds(0.0001))
            .with(synth::FILTER_ATTACK, Seconds(0.0001))
            .with(synth::FILTER_DECAY, Seconds(0.005))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .play([(place, start(1, 45.0, 1.0))]);
        let mut sound = listen(&shaped(rig), place + 2_400).swap_remove(0);
        sound.drain(..place);
        sound.truncate(2_400);
        sound
    };
    let peak = |sound: &[f64]| db(sound.iter().fold(0.0, |peak, x| math::max(x.abs(), peak)));
    let highs = |sound: &[f64]| {
        let steps: Vec<_> = sound.windows(2).map(|pair| pair[1] - pair[0]).collect();
        level(&steps)
    };
    let filtered = |rig: Rig<f64>| {
        rig.with(synth::FILTER, Filtering::Low)
            .with(synth::CUTOFF, Hertz(100.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(7.0))
    };
    let bent = |rig: Rig<f64>| rig.with(synth::ENVELOPE_TO_PITCH, Semitones(36.0));
    let modulated = |rig: Rig<f64>| {
        rig.with(synth::WAVE.at(0), Waveform::Sine)
            .with(synth::WAVE.at(1), Waveform::Sine)
            .with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(2.0))
    };
    let faded = |rig: Rig<f64>| rig.with(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(0), Ratio(1.0));
    let ways: [(&str, &Shaped<f64>); 4] = [
        ("cutoff", &filtered),
        ("pitch", &bent),
        ("modulation", &modulated),
        ("level", &faded),
    ];
    for (what, shaped) in ways {
        let expected = sound(shaped, 1, 0);
        for step in [32, 256] {
            for place in [0, 1, step / 3, step / 2, step - 1] {
                let sound = sound(shaped, step, place);
                let stronger = peak(&sound) - peak(&expected);
                let brighter = highs(&sound) - highs(&expected);
                assert!(
                    stronger.abs() < 0.5 && brighter.abs() < 0.5,
                    "{what}, from {place} of {step}: {stronger} dB in the peak, {brighter} dB in the highs"
                );
            }
        }
    }
}

/// A held note is the same beside others whose envelope goes fast, as only those go through the control
/// step in parts.
#[test]
fn a_fast_envelope_leaves_the_other_voices_alone() {
    let hz = 48_000;
    let held = (0, start(1, 45.0, 1.0));
    let others = [(9_605, start(2, 52.0, 1.0)), (9_632, start(3, 59.0, 0.7))];
    let play = |melody: &[(usize, NoteAction)]| {
        let rig = plain(hz)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::CUTOFF, Hertz(300.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(6.0))
            .with(synth::FILTER_ATTACK, Seconds(0.0001))
            .with(synth::FILTER_DECAY, Seconds(0.005))
            .with(synth::FILTER_SUSTAIN, Ratio(0.3))
            // It moves in curves, so the parts in which it is computed make a difference.
            .with(synth::SLOW_RESTART.at(0), true)
            .with(synth::SLOW_RATE.at(0), Rate::Hertz(8.0))
            .with(synth::SLOW_TO_PITCH.at(0), Semitones(2.0))
            .play(melody.iter().copied());
        listen(&rig, 12_000).swap_remove(0)
    };
    let alone = [play(&[held]), play(&others)];
    let together = play(&[held, others[0], others[1]]);
    for (place, sample) in together.iter().enumerate() {
        let sum = alone[0][place] + alone[1][place];
        assert!(
            (sample - sum).abs() < 1e-9,
            "sample {place}: {sample}, {sum}"
        );
    }
}

/// Neither the depth of modulation nor the level of an oscillator goes in steps after an envelope.
/// Two low sines have nothing of their own that far up.
#[test]
fn the_filter_envelope_leaves_no_steps() {
    let hz = 48_000;
    let moved = |rig: Rig<f64>| {
        let rig = rig
            .with(synth::WAVE.at(0), Waveform::Sine)
            .with(synth::WAVE.at(1), Waveform::Sine)
            .with(synth::FILTER_DECAY, Seconds(0.3))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .play([(0, start(1, 45.0, 1.0))]);
        tick(&listen(&rig, 24_000)[0], hz, 1_000)
    };
    let modulated = plain(hz).with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(1.0));
    let faded = plain(hz).with(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(0), Ratio(1.0));
    for (what, tick) in [("modulation", moved(modulated)), ("level", moved(faded))] {
        assert!(tick < -120.0, "{what}: {tick}");
    }
}

/// As vibrato that a player lets come in late. The next note begins without it, and one that takes
/// over keeps it.
#[test]
fn a_slow_oscillator_can_fade_in() {
    let play = |mode, depth, fade| {
        let rig = plain(48_000)
            .with(synth::MODE, mode)
            .with(synth::SLOW_TO_LEVEL.at(1), Decibels(depth))
            .with(synth::SLOW_RATE.at(1), Rate::Hertz(4.0))
            .with(synth::SLOW_FADE_IN.at(1), Seconds(fade))
            .play([
                (0, start(1, 57.0, 1.0)),
                (72_000, start(2, 60.0, 1.0)),
                (72_100, end(1)),
            ]);
        listen(&rig, 144_000).swap_remove(0)
    };
    for mode in [VoiceMode::Mono, VoiceMode::Legato] {
        let [still, moving, fading] =
            [(0.0, 0.001), (12.0, 0.001), (12.0, 1.0)].map(|(depth, fade)| play(mode, depth, fade));
        let parts = |sound: &[f64]| sound.chunks_exact(2_400).map(level).collect::<Vec<_>>();
        let [still, moving, fading] = [&still, &moving, &fading].map(|sound| parts(sound));
        let taken = |part: usize| {
            let share = |sound: &[f64]| still[part] - sound[part];
            (share(&fading), share(&moving))
        };
        // A tenth of the way, half of it and all of it, by parts of 50 ms.
        for (note, begins) in [(0, true), (30, mode == VoiceMode::Mono)] {
            for (part, share) in [(2, 0.043), (9, 0.463), (10, 0.537), (21, 1.0), (28, 1.0)] {
                let (is, whole) = taken(note + part);
                let expected = if begins { share * whole } else { whole };
                assert!(
                    (is - expected).abs() < 0.2,
                    "{mode:?}, {note}, {part}: {is} dB, not {expected}"
                );
            }
        }
    }
}

/// At the start of a slow fade in, nothing that a slow oscillator moves has gone far. The fade of the
/// other one makes no difference.
#[test]
fn all_that_a_slow_oscillator_moves_fades_in() {
    type Moved<'a> = &'a dyn Fn(Rig<f64>) -> Rig<f64>;

    for which in [0, 1] {
        let play = |[own, other]: [f64; 2], move_one: Moved<'_>| {
            let rig = plain(48_000)
                .with(synth::WAVE, Waveform::Pulse)
                .with(synth::WAVE_POSITION.at(0), Ratio(0.5))
                .with(synth::FILTER, Filtering::Low)
                .with(synth::CUTOFF, Hertz(500.0))
                .with(synth::SLOW_WAVE.at(which), SlowWave::Square)
                .with(synth::SLOW_FADE_IN.at(which), Seconds(own))
                .with(synth::SLOW_FADE_IN.at(1 - which), Seconds(other));
            let rig = move_one(rig).play([(0, start(1, 57.0, 1.0))]);
            listen(&rig, 4_800).swap_remove(0)
        };
        let still = play([0.001; 2], &|rig| rig);
        let targets: [(&str, Moved<'_>); 5] = [
            ("pitch", &|rig| {
                rig.with(synth::SLOW_TO_PITCH.at(which), Semitones(3.0))
            }),
            ("width", &|rig| {
                rig.with(synth::SLOW_TO_WIDTH.at(which), Ratio(0.2))
            }),
            ("position", &|rig| {
                rig.with(synth::SLOW_TO_WAVE_POSITION.at(which), Ratio(0.3))
            }),
            ("cutoff", &|rig| {
                rig.with(synth::SLOW_TO_CUTOFF.at(which), Octaves(1.0))
            }),
            ("level", &|rig| {
                rig.with(synth::SLOW_TO_LEVEL.at(which), Decibels(6.0))
            }),
        ];
        for (what, move_one) in targets {
            let moved = |fades| {
                let sound = play(fades, move_one);
                let away = sound.iter().zip(&still).map(|(one, other)| one - other);
                level(&away.collect::<Vec<_>>()) - level(&still)
            };
            let (at_once, late) = (moved([0.001, 5.0]), moved([5.0, 0.001]));
            assert!(at_once > -40.0, "{which}, {what}: {at_once} dB");
            assert!(late < at_once - 40.0, "{which}, {what}: {late} dB");
        }
    }
}

/// Each kind of filter leaves its part of white noise, and the steep slope takes twice as much.
#[test]
fn filters_leave_their_part() {
    let hz = 48_000;
    let bands = |filter, slope| {
        let rig = plain(hz)
            .with(synth::OSCILLATOR_LEVEL, SILENCE)
            .with(synth::NOISE_LEVEL, Decibels(0.0))
            .with(synth::NOISE_COLOUR, NoiseColour::White)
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
        let input = [vec![0.0; 10 * 48_000]];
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
    // It moves from sample 32,000 to 128,000, without a leap. Then it returns to the bars,
    // which takes some cycles.
    let sound = play(in_time, 0, Some(2.0));
    let peaks = peaks(&sound, 270_000);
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
    let rig = plain(hz).with(synth::WAVE, Waveform::Sine);
    let whole_level = level(&listen(&rig.play([(64, start(1, 45.0, 1.0))]), 48_000)[0][24_000..]);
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
        // From 0 to 1, a sixteenth of a cycle after each eighth of the first one, which begins with the
        // note.
        let curve = [0, 1, 2, 3, 4, 5, 6, 7].map(|eighth| {
            let middle = 64 + 1_000 + eighth * 2_000;
            let level = level(&sound[middle - 218..middle + 218]);
            1.0 + (level - whole_level) / 12.0
        });
        let expected = match wave {
            SlowWave::Sine => [0.69, 0.96, 0.96, 0.69, 0.31, 0.04, 0.04, 0.31],
            SlowWave::Triangle => [0.625, 0.875, 0.875, 0.625, 0.375, 0.125, 0.125, 0.375],
            SlowWave::Rise => [0.06, 0.19, 0.31, 0.44, 0.56, 0.69, 0.82, 0.94],
            SlowWave::Fall => [0.94, 0.82, 0.69, 0.56, 0.44, 0.31, 0.19, 0.06],
            SlowWave::Square => [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            // The same all the way, wherever that is.
            _ => [curve[3]; 8],
        };
        let mut pairs = curve.iter().zip(expected);
        let is_right = pairs.all(|(level, expected)| (level - expected).abs() < 0.05);
        assert!(is_right, "{wave:?}: {curve:?}");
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
        let play = |end: f64| {
            let sound = rig.run_with(&[&input], |step, time, control| {
                let share = math::clamp((number(step) - 750.0) / 750.0, 0.0, end);
                control
                    .send_value(NODE, key, time, value(share))
                    .expect("room");
            });
            sound.sound.into_iter().next().expect("a channel")
        };
        let (still, sound) = (play(0.0), play(1.0));
        let away: Vec<_> = still
            .iter()
            .zip(&sound)
            .map(|(one, other)| one - other)
            .collect();
        assert!(level(&away[48_000..]) > -60.0, "a knob does nothing");
        tick(&sound, hz, 24_000)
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
        (
            "envelope to oscillator level",
            sweep(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(0), ratio),
        ),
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
    // Each oscillator has its own, but the second one takes that of the first if it has none.
    let second = |rig: Rig<f64>| {
        let rig = rig
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::OSCILLATOR_LEVEL.at(1), Decibels(0.0));
        let (tone, sound) = held(rig, hz, 440.0);
        let spectrum = spectrum(&sound);
        spectrum[2 * tone] / spectrum[tone]
    };
    let share = second(own_waves(plain(hz), [&[1.0], &[1.0, 0.5]]));
    assert!((share - 0.5).abs() < 1e-3, "{share}");
    let one = plain(hz)
        .with(synth::WAVE.at(1), Waveform::Own)
        .set(synth::OWN_WAVE, id)
        .data(id, Data::Numbers([1.0, 0.25].into()));
    let share = second(one);
    assert!((share - 0.25).abs() < 1e-3, "{share}");
    // Without one it is a sine.
    let (tone, sound) = held(plain(hz).with(synth::WAVE, Waveform::Own), hz, 440.0);
    let spectrum = spectrum(&sound);
    assert!(db(spectrum[2 * tone] / spectrum[tone]) < -120.0);
}

/// A wave is as loud as the others whichever of its harmonics is the strongest, and those that no note can have
/// count for nothing.
#[test]
fn any_harmonic_of_an_own_wave_can_be_the_strongest() {
    let id = DataId::new(7);
    let given = |hz: u32, levels: Vec<f64>, position: f64| {
        let rig = plain(hz)
            .with(synth::WAVE.at(0), Waveform::Own)
            .with(synth::WAVE.at(1), Waveform::Sine)
            .with(synth::WAVE_POSITION.at(0), Ratio(position))
            .set(synth::OWN_WAVE, id)
            .data(id, Data::Numbers(levels.into()));
        // So low that even the last harmonics are there.
        let sound = listen(&rig.play([(0, start(1, 9.0, 1.0))]), 48_000);
        let peak = sound[0].iter().map(|one| one.abs()).fold(0.0, math::max);
        (peak, level(&sound[0][24_000..]))
    };
    for (hz, count) in [
        (48_000, 2_048),
        (96_000, 2_047),
        (96_000, 2_048),
        (96_000, 4_096),
    ] {
        let mut levels = vec![0.0; count];
        levels[0] = 1e-6;
        levels[count - 1] = 1.0;
        let (peak, _) = given(hz, levels, 0.0);
        assert!(peak < 0.2, "{count} at {hz} Hz: {peak}");
    }
    let mut levels = vec![0.0; 5_000];
    levels[0] = 1.0;
    let (_, alone) = given(48_000, levels.clone(), 0.5);
    levels[4_999] = 100.0;
    let (_, beside) = given(48_000, levels, 0.5);
    assert!((beside - alone).abs() < 0.1, "{beside}, {alone}");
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
    // Even the lowest note, of 1 Hz, has it above what can be heard.
    let mut too_high = vec![0.0; 30_000];
    too_high[29_999] = 1.0;
    for (levels, reason) in [
        (&too_high[..], "no harmonic is low enough"),
        (&[1.0, f64::NAN], "harmonic 2 has the level NaN"),
        (&[f64::NEG_INFINITY], "harmonic 1 has the level -inf"),
        (&[], "no harmonic has a level"),
        (&[0.0, 0.0], "no harmonic has a level"),
        (&[1e-320], "too small"),
    ] {
        let refusal = refusal(levels);
        assert!(refusal.contains(reason), "{reason}: {refusal}");
    }
}

/// What modulation, a ring or a drive leave of a constant part is taken away, but not the bass.
#[test]
fn nothing_constant_is_left_of_a_voice() {
    let hz = 48_000;
    let settled = |rig: Rig<f64>, hertz: f64| {
        let rig = rig.play([(0, start(1, semitones(hertz), 1.0))]);
        listen(&rig, 144_000).swap_remove(0).split_off(96_000)
    };
    let tuned = || plain(hz).with(synth::WAVE.at(1), Waveform::Sine);
    for (what, rig) in [
        (
            "drive",
            plain(hz)
                .with(synth::WAVE, Waveform::Pulse)
                .with(synth::WIDTH, Ratio(0.1))
                .with(synth::DRIVE, Decibels(24.0)),
        ),
        (
            "modulation",
            tuned().with(synth::FREQUENCY_MODULATION, Ratio(1.0)),
        ),
        ("ring", tuned().with(synth::RING_LEVEL, Decibels(0.0))),
    ] {
        // Whole cycles.
        let sound = settled(rig, 100.0);
        let mean = sound.iter().sum::<f64>() / number(sound.len());
        assert!(db(mean.abs()) < level(&sound) - 60.0, "{what}: {mean}");
    }
    let bass = |drive| {
        let rig = plain(hz).with(synth::WAVE, Waveform::Sine);
        level(&settled(rig.with(synth::DRIVE, Decibels(drive)), 20.0))
    };
    let lost = bass(0.0) - bass(0.001);
    assert!((0.0..0.3).contains(&lost), "it loses {lost} dB");
}

/// Two oscillators at the same pitch, or an octave apart, could leave a constant part from the first
/// cycle on when one swings the other or both ring, which would thump with each note.
#[test]
fn two_oscillators_together_do_not_thump_at_the_start_of_a_note() {
    let (hz, cycle, every) = (48_000, 240, 12_000);
    let sines = |phase| {
        plain(hz)
            .with(synth::START_PHASE, phase)
            .with(synth::WAVE.at(0), Waveform::Sine)
            .with(synth::WAVE.at(1), Waveform::Sine)
            .with(synth::WIDTH.at(0), Ratio(0.3))
            .with(synth::WIDTH.at(1), Ratio(0.3))
            .with(synth::RELEASE, Seconds(0.01))
    };
    let swung = |phase, depth| sines(phase).with(synth::FREQUENCY_MODULATION, Ratio(depth));
    let by = |wave| swung(StartPhase::Chance, 0.8).with(synth::WAVE.at(1), wave);
    let ring = |phase| {
        sines(phase)
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::RING_LEVEL, Decibels(0.0))
    };
    let below = Semitones(-12.0);
    let moved = |attack| {
        sines(StartPhase::Chance)
            .with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(1.5))
            .with(synth::FILTER_ATTACK, Seconds(attack))
            .with(synth::FILTER_DECAY, Seconds(0.4))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
    };
    let moved_below = |attack| moved(attack).with(synth::TUNING.at(1), below);
    let by_saw = moved(0.005).with(synth::WAVE.at(1), Waveform::Saw);
    // Up to a pitch of which cycles are whole here too, and it stays there.
    let bent = moved(0.001)
        .with(synth::ENVELOPE_TO_PITCH, Semitones(24.0))
        .with(synth::FILTER_SUSTAIN, Ratio(1.0));
    // Each plays the wave of the other one.
    let reached = by(Waveform::Sine)
        .with(synth::WAVE.at(0), Waveform::Pulse)
        .with(synth::WAVE_POSITION.at(0), Ratio(1.0))
        .with(synth::WAVE_POSITION.at(1), Ratio(0.0));
    for (what, rig, limit) in [
        ("fixed", swung(StartPhase::Fixed, 0.8), -28.0),
        ("a sine", by(Waveform::Sine), -28.0),
        ("deeper", swung(StartPhase::Chance, 2.0), -28.0),
        (
            "an octave below",
            by(Waveform::Sine).with(synth::TUNING.at(1), below),
            -28.0,
        ),
        ("a triangle", by(Waveform::Triangle), -28.0),
        ("a pulse", by(Waveform::Pulse), -28.0),
        ("a saw", by(Waveform::Saw), -20.0),
        ("a position", reached, -28.0),
        ("an envelope of 1 ms", moved(0.001), -23.0),
        ("an envelope of 5 ms", moved(0.005), -23.0),
        ("an envelope of 10 ms", moved(0.01), -23.0),
        ("an envelope of 100 ms", moved(0.1), -28.0),
        ("1 ms, an octave below", moved_below(0.001), -21.0),
        ("5 ms, an octave below", moved_below(0.005), -21.0),
        ("10 ms, an octave below", moved_below(0.01), -21.0),
        ("an envelope that moves the pitch too", bent, -28.0),
        ("an envelope on a saw", by_saw, -20.0),
        ("a ring", ring(StartPhase::Chance), -28.0),
        ("a fixed ring", ring(StartPhase::Fixed), -28.0),
    ] {
        let notes = (0..6_usize).flat_map(|note| {
            let (at, id) = (every * note, note as u64);
            [
                (at, start(id, semitones(200.0), 1.0)),
                (at + every / 2, end(id)),
            ]
        });
        let sound = listen(&rig.play(notes.collect::<Vec<_>>()), 6 * every).swap_remove(0);
        let notes: Vec<_> = sound.chunks_exact(every).collect();
        for note in &notes {
            // Whole cycles of both, behind the attack.
            let sound = &note[cycle..][..4 * cycle];
            let mean = sound.iter().sum::<f64>() / number(sound.len());
            let mean = db(mean.abs()) - level(sound);
            assert!(mean < limit, "{what}: {mean} dB");
        }
        // Where they start is a matter of chance all the same.
        let unlike = notes[1..].iter().all(|note| {
            let apart = note.iter().zip(notes[0]).map(|(one, other)| one - other);
            level(&apart.collect::<Vec<_>>()) > level(notes[0]) - 40.0
        });
        assert_eq!(unlike, !what.contains("fixed"), "{what}");
    }
}

/// The depth of modulation can also move in the middle of a note.
#[test]
fn a_knob_for_modulation_does_not_thump() {
    let (cycle, every) = (240, 12_000);
    let notes = (0..6_usize).map(|note| (every * note, start(note as u64, semitones(200.0), 1.0)));
    let rig = plain(48_000)
        .with(synth::MODE, VoiceMode::Mono)
        .with(synth::START_PHASE, StartPhase::Chance)
        .with(synth::WAVE.at(0), Waveform::Sine)
        .with(synth::WAVE.at(1), Waveform::Sine)
        .with(synth::FREQUENCY_MODULATION, Ratio(0.3))
        .play(notes.collect::<Vec<_>>());
    let step = rig.step();
    let sound = rig.run_with(&[&[vec![0.0; 6 * every]]], |number, time, control| {
        let depth = match number % (every / step) {
            0 => 0.3,
            199 => 1.5,
            _ => return,
        };
        control
            .send_value(NODE, synth::FREQUENCY_MODULATION, time, Ratio(depth))
            .expect("room");
    });
    for note in sound.sound[0].chunks_exact(every) {
        // Whole cycles, once the knob has arrived.
        let sound = &note[200 * step..][..4 * cycle];
        let mean = sound.iter().sum::<f64>() / number(sound.len());
        let mean = db(mean.abs()) - level(sound);
        assert!(mean < -24.0, "{mean} dB");
    }
}

/// A width that moves in step with the pitch raises this note a little while its modulation fades. If
/// what the second oscillator adds up to grew from one control step to the next, it would pull the note
/// below its pitch.
#[test]
fn a_moving_width_does_not_lead_the_pitch_away() {
    let (hz, samples) = (48_000, 2 * SAMPLES);
    let rig = plain(hz)
        .with(synth::WAVE.at(0), Waveform::Sine)
        .with(synth::WAVE.at(1), Waveform::Pulse)
        .with(synth::SLOW_RATE.at(0), Rate::Hertz(20.0))
        .with(synth::SLOW_TO_WIDTH.at(0), Ratio(0.4))
        .with(synth::ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(1.5))
        .with(synth::FILTER_DECAY, Seconds(5.0))
        .with(synth::FILTER_SUSTAIN, Ratio(0.0))
        .play([(0, start(1, semitones(40.0), 1.0))]);
    let sound = listen(&rig, 48_000 + samples).swap_remove(0);
    let lines = tones(&sound[48_000..]);
    let strongest = (1..samples / 2).max_by(|one, other| lines[*one].total_cmp(&lines[*other]));
    let hertz = number(strongest.expect("a tone")) * f64::from(hz) / number(samples);
    assert!((40.0..43.0).contains(&hertz), "{hertz} Hz");
}

/// The second oscillator starts at its peak when it swings the first one. If it is heard, no attack is
/// so short that this clicks, and if not, the attack is as short as its parameter says.
#[test]
fn a_modulating_oscillator_does_not_click() {
    let play = |loud, attack| {
        let rig = plain(48_000)
            .with(synth::OSCILLATOR_LEVEL.at(1), loud)
            .with(synth::FREQUENCY_MODULATION, Ratio(0.5))
            .with(synth::ATTACK, Seconds(attack))
            .play([(0, start(1, 60.0, 1.0))]);
        listen(&rig, 480)
    };
    assert_eq!(play(Decibels(0.0), 0.0001), play(Decibels(0.0), 0.001));
    assert_ne!(play(SILENCE, 0.0001), play(SILENCE, 0.001));
}

/// A spread that goes to 0 leaves the right side as it is until both sides are the same.
#[test]
fn a_spread_that_closes_does_not_click() {
    let hz = 48_000;
    let rig = plain(hz)
        .with(synth::UNISON_COUNT.at(0), 7_u32)
        .with(synth::FILTER, Filtering::Low)
        .with(synth::CUTOFF, Hertz(100.0))
        .with(synth::RESONANCE, Ratio(0.9))
        .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .play([(0, start(1, 33.0, 1.0))]);
    let input = [vec![0.0; 96_000]];
    let sound = rig.run_with(&[&input], |step, time, control| {
        if step == 750 {
            let closed = Ratio(0.0);
            control
                .send_value(NODE, synth::UNISON_SPREAD.at(0), time, closed)
                .expect("room");
        }
    });
    for side in &sound.sound {
        let tick = tick(side, hz, 12_000);
        assert!(tick < -80.0, "{tick}");
    }
    let [left, right] = [0, 1].map(|side: usize| &sound.sound[side][84_000..]);
    let away = left.iter().zip(right).map(|(left, right)| left - right);
    assert!(level(&away.collect::<Vec<_>>()) < -90.0);
}

/// Breath remembers what each side was a moment ago, and so it also keeps both sides until they are the same.
#[test]
fn a_spread_that_closes_does_not_click_under_breath() {
    let hz = 48_000;
    let rig = plain(hz)
        .with(synth::WAVE, Waveform::Sine)
        .with(synth::UNISON_COUNT.at(0), 7_u32)
        .with(synth::UNISON_DETUNE.at(0), Semitones(0.5))
        .with(synth::UNISON_SPREAD.at(0), Ratio(1.0))
        .with(synth::BREATH_LEVEL, Decibels(-10.0))
        .play([(0, start(1, 24.0, 1.0))]);
    let input = [vec![0.0; 48_000]];
    let close = |to: f64| {
        let heard = rig.run_with(&[&input], |step, time, control| {
            if step == 750 {
                control
                    .send_value(NODE, synth::UNISON_SPREAD.at(0), time, Ratio(to))
                    .expect("room");
            }
        });
        heard.sound
    };
    // One that is as good as closed never leaves out a side.
    for (closed, nearly) in close(0.0).iter().zip(&close(1e-9)) {
        let away = closed
            .iter()
            .zip(nearly)
            .map(|(one, other)| (one - other).abs());
        let away = db(away.fold(0.0, math::max));
        assert!(away < -90.0, "{away}");
    }
}

/// The lowest tone of a bass is about as strong with each note, though both oscillators beat, and
/// begin anywhere.
#[test]
fn every_bass_note_has_the_same_weight() {
    for (tuning, fine) in [(0.0, 0.08), (0.0, -0.08), (-12.0, 0.08)] {
        let weights = (0..12_usize).map(|note| {
            let at = 100 + 977 * note;
            let rig = synthesizer::<f64>(48_000)
                .with(synth::TUNING.at(1), Semitones(tuning))
                .with(synth::FINE_TUNING.at(1), Semitones(fine))
                .play([(
                    at,
                    start(u64::try_from(note).expect("a small number"), 28.0, 0.8),
                )]);
            let sound = listen(&rig, at + SAMPLES);
            // Within the first 0.7 seconds, below 60 Hz.
            let spectrum = tones(&sound[0][at..][..SAMPLES]);
            db(spectrum[5..41].iter().copied().fold(0.0, math::max))
        });
        let weights: Vec<_> = weights.collect();
        let most = weights.iter().copied().fold(f64::MIN, math::max);
        let least = weights.iter().copied().fold(f64::MAX, math::min);
        assert!(most - least < 2.5, "{tuning}, {fine}: {weights:?}");
    }
}

/// A note that is played again and again has another colour each time, however short it is.
#[test]
fn repeated_notes_differ() {
    const SHORT: usize = 4_096;

    let notes = (0..12_u32).map(|note| (100 + 4_800 * note as usize, u64::from(note)));
    let melody = notes.clone().flat_map(|(at, id)| {
        let start = start(id, 57.0, 0.8);
        [(at, start), (at + SHORT, end(id))]
    });
    let rig = synthesizer::<f64>(48_000).with(synth::RELEASE, Seconds(0.005));
    let sound = listen(&rig.play(melody.collect::<Vec<_>>()), 12 * 4_800 + 200);
    let colours = notes.map(|(at, _)| harmonic(&sound[0][at..at + SHORT], 880.0, 48_000));
    let colours: Vec<_> = colours.collect();
    let most = colours.iter().copied().fold(f64::MIN, math::max);
    let least = colours.iter().copied().fold(f64::MAX, math::min);
    assert!(most - least > 6.0, "{colours:?}");
}

/// If the music jumps, a slow oscillator comes back to the bars at no more than twice its speed. One
/// that starts with each note goes on as it is.
#[test]
fn a_slow_oscillator_follows_a_jump_gently() {
    let hz = 48_000;
    // The pitch after each hundredth of a second, in semitones.
    let play = |jumps: bool, restarts: bool| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::SLOW_RATE.at(0), Rate::from(QuarterNotes(1.0)))
            .with(synth::SLOW_TO_PITCH.at(0), Semitones(2.0))
            .with(synth::SLOW_RESTART.at(0), restarts)
            .play([(0, start(1, 93.0, 1.0))]);
        let input = [vec![0.0; 192_000]];
        let sound = rig.run_with(&[&input], |step, time, control| {
            let tempo = Tempo::from_bpm(120).expect("not 0");
            let meter = Meter::new(4, 4).expect("a valid meter");
            let transport = Transport::new(rate(hz), tempo, meter).started(time);
            if step == 0 {
                control.send_transport(transport).expect("room");
            }
            if jumps && step == 1_500 {
                // To 0.4 of a cycle.
                let ticks = NonZeroU32::new(10).expect("not 0");
                let there = Position::from_ticks(4, ticks).expect("a position");
                let transport = transport.moved_to(time, there);
                control.send_transport(transport).expect("room");
            }
        });
        let parts = sound.sound[0][4_800..].chunks_exact(480);
        parts
            .map(|part| semitones(frequency(part, hz)))
            .collect::<Vec<_>>()
    };
    let fastest = |pitches: &[f64]| {
        let ways = pitches.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        ways.fold(0.0, math::max)
    };
    let (usual, jumped) = (play(false, false), play(true, false));
    assert!(fastest(&jumped) < 2.2 * fastest(&usual), "it leaps");
    // At the end it is where the bars are, a tenth of a second behind those without a jump.
    let end = usual.len() - 100;
    let away = (end..usual.len() - 20).map(|place| (jumped[place] - usual[place + 20]).abs());
    assert!(away.fold(0.0, math::max) < 0.3);
    assert_eq!(play(true, true), play(false, true));
}

/// A filter on its way to a cutoff far away stays on it when something happens to the note that does not
/// concern the filter.
#[test]
fn a_change_of_the_note_leaves_the_filter_on_its_way() {
    let hz = 48_000;
    let input = [vec![0.0; 9_600]];
    for (from, to) in [(20_000.0, 20.0), (20.0, 20_000.0)] {
        let play = |is_pressed: bool| {
            let press = (4_816, change(1, NoteChange::Pressure(Amount::ONE)));
            let events = [(0, start(1, 60.0, 1.0))];
            let rig = plain(hz)
                .with(synth::FILTER, Filtering::Low)
                .with(synth::RESONANCE, Ratio(1.0))
                .with(synth::CUTOFF, Hertz(from))
                .with(synth::KEY_TO_CUTOFF, Ratio(0.0))
                .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
                .with(synth::PRESSURE_TO_LEVEL, Decibels(0.0))
                .with(synth::PRESSURE_TO_CUTOFF, Octaves(0.0))
                .play(events.into_iter().chain(is_pressed.then_some(press)));
            let heard = rig.run_with(&[&input], |step, time, control| {
                if step == 150 {
                    control
                        .send_value(NODE, synth::CUTOFF, time, Hertz(to))
                        .expect("room");
                }
            });
            heard.sound[0][4_800..].to_vec()
        };
        let (alone, pressed) = (play(false), play(true));
        let away = alone.iter().zip(&pressed).map(|(one, other)| one - other);
        let away = level(&away.collect::<Vec<_>>()) - level(&alone);
        assert!(away < -40.0, "{from} to {to} Hz: {away}");
    }
}

/// A filter that sounds by itself does so however fast it moves.
#[test]
fn the_tone_of_a_filter_outlives_any_movement() {
    let hz = 48_000;
    let own = |rig: Rig<f64>| {
        let rig = rig
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::RESONANCE, Ratio(1.0))
            .with(synth::KEY_TO_CUTOFF, Ratio(0.0))
            .with(synth::FILTER_DECAY, Seconds(0.05))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .play([(0, start(1, 60.0, 1.0))]);
        listen(&rig, 96_000).swap_remove(0)
    };
    let still = plain(hz).with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0));
    let still = level(&own(still)[48_000..]);
    let swept = |wave| {
        plain(hz)
            .with(synth::CUTOFF, Hertz(1_000.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
            .with(synth::SLOW_WAVE.at(0), wave)
            .with(synth::SLOW_RATE.at(0), Rate::Hertz(20.0))
            .with(synth::SLOW_TO_CUTOFF.at(0), Octaves(4.0))
    };
    let shut = plain(hz)
        .with(synth::CUTOFF, Hertz(60.0))
        .with(synth::ENVELOPE_TO_CUTOFF, Octaves(8.0));
    for (what, rig) in [
        ("sine", swept(SlowWave::Sine)),
        ("square", swept(SlowWave::Square)),
        ("envelope", shut),
    ] {
        let sound = own(rig);
        for part in [4_800..24_000, 72_000..96_000] {
            let lost = still - level(&sound[part]);
            assert!(lost < 2.0, "{what}: it loses {lost} dB");
        }
    }
}

/// Four of the hardest notes at once usually stay below full scale without any setting, as each voice
/// is soft.
#[test]
fn a_chord_has_room() {
    let melody = [40.0, 47.0, 52.0, 56.0].into_iter().zip(1..);
    let melody = melody.map(|(pitch, id)| (0, start(id, pitch, 1.0)));
    let sound = listen(&synthesizer::<f64>(48_000).play(melody), 48_000);
    let highest = sound[0].iter().map(|one| one.abs()).fold(0.0, math::max);
    assert!((0.5..1.0).contains(&highest), "{highest}");
    let sine = plain(48_000).with(synth::WAVE, Waveform::Sine);
    let sound = listen(&sine.play([(0, start(1, 57.0, 1.0))]), 48_000);
    // The root of 2, for a peak.
    let voice = level(&sound[0][24_000..]) + db(2.0_f64.sqrt());
    assert!((voice + 17.0).abs() < 0.1, "a voice peaks at {voice} dB");
}

/// The second oscillator has a wave, a level, a tuning and a unison of its own.
#[test]
fn the_second_oscillator_plays_its_own_tone() {
    let hz = 48_000;
    let second = || {
        plain(hz)
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::OSCILLATOR_LEVEL.at(1), Decibels(-6.0))
            .with(synth::WAVE.at(1), Waveform::Sine)
    };
    let play = |rig: Rig<f64>| {
        let sound = listen(&rig.play([(0, start(1, 57.0, 1.0))]), 24_000 + SAMPLES);
        [0, 1].map(|side: usize| sound[side][24_000..].to_vec())
    };
    let [left, right] = play(second());
    assert_eq!(left, right);
    assert!((frequency(&left, hz) - 220.0).abs() < 0.05);
    let [louder, _] = play(second().with(synth::OSCILLATOR_LEVEL.at(1), Decibels(0.0)));
    assert!((level(&louder) - level(&left) - 6.0).abs() < 0.01);

    let tuned = second()
        .with(synth::TUNING.at(1), Semitones(7.0))
        .with(synth::FINE_TUNING.at(1), Semitones(0.4));
    let above = semitones(frequency(&play(tuned)[0], hz)) - 57.0;
    assert!((above - 7.4).abs() < 0.01, "{above}");

    // Of two copies, the lower one is on the left.
    let sides = play(
        second()
            .with(synth::UNISON_COUNT.at(1), 2_u32)
            .with(synth::UNISON_DETUNE.at(1), Semitones(0.5))
            .with(synth::UNISON_SPREAD.at(1), Ratio(1.0)),
    );
    let [low, high] = sides.map(|side| semitones(frequency(&side, hz)) - 57.0);
    assert!(
        (low + 0.5).abs() < 0.01 && (high - 0.5).abs() < 0.01,
        "{low}, {high}"
    );
}

/// Each slow oscillator reaches each of its targets, as far as its depth says, in both directions.
#[test]
fn slow_oscillators_reach_their_targets() {
    let hz = 48_000;
    for which in [0, 1] {
        // High in the first quarter of a second, and low in the second one.
        let halves = |rig: Rig<f64>| {
            let rig = rig
                .with(synth::SLOW_WAVE.at(which), SlowWave::Square)
                .with(synth::SLOW_RATE.at(which), Rate::Hertz(2.0))
                .play([(0, start(1, 57.0, 1.0))]);
            let sound = listen(&rig, 24_000).swap_remove(0);
            [2_400, 14_400].map(|from: usize| sound[from..from + 8_192].to_vec())
        };
        let sine = plain(hz).with(synth::WAVE, Waveform::Sine);
        let pitches = halves(sine.with(synth::SLOW_TO_PITCH.at(which), Semitones(3.0)));
        let [high, low] = pitches.map(|part| semitones(frequency(&part, hz)) - 57.0);
        assert!(
            (high - 3.0).abs() < 0.02 && (low + 3.0).abs() < 0.02,
            "{high}, {low}"
        );

        // Two octaves apart, 24 dB for each octave take 48 dB of a tone far above.
        let filtered = plain(hz)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::RESONANCE, Ratio(0.0))
            .with(synth::CUTOFF, Hertz(1_000.0))
            .with(synth::KEY_TO_CUTOFF, Ratio(0.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0));
        let colours = halves(filtered.with(synth::SLOW_TO_CUTOFF.at(which), Octaves(1.0)));
        let [open, shut] = colours.map(|part| harmonic(&part, 8_800.0, hz));
        assert!((open - shut - 48.0).abs() < 2.0, "{open}, {shut}");

        // The second harmonic of a pulse has the level of `sin(2 pi width) / 2`, and the third one
        // that of `sin(3 pi width) / 3`.
        let pulse = plain(hz)
            .with(synth::WAVE, Waveform::Pulse)
            .with(synth::WIDTH, Ratio(0.4));
        let widths = halves(pulse.with(synth::SLOW_TO_WIDTH.at(which), Ratio(0.15)));
        let shares = widths.map(|part| harmonic(&part, 440.0, hz) - harmonic(&part, 660.0, hz));
        for (share, width) in shares.into_iter().zip([0.55, 0.25]) {
            let [second, third] = [2.0, 3.0].map(|n| (math::sin(n * 0.5 * TAU * width) / n).abs());
            let expected = db(second / third);
            assert!(
                (share - expected).abs() < 0.8,
                "{width}: {share}, {expected}"
            );
        }

        // From 0.8 to 0.2 of the way between a wave that has only the first harmonic and one that has
        // only the second one.
        let mixed = own_waves(only(which, plain(hz)), [&[1.0], &[0.0, 1.0]])
            .with(synth::WAVE_POSITION.at(which), Ratio(0.5));
        let colours = halves(mixed.with(synth::SLOW_TO_WAVE_POSITION.at(which), Ratio(0.3)));
        let shares = colours.map(|part| harmonic(&part, 440.0, hz) - harmonic(&part, 220.0, hz));
        let [second, first] = shares;
        assert!(
            (second - db(4.0)).abs() < 0.8 && (first + db(4.0)).abs() < 0.8,
            "{second}, {first}"
        );
    }
}

/// A slow oscillator that restarts begins with each note, and otherwise all notes share it.
#[test]
fn a_slow_oscillator_can_start_with_each_note() {
    let hz = 48_000;
    let pitches = |wave, restarts| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::SLOW_WAVE.at(0), wave)
            .with(synth::SLOW_RATE.at(0), Rate::Hertz(1.0))
            .with(synth::SLOW_TO_PITCH.at(0), Semitones(6.0))
            .with(synth::SLOW_RESTART.at(0), restarts)
            .with(synth::RELEASE, Seconds(0.001))
            .play([
                (0, start(1, 57.0, 1.0)),
                (21_000, end(1)),
                // Before the first one is over, so that nothing begins anew by itself.
                (20_999, start(2, 57.0, 1.0)),
            ]);
        let sound = listen(&rig, 48_000).swap_remove(0);
        [3_600, 27_600].map(|from: usize| {
            let part = &sound[from..from + 2_400];
            semitones(frequency(part, hz)) - 57.0
        })
    };
    // From -6 to 6 within a second.
    let [first, second] = pitches(SlowWave::Rise, false);
    assert!(
        (first + 4.8).abs() < 0.1 && (second - 1.2).abs() < 0.1,
        "{first}, {second}"
    );
    let [first, second] = pitches(SlowWave::Rise, true);
    let expected = -6.0 + 12.0 * (27_600.0 + 1_200.0 - 20_999.0) / 48_000.0;
    assert!(
        (first + 4.8).abs() < 0.1 && (second - expected).abs() < 0.1,
        "{first}, {second}"
    );
    // By chance, both are in the same cycle if they share it. Else each has a level of its own.
    let [first, second] = pitches(SlowWave::Random, false);
    assert!((first - second).abs() < 0.01, "{first}, {second}");
    let [first, second] = pitches(SlowWave::Random, true);
    assert!((first - second).abs() > 0.5, "{first}, {second}");
}

/// After its end, a note falls by 60 dB in the time of its release, and its filter closes in that of
/// the filter envelope.
#[test]
fn releases_take_their_time() {
    let hz = 48_000;
    let released = |rig: Rig<f64>| {
        let rig = rig.play([(0, start(1, 57.0, 1.0)), (24_000, end(1))]);
        listen(&rig, 72_000).swap_remove(0)
    };
    for (seconds, quarter) in [(0.2, 2_400), (0.8, 9_600)] {
        let sine = plain(hz).with(synth::WAVE, Waveform::Sine);
        let sound = released(sine.with(synth::RELEASE, Seconds(seconds)));
        let [early, late] = [1, 2].map(|quarters| {
            let middle = 24_000 + quarters * quarter;
            level(&sound[middle - 436..middle + 436])
        });
        assert!(
            (early - late - 15.0).abs() < 1.0,
            "{seconds}: {early}, {late}"
        );

        let filtered = plain(hz)
            .with(synth::RELEASE, Seconds(5.0))
            .with(synth::FILTER, Filtering::Low)
            .with(synth::RESONANCE, Ratio(0.0))
            .with(synth::CUTOFF, Hertz(200.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(5.0))
            .with(synth::FILTER_SUSTAIN, Ratio(1.0));
        let sound = released(filtered.with(synth::FILTER_RELEASE, Seconds(seconds)));
        let part = |at: usize| brightness(&sound[at..at + 2_048], hz);
        // After a tenth of a second, a short one has closed by 4.8 octaves, and a long one by 2.9.
        let closed = part(20_000) - part(24_000 + 4_800);
        let expected = if seconds < 0.5 {
            48.0..90.0
        } else {
            25.0..42.0
        };
        assert!(expected.contains(&closed), "{seconds}: {closed}");
    }
}

/// The level is that of everything. Pink noise falls by 3 dB for each octave, white noise does not, and
/// both sides hear the same noise.
#[test]
fn level_and_noise_are_as_their_parameters_say() {
    let hz = 48_000;
    let noise = |colour, loud: f64| {
        let rig = plain(hz)
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::NOISE_LEVEL, Decibels(0.0))
            .with(synth::NOISE_COLOUR, colour)
            // So that both sides are computed.
            .with(synth::UNISON_COUNT.at(0), 2_u32)
            .with(synth::LEVEL, Decibels(loud))
            .play([(0, start(1, 60.0, 1.0))]);
        listen(&rig, 4 * SAMPLES)
    };
    let slope = |colour| {
        let sound = noise(colour, 0.0);
        assert!(sound[0] == sound[1], "it is the same on both sides");
        let spectrum = tones(&sound[0][3 * SAMPLES..]);
        let [low, high] = [250.0, 8_000.0].map(|hertz: f64| {
            let [from, to] = [0.7, 1.4].map(|by| bin(by * hertz / f64::from(hz), SAMPLES));
            let power = spectrum[from..to].iter().map(|one| one * one);
            0.5 * db(power.sum::<f64>() / number(to - from))
        });
        // Over five octaves.
        (high - low) / 5.0
    };
    assert!(slope(NoiseColour::White).abs() < 0.3);
    assert!((slope(NoiseColour::Pink) + 3.0).abs() < 0.3);
    // Each note has noise of its own: two are 3 dB louder than one, and not 6.
    let chord = |notes: u64| {
        let melody = (0..notes).map(|id| (0, start(id, 60.0, 1.0)));
        let rig = plain(hz)
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::NOISE_LEVEL, Decibels(0.0))
            .play(melody.collect::<Vec<_>>());
        level(&listen(&rig, 4 * SAMPLES)[0])
    };
    assert!((chord(2) - chord(1) - 3.0).abs() < 0.3);
    let [loud, soft] = [6.0, -14.0].map(|loud| level(&noise(NoiseColour::White, loud)[0]));
    assert!((loud - soft - 20.0).abs() < 1e-6, "{loud}, {soft}");
}

/// A pulse whose width moves fast keeps its highs, as they are at a rate that has room for them.
#[test]
fn a_width_that_moves_fast_keeps_the_highs() {
    let highs = |hz: u32, times: usize| {
        let rig = plain(hz)
            .with(synth::WAVE, Waveform::Pulse)
            .with(synth::SLOW_WAVE, SlowWave::Triangle)
            .with(synth::SLOW_RATE.at(0), Rate::Hertz(20.0))
            .with(synth::SLOW_TO_WIDTH.at(0), Ratio(0.48))
            .play([(0, start(1, 16.0, 1.0))]);
        let samples = SAMPLES * times;
        let sound = listen(&rig, samples + samples / 2).swap_remove(0);
        let spectrum = tones(&sound[samples / 2..]);
        [
            [2_000.0, 10_000.0],
            [10_000.0, 15_000.0],
            [15_000.0, 20_000.0],
        ]
        .map(|band: [f64; 2]| {
            let [from, to] = band.map(|hertz| bin(hertz / f64::from(hz), samples));
            0.5 * db(spectrum[from..to].iter().map(|one| one * one).sum())
        })
    };
    for (here, there) in highs(48_000, 1).into_iter().zip(highs(192_000, 4)) {
        assert!((here - there).abs() < 0.2, "{here}, {there}");
    }
}

/// Two synthesizers with the same notes differ in all that is left to chance, and in nothing else.
#[test]
fn each_synthesizer_has_its_own_chance() {
    type Make<'a> = &'a dyn Fn() -> Rig<f64>;

    let play = |rig: Rig<f64>, seed| {
        let rig = rig.seed(seed).play([(0, start(1, 45.0, 1.0))]);
        listen(&rig, 9_600).swap_remove(0)
    };
    let silent = || plain(48_000).with(synth::OSCILLATOR_LEVEL.at(0), SILENCE);
    let leads = |restarts| {
        plain(48_000)
            .with(synth::SLOW_WAVE.at(0), SlowWave::Random)
            .with(synth::SLOW_TO_LEVEL.at(0), Decibels(12.0))
            .with(synth::SLOW_RESTART.at(0), restarts)
    };
    let cases: [(_, _, Make); 6] = [
        ("phases", true, &|| {
            plain(48_000).with(synth::START_PHASE, StartPhase::Chance)
        }),
        ("noise", true, &|| {
            silent().with(synth::NOISE_LEVEL, Decibels(0.0))
        }),
        ("breath", true, &|| {
            plain(48_000).with(synth::BREATH_LEVEL, Decibels(-20.0))
        }),
        ("a random wave", true, &|| leads(false)),
        ("one for each note", true, &|| leads(true)),
        // Attacks that are fixed are the same everywhere, also those of a unison.
        ("fixed phases", false, &|| {
            plain(48_000).with(synth::UNISON_COUNT.at(0), 3_u32)
        }),
    ];
    for (what, differs, rig) in cases {
        let [one, again, other] = [5, 5, 6].map(|seed| play(rig(), seed));
        assert_eq!(one, again, "{what}");
        assert_eq!(one != other, differs, "{what}");
    }
}

/// Between any two waves an oscillator is as strong as with its own, and has no false tones, neither
/// where it stands nor on its way.
#[test]
fn one_wave_turns_into_another() {
    let hz = 48_000;
    let organ: &[f64] = &[0.6, 1.0, 0.3, 0.5, 0.0, 0.2, 0.0, 0.2];
    let reed: &[f64] = &[1.0, 0.7, -0.6, 0.5, 0.45, 0.4, 0.35, 0.3, 0.25, 0.2];
    let same: &[f64] = &[1.0; 64];
    for (which, one, other, own) in [
        (0, Waveform::Own, Waveform::Own, [organ, reed]),
        (0, Waveform::Own, Waveform::Own, [same; 2]),
        (0, Waveform::Saw, Waveform::Pulse, [organ, reed]),
        (1, Waveform::Sine, Waveform::Saw, [organ, reed]),
        (1, Waveform::Pulse, Waveform::Own, [organ, reed]),
    ] {
        let between = |position: f64, moves: f64| {
            let rig = own_waves(only(which, plain(hz)), own)
                .with(synth::WAVE.at(0), one)
                .with(synth::WAVE.at(1), other)
                .with(synth::WIDTH.at(0), Ratio(0.2))
                .with(synth::WIDTH.at(1), Ratio(0.2))
                .with(synth::WAVE_POSITION.at(which), Ratio(position))
                .with(synth::SLOW_RATE.at(0), Rate::Hertz(0.5))
                .with(synth::SLOW_TO_WAVE_POSITION.at(0), Ratio(moves));
            held(rig, hz, 330.0)
        };
        let alone = level(&between(f64::from(which), 0.0).1);
        for (position, moves) in [(0.0, 0.0), (0.25, 0.0), (0.5, 0.0), (1.0, 0.0), (0.5, 0.5)] {
            let (tone, sound) = between(position, moves);
            let case = format!("{one:?} to {other:?}, {position} and {moves}");
            for part in sound.chunks_exact(4 * 1_024) {
                let change = level(part) - alone;
                assert!(change.abs() < 0.3, "{case}: {change} dB");
            }
            let false_tones = false_tones_beyond(&sound, tone, 20);
            assert!(false_tones < -120.0, "{case}: {false_tones}");
        }
    }
}

/// It goes somewhere else with each cycle, but there is never a step or a corner.
#[test]
fn a_wandering_wave_is_smooth() {
    /// Samples for each level, of which a cycle has 100.
    const SHORT: usize = 160;

    let hz = 48_000;
    let rig = plain(hz)
        .with(synth::WAVE, Waveform::Sine)
        .with(synth::SLOW_WAVE.at(0), SlowWave::Wander)
        .with(synth::SLOW_RATE.at(0), Rate::Hertz(3.0))
        .with(synth::SLOW_TO_LEVEL.at(0), Decibels(12.0))
        .play([(0, start(1, semitones(3_000.0), 1.0))]);
    let sound = listen(&rig, 336_000).swap_remove(0);
    let levels: Vec<_> = sound[16_000..].chunks_exact(SHORT).map(level).collect();
    let ways: Vec<_> = levels.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let bends = ways.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    // From one end to the other in a cycle it is 0.18 dB for each at the steepest.
    let steepest = ways.iter().map(|way| way.abs()).fold(0.0, math::max);
    assert!(steepest < 0.19, "{steepest}");
    let sharpest = bends.fold(0.0, math::max);
    assert!(sharpest < 0.02, "{sharpest}");
    // Where it stands after each cycle.
    let places: Vec<_> = levels.chunks_exact(100).map(|cycle| cycle[0]).collect();
    let highest = places.iter().copied().fold(f64::MIN, math::max);
    let lowest = places.iter().copied().fold(f64::MAX, math::min);
    assert!((5.0..12.5).contains(&(highest - lowest)), "{places:?}");
    for (cycle, place) in levels.chunks_exact(100).zip(places.windows(2)) {
        let [low, high] = [math::min(place[0], place[1]), math::max(place[0], place[1])];
        let is_between = |level: &f64| (low - 0.1..high + 0.1).contains(level);
        assert!(cycle.iter().all(is_between), "{place:?}: {cycle:?}");
    }
    // It goes on through a level that is on its way.
    let mut passed = 0;
    for (cycle, place) in places.windows(3).enumerate() {
        let [came, goes] = [place[1] - place[0], place[2] - place[1]];
        if came * goes > 0.0 && math::min(came.abs(), goes.abs()) > 1.0 {
            let way = ways[100 * (cycle + 1)];
            assert!(way.abs() > 0.01, "it rests at {place:?}");
            passed += 1;
        }
    }
    assert!(passed > 0, "{places:?}");
}

/// It is as strong on each side at every width, and at most 3 dB softer in mono. The tone stays in the
/// middle.
#[test]
fn noise_has_a_width() {
    let play = |width: f64, tone, noise| {
        let rig = plain(48_000)
            .with(synth::OSCILLATOR_LEVEL.at(0), tone)
            .with(synth::NOISE_LEVEL, noise)
            .with(synth::NOISE_COLOUR, NoiseColour::White)
            .with(synth::NOISE_WIDTH, Ratio(width))
            .play([(0, start(1, 60.0, 1.0))]);
        listen(&rig, 2 * SAMPLES)
    };
    let loud = Decibels(0.0);
    let narrow = level(&play(0.0, SILENCE, loud)[0]);
    for (width, in_mono) in [(0.0, 0.0), (0.5, -0.69), (1.0, -3.01)] {
        let sound = play(width, SILENCE, loud);
        for side in &sound {
            let change = level(side) - narrow;
            assert!(change.abs() < 0.15, "{width}: {change}");
        }
        let pairs = sound[0].iter().zip(&sound[1]);
        let mono: Vec<_> = pairs.map(|(left, right)| 0.5 * (left + right)).collect();
        let change = level(&mono) - narrow;
        assert!((change - in_mono).abs() < 0.15, "{width}: {change}");
    }
    // What is different on both sides has no tone.
    let sound = play(1.0, loud, Decibels(-40.0));
    let pairs = || sound[0].iter().zip(&sound[1]);
    let same: Vec<_> = pairs().map(|(left, right)| left + right).collect();
    let away: Vec<_> = pairs().map(|(left, right)| left - right).collect();
    let [same, away] = [same, away].map(|sound| harmonic(&sound[SAMPLES..], 261.6, 48_000));
    assert!(away < same - 50.0, "{away} against {same}");
}

/// Breath is around the harmonics wherever they go, and as far below them as its level says.
#[test]
fn breath_surrounds_the_tone() {
    // Which oscillator is heard, its wave, its frequency at a sample rate, its level, that of the
    // breath, and the width. A wave with strong harmonics gets more.
    for (which, wave, hertz, hz, tone, loud, width) in [
        (0, Waveform::Sine, 880.0, 48_000, 0.0, -20.0, 0.0),
        (0, Waveform::Sine, 1_760.0, 192_000, 0.0, -20.0, 0.0),
        (0, Waveform::Sine, 110.0, 48_000, 0.0, -20.0, 0.0),
        (0, Waveform::Sine, 880.0, 48_000, -12.0, -40.0, 1.0),
        (0, Waveform::Own, 880.0, 48_000, 0.0, -20.0, 0.0),
        (1, Waveform::Own, 880.0, 48_000, 0.0, -20.0, 0.0),
        (1, Waveform::Pulse, 880.0, 48_000, 0.0, -20.0, 0.0),
    ] {
        let case = format!("{which}, {wave:?}, {hertz} at {hz} Hz, {tone}, {loud}, {width}");
        let play = |breath: Decibels| {
            // The other one has another pitch.
            let rig = own_waves(only(which, plain(hz)), [&[1.0, 0.0, 0.5]; 2])
                .with(synth::WAVE.at(which), wave)
                .with(synth::TUNING.at(1 - which), Semitones(7.0))
                .with(synth::OSCILLATOR_LEVEL.at(which), Decibels(tone))
                .with(synth::BREATH_LEVEL, breath)
                .with(synth::NOISE_WIDTH, Ratio(width))
                .play([(0, start(1, semitones(hertz), 1.0))]);
            listen(&rig, 20_000 + 8 * SAMPLES)
        };
        let (alone, sound) = (play(SILENCE), play(Decibels(loud)));
        for (sound, alone) in sound.iter().zip(&alone) {
            // All that breath adds, as the tone begins the same each time.
            let added = sound.iter().zip(alone).map(|(sound, tone)| sound - tone);
            let breath = &added.collect::<Vec<_>>()[20_000..][..8 * SAMPLES];
            let below = level(breath) - level(&alone[20_000..]);
            let more = match wave {
                Waveform::Sine => 0.0,
                _ => 1.7,
            };
            assert!((below - loud - more).abs() < 1.0, "{case}: {below}");

            let lines = tones(breath);
            let power = |from: f64, to: f64| {
                let [from, to] = [from, to].map(|part| bin(part / f64::from(hz), breath.len()));
                lines[from..to].iter().map(|one| one * one).sum::<f64>()
            };
            if wave == Waveform::Pulse {
                continue;
            }
            // Close to each harmonic, and closer to those of a low note.
            let reach = math::min(0.5 * hertz, 100.0);
            let near = |harmonic: f64| power(harmonic * hertz - reach, harmonic * hertz + reach);
            let [first, second, third] = [1.0, 2.0, 3.0].map(near);
            let share = (first + third) / power(0.0, 20_000.0);
            assert!(share > 0.42, "{case}: {share}");
            // A low and dark tone hides nothing far above it, where noise would be a hiss of its own.
            let hiss = power(1_000.0, 20_000.0) / power(0.0, 20_000.0);
            assert!(hertz > 200.0 || hiss < 0.003, "{case}: {hiss}");
            // Nothing where the wave has no harmonic.
            if wave == Waveform::Own {
                let apart = 0.5 * db(third / first);
                assert!((apart + 0.6).abs() < 1.0, "{case}: {apart}");
                assert!(second < 0.1 * first, "{case}: {second} of {first}");
            }
        }
        assert_eq!(sound[0] == sound[1], width == 0.0, "{case}");
    }
}

/// An oscillator that the envelope has faded out leaves the breath to the other one.
#[test]
fn breath_follows_the_oscillator_that_is_left() {
    let play = |second, breath| {
        let rig = plain(48_000)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::OSCILLATOR_LEVEL.at(1), second)
            .with(synth::TUNING.at(1), Semitones(36.0))
            .with(synth::ENVELOPE_TO_OSCILLATOR_LEVEL.at(1), Ratio(1.0))
            .with(synth::FILTER_DECAY, Seconds(0.1))
            .with(synth::FILTER_SUSTAIN, Ratio(0.0))
            .with(synth::BREATH_LEVEL, breath)
            .play([(0, start(1, 57.0, 1.0))]);
        let sound = listen(&rig, 20_000 + 8 * SAMPLES).swap_remove(0);
        sound[20_000..].to_vec()
    };
    let [faded, alone] = [Decibels(0.0), SILENCE].map(|second| {
        let (tone, sound) = (play(second, SILENCE), play(second, Decibels(-20.0)));
        let breath = sound.iter().zip(&tone).map(|(sound, tone)| sound - tone);
        level(&breath.collect::<Vec<_>>())
    });
    assert!((faded - alone).abs() < 0.1, "{faded} dB, not {alone}");
}

/// The air is there before the tone has settled.
#[test]
fn breath_is_strongest_at_the_start_of_a_note() {
    const NOTES: usize = 24;
    let every = 12_000;
    let play = |breath| {
        let notes = (0..NOTES).flat_map(|note| {
            let id = note as u64;
            [
                (note * every, start(id, 72.0, 1.0)),
                ((note + 1) * every - 1_000, end(id)),
            ]
        });
        let rig = plain(48_000)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::BREATH_LEVEL, breath)
            .play(notes);
        listen(&rig, NOTES * every).swap_remove(0)
    };
    let (alone, sound) = (play(SILENCE), play(Decibels(-20.0)));
    let breath: Vec<_> = sound
        .iter()
        .zip(&alone)
        .map(|(sound, tone)| sound - tone)
        .collect();
    let of = |samples: Range<usize>| {
        let notes = breath.chunks_exact(every);
        level(
            &notes
                .flat_map(|note| &note[samples.clone()])
                .copied()
                .collect::<Vec<_>>(),
        )
    };
    let more = of(480..1_440) - of(8_000..10_000);
    assert!((8.0..14.0).contains(&more), "{more} dB more");
}

/// A leap of the pitch is no gust, however far it goes.
#[test]
fn breath_does_not_leap_with_the_pitch() {
    const LEAPS: usize = 96;
    let every = 6_000;
    let play = |breath| {
        let notes = (0..=LEAPS).map(|note| {
            let pitch = if note % 2 == 0 { 24.0 } else { 96.0 };
            (note * every, start(note as u64, pitch, 1.0))
        });
        let rig = plain(48_000)
            .with(synth::MODE, VoiceMode::Legato)
            .with(synth::WAVE, Waveform::Sine)
            .with(synth::BREATH_LEVEL, breath)
            .play(notes);
        listen(&rig, (LEAPS + 1) * every).swap_remove(0)
    };
    let (alone, sound) = (play(SILENCE), play(Decibels(-30.0)));
    let breath: Vec<_> = sound
        .iter()
        .zip(&alone)
        .map(|(sound, tone)| sound - tone)
        .collect();
    let of = |down: usize, samples: Range<usize>| {
        // Without the first note, which begins with more.
        let notes = breath.chunks_exact(every).skip(1 + down).step_by(2);
        let parts = notes.flat_map(|note| &note[samples.clone()]);
        level(&parts.copied().collect::<Vec<_>>())
    };
    let more = [0, 1].map(|down| of(down, 0..64) - of(down, 3_000..6_000));
    assert!(more.iter().all(|more| *more < 4.0), "{more:?} dB more");
}

/// The edges of a wave are its steepest places, and breath must not make them leap far above the note.
/// A drive bends what breath has added.
#[test]
fn breath_does_not_make_peaks() {
    let peak = |rig: Rig<f64>, breath| {
        let rig = rig.with(synth::BREATH_LEVEL, breath);
        let sound = listen(&rig.play([(0, start(1, 60.0, 1.0))]), 48_000);
        db(sound[0]
            .iter()
            .fold(0.0, |peak, one| math::max(peak, one.abs())))
    };
    let pulse = || {
        plain(48_000)
            .with(synth::WAVE, Waveform::Pulse)
            .with(synth::WIDTH, Ratio(0.1))
    };
    let sine = || plain(48_000).with(synth::WAVE, Waveform::Sine);
    for (what, rig, limit) in [
        ("a saw", &(|| plain(48_000)) as &dyn Fn() -> Rig<f64>, 9.0),
        ("a thin pulse", &pulse, 9.0),
        (
            "a driven sine",
            &|| sine().with(synth::DRIVE, Decibels(24.0)),
            5.0,
        ),
    ] {
        let more = peak(rig(), Decibels(-10.0)) - peak(rig(), SILENCE);
        assert!(more < limit, "{what}: {more} dB");
    }
}

/// Also around a tone that comes from the filter.
#[test]
fn a_filter_that_rings_has_breath() {
    let play = |breath| {
        let rig = plain(48_000)
            .with(synth::OSCILLATOR_LEVEL.at(0), SILENCE)
            .with(synth::NOISE_LEVEL, Decibels(-60.0))
            .with(synth::FILTER, Filtering::Low)
            .with(synth::CUTOFF, Hertz(261.625_565))
            .with(synth::KEY_TO_CUTOFF, Ratio(0.0))
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
            .with(synth::RESONANCE, Ratio(1.0))
            .with(synth::BREATH_LEVEL, breath)
            .play([(0, start(1, 60.0, 1.0))]);
        listen(&rig, 48_000 + 4 * SAMPLES)
            .swap_remove(0)
            .split_off(48_000)
    };
    let (alone, sound) = (play(SILENCE), play(Decibels(-20.0)));
    let breath: Vec<_> = sound
        .iter()
        .zip(&alone)
        .map(|(sound, tone)| sound - tone)
        .collect();
    let below = level(&breath) - level(&alone);
    assert!((below + 20.0).abs() < 1.5, "{below}");
}

/// Between two waves, and with breath, a width may turn back at any sample of a control step. A line
/// from there may start beyond any width there is, where a wave has no loudness. The instrument
/// gives zeros in the place of what is no number.
#[test]
fn a_mix_follows_a_width_that_turns_within_a_control_step() {
    let turns = (0..40_usize).map(|turn| {
        let timbre = if turn % 2 == 0 {
            Amount::ONE
        } else {
            Amount::ZERO
        };
        (4_800 + 231 * turn, change(1, NoteChange::Timbre(timbre)))
    });
    let rig = plain(48_000)
        .with(synth::WAVE.at(0), Waveform::Pulse)
        .with(synth::WAVE.at(1), Waveform::Triangle)
        .with(synth::WAVE_POSITION.at(0), Ratio(0.5))
        .with(synth::TIMBRE_TO_WIDTH, Ratio(0.48))
        .with(synth::BREATH_LEVEL, Decibels(-20.0))
        .play(std::iter::once((0, start(1, 57.0, 1.0))).chain(turns));
    let sound = listen(&rig, 14_400).swap_remove(0);
    let holes = sound[2_400..].iter().filter(|sample| **sample == 0.0);
    assert_eq!(holes.count(), 0, "samples without sound");
}

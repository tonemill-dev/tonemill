//! Values to begin with. What a preset does not name is at its default.
//!
//! A sound is a list of values, and adding one needs no knowledge of the code. `../synthesizer.rs`
//! explains each parameter. Copy a sound that is close, and change its id, its name, its sentence
//! and its values:
//!
//! - Units take numbers with a decimal point, as in `Hertz(400.0)`, and counts take whole numbers.
//! - What can also be given in quarter notes, such as the rate of a slow oscillator, ends with
//!   `.into()`.
//! - `at(0)` means the first oscillator or slow oscillator, and `at(1)` the second one.
//! - Values that are the default are left out.
//! - C3 at full velocity has a level between -29 and -20 dB where it is loudest. `LEVEL` sets it.
//!
//! `cargo test -p tonemill-nodes --test nodes presets` checks this. It also prints the text that
//! `tests/nodes/presets.txt` has to have with the added sound.
#![expect(clippy::too_many_lines, reason = "they are lists")]

use tonemill_core::preset::Preset;
use tonemill_core::unit::{Decibels, Hertz, Octaves, QuarterNotes, Ratio, Seconds, Semitones};

use super::{
    ATTACK, BREATH_LEVEL, CUTOFF, DECAY, DRIVE, ENVELOPE_TO_CUTOFF,
    ENVELOPE_TO_FREQUENCY_MODULATION, ENVELOPE_TO_OSCILLATOR_LEVEL, ENVELOPE_TO_PITCH, FILTER,
    FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE, FILTER_SUSTAIN, FINE_TUNING, FREQUENCY_MODULATION,
    Filtering, GLIDE, GLIDE_NOTES, GLIDE_TIME, KEY_TO_CUTOFF, LEVEL, MODE, NOISE_COLOUR,
    NOISE_LEVEL, NOISE_WIDTH, OSCILLATOR_LEVEL, OWN_WAVE, PRESSURE_TO_CUTOFF, PRESSURE_TO_LEVEL,
    RELEASE, RESONANCE, RING_LEVEL, SLOPE, SLOW_FADE_IN, SLOW_RATE, SLOW_RESTART, SLOW_TO_CUTOFF,
    SLOW_TO_LEVEL, SLOW_TO_PITCH, SLOW_TO_WAVE_POSITION, SLOW_TO_WIDTH, SLOW_WAVE, START_PHASE,
    SUSTAIN, SlowWave, StartPhase, TIMBRE_TO_CUTOFF, TUNING, UNISON_COUNT, UNISON_DETUNE,
    UNISON_SPREAD, VELOCITY_TO_CUTOFF, VELOCITY_TO_LEVEL, VOICES, WAVE, WAVE_POSITION, WIDTH,
    Waveform,
};
use crate::tools::{GlideNotes, GlideTime, NoiseColour, Slope, VoiceMode};

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

/// Every sound, sorted by category.
pub(super) fn presets() -> Vec<Preset> {
    let categories = [
        basses(),
        leads(),
        pads(),
        strings_and_brass(),
        winds(),
        keys(),
        plucks_and_bells(),
        rhythms(),
        effects(),
    ];
    categories.into_iter().flatten().collect()
}

fn basses() -> Vec<Preset> {
    let bass = |id, name, text| {
        let preset = Preset::new(id, name).with_category("bass").with_text(text);
        preset.with_setting(VOICES, 4)
    };
    vec![
        bass(
            "round-bass",
            "Round bass",
            "Round and short of highs, for lines that carry a song without drawing attention.",
        )
        .with_value(MODE, VoiceMode::Legato)
        .with_value(GLIDE, Seconds(0.05))
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(1), Waveform::Sine)
        .with_value(FINE_TUNING.at(1), Semitones(0.0))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(-5.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-6.0))
        .with_value(CUTOFF, Hertz(480.0))
        .with_value(RESONANCE, Ratio(0.18))
        .with_value(KEY_TO_CUTOFF, Ratio(0.5))
        .with_value(FILTER_DECAY, Seconds(0.35))
        .with_value(FILTER_SUSTAIN, Ratio(0.35))
        .with_value(ATTACK, Seconds(0.006))
        .with_value(DECAY, Seconds(1.5))
        .with_value(SUSTAIN, Ratio(0.75))
        .with_value(RELEASE, Seconds(0.12))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0)),
        bass(
            "sub-bass",
            "Sub bass",
            "Almost only the lowest tone, to feel more than to hear, under a brighter sound.",
        )
        .with_numbers(OWN_WAVE, &[1.0, 0.25, 0.08, 0.02])
        .with_value(MODE, VoiceMode::Legato)
        .with_value(GLIDE, Seconds(0.03))
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(900.0))
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(KEY_TO_CUTOFF, Ratio(1.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.02))
        .with_value(SUSTAIN, Ratio(0.9))
        .with_value(RELEASE, Seconds(0.15))
        .with_value(VELOCITY_TO_LEVEL, Decibels(8.0))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(0.5)),
        bass(
            "reedy-bass",
            "Reedy bass",
            "Warm and nasal, and its colour keeps moving, for held notes under sparse chords.",
        )
        .with_value(WAVE.at(0), Waveform::Pulse)
        .with_value(WIDTH.at(0), Ratio(0.3))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(700.0))
        .with_value(RESONANCE, Ratio(0.25))
        .with_value(DRIVE, Decibels(6.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.9))
        .with_value(FILTER_DECAY, Seconds(1.0))
        .with_value(FILTER_SUSTAIN, Ratio(0.2))
        .with_value(ATTACK, Seconds(0.02))
        .with_value(DECAY, Seconds(2.2))
        .with_value(SUSTAIN, Ratio(0.85))
        .with_value(SLOW_RATE.at(0), Hertz(0.13).into())
        .with_value(SLOW_TO_WIDTH.at(0), Ratio(0.15))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0)),
        bass(
            "rubber-bass",
            "Rubber bass",
            "Short and springy, for lines that bounce between the strokes of the drums.",
        )
        .with_numbers(
            OWN_WAVE,
            &[
                1.0, 0.62, 0.45, 0.32, 0.25, 0.2, 0.16, 0.13, 0.1, 0.08, 0.06, 0.05, 0.04, 0.03,
                0.02, 0.02,
            ],
        )
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(2.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(380.0))
        .with_value(RESONANCE, Ratio(0.55))
        .with_value(FILTER_ATTACK, Seconds(0.012))
        .with_value(FILTER_DECAY, Seconds(0.28))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.004))
        .with_value(DECAY, Seconds(0.8))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.12))
        .with_value(VELOCITY_TO_LEVEL, Decibels(14.0))
        .with_value(LEVEL, Decibels(2.0)),
        bass(
            "muted-bass",
            "Muted bass",
            "A short and dull thump with a pitch, for tight rhythms.",
        )
        .with_numbers(OWN_WAVE, &[1.0, 0.9, 0.5, 0.25, 0.1])
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(3.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(350.0))
        .with_value(RESONANCE, Ratio(0.05))
        .with_value(FILTER_ATTACK, Seconds(0.001))
        .with_value(FILTER_DECAY, Seconds(0.09))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.002))
        .with_value(DECAY, Seconds(0.45))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.08))
        .with_value(VELOCITY_TO_LEVEL, Decibels(14.0))
        .with_value(LEVEL, Decibels(2.0)),
        bass(
            "woody-bass",
            "Woody bass",
            "Woody and round with a light knock at the start, and it fades while a key is held, \
             for walking lines.",
        )
        .with_numbers(OWN_WAVE, &[1.0, 1.4, 0.35, 0.15, 0.0, 0.2, 0.1, 0.1])
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(2.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-1.0))
        // The knock of a finger.
        .with_value(WAVE.at(1), Waveform::Triangle)
        .with_value(TUNING.at(1), Semitones(24.0))
        .with_value(ENVELOPE_TO_OSCILLATOR_LEVEL.at(1), Ratio(1.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(420.0))
        .with_value(RESONANCE, Ratio(0.3))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(2.2))
        .with_value(FILTER_DECAY, Seconds(0.12))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.008))
        .with_value(DECAY, Seconds(2.4))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.2))
        .with_value(VELOCITY_TO_LEVEL, Decibels(16.0))
        .with_value(LEVEL, Decibels(-1.0)),
        bass(
            "hollow-bass",
            "Hollow bass",
            "Hollow and soft without an edge, for long ground notes.",
        )
        .with_numbers(OWN_WAVE, &[1.0, 0.0, 0.45, 0.0, 0.06, 0.0, 0.03])
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(700.0))
        .with_value(RESONANCE, Ratio(0.1))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.4))
        .with_value(ATTACK, Seconds(0.09))
        .with_value(SUSTAIN, Ratio(0.85))
        .with_value(RELEASE, Seconds(0.6))
        .with_value(SLOW_RATE.at(0), Hertz(0.11).into())
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(0.5))
        .with_value(VELOCITY_TO_LEVEL, Decibels(10.0)),
        bass(
            "squelching-bass",
            "Squelching bass",
            "A narrow peak that closes with each note and slides where notes overlap, for \
             repeated patterns.",
        )
        .with_value(MODE, VoiceMode::Mono)
        .with_value(GLIDE, Seconds(0.06))
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(280.0))
        .with_value(RESONANCE, Ratio(0.82))
        .with_value(DRIVE, Decibels(9.0))
        .with_value(KEY_TO_CUTOFF, Ratio(0.3))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(3.4))
        .with_value(FILTER_ATTACK, Seconds(0.002))
        .with_value(FILTER_DECAY, Seconds(0.22))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.002))
        .with_value(DECAY, Seconds(0.7))
        .with_value(SUSTAIN, Ratio(0.5))
        .with_value(RELEASE, Seconds(0.05))
        .with_value(VELOCITY_TO_LEVEL, Decibels(6.0))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(2.0)),
        bass(
            "growling-bass",
            "Growling bass",
            "Two saws that beat against each other and are driven hard, for dark and heavy music.",
        )
        .with_value(MODE, VoiceMode::Mono)
        .with_value(FINE_TUNING.at(0), Semitones(-0.13))
        .with_value(FINE_TUNING.at(1), Semitones(0.13))
        .with_value(CUTOFF, Hertz(850.0))
        .with_value(RESONANCE, Ratio(0.3))
        .with_value(DRIVE, Decibels(14.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.01))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.12))
        .with_value(SLOW_RATE.at(0), Hertz(0.21).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Triangle)
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(0.8))
        .with_value(VELOCITY_TO_LEVEL, Decibels(8.0))
        .with_value(LEVEL, Decibels(-3.0)),
    ]
}

fn leads() -> Vec<Preset> {
    let lead = |id, name, text| Preset::new(id, name).with_category("lead").with_text(text);
    vec![
        lead(
            "singing-lead",
            "Singing lead",
            "Soft with a light vibrato that comes in late, sliding between notes that overlap, \
             for calm melodies.",
        )
        .with_setting(VOICES, 4)
        .with_value(MODE, VoiceMode::Legato)
        .with_value(GLIDE, Seconds(0.07))
        .with_value(WAVE.at(0), Waveform::Triangle)
        .with_value(WAVE.at(1), Waveform::Pulse)
        .with_value(WIDTH.at(1), Ratio(0.35))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-13.0))
        .with_value(CUTOFF, Hertz(2_400.0))
        .with_value(RESONANCE, Ratio(0.1))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.8))
        .with_value(FILTER_ATTACK, Seconds(0.08))
        .with_value(ATTACK, Seconds(0.03))
        .with_value(DECAY, Seconds(1.0))
        .with_value(SUSTAIN, Ratio(0.8))
        .with_value(RELEASE, Seconds(0.25))
        .with_value(SLOW_RATE.at(0), Hertz(5.1).into())
        .with_value(SLOW_TO_PITCH.at(0), Semitones(0.16))
        .with_value(SLOW_FADE_IN.at(0), Seconds(1.0))
        .with_value(SLOW_TO_WIDTH.at(1), Ratio(0.12))
        .with_value(VELOCITY_TO_LEVEL, Decibels(14.0))
        .with_value(FINE_TUNING.at(1), Semitones(0.0)),
        lead(
            "gliding-reed",
            "Gliding reed",
            "Hollow and a little nasal, and it slides to every note, for melodies that stand \
             apart.",
        )
        .with_setting(VOICES, 4)
        .with_value(MODE, VoiceMode::Legato)
        .with_value(GLIDE, Seconds(0.12))
        .with_value(GLIDE_NOTES, GlideNotes::All)
        .with_value(WAVE.at(0), Waveform::Pulse)
        .with_value(WIDTH.at(0), Ratio(0.46))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(1_600.0))
        .with_value(RESONANCE, Ratio(0.15))
        .with_value(DRIVE, Decibels(4.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.06))
        .with_value(DECAY, Seconds(2.0))
        .with_value(SUSTAIN, Ratio(0.8))
        .with_value(SLOW_RATE.at(1), Hertz(0.15).into())
        .with_value(SLOW_TO_WIDTH.at(1), Ratio(0.04)),
        lead(
            "broad-saws",
            "Broad saws",
            "Many bright saws spread wide, for melodies and chords that should fill the room.",
        )
        .with_value(UNISON_COUNT.at(0), 7)
        .with_value(UNISON_COUNT.at(1), 5)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.24))
        .with_value(UNISON_DETUNE.at(1), Semitones(0.16))
        .with_value(UNISON_SPREAD.at(0), Ratio(0.9))
        .with_value(TUNING.at(1), Semitones(12.0))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(-6.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-14.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(5_500.0))
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.5))
        .with_value(SUSTAIN, Ratio(0.85))
        .with_value(RELEASE, Seconds(0.35))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0))
        .with_value(LEVEL, Decibels(-2.0)),
        lead(
            "distorted-lead",
            "Distorted lead",
            "Driven far, dense and rough, and longer steps take longer slides, for solos.",
        )
        .with_setting(VOICES, 4)
        .with_value(MODE, VoiceMode::Mono)
        .with_value(GLIDE, Seconds(0.35))
        .with_value(GLIDE_TIME, GlideTime::Octave)
        .with_value(GLIDE_NOTES, GlideNotes::All)
        .with_value(WAVE.at(1), Waveform::Pulse)
        .with_value(TUNING.at(1), Semitones(-12.0))
        .with_value(CUTOFF, Hertz(2_600.0))
        .with_value(RESONANCE, Ratio(0.4))
        .with_value(DRIVE, Decibels(22.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.8))
        .with_value(SUSTAIN, Ratio(0.95))
        .with_value(RELEASE, Seconds(0.15))
        .with_value(SLOW_RATE.at(0), Hertz(5.6).into())
        .with_value(SLOW_TO_PITCH.at(0), Semitones(0.2))
        .with_value(SLOW_FADE_IN.at(0), Seconds(0.9))
        .with_value(VELOCITY_TO_LEVEL, Decibels(8.0))
        .with_value(LEVEL, Decibels(-4.5))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-10.0)),
        lead(
            "whistling-filter",
            "Whistling filter",
            "The pure tone of the filter itself with a little breath and a vibrato that comes in \
             late, for high and lonely melodies.",
        )
        .with_setting(VOICES, 4)
        .with_value(MODE, VoiceMode::Legato)
        .with_value(GLIDE, Seconds(0.08))
        .with_value(OSCILLATOR_LEVEL.at(0), SILENCE)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        // Enough to start the filter. More noise beats with its tone, and tears holes into high notes.
        .with_value(NOISE_LEVEL, Decibels(-20.0))
        // The filter plays the notes: it lies at C4 there, follows the keys fully, and nothing else
        // may move it far.
        .with_value(CUTOFF, Hertz(261.63))
        .with_value(KEY_TO_CUTOFF, Ratio(1.0))
        .with_value(RESONANCE, Ratio(1.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(0.0))
        .with_value(PRESSURE_TO_CUTOFF, Octaves(0.0))
        .with_value(TIMBRE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.05))
        .with_value(SUSTAIN, Ratio(0.8))
        .with_value(RELEASE, Seconds(0.2))
        .with_value(SLOW_RATE.at(0), Hertz(4.8).into())
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(0.018))
        .with_value(SLOW_FADE_IN.at(0), Seconds(1.0))
        .with_value(BREATH_LEVEL, Decibels(-30.0))
        .with_value(VELOCITY_TO_LEVEL, Decibels(14.0))
        .with_value(NOISE_COLOUR, NoiseColour::White),
    ]
}

fn pads() -> Vec<Preset> {
    let pad = |id, name, text| Preset::new(id, name).with_category("pad").with_text(text);
    vec![
        pad(
            "warm-pad",
            "Warm pad",
            "Many saws behind a dark filter that opens slowly, for chords that carry a whole song.",
        )
        .with_setting(VOICES, 12)
        .with_value(UNISON_COUNT.at(0), 5)
        .with_value(UNISON_COUNT.at(1), 4)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.11))
        .with_value(UNISON_DETUNE.at(1), Semitones(0.08))
        .with_value(UNISON_SPREAD.at(0), Ratio(0.8))
        .with_value(UNISON_SPREAD.at(1), Ratio(0.5))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(-9.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-13.0))
        .with_value(TUNING.at(1), Semitones(12.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(450.0))
        .with_value(RESONANCE, Ratio(0.05))
        .with_value(KEY_TO_CUTOFF, Ratio(0.5))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.8))
        .with_value(FILTER_ATTACK, Seconds(2.5))
        .with_value(FILTER_DECAY, Seconds(4.0))
        .with_value(FILTER_SUSTAIN, Ratio(0.85))
        .with_value(FILTER_RELEASE, Seconds(2.5))
        .with_value(ATTACK, Seconds(1.0))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(2.2))
        .with_value(SLOW_RATE.at(0), Hertz(0.31).into())
        .with_value(SLOW_TO_PITCH.at(0), Semitones(0.03))
        .with_value(SLOW_RATE.at(1), Hertz(0.11).into())
        .with_value(SLOW_TO_CUTOFF.at(1), Octaves(0.5))
        .with_value(LEVEL, Decibels(3.0)),
        pad(
            "drifting-pulse",
            "Drifting pulse",
            "The overtones of each note come and go one after the other, for long and still \
             chords.",
        )
        .with_value(WAVE.at(0), Waveform::Pulse)
        .with_value(WAVE.at(1), Waveform::Pulse)
        .with_value(WIDTH.at(0), Ratio(0.3))
        .with_value(WIDTH.at(1), Ratio(0.36))
        .with_value(CUTOFF, Hertz(1_500.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.05))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(1.2))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(2.5))
        .with_value(SLOW_RATE.at(0), Hertz(0.17).into())
        .with_value(SLOW_TO_WIDTH.at(0), Ratio(0.12))
        .with_value(SLOW_RATE.at(1), Hertz(0.07).into())
        .with_value(SLOW_TO_WIDTH.at(1), Ratio(0.1))
        .with_value(LEVEL, Decibels(-3.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-12.0)),
        pad(
            "bowed-metal",
            "Bowed metal",
            "Swells slowly with few and widely spaced overtones, cool and glassy, for open chords.",
        )
        .with_numbers(
            OWN_WAVE,
            &[
                1.0, 0.22, 0.1, 0.5, 0.0, 0.0, 0.0, 0.16, 0.0, 0.08, 0.0, 0.0, 0.0, 0.0, 0.0, 0.04,
            ],
        )
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(WAVE.at(1), Waveform::Own)
        .with_value(UNISON_COUNT.at(0), 3)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.05))
        .with_value(UNISON_SPREAD.at(0), Ratio(1.0))
        .with_value(CUTOFF, Hertz(3_500.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(1.8))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(3.5))
        .with_value(SLOW_RATE.at(1), Hertz(0.09).into())
        .with_value(SLOW_TO_CUTOFF.at(1), Octaves(1.0))
        .with_value(LEVEL, Decibels(-6.0)),
        pad(
            "hollow-wood",
            "Hollow wood",
            "Hollow, plain and calm, for chords that leave room for a voice.",
        )
        .with_numbers(
            OWN_WAVE,
            &[1.0, 0.0, 0.6, 0.0, 0.06, 0.0, 0.22, 0.0, 0.12, 0.0, 0.06],
        )
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(WAVE.at(1), Waveform::Own)
        .with_value(CUTOFF, Hertz(1_050.0))
        .with_value(RESONANCE, Ratio(0.05))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.8))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(1.5))
        .with_value(SLOW_RATE.at(1), Hertz(0.12).into())
        .with_value(SLOW_TO_CUTOFF.at(1), Octaves(0.4))
        .with_value(LEVEL, Decibels(-4.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-14.0)),
        pad(
            "thin-air",
            "Thin air",
            "Saws without their bass, light and wide, for chords that float above a full mix.",
        )
        .with_value(UNISON_COUNT.at(0), 7)
        .with_value(UNISON_COUNT.at(1), 7)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.14))
        .with_value(UNISON_DETUNE.at(1), Semitones(0.1))
        .with_value(UNISON_SPREAD.at(0), Ratio(1.0))
        .with_value(TUNING.at(1), Semitones(12.0))
        .with_value(FILTER, Filtering::High)
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(1_100.0))
        .with_value(RESONANCE, Ratio(0.05))
        // The filter goes down while the note swells, which lets the body in late.
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(-1.0))
        .with_value(FILTER_ATTACK, Seconds(3.0))
        .with_value(FILTER_SUSTAIN, Ratio(1.0))
        .with_value(FILTER_RELEASE, Seconds(3.0))
        .with_value(ATTACK, Seconds(0.9))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(1.8))
        .with_value(LEVEL, Decibels(-4.0)),
        pad(
            "wandering-vowels",
            "Wandering vowels",
            "A narrow band moves up and down as if a mouth opened and closed, for restless chords.",
        )
        .with_value(UNISON_COUNT.at(0), 3)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.1))
        .with_value(FILTER, Filtering::Band)
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(700.0))
        .with_value(RESONANCE, Ratio(0.55))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.5))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(1.2))
        .with_value(SLOW_RATE.at(0), Hertz(0.23).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Triangle)
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(1.0))
        .with_value(SLOW_RATE.at(1), Hertz(0.61).into())
        .with_value(SLOW_TO_CUTOFF.at(1), Octaves(0.3))
        .with_value(LEVEL, Decibels(-8.5)),
        pad(
            "open-fifth",
            "Open fifth",
            "One key holds a ground note with its fifth, dark and slowly moving, for endless \
             notes.",
        )
        .with_value(TUNING.at(1), Semitones(7.0))
        .with_value(FINE_TUNING.at(1), Semitones(0.02))
        .with_value(UNISON_COUNT.at(0), 3)
        .with_value(UNISON_COUNT.at(1), 2)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.04))
        .with_value(UNISON_DETUNE.at(1), Semitones(0.05))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-8.0))
        .with_value(CUTOFF, Hertz(420.0))
        .with_value(RESONANCE, Ratio(0.35))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(3.0))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(5.0))
        .with_value(SLOW_RATE.at(0), Hertz(0.05).into())
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(1.2))
        .with_value(SLOW_RATE.at(1), Hertz(0.13).into())
        .with_value(SLOW_TO_CUTOFF.at(1), Octaves(0.4))
        .with_value(LEVEL, Decibels(-1.0)),
    ]
}

fn strings_and_brass() -> Vec<Preset> {
    let ensemble = |id, name, text| {
        Preset::new(id, name)
            .with_category("strings and brass")
            .with_text(text)
    };
    vec![
        ensemble(
            "synth-strings",
            "Synth strings",
            "Synthetic strings, silky and wide with a gentle vibrato that comes in late, for \
             chords and long lines.",
        )
        .with_value(UNISON_COUNT.at(0), 9)
        .with_value(UNISON_COUNT.at(1), 5)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.16))
        .with_value(UNISON_DETUNE.at(1), Semitones(0.1))
        .with_value(UNISON_SPREAD.at(0), Ratio(0.85))
        .with_value(TUNING.at(1), Semitones(12.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-12.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(1_900.0))
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.6))
        .with_value(FILTER_ATTACK, Seconds(0.4))
        .with_value(FILTER_SUSTAIN, Ratio(0.8))
        .with_value(ATTACK, Seconds(0.28))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.7))
        .with_value(SLOW_RATE.at(0), Hertz(5.3).into())
        .with_value(SLOW_TO_PITCH.at(0), Semitones(0.08))
        .with_value(SLOW_FADE_IN.at(0), Seconds(1.2))
        .with_value(LEVEL, Decibels(-2.5)),
        ensemble(
            "synth-brass",
            "Synth brass",
            "Synthetic brass that blares when played hard and stays dark when played softly, for \
             chords.",
        )
        .with_value(FINE_TUNING.at(1), Semitones(0.06))
        .with_value(CUTOFF, Hertz(700.0))
        .with_value(RESONANCE, Ratio(0.15))
        .with_value(KEY_TO_CUTOFF, Ratio(0.6))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(2.6))
        .with_value(FILTER_ATTACK, Seconds(0.07))
        .with_value(FILTER_DECAY, Seconds(0.5))
        .with_value(FILTER_SUSTAIN, Ratio(0.55))
        .with_value(FILTER_RELEASE, Seconds(0.15))
        .with_value(ATTACK, Seconds(0.045))
        .with_value(SUSTAIN, Ratio(0.85))
        .with_value(RELEASE, Seconds(0.18))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(3.0))
        .with_value(PRESSURE_TO_LEVEL, Decibels(9.0))
        .with_value(PRESSURE_TO_CUTOFF, Octaves(2.0))
        .with_value(LEVEL, Decibels(-3.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-6.0)),
        ensemble(
            "distant-horns",
            "Distant horns",
            "Dark synthetic horns that open over some seconds, for chords that lead somewhere.",
        )
        .with_numbers(OWN_WAVE, &[0.8, 1.0, 0.45, 0.4, 0.25, 0.12, 0.05])
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(WAVE.at(1), Waveform::Own)
        .with_value(UNISON_COUNT.at(0), 2)
        .with_value(UNISON_DETUNE.at(0), Semitones(0.05))
        .with_value(CUTOFF, Hertz(300.0))
        .with_value(RESONANCE, Ratio(0.15))
        .with_value(KEY_TO_CUTOFF, Ratio(0.6))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(2.4))
        .with_value(FILTER_ATTACK, Seconds(5.0))
        .with_value(FILTER_DECAY, Seconds(6.0))
        .with_value(FILTER_SUSTAIN, Ratio(0.7))
        .with_value(FILTER_RELEASE, Seconds(3.0))
        .with_value(ATTACK, Seconds(1.4))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(2.0))
        .with_value(LEVEL, Decibels(-3.0)),
    ]
}

fn winds() -> Vec<Preset> {
    // The colour of each note wanders between two waves.
    let wind = |id, name, text, dark: &[f64], bright: &[f64]| {
        Preset::new(id, name)
            .with_category("winds")
            .with_text(text)
            .with_numbers(OWN_WAVE.at(0), dark)
            .with_numbers(OWN_WAVE.at(1), bright)
            .with_value(WAVE.at(0), Waveform::Own)
            .with_value(WAVE.at(1), Waveform::Own)
            .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
            .with_value(SLOPE, Slope::Db12)
            .with_value(RESONANCE, Ratio(0.0))
            .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
            .with_value(SUSTAIN, Ratio(1.0))
            .with_value(SLOW_WAVE.at(0), SlowWave::Wander)
            .with_value(SLOW_RATE.at(0), Hertz(0.5).into())
            .with_value(SLOW_RESTART.at(0), true)
            .with_value(VELOCITY_TO_LEVEL, Decibels(12.0))
    };
    vec![
        wind(
            "clear-flute",
            "Clear flute",
            "A synthetic flute, light and with a little breath in the tone, for calm melodies.",
            &[1.0, 0.24, 0.14, 0.08, 0.02, 0.012, 0.006],
            &[1.0, 0.5, 0.36, 0.28, 0.1, 0.09, 0.045, 0.035, 0.015, 0.012],
        )
        .with_value(WAVE_POSITION.at(0), Ratio(0.5))
        .with_value(SLOW_TO_WAVE_POSITION.at(0), Ratio(0.4))
        .with_value(BREATH_LEVEL, Decibels(-32.5))
        .with_value(NOISE_WIDTH, Ratio(0.5))
        .with_value(CUTOFF, Hertz(7_000.0))
        .with_value(ATTACK, Seconds(0.07))
        .with_value(RELEASE, Seconds(0.25))
        .with_value(SLOW_RATE.at(1), Hertz(4.8).into())
        .with_value(SLOW_RESTART.at(1), true)
        .with_value(SLOW_TO_PITCH.at(1), Semitones(0.12))
        .with_value(SLOW_TO_LEVEL.at(1), Decibels(1.5)),
        wind(
            "dark-flute",
            "Dark flute",
            "A synthetic flute, round and with few highs, for lines that stay behind a voice.",
            &[1.0, 0.2, 0.1, 0.05],
            &[1.0, 0.5, 0.32, 0.25, 0.05, 0.04],
        )
        .with_value(WAVE_POSITION.at(0), Ratio(0.5))
        .with_value(SLOW_TO_WAVE_POSITION.at(0), Ratio(0.4))
        .with_value(BREATH_LEVEL, Decibels(-32.5))
        .with_value(NOISE_WIDTH, Ratio(0.5))
        .with_value(CUTOFF, Hertz(2_500.0))
        .with_value(ATTACK, Seconds(0.09))
        .with_value(RELEASE, Seconds(0.25))
        .with_value(SLOW_RATE.at(1), Hertz(4.8).into())
        .with_value(SLOW_RESTART.at(1), true)
        .with_value(SLOW_TO_PITCH.at(1), Semitones(0.12))
        .with_value(SLOW_TO_LEVEL.at(1), Decibels(1.5)),
        wind(
            "airy-flute",
            "Airy flute",
            "A synthetic flute with plenty of breath in the tone and air around it, for slow and \
             sparse notes.",
            &[1.0, 0.24, 0.14, 0.08, 0.02, 0.012, 0.006],
            &[1.0, 0.5, 0.36, 0.28, 0.1, 0.09, 0.045, 0.035, 0.015, 0.012],
        )
        .with_value(WAVE_POSITION.at(0), Ratio(0.5))
        .with_value(SLOW_TO_WAVE_POSITION.at(0), Ratio(0.4))
        // Breath moves all harmonics together, which sounds grainy when it is strong. Hiss does the rest.
        .with_value(BREATH_LEVEL, Decibels(-30.0))
        .with_value(NOISE_LEVEL, Decibels(-36.0))
        .with_value(NOISE_COLOUR, NoiseColour::White)
        .with_value(NOISE_WIDTH, Ratio(0.5))
        .with_value(CUTOFF, Hertz(7_000.0))
        .with_value(ATTACK, Seconds(0.07))
        .with_value(RELEASE, Seconds(0.25))
        .with_value(SLOW_RATE.at(1), Hertz(4.8).into())
        .with_value(SLOW_RESTART.at(1), true)
        .with_value(SLOW_TO_PITCH.at(1), Semitones(0.12))
        .with_value(SLOW_TO_LEVEL.at(1), Decibels(1.5)),
        wind(
            "blown-bottle",
            "Blown bottle",
            "Hollow and soft with breath around it, as if blown across a bottle, for low and slow \
             notes.",
            &[1.0, 0.02, 0.12, 0.05],
            &[1.0, 0.06, 0.4, 0.25],
        )
        .with_value(WAVE_POSITION.at(0), Ratio(0.5))
        .with_value(SLOW_TO_WAVE_POSITION.at(0), Ratio(0.5))
        .with_value(BREATH_LEVEL, Decibels(-25.0))
        .with_value(NOISE_WIDTH, Ratio(0.6))
        .with_value(CUTOFF, Hertz(1_200.0))
        .with_value(ATTACK, Seconds(0.25))
        .with_value(RELEASE, Seconds(0.5))
        .with_value(LEVEL, Decibels(-1.5)),
    ]
}

fn keys() -> Vec<Preset> {
    let keys = |id, name, text| Preset::new(id, name).with_category("keys").with_text(text);
    vec![
        keys(
            "simple-organ",
            "Simple organ",
            "Nine sines for each key, as steady as an organ and swaying slightly, for chords that \
             hold.",
        )
        .with_setting(VOICES, 12)
        // The harmonics of a pipe an octave below the key: that one, the key itself, the fifth above,
        // and so on.
        .with_numbers(
            OWN_WAVE,
            &[
                0.6, 1.0, 0.3, 0.5, 0.0, 0.2, 0.0, 0.2, 0.0, 0.06, 0.0, 0.06, 0.0, 0.0, 0.0, 0.08,
            ],
        )
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(WAVE.at(1), Waveform::Own)
        .with_value(TUNING.at(0), Semitones(-12.0))
        .with_value(TUNING.at(1), Semitones(-12.0))
        .with_value(FINE_TUNING.at(1), Semitones(0.04))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-12.0))
        .with_value(CUTOFF, Hertz(5_000.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.012))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.09))
        .with_value(SLOW_RATE.at(0), Hertz(0.85).into())
        .with_value(SLOW_TO_PITCH.at(0), Semitones(0.05))
        .with_value(SLOW_TO_LEVEL.at(0), Decibels(1.5))
        .with_value(VELOCITY_TO_LEVEL, Decibels(10.0))
        .with_value(LEVEL, Decibels(-2.0)),
        keys(
            "nasal-keys",
            "Nasal keys",
            "Thin, nasal and percussive, for busy rhythms that should cut through.",
        )
        .with_value(WAVE.at(0), Waveform::Pulse)
        .with_value(WIDTH.at(0), Ratio(0.13))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(3.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(1_300.0))
        .with_value(RESONANCE, Ratio(0.4))
        .with_value(KEY_TO_CUTOFF, Ratio(0.7))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(1.8))
        .with_value(FILTER_ATTACK, Seconds(0.001))
        .with_value(FILTER_DECAY, Seconds(0.35))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.001))
        .with_value(DECAY, Seconds(1.0))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.05))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(2.0))
        .with_value(LEVEL, Decibels(-1.0)),
        keys(
            "tremolo-keys",
            "Tremolo keys",
            "Bright at the stroke, then soft and round with a steady tremolo, for slow and sparse \
             chords.",
        )
        .with_value(WAVE.at(0), Waveform::Sine)
        .with_value(WAVE.at(1), Waveform::Sine)
        .with_value(FINE_TUNING.at(1), Semitones(0.0))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(0.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(FREQUENCY_MODULATION, Ratio(0.25))
        .with_value(ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(0.9))
        .with_value(CUTOFF, Hertz(1_000.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(FILTER_ATTACK, Seconds(0.001))
        .with_value(FILTER_DECAY, Seconds(1.0))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.003))
        .with_value(DECAY, Seconds(2.8))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.25))
        .with_value(SLOW_RATE.at(0), Hertz(5.4).into())
        .with_value(SLOW_TO_LEVEL.at(0), Decibels(7.0))
        .with_value(VELOCITY_TO_CUTOFF, Octaves(2.0))
        .with_value(LEVEL, Decibels(3.0))
        .with_value(START_PHASE, StartPhase::Fixed),
        keys(
            "chord-stab",
            "Chord stab",
            "Wide, and gone at once, for short chords on the offbeat, also with a delay after it.",
        )
        // It is over too soon for the copies to drift, so chance would make some notes louder.
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(UNISON_COUNT.at(0), 3)
        .with_value(UNISON_COUNT.at(1), 3)
        .with_value(WAVE.at(1), Waveform::Pulse)
        .with_value(CUTOFF, Hertz(650.0))
        .with_value(RESONANCE, Ratio(0.15))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(2.8))
        .with_value(FILTER_ATTACK, Seconds(0.002))
        .with_value(FILTER_DECAY, Seconds(0.25))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.006))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.15))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0))
        .with_value(LEVEL, Decibels(-1.5)),
    ]
}

fn plucks_and_bells() -> Vec<Preset> {
    let struck = |id, name, text| {
        Preset::new(id, name)
            .with_category("plucks and bells")
            .with_text(text)
    };
    vec![
        struck(
            "slow-pluck",
            "Slow pluck",
            "Soft, and each note takes a moment to speak, for sparse figures.",
        )
        .with_numbers(
            OWN_WAVE,
            &[1.0, 0.7, 0.5, 0.4, 0.3, 0.25, 0.15, 0.12, 0.1, 0.06],
        )
        .with_value(WAVE.at(0), Waveform::Own)
        .with_value(WAVE.at(1), Waveform::Own)
        .with_value(FINE_TUNING.at(1), Semitones(0.03))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-15.0))
        .with_value(CUTOFF, Hertz(500.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(KEY_TO_CUTOFF, Ratio(0.6))
        .with_value(FILTER_DECAY, Seconds(1.2))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.05))
        .with_value(DECAY, Seconds(3.5))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(1.5))
        .with_value(LEVEL, Decibels(4.5)),
        struck(
            "crisp-pluck",
            "Crisp pluck",
            "Bright at the start and dark at once, for fast figures, also with a delay after it.",
        )
        .with_value(FINE_TUNING.at(1), Semitones(0.05))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-6.0))
        .with_value(TUNING.at(1), Semitones(12.0))
        .with_value(CUTOFF, Hertz(320.0))
        .with_value(RESONANCE, Ratio(0.25))
        .with_value(KEY_TO_CUTOFF, Ratio(0.7))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(4.5))
        .with_value(FILTER_ATTACK, Seconds(0.001))
        .with_value(FILTER_DECAY, Seconds(0.22))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(FILTER_RELEASE, Seconds(0.2))
        .with_value(ATTACK, Seconds(0.001))
        .with_value(DECAY, Seconds(0.9))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.35))
        .with_value(VELOCITY_TO_LEVEL, Decibels(14.0))
        .with_value(LEVEL, Decibels(1.5)),
        struck(
            "metal-chime",
            "Metal chime",
            "Bare and metallic with a pitch that is blurred, for single accents.",
        )
        .with_value(WAVE.at(0), Waveform::Sine)
        .with_value(WAVE.at(1), Waveform::Sine)
        .with_value(TUNING.at(1), Semitones(19.0))
        .with_value(FINE_TUNING.at(1), Semitones(0.62))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(-10.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(RING_LEVEL, Decibels(0.0))
        .with_value(ATTACK, Seconds(0.001))
        .with_value(DECAY, Seconds(2.6))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(1.6))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(6_000.0))
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(KEY_TO_CUTOFF, Ratio(0.0))
        .with_value(LEVEL, Decibels(2.0)),
        struck(
            "struck-glass",
            "Struck glass",
            "A clear synthetic bell whose overtones fade first, for slow melodies above a pad.",
        )
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Sine)
        .with_value(WAVE.at(1), Waveform::Sine)
        .with_value(TUNING.at(1), Semitones(21.0))
        .with_value(FINE_TUNING.at(1), Semitones(0.7))
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(0.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(FREQUENCY_MODULATION, Ratio(0.1))
        .with_value(ENVELOPE_TO_FREQUENCY_MODULATION, Ratio(1.9))
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(1_200.0))
        .with_value(RESONANCE, Ratio(0.0))
        .with_value(KEY_TO_CUTOFF, Ratio(1.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(2.5))
        .with_value(FILTER_ATTACK, Seconds(0.001))
        .with_value(FILTER_DECAY, Seconds(3.0))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(FILTER_RELEASE, Seconds(1.6))
        .with_value(ATTACK, Seconds(0.002))
        .with_value(DECAY, Seconds(3.5))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(2.0)),
    ]
}

fn rhythms() -> Vec<Preset> {
    let rhythm = |id, name, text| {
        Preset::new(id, name)
            .with_category("rhythm")
            .with_text(text)
    };
    vec![
        rhythm(
            "pulsing-chords",
            "Pulsing chords",
            "Opens on every eighth and falls back, in time with the music, for held chords.",
        )
        .with_value(UNISON_COUNT.at(0), 3)
        .with_value(CUTOFF, Hertz(350.0))
        .with_value(RESONANCE, Ratio(0.3))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ATTACK, Seconds(0.02))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(SLOW_RATE.at(0), QuarterNotes(0.5).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Fall)
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(2.2))
        .with_value(LEVEL, Decibels(-3.0)),
        rhythm(
            "chopped-chords",
            "Chopped chords",
            "Cut into even sixteenths that follow the tempo, for held chords in fast music.",
        )
        .with_value(UNISON_COUNT.at(0), 5)
        .with_value(UNISON_COUNT.at(1), 3)
        .with_value(CUTOFF, Hertz(3_200.0))
        .with_value(SLOPE, Slope::Db12)
        .with_value(RESONANCE, Ratio(0.1))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.15))
        .with_value(SLOW_RATE.at(0), QuarterNotes(0.25).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Square)
        .with_value(SLOW_TO_LEVEL.at(0), Decibels(40.0))
        .with_value(LEVEL, Decibels(-1.0)),
        rhythm(
            "random-steps",
            "Random steps",
            "Its colour jumps by chance on every sixteenth, for one long held note.",
        )
        .with_value(WAVE.at(1), Waveform::Pulse)
        .with_value(TUNING.at(1), Semitones(-12.0))
        .with_value(CUTOFF, Hertz(900.0))
        .with_value(RESONANCE, Ratio(0.7))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.2))
        .with_value(SLOW_RATE.at(0), QuarterNotes(0.25).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Random)
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(2.0))
        .with_value(SLOW_RATE.at(1), QuarterNotes(0.25).into())
        .with_value(SLOW_WAVE.at(1), SlowWave::Fall)
        .with_value(SLOW_TO_LEVEL.at(1), Decibels(12.0))
        .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-9.0)),
        rhythm(
            "deep-kick",
            "Deep kick",
            "A sine that falls to its pitch within a moment, for the beat of electronic music.",
        )
        .with_setting(VOICES, 4)
        .with_value(MODE, VoiceMode::Mono)
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(WAVE.at(0), Waveform::Sine)
        .with_value(OSCILLATOR_LEVEL.at(0), Decibels(3.0))
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(FILTER, Filtering::Off)
        .with_value(DRIVE, Decibels(4.0))
        .with_value(ENVELOPE_TO_PITCH, Semitones(36.0))
        .with_value(FILTER_ATTACK, Seconds(0.0001))
        .with_value(FILTER_DECAY, Seconds(0.07))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.0003))
        .with_value(DECAY, Seconds(0.45))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(VELOCITY_TO_LEVEL, Decibels(12.0))
        .with_value(LEVEL, Decibels(6.0)),
    ]
}

fn effects() -> Vec<Preset> {
    let effect = |id, name, text| {
        Preset::new(id, name)
            .with_category("effect")
            .with_text(text)
    };
    vec![
        effect(
            "rising-wind",
            "Rising wind",
            "Noise that climbs for some seconds and wobbles a little, to lead into another part.",
        )
        .with_value(OSCILLATOR_LEVEL.at(0), SILENCE)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(NOISE_LEVEL, Decibels(6.0))
        .with_value(NOISE_COLOUR, NoiseColour::White)
        .with_value(FILTER, Filtering::Band)
        .with_value(SLOPE, Slope::Db12)
        .with_value(CUTOFF, Hertz(200.0))
        .with_value(RESONANCE, Ratio(0.55))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(4.5))
        .with_value(FILTER_ATTACK, Seconds(5.0))
        .with_value(FILTER_SUSTAIN, Ratio(1.0))
        .with_value(FILTER_RELEASE, Seconds(1.5))
        .with_value(ATTACK, Seconds(1.5))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(1.5))
        .with_value(SLOW_RATE.at(0), Hertz(0.7).into())
        .with_value(SLOW_TO_CUTOFF.at(0), Octaves(0.3))
        .with_value(LEVEL, Decibels(-14.0)),
        effect(
            "falling-zap",
            "Falling zap",
            "Drops through four octaves at once, for accents and games.",
        )
        .with_value(START_PHASE, StartPhase::Fixed)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(6_000.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(ENVELOPE_TO_PITCH, Semitones(48.0))
        .with_value(FILTER_ATTACK, Seconds(0.0005))
        .with_value(FILTER_DECAY, Seconds(0.35))
        .with_value(FILTER_SUSTAIN, Ratio(0.0))
        .with_value(ATTACK, Seconds(0.0005))
        .with_value(SUSTAIN, Ratio(0.0))
        .with_value(RELEASE, Seconds(0.2))
        .with_value(LEVEL, Decibels(4.0)),
        effect(
            "two-tone-alarm",
            "Two tone alarm",
            "Jumps between the key and a third above it from the first moment of each note, for \
             signals.",
        )
        .with_value(WAVE.at(0), Waveform::Pulse)
        .with_value(OSCILLATOR_LEVEL.at(1), SILENCE)
        .with_value(CUTOFF, Hertz(2_500.0))
        .with_value(ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(SUSTAIN, Ratio(1.0))
        .with_value(RELEASE, Seconds(0.1))
        .with_value(SLOW_RATE.at(0), Hertz(1.5).into())
        .with_value(SLOW_WAVE.at(0), SlowWave::Square)
        .with_value(SLOW_RESTART.at(0), true)
        .with_value(SLOW_TO_PITCH.at(0), Semitones(2.0))
        .with_value(TUNING.at(0), Semitones(2.0)),
    ]
}

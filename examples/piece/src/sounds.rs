//! The eight sounds: each is an instrument with values for its parameters.

use tonemill::data::{Data, DataId, DataStore};
use tonemill::graph::NodeSpec;
use tonemill::nodes::drums::{self, Sound};
use tonemill::nodes::piano;
use tonemill::nodes::struck::{self, Material};
use tonemill::nodes::synthesizer::{self, StartPhase, Waveform};
use tonemill::nodes::tools::{Slope, VoiceMode};
use tonemill::unit::{Decibels, Hertz, Octaves, Plain, Ratio, Seconds, Semitones};

/// Round and short of highs.
#[must_use]
pub fn bass() -> NodeSpec {
    NodeSpec::new(synthesizer::NAME)
        .with_setting(synthesizer::VOICES, 4)
        .with_value(synthesizer::MODE, VoiceMode::Legato)
        .with_value(synthesizer::GLIDE, Seconds(0.05))
        .with_value(synthesizer::START_PHASE, StartPhase::Fixed)
        .with_value(synthesizer::WAVE.at(0), Waveform::Saw)
        .with_value(synthesizer::WAVE.at(1), Waveform::Sine)
        .with_value(synthesizer::FINE_TUNING.at(1), Semitones(0.0))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(0), Decibels(-5.0))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(1), Decibels(-6.0))
        .with_value(synthesizer::CUTOFF, Hertz(480.0))
        .with_value(synthesizer::RESONANCE, Ratio(0.18))
        .with_value(synthesizer::KEY_TO_CUTOFF, Ratio(0.5))
        .with_value(synthesizer::ENVELOPE_TO_CUTOFF, Octaves(2.0))
        .with_value(synthesizer::FILTER_DECAY, Seconds(0.35))
        .with_value(synthesizer::FILTER_SUSTAIN, Ratio(0.35))
        .with_value(synthesizer::ATTACK, Seconds(0.006))
        .with_value(synthesizer::DECAY, Seconds(1.5))
        .with_value(synthesizer::SUSTAIN, Ratio(0.75))
        .with_value(synthesizer::RELEASE, Seconds(0.12))
        .with_value(synthesizer::VELOCITY_TO_LEVEL, Decibels(12.0))
}

/// Many saws behind a dark filter. At a change of chords the tones that end fade about as slowly as the
/// others come, or the pad would dip there.
#[must_use]
pub fn pad() -> NodeSpec {
    NodeSpec::new(synthesizer::NAME)
        .with_setting(synthesizer::VOICES, 12)
        .with_value(synthesizer::UNISON_COUNT.at(0), 5)
        .with_value(synthesizer::UNISON_COUNT.at(1), 4)
        .with_value(synthesizer::UNISON_DETUNE.at(0), Semitones(0.11))
        .with_value(synthesizer::UNISON_DETUNE.at(1), Semitones(0.08))
        .with_value(synthesizer::UNISON_SPREAD.at(0), Ratio(0.8))
        .with_value(synthesizer::UNISON_SPREAD.at(1), Ratio(0.5))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(0), Decibels(-9.0))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(1), Decibels(-13.0))
        .with_value(synthesizer::TUNING.at(1), Semitones(12.0))
        .with_value(synthesizer::SLOPE, Slope::Db12)
        .with_value(synthesizer::CUTOFF, Hertz(450.0))
        .with_value(synthesizer::RESONANCE, Ratio(0.05))
        .with_value(synthesizer::KEY_TO_CUTOFF, Ratio(0.5))
        .with_value(synthesizer::ENVELOPE_TO_CUTOFF, Octaves(0.8))
        .with_value(synthesizer::FILTER_ATTACK, Seconds(2.5))
        .with_value(synthesizer::FILTER_DECAY, Seconds(4.0))
        .with_value(synthesizer::FILTER_SUSTAIN, Ratio(0.5))
        .with_value(synthesizer::FILTER_RELEASE, Seconds(2.5))
        .with_value(synthesizer::ATTACK, Seconds(0.4))
        .with_value(synthesizer::SUSTAIN, Ratio(1.0))
        .with_value(synthesizer::RELEASE, Seconds(3.0))
        .with_value(synthesizer::SLOW_RATE.at(0), Hertz(0.31).into())
        .with_value(synthesizer::SLOW_TO_PITCH.at(0), Semitones(0.03))
        .with_value(synthesizer::SLOW_RATE.at(1), Hertz(0.11).into())
        .with_value(synthesizer::SLOW_TO_CUTOFF.at(1), Octaves(0.5))
        .with_value(synthesizer::VELOCITY_TO_LEVEL, Decibels(20.0))
}

/// One voice. It slides between notes that overlap, and strikes again after a rest.
#[must_use]
pub fn lead() -> NodeSpec {
    NodeSpec::new(synthesizer::NAME)
        .with_setting(synthesizer::VOICES, 4)
        .with_value(synthesizer::MODE, VoiceMode::Legato)
        .with_value(synthesizer::GLIDE, Seconds(0.07))
        .with_value(synthesizer::WAVE.at(0), Waveform::Triangle)
        .with_value(synthesizer::WAVE.at(1), Waveform::Pulse)
        .with_value(synthesizer::WIDTH.at(1), Ratio(0.35))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(0), Decibels(-3.0))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(1), Decibels(-13.0))
        .with_value(synthesizer::CUTOFF, Hertz(2_400.0))
        .with_value(synthesizer::RESONANCE, Ratio(0.1))
        .with_value(synthesizer::ENVELOPE_TO_CUTOFF, Octaves(0.8))
        .with_value(synthesizer::FILTER_ATTACK, Seconds(0.08))
        .with_value(synthesizer::ATTACK, Seconds(0.03))
        .with_value(synthesizer::DECAY, Seconds(1.0))
        .with_value(synthesizer::SUSTAIN, Ratio(0.8))
        .with_value(synthesizer::RELEASE, Seconds(0.25))
        .with_value(synthesizer::SLOW_RATE.at(0), Hertz(5.1).into())
        .with_value(synthesizer::SLOW_TO_PITCH.at(0), Semitones(0.1))
        .with_value(synthesizer::SLOW_TO_WIDTH.at(1), Ratio(0.12))
        .with_value(synthesizer::VELOCITY_TO_LEVEL, Decibels(14.0))
}

/// A string that is plucked softly and rings on.
#[must_use]
pub fn pluck() -> NodeSpec {
    NodeSpec::new(struck::NAME)
        .with_value(struck::MATERIAL, Material::PluckedString)
        .with_value(struck::HARDNESS, Ratio(0.6))
        .with_value(struck::DAMPING, Ratio(0.4))
}

/// A tube that hangs, struck with something soft.
#[must_use]
pub fn bell() -> NodeSpec {
    NodeSpec::new(struck::NAME)
        .with_value(struck::MATERIAL, Material::TubularBell)
        .with_value(struck::HARDNESS, Ratio(0.45))
        .with_value(struck::DAMPING, Ratio(0.2))
}

/// A piano with soft hammers.
#[must_use]
pub fn piano() -> NodeSpec {
    NodeSpec::new(piano::NAME)
        .with_value(piano::HARDNESS, Ratio(0.4))
        .with_value(piano::VELOCITY, Ratio(0.75))
}

/// The list of harmonics that the organ plays.
const DRAWBARS: DataId = DataId::new(0x2f7c_51d8_09ab_e643);

/// Eight pipes for each key, and a speaker that turns slowly. One hears that in the pitch: a level that
/// goes up and down at about the pace of the kick sounds like a compressor.
#[must_use]
pub fn organ() -> NodeSpec {
    NodeSpec::new(synthesizer::NAME)
        .with_setting(synthesizer::VOICES, 12)
        .with_setting(synthesizer::OWN_WAVE, DRAWBARS)
        .with_value(synthesizer::WAVE.at(0), Waveform::Own)
        .with_value(synthesizer::WAVE.at(1), Waveform::Own)
        .with_value(synthesizer::TUNING.at(0), Semitones(-12.0))
        .with_value(synthesizer::TUNING.at(1), Semitones(-12.0))
        .with_value(synthesizer::FINE_TUNING.at(1), Semitones(0.04))
        .with_value(synthesizer::OSCILLATOR_LEVEL.at(1), Decibels(-18.0))
        .with_value(synthesizer::CUTOFF, Hertz(5_000.0))
        .with_value(synthesizer::SLOPE, Slope::Db12)
        .with_value(synthesizer::RESONANCE, Ratio(0.0))
        .with_value(synthesizer::ENVELOPE_TO_CUTOFF, Octaves(0.0))
        .with_value(synthesizer::ATTACK, Seconds(0.012))
        .with_value(synthesizer::SUSTAIN, Ratio(1.0))
        .with_value(synthesizer::RELEASE, Seconds(0.09))
        .with_value(synthesizer::SLOW_RATE.at(0), Hertz(0.85).into())
        .with_value(synthesizer::SLOW_TO_PITCH.at(0), Semitones(0.05))
        .with_value(synthesizer::SLOW_TO_LEVEL.at(0), Decibels(0.5))
        .with_value(synthesizer::VELOCITY_TO_LEVEL, Decibels(10.0))
}

/// What the settings of the sounds name.
#[must_use]
#[expect(clippy::missing_panics_doc, reason = "the store is empty before")]
pub fn data() -> DataStore {
    let mut data = DataStore::new();
    // The harmonics of a pipe an octave below the key: that one, the key itself, the fifth above,
    // and so on.
    let levels = vec![
        0.6, 1.0, 0.3, 0.5, 0.0, 0.2, 0.0, 0.2, 0.0, 0.06, 0.0, 0.06, 0.0, 0.0, 0.0, 0.08,
    ];
    data.insert(DRAWBARS, Data::Numbers(levels.into()))
        .expect("an id that is not taken");
    data
}

/// The keys of the drums, as in General MIDI.
pub(crate) mod key {
    pub(crate) const KICK: u8 = 36;
    pub(crate) const STICK: u8 = 37;
    pub(crate) const SNARE: u8 = 38;
    pub(crate) const HAT: u8 = 42;
    pub(crate) const TOM: u8 = 43;
    pub(crate) const OPEN_HAT: u8 = 46;
    pub(crate) const CRASH: u8 = 49;
    pub(crate) const RIDE: u8 = 51;
    pub(crate) const SHAKER: u8 = 70;
}

const PLACES: u32 = 9;

/// Each drum with its key, its level, its place between left and right, and how long it rings beside
/// what is usual for it. The cymbals are short. So is the kick: a long tail covers the bass, which then
/// seems to come back after each stroke.
const KIT: [(u8, Sound, f64, f64, f64); PLACES as usize] = [
    (key::KICK, Sound::AcousticBassDrum, 2.5, 0.0, 0.5),
    (key::STICK, Sound::SideStick, -3.0, 0.1, 1.0),
    (key::SNARE, Sound::AcousticSnare, -4.0, 0.0, 1.0),
    (key::HAT, Sound::ClosedHiHat, -4.0, 0.3, 1.0),
    (key::TOM, Sound::HighFloorTom, -2.0, 0.3, 1.0),
    (key::OPEN_HAT, Sound::OpenHiHat, -6.0, 0.3, 0.5),
    (key::CRASH, Sound::CrashCymbal, -6.0, 0.35, 0.4),
    (key::RIDE, Sound::RideCymbal, -4.0, 0.35, 0.4),
    (key::SHAKER, Sound::Maracas, -6.0, -0.5, 1.0),
];

/// A small kit.
#[must_use]
pub fn drums() -> NodeSpec {
    let kit = NodeSpec::new(drums::NAME).with_setting(drums::PLACES, PLACES);
    (0..)
        .zip(KIT)
        .fold(kit, |kit, (place, (key, sound, level, pan, decay))| {
            kit.with_setting(drums::PITCH.at(place), key.into())
                .with_setting(drums::SOUND.at(place), sound)
                .with_value(drums::LEVEL.at(place), Decibels(level))
                .with_value(drums::PAN.at(place), Plain(pan))
                .with_value(drums::DECAY.at(place), Plain(decay))
        })
}

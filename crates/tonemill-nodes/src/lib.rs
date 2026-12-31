#![doc = include_str!("../README.md")]

pub mod additive;
pub mod basic;
mod choices;
mod common;
pub mod compressor;
pub mod control;
pub mod delay;
pub mod drums;
mod dynamics;
pub mod equalizer;
pub mod limiter;
pub mod noise;
pub mod piano;
pub mod resonators;
pub mod reverb;
pub mod saturation;
pub mod stream;
mod strike;
pub mod struck;
pub mod surf;
mod sustained;
pub mod synthesizer;
pub mod tools;
pub mod tuned_noise;

use tonemill_core::Sample;
use tonemill_core::registry::{Registry, RegistryError};

/// A registry with the node types of the core and all of this crate.
///
/// An application adds its own. Releases add types here, so give yours names with a prefix that
/// belongs to you, or a later release may take the same name.
///
/// Everything in this registry becomes part of the program. One that has to be small, such as a page
/// in a browser, inserts only the types that it uses into [`Registry::new()`].
#[must_use]
#[expect(clippy::missing_panics_doc, reason = "a test makes one")]
pub fn registry<S: Sample>() -> Registry<S> {
    fill().expect("each type describes itself, and has a name of its own")
}

fn fill<S: Sample>() -> Result<Registry<S>, RegistryError> {
    let mut types = Registry::new();
    types.insert(additive::Additive)?;
    types.insert(basic::Combine)?;
    types.insert(basic::Convert)?;
    types.insert(basic::Gain)?;
    types.insert(basic::Meter)?;
    types.insert(basic::Mix)?;
    types.insert(basic::Multiply)?;
    types.insert(basic::Pan)?;
    types.insert(basic::PureDelay)?;
    types.insert(basic::Split)?;
    types.insert(basic::Width)?;
    types.insert(compressor::Compressor)?;
    types.insert(control::AudioToCv)?;
    types.insert(control::Constant)?;
    types.insert(control::ConvertCv)?;
    types.insert(control::CvToAudio)?;
    types.insert(control::Envelope)?;
    types.insert(control::Follower)?;
    types.insert(control::MixCv)?;
    types.insert(control::SlowOscillator)?;
    types.insert(delay::Delay::default())?;
    types.insert(drums::Drums)?;
    types.insert(equalizer::Equalizer)?;
    types.insert(limiter::Limiter)?;
    types.insert(noise::Noise)?;
    types.insert(piano::Piano::default())?;
    types.insert(resonators::Resonators)?;
    types.insert(reverb::Reverb)?;
    types.insert(saturation::Saturation)?;
    types.insert(stream::Stream)?;
    types.insert(struck::Struck)?;
    types.insert(surf::Surf)?;
    types.insert(synthesizer::Synthesizer::default())?;
    types.insert(tuned_noise::TunedNoise)?;
    Ok(types)
}

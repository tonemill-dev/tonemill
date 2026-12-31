//! What effects and instruments are made of: ordinary types that know nothing of graphs.
//!
//! Each tool allocates only when it is made. How sound is cut into stretches makes no difference to a
//! single bit of it. The value of a tool is its whole state: a clone goes on exactly as the original
//! does. Tools that remember sound share [`Memory`], whose `end_step` belongs at the end of each
//! control step.
//!
//! Functions with slices or channels that have to fit each other, or the tool, panic if they do not.
//! No sound and no value of a parameter makes them panic.

mod allpass;
mod burst;
mod carriers;
mod channels;
mod envelope;
mod filter;
mod halfband;
mod level;
mod line;
mod meetings;
mod memory;
mod moving_noise;
mod noise;
mod oversampler;
mod partials;
mod past;
mod point;
mod saturation;
mod settling;
mod slow;
mod slow_noise;
mod tables;
mod tail;
mod voice_filter;
mod voices;
mod waves;

pub(crate) use allpass::{VoiceRaiser, VoiceRaiserPast};
pub(crate) use burst::level_in;
pub use burst::{Blow, Burst, Reblow, Strokes};
pub(crate) use carriers::{Block, Blocks, Carriers, Gains};
pub use envelope::{Envelope, EnvelopeRates, EnvelopeTimes};
pub(crate) use envelope::{FALL, RISE};
pub(crate) use filter::process_in_turn;
pub use filter::{Band, Filter, FilterKind, MovingBand, Response, ResponseLine};
pub use level::{Detector, MeanLevel, PeakLevel, TruePeak};
pub use line::{DelayLine, Interpolator, Path};
pub(crate) use meetings::{Meetings, Yielding, meets_chord};
pub use memory::{Memory, QUIETEST, settle};
pub(crate) use moving_noise::{MovingNoise, Tint};
pub(crate) use noise::white;
pub use noise::{Noise, NoiseColour};
pub use oversampler::{
    ChangeOversampler, Factor, Lowerer, Oversampler, PhaseResponse, Raiser, Side,
};
pub use partials::{Partial, Partials, Restrike, Tone};
pub(crate) use point::Point;
pub use saturation::{Bending, SoftSaturation};
pub(crate) use settling::tempered;
pub use slow::SlowWave;
pub(crate) use slow::{Group, LEAP, SlowPhase, Swings, cycle, swell};
pub(crate) use slow_noise::{SlowNoise, Spreads, whites};
pub(crate) use tables::Held;
pub use tables::{Harmonic, Phase, TableChoice, TableLine, Wave};
pub use tail::Tail;
pub use voice_filter::{
    Pass, Slope, VoiceBand, VoiceFilter, VoiceFilterPart, VoiceResponse, VoiceResponseLine,
};
pub use voices::{
    GivingWay, Glide, GlideNotes, GlideTime, Playing, Voice, VoiceAction, VoiceMode, Voices,
};
pub(crate) use waves::ShoreWave;

/// In which something falls by 60 dB that falls to 37% in 1.
pub(crate) const TIMES: f64 = 6.907_755_278_982_137;

/// A count as a number, exact up to 2^53.
#[expect(clippy::cast_precision_loss, reason = "no sound is that long")]
#[inline]
pub(crate) const fn number(count: usize) -> f64 {
    count as f64
}

/// The whole part of a number. Below zero it is 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it rounds towards zero, and never wraps"
)]
#[inline]
pub(crate) const fn whole(number: f64) -> usize {
    number as usize
}

//! What tools remember, and how they forget it.

use tonemill_core::Sample;

/// What every tool can do that remembers sound.
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_nodes::tools::{Factor, Memory, Oversampler, PhaseResponse};
/// let mut oversampler = Oversampler::new(Factor::X2, Fidelity::Full, PhaseResponse::Minimum);
/// let mut sound = [f32::NAN; 32];
/// oversampler.process(&mut sound, |_, _| {});
/// assert!(oversampler.end_step()); // Nothing that is a number has come.
///
/// oversampler.process(&mut [0.5; 32], |_, _| {});
/// assert!(!oversampler.end_step());
/// oversampler.reset();
/// assert!(oversampler.end_step());
/// ```
pub trait Memory {
    /// Forgets everything, as if only silence had been heard. Takes no memory and gives none back.
    fn reset(&mut self);

    /// Ends a control step, and tells whether nothing but silence is left: then silence that goes
    /// in comes out as exact zeros, and the tool does not have to run.
    ///
    /// What is not finite becomes 0, so that a bad sample is gone after its own step. So does what
    /// lies below -300 dB. Otherwise what feeds back would fade forever, through numbers so small
    /// that some processors take many times longer for them.
    ///
    /// It belongs at the end of a control step and not of any stretch, as only then it makes no
    /// difference how sound is cut.
    fn end_step(&mut self) -> bool;
}

/// Everything is silent only if each one is, and each one has to end its step.
impl<T: Memory> Memory for [T] {
    fn reset(&mut self) {
        self.iter_mut().for_each(T::reset);
    }

    fn end_step(&mut self) -> bool {
        self.iter_mut()
            .fold(true, |is_silent, part| part.end_step() & is_silent)
    }
}

/// So parts of different types can end their step together, each of them, whatever the others say:
///
/// ```
/// # use tonemill_nodes::tools::{Filter, Memory, PeakLevel};
/// # use tonemill_core::{SampleRate, profile::Fidelity};
/// # let rate = SampleRate::new(48_000).expect("a valid rate");
/// let mut filter = Filter::new(2);
/// let mut level = PeakLevel::<f32>::new(2, rate, Fidelity::Full);
/// let parts: &mut [&mut dyn Memory] = &mut [&mut filter, &mut level];
/// assert!(parts.end_step());
/// ```
impl<T: Memory + ?Sized> Memory for &mut T {
    fn reset(&mut self) {
        T::reset(self);
    }

    fn end_step(&mut self) -> bool {
        T::end_step(self)
    }
}

/// The lowest level that is not silence: -300 dB.
pub const QUIETEST: f64 = 1e-15;

/// Sets what is not finite or closer to zero than `least` to 0, and tells whether all of it is 0:
/// what [`Memory::end_step`] does with the numbers that a tool remembers, usually down to
/// [`QUIETEST`].
///
/// ```
/// # use tonemill_nodes::tools::{QUIETEST, settle};
/// let mut states = [0.5, 1e-20, f64::NAN];
/// assert!(!settle(&mut states, QUIETEST));
/// assert_eq!(states, [0.5, 0.0, 0.0]);
/// ```
#[expect(
    clippy::needless_bitwise_bool,
    reason = "without branches, the compiler computes several side by side"
)]
pub fn settle<S: Sample>(values: &mut [S], least: f64) -> bool {
    let (least, infinity) = (S::from_f64(least), S::from_f64(f64::INFINITY));
    let mut is_silent = true;
    for value in values {
        let size = value.abs();
        let stays = (size >= least) & (size < infinity);
        *value = if stays { *value } else { S::ZERO };
        is_silent &= !stays;
    }
    is_silent
}

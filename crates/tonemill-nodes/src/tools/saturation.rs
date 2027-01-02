//! Curves that bend sound.

use tonemill_core::{Line, Sample};

use super::memory::{Memory, QUIETEST, settle};

/// Bends sound along `x / sqrt(1 + x²)`, which is close to `tanh`: quiet sound stays as it is, and
/// loud sound comes ever closer to full scale.
///
/// A curve makes harmonics without end, and those above Nyquist fold back. So this belongs into a
/// [`ChangeOversampler`](super::ChangeOversampler). In addition, each sample gets the mean of the
/// curve between the sample before and itself, and not the value at one point. That weakens what
/// folds back by another 30 dB for loud sound, and its formula takes no more time.
///
/// Close to Nyquist, such means are a little too quiet, and the sound that is left beside them makes
/// up for it. So a sine at full scale and 20 kHz comes out above the curve at 44.1 kHz: by 0.01 dB
/// at 32 times the rate, 0.5 dB at four times and 1.4 dB at twice, and by less if it is driven.
///
/// The square of the driven sound has to fit into its type: up to 1e19 in an `f32`, and up to 1e154 in
/// an `f64`. What is driven further comes out as silence, or as something that is no number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoftSaturation<S> {
    /// The sample before, as it came and after the drive.
    sound: S,
    driven: S,
    /// The means of the sample before and the one before that, straight and bent.
    straight: S,
    bent: S,
}

impl<S: Sample> Default for SoftSaturation<S> {
    /// One that has heard only silence.
    fn default() -> Self {
        Self {
            sound: S::ZERO,
            driven: S::ZERO,
            straight: S::ZERO,
            bent: S::ZERO,
        }
    }
}

/// How [`SoftSaturation::bend`] moves through one control step.
#[derive(Debug, Clone, Copy)]
pub struct Bending<S> {
    /// How far the sound goes into the curve, as a factor.
    pub drive: Line<S>,
    /// How loud what comes out of the curve is, as a factor.
    pub level: Line<S>,
    /// How much of the sound is bent, from 0 to 1.
    pub share: Line<S>,
}

impl<S: Sample> SoftSaturation<S> {
    /// By how many samples the change comes later than the sound.
    pub const LATE: usize = 1;

    /// Replaces the sound by what turns it into bent sound: `level * curve(drive * x) - x`. With a
    /// drive and a level of 1 that is exactly nothing where the sound is quiet.
    ///
    /// `drive` and `level` are factors, and move at the rate of this sound. `first` is the place of
    /// the stretch in the control step of their lines.
    pub fn change(&mut self, sound: &mut [S], drive: Line<S>, level: Line<S>, first: usize) {
        const LONGEST: usize = 32;
        let half = S::from_f64(0.5);
        let root = |x: S| (S::ONE + x * x).sqrt();

        let mut before = *self;
        let mut root_before = root(before.driven);
        let mut all_drives = [drive.end(); LONGEST];
        let mut all_levels = [level.end(); LONGEST];
        for (part, sound) in sound.chunks_mut(LONGEST).enumerate() {
            let place = first + part * LONGEST;
            // Writing takes as long as bending.
            if !drive.is_still() {
                drive.write(place, &mut all_drives[..sound.len()]);
            }
            if !level.is_still() {
                level.write(place, &mut all_levels[..sound.len()]);
            }
            for ((sample, drive), level) in sound.iter_mut().zip(&all_drives).zip(&all_levels) {
                let sound = *sample;
                let driven = sound * *drive;
                let root = root(driven);
                // The integral of the curve is this root. Its difference over the distance between
                // two samples is their sum over the sum of the roots, which never divides by almost
                // zero.
                let bent = (driven + before.driven) * (S::ONE / (root + root_before));
                let straight = (sound + before.sound) * half;
                // Such a mean lies half a sample behind. That of two is late by a whole one, as the
                // sound to which the change is added can be.
                *sample =
                    (bent + before.bent) * half * *level - (straight + before.straight) * half;
                root_before = root;
                before = Self {
                    sound,
                    driven,
                    straight,
                    bent,
                };
            }
        }
        *self = before;
    }

    /// Whether what is left of the past differs from that of another one by no more than this.
    pub(crate) fn is_close_to(&self, other: &Self, most: f64) -> bool {
        let all = |one: &Self| [one.sound, one.driven, one.straight, one.bent].map(Into::into);
        let mut pairs = all(self).into_iter().zip(all(other));
        pairs.all(|(one, other): (f64, f64)| (one - other).abs() <= most)
    }

    /// Replaces a share of the sound by bent sound, for sound that has not gone another way: what
    /// comes out is `(1 - share) * x + share * level * curve(drive * x)`, one sample late. With a
    /// share of 0 it is the sound itself.
    pub fn bend(&mut self, sound: &mut [S], bending: Bending<S>, first: usize) {
        const LONGEST: usize = 32;
        let Bending {
            drive,
            level,
            share,
        } = bending;
        let mut late = [S::ZERO; LONGEST + 1];
        let mut shares = [S::ZERO; LONGEST];
        for (part, sound) in sound.chunks_mut(LONGEST).enumerate() {
            let place = first + part * LONGEST;
            late[0] = self.sound;
            late[1..=sound.len()].copy_from_slice(sound);
            self.change(sound, drive, level, place);
            share.write(place, &mut shares[..sound.len()]);
            for ((sample, late), share) in sound.iter_mut().zip(&late).zip(&shares) {
                *sample = *late + *share * *sample;
            }
        }
    }
}

impl<S: Sample> Memory for SoftSaturation<S> {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn end_step(&mut self) -> bool {
        let mut values = [self.sound, self.driven, self.straight, self.bent];
        let is_silent = settle(&mut values, QUIETEST);
        [self.sound, self.driven, self.straight, self.bent] = values;
        is_silent
    }
}

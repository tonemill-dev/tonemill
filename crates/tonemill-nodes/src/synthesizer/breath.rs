//! Breath: what the air that drives a tone adds to it.

use std::f64::consts::TAU;

use tonemill_core::chance::Chance;
use tonemill_core::{Sample, math};

/// The noise that shakes a voice.
///
/// The noise of a flute lies close around its harmonics, and the higher ones have more of it for their
/// level, as if the wave were shaken in time. So this noise is not added to the tone, but multiplies
/// its [`Slope`]. That moves with the pitch and the level, and nothing of it lies beside the tone.
#[derive(Debug, Clone, Copy)]
pub(super) struct Breath {
    chance: Chance,
    /// The number of the next sample, by which its chance is called.
    next: u64,
    /// The latest sample behind the first low pass, and behind both.
    latest: [f64; 2],
}

impl Breath {
    pub(super) const fn new(chance: Chance) -> Self {
        Self {
            chance,
            next: 0,
            latest: [0.0; 2],
        }
    }

    /// Writes the next samples.
    pub(super) fn process<S: Sample>(&mut self, noise: &mut [S], band: Band) {
        for sample in noise {
            let [a, b, c, d, ..] = self.chance.of(self.next).bits().to_be_bytes();
            self.next = self.next.wrapping_add(1);
            let white = f64::from(i32::from_be_bytes([a, b, c, d])) / 2_147_483_648.0;
            let [near, both] = &mut self.latest;
            *near = *near * band.keeps[0] + white * band.gains[0];
            *both = *both * band.keeps[1] + *near * band.gains[1];
            *sample = S::from_f64(*both);
        }
    }
}

/// How far the noise goes to each side of a harmonic, by two low passes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Band {
    /// The share of the latest sample that is left in the next one, for each of them.
    keeps: [f64; 2],
    /// By which each of them gives a mean level of 1. They are in front, so that what is left of the
    /// samples before has that level as well after a leap of the pitch.
    gains: [f64; 2],
}

impl Band {
    /// For a tone with this frequency, at a rate in hertz.
    pub(super) fn new(hertz: f64, hz: f64) -> Self {
        /// In hertz, until it begins to fall. A narrower band flutters more than it hisses.
        const WIDEST: f64 = 100.0;

        let hertz = math::max(hertz, 10.0);
        // Around a low note the widest one would be a wind of its own. Beyond the pitch it falls twice
        // as fast, as nothing in a dark tone hides a hiss far above it, which sounds like a bad
        // recording.
        let keeps = [math::min(0.5 * hertz, WIDEST), hertz].map(|end| math::exp(-TAU * end / hz));
        let [near, far] = keeps;
        // The noise that comes in has a power of 1/3. The second one gets it from the first, where each
        // sample is similar to the one before.
        let first = 3.0 * (1.0 - near * near);
        let second = (1.0 - far * far) * (1.0 - near * far) / (1.0 + near * far);
        Self {
            keeps,
            gains: [first.sqrt(), second.sqrt()],
        }
    }
}

/// How many times as strong it is so many seconds after the start of a note. The air is there before
/// the tone has settled.
pub(super) fn course(seconds: f64) -> f64 {
    const MORE: f64 = 4.0;
    const SETTLES: f64 = 0.05;

    1.0 + MORE * math::exp(-seconds / SETTLES)
}

/// How a side of a voice rises and falls.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slope {
    /// The share of the slow part that is left in the next sample.
    keeps: f64,
    /// By which it is as strong as the tone itself, if that is a sine.
    gain: f64,
}

impl Slope {
    /// For a tone with this frequency, at a rate in hertz.
    pub(super) fn new(hertz: f64, hz: f64) -> Self {
        /// Up to this harmonic they get stronger, as in the slope of a wave. All above get as much as
        /// this one, or a saw would drown in its breath.
        const REACH: f64 = 2.0;

        let turn = TAU * math::clamp(hertz, 10.0, 0.25 * hz) / hz;
        let keeps = math::exp(-REACH * turn);
        let cosine = math::cos(turn);
        let power = (2.0 - 2.0 * cosine) / (1.0 - 2.0 * keeps * cosine + keeps * keeps);
        Self {
            keeps,
            gain: 1.0 / power.sqrt(),
        }
    }

    /// How strong the noise has to be for a breath with this level on a sine, as [`Self::add_to`] bends
    /// it.
    pub(super) fn strength(self, level: f64) -> f64 {
        /// Bent noise is never as strong as the slope, and close to that hardly any noise is left of
        /// it.
        const MOST: f64 = 0.8;

        let share = math::min(level * self.gain, MOST);
        share / (1.0 - share * share)
    }

    /// Adds the slope of a sound to it, by the `breath` at each sample. `slow` is what is left of the
    /// samples before.
    pub(super) fn add_to<S: Sample>(self, sound: &mut [S], breath: &[S], slow: &mut S) {
        let share = S::from_f64(1.0 - self.keeps);
        for (sample, breath) in sound.iter_mut().zip(breath) {
            let slope = *sample - *slow;
            *slow += share * slope;
            // Never more than the slope itself, or the edges of a saw would leap far above the note.
            *sample += slope * (*breath / (S::ONE + *breath * *breath).sqrt());
        }
    }
}

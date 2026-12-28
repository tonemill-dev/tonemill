//! Noise that follows from chance.

use std::f64::consts::{PI, TAU};

use tonemill_core::chance::Chance;
use tonemill_core::{Sample, SampleRate, math};

use super::{number, whole};

/// How the strength of a [`Noise`] is spread over the pitches.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseColour {
    /// The same strength in each hertz, so 3 dB more in each octave than in the one below.
    White,
    /// The same strength in each octave from 20 Hz up.
    #[default]
    Pink,
}

/// Noise for one channel of one note.
///
/// It follows from its [`Chance`] and nothing else: the same one gives the same noise, and different
/// ones give noises that have nothing in common, however close their names are. A copy goes on as the
/// original does.
///
/// An octave is as strong at one sample rate as at any other, and at 1 kHz both colours are equally
/// strong. So peaks are higher at higher rates, which have more octaves. White noise is even from -1
/// to 1 at 48 kHz, and from -2 to 2 at 192 kHz. Pink noise has a mean level of about 0.35 at 48 kHz.
/// Most of it stays within 1, but now and then a peak comes close to 2, and at 192 kHz a little
/// above.
///
/// ```
/// # use tonemill_core::SampleRate;
/// # use tonemill_core::chance::Chance;
/// # use tonemill_nodes::tools::{Noise, NoiseColour};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let chance = Chance::new(7); // In a node, `stretch.chance().of_note(voice.note())`.
/// let mut noises = [0, 1].map(|side| Noise::new(chance.of(side), NoiseColour::Pink, rate));
/// let mut sound = [[0.0_f32; 32]; 2];
/// for (noise, sound) in noises.iter_mut().zip(&mut sound) {
///     noise.process(sound);
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    chance: Chance,
    /// The number of the next sample, by which its chance is called.
    next: u64,
    gain: f64,
    pink: Option<Pink>,
}

impl Noise {
    /// The noise of a chance, from its beginning.
    #[must_use]
    pub fn new(chance: Chance, colour: NoiseColour, rate: SampleRate) -> Self {
        let pink = (colour == NoiseColour::Pink).then(|| Pink::new(rate));
        // White noise shares its power among all pitches up to Nyquist.
        let gain = (f64::from(rate.hz()) / 48_000.0).sqrt();
        Self {
            chance,
            next: 0,
            gain: gain / pink.map_or(1.0, |pink| pink.gain(1_000.0, rate)),
            pink,
        }
    }

    /// Writes the next samples.
    pub fn process<S: Sample>(&mut self, sound: &mut [S]) {
        for sample in sound {
            let [a, b, c, d, ..] = self.chance.of(self.next).bits().to_be_bytes();
            self.next = self.next.wrapping_add(1);
            let white = f64::from(i32::from_be_bytes([a, b, c, d])) / 2_147_483_648.0;
            let noise = match &mut self.pink {
                Some(pink) => pink.next(white),
                None => white,
            };
            *sample = S::from_f64(noise * self.gain);
        }
    }
}

/// Spreads any change of a number over all of its bits.
pub(crate) const fn scatter(number: u64) -> u64 {
    Chance::new(number).bits()
}

/// A number from -1 to 1 that follows from another one, and has nothing in common with those of the
/// numbers beside it.
#[inline]
pub(crate) fn chance(number: u64) -> f64 {
    let [a, b, c, d, ..] = scatter(number).to_be_bytes();
    f64::from(i32::from_be_bytes([a, b, c, d])) / 2_147_483_648.0
}

/// Pairs of a bend down and a bend up again, at most.
const BENDS: usize = 16;

/// A filter that falls by 3 dB in each octave, within 0.3 dB from 20 Hz to 0.9 of Nyquist. Below
/// that it soon becomes even, so that little of the power is where nobody hears it.
///
/// It bends down by 6 dB in an octave, half an octave later back up, and so on about once in each
/// octave. It is computed as the sum of its bends, side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pink {
    /// How far each bend moves towards zero with a sample, and its share of the sound.
    falls: [f64; BENDS],
    shares: [f64; BENDS],
    states: [f64; BENDS],
}

impl Pink {
    fn new(rate: SampleRate) -> Self {
        /// Where the highest bend back up is, in parts of Nyquist. Here the slope is most even.
        const HIGHEST: f64 = 0.5184;
        /// Where the lowest bend down is, in hertz. Any higher, 20 Hz would lose more than 0.3 dB.
        const LOWEST: f64 = 9.0;

        let octaves = math::log2(HIGHEST * 0.5 * f64::from(rate.hz()) / LOWEST);
        // As close to an octave apart as a whole number of them allows. Rates above 1.6 MHz have
        // too many octaves, and there the slope ends higher.
        let bends = whole(octaves + 1.0).clamp(1, BENDS);
        let apart = math::clamp(octaves / (number(bends) - 0.5), 0.0, 1.1);

        // How far a bend moves with a sample, if it is so many octaves below the highest one.
        let fall = |octaves: f64| {
            let turn = math::tan(0.5 * PI * HIGHEST * math::exp2(-octaves));
            2.0 * turn / (1.0 + turn)
        };
        let ups: [f64; BENDS] = std::array::from_fn(|bend| fall(apart * number(bend)));
        let falls: [f64; BENDS] = std::array::from_fn(|bend| fall(apart * (number(bend) + 0.5)));
        let shares = std::array::from_fn(|this| {
            if this >= bends {
                return 0.0;
            }
            let others = (0..bends).filter(|other| *other != this);
            others.fold(ups[this] - falls[this], |share, other| {
                share * (ups[other] - falls[this]) / (falls[other] - falls[this])
            })
        });
        Self {
            falls,
            shares,
            states: [0.0; BENDS],
        }
    }

    /// By how much a pitch is made stronger.
    fn gain(&self, hertz: f64, rate: SampleRate) -> f64 {
        let turn = TAU * hertz / f64::from(rate.hz());
        let (mut real, mut imaginary) = (1.0, 0.0);
        for (fall, share) in self.falls.iter().zip(&self.shares) {
            let (across, up) = (math::cos(turn) - 1.0 + fall, math::sin(turn));
            let size = across * across + up * up;
            real += share * across / size;
            imaginary -= share * up / size;
        }
        (real * real + imaginary * imaginary).sqrt()
    }

    #[inline]
    fn next(&mut self, white: f64) -> f64 {
        const LANES: usize = 4;
        let mut sums = [0.0; LANES];
        let falls = self.falls.chunks_exact(LANES);
        let shares = self.shares.chunks_exact(LANES);
        for ((states, falls), shares) in
            (self.states.chunks_exact_mut(LANES).zip(falls)).zip(shares)
        {
            for lane in 0..LANES {
                sums[lane] += shares[lane] * states[lane];
                states[lane] += white - falls[lane] * states[lane];
            }
        }
        white + (sums[0] + sums[1]) + (sums[2] + sums[3])
    }
}

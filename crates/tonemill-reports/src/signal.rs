//! Test sounds, and what is found in the sound that comes out.
//!
//! All mathematics comes from the core, so a measurement gives the same digits in a browser as in a
//! native program.

use std::f64::consts::TAU;
use std::ops::{Add, Div, Mul, Sub};

use tonemill_core::math;

/// What stands for silence, in decibels.
const SILENCE: f64 = -400.0;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Complex {
    pub(crate) real: f64,
    pub(crate) imaginary: f64,
}

impl Complex {
    pub(crate) const ONE: Self = Self::new(1.0, 0.0);

    pub(crate) const fn new(real: f64, imaginary: f64) -> Self {
        Self { real, imaginary }
    }

    /// The point on the unit circle at an angle.
    pub(crate) fn turn(angle: f64) -> Self {
        Self::new(math::cos(angle), math::sin(angle))
    }

    pub(crate) fn power(self) -> f64 {
        self.real * self.real + self.imaginary * self.imaginary
    }

    /// As a level in decibels.
    pub(crate) fn level(self) -> f64 {
        db_of_power(self.power())
    }

    pub(crate) fn times(self, factor: f64) -> Self {
        Self::new(self.real * factor, self.imaginary * factor)
    }

    /// The angle in cycles, from -1/2 to 1/2.
    pub(crate) fn cycles(self) -> f64 {
        const HALVINGS: i32 = 10;
        // The core has no arc tangent. Halving the angle until a short series is exact does as well.
        let size = self.power().sqrt();
        if size == 0.0 {
            return 0.0;
        }
        let (mut cos, mut sin) = (self.real / size, self.imaginary / size);
        for _ in 0..HALVINGS {
            // The half angle lies in the right half of the plane, and keeps the sign of the sine.
            let half = if cos > 0.0 {
                let large = f64::midpoint(1.0, cos).sqrt();
                (large, 0.5 * sin / large)
            } else {
                let large = f64::midpoint(1.0, -cos).sqrt();
                let large = if sin < 0.0 { -large } else { large };
                (0.5 * sin / large, large)
            };
            (cos, sin) = half;
        }
        let tangent = sin / cos;
        let square = tangent * tangent;
        let angle = tangent * (1.0 - square * (1.0 / 3.0 - square * (0.2 - square / 7.0)));
        angle * f64::from(1 << HALVINGS) / TAU
    }
}

impl Add for Complex {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.real + other.real, self.imaginary + other.imaginary)
    }
}

impl Sub for Complex {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self + other.times(-1.0)
    }
}

impl Mul for Complex {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self::new(
            self.real * other.real - self.imaginary * other.imaginary,
            self.real * other.imaginary + self.imaginary * other.real,
        )
    }
}

impl Div for Complex {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        let turned_back = Self::new(other.real, -other.imaginary);
        (self * turned_back).times(1.0 / other.power())
    }
}

#[expect(clippy::cast_precision_loss, reason = "far below 2^52")]
pub(crate) fn number(count: usize) -> f64 {
    count as f64
}

/// The time of a sample in milliseconds.
pub(crate) fn ms(sample: usize, rate: u32) -> f64 {
    1_000.0 * number(sample) / f64::from(rate)
}

/// The nearest whole number of samples, steps or cycles.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "small numbers above zero"
)]
pub(crate) fn whole(value: f64) -> usize {
    (value + 0.5) as usize
}

/// As many samples as a time in milliseconds has.
pub(crate) fn samples(ms: f64, rate: u32) -> usize {
    whole(0.001 * ms * f64::from(rate))
}

/// A gain as a level in decibels, where nothing is -400.
pub(crate) fn db(gain: f64) -> f64 {
    math::max(math::gain_to_db(gain), SILENCE)
}

/// The same for the square of a gain.
pub(crate) fn db_of_power(power: f64) -> f64 {
    math::max(0.5 * math::gain_to_db(power), SILENCE)
}

pub(crate) fn highest(values: impl IntoIterator<Item = f64>) -> f64 {
    values.into_iter().fold(f64::NEG_INFINITY, math::max)
}

/// Points from one value to another, both among them, evenly spread on a logarithmic axis.
pub(crate) fn logarithmic(from: f64, to: f64, points: usize) -> Vec<f64> {
    let octaves = math::log2(to / from);
    let part = |point| number(point) / number(points - 1);
    let between = (1..points - 1).map(|point| from * math::exp2(octaves * part(point)));
    [from].into_iter().chain(between).chain([to]).collect()
}

/// A sine that begins at zero.
pub(crate) fn sine(hertz: f64, rate: u32, samples: usize) -> Vec<f64> {
    let turn = hertz / f64::from(rate);
    let phase = |place| {
        let cycles = turn * number(place);
        cycles - cycles.floor()
    };
    (0..samples)
        .map(|place| math::sin(TAU * phase(place)))
        .collect()
}

/// White noise at up to full scale, always the same for the same seed.
pub(crate) fn noise(seed: u32, samples: usize) -> Vec<f64> {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    let next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f64::from(state) / f64::from(u32::MAX) * 2.0 - 1.0
    };
    std::iter::repeat_with(next).take(samples).collect()
}

pub(crate) fn scaled(sound: &[f64], gain: f64) -> Vec<f64> {
    sound.iter().map(|sample| gain * sample).collect()
}

/// The frequency closest to this one that has a whole and odd number of cycles in so many samples.
/// Then harmonics that fold back lie beside the true ones.
pub(crate) fn whole_cycles(hertz: f64, rate: u32, samples: usize) -> f64 {
    let cycles = hertz / f64::from(rate) * number(samples);
    let odd = 2 * whole(0.5 * (cycles - 1.0)) + 1;
    number(odd) / number(samples) * f64::from(rate)
}

/// The transform of a sound at any frequencies, given in cycles for each sample, and that of the
/// sound times its place. Their quotient is the group delay.
pub(crate) fn transform_at(sound: &[f64], turns: &[f64]) -> Vec<[Complex; 2]> {
    const LANES: usize = 8;
    let mut all = Vec::with_capacity(turns.len());
    for some in turns.chunks(LANES) {
        let mut cos = [0.0; LANES];
        let mut sin = [0.0; LANES];
        for (lane, turn) in some.iter().enumerate() {
            let back = Complex::turn(-TAU * turn);
            (cos[lane], sin[lane]) = (back.real, back.imaginary);
        }
        // From the last sample to the first, so that every one is turned by as much as it is late.
        // `delayed` follows the derivative of the same polynomial.
        let mut real = [0.0; LANES];
        let mut imaginary = [0.0; LANES];
        let mut delayed_real = [0.0; LANES];
        let mut delayed_imaginary = [0.0; LANES];
        for sample in sound.iter().rev() {
            for lane in 0..LANES {
                let (c, s) = (cos[lane], sin[lane]);
                let (r, i) = (real[lane], imaginary[lane]);
                let (turned_r, turned_i) = (r * c - i * s, r * s + i * c);
                let (dr, di) = (delayed_real[lane], delayed_imaginary[lane]);
                delayed_real[lane] = dr * c - di * s + turned_r;
                delayed_imaginary[lane] = dr * s + di * c + turned_i;
                real[lane] = turned_r + sample;
                imaginary[lane] = turned_i;
            }
        }
        all.extend((0..some.len()).map(|lane| {
            [
                Complex::new(real[lane], imaginary[lane]),
                Complex::new(delayed_real[lane], delayed_imaginary[lane]),
            ]
        }));
    }
    all
}

/// The Fourier transform of as many samples as a power of two.
pub(crate) fn transform(sound: &[f64]) -> Vec<Complex> {
    let samples = sound.len();
    let bits = samples.trailing_zeros();
    assert!(samples.is_power_of_two(), "{samples} samples");
    let place = |place: usize| place.reverse_bits() >> (usize::BITS - bits);
    let mut waves: Vec<_> = (0..samples)
        .map(|to| Complex::new(sound[place(to)], 0.0))
        .collect();
    let turns: Vec<_> = (0..samples / 2)
        .map(|part| Complex::turn(-TAU * number(part) / number(samples)))
        .collect();
    let mut half = 1;
    while half < samples {
        for block in waves.chunks_exact_mut(2 * half) {
            let (even, odd) = block.split_at_mut(half);
            let turns = turns.iter().step_by(samples / (2 * half));
            for ((even, odd), turn) in even.iter_mut().zip(odd).zip(turns) {
                let turned = *odd * *turn;
                (*even, *odd) = (*even + turned, *even - turned);
            }
        }
        half *= 2;
    }
    waves
}

/// The peaks of the sines that add up to a sound, for each whole number of cycles in it.
pub(crate) fn spectrum(sound: &[f64]) -> Vec<f64> {
    let scale = 2.0 / number(sound.len());
    let waves = transform(sound).into_iter().take(sound.len() / 2);
    waves.map(|wave| scale * wave.power().sqrt()).collect()
}

/// The highest of the values around each of some points on a logarithmic axis, for a spectrum that
/// has more of them than a graph can show. Each comes with its own frequency.
pub(crate) fn outline(spectrum: &[f64], rate: u32, from: f64, points: usize) -> Vec<(f64, f64)> {
    let width = 0.5 * f64::from(rate) / number(spectrum.len());
    let mut edges: Vec<usize> = logarithmic(from, 0.5 * f64::from(rate), points)
        .into_iter()
        .map(|hertz| whole(hertz / width))
        .collect();
    edges.dedup();
    let parts = edges.windows(2).filter(|edge| edge[0] > 0);
    parts
        .map(|edge| {
            let bins = edge[0]..edge[1].min(spectrum.len());
            let highest = bins.max_by(|a, b| spectrum[*a].total_cmp(&spectrum[*b]));
            let bin = highest.expect("a part has a bin");
            (number(bin) * width, db(spectrum[bin]))
        })
        .collect()
}

/// How loud a sound is, in LUFS: the power of all channels after the two filters of ITU-R BS.1770-5,
/// which has their numbers for 48 kHz. Its gate, which leaves out rests, is not needed for loops
/// that never rest.
pub(crate) fn loudness(sound: &[Vec<f32>]) -> f64 {
    const HEAD: [f64; 5] = [
        1.535_124_859_586_97,
        -2.691_696_189_406_38,
        1.198_392_810_852_85,
        -1.690_659_293_182_41,
        0.732_480_774_215_85,
    ];
    const LOWS: [f64; 5] = [1.0, -2.0, 1.0, -1.990_047_454_833_98, 0.990_072_250_366_21];
    let of_channel = |channel: &Vec<f32>| {
        let mut states = [[0.0; 2]; 2];
        let squares = channel.iter().map(|sample| {
            let mut value = f64::from(*sample);
            for ([b0, b1, b2, a1, a2], state) in [HEAD, LOWS].into_iter().zip(&mut states) {
                let out = b0 * value + state[0];
                *state = [b1 * value - a1 * out + state[1], b2 * value - a2 * out];
                value = out;
            }
            value * value
        });
        squares.sum::<f64>() / number(channel.len())
    };
    db_of_power(sound.iter().map(of_channel).sum()) - 0.691
}

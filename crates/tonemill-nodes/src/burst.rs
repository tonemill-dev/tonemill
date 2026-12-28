//! What the struck instrument and the drum kit share: a short burst of noise.

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Sample, SampleRate, math};

use crate::common::cut;
use crate::tools::{Filter, FilterKind, Memory, Noise, NoiseColour, Response, ResponseLine};

/// Noise at the moment of a strike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Blow {
    /// What the noise follows from.
    pub(crate) key: u64,
    /// Its lowest and its highest pitch in hertz, where it is 3 dB down.
    pub(crate) band: [f64; 2],
    /// The time in seconds in which it rises by 63%.
    pub(crate) rise: f64,
    /// The time in seconds in which it falls by 60 dB.
    pub(crate) fall: f64,
    /// About its mean level where it is loudest, if it rises at once.
    pub(crate) level: f64,
}

/// White noise in a band, which rises and falls. It is as loud at every rate.
#[derive(Debug, Clone)]
pub(crate) struct Burst {
    rate: SampleRate,
    noise: Noise,
    responses: [ResponseLine; 2],
    filters: [Filter; 2],
    /// How far it has fallen, and what is missing of its rise. Both shrink with each sample.
    fallen: f64,
    missing: f64,
    /// By how much.
    fall: f64,
    rise: f64,
    level: f64,
}

impl Burst {
    /// One that is over.
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        let response = cut(FilterKind::LowCut, 1_000.0).response(rate);
        Self {
            rate,
            noise: Noise::new(Chance::new(0), NoiseColour::White, rate),
            responses: [still(response, step), still(response, step)],
            filters: [Filter::new(1), Filter::new(1)],
            fallen: 0.0,
            missing: 0.0,
            fall: 0.0,
            rise: 0.0,
            level: 0.0,
        }
    }

    /// Begins at the next sample.
    pub(crate) fn strike(&mut self, blow: &Blow, step: ControlStep) {
        /// The mean level of white noise at 48 kHz, whose pitches go up to 24 kHz.
        const WHITE: f64 = 0.577_350_269_189_625_8;
        /// A cut lets as much noise pass as a wall that is so much higher.
        const WIDER: f64 = 1.11;

        let [low, high] = blow.band;
        let width = math::max(WIDER * high - low / WIDER, 1.0);
        let hz = f64::from(self.rate.hz());
        self.noise = Noise::new(Chance::new(blow.key), NoiseColour::White, self.rate);
        self.responses = [(FilterKind::LowCut, low), (FilterKind::HighCut, high)]
            .map(|(kind, hertz)| still(cut(kind, hertz).response(self.rate), step));
        self.filters.reset();
        self.fallen = 1.0;
        self.missing = 1.0;
        self.fall = shrink(blow.fall / 6.907_755_278_982_137, hz);
        self.rise = shrink(blow.rise, hz);
        self.level = blow.level / (WHITE * (width / 24_000.0).sqrt());
    }

    pub(crate) const fn is_over(&self) -> bool {
        self.fallen == 0.0
    }

    /// Adds the next samples to what is there. `memory` is memory for them.
    pub(crate) fn add_to<S: Sample>(&mut self, sound: &mut [S], memory: &mut [S]) {
        if self.is_over() {
            return;
        }
        let noise = &mut memory[..sound.len()];
        self.noise.process(noise);
        for (filter, response) in self.filters.iter_mut().zip(&self.responses) {
            filter.process(response, 0, [&mut *noise]);
        }
        for (sample, noise) in sound.iter_mut().zip(noise) {
            self.missing *= self.rise;
            *sample += *noise * S::from_f64(self.level * self.fallen * (1.0 - self.missing));
            self.fallen *= self.fall;
        }
    }
}

impl Memory for Burst {
    fn reset(&mut self) {
        self.filters.reset();
        self.fallen = 0.0;
    }

    fn end_step(&mut self) -> bool {
        /// -180 dB is below the last digit of an `f32` at full scale. Further down, noise would only
        /// cost time.
        const GONE: f64 = 1e-9;

        if self.fallen < GONE {
            self.reset();
        }
        self.is_over()
    }
}

fn still(response: Response, step: ControlStep) -> ResponseLine {
    ResponseLine::new(response, response, step)
}

/// What is left after each sample of something that falls to 37% in this time. Without any time,
/// nothing is left.
fn shrink(seconds: f64, hz: f64) -> f64 {
    math::exp(-1.0 / math::max(seconds * hz, 1e-3))
}

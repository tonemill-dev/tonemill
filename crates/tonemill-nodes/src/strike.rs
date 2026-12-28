//! What the struck instrument and the drum kit share: what is heard of a partial, a short burst of
//! noise, and the fade of what gives way.

use tonemill_core::chance::Chance;
use tonemill_core::unit::Seconds;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use crate::common::{cut, samples};
use crate::tools::{
    Envelope, EnvelopeRates, EnvelopeTimes, Filter, FilterKind, Memory, MovingBand, Noise,
    NoiseColour, number,
};

/// About how loud a frequency seems against others of the same level, for an ear at a usual level.
pub(crate) fn heard(hertz: f64) -> f64 {
    let highs = hertz / 14_000.0;
    hertz / (hertz + 80.0) / (1.0 + highs * highs)
}

/// The share of a partial that is played: from 18 kHz on less and less, and nothing above 20. What
/// nobody hears is left out, so that a note is the same at every rate.
pub(crate) fn audible(hertz: f64) -> f64 {
    math::clamp((20_000.0 - hertz) / 2_000.0, 0.0, 1.0)
}

/// Where the sine of a partial begins, by its place among the others: at 0, but up or down by turns
/// that keep them from adding up to a click.
pub(crate) const fn phase(place: usize) -> f64 {
    if (place & (place >> 1)).count_ones() % 2 == 0 {
        0.0
    } else {
        0.5
    }
}

/// The gain of a partial at a multiple of some pitch, in a sound that is raised by so many times 6 dB
/// for each octave above it.
pub(crate) fn tilted(ratio: f64, tilt: f64) -> f64 {
    if tilt == 0.0 {
        1.0
    } else {
        math::clamp(math::powf(ratio, tilt), 0.03, 4.0)
    }
}

/// How often 60 dB are taken away in a second when a key is pressed further down. Pressed fully, a
/// sound is over within a tenth of a second.
pub(crate) fn pressed(pressure: f64) -> f64 {
    12.0 * pressure * pressure
}

/// The time in seconds in which something falls by 60 dB that would take `natural` seconds, while
/// something else takes them away `damped` times in a second.
pub(crate) fn seconds(natural: f64, damped: f64) -> f64 {
    1.0 / (1.0 / natural + damped)
}

/// The fades of sounds that have given way.
#[derive(Debug)]
pub(crate) struct Fades {
    pub(crate) step: ControlStep,
    /// An envelope at its full level, and how fast it fades from there.
    whole: Envelope,
    rates: EnvelopeRates,
}

impl Fades {
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        let rates = EnvelopeTimes {
            attack: 0.0,
            decay: 0.0,
            release: 0.0,
        }
        .rates(rate);
        let mut whole = Envelope::default();
        whole.start();
        whole.process(&rates, Line::new(1.0, 1.0, step), 0, &mut [0.0_f64]);
        Self { step, whole, rates }
    }

    /// One that begins at the next sample.
    pub(crate) fn begin(&self) -> Envelope {
        let mut fade = self.whole;
        fade.fade();
        fade
    }

    /// Fades the next samples. `memory` is memory for them.
    pub(crate) fn process<S: Sample>(
        &self,
        fade: &mut Envelope,
        sound: &mut [S],
        memory: &mut [S],
    ) {
        let levels = &mut memory[..sound.len()];
        fade.process(&self.rates, Line::new(0.0, 0.0, self.step), 0, levels);
        for (sample, level) in sound.iter_mut().zip(levels) {
            *sample *= *level;
        }
    }
}

/// In which something falls by 60 dB that falls to 37% in 1.
pub(crate) const TIMES: f64 = 6.907_755_278_982_137;

/// Noise at the moment of a strike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Blow {
    /// Its lowest and its highest pitch in hertz, where it is 3 dB down.
    pub(crate) band: [f64; 2],
    /// The time in seconds in which it rises by 63%.
    pub(crate) rise: f64,
    /// The time in seconds in which it falls by 60 dB, after the last of its strokes.
    pub(crate) fall: f64,
    /// About its mean level where it is loudest, if it rises at once.
    pub(crate) level: f64,
    pub(crate) strokes: Strokes,
}

/// Quick strokes before the last one, as hands make that clap, or teeth under a stick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strokes {
    pub(crate) count: u16,
    /// The seconds from one to the next.
    pub(crate) apart: f64,
    /// The time in seconds in which each of them falls by 60 dB.
    pub(crate) fall: f64,
    /// The same for all of them together, so that each is quieter than the one before.
    pub(crate) together: f64,
}

impl Strokes {
    /// Only the last one.
    pub(crate) const NONE: Self = Self {
        count: 0,
        apart: 0.0,
        fall: 0.0,
        together: f64::INFINITY,
    };
}

/// The gain that gives white noise this mean level in a band.
fn level_in([low, high]: [f64; 2], level: f64) -> f64 {
    /// The mean level of white noise at 48 kHz, whose pitches go up to 24 kHz.
    const WHITE: f64 = 0.577_350_269_189_625_8;
    /// A cut lets as much noise pass as a wall that is so much higher.
    const WIDER: f64 = 1.11;

    let width = math::max(WIDER * high - low / WIDER, 1.0);
    level / (WHITE * (width / 24_000.0).sqrt())
}

/// White noise in a band, which rises and falls. It is as loud at every rate.
#[derive(Debug, Clone)]
pub(crate) struct Burst {
    rate: SampleRate,
    noise: Noise,
    blow: Blow,
    /// The band from which it goes to another one, that one, and how many samples of the way have
    /// passed.
    from: [f64; 2],
    band: [f64; 2],
    passed: usize,
    step: ControlStep,
    cuts: [MovingBand; 2],
    filters: [Filter; 2],
    /// Strokes that are left, and the samples until the next one.
    strokes: u16,
    until: usize,
    /// How far the present stroke has fallen, what is missing of its rise, and how far all of them
    /// have fallen. They shrink with each sample by the factors.
    fallen: f64,
    missing: f64,
    faded: f64,
    fall: f64,
    rise: f64,
    fade: f64,
    /// The multiple of its natural times by which it falls.
    decay: f64,
    /// That for the band of the blow, and the ends of its way to that for the present one.
    usual: f64,
    gain: [f64; 2],
}

impl Burst {
    const CUTS: [FilterKind; 2] = [FilterKind::LowCut, FilterKind::HighCut];

    /// One that is over.
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        let blow = Blow {
            band: [1_000.0; 2],
            rise: 0.0,
            fall: 0.0,
            level: 0.0,
            strokes: Strokes::NONE,
        };
        Self {
            rate,
            noise: Noise::new(Chance::new(0), NoiseColour::White, rate),
            blow,
            from: blow.band,
            band: blow.band,
            passed: 0,
            step,
            cuts: Self::CUTS.map(|kind| MovingBand::new(cut(kind, 1_000.0), rate, step)),
            filters: [Filter::new(1), Filter::new(1)],
            strokes: 0,
            until: 0,
            fallen: 0.0,
            missing: 0.0,
            faded: 0.0,
            fall: 0.0,
            rise: 0.0,
            fade: 0.0,
            decay: 1.0,
            usual: 0.0,
            gain: [0.0; 2],
        }
    }

    /// Begins at the next sample, with a noise that follows from a key. Its band can be another one
    /// than that of the blow.
    pub(crate) fn strike(&mut self, key: u64, blow: &Blow, band: [f64; 2]) {
        self.noise = Noise::new(Chance::new(key), NoiseColour::White, self.rate);
        self.blow = *blow;
        self.usual = level_in(blow.band, blow.level);
        self.from = band;
        self.band = band;
        self.gain = [self.level_in_band(); 2];
        self.follow(band, 1.0, 0.0);
        self.filters.reset();
        self.rise = self.shrink(blow.rise);
        self.faded = if blow.level > 0.0 { 1.0 } else { 0.0 };
        self.strokes = blow.strokes.count;
        self.begin();
    }

    /// The gain for the present band. In a wide one the noise is as loud as in that of the blow. In a
    /// narrow one it is quieter, as it can be wide again a moment later.
    fn level_in_band(&self) -> f64 {
        math::min(level_in(self.band, self.blow.level), self.usual)
    }

    /// Begins a stroke.
    fn begin(&mut self) {
        self.fallen = 1.0;
        self.missing = 1.0;
        self.until = if self.strokes > 0 {
            samples(Seconds(self.blow.strokes.apart), self.rate).max(1)
        } else {
            usize::MAX
        };
        self.pace();
    }

    /// Sets how fast the present stroke falls.
    fn pace(&mut self) {
        let natural = if self.strokes > 0 {
            self.blow.strokes.fall
        } else {
            self.blow.fall
        };
        self.fall = self.shrink(natural * self.decay / TIMES);
    }

    /// Goes to another band in as many samples as a control step has, and falls at another pace: by a
    /// multiple of the natural times, and by 60 dB so often in a second beside that.
    pub(crate) fn follow(&mut self, band: [f64; 2], decay: f64, damped: f64) {
        let part = math::min(number(self.passed) / number(self.step.samples()), 1.0);
        for (from, to) in self.from.iter_mut().zip(self.band) {
            *from += (to - *from) * part;
        }
        self.band = band;
        self.gain[0] += (self.gain[1] - self.gain[0]) * part;
        self.gain[1] = self.level_in_band();
        self.passed = 0;
        let ways = self.from.into_iter().zip(band);
        for ((cuts, kind), (before, now)) in self.cuts.iter_mut().zip(Self::CUTS).zip(ways) {
            cuts.begin(cut(kind, before), cut(kind, now));
        }
        self.decay = decay;
        self.pace();
        let together = seconds(self.blow.strokes.together * decay, damped);
        self.fade = self.shrink(together / TIMES);
    }

    /// What is left after each sample of something that falls to 37% in this time. Without any time,
    /// nothing is left.
    fn shrink(&self, seconds: f64) -> f64 {
        math::exp(-1.0 / math::max(seconds * f64::from(self.rate.hz()), 1e-3))
    }

    pub(crate) fn is_over(&self) -> bool {
        self.faded == 0.0
    }

    /// How loud it is by now, as a mean level.
    pub(crate) fn level(&self) -> f64 {
        self.blow.level * self.fallen * self.faded
    }

    /// Adds the next samples to what is there. `memory` is memory for them.
    pub(crate) fn add_to<S: Sample>(&mut self, sound: &mut [S], memory: &mut [S]) {
        if self.is_over() {
            return;
        }
        let noise = &mut memory[..sound.len()];
        self.noise.process(noise);
        for (filter, cuts) in self.filters.iter_mut().zip(&self.cuts) {
            filter.process(cuts.line(), self.passed, [&mut *noise]);
        }
        let ([from, to], step) = (self.gain, number(self.step.samples()));
        for (sample, noise) in sound.iter_mut().zip(noise) {
            self.passed += 1;
            let gain = from + (to - from) * math::min(number(self.passed) / step, 1.0);
            self.missing *= self.rise;
            let level = gain * self.faded * self.fallen * (1.0 - self.missing);
            *sample += *noise * S::from_f64(level);
            self.fallen *= self.fall;
            self.faded *= self.fade;
            self.until -= 1;
            if self.until == 0 {
                self.strokes -= 1;
                self.begin();
            }
        }
    }
}

impl Memory for Burst {
    fn reset(&mut self) {
        self.filters.reset();
        self.faded = 0.0;
    }

    fn end_step(&mut self) -> bool {
        /// -180 dB is below the last digit of an `f32` at full scale. Further down, noise would only
        /// cost time.
        const GONE: f64 = 1e-9;

        // Together with 1 it is nothing, and numbers next to 0 are slow on some processors.
        if self.missing < 1e-17 {
            self.missing = 0.0;
        }
        if self.faded < GONE || (self.strokes == 0 && self.faded * self.fallen < GONE) {
            self.reset();
        }
        self.is_over()
    }
}

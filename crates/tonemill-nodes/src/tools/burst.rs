//! Short noise, as of a stick, wires or beads.

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::filter::{Band, Filter, FilterKind, MovingBand, process_all};
use super::memory::Memory;
use super::noise::{Noise, NoiseColour};
use super::{TIMES, number, whole};

/// How a [`Burst`] of noise sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    /// Its lowest and its highest pitch in hertz, where it is 3 dB down.
    pub band: [f64; 2],
    /// The time in seconds in which it rises by 63%.
    pub rise: f64,
    /// The time in seconds in which it falls by 60 dB, after the last of its strokes.
    pub fall: f64,
    /// About its mean level where it is loudest, if it rises at once.
    pub level: f64,
    /// What comes before the last stroke.
    pub strokes: Strokes,
}

/// Quick strokes before the last one, as hands make that clap, or teeth under a stick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strokes {
    /// How many they are.
    pub count: u16,
    /// The seconds from one to the next.
    pub apart: f64,
    /// The time in seconds in which each of them falls by 60 dB.
    pub fall: f64,
    /// The same for all of them together, so that each is quieter than the one before.
    pub together: f64,
}

/// What a further blow does to a [`Burst`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reblow {
    /// The share that stays of the present noise, as whatever strikes damps as well.
    pub stays: f64,
    /// The level against that of the prepared blow.
    pub level: f64,
    /// The share of that, from 0 to 1, that is missing at first and comes in the time of the rise.
    pub missing: f64,
}

impl Strokes {
    /// Only the last one.
    pub const NONE: Self = Self {
        count: 0,
        apart: 0.0,
        fall: 0.0,
        together: f64::INFINITY,
    };
}

/// The gain that gives white noise this mean level in a band.
pub(crate) fn level_in([low, high]: [f64; 2], level: f64) -> f64 {
    /// The mean level of white noise at 48 kHz, whose pitches go up to 24 kHz.
    const WHITE: f64 = 0.577_350_269_189_625_8;
    /// A cut lets as much noise pass as a wall that is so much higher.
    const WIDER: f64 = 1.11;

    let width = math::max(WIDER * high - low / WIDER, 1.0);
    level / (WHITE * (width / 24_000.0).sqrt())
}

/// White noise in a band, which rises and falls, as of a stick, wires or beads.
///
/// It follows from its [`Chance`] and is as loud at every sample rate. Its band and its falls can move
/// while it sounds.
///
/// ```
/// # use tonemill_core::chance::Chance;
/// # use tonemill_core::{ControlStep, SampleRate};
/// # use tonemill_nodes::tools::{Blow, Burst, Memory, Strokes};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let mut burst = Burst::new(rate, ControlStep::for_rate(rate));
/// let clap = Blow {
///     band: [700.0, 5_000.0],
///     rise: 0.000_1,
///     fall: 0.2,
///     level: 0.1,
///     strokes: Strokes { count: 3, apart: 0.01, fall: 0.02, together: f64::INFINITY },
/// };
/// let chance = Chance::new(7); // In a node, `stretch.chance().of_note(voice.note())`.
/// burst.strike(chance, &clap, clap.band);
/// let mut sound = [0.0_f32; 32];
/// burst.add_to(&mut sound);
///
/// // At the end of each control step, to learn when it is over.
/// assert!(!burst.end_step());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Burst {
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
    #[must_use]
    pub fn new(rate: SampleRate, step: ControlStep) -> Self {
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
            cuts: Self::CUTS.map(|kind| MovingBand::new(Band::cut(kind, 1_000.0), rate, step)),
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

    /// Begins at the next sample, with a noise that follows from chance. Its band can be another one
    /// than that of the blow.
    pub fn strike(&mut self, chance: Chance, blow: &Blow, band: [f64; 2]) {
        self.prepare(blow, band);
        let whole = Reblow {
            stays: 0.0,
            level: 1.0,
            missing: 1.0,
        };
        self.restrike(chance, whole);
    }

    /// Gets ready for a blow without a sound, for [`restrike`](Self::restrike) to add it.
    pub fn prepare(&mut self, blow: &Blow, band: [f64; 2]) {
        self.blow = *blow;
        self.usual = level_in(blow.band, blow.level);
        self.from = band;
        self.band = band;
        self.gain = [self.level_in_band(); 2];
        self.go_to(band, 1.0, 0.0);
        self.filters.reset();
        self.rise = self.shrink(blow.rise);
        self.faded = 0.0;
        self.strokes = blow.strokes.count;
        self.begin();
        self.fallen = 0.0;
    }

    /// Adds a further blow at the next sample. Its noise, which follows from chance, takes the place
    /// of the present one, as nobody can tell them apart, and is as loud as both of them would be
    /// together.
    ///
    /// The blow has to be there from [`prepare`](Self::prepare) or [`strike`](Self::strike) before, or this
    /// is silent. What of its [`Strokes`] comes before the last one does not come again.
    pub fn restrike(&mut self, chance: Chance, blow: Reblow) {
        /// What is left counts as nothing below this share of the new blow, which hides that it ends.
        const HIDDEN: f64 = 1e-3;

        let Reblow {
            stays,
            level,
            missing,
        } = blow;
        self.noise = Noise::new(chance, NoiseColour::White, self.rate);
        let both = |one: f64, other: f64| (one * one + other * other).sqrt();
        let before = stays * self.fallen * self.faded;
        // Otherwise the blow would begin with what the filters still hold of the last noise.
        if before < HIDDEN * level {
            self.filters.reset();
        }
        let present = both(before * (1.0 - self.missing), level * (1.0 - missing));
        self.fallen = both(before, level);
        self.faded = f64::from(self.blow.level > 0.0);
        self.missing = if self.fallen > 0.0 {
            1.0 - present / self.fallen
        } else {
            0.0
        };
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
            whole((self.blow.strokes.apart * f64::from(self.rate.hz())).round()).max(1)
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
    /// multiple `decay` of the times of its blow, and beside that by 60 dB `damped` times in a second.
    pub fn go_to(&mut self, band: [f64; 2], decay: f64, damped: f64) {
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
            cuts.begin(Band::cut(kind, before), Band::cut(kind, now));
        }
        self.decay = decay;
        self.pace();
        let together = 1.0 / (1.0 / (self.blow.strokes.together * decay) + damped);
        self.fade = self.shrink(together / TIMES);
    }

    /// What is left after each sample of something that falls to 37% in this time. Without any time,
    /// nothing is left.
    fn shrink(&self, seconds: f64) -> f64 {
        math::exp(-1.0 / math::max(seconds * f64::from(self.rate.hz()), 1e-3))
    }

    /// Whether nothing is left of it.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.faded == 0.0
    }

    /// How loud it is by now, as a mean level.
    #[must_use]
    pub fn level(&self) -> f64 {
        self.blow.level * self.fallen * self.faded
    }

    /// Adds the next samples to what is there.
    pub fn add_to<S: Sample>(&mut self, sound: &mut [S]) {
        if self.is_over() {
            return;
        }
        let ([from, to], step) = (self.gain, number(self.step.samples()));
        for sound in sound.chunks_mut(32) {
            let mut noise = [S::ZERO; 32];
            let noise = &mut noise[..sound.len()];
            self.noise.process(noise);
            let [low, high] = self.filters.each_mut();
            let [low_cut, high_cut] = self.cuts.each_ref().map(MovingBand::line);
            process_all(
                [(low, low_cut), (high, high_cut)],
                self.passed,
                [&mut *noise],
            );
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

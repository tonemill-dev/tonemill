//! How a value moves from the start of a note to its end.

use tonemill_core::{Line, Sample, SampleRate, math};

use super::memory::{Memory, QUIETEST};
use super::voices::Voices;

/// How deep the exponentials reach that an attack follows, and what falls: by a factor of *e* to the
/// power of this. The second is the logarithm of 1,000, which is 60 dB.
pub(crate) const RISE: f64 = 1.5;
pub(crate) const FALL: f64 = 6.907_755;

/// How long the parts of an [`Envelope`] take, in seconds. One that is not a number, or below 0, is
/// 0.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct EnvelopeTimes {
    /// From the start to the highest level, which is 1. The way there slows down before it arrives,
    /// as when a capacitor is charged.
    ///
    /// It can be as short as you like, and with 0 the first sample has the highest level. That is
    /// right for a tone whose first sample is 0, and for the hit of a drum. A tone that starts
    /// elsewhere in its cycle, as with a phase by chance, jumps there from silence, which clicks. It
    /// needs [`SHORTEST`](Self::SHORTEST) at least. A note that starts from a level above 0 takes so
    /// long in any case.
    pub attack: f64,
    /// From there to the level that lasts while the note is held. What is left of the way falls
    /// evenly by 60 dB, and only then faster, so that it arrives. It takes at least
    /// [`SHORTEST`](Self::SHORTEST).
    pub decay: f64,
    /// From the end of the note to silence. It falls as the decay does, and is never shorter either.
    pub release: f64,
}

impl EnvelopeTimes {
    /// One millisecond. A level that moves faster is heard as a click.
    pub const SHORTEST: f64 = 0.001;

    /// The same for an envelope with a value for each sample of this rate.
    ///
    /// It is meant to be computed once for each control step in which a time has moved, for all
    /// voices together.
    #[must_use]
    pub fn rates(&self, rate: SampleRate) -> EnvelopeRates {
        let long = |seconds| math::max(seconds, Self::SHORTEST);
        let attack = |seconds| Bend::new(RISE, seconds, rate);
        let fall = |seconds| Bend::new(FALL, seconds, rate);
        EnvelopeRates {
            attack: attack(long(self.attack)),
            short_attack: if self.attack >= Self::SHORTEST {
                None
            } else {
                Some(attack(self.attack))
            },
            decay: fall(long(self.decay)),
            release: fall(long(self.release)),
            // Almost straight.
            fade: Bend::new(0.01, Voices::FADE_SECONDS, rate),
        }
    }
}

/// [`EnvelopeTimes`] at a sample rate.
///
/// When they change, what is under way goes on from where it stands, in its new time. So the level
/// never jumps, even if a time becomes 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvelopeRates {
    attack: Bend,
    /// Only for notes that start from silence with it.
    short_attack: Option<Bend>,
    decay: Bend,
    release: Bend,
    fade: Bend,
}

/// A way from 1 to 0 in a given time, along an exponential that would end below 0.
///
/// The exponential itself goes from 1 to `rest / (1 + rest)`. So each value is the one before times
/// a factor, and only the factor depends on the time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bend {
    rest: f64,
    factor: f64,
}

impl Bend {
    /// For a way that falls by a factor of *e* to the power of `depth`.
    fn new(depth: f64, seconds: f64, rate: SampleRate) -> Self {
        let samples = math::max(seconds * f64::from(rate.hz()), 0.0);
        Self {
            rest: 1.0 / (math::exp(depth) - 1.0),
            factor: math::exp(-depth / samples),
        }
    }
}

/// Where an [`Envelope`] is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Part {
    #[default]
    Rest,
    Attack,
    /// It keeps its time to the end, as a change would jump.
    ShortAttack(Bend),
    Decay,
    Sustain,
    Release,
    Fade,
}

/// The level of one voice from its start to its end: attack, decay, sustain and release, with a value
/// for each sample.
///
/// Every part begins at the level where the one before stands, so nothing jumps, whenever a note ends,
/// a voice is taken away or a time changes. Only a note that starts from silence may do so, with an
/// [attack](EnvelopeTimes::attack) of 0. An envelope is a small value, and moves with its voice by a
/// copy.
///
/// A note that is held at a level of 0 is silent, but not over. It comes back with its level. So a
/// voice is [free](Voices::free) once its envelope [is over](Self::is_over), and until then it can be
/// left out while [`end_step`](Memory::end_step) tells that it is silent and the level stands still at
/// 0. A node whose notes are held must not rest unless it does.
///
/// ```
/// # use tonemill_core::{ControlStep, Line, SampleRate};
/// # use tonemill_nodes::tools::{Envelope, EnvelopeTimes, Memory};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let step = ControlStep::for_rate(rate);
/// let times = EnvelopeTimes { attack: 0.001, decay: 0.2, release: 0.5 };
///
/// // For each control step, and shared by all voices.
/// let (rates, sustain) = (times.rates(rate), Line::new(0.5, 0.5, step));
///
/// let mut envelope = Envelope::default();
/// envelope.start();
/// let mut levels = [0.0_f32; 32];
/// envelope.process(&rates, sustain, 0, &mut levels);
/// envelope.release();
///
/// // At the end of each control step:
/// envelope.end_step();
/// assert!(!envelope.is_over());
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Envelope {
    part: Part,
    /// The level at the last sample.
    level: f64,
    /// The level at which this part began.
    from: f64,
    /// The exponential of this part at the last sample.
    value: f64,
}

impl Envelope {
    /// One at its full level that begins to [fade](Self::fade), for sound that has no envelope and has
    /// to give way.
    #[must_use]
    pub const fn fading() -> Self {
        Self {
            part: Part::Fade,
            level: 1.0,
            from: 1.0,
            value: 1.0,
        }
    }

    /// Starts a note, from the present level, which is 0 for a new envelope.
    pub fn start(&mut self) {
        self.begin(Part::Attack);
    }

    /// Ends the note, in whatever part it is. One that has ended already goes on as it was.
    pub fn release(&mut self) {
        if !matches!(self.part, Part::Rest | Part::Release | Part::Fade) {
            self.begin(Part::Release);
        }
    }

    /// Fades to silence within [`Voices::FADE_SECONDS`], whatever the times say, because another note
    /// needs the voice. The fade begins and ends softly.
    pub fn fade(&mut self) {
        if !matches!(self.part, Part::Rest | Part::Fade) {
            self.begin(Part::Fade);
        }
    }

    /// The level at the last sample that was computed.
    #[must_use]
    pub const fn level(&self) -> f64 {
        self.level
    }

    /// Whether the note has ended and nothing is left of it.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.part == Part::Rest
    }

    /// Whether it is on its way up.
    pub(crate) const fn is_rising(&self) -> bool {
        matches!(self.part, Part::Attack | Part::ShortAttack(_))
    }

    /// Whether it is in the same part as at another moment of the same note.
    pub(crate) fn is_in_part_of(&self, other: &Self) -> bool {
        std::mem::discriminant(&self.part) == std::mem::discriminant(&other.part)
    }

    fn begin(&mut self, part: Part) {
        *self = Self {
            part,
            level: self.level,
            from: self.level,
            value: 1.0,
        };
    }

    /// Writes the level at each sample of a stretch, which begins at sample `first` of the control
    /// step. `sustain` is the level that lasts while the note is held.
    pub fn process<S: Sample>(
        &mut self,
        rates: &EnvelopeRates,
        sustain: Line<f64>,
        first: usize,
        levels: &mut [S],
    ) {
        // As long as no sample has been computed.
        if self.part == Part::Attack && self.from == 0.0 && self.value >= 1.0 {
            self.part = rates.short_attack.map_or(self.part, Part::ShortAttack);
        }
        let mut ends = [0.0; 32];
        for (part, levels) in levels.chunks_mut(ends.len()).enumerate() {
            let ends = &mut ends[..levels.len()];
            sustain.write(first + part * 32, ends);
            let mut done = 0;
            while done < levels.len() {
                done += self.run(rates, &ends[done..], &mut levels[done..]);
            }
        }
    }

    /// Computes at least one sample, all in the same part, and tells how many.
    fn run<S: Sample>(
        &mut self,
        rates: &EnvelopeRates,
        sustain: &[f64],
        levels: &mut [S],
    ) -> usize {
        let samples = levels.len();
        let levels = levels.iter_mut().zip(sustain);
        let (bend, next) = match self.part {
            Part::Attack => (rates.attack, Part::Decay),
            Part::ShortAttack(bend) => (bend, Part::Decay),
            Part::Decay => (rates.decay, Part::Sustain),
            Part::Release => (rates.release, Part::Rest),
            Part::Fade => (rates.fade, Part::Rest),
            Part::Sustain | Part::Rest => {
                let is_held = self.part == Part::Sustain;
                for (level, sustain) in levels {
                    self.level = if is_held { *sustain } else { 0.0 };
                    *level = S::from_f64(self.level);
                }
                return samples;
            }
        };
        let (mut value, scale) = (self.value, 1.0 + bend.rest);
        for (sample, (level, sustain)) in levels.enumerate() {
            value *= bend.factor;
            let way = value * scale - bend.rest;
            // The rounding of a way of many hours is far smaller than this.
            let has_arrived = way < 1e-9;
            let way = if has_arrived { 0.0 } else { way };
            self.level = match self.part {
                Part::Attack | Part::ShortAttack(_) => 1.0 + (self.from - 1.0) * way,
                Part::Decay => *sustain + (self.from - *sustain) * way,
                Part::Fade => self.from * way * way * (3.0 - 2.0 * way),
                _ => self.from * way,
            };
            *level = S::from_f64(self.level);
            if has_arrived {
                self.begin(next);
                return sample + 1;
            }
        }
        self.value = value;
        samples
    }
}

impl Memory for Envelope {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// Silent when the note is over, and while it is held at a level of 0.
    fn end_step(&mut self) -> bool {
        // The level by which the note goes on follows from the next sustain.
        for level in [&mut self.level, &mut self.from] {
            *level = if level.is_finite() { *level } else { 0.0 };
        }
        let is_silent = self.level.abs() < QUIETEST;
        match self.part {
            Part::Rest | Part::Release | Part::Fade if is_silent => {
                self.reset();
                true
            }
            Part::Sustain => is_silent,
            _ => false,
        }
    }
}

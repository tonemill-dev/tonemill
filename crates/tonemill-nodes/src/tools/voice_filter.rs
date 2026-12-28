//! The filters of voices, each of which moves in its own way, computed side by side.

use std::f64::consts::{PI, SQRT_2, TAU};

use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::filter::{Gains, Parts, Power, Response};
use super::memory::{Memory, QUIETEST, settle};
use super::number;

/// What a [`VoiceFilter`] lets through.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Pass {
    /// What lies below its frequency.
    #[default]
    Low,
    /// What lies around it. Each side falls half as steeply as the slope says.
    Band,
    /// What lies above it.
    High,
}

/// How steeply a [`VoiceFilter`] takes away the rest.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Slope {
    /// By 12 dB for each octave.
    Db12,
    /// By 24 dB for each octave.
    #[default]
    Db24,
}

/// The damping of the two sections of a filter of fourth order that raises nothing.
const STEEP: [f64; 2] = [1.847_759_065_022_573_5, 0.765_366_864_730_179_6];
/// By how much the damping of a filter grows with the power that rings in it, at full resonance.
const LIMIT: f64 = 0.1;
/// Up to this power, a filter is as damped as its resonance says.
const FREE: f64 = 0.4;
/// The power of the tone that a filter has by itself at full resonance.
const OWN_TONE: f64 = 0.5;

/// The description of a [`VoiceFilter`], as on an analog device. It is the same at every sample rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceBand {
    /// What it lets through.
    pub pass: Pass,
    /// How steep it is.
    pub slope: Slope,
    /// Its frequency in hertz, held between 5 and 100,000.
    pub hertz: f64,
    /// How much it raises what lies at its frequency, from 0 to 1. With 0 nothing is raised, and with
    /// 1 the filter sounds by itself, at its frequency.
    ///
    /// For 24 dB, the peak has a `q` of 3.7 at 0.5 and of 41 at 0.9, and for 12 dB about half of that.
    /// The louder it rings the more it is damped, so that no resonance gets much louder than the sound
    /// itself.
    pub resonance: f64,
}

impl VoiceBand {
    /// The filter at a sample rate.
    ///
    /// Its curve stays within 0.5 dB of the analog one up to 20 kHz, at rates from 88.2 kHz up.
    #[must_use]
    pub fn response(&self, rate: SampleRate) -> VoiceResponse {
        /// The seconds in which the power follows. In less, the beats between harmonics would bend
        /// the sound more, and in much more, a loud tone would swing before it is held.
        const FOLLOWS: f64 = 0.001;
        /// How often the power is looked at in a second, at least. The beats of tones that are heard
        /// are far too slow to fold back at this rate.
        const LOOKS: u32 = 88_200;

        let every = 1 << (rate.hz() / LOOKS).checked_ilog2().unwrap_or(0);
        let resonance = self.resonance();
        let turn = TAU * self.hertz() / f64::from(rate.hz());
        let (first, widest) = match self.slope {
            Slope::Db12 => (PASSING, SQRT_2),
            Slope::Db24 => (self.section(rate, STEEP[0], STEEP[0]), STEEP[1]),
        };
        VoiceResponse {
            first,
            second: self.section(rate, self.own_damping(), widest),
            // Damping takes this share of what rings with each radian.
            limit: self.limit() * resonance * resonance * turn,
            follow: 1.0 / (1.0 + FOLLOWS * f64::from(rate.hz()) / number(every)),
            every,
            is_steep: self.slope == Slope::Db24,
        }
    }

    fn hertz(&self) -> f64 {
        math::min(math::max(self.hertz, 5.0), 100_000.0)
    }

    fn resonance(&self) -> f64 {
        math::min(math::max(self.resonance, 0.0), 1.0)
    }

    /// By how much the damping grows with power. At high frequencies, where a tone grows and fades
    /// faster than its power is followed, it is less: else the level would swing.
    fn limit(&self) -> f64 {
        LIMIT * math::min(2_000.0 / math::max(self.hertz, 1.0), 1.0)
    }

    /// The damping of the section that resonates, but for what the power in it adds. At the end of
    /// the way there is less than none.
    fn own_damping(&self) -> f64 {
        const BELOW_NONE: f64 = 0.03;

        let widest = match self.slope {
            Slope::Db12 => SQRT_2,
            Slope::Db24 => STEEP[1],
        };
        let left = 1.0 - self.resonance();
        let grows = math::max(1.0 - left / BELOW_NONE, 0.0);
        widest * left * left.sqrt() - self.limit() * (OWN_TONE - FREE) * grows
    }

    /// The power of the tone that it has by itself, or 0.
    fn own_power(&self) -> f64 {
        let damping = self.own_damping();
        if damping < 0.0 {
            FREE - damping / self.limit()
        } else {
            0.0
        }
    }

    /// One section with this damping. Around its frequency, a band passes as much as if it had the
    /// `widest` one: so it gets louder there with less damping, as the others do.
    ///
    /// Its poles are where the samples of the analog answer have them. What passes is right at 0 Hz,
    /// at the top of what can be heard and an octave below. [`Band::response`](super::Band::response)
    /// comes a little closer, and takes ten times as long, which counts here: every voice needs
    /// two of these in each control step.
    fn section(&self, rate: SampleRate, damping: f64, widest: f64) -> Gains {
        /// With less, a tone fades more slowly or grows, and nothing else changes.
        const LEAST: f64 = 0.02;

        let hz = f64::from(rate.hz());
        let hertz = self.hertz();
        let some = math::max(damping, LEAST);
        let below = Power::sampled(TAU * hertz / hz, some);
        let analog = match self.pass {
            Pass::Low => Power([1.0, 0.0, 0.0]),
            Pass::Band => Power([0.0, widest * widest, 0.0]),
            Pass::High => Power([0.0, 0.0, 1.0]),
        };
        let analog_below = Power::new(1.0, some, 1.0);
        let top = math::min(20_000.0, 0.4 * hz);
        // What it takes at a frequency, but for the part at 0 Hz, over the square of the tangent.
        let wanted = |frequency: f64| {
            let place = (frequency / hertz) * (frequency / hertz);
            let tangent = math::tan(PI * frequency / hz);
            let x = tangent * tangent;
            let power = analog.at(place) / analog_below.at(place) * below.at(x);
            (x, (power - analog.0[0]) / x)
        };
        let (x, at_top) = wanted(top);
        let (first, second) = if self.pass == Pass::High {
            // So that it falls by 12 dB for each octave all the way down.
            (0.0, at_top / x)
        } else {
            let (middle, at_middle) = wanted(0.5 * top);
            let second = math::max((at_top - at_middle) / (x - middle), 0.0);
            (at_top - second * x, second)
        };
        let above = Power([analog.0[0], first, second]);
        let mut parts = Parts::of(&Response { above, below });
        parts.damping *= damping / some;
        parts.gains()
    }
}

/// Gains that leave the sound as it is.
const PASSING: Gains = Gains {
    own: 1.0,
    cross: 0.0,
    through: 0.0,
    mix: [1.0, 0.0, 0.0],
};

/// A [`VoiceFilter`] at one moment, for one sample rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceResponse {
    first: Gains,
    /// The one that resonates.
    second: Gains,
    /// Which share of what rings each sample takes away, for each unit of power beyond [`FREE`].
    limit: f64,
    /// How far the power goes toward that of each sample at which it is looked at, and every how many
    /// samples that is: a power of two.
    follow: f64,
    every: usize,
    is_steep: bool,
}

/// The way of a [`VoiceResponse`] through one control step, or from any sample of it on.
///
/// What a filter multiplies its states with goes in straight lines. Between two filters that lose
/// power, all others lose power as well, so nothing can grow on the way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceResponseLine {
    /// For each number of a section, its value at the start of the step and what each sample adds.
    first: [[f64; 2]; 6],
    second: [[f64; 2]; 6],
    limit: [f64; 2],
    follow: f64,
    every: usize,
    is_steep: bool,
}

impl VoiceResponseLine {
    /// The way that leaves from a response right before sample `first` of a control step, and arrives
    /// at the other one with its last sample.
    #[must_use]
    pub fn new(from: VoiceResponse, to: VoiceResponse, first: usize, step: ControlStep) -> Self {
        let left = number(step.samples().saturating_sub(first).max(1));
        let line = |from: f64, to: f64| {
            let slope = (to - from) / left;
            [from - slope * number(first), slope]
        };
        let lines = |from: Gains, to: Gains| {
            let (from, to) = (from.all(), to.all());
            std::array::from_fn(|part| line(from[part], to[part]))
        };
        Self {
            first: lines(from.first, to.first),
            second: lines(from.second, to.second),
            limit: line(from.limit, to.limit),
            follow: to.follow,
            every: to.every,
            is_steep: to.is_steep,
        }
    }

    /// The response right before sample `place` of the control step.
    #[must_use]
    pub fn at(&self, place: usize) -> VoiceResponse {
        let there = |[from, slope]: [f64; 2]| from + slope * number(place);
        let gains = |line: &[[f64; 2]; 6]| {
            let [own, cross, through, direct, first, second] = line.map(there);
            Gains {
                own,
                cross,
                through,
                mix: [direct, first, second],
            }
        };
        VoiceResponse {
            first: gains(&self.first),
            second: gains(&self.second),
            limit: there(self.limit),
            follow: self.follow,
            every: self.every,
            is_steep: self.is_steep,
        }
    }

    fn is_still(&self) -> bool {
        let mut lines = self.first.iter().chain(&self.second).chain([&self.limit]);
        lines.all(|[_, slope]| *slope == 0.0)
    }
}

impl Gains {
    const fn all(self) -> [f64; 6] {
        let [direct, first, second] = self.mix;
        [self.own, self.cross, self.through, direct, first, second]
    }
}

/// The filter of one channel of a voice: low, band or high pass with two or four poles, and a
/// resonance up to a tone of its own.
///
/// All voices of an instrument have the same task, but each at another frequency. Computed
/// [side by side](Self::process_all), four of them take hardly longer than one, which counts at the high
/// rates that a drive needs.
///
/// It is a small value, and moves with its voice by a copy.
///
/// ```
/// # use tonemill_core::{ControlStep, SampleRate};
/// # use tonemill_nodes::tools::{
/// #     Memory, Pass, Slope, VoiceBand, VoiceFilter, VoiceFilterPart, VoiceResponseLine,
/// # };
/// let rate = SampleRate::new(96_000).expect("a valid rate");
/// let step = ControlStep::for_rate(rate);
/// let band = |hertz| VoiceBand { pass: Pass::Low, slope: Slope::Db24, hertz, resonance: 0.4 };
///
/// // Two voices, whose filters open during this control step.
/// let mut filters = [VoiceFilter::default(); 2];
/// let lines = [200.0, 300.0].map(|hertz| {
///     let [from, to] = [hertz, 1.1 * hertz].map(|hertz| band(hertz).response(rate));
///     VoiceResponseLine::new(from, to, 0, step)
/// });
/// let mut sounds = [[0.5_f32; 64]; 2];
/// let parts = filters.iter_mut().zip(&lines).zip(&mut sounds);
/// let parts = parts.map(|((filter, line), sound)| VoiceFilterPart { filter, line, sound });
/// VoiceFilter::process_all(parts, 0);
///
/// // At the end of each control step:
/// for filter in &mut filters {
///     filter.end_step();
/// }
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct VoiceFilter {
    /// Two for each section.
    states: [[f64; 2]; 2],
    /// The power of what rings, as the square of its peak.
    power: f64,
    /// Which share of what rings each sample takes away, since the power was last looked at.
    taken: f64,
}

/// One [`VoiceFilter`] with what it has to do.
#[derive(Debug)]
pub struct VoiceFilterPart<'a, S> {
    /// The filter.
    pub filter: &'a mut VoiceFilter,
    /// Its way through the control step.
    pub line: &'a VoiceResponseLine,
    /// The sound that it changes.
    pub sound: &'a mut [S],
}

impl VoiceFilter {
    /// Begins anew for a voice that starts. If its filter sounds by itself, it does so from the first
    /// sample on.
    pub fn start(&mut self, band: &VoiceBand) {
        self.reset();
        self.power = band.own_power();
        // Behind a low pass, the tone begins at 0.
        self.states[1][0] = self.power.sqrt();
    }

    /// Whether what is left of the past differs from that of another filter by no more than this.
    pub(crate) fn is_close_to(&self, other: &Self, most: f64) -> bool {
        let all = |filter: &Self| {
            let [[a, b], [c, d]] = filter.states;
            [a, b, c, d, filter.power, filter.taken]
        };
        let mut pairs = all(self).into_iter().zip(all(other));
        pairs.all(|(one, other)| (one - other).abs() <= most)
    }

    /// Filters a stretch of any number of voices, which begins at sample `first` of the control step.
    /// It makes no difference to a bit which of them are computed together, as long as they have the same
    /// rate.
    ///
    /// # Panics
    ///
    /// If the sounds are not equally long.
    pub fn process_all<'a, S: Sample>(
        parts: impl IntoIterator<Item = VoiceFilterPart<'a, S>>,
        first: usize,
    ) {
        let mut parts = parts.into_iter().fuse();
        while let Some(a) = parts.next() {
            match (parts.next(), parts.next(), parts.next()) {
                (Some(b), Some(c), Some(d)) => run([a, b, c, d], first),
                (Some(b), Some(c), None) => {
                    run([a, b], first);
                    run([c], first);
                }
                (Some(b), ..) => run([a, b], first),
                (None, ..) => run([a], first),
            }
        }
    }
}

/// Filters some voices side by side, by the shortest way that suits all of them.
fn run<S: Sample, const LANES: usize>(parts: [VoiceFilterPart<'_, S>; LANES], first: usize) {
    let is_steep = parts.iter().any(|part| part.line.is_steep);
    let moves = !parts.iter().all(|part| part.line.is_still());
    match (is_steep, moves) {
        (false, false) => run_known::<S, LANES, 1, false>(parts, first),
        (false, true) => run_known::<S, LANES, 1, true>(parts, first),
        (true, false) => run_known::<S, LANES, 2, false>(parts, first),
        (true, true) => run_known::<S, LANES, 2, true>(parts, first),
    }
}

/// The numbers of a section for each voice, in the order of [`Gains::all`].
type Lanes<const LANES: usize> = [[f64; LANES]; 6];

fn run_known<S: Sample, const LANES: usize, const SECTIONS: usize, const MOVES: bool>(
    parts: [VoiceFilterPart<'_, S>; LANES],
    first_sample: usize,
) {
    // The last section is the one that resonates.
    let own = |section: usize| section + 2 - SECTIONS;
    let line = |section: usize, part: usize, lane: usize| {
        let line = parts[lane].line;
        [&line.first, &line.second][own(section)][part]
    };
    let numbers = |which: usize| -> [Lanes<LANES>; SECTIONS] {
        std::array::from_fn(|section| {
            std::array::from_fn(|part| std::array::from_fn(|lane| line(section, part, lane)[which]))
        })
    };
    let [from, slopes] = [numbers(0), numbers(1)];
    let mut states: [[[f64; LANES]; 2]; SECTIONS] = std::array::from_fn(|section| {
        std::array::from_fn(|state| {
            std::array::from_fn(|lane| parts[lane].filter.states[own(section)][state])
        })
    });
    let mut power: [f64; LANES] = std::array::from_fn(|lane| parts[lane].filter.power);
    let mut taken: [f64; LANES] = std::array::from_fn(|lane| parts[lane].filter.taken);
    let follow: [f64; LANES] = std::array::from_fn(|lane| parts[lane].line.follow);
    let every = parts.first().map_or(1, |part| part.line.every);
    let limits: [[f64; LANES]; 2] =
        std::array::from_fn(|which| std::array::from_fn(|lane| parts[lane].line.limit[which]));

    let samples = parts.first().map_or(0, |part| part.sound.len());
    let mut filters = parts.map(|part| {
        assert_eq!(part.sound.len(), samples, "samples in a channel");
        (part.filter, part.sound)
    });
    let mut gains = from;
    let mut limit = limits[0];
    for place in 0..samples {
        if MOVES {
            let passed = number(first_sample + place + 1);
            limit = std::array::from_fn(|lane| limits[0][lane] + limits[1][lane] * passed);
            for section in 0..SECTIONS {
                for part in 0..6 {
                    gains[section][part] = std::array::from_fn(|lane| {
                        from[section][part][lane] + slopes[section][part][lane] * passed
                    });
                }
            }
        }
        let mut sound: [f64; LANES] = std::array::from_fn(|lane| filters[lane].1[place].into());
        for section in 0..SECTIONS {
            let [first, second] = &mut states[section];
            let came = sound;
            sound = next(&gains[section], first, second, came);
            if section + 1 == SECTIONS {
                for lane in 0..LANES {
                    first[lane] *= 1.0 - taken[lane];
                }
                if (first_sample + place) % every == 0 {
                    taken = look(first, second, came, &mut power, follow, limit);
                }
            }
        }
        for lane in 0..LANES {
            filters[lane].1[place] = S::from_f64(sound[lane]);
        }
    }
    for (lane, (filter, _)) in filters.iter_mut().enumerate() {
        for section in 0..SECTIONS {
            for state in 0..2 {
                filter.states[own(section)][state] = states[section][state][lane];
            }
        }
        filter.power = power[lane];
        filter.taken = taken[lane];
    }
}

/// One sample of one section, by the trapezoidal rule as in a [`Filter`](super::Filter).
#[inline]
fn next<const LANES: usize>(
    gains: &Lanes<LANES>,
    first: &mut [f64; LANES],
    second: &mut [f64; LANES],
    sound: [f64; LANES],
) -> [f64; LANES] {
    let [own, cross, through, direct, from_first, from_second] = gains;
    std::array::from_fn(|lane| {
        let rest = sound[lane] - second[lane];
        let one = own[lane] * first[lane] + cross[lane] * rest;
        let two = second[lane] + cross[lane] * first[lane] + through[lane] * rest;
        first[lane] = 2.0 * one - first[lane];
        second[lane] = 2.0 * two - second[lane];
        direct[lane] * sound[lane] + from_first[lane] * one + from_second[lane] * two
    })
}

/// Finds out how much to take away of what rings, by how far its power goes beyond [`FREE`].
///
/// The power of a tone alone stands still, so nothing is bent. That of several ones beats at the
/// distance of their frequencies, which makes only tones that belong to the same note. If it were
/// looked at in each control step, it would beat with these as well and add others.
#[inline]
fn look<const LANES: usize>(
    first: &[f64; LANES],
    second: &[f64; LANES],
    sound: [f64; LANES],
    power: &mut [f64; LANES],
    follow: [f64; LANES],
    limit: [f64; LANES],
) -> [f64; LANES] {
    std::array::from_fn(|lane| {
        // What the filter follows is no ringing.
        let across = sound[lane] - second[lane];
        let now = first[lane] * first[lane] + across * across;
        power[lane] += follow[lane] * (now - power[lane]);
        let beyond = power[lane] - FREE;
        let taken = limit[lane] * if beyond > 0.0 { beyond } else { 0.0 };
        // A bad sample can leave any power.
        if taken < 0.5 { taken } else { 0.5 }
    })
}

impl Memory for VoiceFilter {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn end_step(&mut self) -> bool {
        let is_silent = settle(self.states.as_flattened_mut(), QUIETEST);
        let is_silent = settle(std::slice::from_mut(&mut self.power), QUIETEST) & is_silent;
        if is_silent {
            self.taken = 0.0;
        }
        is_silent
    }
}

//! What moves a voice: its note, its envelope, the slow oscillators and the parameters, from one
//! control step to the next.

use std::ops::Range;

use tonemill_core::chance::Chance;
use tonemill_core::{ControlStep, Line, SampleRate, math};

use super::moment::{Moment, Oscillator};
use super::unison::Unison;
use super::{Filtering, SlowWave, Waveform};
use crate::common::is;
use crate::tools::{
    Envelope, EnvelopeRates, Memory, Pass, Slope, SlowPhase, Voice, VoiceBand, number,
};

/// A voice alone, against full scale. Four of the hardest notes that start at once then stay below
/// it, but for one chord in a hundred or so, though the oscillators of each begin nearly in step. Eight
/// at full velocity can pass it by up to 5 dB.
const VOICE_LEVEL: f64 = 0.177;

/// What holds for all voices in a control step, or in a [part](Self::part) of one.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shared {
    pub(super) rate: SampleRate,
    pub(super) step: ControlStep,
    /// When its first sample sounds, counted from the start of the clock.
    pub(super) time: u64,
    /// The parameters at both ends of the step.
    pub(super) moments: [Moment; 2],
    pub(super) slow: [SlowPhase; 2],
    pub(super) slow_waves: [SlowWave; 2],
    /// For notes from silence with an attack as short as the parameter says.
    pub(super) level_rates: EnvelopeRates,
    /// For notes that could click with that.
    pub(super) soft_rates: EnvelopeRates,
    pub(super) filter_rates: EnvelopeRates,
}

impl Shared {
    /// The share of the control step that has passed before one of its samples.
    pub(super) fn share(&self, sample: usize) -> f64 {
        number(sample) / number(self.step.samples())
    }

    /// The parameters before a sample of the control step.
    fn moment(&self, sample: usize) -> Moment {
        let [start, end] = &self.moments;
        if sample == self.step.samples() {
            *end
        } else {
            start.between(end, self.share(sample))
        }
    }

    /// The part of the control step that begins before a sample, as a shorter control step.
    pub(super) fn part(&self, first: usize, step: ControlStep) -> Self {
        if step == self.step {
            return *self;
        }
        let ends = [first, first + step.samples()];
        let shares = ends.map(|sample| self.share(sample));
        Self {
            step,
            time: self.time + first as u64,
            moments: ends.map(|sample| self.moment(sample)),
            slow: self.slow.each_ref().map(|slow| slow.part(shares)),
            ..*self
        }
    }

    /// The same, held where everything stands before a sample.
    pub(super) fn held(&self, sample: usize) -> Self {
        Self {
            moments: [self.moment(sample); 2],
            ..*self
        }
    }

    pub(super) fn line(&self, of: impl Fn(&Moment) -> f64) -> Line<f64> {
        let [start, end] = self.moments.each_ref().map(of);
        Line::new(start, end, self.step)
    }
}

/// What is chosen when a note starts, and stays as it is until it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Chosen {
    pub(super) waves: [Waveform; 2],
    /// Copies in unison.
    pub(super) counts: [usize; 2],
    pub(super) filter: Filtering,
    pub(super) slope: Slope,
    /// Whether it starts at a point of its waves where a level that leaps would click.
    pub(super) is_soft: bool,
    /// Whether the slow oscillators start with the note.
    pub(super) restarts: [bool; 2],
    /// The seconds in which their movement grows to its full depth.
    pub(super) fades: [f64; 2],
    /// What the random waves of these follow from.
    pub(super) slow_chances: [Chance; 2],
}

/// Where a voice stands at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Aim {
    /// The frequency of both oscillators.
    pub(super) hertz: [f64; 2],
    pub(super) widths: [f64; 2],
    /// Where each oscillator is between the two waves.
    pub(super) positions: [f64; 2],
    /// The share of its level that the envelope leaves each oscillator.
    pub(super) heard: [f64; 2],
    /// How far the second oscillator swings the first one.
    pub(super) swing: f64,
    pub(super) level: f64,
    /// The frequency of the filter in hertz.
    pub(super) cutoff: f64,
}

impl Aim {
    fn on_way(&self, other: &Self, share: f64) -> Self {
        if is(share, 1.0) {
            return *other;
        }
        let way = |from: f64, to: f64| from + (to - from) * share;
        let ways = |from: [f64; 2], to: [f64; 2]| [way(from[0], to[0]), way(from[1], to[1])];
        Self {
            hertz: ways(self.hertz, other.hertz),
            widths: ways(self.widths, other.widths),
            positions: ways(self.positions, other.positions),
            heard: ways(self.heard, other.heard),
            swing: way(self.swing, other.swing),
            level: way(self.level, other.level),
            cutoff: way(self.cutoff, other.cutoff),
        }
    }
}

/// The movement of one voice.
#[derive(Debug, Clone, Copy)]
pub(super) struct Motion {
    /// The note as it was at the latest event.
    pub(super) voice: Voice,
    pub(super) chosen: Chosen,
    /// How hard the note was struck with which the voice started.
    velocity: f64,
    /// The sample at which it started.
    started: u64,
    /// Where each slow oscillator was when the voice started, if it starts with the note.
    began: [Option<f64>; 2],
    /// What pressure and timbre still had of the note from which this one has taken over, at a sample since
    /// then.
    left: [f64; 2],
    left_at: u64,
    /// The envelope for all but the level of the note, before sample `since` of the control step.
    envelope: Envelope,
    since: usize,
    /// The same at the end of the control step, if nothing happens until then.
    later: Envelope,
    /// For how many samples from `since` on lines would do, if not until then.
    bends_after: Option<usize>,
    /// Whether it goes through this control step in parts. Each is to it a control step of its own.
    pub(super) is_in_parts: bool,
    /// Lines through these reach each sample from `since` on.
    pub(super) ends: [Aim; 2],
    pub(super) unison: [[Unison; 2]; 2],
}

impl Motion {
    /// A voice that starts before `sample` of a control step.
    pub(super) fn new(voice: Voice, chosen: Chosen, shared: &Shared, sample: usize) -> Self {
        let share = shared.share(sample);
        let began = [0, 1]
            .map(|slow: usize| chosen.restarts[slow].then(|| shared.slow[slow].alone_at(share)));
        let unison = [0, 1].map(|end: usize| {
            let oscillators = &shared.moments[end].oscillators;
            [0, 1].map(|which: usize| {
                let Oscillator { detune, spread, .. } = oscillators[which];
                Unison::new(chosen.counts[which], detune, spread)
            })
        });
        let mut envelope = Envelope::default();
        envelope.start();
        let nowhere = Aim {
            hertz: [0.0; 2],
            widths: [0.0; 2],
            positions: [0.0; 2],
            heard: [0.0; 2],
            swing: 0.0,
            level: 0.0,
            cutoff: 0.0,
        };
        let mut motion = Self {
            voice,
            chosen,
            velocity: voice.note().velocity().get(),
            started: shared.time + sample as u64,
            began,
            left: [0.0; 2],
            left_at: 0,
            envelope,
            since: sample,
            later: envelope,
            bends_after: None,
            is_in_parts: false,
            ends: [nowhere; 2],
            unison,
        };
        let start = motion.aim(shared, sample, 0.0);
        motion.ends = [start; 2];
        motion.go(shared, sample);
        motion
    }

    /// Ends the note before a sample. [`change`](Self::change) has to follow, as the voice is no
    /// longer held.
    pub(super) fn release(&mut self, shared: &Shared, sample: usize) {
        self.run_to(shared, sample);
        self.envelope.release();
    }

    /// Takes over with another note, without an attack.
    pub(super) fn go_on(&mut self, voice: &Voice, shared: &Shared, sample: usize) {
        let time = shared.time + sample as u64;
        let of = |voice: &Voice| [voice.note().pressure(time), voice.note().timbre(time)];
        let (before, now) = (of(&self.voice), of(voice));
        self.left = self.left(shared, time);
        self.left_at = time;
        for (left, (before, now)) in self.left.iter_mut().zip(before.into_iter().zip(now)) {
            *left += before.get() - now.get();
        }
    }

    /// What is left of the note before at a time. It fades with each sample, so that it does not leap where a
    /// control step is cut into parts.
    fn left(&self, shared: &Shared, time: u64) -> [f64; 2] {
        /// The seconds in which it falls by a factor of *e*.
        const LEAVES: f64 = 0.01;

        if self.left.iter().all(|left| *left == 0.0) {
            return self.left;
        }
        let passed = seconds(shared, self.left_at, time);
        let stays = math::exp(-passed / LEAVES);
        self.left.map(|left| left * stays)
    }

    /// Begins a control step.
    pub(super) fn begin_step(&mut self, shared: &Shared) {
        let left = self.left(shared, shared.time);
        self.left = left.map(|left| if left.abs() < 1e-4 { 0.0 } else { left });
        self.left_at = shared.time;
        self.later.end_step();
        self.arrive();
        self.is_in_parts = false;
    }

    /// Stands at the end of a control step or of a part of one, where the next one begins.
    pub(super) fn arrive(&mut self) {
        self.envelope = self.later;
        self.since = 0;
        self.ends[0] = self.ends[1];
        self.unison[0] = self.unison[1];
    }

    /// Stands before a sample, where another part begins.
    pub(super) fn cut(&mut self, shared: &Shared, sample: usize) {
        self.run_to(shared, sample);
        self.since = 0;
        self.ends[0] = self.ends[0].on_way(&self.ends[1], shared.share(sample));
        let moment = shared.moment(sample);
        follow(&mut self.unison[0], &self.chosen, &moment);
    }

    /// Leads from where it stands to the end of a control step or of a part of one.
    pub(super) fn lead(&mut self, shared: &Shared) {
        follow(&mut self.unison[1], &self.chosen, &shared.moments[1]);
        self.go(shared, 0);
    }

    /// After how many samples lines no longer do, if that is before the end.
    pub(super) const fn bends_after(&self) -> Option<usize> {
        self.bends_after
    }

    /// Hears that the note has changed before a sample.
    pub(super) fn change(&mut self, voice: Voice, shared: &Shared, sample: usize) {
        self.voice = voice;
        self.run_to(shared, sample);
        let share = shared.share(sample);
        self.ends[0] = self.ends[0].on_way(&self.ends[1], share);
        self.go(shared, sample);
    }

    /// The same voice, held where it stands before a sample.
    pub(super) fn held(&self, shared: &Shared, sample: usize) -> Self {
        let now = self.ends[0].on_way(&self.ends[1], shared.share(sample));
        Self {
            ends: [now; 2],
            since: 0,
            ..*self
        }
    }

    /// How loud the note makes the voice before a sample.
    pub(super) fn level(&self, shared: &Shared, sample: usize) -> f64 {
        let [start, end] = &self.ends;
        start.level + (end.level - start.level) * shared.share(sample)
    }

    /// The filter before a sample of the control step, or at its end.
    pub(super) fn band(&self, shared: &Shared, sample: usize) -> Option<VoiceBand> {
        let pass = match self.chosen.filter {
            Filtering::Off => return None,
            Filtering::Low => Pass::Low,
            Filtering::Band => Pass::Band,
            Filtering::High => Pass::High,
        };
        let share = shared.share(sample);
        let [from, to] = shared
            .moments
            .each_ref()
            .map(|moment| moment.common.resonance);
        Some(VoiceBand {
            pass,
            slope: self.chosen.slope,
            hertz: self.ends[0].on_way(&self.ends[1], share).cutoff,
            resonance: from + (to - from) * share,
        })
    }

    /// Whether an oscillator plays one of the two waves in this control step, alone or mixed with the
    /// other one.
    pub(super) fn plays(&self, which: usize, wave: usize) -> bool {
        let only_other = number(1 - wave);
        self.ends
            .iter()
            .any(|aim| !is(aim.positions[which], only_other))
    }

    /// Where the voice is after its latest event in the control step.
    pub(super) fn now(&self, shared: &Shared) -> Aim {
        self.ends[0].on_way(&self.ends[1], shared.share(self.since))
    }

    /// Lines, given at both ends of the control step, for numbers that follow from an aim in curves.
    ///
    /// They are right where the voice is and at the end. The start of the step can be a place where
    /// no voice ever is, such as one with a negative width, so nothing may follow from it.
    pub(super) fn lines<const COUNT: usize>(
        &self,
        shared: &Shared,
        of: impl Fn(&Aim) -> [f64; COUNT],
    ) -> [[f64; COUNT]; 2] {
        let end = of(&self.ends[1]);
        if !self.is_bent() {
            return [of(&self.ends[0]), end];
        }
        let now = of(&self.now(shared));
        let back = 1.0 / (1.0 - shared.share(self.since));
        let start = std::array::from_fn(|place| end[place] + (now[place] - end[place]) * back);
        [start, end]
    }

    /// The seconds since the voice started, at both ends of the control step.
    pub(super) fn ages(&self, shared: &Shared) -> [f64; 2] {
        let end = shared.time + shared.step.samples() as u64;
        [shared.time, end].map(|time| self.age(shared, time))
    }

    /// The seconds since the voice started, or 0 before that.
    fn age(&self, shared: &Shared, time: u64) -> f64 {
        seconds(shared, self.started, time)
    }

    /// By how much a width changes in each second at most.
    pub(super) fn width_per_second(&self, which: usize, shared: &Shared) -> f64 {
        let [start, end] = self.ends.each_ref().map(|aim| aim.widths[which]);
        let seconds = number(shared.step.samples()) / f64::from(shared.rate.hz());
        (end - start).abs() / seconds
    }

    /// Whether lines from the start of the step would lead elsewhere.
    pub(super) const fn is_bent(&self) -> bool {
        self.since > 0
    }

    /// From where it stands before a sample toward the end of the control step.
    fn go(&mut self, shared: &Shared, sample: usize) {
        let samples = shared.step.samples();
        let level = self.run_later(shared, sample);
        let end = self.aim(shared, samples, level);
        let now = self.ends[0];
        // The line that passes here goes on to both sides.
        let back = 1.0 / (1.0 - shared.share(sample));
        self.ends = [end.on_way(&now, back), end];
        if sample == 0 {
            self.ends[0] = now;
        }
    }

    /// Brings the envelope to a sample.
    fn run_to(&mut self, shared: &Shared, sample: usize) {
        run(&mut self.envelope, shared, self.since..sample);
        self.since = sample;
    }

    /// Whether a line may stand for the way of the envelope through so many samples. It has gone so
    /// far in them, and its slope has changed by so much in all.
    fn is_straight(&self, shared: &Shared, samples: usize, way: f64, bend: f64) -> bool {
        /// How far the filter may be from where the envelope would have it, in octaves.
        const CUTOFF: f64 = 0.05;
        /// The same for the pitch.
        const PITCH: f64 = 0.01;
        /// The same for the level of an oscillator and for the depth of modulation, as a share.
        const DEPTH: f64 = 0.02;

        // There is nothing shorter than a sample.
        if samples <= 1 {
            return true;
        }
        // No way is further from its line than this.
        let away = 0.25 * number(samples) * bend;
        let moment = &shared.moments[1];
        let common = &moment.common;
        let cutoff = match self.chosen.filter {
            Filtering::Off => 0.0,
            _ => common.envelope_to_cutoff,
        };
        let pitch = common.envelope_to_pitch / 12.0;
        // The frequency goes in a line, and not the pitch.
        let curve = 0.087 * (pitch * way) * (pitch * way);
        let [first, second] = moment.oscillators.each_ref();
        let depths = [
            common.envelope_to_other,
            first.envelope_to_level,
            second.envelope_to_level,
        ];
        away * cutoff.abs() <= CUTOFF
            && away * pitch.abs() + curve <= PITCH
            && depths.iter().all(|depth| away * depth.abs() <= DEPTH)
    }

    /// Finds out where the envelope is at the end of the control step, and how far lines would do.
    fn run_later(&mut self, shared: &Shared, sample: usize) -> f64 {
        let samples = sample..shared.step.samples();
        self.later = self.envelope;
        let slopes = run(&mut self.later, shared, samples.clone());
        let way = self.later.level() - self.envelope.level();
        // Within one part of the envelope, the slope changes in one direction only.
        let is_straight = self.later.is_in_part_of(&self.envelope)
            && self.is_straight(shared, samples.len(), way, (slopes[1] - slopes[0]).abs());
        self.bends_after = if is_straight {
            None
        } else {
            self.straight_for(shared, samples)
        };
        self.later.level()
    }

    /// How many samples lines would do for: a power of two, or none if they do for all.
    #[cold]
    fn straight_for(&self, shared: &Shared, samples: Range<usize>) -> Option<usize> {
        let mut envelope = self.envelope;
        let start = envelope.level();
        let (mut slope, mut bend, mut longest) = (None, 0.0, 1);
        for (sample, passed) in samples.clone().zip(1_usize..) {
            let before = envelope.level();
            run(&mut envelope, shared, sample..sample + 1);
            let goes = envelope.level() - before;
            bend += (goes - slope.unwrap_or(goes)).abs();
            slope = Some(goes);
            let is_last = passed == samples.len();
            if (is_last || passed.is_power_of_two())
                && self.is_straight(shared, passed, envelope.level() - start, bend)
            {
                if is_last {
                    return None;
                }
                longest = passed;
            }
        }
        Some(longest)
    }

    /// The share of its depth that a slow oscillator has reached at a time.
    fn slow_depth(&self, which: usize, shared: &Shared, time: u64) -> f64 {
        let fade = self.chosen.fades[which];
        if fade == 0.0 {
            return 1.0;
        }
        let passed = math::min(self.age(shared, time) / fade, 1.0);
        // It begins and arrives without a corner.
        passed * passed * (3.0 - 2.0 * passed)
    }

    /// Where the voice should stand before a sample, or at the end of the control step.
    fn aim(&self, shared: &Shared, sample: usize, envelope: f64) -> Aim {
        /// The pitch at which the filter stays where the parameter says.
        const MIDDLE: f64 = 60.0;

        let moment = shared.moment(sample);
        let common = &moment.common;
        let share = shared.share(sample);
        let note = self.voice.note();
        let time = shared.time + sample as u64;

        let mut pitch = self.voice.pitch(time).semitones() + envelope * common.envelope_to_pitch;
        let left = self.left(shared, time);
        let pressure = note.pressure(time).get() + left[0];
        let timbre = 2.0 * (note.timbre(time).get() + left[1]) - 1.0;
        let softer = 1.0 - self.velocity;
        let mut octaves = envelope * common.envelope_to_cutoff - softer * common.velocity_to_cutoff
            + pressure * common.pressure_to_cutoff
            + timbre * common.timbre_to_cutoff;
        let mut level = pressure * common.pressure_to_level - softer * common.velocity_to_level;
        let mut width = timbre * common.timbre_to_width;
        let mut position = 0.0;
        for (which, slow) in moment.slow.iter().enumerate() {
            let is_idle = [
                slow.pitch,
                slow.width,
                slow.position,
                slow.cutoff,
                slow.level,
            ]
            .iter()
            .all(|depth| *depth == 0.0);
            if is_idle {
                continue;
            }
            let phase = match self.began[which] {
                Some(began) => shared.slow[which].alone_at(share) - began,
                None => shared.slow[which].at(share),
            };
            let chance = self.chosen.slow_chances[which];
            let value = shared.slow[which].value(shared.slow_waves[which], phase, chance);
            let depth = self.slow_depth(which, shared, time);
            pitch += value * slow.pitch * depth;
            width += value * slow.width * depth;
            position += value * slow.position * depth;
            octaves += value * slow.cutoff * depth;
            level -= 0.5 * (1.0 - value) * slow.level * depth;
        }
        octaves += (pitch - MIDDLE) / 12.0 * common.key_to_cutoff;

        // Beyond that, not even the first harmonic is left.
        let highest = 0.9 * f64::from(shared.rate.hz());
        let hertz = |oscillator: &Oscillator| {
            let semitones = pitch + oscillator.tuning + oscillator.fine_tuning;
            math::min(440.0 * math::semitones_to_ratio(semitones - 69.0), highest)
        };
        let widths = |oscillator: &Oscillator| math::clamp(oscillator.width + width, 0.02, 0.98);
        let positions =
            |oscillator: &Oscillator| math::clamp(oscillator.position + position, 0.0, 1.0);
        let heard = |oscillator: &Oscillator| {
            let depth = oscillator.envelope_to_level;
            1.0 - math::max(depth, 0.0) + depth * envelope
        };
        let swing = common.by_other + envelope * common.envelope_to_other;
        Aim {
            hertz: moment.oscillators.each_ref().map(hertz),
            widths: moment.oscillators.each_ref().map(widths),
            positions: moment.oscillators.each_ref().map(positions),
            heard: moment.oscillators.each_ref().map(heard),
            swing: math::clamp(swing, 0.0, 2.0),
            level: VOICE_LEVEL * math::db_to_gain(level),
            cutoff: math::clamp(math::exp2(common.cutoff + octaves), 5.0, 100_000.0),
        }
    }
}

/// The seconds from one sample to another, or 0 if that comes first.
#[expect(
    clippy::cast_precision_loss,
    reason = "exact for longer than any session"
)]
fn seconds(shared: &Shared, from: u64, to: u64) -> f64 {
    to.saturating_sub(from) as f64 / f64::from(shared.rate.hz())
}

/// Lets the copies in unison lie as they do at a moment.
fn follow(unison: &mut [Unison; 2], chosen: &Chosen, moment: &Moment) {
    let oscillators = moment.oscillators.iter().zip(chosen.counts);
    for (unison, (oscillator, count)) in unison.iter_mut().zip(oscillators) {
        unison.follow(count, oscillator);
    }
}

/// Lets the envelope for all but the level go through some samples of a control step, and tells how
/// far it goes in the first one and in the last one.
fn run(envelope: &mut Envelope, shared: &Shared, samples: Range<usize>) -> [f64; 2] {
    let sustain = shared.line(|moment| moment.common.filter_sustain);
    let mut levels = [0.0; 32];
    let mut slopes = None;
    let mut first = samples.start;
    while first < samples.end {
        let count = levels.len().min(samples.end - first);
        let before = envelope.level();
        let levels = &mut levels[..count];
        envelope.process(&shared.filter_rates, sustain, first, levels);
        let goes = levels[0] - before;
        let last = if count > 1 {
            levels[count - 1] - levels[count - 2]
        } else {
            goes
        };
        slopes = Some([slopes.map_or(goes, |[first, _]: [f64; 2]| first), last]);
        first += count;
    }
    slopes.unwrap_or_default()
}

//! What moves a voice: its note, its envelope, the slow oscillators and the parameters, from one
//! control step to the next.

use tonemill_core::{ControlStep, Line, SampleRate, math};

use super::moment::{Moment, Oscillator};
use super::slow::SlowPhase;
use super::{Filtering, SlowWave, Waveform};
use crate::basic::pan::Law;
use crate::common::is;
use crate::tools::{Envelope, EnvelopeRates, Memory, Pass, Slope, Voice, VoiceBand, number};

/// Voices of an oscillator in unison, at most.
pub(super) const UNISON: usize = 9;

/// A voice alone, against full scale: a full chord then stays below it.
const VOICE_LEVEL: f64 = 0.25;

/// What holds for all voices in a control step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shared {
    pub(super) rate: SampleRate,
    pub(super) step: ControlStep,
    /// The first sample of the step.
    pub(super) sample: u64,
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
    fn share(&self, place: usize) -> f64 {
        number(place) / number(self.step.samples())
    }

    /// The parameters before a sample of the control step.
    fn moment(&self, place: usize) -> Moment {
        let [start, end] = &self.moments;
        if place == self.step.samples() {
            *end
        } else {
            start.between(end, self.share(place))
        }
    }

    /// The same, held where everything stands before a sample.
    pub(super) fn held(&self, place: usize) -> Self {
        Self {
            moments: [self.moment(place); 2],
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
    /// Voices in unison.
    pub(super) counts: [usize; 2],
    pub(super) filter: Filtering,
    pub(super) slope: Slope,
    /// Whether it starts at a point of its waves where a level that leaps would click.
    pub(super) is_soft: bool,
    /// Whether the slow oscillators start with the note.
    pub(super) restarts: [bool; 2],
    /// What the random waves of these follow from.
    pub(super) slow_keys: [u64; 2],
}

/// Where a voice stands at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Aim {
    /// The frequency of both oscillators.
    pub(super) hertz: [f64; 2],
    pub(super) widths: [f64; 2],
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
            level: way(self.level, other.level),
            cutoff: way(self.cutoff, other.cutoff),
        }
    }
}

/// How the voices of one oscillator lie beside each other at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Unison {
    of: (usize, f64, f64),
    /// By how much each one is higher than the note.
    pub(super) ratios: [f64; UNISON],
    /// How loud it is on the left and on the right.
    pub(super) sides: [[f64; 2]; UNISON],
}

impl Unison {
    fn new(count: usize, detune: f64, spread: f64) -> Self {
        let gain = 1.0 / number(count).sqrt();
        let mut unison = Self {
            of: (count, detune, spread),
            ratios: [1.0; UNISON],
            sides: [[gain; 2]; UNISON],
        };
        if count == 1 {
            return unison;
        }
        let places = unison.ratios.iter_mut().zip(&mut unison.sides);
        for (voice, (ratio, sides)) in places.enumerate().take(count) {
            let place = 2.0 * number(voice) / number(count - 1) - 1.0;
            // With equal distances, all of them would beat together.
            let bend = if place < 0.0 { 0.25 } else { 0.15 };
            let distance = place * (1.0 - bend * (1.0 - place.abs()));
            *ratio = math::semitones_to_ratio(detune * distance);
            // The outermost ones are at the sides, and one after the other lies across, so that
            // neither high nor low ones gather at one.
            let is_across = voice.min(count - 1 - voice) % 2 == 1;
            let side = spread * if is_across { -place } else { place };
            if spread > 0.0 {
                // In the centre it is as loud as without a spread.
                let near = |side: f64| Law::Minus4_5.gain(1.0 + side) / Law::Minus4_5.gain(1.0);
                *sides = [gain * near(-side), gain * near(side)];
            }
        }
        unison
    }

    fn follow(&mut self, count: usize, oscillator: &Oscillator) {
        let of = (count, oscillator.detune, oscillator.spread);
        if self.of != of {
            *self = Self::new(of.0, of.1, of.2);
        }
    }

    /// Whether left and right are the same.
    pub(super) fn is_mono(&self) -> bool {
        self.of.0 == 1 || self.of.2 == 0.0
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
    /// By how much each slow oscillator is ahead of the shared one.
    ahead: [f64; 2],
    /// What pressure and timbre still have of the note from which this one has taken over.
    left: [f64; 2],
    /// The envelope for the filter and the pitch, before sample `since` of the control step.
    envelope: Envelope,
    since: usize,
    /// The same at the end of the control step, if nothing happens until then.
    later: Envelope,
    /// Lines through these reach each sample from `since` on.
    pub(super) ends: [Aim; 2],
    pub(super) unison: [[Unison; 2]; 2],
}

impl Motion {
    /// A voice that starts before sample `place` of a control step.
    pub(super) fn new(voice: Voice, chosen: Chosen, shared: &Shared, place: usize) -> Self {
        let share = shared.share(place);
        let ahead = [0, 1].map(|slow| {
            if chosen.restarts[slow] {
                -shared.slow[slow].at(share)
            } else {
                0.0
            }
        });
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
            level: 0.0,
            cutoff: 0.0,
        };
        let mut motion = Self {
            voice,
            chosen,
            velocity: voice.note().velocity().get(),
            ahead,
            left: [0.0; 2],
            envelope,
            since: place,
            later: envelope,
            ends: [nowhere; 2],
            unison,
        };
        let start = motion.aim(shared, place, 0.0);
        motion.ends = [start; 2];
        motion.go(shared, place);
        motion
    }

    /// Ends the note before a sample. [`change`](Self::change) has to follow, as the voice is no
    /// longer held.
    pub(super) fn release(&mut self, shared: &Shared, place: usize) {
        self.run_to(shared, place);
        self.envelope.release();
    }

    /// Takes over with another note, without an attack.
    pub(super) fn go_on(&mut self, voice: &Voice, shared: &Shared, place: usize) {
        let sample = shared.sample + place as u64;
        let of = |voice: &Voice| [voice.note().pressure(sample), voice.note().timbre(sample)];
        let (before, now) = (of(&self.voice), of(voice));
        for (left, (before, now)) in self.left.iter_mut().zip(before.into_iter().zip(now)) {
            *left += before.get() - now.get();
        }
    }

    /// Begins a control step.
    pub(super) fn begin_step(&mut self, shared: &Shared) {
        /// The seconds in which what is left of another note falls by a factor of *e*.
        const LEAVES: f64 = 0.01;

        let seconds = number(shared.step.samples()) / f64::from(shared.rate.hz());
        for left in &mut self.left {
            if *left != 0.0 {
                *left *= math::exp(-seconds / LEAVES);
                *left = if left.abs() < 1e-4 { 0.0 } else { *left };
            }
        }
        self.later.end_step();
        self.envelope = self.later;
        self.since = 0;
        self.ends[0] = self.ends[1];
        self.unison[0] = self.unison[1];
        for (which, unison) in self.unison[1].iter_mut().enumerate() {
            unison.follow(
                self.chosen.counts[which],
                &shared.moments[1].oscillators[which],
            );
        }
        self.go(shared, 0);
    }

    /// Hears that the note has changed before a sample.
    pub(super) fn change(&mut self, voice: Voice, shared: &Shared, place: usize) {
        self.voice = voice;
        self.run_to(shared, place);
        let share = shared.share(place);
        self.ends[0] = self.ends[0].on_way(&self.ends[1], share);
        self.go(shared, place);
    }

    /// The same voice, held where it stands before a sample.
    pub(super) fn held(&self, shared: &Shared, place: usize) -> Self {
        let now = self.ends[0].on_way(&self.ends[1], shared.share(place));
        Self {
            ends: [now; 2],
            since: 0,
            ..*self
        }
    }

    /// How loud the note makes the voice before a sample.
    pub(super) fn level(&self, shared: &Shared, place: usize) -> f64 {
        let [start, end] = &self.ends;
        start.level + (end.level - start.level) * shared.share(place)
    }

    /// The filter before a sample of the control step, or at its end.
    pub(super) fn band(&self, shared: &Shared, place: usize) -> Option<VoiceBand> {
        let pass = match self.chosen.filter {
            Filtering::Off => return None,
            Filtering::Low => Pass::Low,
            Filtering::Band => Pass::Band,
            Filtering::High => Pass::High,
        };
        let share = shared.share(place);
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
    fn go(&mut self, shared: &Shared, place: usize) {
        let samples = shared.step.samples();
        let level = self.run_later(shared, place);
        let end = self.aim(shared, samples, level);
        let now = self.ends[0];
        // The line that passes here goes on to both sides.
        let back = 1.0 / (1.0 - shared.share(place));
        self.ends = [end.on_way(&now, back), end];
        if place == 0 {
            self.ends[0] = now;
        }
    }

    /// Brings the envelope to a sample.
    fn run_to(&mut self, shared: &Shared, place: usize) {
        run(&mut self.envelope, shared, self.since..place);
        self.since = place;
    }

    /// Finds out where the envelope is at the end of the control step.
    fn run_later(&mut self, shared: &Shared, place: usize) -> f64 {
        self.later = self.envelope;
        run(&mut self.later, shared, place..shared.step.samples());
        self.later.level()
    }

    /// Where the voice should stand before a sample, or at the end of the control step.
    fn aim(&self, shared: &Shared, place: usize, envelope: f64) -> Aim {
        /// The pitch at which the filter stays where the parameter says.
        const MIDDLE: f64 = 60.0;

        let moment = shared.moment(place);
        let common = &moment.common;
        let share = shared.share(place);
        let note = self.voice.note();
        let sample = shared.sample + place as u64;

        let mut pitch = self.voice.pitch(sample).semitones() + envelope * common.envelope_to_pitch;
        let pressure = note.pressure(sample).get() + self.left[0];
        let timbre = 2.0 * (note.timbre(sample).get() + self.left[1]) - 1.0;
        let softer = 1.0 - self.velocity;
        let mut octaves = envelope * common.envelope_to_cutoff - softer * common.velocity_to_cutoff
            + pressure * common.pressure_to_cutoff
            + timbre * common.timbre_to_cutoff;
        let mut level = pressure * common.pressure_to_level - softer * common.velocity_to_level;
        let mut width = timbre * common.timbre_to_width;
        for (which, slow) in moment.slow.iter().enumerate() {
            let is_idle = [slow.pitch, slow.width, slow.cutoff, slow.level]
                .iter()
                .all(|depth| *depth == 0.0);
            if is_idle {
                continue;
            }
            let phase = shared.slow[which].at(share) + self.ahead[which];
            let key = self.chosen.slow_keys[which];
            let value = shared.slow[which].value(shared.slow_waves[which], phase, key);
            pitch += value * slow.pitch;
            width += value * slow.width;
            octaves += value * slow.cutoff;
            level -= 0.5 * (1.0 - value) * slow.level;
        }
        octaves += (pitch - MIDDLE) / 12.0 * common.key_to_cutoff;

        // Beyond that, not even the first harmonic is left.
        let highest = 0.9 * f64::from(shared.rate.hz());
        let hertz = |oscillator: &Oscillator| {
            let semitones = pitch + oscillator.tuning + oscillator.fine_tuning;
            math::min(440.0 * math::semitones_to_ratio(semitones - 69.0), highest)
        };
        let widths = |oscillator: &Oscillator| math::clamp(oscillator.width + width, 0.02, 0.98);
        Aim {
            hertz: moment.oscillators.each_ref().map(hertz),
            widths: moment.oscillators.each_ref().map(widths),
            level: VOICE_LEVEL * math::db_to_gain(level),
            cutoff: math::clamp(math::exp2(common.cutoff + octaves), 5.0, 100_000.0),
        }
    }
}

/// Lets the envelope for the filter and the pitch go through some samples of a control step.
fn run(envelope: &mut Envelope, shared: &Shared, places: std::ops::Range<usize>) {
    let sustain = shared.line(|moment| moment.common.filter_sustain);
    let mut levels = [0.0; 32];
    let mut first = places.start;
    while first < places.end {
        let samples = levels.len().min(places.end - first);
        envelope.process(&shared.filter_rates, sustain, first, &mut levels[..samples]);
        first += samples;
    }
}

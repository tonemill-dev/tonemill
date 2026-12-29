//! The voices together: which note plays where, at which rate, and what is left after them.

use std::ops::Range;
use std::sync::Arc;

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Controls, Node, NodeError, Place, Session, Start, Stretch,
};
use tonemill_core::unit::QuarterNotes;
use tonemill_core::{ControlStep, NoteEvent, Sample, SampleRate, math};

use super::moment::{Begins, Moment, Numbers, Places};
use super::sound::{self, Need, NoiseChances, Rates, Scratch, Sound, Stage, TABLES_END, Task};
use super::unison::UNISON;
use super::voice::{Chosen, Motion, Shared};
use super::waves::{Harmonics, OwnWaves, Waves};
use super::{MODULATION, OUT, StartPhase, Waveform};
use crate::common::{Latest, activity, cycles_by_bars, fade, hold, line, steps_per_second};
use crate::tools::{
    EnvelopeRates, EnvelopeTimes, Factor, Held, Memory, Phase, Playing, SlowPhase, Voice,
    VoiceAction, Voices, number, whole,
};

/// The states of all voices at the rate of a stage.
#[derive(Debug, Clone, Copy)]
struct At {
    stage: Need,
    /// Which of the two lists of states belongs to it.
    states: usize,
}

/// All voices, and how they are computed together.
#[derive(Debug)]
struct Ensemble<S> {
    /// One for each slot of [`Voices`], as are the states.
    motions: Box<[Option<Motion>]>,
    /// Twice, for the time in which the voices change from one rate to another.
    states: [Box<[Option<Sound<S>>]>; 2],
    stages: Stages<S>,
    now: At,
    /// The stage from which the voices change, and how many control steps have passed since.
    before: Option<(At, usize)>,
    /// For so many control steps a lower stage would do.
    calm: usize,
    scratch: Scratch<S>,
    /// One control step for each side of the stage from which the voices change.
    other: [Box<[S]>; 2],
    waves: Arc<Waves<S>>,
    own: OwnWaves<S>,
    /// The highest level of the sound that modulates the voices.
    swing: Held,
    /// What the random waves of slow oscillators follow from that do not start with each note.
    slow_chance: Chance,
}

/// What there is during a control step.
///
/// All that moves goes in lines through the step. Voices whose filter envelope moves too fast for that
/// go through the step in parts, the same ones for all of them, and each is to them a control step of
/// its own.
#[derive(Debug, Clone, Copy)]
struct Step {
    whole: Shared,
    /// The part in which such voices are, or the whole step if there are none.
    part: Shared,
    /// The first sample of that part.
    first: usize,
    begins: Begins,
    playing: Playing,
}

impl Step {
    /// The sample of the control step at which the part ends.
    fn end(&self) -> usize {
        self.first + self.part.step.samples()
    }

    /// The control step to a voice, and where a sample of the whole one lies in it.
    fn of(&self, motion: &Motion, sample: usize) -> (&Shared, usize) {
        if motion.is_in_parts {
            (&self.part, sample - self.first)
        } else {
            (&self.whole, sample)
        }
    }

    /// Both ends of the part, on a line between those of the control step.
    fn ends_of_part(&self, [from, to]: [f64; 2]) -> [f64; 2] {
        [self.first, self.end()].map(|sample| from + (to - from) * self.whole.share(sample))
    }

    /// Goes on to the part of so many samples that begins at a sample.
    fn go_to(&mut self, first: usize, samples: usize) {
        if let Some(step) = ControlStep::new(samples) {
            self.part = self.whole.part(first, step);
            self.first = first;
        }
    }
}

/// A stage for each [`Need`].
#[derive(Debug)]
struct Stages<S>([Stage<S>; 4]);

impl<S> std::ops::Index<Need> for Stages<S> {
    type Output = Stage<S>;

    fn index(&self, need: Need) -> &Stage<S> {
        &self.0[need as usize]
    }
}

impl<S> std::ops::IndexMut<Need> for Stages<S> {
    fn index_mut(&mut self, need: Need) -> &mut Stage<S> {
        &mut self.0[need as usize]
    }
}

/// The rates of the envelope for the level, of the one for notes that could click with that, and of
/// the one for all else.
type AllRates = [EnvelopeRates; 3];

/// A synthesizer in a graph.
#[derive(Debug)]
pub(super) struct Running<S> {
    output: Place<AudioOutput>,
    input: Place<AudioInput>,
    places: Places,
    numbers: Numbers,
    slow: [SlowPhase; 2],
    /// The lengths of their cycles in the latest control step.
    cycles: [Option<QuarterNotes>; 2],
    rates: Latest<[EnvelopeTimes; 2], AllRates>,
    voices: Voices,
    ensemble: Ensemble<S>,
    step: Option<Step>,
    /// The gains of one control step.
    gains: Box<[S]>,
}

/// None if a control step gets too long at the rate of one of them.
fn stages<S: Sample>(session: &Session) -> Option<Stages<S>> {
    let (rate, step, profile) = (session.rate(), session.step(), session.profile());
    let most = profile.oversampling();
    // From 88.2 kHz up, half of it leads as far.
    let driven = most.min(if rate.hz() < 88_200 { 32 } else { 16 });
    // The tables end so early that nothing reaches a quarter of this rate, also behind a ring. So what
    // raises it further needs no steep filters, which would shift the highest harmonics.
    let has_room = |factor: &u32| f64::from(rate.hz()) * f64::from(*factor) >= 8.0 * TABLES_END;
    let to_curve = [driven / 4, driven / 2].into_iter().find(has_room);
    let to_curve = to_curve.unwrap_or(driven);
    let stage = |need, factors: [u32; 2]| {
        let rates = |factor| Rates::new(Factor::at_most(factor), rate, step);
        let rates = [rates(factors[0])?, rates(factors[1])?];
        Some(Stage::new(need, rates, profile.fidelity(), rate, step))
    };
    let modulated = (most / 4).min(8);
    Some(Stages([
        stage(Need::Plain, [2, 2])?,
        stage(Need::Modulated, [modulated, modulated])?,
        stage(Need::Driven, [to_curve, driven])?,
        stage(Need::DrivenSwing, [driven, driven])?,
    ]))
}

fn all_rates([level, filter]: [EnvelopeTimes; 2], rate: SampleRate) -> AllRates {
    let soft = EnvelopeTimes {
        attack: math::max(level.attack, EnvelopeTimes::SHORTEST),
        ..level
    };
    [level, soft, filter].map(|times| times.rates(rate))
}

impl<S: Sample> Running<S> {
    pub(super) fn new(
        start: &Start<'_>,
        voices: usize,
        own: OwnWaves<S>,
        waves: Arc<Waves<S>>,
    ) -> Result<Self, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(voices, rate, step);
        let too_long = || NodeError::Other("the control step is too long".into());
        let stages = stages(session).ok_or_else(too_long)?;
        let raised = stages.0.iter().map(Stage::factor).max();
        let raised = raised.unwrap_or(1) * step.samples();
        let sound = || vec![S::ZERO; step.samples()].into_boxed_slice();
        let slots = voices.places();
        Ok(Self {
            output: start.place(OUT)?,
            input: start.place(MODULATION)?,
            places: Places::new(start)?,
            numbers: Numbers::new(start)?,
            slow: [SlowPhase::default(); 2],
            cycles: [None; 2],
            rates: Latest::new([EnvelopeTimes::default(); 2], |times| {
                all_rates(times, rate)
            }),
            ensemble: Ensemble {
                motions: vec![None; slots].into(),
                states: [vec![None; slots].into(), vec![None; slots].into()],
                stages,
                now: At {
                    stage: Need::Plain,
                    states: 0,
                },
                before: None,
                calm: 0,
                scratch: Scratch::new(raised),
                other: [sound(), sound()],
                waves,
                own,
                swing: Held::new(rate, step),
                slow_chance: Chance::new(0),
            },
            voices,
            step: None,
            gains: sound(),
        })
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let session = controls.session();
        let seconds = 1.0 / steps_per_second(session);
        let cycles = self.places.cycles(controls);
        let bars = cycles.map(|cycle| cycles_by_bars(cycle, controls));
        let rates = self.places.slow_rates(controls);
        for (which, slow) in self.slow.iter_mut().enumerate() {
            // While the length of a cycle moves, the bars would lead it through many cycles.
            let stands = cycles[which] == self.cycles[which];
            slow.begin(rates[which], seconds, bars[which].filter(|_| stands));
        }
        self.cycles = cycles;
        let times = self.places.times(controls);
        let rates = self
            .rates
            .get(times, |times| all_rates(times, session.rate()));
        let [level_rates, soft_rates, filter_rates] = rates;
        let shared = Shared {
            rate: session.rate(),
            step: session.step(),
            time: controls.sample(),
            moments: self.numbers.read(controls),
            slow: self.slow,
            slow_waves: self.places.slow_waves(controls),
            level_rates,
            soft_rates,
            filter_rates,
        };
        let step = self.step.insert(Step {
            whole: shared,
            part: shared,
            first: 0,
            begins: self.places.begins(controls, bars),
            playing: self.places.playing(controls),
        });
        self.ensemble.begin_step(&self.voices, step);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let Some(step) = &mut self.step else {
            return;
        };
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let samples = piece.offset()..piece.offset() + piece.frames();
            if !piece.notes().is_empty() {
                self.ensemble
                    .hear(&mut self.voices, piece.notes(), step, samples.start);
                // They may have begun anew with a note.
                self.slow = step.whole.slow;
            }
            let input = piece.input(self.input).channel(0).unwrap_or(&[]);
            let mut output = piece.output(self.output);
            let Some([left, right]) = output.channel_array_mut() else {
                continue;
            };
            let sides = [left, right];
            self.ensemble.compute(
                &self.voices,
                step,
                samples.clone(),
                input,
                sides,
                &mut self.gains,
            );
            let level = &mut self.gains[..samples.len()];
            let ends = step
                .whole
                .moments
                .each_ref()
                .map(|moment| moment.common.level);
            line(ends, step.whole.step).write(samples.start, level);
            for side in output.channels_mut() {
                for (sample, level) in side.iter_mut().zip(&*level) {
                    *sample *= *level;
                }
            }
            hold(&mut output);
        }
    }

    fn end_step(&mut self) -> Activity {
        activity(self.ensemble.end_step(&mut self.voices))
    }
}

impl<S: Sample> Ensemble<S> {
    /// The control steps in which the voices change from one rate to another. For so short a time
    /// both are heard, though they do not line up.
    fn change_steps(shared: &Shared) -> usize {
        let steps = 0.005 * f64::from(shared.rate.hz()) / number(shared.step.samples());
        whole(steps.ceil()).max(1)
    }

    fn begin_step(&mut self, voices: &Voices, step: &mut Step) {
        for (slot, _) in voices.sounding() {
            if let Some(motion) = &mut self.motions[slot] {
                motion.begin_step(&step.whole);
                motion.lead(&step.whole);
            }
        }
        self.choose_stage(voices, &step.whole);
        self.aim(voices, step, false);
        self.cut(voices, step, 0);
    }

    /// Goes on with the part of the control step that begins where the latest one ends.
    fn go_on(&mut self, voices: &Voices, step: &mut Step) {
        let in_use = self.stages_in_use();
        for (slot, _) in voices.sounding() {
            let Some(motion) = self.motions[slot].as_mut().filter(|one| one.is_in_parts) else {
                continue;
            };
            motion.arrive();
            for used in in_use.into_iter().flatten() {
                if let Some(sound) = &mut self.states[used.states][slot] {
                    sound.arrive();
                }
            }
        }
        self.lead(voices, step, step.end());
        self.aim(voices, step, true);
    }

    /// Lets the voices whose envelope bends too much go on in parts from a sample of the control step,
    /// if there are any. Those that are in one end it there.
    fn cut(&mut self, voices: &Voices, step: &mut Step, sample: usize) {
        let mut motions = voices
            .sounding()
            .filter_map(|(slot, _)| self.motions[slot].as_ref());
        if !motions.any(|motion| motion.bends_after().is_some()) {
            return;
        }
        let in_use = self.stages_in_use();
        for (slot, _) in voices.sounding() {
            let Some(motion) = &mut self.motions[slot] else {
                continue;
            };
            if !motion.is_in_parts && motion.bends_after().is_none() {
                continue;
            }
            let (shared, within) = step.of(motion, sample);
            for used in in_use.into_iter().flatten() {
                if let Some(sound) = &mut self.states[used.states][slot] {
                    let rates = self.stages[used.stage].rates.during(shared.step);
                    sound.cut(motion, shared, &rates, within);
                }
            }
            motion.cut(shared, within);
            motion.is_in_parts = true;
        }
        self.lead(voices, step, sample);
        self.aim(voices, step, true);
    }

    /// Leads the voices that go in parts from a sample of the control step on through the longest part
    /// of it in which lines do for all of them.
    fn lead(&mut self, voices: &Voices, step: &mut Step, first: usize) {
        let whole = step.whole.step.samples();
        // A part is as long as a power of two, and begins at a multiple of that.
        let mut samples = 1 << (first | whole).trailing_zeros();
        loop {
            step.go_to(first, samples);
            let mut straight = samples;
            for (slot, _) in voices.sounding() {
                let motion = self.motions[slot].as_mut();
                if let Some(motion) = motion.filter(|motion| motion.is_in_parts) {
                    motion.lead(&step.part);
                    straight = straight.min(motion.bends_after().unwrap_or(straight));
                }
            }
            if straight == samples {
                break;
            }
            samples = straight;
        }
    }

    /// Leads the filters of the voices to the end of the control step, or of the part of it for those
    /// that go in parts.
    fn aim(&mut self, voices: &Voices, step: &Step, is_in_parts: bool) {
        for at in self.stages_in_use().into_iter().flatten() {
            for (slot, _) in voices.sounding() {
                let motion = self.motions[slot].as_ref();
                let motion = motion.filter(|motion| motion.is_in_parts == is_in_parts);
                if let (Some(sound), Some(motion)) = (&mut self.states[at.states][slot], motion) {
                    let (shared, _) = step.of(motion, step.first);
                    let rates = self.stages[at.stage].rates.during(shared.step);
                    sound.aim(motion, shared, &rates, 0);
                }
            }
        }
    }

    /// The stages that compute the voices, first the one that stays.
    fn stages_in_use(&self) -> [Option<At>; 2] {
        [Some(self.now), self.before.map(|(at, _)| at)]
    }

    /// Lets the voices change to another rate if the parameters ask for it.
    fn choose_stage(&mut self, voices: &Voices, shared: &Shared) {
        /// Seconds for which a lower rate has to be enough before the voices change to it.
        const CALM: f64 = 0.2;
        /// By how much a width can change with each cycle of the lowest tone at twice the rate.
        const WIDTH: f64 = 0.1;

        if let Some((_, passed)) = &mut self.before {
            *passed += 1;
            if *passed < Self::change_steps(shared) {
                return;
            }
            self.before = None;
        }
        let is_used =
            |of: fn(&Moment) -> f64| shared.moments.iter().any(|moment| of(moment) != 0.0);
        let mut motions = voices
            .sounding()
            .filter_map(|(slot, _)| self.motions[slot].as_ref());
        let is_fast = |motion: &Motion, which: usize| {
            (0..2).any(|wave| {
                motion.chosen.waves[wave] == Waveform::Pulse
                    && motion.plays(which, wave)
                    && motion.width_per_second(wave, shared) > WIDTH * motion.ends[1].hertz[which]
            })
        };
        let swings =
            is_used(|moment| moment.common.by_input) || shared.moments.iter().any(Moment::is_swung);
        let wanted = if is_used(|moment| moment.common.drive) {
            if swings && !self.stages[Need::Driven].can_swing() {
                Need::DrivenSwing
            } else {
                Need::Driven
            }
        } else if swings
            || is_used(|moment| moment.common.ring)
            || motions.any(|motion| is_fast(motion, 0) || is_fast(motion, 1))
        {
            Need::Modulated
        } else {
            Need::Plain
        };

        let seconds = number(shared.step.samples()) / f64::from(shared.rate.hz());
        let is_idle = voices.sounding().next().is_none() && self.stages[self.now.stage].is_silent;
        let is_enough =
            wanted < self.now.stage && (!swings || self.stages[self.now.stage].can_swing());
        self.calm = if is_enough { self.calm + 1 } else { 0 };
        let waits = is_enough && number(self.calm) * seconds < CALM;
        if wanted == self.now.stage || (waits && !is_idle) {
            return;
        }
        let next = At {
            stage: wanted,
            states: 1 - self.now.states,
        };
        self.stages[wanted].reset();
        for (slot, _) in voices.sounding() {
            let sound = self.states[self.now.states][slot].as_ref();
            self.states[next.states][slot] = sound.map(Sound::moved);
        }
        if !is_idle {
            self.before = Some((self.now, 0));
        }
        self.now = next;
        self.calm = 0;
    }

    /// Hears the notes that change before a sample of the control step.
    fn hear(&mut self, voices: &mut Voices, notes: &[NoteEvent], step: &mut Step, sample: usize) {
        if sample == step.end() {
            self.go_on(voices, step);
        }
        let share = step.whole.share(sample);
        let time = step.whole.time + sample as u64;
        let mut is_first = voices.sounding().next().is_none();
        voices.hear(
            time,
            notes,
            step.playing,
            &mut (&mut *self, &mut *step),
            |(ensemble, step), slot| {
                let motion = ensemble.motions[slot].as_ref();
                let sound = ensemble.states[ensemble.now.states][slot].as_ref();
                let (Some(motion), Some(sound)) = (motion, sound) else {
                    return 0.0;
                };
                let (shared, sample) = step.of(motion, sample);
                motion.level(shared, sample) * sound.level()
            },
            |(ensemble, step), action| {
                match &action {
                    VoiceAction::Start { voice, .. } if std::mem::take(&mut is_first) => {
                        for (slow, bars) in step.whole.slow.iter_mut().zip(step.begins.bars) {
                            slow.restart(share, bars);
                        }
                        step.go_to(step.first, step.part.step.samples());
                        ensemble.slow_chance = step.begins.chance.of_note(voice.note());
                    }
                    _ => {}
                }
                ensemble.act(action, step, sample);
            },
        );
        // What was told to a voice moves it from here on.
        let in_use = self.stages_in_use();
        for (slot, voice) in voices.sounding() {
            let Some(motion) = &mut self.motions[slot] else {
                continue;
            };
            if motion.voice == *voice {
                continue;
            }
            let (shared, within) = step.of(motion, sample);
            motion.change(*voice, shared, within);
            for used in in_use.into_iter().flatten() {
                if let Some(sound) = &mut self.states[used.states][slot] {
                    let rates = self.stages[used.stage].rates.during(shared.step);
                    sound.aim(motion, shared, &rates, within);
                }
            }
        }
        self.cut(voices, step, sample);
    }

    fn act(&mut self, action: VoiceAction, step: &Step, sample: usize) {
        let in_use = self.stages_in_use().into_iter().flatten();
        match action {
            VoiceAction::Start { place: slot, voice } => {
                let motion = self.start(&voice, step, sample);
                let phases = phases(&motion, step, || {
                    sound::modulator(&motion, &self.waves, &self.own)
                });
                let chance = step.begins.chance.of_note(voice.note());
                let breath = chance.of(BREATH);
                let chances = NoiseChances {
                    noise: [NOISE, OTHER_NOISE].map(|name| chance.of(name)),
                    breath: [0, 1].map(|side| breath.of(side)),
                };
                for used in in_use {
                    let colour = step.begins.colour;
                    let mut sound = Sound::new(phases, &chances, colour, step.whole.rate);
                    let rates = self.stages[used.stage].rates.during(step.whole.step);
                    sound.start(&motion, &step.whole, &rates, sample);
                    self.states[used.states][slot] = Some(sound);
                }
                self.motions[slot] = Some(motion);
            }
            VoiceAction::Continue { place: slot, voice } => {
                if let Some(motion) = &mut self.motions[slot] {
                    let (shared, sample) = step.of(motion, sample);
                    motion.go_on(&voice, shared, sample);
                }
            }
            VoiceAction::Release { place: slot, .. } => {
                if let Some(motion) = &mut self.motions[slot] {
                    let (shared, sample) = step.of(motion, sample);
                    motion.release(shared, sample);
                }
                for used in in_use {
                    if let Some(sound) = &mut self.states[used.states][slot] {
                        sound.release();
                    }
                }
            }
            VoiceAction::Move { from, to } => {
                self.motions.swap(from, to);
                for used in in_use {
                    let states = &mut self.states[used.states];
                    states.swap(from, to);
                    if let Some(sound) = &mut states[to] {
                        sound.fade();
                    }
                }
            }
            VoiceAction::Finish { place: slot, .. } => self.finish(slot, step, sample),
        }
    }

    fn start(&self, voice: &Voice, step: &Step, sample: usize) -> Motion {
        let Begins {
            waves,
            counts,
            filter,
            slope,
            phase,
            restarts,
            fades,
            chance,
            ..
        } = step.begins;
        let own = chance.of_note(voice.note());
        let chosen = Chosen {
            waves,
            counts,
            filter,
            slope,
            // With a fixed phase, a second one that is bound to the first one starts at its peak.
            is_soft: phase == StartPhase::Chance
                || counts != [1, 1]
                || (is_bound(&step.whole) && is_second_heard(&step.whole)),
            restarts,
            fades,
            slow_chances: [0, 1].map(|slow: usize| {
                let chance = if restarts[slow] {
                    own
                } else {
                    self.slow_chance
                };
                chance.of(SLOW).of(slow as u64)
            }),
        };
        Motion::new(*voice, chosen, &step.whole, sample)
    }

    /// Computes the rest of a fading voice at once, held as it is before a sample of the control step.
    fn finish(&mut self, slot: usize, step: &Step, sample: usize) {
        let Some(motion) = &self.motions[slot] else {
            return;
        };
        let (shared, within) = step.of(motion, sample);
        let motion = motion.held(shared, within);
        let held = step.whole.held(sample);
        for used in self.stages_in_use().into_iter().flatten() {
            let Some(sound) = &mut self.states[used.states][slot] else {
                continue;
            };
            let stage = &mut self.stages[used.stage];
            sound.hold(&stage.rates.during(shared.step), within);
            let task = Task {
                shared: &held,
                waves: &self.waves,
                own: &self.own,
                swing: [0.0; 2],
                samples: 0..held.step.samples(),
                place: 0,
            };
            stage.finish(&motion, sound, &task, &mut self.scratch);
        }
    }

    /// Computes a stretch of all voices.
    fn compute(
        &mut self,
        voices: &Voices,
        step: &mut Step,
        samples: Range<usize>,
        input: &[S],
        mut output: [&mut [S]; 2],
        gains: &mut [S],
    ) {
        let shared = step.whole;
        // Without voices it hears nothing, so that it can rest beside a sound that goes on.
        let is_modulated = voices.sounding().next().is_some()
            && shared
                .moments
                .iter()
                .any(|moment| moment.common.by_input != 0.0);
        let input = is_modulated.then_some(input);
        for heard in input.into_iter().flatten() {
            let level = (*heard).into().abs();
            if level.is_finite() {
                self.swing.hear(level);
            }
        }
        let in_use = self.stages_in_use();
        for used in in_use.into_iter().flatten() {
            self.stages[used.stage].begin_stretch(input, samples.len());
        }
        self.add(voices, step, samples.clone(), 0, false);
        let mut motions = voices
            .sounding()
            .filter_map(|(slot, _)| self.motions[slot].as_ref());
        if motions.any(|motion| motion.is_in_parts) {
            let mut place = samples.start;
            while place < samples.end {
                if place == step.end() {
                    self.go_on(voices, step);
                }
                let end = step.end().min(samples.end);
                self.add(voices, step, place..end, place - samples.start, true);
                place = end;
            }
        }
        let other = self.other.each_mut().map(|side| &mut side[..samples.len()]);
        let outputs = [output.each_mut().map(|side| &mut **side), other];
        for (used, output) in in_use.into_iter().zip(outputs) {
            if let Some(At { stage, .. }) = used {
                self.stages[stage].end_stretch(output);
            }
        }
        let Some((_, passed)) = self.before else {
            return;
        };
        let steps = number(Self::change_steps(&shared));
        let share = |passed: usize| {
            let share = number(passed) / steps;
            share * share * (3.0 - 2.0 * share)
        };
        let gains = &mut gains[..samples.len()];
        // The one that stays has its whole share at the end.
        line([1.0 - share(passed), 1.0 - share(passed + 1)], shared.step)
            .write(samples.start, gains);
        for (side, other) in output.into_iter().zip(&self.other) {
            fade(side, &other[..samples.len()], gains);
        }
    }

    /// Adds samples of the control step to the stretch, from a place in it on: those of the voices that
    /// go in parts, all in one part, or those of the others.
    fn add(
        &mut self,
        voices: &Voices,
        step: &Step,
        samples: Range<usize>,
        place: usize,
        is_in_parts: bool,
    ) {
        let swing = self.swing.ends();
        let (shared, first, swing) = if is_in_parts {
            (&step.part, step.first, step.ends_of_part(swing))
        } else {
            (&step.whole, 0, swing)
        };
        let task = Task {
            shared,
            waves: &self.waves,
            own: &self.own,
            swing,
            samples: samples.start - first..samples.end - first,
            place,
        };
        for At { stage, states } in self.stages_in_use().into_iter().flatten() {
            let motions = self.motions.iter().zip(self.states[states].iter_mut());
            let sounding = motions.enumerate().filter_map(|(slot, (motion, sound))| {
                voices.voice(slot)?;
                let motion = motion.as_ref()?;
                (motion.is_in_parts == is_in_parts).then_some((motion, sound.as_mut()?))
            });
            self.stages[stage].add(sounding, &task, &mut self.scratch);
        }
    }

    /// Ends a control step, and tells whether nothing is left that sounds.
    fn end_step(&mut self, voices: &mut Voices) -> bool {
        let in_use = self.stages_in_use();
        for used in in_use.into_iter().flatten() {
            self.stages[used.stage].end_step();
        }
        let is_without_voices = voices.end_step_with(|slot| {
            for used in in_use.into_iter().flatten() {
                if let Some(sound) = &mut self.states[used.states][slot] {
                    sound.end_step();
                    sound.arrive();
                }
            }
            let sound = &self.states[self.now.states][slot];
            sound.as_ref().is_none_or(Sound::is_over)
        });
        self.swing.end_step();
        let mut stages = in_use.into_iter().flatten();
        let is_silent = is_without_voices && stages.all(|used| self.stages[used.stage].is_silent);
        // While it rests nothing here counts on, so it must not make a difference.
        if is_without_voices {
            self.swing.reset();
        }
        if is_silent {
            self.before = None;
            self.calm = 0;
        }
        is_silent
    }
}

// What the chance of a note is for.
const PHASES: u64 = 0;
const NOISE: u64 = 1;
const SLOW: u64 = 2;
/// The noise that is opposite on both sides.
const OTHER_NOISE: u64 = 3;
const BREATH: u64 = 4;

/// Whether the second oscillator is heard by itself.
fn is_second_heard(shared: &Shared) -> bool {
    let mut moments = shared.moments.iter();
    moments.any(|moment| moment.oscillators[1].level != 0.0)
}

/// Whether the second oscillator swings the first one, or is multiplied with it.
fn is_bound(shared: &Shared) -> bool {
    let mut moments = shared.moments.iter();
    moments.any(|moment| moment.is_swung() || moment.common.ring != 0.0)
}

/// Where the oscillators of a note begin.
fn phases(
    motion: &Motion,
    step: &Step,
    modulator: impl FnOnce() -> Harmonics,
) -> [[Phase; UNISON]; 2] {
    let begins = &step.begins;
    let chance = match begins.phase {
        StartPhase::Chance => begins.chance.of_note(motion.voice.note()),
        // The same for each note, in every synthesizer.
        StartPhase::Fixed => Chance::new(0),
    };
    let chance = chance.of(PHASES);
    let mut phases = [[Phase::default(); UNISON]; 2];
    if begins.counts == [1, 1] && is_bound(&step.whole) {
        // As if both had begun a part of a cycle ago, the second one at its peak and the first one at 0.
        // From there, the first one swings the same way before as after. Otherwise a second one at the
        // same pitch or an octave below could leave a constant part, and the note would thump.
        let ago = match begins.phase {
            StartPhase::Chance => chance.of(0).share(),
            StartPhase::Fixed => 0.0,
        };
        let modulator = modulator();
        let [first, second] = motion.ends[1].hertz;
        let (ratio, depth) = (second / first, motion.now(&step.whole).swing);
        let aim = &motion.ends[1];
        let wave = usize::from(aim.positions[1] >= 0.5);
        let peak = match motion.chosen.waves[wave] {
            Waveform::Pulse => 0.5 * aim.widths[wave],
            _ => 0.25,
        };
        let now = peak + ago * ratio;
        let swung = depth / ratio * (modulator.sum(now) - modulator.sum(peak));
        return [ago + swung, now].map(|cycles| {
            let mut phases = [Phase::default(); UNISON];
            phases[0] = Phase::new(Phase::offset(cycles));
            phases
        });
    }
    for (which, phases) in phases.iter_mut().enumerate() {
        // Alone, with a fixed phase, it starts at 0, which is silent in every wave.
        if begins.phase == StartPhase::Fixed && begins.counts[which] == 1 {
            continue;
        }
        for (copy, phase) in phases.iter_mut().enumerate() {
            let of = (UNISON * which + copy) as u64;
            let [a, b, c, d, ..] = chance.of(of).bits().to_be_bytes();
            *phase = Phase::new(u32::from_be_bytes([a, b, c, d]));
        }
    }
    if begins.phase == StartPhase::Chance && begins.counts == [1, 1] {
        // As if both had begun together, a part of a cycle of the first one ago. If they could be
        // anywhere, a bass would now and then begin without its lowest tone. But if they were exactly
        // together, all notes would sound alike, so the second one is up to a sixth of a cycle of the
        // faster one ahead or behind.
        let ago = chance.of(0).share();
        let ahead = (chance.of(1).share() - 0.5) / 3.0;
        let [first, second] = motion.ends[1].hertz;
        let ratio = second / first;
        let cycles = ago * ratio + ahead * math::min(ratio, 1.0);
        phases[1][0] = Phase::new(Phase::offset(cycles));
    }
    phases
}

//! The voices together: which note plays where, at which rate, and what is left after them.

use std::ops::Range;
use std::sync::Arc;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Controls, Node, NodeError, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Key};
use tonemill_core::profile::Fidelity;
use tonemill_core::unit::{QuarterNotes, Rate, Seconds};
use tonemill_core::{Flicks, NoteEvent, Sample, math};

use super::moment::{Moment, Numbers};
use super::slow::SlowPhase;
use super::sound::{Rates, Scratch, Sound, Stage, Task};
use super::voice::{Chosen, Motion, Shared, UNISON};
use super::waves::Waves;
use super::{
    ATTACK, DECAY, FILTER, FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE, Filtering, GLIDE,
    GLIDE_NOTES, GLIDE_TIME, MODE, MODULATION, NO_GLIDE, NOISE_COLOUR, OUT, RELEASE, SLOPE,
    SLOW_RATE, SLOW_RESTART, SLOW_WAVE, START_PHASE, SlowWave, StartPhase, UNISON_COUNT, WAVE,
    Waveform,
};
use crate::common::{activity, fade, hold, line, steps_per_second};
use crate::tools::{
    EnvelopeTimes, Factor, Glide, GlideNotes, GlideTime, Held, Memory, NoiseColour, Phase, Playing,
    Slope, Voice, VoiceAction, VoiceMode, Voices, Wave, number, scatter, whole,
};

/// The parameters that are no numbers, and those that no voice follows.
#[derive(Debug)]
struct Places {
    mode: Place<VoiceMode>,
    glide: Place<Seconds>,
    glide_time: Place<GlideTime>,
    glide_notes: Place<GlideNotes>,
    start_phase: Place<StartPhase>,
    waves: [Place<Waveform>; 2],
    unison: [Place<u32>; 2],
    noise_colour: Place<NoiseColour>,
    filter: Place<Filtering>,
    slope: Place<Slope>,
    /// Attack, decay and release for the level, and then for the filter and the pitch.
    times: [[Place<Seconds>; 3]; 2],
    slow_rates: [Place<Rate>; 2],
    slow_waves: [Place<SlowWave>; 2],
    slow_restarts: [Place<bool>; 2],
}

/// The place of a parameter for both of what there are two.
fn both<T: Choice>(start: &Start<'_>, key: Key<T>) -> Result<[Place<T>; 2], NodeError> {
    Ok([start.place(key.at(0))?, start.place(key.at(1))?])
}

impl Places {
    fn new(start: &Start<'_>) -> Result<Self, NodeError> {
        let times = |[attack, decay, release]: [Key<Seconds>; 3]| -> Result<_, NodeError> {
            Ok([
                start.place(attack)?,
                start.place(decay)?,
                start.place(release)?,
            ])
        };
        Ok(Self {
            mode: start.place(MODE)?,
            glide: start.place(GLIDE)?,
            glide_time: start.place(GLIDE_TIME)?,
            glide_notes: start.place(GLIDE_NOTES)?,
            start_phase: start.place(START_PHASE)?,
            waves: both(start, WAVE)?,
            unison: [
                start.place(UNISON_COUNT.at(0))?,
                start.place(UNISON_COUNT.at(1))?,
            ],
            noise_colour: start.place(NOISE_COLOUR)?,
            filter: start.place(FILTER)?,
            slope: start.place(SLOPE)?,
            times: [
                times([ATTACK, DECAY, RELEASE])?,
                times([FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE])?,
            ],
            slow_rates: [start.place(SLOW_RATE.at(0))?, start.place(SLOW_RATE.at(1))?],
            slow_waves: both(start, SLOW_WAVE)?,
            slow_restarts: [
                start.place(SLOW_RESTART.at(0))?,
                start.place(SLOW_RESTART.at(1))?,
            ],
        })
    }

    fn playing<S: Sample>(&self, controls: &Controls<'_, S>) -> Playing {
        let Seconds(seconds) = controls.parameter(self.glide).now;
        let seconds = if seconds > NO_GLIDE { seconds } else { 0.0 };
        Playing {
            mode: controls.parameter(self.mode).now,
            glide: Glide {
                seconds,
                time: controls.parameter(self.glide_time).now,
                notes: controls.parameter(self.glide_notes).now,
            },
            ..Playing::default()
        }
    }

    fn times<S: Sample>(&self, controls: &Controls<'_, S>) -> [EnvelopeTimes; 2] {
        self.times.map(|times| {
            let [attack, decay, release] = times.map(|place| controls.parameter(place).now.0);
            EnvelopeTimes {
                attack,
                decay,
                release,
            }
        })
    }

    /// The length of a cycle of each slow oscillator, if it was sent in quarter notes.
    fn cycles<S: Sample>(&self, controls: &Controls<'_, S>) -> [Option<QuarterNotes>; 2] {
        self.slow_rates.map(|place| controls.cycle(place))
    }

    /// Where the bars say that oscillators with these cycles are at the end of the control step.
    fn bars<S: Sample>(
        cycles: [Option<QuarterNotes>; 2],
        controls: &Controls<'_, S>,
    ) -> [Option<f64>; 2] {
        let transports = controls.transports();
        let transport = transports.at_end();
        let end = controls.sample() + controls.session().step().samples() as u64;
        cycles.map(|cycle| {
            let QuarterNotes(length) = cycle?;
            let time = Flicks::from_sample(end, controls.session().rate());
            let position = transport.position(time).as_quarter_notes_f64();
            (transport.is_running() && length > 0.0).then_some(position / length)
        })
    }
}

/// How the notes that start in a control step begin.
#[derive(Debug, Clone, Copy)]
struct Begins {
    waves: [Waveform; 2],
    counts: [usize; 2],
    filter: Filtering,
    slope: Slope,
    colour: NoiseColour,
    phase: StartPhase,
    restarts: [bool; 2],
    bars: [Option<f64>; 2],
}

/// The states of all places at the rate of a stage.
#[derive(Debug, Clone, Copy)]
struct At {
    stage: usize,
    /// Which of the two lists of states belongs to it.
    states: usize,
}

/// All voices, and how they are computed together.
#[derive(Debug)]
struct Ensemble<S> {
    motions: Box<[Option<Motion>]>,
    /// Twice, for the time in which the voices change from one rate to another.
    states: [Box<[Option<Sound<S>>]>; 2],
    /// As they are, with a few sines, with modulation at audio rate, and with drive.
    stages: [Stage<S>; 3],
    now: At,
    /// The stage from which the voices change, and how many control steps have passed since.
    before: Option<(At, usize)>,
    /// For so many control steps a lower stage would do.
    calm: usize,
    scratch: Scratch<S>,
    /// One control step for each side of the stage from which the voices change.
    other: [Box<[S]>; 2],
    waves: Arc<Waves<S>>,
    own: Option<Wave<S>>,
    /// The highest level of the sound that modulates the voices.
    swing: Held,
    /// What the random waves of slow oscillators follow from that do not start with each note.
    slow_key: u64,
}

/// What there is during a control step.
#[derive(Debug, Clone, Copy)]
struct Step {
    shared: Shared,
    begins: Begins,
    playing: Playing,
}

/// The rates at which voices are computed.
const PLAIN: usize = 0;
const MODULATED: usize = 1;
const DRIVEN: usize = 2;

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
    voices: Voices,
    ensemble: Ensemble<S>,
    step: Option<Step>,
    /// The gains of one control step.
    gains: Box<[S]>,
}

fn stages<S: Sample>(session: &Session) -> Option<[Stage<S>; 3]> {
    let (rate, step, profile) = (session.rate(), session.step(), session.profile());
    let most = profile.oversampling();
    // From 88.2 kHz up, half of it leads as far.
    let most_driven = if rate.hz() < 88_200 { 32 } else { 16 };
    let stage = |factor: u32, is_driven| {
        let rates = Rates::new(Factor::at_most(factor), rate, step)?;
        let fidelity: Fidelity = profile.fidelity();
        Some(Stage::new(rates, is_driven, fidelity, rate, step))
    };
    Some([
        stage(2, false)?,
        stage((most / 4).min(8), false)?,
        stage(most.min(most_driven), true)?,
    ])
}

impl<S: Sample> Running<S> {
    pub(super) fn new(
        start: &Start<'_>,
        voices: usize,
        own: Option<Wave<S>>,
        waves: Arc<Waves<S>>,
    ) -> Result<Self, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(voices, rate, step);
        let too_long = || NodeError::Other("the control step is too long".into());
        let stages = stages(session).ok_or_else(too_long)?;
        let raised = stages.iter().map(|stage| stage.rates.factor.get()).max();
        let raised = raised.unwrap_or(1) * step.samples();
        let sound = || vec![S::ZERO; step.samples()].into_boxed_slice();
        let places = voices.places();
        Ok(Self {
            output: start.place(OUT)?,
            input: start.place(MODULATION)?,
            places: Places::new(start)?,
            numbers: Numbers::new(start)?,
            slow: [SlowPhase::default(); 2],
            cycles: [None; 2],
            ensemble: Ensemble {
                motions: vec![None; places].into(),
                states: [vec![None; places].into(), vec![None; places].into()],
                stages,
                now: At {
                    stage: PLAIN,
                    states: 0,
                },
                before: None,
                calm: 0,
                scratch: Scratch::new(raised),
                other: [sound(), sound()],
                waves,
                own,
                swing: Held::new(rate, step),
                slow_key: 0,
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
        let bars = Places::bars(cycles, controls);
        for (which, slow) in self.slow.iter_mut().enumerate() {
            let hertz = controls
                .parameter(self.places.slow_rates[which])
                .map(f64::from);
            // While the length of a cycle moves, the bars would lead it through many cycles.
            let stands = cycles[which] == self.cycles[which];
            slow.begin(hertz, seconds, bars[which].filter(|_| stands));
        }
        self.cycles = cycles;
        let [level, filter] = self.places.times(controls);
        let soft = EnvelopeTimes {
            attack: math::max(level.attack, EnvelopeTimes::SHORTEST),
            ..level
        };
        let now = |place| controls.parameter(place).now;
        let shared = Shared {
            rate: session.rate(),
            step: session.step(),
            sample: controls.sample(),
            moments: self.numbers.read(controls),
            slow: self.slow,
            slow_waves: self
                .places
                .slow_waves
                .map(|place| controls.parameter(place).now),
            level_rates: level.rates(session.rate()),
            soft_rates: soft.rates(session.rate()),
            filter_rates: filter.rates(session.rate()),
        };
        let step = Step {
            shared,
            begins: Begins {
                waves: self.places.waves.map(now),
                counts: self.places.unison.map(|place| {
                    let count = usize::try_from(controls.parameter(place).now);
                    count.map_or(UNISON, |count| count.clamp(1, UNISON))
                }),
                filter: controls.parameter(self.places.filter).now,
                slope: controls.parameter(self.places.slope).now,
                colour: controls.parameter(self.places.noise_colour).now,
                phase: controls.parameter(self.places.start_phase).now,
                restarts: self
                    .places
                    .slow_restarts
                    .map(|place| controls.parameter(place).now),
                bars,
            },
            playing: self.places.playing(controls),
        };
        self.ensemble.begin_step(&self.voices, &step.shared);
        self.step = Some(step);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let Some(step) = &mut self.step else {
            return;
        };
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let places = piece.offset()..piece.offset() + piece.frames();
            if !piece.notes().is_empty() {
                self.ensemble
                    .hear(&mut self.voices, piece.notes(), step, places.start);
                // They may have begun anew with a note.
                self.slow = step.shared.slow;
            }
            let input = piece.input(self.input).channel(0).unwrap_or(&[]);
            let mut output = piece.output(self.output);
            let Some([left, right]) = output.channel_array_mut() else {
                continue;
            };
            let sides = [left, right];
            self.ensemble.compute(
                &self.voices,
                &step.shared,
                places.clone(),
                input,
                sides,
                &mut self.gains,
            );
            let level = &mut self.gains[..places.len()];
            let ends = step
                .shared
                .moments
                .each_ref()
                .map(|moment| moment.common.level);
            line(ends, step.shared.step).write(places.start, level);
            for side in output.channels_mut() {
                for (sample, level) in side.iter_mut().zip(&*level) {
                    *sample *= *level;
                }
            }
            hold(&mut output);
        }
    }

    fn end_step(&mut self) -> Activity {
        self.ensemble.end_step(&mut self.voices);
        activity(self.voices.end_step() && self.ensemble.is_silent())
    }
}

impl<S: Sample> Ensemble<S> {
    /// The control steps in which the voices change from one rate to another. For so short a time
    /// both are heard, though they do not line up.
    fn change_steps(shared: &Shared) -> usize {
        let steps = 0.005 * f64::from(shared.rate.hz()) / number(shared.step.samples());
        whole(steps.ceil()).max(1)
    }

    fn begin_step(&mut self, voices: &Voices, shared: &Shared) {
        for (place, _) in voices.sounding() {
            if let Some(motion) = &mut self.motions[place] {
                motion.begin_step(shared);
            }
        }
        self.choose_stage(voices, shared);
        for at in self.stages_in_use().into_iter().flatten() {
            let rates = self.stages[at.stage].rates;
            for (place, _) in voices.sounding() {
                let sound = &mut self.states[at.states][place];
                if let (Some(sound), Some(motion)) = (sound, &self.motions[place]) {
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
            .filter_map(|(place, _)| self.motions[place].as_ref());
        let is_fast = |motion: &Motion, which: usize| {
            motion.chosen.waves[which] == Waveform::Pulse
                && motion.width_per_second(which, shared) > WIDTH * motion.ends[1].hertz[which]
        };
        let wanted = if is_used(|moment| moment.common.drive) {
            DRIVEN
        } else if is_used(|moment| {
            let common = &moment.common;
            common.ring + common.by_other + common.by_input
        }) || motions.any(|motion| is_fast(motion, 0) || is_fast(motion, 1))
        {
            MODULATED
        } else {
            PLAIN
        };

        let seconds = number(shared.step.samples()) / f64::from(shared.rate.hz());
        let is_idle = voices.sounding().next().is_none() && self.stages[self.now.stage].is_silent;
        self.calm = if wanted < self.now.stage {
            self.calm + 1
        } else {
            0
        };
        let waits = wanted < self.now.stage && number(self.calm) * seconds < CALM;
        if wanted == self.now.stage || (waits && !is_idle) {
            return;
        }
        let next = At {
            stage: wanted,
            states: 1 - self.now.states,
        };
        self.stages[wanted].reset();
        for (place, _) in voices.sounding() {
            let sound = self.states[self.now.states][place].as_ref();
            self.states[next.states][place] = sound.map(Sound::moved);
        }
        if !is_idle {
            self.before = Some((self.now, 0));
        }
        self.now = next;
        self.calm = 0;
    }

    /// Hears the notes that change before a sample of the control step.
    fn hear(&mut self, voices: &mut Voices, notes: &[NoteEvent], step: &mut Step, place: usize) {
        let sample = step.shared.sample + place as u64;
        let mut is_first = voices.sounding().next().is_none();
        voices.hear(
            sample,
            notes,
            step.playing,
            &mut (&mut *self, &mut *step),
            |(ensemble, step), at| {
                let motion = ensemble.motions[at].as_ref();
                let sound = ensemble.states[ensemble.now.states][at].as_ref();
                let (Some(motion), Some(sound)) = (motion, sound) else {
                    return 0.0;
                };
                motion.level(&step.shared, place) * sound.level()
            },
            |(ensemble, step), action| {
                match &action {
                    VoiceAction::Start { voice, .. } if std::mem::take(&mut is_first) => {
                        let share = number(place) / number(step.shared.step.samples());
                        for (slow, bars) in step.shared.slow.iter_mut().zip(step.begins.bars) {
                            slow.restart(share, bars);
                        }
                        ensemble.slow_key = key_of(voice);
                    }
                    _ => {}
                }
                ensemble.act(action, step, place);
            },
        );
        // What was told to a voice moves it from here on.
        for (at, voice) in voices.sounding() {
            let Some(motion) = &mut self.motions[at] else {
                continue;
            };
            if motion.voice == *voice {
                continue;
            }
            motion.change(*voice, &step.shared, place);
            for used in [Some(self.now), self.before.map(|(at, _)| at)]
                .into_iter()
                .flatten()
            {
                if let Some(sound) = &mut self.states[used.states][at] {
                    sound.aim(motion, &step.shared, &self.stages[used.stage].rates, place);
                }
            }
        }
    }

    fn act(&mut self, action: VoiceAction, step: &Step, place: usize) {
        let shared = &step.shared;
        let in_use = self.stages_in_use().into_iter().flatten();
        match action {
            VoiceAction::Start { place: at, voice } => {
                let motion = self.start(&voice, step, place);
                let phases = phases(&voice, &step.begins);
                let key = scatter(key_of(&voice) ^ NOISE);
                for used in in_use {
                    let colour = step.begins.colour;
                    let mut sound = Sound::new(phases, key, colour, shared.rate);
                    sound.start(&motion, shared, &self.stages[used.stage].rates, place);
                    self.states[used.states][at] = Some(sound);
                }
                self.motions[at] = Some(motion);
            }
            VoiceAction::Continue { place: at, voice } => {
                if let Some(motion) = &mut self.motions[at] {
                    motion.go_on(&voice, shared, place);
                }
            }
            VoiceAction::Release { place: at, .. } => {
                if let Some(motion) = &mut self.motions[at] {
                    motion.release(shared, place);
                }
                for used in in_use {
                    if let Some(sound) = &mut self.states[used.states][at] {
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
            VoiceAction::Finish { place: at, .. } => self.finish(at, shared, place),
            // Another one starts there at once.
            VoiceAction::Drop { .. } => {}
        }
    }

    fn start(&self, voice: &Voice, step: &Step, place: usize) -> Motion {
        let Begins {
            waves,
            counts,
            filter,
            slope,
            phase,
            restarts,
            ..
        } = step.begins;
        let key = key_of(voice);
        let chosen = Chosen {
            waves,
            counts,
            filter,
            slope,
            is_soft: phase == StartPhase::Chance || counts != [1, 1],
            restarts,
            slow_keys: [0, 1].map(|slow: usize| {
                let key = if restarts[slow] { key } else { self.slow_key };
                scatter(key ^ (SLOW + slow as u64))
            }),
        };
        Motion::new(*voice, chosen, &step.shared, place)
    }

    /// Computes the rest of a fading voice at once, held as it is before a sample of the control step.
    fn finish(&mut self, at: usize, shared: &Shared, place: usize) {
        let Some(motion) = &self.motions[at] else {
            return;
        };
        let motion = motion.held(shared, place);
        let held = shared.held(place);
        for used in self.stages_in_use().into_iter().flatten() {
            let Some(sound) = &mut self.states[used.states][at] else {
                continue;
            };
            let stage = &mut self.stages[used.stage];
            sound.hold(&stage.rates, place);
            let task = Task {
                shared: &held,
                waves: &self.waves,
                own: self.own.as_ref(),
                swing: [0.0; 2],
                places: 0..shared.step.samples(),
            };
            stage.finish(&motion, sound, &task, &mut self.scratch);
        }
    }

    /// Computes a stretch of all voices.
    fn compute(
        &mut self,
        voices: &Voices,
        shared: &Shared,
        places: Range<usize>,
        input: &[S],
        mut output: [&mut [S]; 2],
        gains: &mut [S],
    ) {
        // Without voices it hears nothing, so that it can rest beside a sound that goes on.
        let is_modulated = voices.sounding().next().is_some()
            && shared
                .moments
                .iter()
                .any(|moment| moment.common.by_input != 0.0);
        let input = is_modulated.then_some(input);
        for sample in input.into_iter().flatten() {
            let sample = (*sample).into().abs();
            if sample.is_finite() {
                self.swing.hear(sample);
            }
        }
        let frames = places.len();
        let before = self.before;
        for (which, used) in self.stages_in_use().into_iter().enumerate() {
            let Some(At { stage, states }) = used else {
                continue;
            };
            let stage = &mut self.stages[stage];
            let output = if which == 0 {
                output.each_mut().map(|side| &mut **side)
            } else {
                self.other.each_mut().map(|side| &mut side[..frames])
            };
            if stage.is_silent && voices.sounding().next().is_none() {
                for side in output {
                    side.fill(S::ZERO);
                }
                continue;
            }
            stage.listen(input);
            let task = Task {
                shared,
                waves: &self.waves,
                own: self.own.as_ref(),
                swing: self.swing.ends(),
                places: places.clone(),
            };
            let motions = self.motions.iter().zip(self.states[states].iter_mut());
            let sounding = motions.enumerate().filter_map(|(place, (motion, sound))| {
                voices.voice(place)?;
                Some((motion.as_ref()?, sound.as_mut()?))
            });
            stage.compute(sounding, &task, &mut self.scratch, output);
        }
        let Some((_, passed)) = before else {
            return;
        };
        let steps = number(Self::change_steps(shared));
        let share = |passed: usize| {
            let share = number(passed) / steps;
            share * share * (3.0 - 2.0 * share)
        };
        let gains = &mut gains[..frames];
        // The one that stays has its whole share at the end.
        line([1.0 - share(passed), 1.0 - share(passed + 1)], shared.step)
            .write(places.start, gains);
        for (side, other) in output.into_iter().zip(&self.other) {
            fade(side, &other[..frames], gains);
        }
    }

    fn end_step(&mut self, voices: &mut Voices) {
        for used in self.stages_in_use().into_iter().flatten() {
            self.stages[used.stage].end_step();
            for place in 0..voices.places() {
                if voices.voice(place).is_none() {
                    continue;
                }
                if let Some(sound) = &mut self.states[used.states][place] {
                    sound.end_step();
                }
            }
        }
        for place in 0..voices.places() {
            let sound = &self.states[self.now.states][place];
            let is_over = sound.as_ref().is_none_or(Sound::is_over);
            if voices.voice(place).is_some() && is_over {
                voices.free(place);
            }
        }
        self.swing.end_step();
        // While it rests nothing here counts on, so it must not make a difference.
        if voices.sounding().next().is_none() {
            self.swing.reset();
            if self.is_silent() {
                self.before = None;
                self.calm = 0;
            }
        }
    }

    fn is_silent(&self) -> bool {
        let mut stages = self.stages_in_use().into_iter().flatten();
        stages.all(|used| self.stages[used.stage].is_silent)
    }
}

// What the chance of a note is for.
const PHASES: u64 = 0x5048_4153;
const NOISE: u64 = 0x4E4F_4953;
const SLOW: u64 = 0x534C_4F57;

/// What the chance of a note follows from: its id, and the sample at which it began to sound.
fn key_of(voice: &Voice) -> u64 {
    scatter(voice.note().id().0 ^ scatter(voice.start()))
}

/// Where the oscillators of a note begin.
fn phases(voice: &Voice, begins: &Begins) -> [[Phase; UNISON]; 2] {
    let key = match begins.phase {
        StartPhase::Chance => key_of(voice),
        StartPhase::Fixed => 0,
    };
    let mut phases = [[Phase::default(); UNISON]; 2];
    for (which, phases) in phases.iter_mut().enumerate() {
        // Alone, with a fixed phase, it starts at 0, which is silent in every wave.
        if begins.phase == StartPhase::Fixed && begins.counts[which] == 1 {
            continue;
        }
        for (voice, phase) in phases.iter_mut().enumerate() {
            let place = (UNISON * which + voice) as u64;
            let [a, b, c, d, ..] = scatter(key ^ scatter(PHASES + place)).to_be_bytes();
            *phase = Phase::new(u32::from_be_bytes([a, b, c, d]));
        }
    }
    phases
}

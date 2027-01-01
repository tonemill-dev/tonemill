//! The sound of one note of a piano, as the force with which its strings move the soundboard.

use std::f64::consts::LN_10;
use std::ops::Range;

use tonemill_core::{ControlStep, Note, Sample, SampleRate, math};

use super::Now;
use super::board::{highest, turn};
use super::four::{BLOCK, Four, LANES, Lanes};
use super::numbers;
use super::strings::{Instrument, Key, PARTIALS, Part, QUIET, Shared, Stroke, TONES, hertz, wider};
use crate::strike::{Loudness, Strike, pressed};
use crate::tools::{Point, TIMES, number, whole};

/// Samples that are computed from one place of a tone on its circle.
const TOGETHER: usize = 4;
/// Tones that are as quiet as this together are over: -100 dB. With more, soft high notes break off.
const OVER: f64 = 1e-5;
/// How many control steps pass between two looks at which tones are over, as each look costs time.
const CHECKS: u32 = 8;

/// The seconds in which the partials get to another gain. With less it cracks.
const GLIDES: f64 = 0.003;

/// The seconds in which a note gets to where its end is.
const LEANS: f64 = 0.06;

/// What the motion of a note follows from, so that a note that stays as it is costs nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Causes {
    now: Now,
    pitch: f64,
    pressure: f64,
    timbre: f64,
    is_released: bool,
    /// Whether the hammer touches its strings for another note.
    is_touched: bool,
}

/// What moves all tones of a note.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Motion {
    hertz: f64,
    /// How long it rings, as a multiple of what is natural.
    decay: f64,
    /// How much a hand and a damper add to the loss.
    damped: f64,
    loudness: Loudness,
}

impl Motion {
    /// How a tone turns with each sample, if its level grows by so many times *e* in a second beside
    /// its loss.
    fn turn(&self, part: &Part, grows: f64, rate: SampleRate) -> Point {
        /// How fast something ends that is bent beyond what the piano has.
        const GONE: f64 = 2_000.0;
        let hertz = part.ratio * self.hertz;
        let gone = if hertz > highest(rate) { GONE } else { 0.0 };
        let damped = self.damped * (1.0 + hertz / numbers::RELEASE_DARKENS);
        turn(hertz, part.loss / self.decay + damped + gone - grows, rate)
    }
}

/// What the dampers of a note do once its key is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dampers {
    /// They go up and down with the pedal.
    WithPedal,
    /// The pedal has jumped up while the key was down. If the key goes up as well within so many samples,
    /// and the pedal is still up, they end the note.
    Changing { left: usize },
    /// They end the note, wherever the pedal goes.
    Ending,
}

/// Tones that ring side by side.
#[derive(Debug, Clone, Copy)]
struct Group<S> {
    /// Where each one is on its circle, how it turns with each sample, and how all samples that are
    /// computed from one place move it.
    places: Lanes<S>,
    turns: Lanes<S>,
    moves: Lanes<S>,
    is_silent: bool,
}

impl<S: Sample> Group<S> {
    const SILENT: Self = Self {
        is_silent: true,
        places: Lanes::ZERO,
        turns: Lanes::ZERO,
        moves: Lanes::ZERO,
    };

    /// Lets one of them turn in another way with each sample.
    fn turn(&mut self, lane: usize, turn: Point) {
        let all = (1..TOGETHER).fold(turn, |all, _| all.by(turn));
        self.turns.set(lane, turn);
        self.moves.set(lane, all - Point::ONE);
    }

    /// Adds the next samples, each in four parts, of which the first is so many samples behind where the
    /// tones are.
    ///
    /// Some samples are computed from one place, as this takes a third less than to move the tones with
    /// each one. The sum is the same however a stretch of sound is cut.
    #[inline]
    fn add(&mut self, behind: usize, sums: &mut [Four<S>]) {
        let by_one = self.turns;
        let by_two = by_one.by(&by_one);
        let by_three = by_two.by(&by_one);
        let next = self.moves;
        let mut places = self.places;
        let at_once = |places: &Lanes<S>, sum: &mut Four<S>| {
            for place in &places.0 {
                *sum += place.up;
            }
        };
        let up = |places: &Lanes<S>, turns: &Lanes<S>, sum: &mut Four<S>| {
            for (place, turn) in places.0.iter().zip(&turns.0) {
                *sum += place.up_after(*turn);
            }
        };

        let head = ((TOGETHER - behind) % TOGETHER).min(sums.len());
        let (first, rest) = sums.split_at_mut(head);
        let mut parts = rest.chunks_exact_mut(TOGETHER);
        let one_by_one = |places: &mut Lanes<S>, from: usize, sums: &mut [Four<S>]| {
            for (behind, sum) in (from..).zip(sums) {
                match behind {
                    0 => at_once(places, sum),
                    1 => up(places, &by_one, sum),
                    2 => up(places, &by_two, sum),
                    _ => up(places, &by_three, sum),
                }
                if behind + 1 == TOGETHER {
                    *places = places.moved(&next);
                }
            }
        };
        one_by_one(&mut places, behind, first);
        for sums in &mut parts {
            let [one, two, three, four] = sums else {
                unreachable!("there are four");
            };
            at_once(&places, one);
            up(&places, &by_one, two);
            up(&places, &by_two, three);
            up(&places, &by_three, four);
            places = places.moved(&next);
        }
        one_by_one(&mut places, 0, parts.into_remainder());
        self.places = places;
    }

    /// Moves the tones by so many samples, for once.
    fn settle(&mut self, behind: usize) {
        for _ in 0..behind {
            self.places = self.places.by(&self.turns);
        }
    }
}

/// The gains of the partials of a note, as logarithms, and the way they go to others.
///
/// The turns of the tones hold how fast the gains grow. So the tones have to follow once when a way
/// begins, and once more when it is over.
#[derive(Debug)]
struct Gains {
    /// Where they are or go, and by how much they grow in a second until they are there.
    goals: [f64; PARTIALS],
    grows: [f64; PARTIALS],
    /// How many samples this takes.
    left: usize,
    is_moving: bool,
    /// Those from this one on belong to partials that do not sound.
    used: usize,
}

impl Gains {
    /// All partials as the hammer made them.
    const USUAL: Self = Self {
        goals: [0.0; PARTIALS],
        grows: [0.0; PARTIALS],
        left: 0,
        is_moving: false,
        used: 0,
    };

    /// Begins a way to other gains, or goes on with the one it is on, at a sample that is so many
    /// samples before the end of a control step.
    fn go(&mut self, to: Option<&Loudness>, ahead: usize, step: usize, rate: SampleRate) {
        let each_second = f64::from(rate.hz());
        let behind = number(self.left) / each_second;
        self.left = match (to, self.left) {
            (None, 0) => 0,
            // The turns only change when the note follows again, so this ends with a control step.
            (None, left) => ahead + left.saturating_sub(ahead).next_multiple_of(step),
            (Some(_), _) => ahead + whole(GLIDES * each_second).next_multiple_of(step),
        };
        self.is_moving = self.left > 0;
        let gains = self.goals[..self.used].iter_mut().zip(&mut self.grows);
        for (partial, (goal, grows)) in gains.enumerate() {
            // Where it is by now, which is not where it was to go if something else came between.
            let here = *goal - *grows * behind;
            if let Some(to) = to {
                *goal = math::ln(to.of(math::log2(number(partial + 1))));
            }
            *grows = if self.is_moving {
                (*goal - here) * each_second / number(self.left)
            } else {
                0.0
            };
        }
    }

    /// Lets some samples pass.
    fn pass(&mut self, samples: usize) {
        self.left = self.left.saturating_sub(samples);
    }
}

/// The sound of one note.
#[derive(Debug)]
pub(super) struct Sound<S> {
    rate: SampleRate,
    /// The samples in a control step.
    step: usize,
    instrument: Shared<S>,
    /// Its key, and how the hammer struck it.
    key: usize,
    stroke: Option<Stroke>,
    /// How loud its knock is.
    knock: f64,
    /// How many samples it takes until the hammer arrives.
    waits: usize,
    /// How many samples have passed since then, up to the end of the onset.
    passed: usize,
    /// The tones, each with the number of its part.
    groups: [Group<S>; TONES / LANES],
    parts: [u16; TONES],
    count: usize,
    /// From this one on, all groups are silent.
    used: usize,
    /// By how many samples the tones are behind what was heard.
    behind: usize,
    /// The tones wait for the end of the onset, and so do these.
    gains: Gains,
    /// How many control steps it has sounded.
    steps: u32,
    /// How far the note as a whole is to the right, where its end is, how much it moves there with each
    /// sample of this control step, and which share of what is left that is.
    lean: S,
    lean_at_end: S,
    leans: S,
    leans_by: f64,
    /// The note as it was when the tones last followed it, and whether more than that has changed.
    note: Option<Note>,
    is_stale: bool,
    causes: Option<Causes>,
    motion: Motion,
    /// Its pitch at the strike, in semitones without the stretch and in hertz with everything.
    pub(super) pitch: f64,
    struck: f64,
    is_released: bool,
    dampers: Dampers,
    /// When the hammer touches the strings again, in samples.
    touched: Range<u64>,
}

impl<S: Sample> Sound<S> {
    pub(super) fn new(rate: SampleRate, step: ControlStep, instrument: Shared<S>) -> Self {
        Self {
            rate,
            step: step.samples(),
            instrument,
            key: 0,
            stroke: None,
            knock: 0.0,
            waits: 0,
            passed: 0,
            groups: [Group::SILENT; TONES / LANES],
            parts: [0; TONES],
            count: 0,
            used: 0,
            behind: 0,
            gains: Gains::USUAL,
            steps: 0,
            lean: S::ZERO,
            lean_at_end: S::ZERO,
            leans: S::ZERO,
            leans_by: {
                let step = number(step.samples());
                (1.0 - math::exp(-step / (LEANS * f64::from(rate.hz())))) / step
            },
            note: None,
            is_stale: false,
            causes: None,
            motion: Motion::default(),
            pitch: 0.0,
            struck: 0.0,
            is_released: false,
            dampers: Dampers::WithPedal,
            touched: 0..0,
        }
    }

    fn key(&self) -> &Key<S> {
        self.instrument.key(self.key)
    }

    pub(super) fn release(&mut self) {
        self.is_released = true;
        if matches!(self.dampers, Dampers::Changing { .. }) {
            self.dampers = Dampers::Ending;
        }
        self.is_stale = true;
    }

    /// Whether a change of pedal ends the note.
    pub(super) fn is_ending(&self) -> bool {
        self.dampers == Dampers::Ending
    }

    /// The pedal jumps up from fully down, so the dampers fall on the strings of all keys that are up.
    pub(super) fn pedal_up(&mut self, now: &Now) {
        self.dampers = if self.is_released {
            Dampers::Ending
        } else {
            let seconds = TIMES / (now.damps() * self.key().damper());
            let left = whole(seconds * f64::from(self.rate.hz()));
            Dampers::Changing { left }
        };
    }

    /// The pedal is down again, at least in part.
    pub(super) fn pedal_down(&mut self) {
        if self.dampers != Dampers::Ending {
            self.dampers = Dampers::WithPedal;
        }
    }

    /// The hammer strikes its strings for another note that begins at a sample, and touches them during these ones.
    pub(super) fn strike_again(&mut self, sample: u64, touches: &Range<u64>) {
        self.touched = joined(&self.touched, sample, touches);
        self.is_stale = true;
    }

    /// Starts a note at a sample. Its hammer waits first for so many samples that are computed, and is stronger or
    /// weaker by a share.
    pub(super) fn strike(&mut self, note: &Note, now: &Now, sample: u64, waits: usize, off: f64) {
        self.pitch = note.pitch(sample).semitones();
        self.key = Instrument::<S>::nearest(self.pitch + now.tuning);
        self.is_released = false;
        self.dampers = Dampers::WithPedal;
        self.touched = 0..0;
        self.waits = waits;
        self.passed = 0;
        self.knock = now.noise;
        self.struck = math::clamp(self.hertz(self.pitch, now), 16.0, 16_000.0);
        // The onset knows of no timbre, so the tones begin without it and go there from its end on.
        self.causes = None;
        self.motion = Motion {
            loudness: Loudness::new([self.struck; 2], 0.0),
            ..self.motion_of(&self.causes(note, now, sample))
        };
        self.gains = Gains::USUAL;
        self.is_stale = true;

        let velocity = 1.0 - now.velocity * (1.0 - note.velocity().get());
        let velocity = math::min(velocity * (1.0 + off), 1.0);
        self.groups[..self.used].fill(Group::SILENT);
        (self.count, self.used, self.behind, self.steps) = (0, 0, 0, 0);
        if velocity <= 0.0 {
            self.stroke = None;
            return;
        }
        let key = self.key();
        let stroke = key.stroke(velocity, now.hammer);
        // What is left of the lean of the soundboard is taken away, so that each key is in its place.
        let place = math::tanh(key.place() * now.seat.span() * LN_10 / 40.0);
        let place = place / now.seat.spread();
        [self.lean, self.lean_at_end] = stroke.leans.map(|lean| S::from_f64(place - lean));
        self.lean_on();
        self.stroke = Some(stroke);
        self.start_tones(&stroke);
    }

    /// Lets the tones begin, unheard until the onset is over.
    fn start_tones(&mut self, stroke: &Stroke) {
        let key = self.instrument.key(self.key);
        let levels = key.parts.iter().map(|part| key.start(stroke, part).level());
        let strongest = levels.fold(0.0, math::max);
        for (index, part) in (0..).zip(&key.parts) {
            let start = key.start(stroke, part);
            let is_too_high = part.ratio * self.motion.hertz > highest(self.rate);
            if start.level() <= QUIET * strongest || is_too_high {
                continue;
            }
            let group = &mut self.groups[self.count / LANES];
            let lane = self.count % LANES;
            group.is_silent = false;
            group.places.set(lane, start);
            group.turn(lane, self.motion.turn(part, 0.0, self.rate));
            self.parts[self.count] = index;
            self.gains.used = self.gains.used.max(part.partial + 1);
            self.count += 1;
        }
        self.used = self.count.div_ceil(LANES);
    }

    fn causes(&self, note: &Note, now: &Now, sample: u64) -> Causes {
        let now = if self.is_ending() {
            now.with_dampers()
        } else {
            *now
        };
        Causes {
            now,
            pitch: note.pitch(sample).semitones(),
            pressure: note.pressure(sample).get(),
            timbre: note.timbre(sample).get(),
            is_released: self.is_released,
            is_touched: self.touched.contains(&sample),
        }
    }

    /// What moves the tones.
    fn motion_of(&self, causes: &Causes) -> Motion {
        let now = &causes.now;
        let hertz = self.hertz(causes.pitch, now);
        let released = if causes.is_released {
            now.damps() * self.key().damper()
        } else {
            0.0
        };
        let touched = if causes.is_touched {
            TIMES / numbers::STRUCK_AGAIN
        } else {
            0.0
        };
        Motion {
            hertz,
            decay: now.decay,
            damped: released + touched + TIMES * pressed(now.pressure * causes.pressure),
            loudness: Loudness::new(
                [self.struck, hertz],
                now.timbre * numbers::TIMBRE * (causes.timbre - 0.5),
            ),
        }
    }

    fn hertz(&self, pitch: f64, now: &Now) -> f64 {
        let stretched = self.key().stretch + wider(self.pitch, now.stretch);
        hertz(pitch + now.tuning + stretched)
    }

    /// Lets the tones go to where the note and the parameters are at a sample, which is so many samples
    /// ahead.
    pub(super) fn follow(&mut self, note: &Note, now: &Now, sample: u64, ahead: usize) {
        self.is_stale = false;
        self.note = Some(*note);
        let causes = self.causes(note, now, sample);
        if self.causes == Some(causes) && !self.gains.is_moving {
            return;
        }
        self.causes = Some(causes);
        let motion = self.motion_of(&causes);
        if motion == self.motion && !self.gains.is_moving {
            return;
        }
        let is_other = motion.loudness != self.motion.loudness;
        let to = is_other.then_some(&motion.loudness);
        self.gains.go(to, ahead, self.step, self.rate);
        self.motion = motion;
        self.settle();
        let parts = &self.instrument.key(self.key).parts;
        for (tone, part) in self.parts[..self.count].iter().enumerate() {
            let group = &mut self.groups[tone / LANES];
            if !group.is_silent {
                let part = &parts[usize::from(*part)];
                let turn = motion.turn(part, self.gains.grows[part.partial], self.rate);
                group.turn(tone % LANES, turn);
            }
        }
    }

    /// Lets all tones be where they are heard.
    fn settle(&mut self) {
        if self.behind > 0 {
            for group in &mut self.groups[..self.used] {
                group.settle(self.behind);
            }
            self.behind = 0;
        }
    }

    /// Lets the note as a whole go on to where its end is, in a line for each control step, as the
    /// processor would wait for each sample otherwise.
    fn lean_on(&mut self) {
        /// Nobody hears a step as small as this.
        const THERE: f64 = 1e-4;
        let left: f64 = (self.lean_at_end - self.lean).into();
        if left.abs() < THERE {
            (self.lean, self.leans) = (self.lean_at_end, S::ZERO);
        } else {
            self.leans = S::from_f64(left * self.leans_by);
        }
    }

    /// Whether it has to follow a note.
    pub(super) fn is_behind(&self, note: &Note) -> bool {
        self.is_stale || self.note.as_ref() != Some(note)
    }
}

/// When a hammer touches strings that it strikes again, for a note that begins at a sample.
///
/// If it still touches them for a note before that one, it does not let go of them in between. By chance the later note
/// can arrive first, and then it touches them until the earlier one is done.
fn joined(before: &Range<u64>, sample: u64, touches: &Range<u64>) -> Range<u64> {
    if sample < before.end {
        before.start.min(touches.start)..before.end.max(touches.end)
    } else {
        touches.clone()
    }
}

impl<S: Sample> Strike<S> for Sound<S> {
    /// Adds the next samples of the force to the first channel, and what of it belongs to the sides to
    /// the second one.
    /// Leaves its force alone in the first memory.
    fn add_rest(&mut self, [middle, side]: [&mut [S]; 2], [force, ..]: [&mut [S]; 3]) {
        let force = &mut force[..middle.len()];
        force.fill(S::ZERO);
        let waits = self.waits.min(force.len());
        self.waits -= waits;
        let struck = &mut force[waits..];
        let mut rings_from = 0;
        if let Some(stroke) = &self.stroke {
            let key = self.instrument.key(self.key);
            let [onset, end] = key.lasts();
            key.add_onset(stroke, self.passed, self.knock, struck);
            rings_from = onset.saturating_sub(self.passed).min(struck.len());
            self.passed += struck.len();
            if self.passed >= end {
                self.stroke = None;
            }
        }
        let ringing = &mut struck[rings_from..];
        self.gains.pass(ringing.len());
        for force in ringing.chunks_mut(BLOCK) {
            let mut sums = [Four::ZERO; BLOCK];
            let sums = &mut sums[..force.len()];
            let groups = self.groups[..self.used].iter_mut();
            for group in groups.filter(|group| !group.is_silent) {
                group.add(self.behind, sums);
            }
            self.behind = (self.behind + sums.len()) % TOGETHER;
            for (sample, sum) in force.iter_mut().zip(sums) {
                *sample += sum.sum();
            }
        }
        for (middle, force) in middle.iter_mut().zip(&*force) {
            *middle += *force;
        }
        let sides = side.iter_mut().zip(&*force);
        if self.leans == S::ZERO {
            sides.for_each(|(side, force)| *side += *force * self.lean);
        } else {
            for (side, force) in sides {
                *side += *force * self.lean;
                self.lean += self.leans;
            }
        }
    }

    fn end_step(&mut self) -> bool {
        // So that the next step begins with whole stretches. In steps that are shorter than one the tones
        // would only ever turn sample by sample, in which small errors add up.
        if self.step >= TOGETHER {
            self.settle();
        }
        self.lean_on();
        if let Dampers::Changing { left } = &mut self.dampers {
            *left = left.saturating_sub(self.step);
            if *left == 0 {
                self.dampers = Dampers::WithPedal;
            }
        }
        self.steps = self.steps.wrapping_add(1);
        if self.steps % CHECKS != 0 {
            return self.used == 0 && self.stroke.is_none();
        }
        let mut used = 0;
        for (group, number) in self.groups[..self.used].iter_mut().zip(1..) {
            if group.is_silent || group.places.power() < OVER * OVER {
                *group = Group::SILENT;
            } else {
                used = number;
            }
        }
        self.used = used;
        used == 0 && self.stroke.is_none()
    }

    fn level(&self) -> f64 {
        let groups = self.groups[..self.used].iter();
        let power: f64 = groups.map(|group| group.places.power()).sum();
        power.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::joined;

    #[test]
    fn a_hammer_touches_strings_for_all_strikes_that_overlap() {
        assert_eq!(joined(&(100..200), 150, &(180..280)), 100..280);
        assert_eq!(joined(&(300..400), 150, &(200..300)), 200..400);
        assert_eq!(joined(&(100..200), 250, &(260..360)), 260..360);
    }
}

//! The sound of one note of a piano, as the force with which its strings move the soundboard.

use std::ops::Range;

use tonemill_core::{ControlStep, Note, Sample, SampleRate, math};

use super::Now;
use super::board::{GONE, highest, turn};
use super::four::{BLOCK, Four, LANES, Lanes, Points};
use super::microphones::{Delay, Microphones, Pace, Past};
use super::numbers;
use super::strings::{Instrument, Key, PARTIALS, Part, QUIET, Shared, Stroke, TONES, hertz, wider};
use crate::common::is;
use crate::strike::{Loudness, Strike, heard, pressed};
use crate::tools::{Point, TIMES, number, whole};

/// Samples that are computed from one place of a tone on its circle.
const TOGETHER: usize = 4;
/// Tones that are as quiet as this together are over: -100 dB. With more, soft high notes break off.
const OVER: f64 = 1e-5;
/// How many control steps pass between two looks at which tones are over, as each look costs time.
const CHECKS: u32 = 8;

/// The seconds in which the partials get to another gain. With less it cracks.
const GLIDES: f64 = 0.003;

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
    /// Some samples are computed from one place, as this takes less time than to move the tones with each one. The sum
    /// is the same however a stretch of sound is cut.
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

/// Adds the next samples of all tones, of which the first is so many samples behind where they are, and tells how many the
/// one after them is.
///
/// It is one function for all numbers of pairs of microphones, in one place, as a compiler makes a slower loop for WASM
/// if it is there several times.
#[inline(never)]
fn ring<S: Sample>(groups: &mut [Group<S>], mut behind: usize, ringing: &mut [S]) -> usize {
    for force in ringing.chunks_mut(BLOCK) {
        let mut sums = [Four::ZERO; BLOCK];
        let sums = &mut sums[..force.len()];
        for group in groups.iter_mut().filter(|group| !group.is_silent) {
            group.add(behind, sums);
        }
        behind = (behind + sums.len()) % TOGETHER;
        for (sample, sum) in force.iter_mut().zip(sums) {
            *sample += sum.sum();
        }
    }
    behind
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

    /// Stays where it is by now.
    fn hold(&mut self, rate: SampleRate) {
        let behind = number(self.left) / f64::from(rate.hz());
        for (goal, grows) in self.goals[..self.used].iter_mut().zip(&mut self.grows) {
            *goal -= *grows * behind;
            *grows = 0.0;
        }
        self.left = 0;
        self.is_moving = false;
    }

    /// Lets some samples pass.
    fn pass(&mut self, samples: usize) {
        self.left = self.left.saturating_sub(samples);
    }
}

/// The sound of one note, as some pairs of microphones hear it.
#[derive(Debug)]
pub(super) struct Sound<S, const PAIRS: usize> {
    rate: SampleRate,
    /// The samples in a control step.
    step: usize,
    instrument: Shared<S>,
    /// Its key, and how the hammer struck it.
    key: usize,
    stroke: Option<Stroke>,
    /// How [soft](Stroke::soft) it was, for as long as the note rings.
    soft: f64,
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
    /// What each pair of microphones hears of it, and at which sample of a control step the next sound is.
    past: Past<S>,
    heard: [[Heard; 2]; PAIRS],
    offset: usize,
    /// How many samples it takes until the last of them has heard all that has come, from the beginning of the control step
    /// on.
    lasts: usize,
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

impl<S: Sample, const PAIRS: usize> Sound<S, PAIRS> {
    pub(super) fn new(rate: SampleRate, step: ControlStep, instrument: Shared<S>) -> Self {
        Self {
            rate,
            step: step.samples(),
            instrument,
            key: 0,
            stroke: None,
            soft: 0.0,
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
            past: Past::of_pair(rate, step),
            heard: [[Heard::default(); 2]; PAIRS],
            offset: 0,
            lasts: 0,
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
    fn is_ending(&self) -> bool {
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
            loudness: Loudness::new([1.0; 2], 0.0),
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
        self.stroke = Some(stroke);
        self.soft = stroke.soft;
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
                [self.struck, hertz].map(heard),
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
        self.turn_tones();
    }

    /// Lets the tones turn from here on as the motion and the gains say.
    fn turn_tones(&mut self) {
        self.settle();
        let parts = &self.instrument.key(self.key).parts;
        for (tone, part) in self.parts[..self.count].iter().enumerate() {
            let group = &mut self.groups[tone / LANES];
            if !group.is_silent {
                let part = &parts[usize::from(*part)];
                let turn = self
                    .motion
                    .turn(part, self.gains.grows[part.partial], self.rate);
                group.turn(tone % LANES, turn);
            }
        }
    }

    /// Lets everything stay where it is by now, for a rest that is computed at once. Nothing tells the tones any more when
    /// a way to other gains is over, and they would grow on.
    pub(super) fn hold(&mut self) {
        if self.gains.is_moving {
            self.gains.hold(self.rate);
            self.turn_tones();
        }
        let share = number(self.offset) / number(self.step);
        for heard in self.heard.iter_mut().flatten() {
            heard.hold(share);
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

    /// Goes on to how a pair of microphones is to hear it, for a control step.
    pub(super) fn heard_by(&mut self, pair: usize, microphones: &Microphones) {
        self.offset = 0;
        let moved = microphones.has_moved;
        let levels = moved.then(|| Heard::levels(microphones, self.key, self.soft));
        let sides = self.heard[pair]
            .iter_mut()
            .zip(microphones.delays[self.key]);
        for (side, (heard, delay)) in sides.enumerate() {
            let levels = levels.map_or(heard.levels, |levels| levels[side]);
            heard.go(delay, levels, &microphones.pace);
        }
    }

    /// Begins as the pairs of microphones are to hear it, at a sample of a control step.
    pub(super) fn begins_at<'a>(
        &mut self,
        pairs: impl Iterator<Item = &'a Microphones>,
        offset: usize,
    ) {
        self.past.clear();
        self.offset = offset;
        for (heard, microphones) in self.heard.iter_mut().zip(pairs) {
            let levels = Heard::levels(microphones, self.key, self.soft);
            let delays = microphones.delays[self.key];
            *heard = [0, 1].map(|side| Heard::at(delays[side], levels[side]));
        }
        self.lasts = self.latest();
    }

    /// Adds what each microphone hears of its force: all of it, and how much more or less there is of its highs.
    fn reach(&mut self, force: &[S], (whole, highs): (&mut [&mut [S]], &mut [&mut [S]])) {
        self.past.take(force);
        let ways = whole.iter_mut().zip(highs);
        for (heard, (whole, highs)) in self.heard.iter().flatten().zip(ways) {
            if heard.is_steady() {
                let [gain, even] = heard.levels.map(S::from_f64);
                let parts = self.past.later(force.len(), heard.delay.now);
                let [first, _] = parts;
                let (whole, highs) = (
                    whole.split_at_mut(first.len()),
                    highs.split_at_mut(first.len()),
                );
                // One part after the other, as a compiler turns a loop over a slice into one that takes several
                // samples at once, and one over a chain of both not.
                let ways = [(whole.0, highs.0), (whole.1, highs.1)];
                for ((whole, highs), force) in ways.into_iter().zip(parts) {
                    for ((whole, highs), force) in whole.iter_mut().zip(highs).zip(force) {
                        let force = *force * even;
                        *whole += force;
                        *highs += force * gain;
                    }
                }
                continue;
            }
            let ways = whole.iter_mut().zip(highs.iter_mut());
            for (sample, (whole, highs)) in ways.enumerate() {
                let share = number(self.offset + sample + 1) / number(self.step);
                let (delay, [gain, even]) = heard.at_share(share);
                let force = self.past.between([sample, force.len()], delay) * S::from_f64(even);
                *whole += force;
                *highs += force * S::from_f64(gain);
            }
        }
        self.offset += force.len();
    }

    /// How many samples it takes until all microphones have heard what comes in a control step.
    fn latest(&self) -> usize {
        let delays = self.heard.iter().flatten();
        let latest = delays.fold(0.0, |latest, heard| math::max(latest, heard.delay.now));
        // Between two samples, those around them count as well.
        self.step + if latest > 0.0 { whole(latest) + 3 } else { 0 }
    }

    /// Ends a control step, and tells whether nothing is left, neither here nor on the way to a microphone.
    fn is_over(&mut self) -> bool {
        if self.used > 0 || self.stroke.is_some() {
            self.lasts = self.latest();
            return false;
        }
        self.lasts = self.lasts.saturating_sub(self.step);
        self.lasts == 0
    }

    /// All numbers that its tones hold.
    #[cfg(test)]
    pub(super) fn held(&self) -> impl Iterator<Item = f64> {
        let places = self.groups.iter().flat_map(|group| group.places.0);
        places.flat_map(|places| places.each().map(|place| [place.across, place.up]).concat())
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

/// How a microphone hears a note, on the way to where it is to be.
#[derive(Debug, Default, Clone, Copy)]
struct Heard {
    delay: Delay,
    /// How much more there is of its highs, and the gain that makes its key even.
    levels: [f64; 2],
    /// What they were a control step before.
    delay_before: f64,
    levels_before: [f64; 2],
}

impl Heard {
    /// The levels of a key at both microphones by now, for a stroke that is so [soft](Stroke::soft).
    fn levels(microphones: &Microphones, key: usize, soft: f64) -> [[f64; 2]; 2] {
        let even = microphones.even(key, soft);
        [0, 1].map(|side| [microphones.highs[key][side].now, even[side]])
    }

    fn at(delay: f64, levels: [f64; 2]) -> Self {
        Self {
            delay: Delay::at(delay),
            levels,
            delay_before: delay,
            levels_before: levels,
        }
    }

    fn go(&mut self, to: f64, levels: [f64; 2], pace: &Pace) {
        self.delay_before = self.delay.now;
        self.levels_before = self.levels;
        self.delay.go(to, pace);
        self.levels = levels;
    }

    /// Stays where it is so far into the control step, from 0 to 1.
    fn hold(&mut self, share: f64) {
        if !self.is_steady() {
            let (delay, levels) = self.at_share(share);
            *self = Self::at(delay, levels);
        }
    }

    fn is_steady(&self) -> bool {
        let mut levels = self.levels_before.into_iter().zip(self.levels);
        self.delay.is_steady(self.delay_before) && levels.all(|(before, now)| is(before, now))
    }

    /// The delay and the levels so far into the control step, from 0 to 1.
    fn at_share(&self, share: f64) -> (f64, [f64; 2]) {
        let between = |from: f64, to: f64| from + share * (to - from);
        let [highs, even] = self.levels_before;
        (
            between(self.delay_before, self.delay.now),
            [
                between(highs, self.levels[0]),
                between(even, self.levels[1]),
            ],
        )
    }
}

/// The channels of a [`Sound`]: its force, the same again if a change of pedal [ends](Sound::is_ending) it, what each
/// microphone hears of that, and how much more there is of the highs.
pub(super) const fn channels(pairs: usize) -> usize {
    2 + 4 * pairs
}

impl<S: Sample, const PAIRS: usize, const CHANNELS: usize> Strike<S, CHANNELS> for Sound<S, PAIRS> {
    fn add_rest(&mut self, mut sum: [&mut [S]; CHANNELS], [force, ..]: [&mut [S]; 3]) {
        const { assert!(CHANNELS == channels(PAIRS)) };
        let ([middle, ending], heard) = sum.split_first_chunk_mut().expect("there are more");
        let force = &mut force[..middle.len()];
        force.fill(S::ZERO);
        let waits = self.waits.min(force.len());
        self.waits -= waits;
        let struck = &mut force[waits..];
        let mut rings_from = 0;
        if let Some(stroke) = &self.stroke {
            let key = self.instrument.key(self.key);
            let [onset, end] = key.lasts();
            // Where no tone would go on behind it, the onset is that of strings at another pitch.
            let strings = if self.count > 0 { 1.0 } else { 0.0 };
            key.add_onset(stroke, self.passed, [strings, self.knock], struck);
            rings_from = onset.saturating_sub(self.passed).min(struck.len());
            self.passed += struck.len();
            if self.passed >= end {
                self.stroke = None;
            }
        }
        let ringing = &mut struck[rings_from..];
        self.gains.pass(ringing.len());
        self.behind = ring(&mut self.groups[..self.used], self.behind, ringing);
        for (middle, force) in middle.iter_mut().zip(&*force) {
            *middle += *force;
        }
        if self.is_ending() {
            for (ending, force) in ending.iter_mut().zip(&*force) {
                *ending += *force;
            }
        }
        self.reach(force, heard.split_at_mut(2 * PAIRS));
    }

    fn end_step(&mut self) -> bool {
        // So that the next step begins with whole stretches. In steps that are shorter than one the tones
        // would only ever turn sample by sample, in which small errors add up.
        if self.step >= TOGETHER {
            self.settle();
        }
        if let Dampers::Changing { left } = &mut self.dampers {
            *left = left.saturating_sub(self.step);
            if *left == 0 {
                self.dampers = Dampers::WithPedal;
            }
        }
        self.steps = self.steps.wrapping_add(1);
        if self.steps % CHECKS != 0 {
            return self.is_over();
        }
        let mut used = 0;
        for (group, number) in self.groups[..self.used].iter_mut().zip(1..) {
            if group.is_silent || group.places.power() < OVER * OVER {
                *group = Group::SILENT;
            } else {
                group.places.0.iter_mut().for_each(Points::settle);
                used = number;
            }
        }
        self.used = used;
        self.is_over()
    }

    fn level(&self) -> f64 {
        let groups = self.groups[..self.used].iter();
        let power: f64 = groups.map(|group| group.places.power()).sum();
        power.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use std::array::from_fn;

    use tonemill_core::{Amount, NoteAction, NoteEvent, NoteId, Pitch};

    use super::super::microphones::Placed;
    use super::super::{Kind, Microphone};
    use super::*;

    const FRAMES: usize = 32;

    /// A short note that begins, and the microphones that hear it, which stand far apart.
    fn short_note() -> (Sound<f64, 1>, Microphones) {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let step = ControlStep::new(FRAMES).expect("a power of two");
        let body = Kind::Grand.body();
        let instrument = Shared::new(Instrument::<f64>::new(body, rate));
        let placed = Placed {
            spread: 2.0,
            pattern: 0.0,
            ..Placed::at(Microphone::Hammers)
        };
        let evens = instrument.evens.clone();
        let microphones =
            Microphones::new(body.case, rate, step, &instrument.levels, placed, evens);
        let now = Now {
            decay: 0.01,
            ..Now::default()
        };
        let start = NoteAction::Start {
            id: NoteId(1),
            pitch: Pitch::new(108.0).expect("in range"),
            velocity: Amount::ONE,
        };
        let note = Note::start(&NoteEvent::new(0, start)).expect("a note");

        let mut sound = Sound::new(rate, step, instrument);
        sound.strike(&note, &now, 0, 0, 0.0);
        sound.begins_at(std::iter::once(&microphones), 0);
        (sound, microphones)
    }

    /// The next samples of each channel.
    fn play<const COUNT: usize>(sound: &mut Sound<f64, 1>) -> [[f64; COUNT]; channels(1)] {
        let mut heard = [[0.0; COUNT]; channels(1)];
        let mut memory = [[0.0; COUNT]; 3];
        sound.add_rest(
            heard.each_mut().map(|one| &mut one[..]),
            memory.each_mut().map(|one| &mut one[..]),
        );
        heard
    }

    /// The end of a short note is on its way to the microphone that is further away when the strings are still.
    #[test]
    fn a_later_microphone_hears_a_note_to_its_end() {
        let (mut sound, _) = short_note();
        let mut powers = [0.0; channels(1)];
        loop {
            let heard = play::<FRAMES>(&mut sound);
            for (power, heard) in powers.iter_mut().zip(&heard) {
                *power += heard.iter().map(|one| one * one).sum::<f64>();
            }
            if Strike::<f64, { channels(1) }>::end_step(&mut sound) {
                break;
            }
        }
        let [came, _, sides @ ..] = powers;
        let parts: [f64; 2] = from_fn(|side| {
            let [_, gain] = sound.heard[0][side].levels;
            sides[side] / (came * gain * gain)
        });
        assert!(
            parts.iter().all(|part| (part - 1.0).abs() < 1e-12),
            "{parts:?}"
        );
    }

    /// The rest of a note that is cut short is computed at once, for longer than a control step. Microphones that move
    /// meanwhile do not run on, but hear it from where they are when it is cut.
    #[test]
    fn microphones_on_their_way_stay_where_they_are_for_a_rest() {
        let [moving, standing] = [true, false].map(|is_moving| {
            let (mut sound, microphones) = short_note();
            for heard in &mut sound.heard[0] {
                for _ in 0..8 {
                    let levels = heard.levels.map(|level| level + 0.1);
                    heard.go(heard.delay.now + 20.0, levels, &microphones.pace);
                }
                if !is_moving {
                    let (delay, levels) = heard.at_share(0.5);
                    *heard = Heard::at(delay, levels);
                }
            }
            sound.offset = FRAMES / 2;
            if is_moving {
                sound.hold();
            }
            play::<{ 10 * FRAMES }>(&mut sound)
        });
        let pairs = moving.iter().flatten().zip(standing.iter().flatten());
        let furthest = pairs.fold(0.0, |most, (one, other)| {
            math::max(most, (one - other).abs())
        });
        assert!(furthest < 1e-12, "{furthest}");
        assert!(moving[4].iter().any(|one| one.abs() > 1e-6), "it is heard");
    }

    #[test]
    fn a_hammer_touches_strings_for_all_strikes_that_overlap() {
        assert_eq!(joined(&(100..200), 150, &(180..280)), 100..280);
        assert_eq!(joined(&(300..400), 150, &(200..300)), 200..400);
        assert_eq!(joined(&(100..200), 250, &(260..360)), 260..360);
    }
}

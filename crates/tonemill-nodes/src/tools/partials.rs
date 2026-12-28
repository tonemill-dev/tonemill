//! Many sines that decay, each at its own pitch.

use std::f64::consts::{PI, TAU};

use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::memory::{Memory, QUIETEST};
use super::{TIMES, number};

/// Samples that are computed from one state of a partial.
const BLOCK: usize = 16;
/// Moving partials that are computed side by side.
const LANES: usize = 8;
/// Partials that stay and are computed side by side.
const TOGETHER: usize = 4;

/// The pitch, the decay and the gain of a partial, all of which can move while it sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Tone {
    /// The pitch. Close to Nyquist a partial becomes quieter, and from there on it is silent.
    pub hertz: f64,
    /// The time in which it falls by 60 dB. Without end it does not fall, and with 0, or what is not
    /// a number, it falls at once.
    pub seconds: f64,
    /// How loud it is against its level at the strike, for a sound that gets brighter or darker. It is
    /// silent if this is not finite as a sample, and rings on unheard.
    pub gain: f64,
}

impl Tone {
    /// One that falls by 60 dB in so many seconds, with a gain of 1.
    #[must_use]
    pub const fn new(hertz: f64, seconds: f64) -> Self {
        Self {
            hertz,
            seconds,
            gain: 1.0,
        }
    }

    /// The same with another gain.
    #[must_use]
    pub const fn with_gain(self, gain: f64) -> Self {
        Self { gain, ..self }
    }
}

/// A partial at the moment of the strike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Partial {
    /// How it goes on.
    pub tone: Tone,
    /// Its highest level at a gain of 1. It is silent if this is not finite as a sample.
    pub level: f64,
    /// Where its sine begins, in cycles. At 0 it rises from 0.
    pub phase: f64,
}

/// What a further strike does to a partial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Restrike {
    /// The share that stays of what rings by then, as whatever strikes it damps it as well.
    pub stays: f64,
    /// The level of a sine that begins at 0 and is added to it. Below 0 it goes down first. Nothing is
    /// added if this is not finite as a sample.
    pub level: f64,
}

/// The decaying partials of one struck sound, computed at the rate of the session.
///
/// Nothing folds back, whatever the pitches are. Pitches, decays and gains can move, for a bend, when
/// a hand damps the sound, or when it gets brighter. Any number of partials that are over cost next
/// to nothing.
///
/// ```
/// # use tonemill_core::{ControlStep, SampleRate};
/// # use tonemill_nodes::tools::{Memory, Partial, Partials, Tone};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let mut bell = Partials::<f32>::new(3, rate, ControlStep::for_rate(rate));
/// let tones = [(440.0, 4.0), (1_210.0, 2.0), (2_378.0, 1.0)];
/// bell.strike(tones.map(|(hertz, seconds)| Partial {
///     tone: Tone::new(hertz, seconds),
///     level: 0.2,
///     phase: 0.0,
/// }));
/// let mut sound = [0.0; 32];
/// bell.add_to(&mut sound);
///
/// // A semitone up within the next control step.
/// let up = |(hertz, seconds)| Tone::new(hertz * 1.059_463, seconds);
/// bell.go_to(tones.map(up));
/// bell.add_to(&mut sound);
///
/// // At the end of each step, to learn when the voice is free.
/// assert!(!bell.end_step());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Partials<S> {
    rate: SampleRate,
    /// Samples in a control step.
    step: usize,
    lines: Box<[Decay<S>]>,
    /// From this one on, all of them are silent.
    used: usize,
    /// How many samples of their block all partials have passed.
    passed: usize,
    /// How many samples of the way to other tones are left.
    left: usize,
}

/// One partial. While tones stay, it is computed in blocks, and otherwise sample by sample.
#[derive(Debug, Clone, PartialEq)]
struct Decay<S> {
    /// Where it is on its circle, at the first sample of the block or at the next one. The second
    /// part is what is heard. In `f64`, as a decay of a minute is made of millions of products.
    state: Turn,
    /// How it turns with each sample, and whether this is the turn of the tone, and not one on the way
    /// to it.
    turn: Turn,
    has_turn: bool,
    now: Motion,

    /// The turn with a whole block, and those from its first sample to each of them, once they are
    /// needed. A tone that goes on moving never needs them.
    has_block: bool,
    block: Turn,
    across: [S; BLOCK],
    up: [S; BLOCK],

    /// Where `now` goes to, and what this changes of the turn with each sample.
    target: Motion,
    change: Turn,
}

/// A point, or how to turn and shrink one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Turn {
    across: f64,
    up: f64,
}

/// The numbers of a tone that move in lines while it changes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Motion {
    /// The angle and the logarithm of the level, by which they change with each sample.
    angle: f64,
    decay: f64,
    gain: f64,
}

impl Turn {
    const NOTHING: Self = Self {
        across: 0.0,
        up: 0.0,
    };
    /// The one that leaves a point where it is.
    const NONE: Self = Self {
        across: 1.0,
        up: 0.0,
    };

    fn new(size: f64, angle: f64) -> Self {
        Self {
            across: size * math::cos(angle),
            up: size * math::sin(angle),
        }
    }

    #[inline]
    fn by(self, other: Self) -> Self {
        Self {
            across: self.across * other.across - self.up * other.up,
            up: self.across * other.up + self.up * other.across,
        }
    }

    fn is_silent(self) -> bool {
        self.across * self.across + self.up * self.up < QUIETEST * QUIETEST
    }
}

impl Motion {
    const NOTHING: Self = Self {
        angle: 0.0,
        decay: 0.0,
        gain: 0.0,
    };

    fn new<S: Sample>(tone: Tone, rate: SampleRate) -> Self {
        /// From this part of Nyquist on, a partial becomes quieter.
        const HIGHEST: f64 = 0.95;

        let rate = f64::from(rate.hz());
        let place = math::clamp(2.0 * tone.hertz / rate, 0.0, 1.0);
        // What is not a number is silent.
        let place = if place.is_nan() { 1.0 } else { place };
        let edge = math::min((1.0 - place) / (1.0 - HIGHEST), 1.0);
        let is_sample = S::from_f64(tone.gain).abs() < S::from_f64(f64::INFINITY);
        let gain = if is_sample { tone.gain } else { 0.0 };
        Self {
            angle: PI * place,
            // At the fastest, 60 dB with each sample.
            decay: -TIMES / math::max(tone.seconds * rate, 1.0),
            gain: gain * edge * edge * (3.0 - 2.0 * edge),
        }
    }

    fn turn(self) -> Turn {
        Turn::new(math::exp(self.decay), self.angle)
    }

    /// A part of the way to another one.
    fn towards(self, other: Self, part: f64) -> Self {
        let between = |from: f64, to: f64| from + (to - from) * part;
        Self {
            angle: between(self.angle, other.angle),
            decay: between(self.decay, other.decay),
            gain: between(self.gain, other.gain),
        }
    }
}

impl<S: Sample> Decay<S> {
    const SILENT: Self = Self {
        state: Turn::NOTHING,
        turn: Turn::NOTHING,
        has_turn: false,
        now: Motion::NOTHING,
        has_block: false,
        block: Turn::NOTHING,
        across: [S::ZERO; BLOCK],
        up: [S::ZERO; BLOCK],
        target: Motion::NOTHING,
        change: Turn::NOTHING,
    };

    fn new(partial: Partial, rate: SampleRate) -> Self {
        let state = Turn::new(partial.level, TAU * partial.phase);
        let is_sample = S::from_f64(partial.level).abs() < S::from_f64(f64::INFINITY);
        if !is_sample || !(state.across + state.up).is_finite() {
            return Self::SILENT;
        }
        let mut decay = Self {
            state,
            target: Motion::new::<S>(partial.tone, rate),
            ..Self::SILENT
        };
        decay.stay();
        decay
    }

    /// Adds a sine that begins at the next sample.
    fn restrike(&mut self, stroke: Restrike) {
        let is_sample = S::from_f64(stroke.level).abs() < S::from_f64(f64::INFINITY);
        let level = if is_sample { stroke.level } else { 0.0 };
        if self.is_sounding() {
            self.state.across *= stroke.stays;
            self.state.up *= stroke.stays;
        } else if level != 0.0 {
            // It may have fallen silent on the way.
            if !self.has_turn || self.now != self.target {
                self.stay();
            }
            self.change = Turn::NONE;
        }
        self.state.across += level;
    }

    /// Moves on by so many samples without a sound.
    fn pass(&mut self, samples: usize) {
        for _ in 0..samples {
            self.state = self.state.by(self.turn);
        }
    }

    /// Arrives at the target, and stays there.
    fn stay(&mut self) {
        self.now = self.target;
        // It takes time, and stays the same if only the gain has moved.
        if !self.has_turn {
            self.turn = self.now.turn();
            self.has_turn = true;
        }
        self.has_block = false;
    }

    /// Sets off to the target, where it arrives after so many samples.
    fn leave(&mut self, step: f64) {
        let (decay, angle) = (
            self.target.decay - self.now.decay,
            self.target.angle - self.now.angle,
        );
        self.change = if decay == 0.0 && angle == 0.0 {
            Turn::NONE
        } else {
            self.has_turn = false;
            Turn::new(math::exp(decay / step), angle / step)
        };
    }

    /// Computes the turns of a block.
    fn prepare(&mut self) {
        self.has_block = true;
        self.block = Turn::NONE;
        let gain = self.now.gain;
        for (across, up) in self.across.iter_mut().zip(&mut self.up) {
            *across = S::from_f64(self.block.across * gain);
            *up = S::from_f64(self.block.up * gain);
            self.block = self.block.by(self.turn);
        }
    }

    /// Adds samples of the block from the one with this number on.
    #[inline]
    fn add_still(&mut self, passed: usize, sound: &mut [S]) {
        if !self.has_block {
            self.prepare();
        }
        let (across, up) = (S::from_f64(self.state.across), S::from_f64(self.state.up));
        let end = passed + sound.len();
        let turns = self.across[passed..end].iter().zip(&self.up[passed..end]);
        for (sample, (turn_across, turn_up)) in sound.iter_mut().zip(turns) {
            *sample += up * *turn_across + across * *turn_up;
        }
        if end == BLOCK {
            self.state = self.state.by(self.block);
        }
    }

    /// Adds whole blocks of some partials side by side, which takes less time than one after the other.
    /// The sum is the same.
    fn add_blocks(mut lines: [&mut Self; TOGETHER], sound: &mut [S]) {
        for line in &mut lines {
            if !line.has_block {
                line.prepare();
            }
        }
        for sound in sound.chunks_exact_mut(BLOCK) {
            // One loop over the samples with all partials in it, on memory of its own.
            let [one, two, three, four] = &lines;
            let level = |line: &Self| (S::from_f64(line.state.across), S::from_f64(line.state.up));
            let levels = [level(one), level(two), level(three), level(four)];
            let mut sum = [S::ZERO; BLOCK];
            sum.copy_from_slice(sound);
            for (place, sample) in sum.iter_mut().enumerate() {
                let part = |line: &Self, (across, up): (S, S)| {
                    up * line.across[place] + across * line.up[place]
                };
                let mut sum = *sample + part(one, levels[0]);
                sum += part(two, levels[1]);
                sum += part(three, levels[2]);
                sum += part(four, levels[3]);
                *sample = sum;
            }
            sound.copy_from_slice(&sum);
            for line in &mut lines {
                line.state = line.state.by(line.block);
            }
        }
    }

    /// Adds samples of the way to the target, from a part of it on, for some partials side by side.
    fn add_moving(
        mut lines: [Option<&mut Self>; LANES],
        passed: usize,
        step: f64,
        sound: &mut [S],
    ) {
        let get = |value: fn(&Self) -> f64| {
            lines
                .each_ref()
                .map(|line| line.as_ref().map_or(0.0, |line| value(line)))
        };
        let gain = get(|line| line.now.gain);
        let rise = get(|line| line.target.gain - line.now.gain);
        let change = [get(|line| line.change.across), get(|line| line.change.up)];
        let mut turn = [get(|line| line.turn.across), get(|line| line.turn.up)];
        let mut state = [get(|line| line.state.across), get(|line| line.state.up)];
        for (part, sound) in sound.chunks_mut(BLOCK).enumerate() {
            let mut parts = [[S::ZERO; LANES]; BLOCK];
            let places = passed + part * BLOCK + 1..;
            for (parts, place) in parts[..sound.len()].iter_mut().zip(places) {
                let place = number(place);
                for lane in 0..LANES {
                    let gain = gain[lane] + rise[lane] * place / step;
                    parts[lane] = S::from_f64(state[1][lane] * gain);
                }
                turn = turn_all(turn, change);
                state = turn_all(state, turn);
            }
            // One partial after the other, so that the sum is the same as that of single ones.
            let count = lines.iter().flatten().count();
            for lane in 0..count {
                for (sample, parts) in sound.iter_mut().zip(&parts) {
                    *sample += parts[lane];
                }
            }
        }
        for (lane, line) in lines.iter_mut().flatten().enumerate() {
            let get = |[across, up]: [[f64; LANES]; 2]| Turn {
                across: across[lane],
                up: up[lane],
            };
            (line.turn, line.state) = (get(turn), get(state));
        }
    }

    fn is_sounding(&self) -> bool {
        self.state != Turn::NOTHING
    }
}

/// The same as [`Turn::by`] for all lanes, with the parts across and up in arrays of their own.
#[inline]
fn turn_all(one: [[f64; LANES]; 2], other: [[f64; LANES]; 2]) -> [[f64; LANES]; 2] {
    let ([across, up], [other_across, other_up]) = (one, other);
    [
        std::array::from_fn(|lane| across[lane] * other_across[lane] - up[lane] * other_up[lane]),
        std::array::from_fn(|lane| across[lane] * other_up[lane] + up[lane] * other_across[lane]),
    ]
}

impl<S: Sample> Partials<S> {
    /// Room for so many partials.
    #[must_use]
    pub fn new(most: usize, rate: SampleRate, step: ControlStep) -> Self {
        Self {
            rate,
            step: step.samples(),
            lines: vec![Decay::SILENT; most].into(),
            used: 0,
            passed: 0,
            left: 0,
        }
    }

    /// Starts these partials at the next sample, instead of those before.
    ///
    /// This cuts off what still rings. If that is to fade, its sound has to be computed before, for
    /// instance into a [`Tail`](super::Tail), or its partials be moved to a voice of their own.
    ///
    /// # Panics
    ///
    /// If there are more of them than there is room for.
    pub fn strike(&mut self, partials: impl IntoIterator<Item = Partial>) {
        self.reset();
        let mut partials = partials.into_iter();
        let lines = self.lines.iter_mut().zip(1..);
        for ((line, number), partial) in lines.zip(partials.by_ref()) {
            *line = Decay::new(partial, self.rate);
            if line.is_sounding() {
                self.used = number;
            }
        }
        assert!(partials.next().is_none(), "room for each partial");
    }

    /// Strikes what may still ring once more at the next sample, with a stroke for each partial in their
    /// order. They keep their tones, also those that are silent by now, so what is added to a partial
    /// is one sine with what rings of it. Partials beyond the last stroke go on as they are.
    ///
    /// It costs much less than [`strike`](Self::strike), and any number of strikes ring at the cost of one.
    ///
    /// # Panics
    ///
    /// If there are more of them than there is room for.
    pub fn restrike(&mut self, strokes: impl IntoIterator<Item = Restrike>) {
        if self.left == 0 {
            let passed = self.passed;
            self.sounding().for_each(|line| line.pass(passed));
            self.passed = 0;
        }
        let mut strokes = strokes.into_iter();
        let mut used = self.used;
        for ((line, number), stroke) in self.lines.iter_mut().zip(1..).zip(strokes.by_ref()) {
            line.restrike(stroke);
            if line.is_sounding() {
                used = used.max(number);
            }
        }
        self.used = used;
        assert!(strokes.next().is_none(), "room for each stroke");
    }

    /// Computes ahead what silent partials need to sound with the tones they have, as [`go_to`](Self::go_to)
    /// gives them. Otherwise the first [`restrike`](Self::restrike) does so, which takes much longer than a
    /// further one. It is for where a node is made.
    pub fn prepare(&mut self) {
        for line in self.lines.iter_mut().filter(|line| !line.is_sounding()) {
            if !line.has_turn {
                line.stay();
            }
            if !line.has_block {
                line.prepare();
            }
        }
    }

    /// Moves to other tones, in the order of the partials, in as many samples as a control step has.
    /// Partials beyond the last tone stay as they are, and those that are silent have the new one at
    /// once.
    ///
    /// Tones that have not changed cost little, so it can be called in every step.
    ///
    /// # Panics
    ///
    /// If there are more of them than there is room for.
    pub fn go_to(&mut self, tones: impl IntoIterator<Item = Tone>) {
        if self.left > 0 {
            let part = 1.0 - number(self.left) / number(self.step);
            for line in self.sounding() {
                line.now = line.now.towards(line.target, part);
            }
        }
        let mut tones = tones.into_iter();
        for (line, tone) in self.lines.iter_mut().zip(tones.by_ref()) {
            line.target = Motion::new::<S>(tone, self.rate);
            if !line.is_sounding() && line.now != line.target {
                line.now = line.target;
                line.has_turn = false;
                line.has_block = false;
            }
        }
        assert!(tones.next().is_none(), "room for each tone");
        if self.left == 0 && self.sounding().all(|line| line.now == line.target) {
            return;
        }
        let (passed, step) = (self.passed, number(self.step));
        for line in self.sounding() {
            line.pass(passed);
            line.leave(step);
        }
        self.passed = 0;
        self.left = self.step;
    }

    /// Adds the next samples to what is there.
    pub fn add_to(&mut self, sound: &mut [S]) {
        let mut rest = sound;
        while !rest.is_empty() {
            let is_moving = self.left > 0;
            let most = if is_moving {
                self.left
            } else if self.passed == 0 && rest.len() >= BLOCK {
                rest.len() - rest.len() % BLOCK
            } else {
                BLOCK - self.passed
            };
            let (sound, later) = rest.split_at_mut(most.min(rest.len()));
            rest = later;
            if is_moving {
                let (passed, step) = (self.step - self.left, number(self.step));
                self.left -= sound.len();
                let has_arrived = self.left == 0;
                let mut lines = self.sounding();
                loop {
                    let some: [_; LANES] = std::array::from_fn(|_| lines.next());
                    if some[0].is_none() {
                        break;
                    }
                    Decay::add_moving(some, passed, step, sound);
                }
                drop(lines);
                if has_arrived {
                    self.sounding().for_each(Decay::stay);
                }
            } else {
                let passed = self.passed;
                let mut lines = self.sounding();
                if sound.len() >= BLOCK {
                    loop {
                        let some: [_; TOGETHER] = std::array::from_fn(|_| lines.next());
                        match some {
                            [Some(one), Some(two), Some(three), Some(four)] => {
                                Decay::add_blocks([one, two, three, four], sound);
                            }
                            rest => {
                                for line in rest.into_iter().flatten() {
                                    for sound in sound.chunks_mut(BLOCK) {
                                        line.add_still(0, sound);
                                    }
                                }
                                break;
                            }
                        }
                    }
                } else {
                    for line in lines.by_ref() {
                        line.add_still(passed, sound);
                    }
                }
                drop(lines);
                self.passed = (passed + sound.len()) % BLOCK;
            }
        }
    }

    /// How loud all of them are together at the next sample, as the root of the sum of their squares.
    /// It tells which of several sounds is the quietest.
    #[must_use]
    pub fn level(&self) -> f64 {
        let lines = self.lines[..self.used].iter();
        let squares = lines.map(|line| {
            let Turn { across, up } = line.state;
            (across * across + up * up) * line.now.gain * line.now.gain
        });
        squares.sum::<f64>().sqrt()
    }

    fn sounding(&mut self) -> impl Iterator<Item = &mut Decay<S>> {
        let lines = self.lines[..self.used].iter_mut();
        lines.filter(|line| line.is_sounding())
    }
}

impl<S: Sample> Memory for Partials<S> {
    /// The partials keep their tones.
    fn reset(&mut self) {
        for line in &mut self.lines[..self.used] {
            line.state = Turn::NOTHING;
        }
        self.used = 0;
        self.passed = 0;
        self.left = 0;
    }

    /// Silent once every partial has faded.
    fn end_step(&mut self) -> bool {
        let mut used = 0;
        for (line, number) in self.lines[..self.used].iter_mut().zip(1..) {
            if line.state.is_silent() {
                line.state = Turn::NOTHING;
            } else {
                used = number;
            }
        }
        self.used = used;
        used == 0
    }
}

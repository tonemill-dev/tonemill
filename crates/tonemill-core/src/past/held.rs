//! What loop delays hold until its time.
//!
//! Everything is stored for the control step in which it comes out. So an edit that changes how long a
//! loop delay holds what it gets leaves alone what is there, and several edits can store beside each
//! other.

#[cfg(test)]
mod tests;

use std::ops::Range;

use super::Taken;
use crate::curve::blend;
use crate::unit::Movement;
use crate::{Audio, AudioBuffer, Sample};

/// How many control steps there have to be if everything is held for so many samples: the present one,
/// and those in which what it stores can come out. A small change of the samples makes no difference to
/// this, so that it needs no other memory.
pub(crate) const fn steps_to_hold(samples: u64, step: u64) -> u64 {
    match samples.checked_next_power_of_two() {
        _ if samples == 0 => 0,
        Some(samples) => samples.div_ceil(step).saturating_add(1),
        None => u64::MAX,
    }
}

/// Something for each of the control steps that come next.
#[derive(Debug)]
pub(crate) struct Held<T> {
    /// That for a control step is in the place of its number, counted around, with that number. With
    /// any other number, nothing was stored for it.
    steps: Vec<(u64, T)>,
    /// What is for control steps before this one is still in the memory that was here before.
    first: u64,
    /// That memory. One that has not taken its place yet has this for it.
    before: Option<Box<Self>>,
}

/// No memory at all.
impl<T> Default for Held<T> {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            first: 0,
            before: None,
        }
    }
}

/// Something that several can store together.
pub(crate) trait Store {
    /// Makes nothing of it.
    fn clear(&mut self);
}

impl<T: Store> Held<T> {
    /// How many bytes it takes for each control step, without what lies elsewhere.
    pub(crate) const EACH: usize = size_of::<(u64, T)>();

    pub(crate) fn new(steps: u64, empty: impl Fn() -> T) -> Self {
        Self {
            steps: (0..steps).map(|_| (0, empty())).collect(),
            first: 0,
            before: (steps > 0).then(Box::default),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// How many bytes it takes, without what was here before, if for each control step so many lie
    /// elsewhere.
    pub(crate) fn bytes(&self, elsewhere: usize) -> usize {
        self.steps.len() * (Self::EACH + elsewhere)
    }

    /// What there is for any one of the control steps, as all are alike in size.
    pub(crate) fn first(&self) -> Option<&T> {
        self.steps.first().map(|(_, there)| there)
    }

    fn place(&self, number: u64) -> usize {
        // The remainder is below the length.
        usize::try_from(number % self.steps.len().max(1) as u64).unwrap_or(0)
    }

    /// What was stored for the control step with this number, if anything.
    pub(crate) fn get(&self, number: u64) -> Option<&T> {
        if let Some(before) = self.before.as_ref().filter(|_| number < self.first) {
            return before.get(number);
        }
        let (own, there) = self.steps.get(self.place(number))?;
        (*own == number).then_some(there)
    }

    /// The place for something for that control step, with what was stored there for it.
    pub(crate) fn store(&mut self, number: u64) -> Option<&mut T> {
        let place = self.place(number);
        if let Some(before) = self.before.as_mut().filter(|_| number < self.first) {
            return before.store(number);
        }
        let (own, there) = self.steps.get_mut(place)?;
        if *own != number {
            *own = number;
            there.clear();
        }
        Some(there)
    }

    /// Takes the place of another one, before the control step with this number, and leaves to that one
    /// what it can still hold. If both hold as much, nothing changes. Says from which control step on
    /// the other one is not needed any more.
    pub(crate) fn take_place(&mut self, there: &mut Self, number: u64) -> u64 {
        if self.steps.len() == there.steps.len() {
            return number;
        }
        let first = (number + there.steps.len() as u64).max(there.first);
        let goes_on = !(self.is_empty() || there.is_empty());
        let Some(mut before) = self.before.take_if(|_| goes_on) else {
            std::mem::swap(self, there);
            return number;
        };
        std::mem::swap(&mut *before, there);
        std::mem::swap(self, there);
        there.before = Some(before);
        there.first = first;
        first
    }

    /// Gives away the memory that was here before, as far as nobody needs it from the control step with
    /// this number on.
    pub(crate) fn release(&mut self, into: &mut Self, number: u64) {
        if into.before.is_some() {
            return;
        }
        let mut own = self;
        while own.first > number {
            let Some(before) = &mut own.before else {
                return;
            };
            own = before;
        }
        into.before = own.before.take_if(|before| !before.is_empty());
    }
}

impl<S: Sample> Store for Taken<S> {
    fn clear(&mut self) {
        self.is_silent = true;
    }
}

impl<S: Sample> Held<Taken<S>> {
    /// Adds sound to what is there for the samples from this one on, counted from the start of the
    /// clock. A control step has so many.
    pub(crate) fn add(&mut self, first: u64, sound: Audio<'_, S>, step: usize) {
        let mut done = 0;
        while done < sound.frames() {
            let sample = first + done as u64;
            let start = usize::try_from(sample % step as u64).unwrap_or(0);
            let frames = (step - start).min(sound.frames() - done);
            if let Some(taken) = self.store(sample / step as u64 + 1) {
                taken.add(start, sound.slice(done..done + frames), step);
            }
            done += frames;
        }
    }
}

impl<S: Sample> Taken<S> {
    /// Adds sound to that of a control step of so many samples, from this one on. What is below all
    /// [normal numbers](f32::MIN_POSITIVE) counts as 0, so that a loop which gets more and more quiet comes to
    /// an end, and computes with no numbers that take long.
    fn add(&mut self, start: usize, sound: Audio<'_, S>, step: usize) {
        let least = S::from_f64(f32::MIN_POSITIVE.into());
        let is_there = |sample: &S| sample.abs() >= least;
        // All of them are looked at, so that it is computed with vectors.
        let mut channels = sound.channels();
        if !channels.any(|channel| {
            channel
                .iter()
                .fold(false, |any, sample| any | is_there(sample))
        }) {
            return;
        }
        if std::mem::replace(&mut self.is_silent, false) {
            self.sound.write(0..step).silence();
        }
        let mut own = self.sound.write(start..start + sound.frames());
        for (own, sound) in own.channels_mut().zip(sound.channels()) {
            for (own, sound) in own.iter_mut().zip(sound) {
                *own += if is_there(sound) { *sound } else { S::ZERO };
            }
        }
    }

    /// Copies these samples to the same ones of a buffer.
    pub(crate) fn copy_to(&self, frames: Range<usize>, buffer: &mut AudioBuffer<S>) {
        let mut own = buffer.write(frames.clone());
        for (own, sound) in own.channels_mut().zip(self.sound.read(frames).channels()) {
            own.copy_from_slice(sound);
        }
    }
}

/// How many values of CV there can be for one control step: one for each edit that changes how long the loop delay
/// holds everything, for as long as they fade. With more, the two oldest become one. A value from between them
/// that is stored after that counts as older than both, so this has to be more than come together in practice.
const MOST_VALUES: usize = 16;

/// The values of CV for the end of one control step. While edits follow each other, there can be
/// several, and each takes the place of those of earlier edits by its share.
#[derive(Debug)]
pub(crate) struct StoredValues<S> {
    /// In the order of the numbers of those who stored them, with the shares. The last place is only for
    /// a while.
    all: [StoredValue<S>; MOST_VALUES + 1],
    count: usize,
}

#[derive(Debug, Clone, Copy)]
struct StoredValue<S> {
    /// That of who stored it.
    number: u64,
    value: S,
    share: S,
}

impl<S: Sample> Default for StoredValues<S> {
    fn default() -> Self {
        let empty = StoredValue {
            number: 0,
            value: S::ZERO,
            share: S::ZERO,
        };
        Self {
            all: [empty; MOST_VALUES + 1],
            count: 0,
        }
    }
}

impl<S: Sample> Store for StoredValues<S> {
    fn clear(&mut self) {
        self.count = 0;
    }
}

impl<S: Sample> StoredValues<S> {
    /// Adds a value with its share. Later ones have higher numbers.
    pub(crate) fn add(&mut self, number: u64, value: S, share: S) {
        let place = self.all[..self.count].partition_point(|own| own.number < number);
        self.all[place..=self.count].rotate_right(1);
        self.all[place] = StoredValue {
            number,
            value,
            share,
        };
        if self.count < MOST_VALUES {
            self.count += 1;
            return;
        }
        let [before, after, ..] = self.all;
        // What both leave of a value from before them, and how much of the rest is the later one.
        let share = before.share + after.share - before.share * after.share;
        let part = if share > S::ZERO {
            after.share / share
        } else {
            S::ONE
        };
        let ends = [before.value.into(), after.value.into()];
        self.all[1] = StoredValue {
            number: after.number,
            value: S::from_f64(blend(Movement::Sum, ends, part.into())),
            share,
        };
        self.all.rotate_left(1);
    }

    /// What there is, if it was this before.
    pub(crate) fn after(&self, before: S) -> S {
        self.all[..self.count]
            .iter()
            .fold(before, |before, &StoredValue { value, share, .. }| {
                if share >= S::ONE {
                    return value;
                }
                let ends = [before.into(), value.into()];
                S::from_f64(blend(Movement::Sum, ends, share.into()))
            })
    }
}

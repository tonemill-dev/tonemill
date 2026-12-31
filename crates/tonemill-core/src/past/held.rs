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
    /// What is for a control step is in the place of its number, counted around. Here is that number. With
    /// any other one, nothing was stored for it.
    numbers: Vec<u64>,
    /// So many for each of these places, next to each other.
    all: Vec<T>,
    each: usize,
    /// What is for control steps before this one is still in the memory that was here before.
    first: u64,
    /// That memory. One that has not taken its place yet has this for it.
    before: Option<Box<Self>>,
}

/// No memory at all.
impl<T> Default for Held<T> {
    fn default() -> Self {
        Self {
            numbers: Vec::new(),
            all: Vec::new(),
            each: 0,
            first: 0,
            before: None,
        }
    }
}

/// Something that several can store together.
pub(crate) trait Store: Sized {
    /// Makes nothing of all that is there for one control step.
    fn clear(all: &mut [Self]);
}

impl<T: Store> Held<T> {
    /// How many bytes so many for each control step take there, without what lies elsewhere. `None` if that is
    /// too much to count.
    pub(crate) fn bytes_for(each: usize) -> Option<usize> {
        size_of::<T>()
            .checked_mul(each)?
            .checked_add(size_of::<u64>())
    }

    /// Room for so many control steps, and so many for each of them.
    pub(crate) fn new(steps: u64, each: usize, empty: impl Fn() -> T) -> Self {
        // The check of a graph has counted that.
        let count = usize::try_from(steps).expect("it fits into the memory");
        Self {
            numbers: vec![0; count],
            all: (0..count * each).map(|_| empty()).collect(),
            each,
            first: 0,
            before: (steps > 0).then(Box::default),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }

    /// How many bytes it takes, without what was here before, if for each control step so many lie
    /// elsewhere.
    pub(crate) fn bytes(&self, elsewhere: usize) -> usize {
        let own = size_of_val(&*self.numbers) + size_of_val(&*self.all);
        own + self.numbers.len() * elsewhere
    }

    /// What there is for any one of the control steps, as all are alike in size.
    pub(crate) fn first(&self) -> Option<&T> {
        self.all.first()
    }

    fn place(&self, number: u64) -> usize {
        // The remainder is below the length.
        usize::try_from(number % self.numbers.len().max(1) as u64).unwrap_or(0)
    }

    /// What was stored for the control step with this number, if anything.
    pub(crate) fn get(&self, number: u64) -> Option<&[T]> {
        if let Some(before) = self.before.as_ref().filter(|_| number < self.first) {
            return before.get(number);
        }
        let place = self.place(number);
        self.numbers.get(place).filter(|own| **own == number)?;
        let start = place * self.each;
        self.all.get(start..start + self.each)
    }

    /// The place for something for that control step, with what was stored there for it.
    pub(crate) fn store(&mut self, number: u64) -> Option<&mut [T]> {
        let place = self.place(number);
        if let Some(before) = self.before.as_mut().filter(|_| number < self.first) {
            return before.store(number);
        }
        let own = self.numbers.get_mut(place)?;
        let start = place * self.each;
        let there = self.all.get_mut(start..start + self.each)?;
        if *own != number {
            *own = number;
            T::clear(there);
        }
        Some(there)
    }

    /// Takes the place of another one, before the control step with this number, and leaves to that one
    /// what it can still hold. If both hold as much, nothing changes. Says from which control step on
    /// the other one is not needed any more.
    pub(crate) fn take_place(&mut self, there: &mut Self, number: u64) -> u64 {
        if self.numbers.len() == there.numbers.len() {
            return number;
        }
        let first = (number + there.numbers.len() as u64).max(there.first);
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
    fn clear(all: &mut [Self]) {
        for own in all {
            own.is_silent = true;
        }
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
            let taken = self.store(sample / step as u64 + 1);
            if let Some(taken) = taken.and_then(<[_]>::first_mut) {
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

/// A value of CV for the end of one control step. While edits follow each other, there can be several, and
/// each takes the place of those of earlier edits by its share.
///
/// They are in the order of the numbers of those who stored them. After them come places that are free, at
/// least one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StoredValue<S> {
    /// That of who stored it. Later ones have higher numbers.
    pub(crate) number: u64,
    pub(crate) value: S,
    pub(crate) share: S,
}

impl<S: Sample> StoredValue<S> {
    /// The number of a place that is free, which comes after all others.
    const FREE: u64 = u64::MAX;

    /// How many places a control step takes if so many edits can overlap: one for each, and the last one, which is
    /// only used for a while.
    pub(crate) const fn places_for(edits: usize) -> usize {
        edits.saturating_add(1)
    }
}

impl<S: Sample> Store for StoredValue<S> {
    fn clear(all: &mut [Self]) {
        for own in all {
            if own.number == Self::FREE {
                return;
            }
            own.number = Self::FREE;
        }
    }
}

impl<S: Sample> Held<StoredValue<S>> {
    /// Memory for the values of so many control steps, where so many edits can overlap.
    pub(crate) fn for_values(steps: u64, edits: usize) -> Self {
        Self::new(steps, StoredValue::<S>::places_for(edits), || StoredValue {
            number: StoredValue::<S>::FREE,
            value: S::ZERO,
            share: S::ZERO,
        })
    }

    /// Adds a value to those for the end of the control step with this number.
    ///
    /// If there is no more room, the two oldest become one. A value from between them that comes after that
    /// counts as older than both.
    pub(crate) fn add_value(&mut self, number: u64, own: StoredValue<S>) {
        let Some(all) = self.store(number) else {
            return;
        };
        if all[0].number == StoredValue::<S>::FREE {
            all[0] = own;
            return;
        }
        // One after the other, as there are hardly ever more than two.
        let last = all.len() - 1;
        let is_before = |there: &&StoredValue<S>| there.number < own.number;
        let place = all.iter().take_while(is_before).count();
        let is_taken = |there: &&StoredValue<S>| there.number != StoredValue::<S>::FREE;
        let count = place + all[place..].iter().take_while(is_taken).count();
        all[place..=count].rotate_right(1);
        all[place] = own;
        if count < last {
            return;
        }
        let [before, after] = [all[0], all[1]];
        // What both leave of a value from before them, and how much of the rest is the later one.
        let share = before.share + after.share - before.share * after.share;
        let part = if share > S::ZERO {
            after.share / share
        } else {
            S::ONE
        };
        let ends = [before.value.into(), after.value.into()];
        all[1] = StoredValue {
            number: after.number,
            value: S::from_f64(blend(Movement::Sum, ends, part.into())),
            share,
        };
        all.rotate_left(1);
        all[last].number = StoredValue::<S>::FREE;
    }

    /// The value at the end of the control step with this number, if it was this before.
    pub(crate) fn value(&self, number: u64, before: S) -> S {
        let all = self.get(number).unwrap_or_default();
        all.iter()
            .take_while(|own| own.number != StoredValue::<S>::FREE)
            .fold(before, |before, &StoredValue { value, share, .. }| {
                if share >= S::ONE {
                    return value;
                }
                let ends = [before.into(), value.into()];
                S::from_f64(blend(Movement::Sum, ends, share.into()))
            })
    }
}

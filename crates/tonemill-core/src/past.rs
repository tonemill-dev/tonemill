//! What nodes have given and which values there were, kept for those that hear the music later.
//!
//! Whoever gives something keeps it, and each reader looks back as far as it has to. So several
//! readers share one memory, and one that has to look back further than before finds what is there
//! already. The memory is made on the control side. When an edit brings another one, the audio side goes
//! on with that, and looks for what is older in the one before. So nothing has to be moved, however much
//! is kept. After so many control steps as the memory has, the one before is not needed any more.

pub(crate) mod held;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::ops::Range;

use crate::{AudioBuffer, ControlStep, Line, NoteAction, NoteEvent, Sample};

/// How many events have to be kept for somebody who looks back by so many samples, if there can be so
/// many in one control step. That is enough for some control steps that are full, but not for a long
/// time of them, as nobody plays so much.
pub(crate) fn events_for(most: usize, delay: u64, step: u64) -> usize {
    const FULL_STEPS: u64 = 16;
    let steps = steps_for(delay, step).min(FULL_STEPS);
    most.saturating_mul(usize::try_from(steps).unwrap_or(0))
}

/// Something for each of the last control steps. The first one has the number 1. With 0 comes what
/// there was before the start of the clock.
#[derive(Debug)]
pub(crate) struct Past<T> {
    /// That of a control step is in the place of its number, counted around.
    steps: Vec<T>,
    /// The number of the first control step of which something is kept, and that of the last one.
    /// `None` if there was none yet.
    kept: Option<[u64; 2]>,
    /// For how many control steps a value has stood where it is.
    stood: u64,
    /// What was here before, with the control steps before the first one of these. One that has not
    /// taken its place yet has this for it.
    before: Option<Box<Self>>,
}

/// No memory at all.
impl<T> Default for Past<T> {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            kept: None,
            stood: 0,
            before: None,
        }
    }
}

/// How many control steps have to be kept for somebody who looks back by so many samples: those in
/// which the samples of one step can lie, and one more before them.
pub(crate) const fn steps_for(delay: u64, step: u64) -> u64 {
    if delay == 0 {
        0
    } else {
        delay.div_ceil(step).saturating_add(2)
    }
}

/// Where the end of a control step lies for somebody who hears it later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum StepEnd {
    /// At the end of a control step, by its number.
    AtEnd(u64),
    /// Between the ends of the step before this one and of this one. The second number is the
    /// sample, counted from the start of the step.
    Within(u64, usize),
}

impl StepEnd {
    /// The end of the control step with this number, for somebody who hears it so many samples
    /// later. All before the start of the clock is as it was then.
    pub(crate) fn behind(number: u64, delay: u64, step: usize) -> Self {
        let length = step as u64;
        let of = number.saturating_sub(delay / length);
        match usize::try_from(delay % length).unwrap_or(0) {
            rest if rest > 0 && of > 0 => Self::Within(of, step - rest - 1),
            _ => Self::AtEnd(of),
        }
    }

    /// What there is then, from what there is at the ends of control steps. `between` says what lies at a
    /// sample between two of these.
    pub(crate) fn find<T>(
        self,
        at: impl Fn(u64) -> T,
        between: impl FnOnce(T, T, usize) -> T,
    ) -> T {
        match self {
            Self::AtEnd(of) => at(of),
            Self::Within(of, sample) => between(at(of - 1), at(of), sample),
        }
    }
}

impl<T> Past<T> {
    pub(crate) fn new(steps: u64, empty: impl Fn() -> T) -> Self {
        Self {
            steps: (0..steps).map(|_| empty()).collect(),
            kept: None,
            stood: 0,
            before: (steps > 0).then(Box::default),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// For how many control steps there is room.
    pub(crate) fn steps(&self) -> u64 {
        self.steps.len() as u64
    }

    /// How many bytes it takes, without what was here before, if for each control step so many lie
    /// elsewhere.
    pub(crate) fn bytes(&self, elsewhere: usize) -> usize {
        self.steps.len() * (size_of::<T>() + elsewhere)
    }

    /// Any one of all, as they are alike in size.
    pub(crate) fn first(&self) -> Option<&T> {
        self.steps.first()
    }

    fn place(&self, number: u64) -> usize {
        // The remainder is below the length.
        usize::try_from(number % self.steps.len() as u64).unwrap_or(0)
    }

    /// The place for a control step, which takes that of the oldest one. If steps are missing before it,
    /// all that is kept has to be as if they were there.
    pub(crate) fn next(&mut self, number: u64) -> Option<&mut T> {
        if self.is_empty() {
            return None;
        }
        let oldest = (number + 1).saturating_sub(self.steps.len() as u64);
        let first = self.kept.map_or(number, |[first, _]| first);
        self.kept = Some([first.max(oldest), number]);
        let place = self.place(number);
        self.steps.get_mut(place)
    }

    /// What counts as that of the control steps which are missing before this one, once this one is kept.
    pub(crate) fn missing(&self, number: u64) -> impl Iterator<Item = &T> {
        let last = self.kept.map_or(number, |[_, last]| last);
        let oldest = (number + 1).saturating_sub(self.steps.len() as u64);
        let missing = oldest.max(last + 1)..number;
        missing.map(|number| &self.steps[self.place(number)])
    }

    /// What there was in a control step, if it is kept.
    pub(crate) fn exactly(&self, number: u64) -> Option<&T> {
        match self.kept {
            Some([first, last]) if first <= number => {
                (number <= last).then(|| &self.steps[self.place(number)])
            }
            _ => self.before.as_ref()?.exactly(number),
        }
    }

    /// Whether there still is memory of what was here before.
    #[cfg(test)]
    pub(crate) fn has_more(&self) -> bool {
        self.before
            .as_ref()
            .is_some_and(|before| !before.is_empty())
    }

    /// Whether anything is kept here or in what was here before.
    fn knows_any(&self) -> bool {
        self.kept.is_some() || self.knows_more()
    }

    /// Whether anything is kept in what was here before.
    fn knows_more(&self) -> bool {
        let before = self.before.as_ref();
        before.is_some_and(|before| before.knows_any())
    }

    /// Takes the place of another one and finds there what that has kept. If nobody can look for it any
    /// more, that one comes here instead.
    pub(crate) fn take_place(&mut self, there: &mut Self) {
        let goes_on = !self.is_empty() && there.knows_any();
        let Some(mut before) = self.before.take_if(|_| goes_on) else {
            std::mem::swap(self, there);
            return;
        };
        std::mem::swap(&mut *before, there);
        std::mem::swap(self, there);
        there.before = Some(before);
    }

    /// Gives away what was here before, as far as nobody can look back to it any more.
    pub(crate) fn release(&mut self, into: &mut Self) {
        let Some([_, last]) = self.kept.filter(|_| into.before.is_none()) else {
            return;
        };
        let oldest = (last + 1).saturating_sub(self.steps.len() as u64);
        let mut own = self;
        while own.kept.is_none_or(|[first, _]| first > oldest) && own.knows_more() {
            let Some(before) = &mut own.before else {
                return;
            };
            own = before;
        }
        // Behind the first memory of all there is only an empty one.
        into.before = own.before.take_if(|before| !before.is_empty());
    }

    /// Forgets everything.
    fn forget(&mut self) {
        self.kept = None;
        if let Some(before) = &mut self.before {
            before.forget();
        }
    }
}

impl<T: Copy + PartialEq> Past<T> {
    /// Keeps the value at the end of a control step. For those since the last one that was kept, the
    /// value stood where it was.
    pub(crate) fn keep(&mut self, number: u64, value: T) {
        if let Some([_, last]) = self.kept.filter(|[_, last]| last + 1 < number) {
            let stood = self.steps[self.place(last)];
            self.forget();
            if let Some(place) = self.next(number - 1) {
                *place = stood;
            }
        }
        let stands = self.at(number) == Some(value);
        self.stood = if stands { self.stood + 1 } else { 0 };
        if let Some(place) = self.next(number) {
            *place = value;
        }
    }

    /// The value at the end of a control step. Before the first one that is kept, it stood where it
    /// was then, and after the last one it stands where it is.
    pub(crate) fn at(&self, number: u64) -> Option<T> {
        let own = |[first, last]: [u64; 2]| self.steps[self.place(number.clamp(first, last))];
        match self.kept {
            Some(kept) if kept[0] <= number => Some(own(kept)),
            kept => {
                let before = self.before.as_ref().and_then(|before| before.at(number));
                before.or(kept.map(own))
            }
        }
    }

    /// Whether the value has stood still for as long as anything is kept.
    pub(crate) fn is_still(&self) -> bool {
        self.stood >= self.steps.len() as u64
    }
}

impl<S: Sample> Past<S> {
    /// The straight line of a signal through a control step, for somebody who hears it so many samples
    /// later. What was before the step `since` counts as if it had stood where it was then.
    pub(crate) fn line(
        &self,
        number: u64,
        delay: u64,
        since: u64,
        step: ControlStep,
    ) -> Option<Line<S>> {
        let at = |number: u64| {
            let value = |number: u64| self.at(number.max(since));
            let between = |from, to, sample| Some(Line::new(from?, to?, step).at(sample));
            StepEnd::behind(number, delay, step.samples()).find(value, between)
        };
        Some(Line::new(at(number - 1)?, at(number)?, step))
    }
}

/// The sound of an output in one control step.
#[derive(Debug)]
pub(crate) struct Taken<S> {
    pub(crate) sound: AudioBuffer<S>,
    /// Then the buffer holds anything.
    pub(crate) is_silent: bool,
}

impl<S: Sample> Taken<S> {
    /// How many bytes its samples take.
    pub(crate) fn bytes(&self) -> usize {
        self.sound.bytes()
    }
}

/// The events that an output has given, for those that hear them later.
///
/// Like a [`NoteBuffer`](crate::NoteBuffer), it takes a fixed number of events and loses no end of a
/// note: if one finds no room, all notes end there.
#[derive(Debug, Default)]
pub(crate) struct NotePast {
    /// In the order of time, with room for one more than `most`.
    events: VecDeque<NoteEvent>,
    most: usize,
    /// How many samples back anybody looks.
    depth: u64,
    /// Whether the last event ends all notes, instead of ends that found no room.
    ends_all: bool,
}

impl NotePast {
    pub(crate) fn new(most: usize, depth: u64) -> Self {
        if most == 0 {
            return Self::default();
        }
        Self {
            events: VecDeque::with_capacity(most + 1),
            most,
            depth,
            ends_all: false,
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.most == 0
    }

    /// How many bytes its events take.
    pub(crate) fn bytes(&self) -> usize {
        self.events.capacity() * size_of::<NoteEvent>()
    }

    /// Takes the place of another one, with what that keeps, as far as there is room. There is as much
    /// room in both unless somebody looks back by a few control steps only.
    pub(crate) fn take_place(&mut self, there: &mut Self) {
        if self.most == there.most {
            std::mem::swap(&mut self.depth, &mut there.depth);
            return;
        }
        for event in there.events.drain(..) {
            self.push(&event);
        }
        std::mem::swap(self, there);
    }

    /// Keeps an event, for which it can forget those to which nobody looks back any more. `false` if
    /// there is no room for it.
    pub(crate) fn push(&mut self, event: &NoteEvent) -> bool {
        if self.is_empty() {
            return true;
        }
        let is_over = |other: &NoteEvent| other.sample.saturating_add(self.depth) < event.sample;
        while self.events.len() >= self.most && self.events.front().is_some_and(is_over) {
            self.events.pop_front();
        }
        if self.events.len() < self.most {
            self.ends_all = false;
            let later = self.events.iter().rev();
            let later = later.take_while(|other| other.sample > event.sample);
            let place = self.events.len() - later.count();
            self.events.insert(place, *event);
            return true;
        }
        if let NoteAction::End { .. } | NoteAction::AllEnd = event.action {
            if self.ends_all {
                self.events.pop_back();
            }
            if self.events.len() <= self.most {
                let mut end = NoteEvent::new(event.sample, NoteAction::AllEnd);
                end.origin = event.origin;
                self.events.push_back(end);
                self.ends_all = true;
            }
        }
        false
    }

    /// The events of which a reader has not heard any, from this sample on, with their places.
    pub(crate) fn from(&self, until: u64) -> impl Iterator<Item = (usize, &NoteEvent)> {
        let first = self.events.partition_point(|event| event.sample < until);
        self.events.iter().enumerate().skip(first)
    }

    pub(crate) fn event(&self, place: usize) -> Option<&NoteEvent> {
        self.events.get(place)
    }
}

/// Finds those of some events, which are in the order of time, that somebody hears in some of the samples
/// of a control step, each so many samples later than it was given, with the sample, the place and
/// the event of each. `until` is the first sample of which this reader has heard nothing yet, and moves on. What a
/// shorter delay would leave behind comes at the first of the samples.
pub(crate) fn arrive<'a>(
    events: impl Iterator<Item = (usize, &'a NoteEvent)>,
    until: &mut u64,
    delay: u64,
    samples: Range<u64>,
    mut hear: impl FnMut(u64, (usize, &'a NoteEvent)),
) {
    if samples.is_empty() {
        return;
    }
    for (place, event) in events.skip_while(|(_, event)| event.sample < *until) {
        let sample = event.sample.saturating_add(delay).max(samples.start);
        if sample >= samples.end {
            break;
        }
        hear(sample, (place, event));
    }
    *until = samples.end.saturating_sub(delay).max(*until);
}

/// Since when something is heard.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Onset {
    /// The first sample before which it had been silent for as many as a control step has, ahead of the
    /// last sound.
    silent: u64,
    /// The first sample of that sound. `u64::MAX` if there was none.
    first: u64,
    /// The first sample after the last one at which it sounded.
    end: u64,
}

impl Default for Onset {
    fn default() -> Self {
        Self {
            silent: 0,
            first: u64::MAX,
            end: 0,
        }
    }
}

impl Onset {
    /// Finds out more from the first and the last sample at which there is something to hear in the next
    /// ones, which are no more than a control step has.
    pub(crate) fn go_on(&mut self, heard: Option<[u64; 2]>, step: u64) {
        let Some([first, last]) = heard else {
            return;
        };
        if self.first == u64::MAX || first.saturating_sub(self.end) >= step {
            self.silent = self.after(step);
            self.first = first;
        }
        self.end = last + 1;
    }

    /// Something that sounded up to a sample before anybody listened for its beginning.
    pub(crate) const fn sounding_until(last: u64) -> Self {
        Self {
            silent: 0,
            first: 0,
            end: last + 1,
        }
    }

    /// The first sample from `begin` on before which it had been silent for a control step, if that is
    /// known by the sample `now`. From there on it can be heard at once, as nothing of it is cut off.
    pub(crate) fn silent_from(&self, begin: u64, now: u64, step: u64) -> Option<u64> {
        if now < begin {
            // It can still sound before that.
            return None;
        }
        if begin <= self.first {
            return Some(self.silent.max(begin));
        }
        let after = self.after(step).max(begin);
        (after < now).then_some(after)
    }

    /// The first sample at which the silence after the last sound is as long as a control step.
    fn after(&self, step: u64) -> u64 {
        if self.first == u64::MAX {
            0
        } else {
            self.end + step
        }
    }
}

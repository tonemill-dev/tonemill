//! How far the fades of edits are, what there is to hear of each edge, and the shares by which sound
//! fades over.

use std::collections::VecDeque;
use std::iter::repeat_n;
use std::ops::Range;

use crate::crossing::Heir;
use crate::curve::s_shape;
use crate::edit::EditNumber;
use crate::exchange::Transition;
use crate::node::Session;
use crate::parts::{Coming, Entrance};
use crate::profile::Profile;
use crate::queue::{Message, Rank};
use crate::schedule::{Book, LiveValues, Slot, Turn};
use crate::unit::Decibels;
use crate::{AudioBuffer, Flicks, Sample, math};

/// How many samples a fade lasts: 10 ms, rounded up to a whole number.
pub(crate) fn length(session: &Session) -> u64 {
    u64::from(session.rate().hz().div_ceil(100))
}

/// How far each fade is. This is for the audio side.
///
/// Whatever takes the place of something else is heard by a share that grows from 0 to 1, and what
/// was there by the rest. So what sounds alike keeps its level. The share follows a curve with level
/// ends, as a corner is heard as a click. CV goes in a straight line through each control step, and
/// so follows the curve in as many pieces as a fade has steps.
///
/// A fade can begin at any sample, which each [`Coming`] says for its own place.
pub(crate) struct Fades<S> {
    /// The edits that apply in the next control step, in their order. Their nodes are there already.
    coming: VecDeque<Box<Transition<S>>>,
    /// The edits that have applied and whose fades are not over, in their order.
    edits: VecDeque<Box<Transition<S>>>,
    last: Option<Joined>,
    /// The share at each sample of a fade, between a control step of zeros and one of ones. So the
    /// shares of a step in which a fade begins or ends lie in one piece as well.
    shares: Vec<S>,
    /// How many samples a fade lasts.
    length: u64,
    /// Samples in a control step.
    step: u64,
    /// What is not above this counts as silence where something begins to be heard.
    pub(crate) inaudible: S,
}

/// What the next edit has to know of the last one, also when its fades are over.
#[derive(Debug, Clone, Copy)]
struct Joined {
    /// The sample at which it was to apply, and the one at which it does.
    sample: u64,
    moment: u64,
    is_behind: bool,
}

/// What new nodes need to run before their edit applies.
#[derive(Debug)]
pub(crate) struct Lent<S> {
    pub(crate) turns: Vec<Turn>,
    /// Of their buffers, as in a [`Plan`].
    pub(crate) places: Vec<usize>,
    pub(crate) buffers: Vec<AudioBuffer<S>>,
}

impl<S> Default for Lent<S> {
    fn default() -> Self {
        Self {
            turns: Vec::new(),
            places: Vec::new(),
            buffers: Vec::new(),
        }
    }
}

/// Where a fade is in a control step.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Share<'a, S> {
    /// At each sample.
    pub(crate) samples: &'a [S],
    /// At the last sample before the step.
    pub(crate) before: S,
    /// At the last sample of the step.
    pub(crate) now: S,
    /// The first sample of the step at which there is something to hear.
    first: usize,
}

impl<S> Share<'_, S> {
    /// That of a part of the control step. The ends stay those of the step.
    pub(crate) fn during(self, frames: &Range<usize>) -> Self {
        Self {
            samples: &self.samples[frames.clone()],
            first: self.first.saturating_sub(frames.start).min(frames.len()),
            ..self
        }
    }
}

/// What there is to hear of a layer in one control step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    /// Nothing any more, or nothing at all: something else has its place.
    Gone,
    /// Nothing yet.
    Waits,
    /// It begins in this step or has not faded in before it. The end of the step is so many samples
    /// after its first one.
    Fades(u64),
    /// All of it.
    Whole,
}

/// The samples in which each of some layers is the one that counts, from the last layer to the first. Each
/// comes with the sample at which it begins, and takes the place of all before it. One that would begin
/// only after another has taken its place never counts, so its span is empty.
pub(crate) fn spans<T>(
    layers: impl Iterator<Item = (T, u64)>,
) -> impl Iterator<Item = (T, Range<u64>)> {
    let mut next = u64::MAX;
    layers.map(move |(layer, begin)| {
        let span = begin..next;
        next = begin.min(next);
        (layer, span)
    })
}

/// The same for the layer in one place of a list.
pub(crate) fn span_of<T>(layers: &[T], place: usize, begin: impl Fn(&T) -> u64) -> Range<u64> {
    let layers = layers[place..].iter().rev();
    let spans = spans(layers.map(|layer| ((), begin(layer))));
    spans.last().map_or(0..0, |((), span)| span)
}

impl Stage {
    /// That of a layer with this span, in a control step of these samples, if a fade lasts so long.
    pub(crate) const fn of(span: &Range<u64>, step: &Range<u64>, length: u64) -> Self {
        let is_over = span.end.saturating_add(length) <= step.start;
        if span.start >= span.end || is_over {
            Self::Gone
        } else if span.start >= step.end {
            Self::Waits
        } else if span.start + length <= step.start {
            Self::Whole
        } else {
            Self::Fades(step.end - span.start)
        }
    }
}

/// When an edge on the audio side begins to be heard, and how much of it there is to hear.
#[derive(Debug)]
pub(crate) struct Arrival {
    /// `None` if it has been there for long enough.
    pub(crate) coming: Option<Coming>,
    /// In the present control step.
    pub(crate) stage: Stage,
}

impl Arrival {
    pub(crate) const fn new(coming: Option<Coming>) -> Self {
        let stage = Stage::Whole;
        Self { coming, stage }
    }

    pub(crate) const fn is_heard(&self) -> bool {
        matches!(self.stage, Stage::Fades(_) | Stage::Whole)
    }

    pub(crate) fn enters(&self) -> Option<Entrance> {
        self.coming.map(|coming| coming.entrance)
    }
}

impl<S: Sample> Fades<S> {
    /// Room for so many edits at the same time.
    pub(crate) fn new(session: &Session, edits: usize) -> Self {
        let (length, step) = (length(session), session.step().samples());
        #[expect(clippy::cast_precision_loss, reason = "a fade is short")]
        let share = |sample: u64| S::from_f64(s_shape((sample + 1) as f64 / length as f64));
        let shares = repeat_n(S::ZERO, step).chain((0..length).map(share));
        // Nodes stop at this level where not everything has to be exact.
        let Decibels(inaudible) = Profile::draft().rest_level();
        Self {
            coming: VecDeque::with_capacity(edits),
            edits: VecDeque::with_capacity(edits),
            last: None,
            shares: shares.chain(repeat_n(S::ONE, step)).collect(),
            length,
            step: step as u64,
            inaudible: math::db_to_gain(S::from_f64(inaudible)),
        }
    }

    /// Lets an edit wait whose nodes are there, until it applies in the next control step.
    pub(crate) fn wait(&mut self, mut edit: Box<Transition<S>>) {
        let (sample, moment) = (edit.sample, edit.moment);
        let last = self.last.filter(|last| last.sample == sample);
        let is_behind = last.is_some_and(|last| last.is_behind || last.moment != moment);
        edit.is_behind = is_behind;
        self.last = Some(Joined {
            sample,
            moment,
            is_behind,
        });
        self.coming.push_back(edit);
    }

    pub(crate) fn begin(&mut self, edit: Box<Transition<S>>) {
        self.edits.push_back(edit);
    }

    /// The rank of the next edit that waits, if it applies before this sample.
    pub(crate) fn next_rank(&self, before: u64) -> Option<Rank> {
        let rank = self.coming.front()?.rank();
        (rank.sample < before).then_some(rank)
    }

    pub(crate) fn next_coming(&mut self) -> Option<Box<Transition<S>>> {
        self.coming.pop_front()
    }

    /// The edits that wait, in their order.
    pub(crate) fn coming(&self) -> impl ExactSizeIterator<Item = &Transition<S>> {
        self.coming.iter().map(|edit| &**edit)
    }

    /// Gives away what the nodes of an edit that waits need to run, or takes it back.
    pub(crate) fn lend(&mut self, place: usize, lent: &mut Lent<S>) {
        let edit = &mut self.coming[place];
        std::mem::swap(&mut edit.turns, &mut lent.turns);
        std::mem::swap(&mut edit.first.plan.buffers, &mut lent.places);
        std::mem::swap(&mut edit.buffers, &mut lent.buffers);
    }

    /// Whether an edit is on its way, from the control step before it to the end of its fades.
    pub(crate) fn is_running(&self) -> bool {
        !(self.coming.is_empty() && self.edits.is_empty())
    }

    /// The sample at which an edit applies whose nodes begin to run a control step before `next` at the
    /// earliest.
    pub(crate) fn moment_of(&self, edit: &Transition<S>, next: u64) -> u64 {
        let before = || self.edits.iter().chain(&self.coming);
        let earliest = before().last().map_or(next, |last| last.moment.max(next));
        if !edit.relies {
            return edit.sample.max(earliest);
        }
        let most = before().map(|before| before.moment - before.sample).max();
        let late = earliest.saturating_sub(edit.sample).max(most.unwrap_or(0));
        // Later by whole control steps, so that all that was silent by the beginning of one still is.
        edit.sample + late.next_multiple_of(self.step)
    }

    /// The rank of the edit for which a message has to wait, as before that its recipient is another
    /// one, or none. `queued` are the edits whose nodes are not there yet, each with a sample before
    /// which it does not apply.
    pub(crate) fn first_with<'a>(
        &'a self,
        message: &Message,
        book: &Book,
        queued: impl Iterator<Item = (&'a Transition<S>, u64)> + Clone,
    ) -> Option<Rank> {
        let (edit, to) = (message.edit?, message.content.recipient());
        let coming = self.coming.iter().map(|coming| (&**coming, coming.moment));
        let coming = coming.chain(queued);
        let mut coming = coming.take_while(|(coming, _)| coming.number <= edit);
        let place = coming.clone().last()?.0.book.place(to);
        if place == book.place(to) {
            return None;
        }
        let first = coming.find(|(coming, _)| coming.book.place(to) == place);
        first.map(|(coming, sample)| Rank {
            sample,
            order: coming.order,
        })
    }

    /// Something was sent for a value and applies with this rank. Edits that were sent before it, for this
    /// sample or an earlier one, and still wait do not move that value any more.
    pub(crate) fn overtake<'a>(
        &'a mut self,
        mut place: Slot,
        by: Rank,
        queued: impl Iterator<Item = &'a mut Transition<S>>,
    ) {
        let coming = self.coming.iter_mut().map(|coming| &mut **coming);
        for edit in coming.chain(queued) {
            if edit.order > by.order || edit.since > by.sample {
                break;
            }
            place = edit.leave(place);
        }
    }

    /// Lets the values of nodes under the same id go along with each other for as long as both are
    /// there: until an edit applies, what is sent reaches the old one, and from then on the new one.
    pub(crate) fn keep_together(&self, values: &mut LiveValues, end: Flicks) {
        for &(from, to) in self.edits.iter().rev().flat_map(|edit| &edit.kept) {
            values.go_along(from, to, end);
        }
        for &(from, to) in self.coming.iter().flat_map(|edit| &edit.kept) {
            values.go_along(to, from, end);
        }
    }

    /// The nodes that can go on from others in the control step that begins here, each with the sample
    /// of its edit. They are in the order of their edits, so that one that is itself exchanged has what
    /// it hands on.
    pub(crate) fn heirs(&self, start: u64) -> impl Iterator<Item = (u64, &Heir)> {
        let edits = self.edits.iter();
        let edits = edits.filter(move |edit| edit.moment < start + self.step);
        edits.flat_map(|edit| edit.heirs.iter().map(|heir| (edit.moment, heir)))
    }

    /// Whether something that begins at a sample has not faded in by another one.
    pub(crate) const fn is_fading_in(&self, begin: u64, sample: u64) -> bool {
        sample < begin + self.length
    }

    /// The next edit whose fades are over at the beginning of a control step, and whether it is the
    /// last one of all.
    pub(crate) fn end(&mut self, start: u64) -> Option<(Box<Transition<S>>, bool)> {
        let first = self.edits.front()?;
        if start - first.moment < first.length {
            return None;
        }
        let edit = self.edits.pop_front()?;
        Some((edit, self.edits.is_empty() && self.coming.is_empty()))
    }

    /// The first sample of an edit. `None` if its fades are over.
    pub(crate) fn moment(&self, edit: EditNumber) -> Option<u64> {
        Some(self.find(edit)?.moment)
    }

    fn find(&self, edit: EditNumber) -> Option<&Transition<S>> {
        let mut parts = [&self.edits, &self.coming].into_iter();
        parts.find_map(|edits| {
            let place = edits.binary_search_by_key(&edit, |edit| edit.number);
            Some(&*edits[place.ok()?])
        })
    }

    pub(crate) fn is_over(&self, edit: EditNumber) -> bool {
        self.moment(edit).is_none()
    }

    /// The first sample from which on a node that has gone with an edit hears nothing any more of what
    /// is timed, if the last sound reaches it so many samples after the edit. `None` if its fades are
    /// over.
    pub(crate) fn gone(&self, (edit, delay): (EditNumber, u64)) -> Option<u64> {
        Some(self.moment(edit)? + delay)
    }

    /// The first sample that the nodes of an edit have computed.
    pub(crate) fn joined(&self, coming: Coming) -> u64 {
        let moment = self.moment(coming.fade.edit).unwrap_or(0);
        (moment - moment % self.step).saturating_sub(self.step)
    }

    /// The [number](crate::past::Past) of the control step before which something that comes knows
    /// nothing. What it heard at its end counts as if it had always been so. 0 if that makes no
    /// difference.
    pub(crate) fn since(&self, coming: Option<Coming>) -> u64 {
        let coming = coming.filter(|coming| coming.entrance == Entrance::WasThere);
        coming.map_or(0, |coming| self.joined(coming) / self.step)
    }

    /// The first sample of something that comes, or 0 if it has been there for long enough.
    pub(crate) fn first(&self, coming: Option<Coming>) -> u64 {
        let begin = |coming: Coming| Some(self.moment(coming.fade.edit)? + coming.delay);
        coming.and_then(begin).unwrap_or(0)
    }

    /// The share at a sample of something that comes. 0 before that begins.
    pub(crate) fn share_at(&self, coming: Option<Coming>, sample: u64) -> S {
        let done = (sample + 1)
            .saturating_sub(self.first(coming))
            .min(self.length);
        // Before those of a fade lies a control step of zeros.
        let place = usize::try_from(done + self.step)
            .unwrap_or(0)
            .checked_sub(1);
        place
            .and_then(|place| self.shares.get(place))
            .copied()
            .unwrap_or(S::ONE)
    }

    /// The first sample at which something that has gone with an edit has made way for others. `None` if
    /// its fades are over.
    pub(crate) fn faded(&self, leaves: (EditNumber, u64)) -> Option<u64> {
        Some(self.gone(leaves)? + self.length)
    }

    /// Finds out what there is to hear in a control step of edges that take the place of each other,
    /// from the last one to the first.
    pub(crate) fn arrive<'a>(&self, edges: impl Iterator<Item = &'a mut Arrival>, start: u64) {
        let step = start..start + self.step;
        let edges = edges.map(|edge| {
            let begin = self.first(edge.coming);
            (edge, begin)
        });
        let is_behind = |coming: Coming| Some(self.find(coming.fade.edit)?.is_behind);
        let mut edges = spans(edges).peekable();
        while let Some((edge, span)) = edges.next() {
            edge.stage = Stage::of(&span, &step, self.length);
            // What comes to a new node with another edit at the same time has always been there as well.
            // If that edit has applied earlier, the node has heard something else before.
            let is_first = edges.peek().is_none() || edge.coming.and_then(is_behind) != Some(true);
            let was_there = match edge.enters() {
                None => true,
                Some(Entrance::WasThere) => is_first,
                Some(_) => false,
            };
            if edge.stage != Stage::Gone && was_there {
                edge.stage = Stage::Whole;
            }
        }
    }

    /// The share of something that fades in, in a control step of so many samples.
    pub(crate) fn share(&self, stage: Stage, frames: usize) -> Option<Share<'_, S>> {
        let Stage::Fades(done) = stage else {
            return None;
        };
        let done = usize::try_from(done).ok()?;
        let samples = &self.shares[done..done + frames];
        Some(Share {
            samples,
            before: self.shares[done - 1],
            now: samples[frames - 1],
            first: frames.saturating_sub(done),
        })
    }
}

/// Lets the sound in these samples of a buffer begin from silence. The share is that of the same samples. From
/// `whole_from` on, counted among them, all of it is heard.
pub(crate) fn fade_in<S: Sample>(
    buffer: &mut AudioBuffer<S>,
    frames: &Range<usize>,
    share: Share<'_, S>,
    whole_from: usize,
) {
    for channel in buffer.write(frames.clone()).channels_mut() {
        channel[..share.first].fill(S::ZERO);
        let samples = channel.iter_mut().zip(share.samples);
        for (sample, share) in samples.take(whole_from).skip(share.first) {
            *sample *= *share;
        }
    }
}

/// Lets something else, or silence, take the place of the sound there. What was there fades out in any
/// case.
pub(crate) fn fade_into<S: Sample>(
    buffer: &mut AudioBuffer<S>,
    next: Option<&AudioBuffer<S>>,
    frames: &Range<usize>,
    share: Share<'_, S>,
    whole_from: usize,
) {
    let mut buffer = buffer.write(frames.clone());
    for channel in buffer.channels_mut() {
        for (sample, share) in channel.iter_mut().zip(share.samples) {
            *sample *= S::ONE - *share;
        }
    }
    let Some(next) = next else {
        return;
    };
    let whole_from = whole_from.clamp(share.first, frames.len());
    for (channel, next) in buffer
        .channels_mut()
        .zip(next.read(frames.clone()).channels())
    {
        let samples = channel.iter_mut().zip(next).zip(share.samples);
        for ((sample, next), share) in samples.take(whole_from).skip(share.first) {
            *sample += *next * *share;
        }
        for (sample, next) in channel.iter_mut().zip(next).skip(whole_from) {
            *sample += *next;
        }
    }
}

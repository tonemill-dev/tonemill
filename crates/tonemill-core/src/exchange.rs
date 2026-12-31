//! What the audio side exchanges for an edit, and in which order everything runs until its fades are
//! over.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::condition::{Condition, ParameterNumber, Phase};
use crate::crossing::{Edited, Heir, step_of};
use crate::edit::{Checked, EditNumber};
use crate::fade::length;
use crate::graph::NodeId;
use crate::live::{LiveValue, Stand};
use crate::node::{AnyNode, Session, Signal};
use crate::parameter::{CheckedValue, Kind};
use crate::parts::{Emptied, Kept, LinkPlace, Part, PartKind, Parts, Reach, Rooms, Storing};
use crate::past::held::{Held, StoredValues, steps_to_hold};
use crate::past::{NotePast, Past, Taken, events_for, steps_for};
use crate::queue::Rank;
use crate::schedule::loops::{Arranged, ShortDelay, arrange};
use crate::schedule::{
    Book, BySlot, Fault, GAIN, Gathered, HandSize, Hands, LiveValues, NodePast, Output, Outputs,
    Plan, Playing, Pool, Role, Running, Schedule, Segment, Slot, Storer, Timed, Turn, Wiring,
    describe_gain,
};
use crate::{AudioBuffer, Flicks, Layout, Sample, Transport};

impl Parts {
    /// The nodes in an order in which they can run from this control step on until all fades are over.
    /// And whether that [relies](Transition::relies) on what other edits have brought being gone.
    fn arrange(&mut self, start: u64, session: &Session) -> (Vec<Arranged<Slot>>, bool) {
        let step = step_of(session);
        if let Some(order) = self.all.arranged(step) {
            return (order, false);
        }
        // Edges form loops, but not at the same time.
        self.cut_silent(start, length(session));
        let order = self.all.arranged(step);
        (order.expect("nodes between places were exchanged"), true)
    }

    /// Takes away the edges of which nothing is left to hear by this sample.
    fn cut_silent(&mut self, sample: u64, length: u64) {
        for (slot, part) in self.all.clone().iter() {
            for (at, link) in part.links.iter().enumerate() {
                let gone = link.layers.len() - link.remaining(sample, length).len();
                if gone > 0 {
                    let part = self.all.get_mut(slot).expect("it is the same");
                    let layers = &mut Arc::make_mut(part).links[at].layers;
                    layers[..gone].iter_mut().for_each(|layer| layer.way = None);
                }
            }
        }
    }
}

impl BySlot<Arc<Part>> {
    /// All edges, from one node to another.
    pub(crate) fn edges(&self) -> impl Iterator<Item = (Slot, Slot)> {
        self.iter().flat_map(|(reader, part)| {
            let layers = part.links.iter().flat_map(|link| &link.layers);
            let ways = layers.filter_map(|layer| layer.way.as_ref());
            ways.map(move |way| (way.from.node, reader))
        })
    }

    /// The loop delays that hold everything for less than a control step of so many samples.
    pub(crate) fn short_loop_delays(&self, step: u64) -> impl Iterator<Item = ShortDelay<Slot>> {
        self.iter().filter_map(move |(storer, part)| {
            let Storing { giver, samples } = part.storing?;
            (samples < step).then_some(ShortDelay {
                storer,
                giver,
                samples,
            })
        })
    }

    /// The nodes in an order in which they can run. `None` if there is none, which can be so while old
    /// edges are there together with new ones: they form loops, or a node that needs whole control steps
    /// is on a loop that is shorter than that.
    fn arranged(&self, step: u64) -> Option<Vec<Arranged<Slot>>> {
        // Slots say when an earlier edit was over for the application, and the order must not depend on
        // that: it decides how the sound is rounded that several halves store in the same place.
        let mut slots: Vec<_> = self.iter().map(|(slot, _)| slot).collect();
        slots.sort_by_key(|slot| self[*slot].serial);
        let places: BySlot<usize> = slots.iter().copied().zip(0..).collect();
        let edges = self.edges().map(|(from, to)| (places[from], places[to]));
        let short = self.short_loop_delays(step);
        let short = short.map(|delay| delay.map(|slot| places[slot]));
        let (mut edges, mut short): (Vec<_>, Vec<_>) = (edges.collect(), short.collect());
        edges.sort_by_key(|(_, to)| *to);
        short.sort_unstable();
        let arranged = arrange(slots.len(), &edges, &short).ok()?;
        let arranged = arranged
            .into_iter()
            .map(|own| own.map(&|place| slots[place]));
        let arranged: Vec<_> = arranged.collect();
        let is_right = |own: &Arranged<Slot>| match own {
            Arranged::Node(_) => true,
            own @ Arranged::Loop { .. } => {
                own.all(&|slot| !self[*slot].description.needs_whole_steps())
            }
        };
        arranged.iter().all(is_right).then_some(arranged)
    }
}

/// What the audio side exchanges at one moment. Afterwards this holds what was there before.
pub(crate) struct Exchange<S> {
    pub(crate) plan: Plan,
    pub(crate) wiring: Vec<(Slot, Wiring<S>)>,
    pub(crate) places: Filling<S>,
}

/// What comes into places, or leaves them empty. Afterwards this holds what was there before.
pub(crate) struct Filling<S> {
    pub(crate) nodes: Vec<(Slot, Running<S>)>,
    outputs: Vec<(Slot, Outputs<S>)>,
    /// Of nodes that go.
    pasts: Vec<(Slot, NodePast<S>)>,
    /// Of parameters.
    values: Vec<(Slot, Playing)>,
    gains: Vec<(Slot, Playing)>,
}

impl<S> Default for Filling<S> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            outputs: Vec::new(),
            pasts: Vec::new(),
            values: Vec::new(),
            gains: Vec::new(),
        }
    }
}

impl<S: Sample> Exchange<S> {
    /// What is different between two states, but without what is not there yet.
    fn between(from: &Parts, to: &Parts, plan: Plan, pool: &mut Pool<'_, S>) -> Self {
        let mut exchange = Self {
            plan,
            wiring: Vec::new(),
            places: Filling::default(),
        };
        let places = &mut exchange.places;
        for (slot, part) in from.all.iter() {
            match to.all.get(slot) {
                Some(next) if Arc::ptr_eq(part, next) => {}
                Some(next) => {
                    if part.links != next.links
                        || part.leaves != next.leaves
                        || part.lags != next.lags
                    {
                        exchange.wiring.push((slot, Wiring::new(next, pool)));
                    }
                }
                None => {
                    places.nodes.push((slot, Running::default()));
                    places.outputs.push((slot, Outputs::default()));
                    places.pasts.push((slot, NodePast::default()));
                    let parameters = part.parameters.iter();
                    let empty = parameters.map(|slot| (slot, Playing::default()));
                    places.values.extend(empty);
                }
            }
        }
        for slot in from.old_gains.keys() {
            if !to.old_gains.contains_key(slot) {
                places.gains.push((*slot, Playing::default()));
            }
        }
        exchange
    }
}

/// Memory for what somebody hears later. It comes into places whose nodes stay, and goes on there from
/// what was kept.
pub(crate) struct Memories<S> {
    nodes: Vec<(Slot, NodePast<S>)>,
    values: Vec<(Slot, Past<Stand>)>,
    /// The number of control steps after which nobody looks back any more to what was there before.
    steps: u64,
}

/// All the memory that an edit brings. It comes back later than the rest of the edit if somebody can
/// still look back to what was there before.
pub(crate) struct Pasts<S> {
    /// For what is heard later from the edit on.
    first: Memories<S>,
    /// The same after all fades.
    rest: Memories<S>,
    /// The number of the control step in which it can go.
    until: u64,
    pub(crate) edit: EditNumber,
    /// How many bytes of it are for what is kept.
    pub(crate) bytes: usize,
}

impl<S: Sample> Memories<S> {
    /// What has to be other memory than before for somebody to look back so far. What was there before
    /// can be one of several.
    fn between(before: &[Reach], to: (&Parts, &Reach), session: &Session) -> Self {
        let (parts, reach) = to;
        let step = step_of(session);
        let (mut nodes, mut values) = (BTreeSet::new(), BTreeSet::new());
        for place in before.iter().flat_map(|before| before.changes(reach)) {
            match place {
                Kept::Sound(output) | Kept::Cv(output) | Kept::Notes(output) => {
                    nodes.insert(output.node);
                }
                Kept::Held(node) => {
                    nodes.insert(node);
                }
                Kept::Value(value) => {
                    values.insert(value);
                }
            }
        }
        let nodes = nodes.into_iter().filter_map(|slot| {
            let part = parts.all.get(slot)?;
            Some((slot, NodePast::new(slot, part, reach, session)))
        });
        let values = values.into_iter().map(|slot| {
            let steps = steps_for(reach.at(Kept::Value(slot)), step);
            (slot, Past::new(steps, || Stand::VACANT))
        });
        let (nodes, values): (Vec<_>, Vec<_>) = (nodes.collect(), values.collect());
        let steps = nodes.iter().map(|(_, past)| past.steps());
        let steps = steps.chain(values.iter().map(|(_, past)| past.steps()));
        Self {
            steps: steps.max().unwrap_or(0),
            nodes,
            values,
        }
    }

    /// How many bytes it takes to keep all that.
    fn bytes(&self) -> usize {
        let nodes = self.nodes.iter().map(|(_, past)| past.bytes());
        let values = self.values.iter().map(|(_, past)| past.bytes(0));
        nodes.chain(values).sum()
    }

    /// Takes its places. Those of nodes and values that are gone by now stay empty for the next ones: an
    /// edit can come before the control side knows of that.
    ///
    /// This is before the control step with this number. Says from which one on nobody needs what was there
    /// before.
    fn take_places(&mut self, schedule: &mut Schedule<S>, number: u64) -> u64 {
        let mut until = number + self.steps;
        let Schedule {
            nodes,
            plan,
            memory,
            ..
        } = schedule;
        for (slot, past) in &mut self.nodes {
            if let Role::Vacant = nodes[*slot].role {
                continue;
            }
            // It has to keep something in each step up to then, also silence, for what was there before to be
            // of no use to anybody.
            let there = &mut memory.pasts[*slot];
            until = past.take_place(there, number).max(until);
            nodes.reach(plan, *slot).keeps_past = !there.is_empty();
            plan.hold(*slot, until - 1);
        }
        for (slot, past) in &mut self.values {
            let playing = &mut memory.values.all[*slot];
            if !playing.is_there {
                continue;
            }
            past.take_place(&mut playing.past);
            memory.values.begin_moving(*slot);
        }
        until
    }

    /// Takes away what was in its places before, if nobody needs it from the control step with this
    /// number on.
    fn release(&mut self, schedule: &mut Schedule<S>, number: u64) {
        let memory = &mut schedule.memory;
        // Whoever has a place by now only gives away what nobody needs of its own memory.
        for (slot, past) in &mut self.nodes {
            let slot = memory.pasts.present(*slot);
            memory.pasts[slot].release(past, number);
        }
        for (slot, past) in &mut self.values {
            let slot = memory.values.all.present(*slot);
            memory.values.all[slot].past.release(past);
        }
    }

    /// The same for an edit that comes. Of what nobody has kept, the last value before it is known: that
    /// at the end of the control step with this number, whose last sample has this time.
    fn join(
        &mut self,
        schedule: &mut Schedule<S>,
        (last, end): (u64, Flicks),
        transport: &Transport,
    ) -> u64 {
        let until = self.take_places(schedule, last + 1);
        let Schedule { nodes, memory, .. } = schedule;
        for (slot, _) in &self.nodes {
            if nodes[*slot].is_new {
                continue;
            }
            let outputs = &memory.outputs[*slot].cv;
            for (past, output) in memory.pasts[*slot].cv.iter_mut().zip(outputs) {
                if past.at(last).is_none() {
                    past.keep(last, output.line.end());
                }
            }
        }
        for (slot, _) in &self.values {
            let playing = &mut memory.values.all[*slot];
            if playing.past.at(last).is_none() {
                playing.past.keep(last, playing.value.stand(end, transport));
            }
        }
        until
    }
}

impl<S: Sample> NodePast<S> {
    /// Memory for all outputs of a node to which somebody looks back.
    fn new(slot: Slot, part: &Part, reach: &Reach, session: &Session) -> Self {
        let step = step_of(session);
        let output = |place| Output { node: slot, place };
        let mut own = Self::default();
        let taken = |layout: &Layout| Taken {
            sound: AudioBuffer::new(layout.channels().len(), session.step().samples()),
            is_silent: true,
        };
        if part.kind == PartKind::Giver {
            let steps = steps_to_hold(reach.at(Kept::Held(slot)), step);
            match part.audio_outputs().next() {
                Some(layout) => own.held_sound = Held::new(steps, || taken(layout)),
                None => own.held_cv = Held::new(steps, StoredValues::default),
            }
        }
        for (layout, place) in part.audio_outputs().zip(0..) {
            let steps = steps_for(reach.at(Kept::Sound(output(place))), step);
            own.audio.push(Past::new(steps, || taken(layout)));
        }
        for given in part.description.outputs() {
            match given.signal {
                Signal::Audio => {}
                Signal::Cv(_) => {
                    let reach = reach.at(Kept::Cv(output(own.cv.len())));
                    own.cv.push(Past::new(steps_for(reach, step), || S::ZERO));
                }
                Signal::Notes => {
                    let reach = reach.at(Kept::Notes(output(own.notes.len())));
                    let most = events_for(session.note_events(), reach, step);
                    // Others look back in the control step in which something is kept.
                    own.notes.push(NotePast::new(most, reach + step));
                }
            }
        }
        own
    }

    /// How many bytes it takes to keep all that.
    fn bytes(&self) -> usize {
        let audio = self.audio.iter();
        let audio = audio.map(|past| past.bytes(past.first().map_or(0, Taken::bytes)));
        let held = self.held_sound.first().map_or(0, Taken::bytes);
        audio
            .chain(self.cv.iter().map(|past| past.bytes(0)))
            .chain(self.notes.iter().map(NotePast::bytes))
            .chain([self.held_sound.bytes(held), self.held_cv.bytes(0)])
            .sum()
    }

    /// The most control steps for which it keeps anything.
    pub(crate) fn steps(&self) -> u64 {
        let audio = self.audio.iter().map(Past::steps);
        let steps = audio.chain(self.cv.iter().map(Past::steps));
        steps.max().unwrap_or(0)
    }

    /// Takes the place of another one, before the control step with this number. Says from which one on
    /// nobody needs what that holds for loop delays.
    fn take_place(&mut self, there: &mut Self, number: u64) -> u64 {
        if there.is_empty() {
            std::mem::swap(self, there);
            return number;
        }
        for (own, there) in self.audio.iter_mut().zip(&mut there.audio) {
            own.take_place(there);
        }
        for (own, there) in self.cv.iter_mut().zip(&mut there.cv) {
            own.take_place(there);
        }
        for (own, there) in self.notes.iter_mut().zip(&mut there.notes) {
            own.take_place(there);
        }
        let sound = self.held_sound.take_place(&mut there.held_sound, number);
        let cv = self.held_cv.take_place(&mut there.held_cv, number);
        sound.max(cv)
    }

    fn release(&mut self, into: &mut Self, number: u64) {
        self.held_sound.release(&mut into.held_sound, number);
        self.held_cv.release(&mut into.held_cv, number);
        for (own, into) in self.audio.iter_mut().zip(&mut into.audio) {
            own.release(into);
        }
        for (own, into) in self.cv.iter_mut().zip(&mut into.cv) {
            own.release(into);
        }
    }
}

/// What the audio side does with it. Nothing here allocates or frees.
impl<S: Sample> Pasts<S> {
    /// Takes away what was there before, if it can go in the control step with this number.
    pub(crate) fn release(&mut self, schedule: &mut Schedule<S>, number: u64) -> bool {
        if number < self.until {
            return false;
        }
        self.first.release(schedule, number);
        self.rest.release(schedule, number);
        true
    }
}

/// Places that the audio side takes in as soon as an edit arrives, long before it needs them.
pub(crate) struct Growth<S> {
    pub(crate) nodes: Vec<Segment<Running<S>>>,
    pub(crate) outputs: Vec<Segment<Outputs<S>>>,
    pub(crate) pasts: Vec<Segment<NodePast<S>>>,
    pub(crate) values: Vec<Segment<Playing>>,
    /// Longer lists for the values that move, for those that wait for another tempo and for those that
    /// are kept.
    pub(crate) waiting: Option<[Vec<Slot>; 3]>,
    pub(crate) hands: Option<Hands<S>>,
}

/// Everything that an edit brings to the audio side. It comes back with what was there before.
pub(crate) struct Transition<S> {
    pub(crate) number: EditNumber,
    /// The first sample for which it holds. That is earlier than the one at which it applies if it is late.
    pub(crate) since: u64,
    /// The sample at which it is to apply, as the control side has planned.
    pub(crate) sample: u64,
    /// The sample at which it does. If it came too late, that is a later one.
    pub(crate) moment: u64,
    /// How many messages and edits were sent before it, which the audio side counts.
    pub(crate) order: u64,
    /// Whether its plans leave out what other edits have brought and should be gone by then. So that
    /// this is so, it applies later by at least as much as they do.
    pub(crate) relies: bool,
    /// The first of all edits that apply at that moment, which can be this one.
    pub(crate) applies_with: EditNumber,
    /// How many samples later its fades are over.
    pub(crate) length: u64,
    pub(crate) growth: Growth<S>,
    /// Adds what the edit brings to what is there. Its nodes come before the rest.
    pub(crate) first: Exchange<S>,
    /// The turns of these nodes in its plan.
    pub(crate) turns: Vec<Turn>,
    pub(crate) book: Book,
    pub(crate) buffers: Vec<AudioBuffer<S>>,
    /// The values of old nodes and those of new ones under the same ids that go on from there. In the
    /// order of the old ones.
    pub(crate) kept: Vec<(Slot, Slot)>,
    /// Parameters and gains that it moves, in their order. `None` once something else counts instead.
    pub(crate) moved: Vec<(Slot, Option<CheckedValue>)>,
    /// The new nodes that go on from others.
    pub(crate) heirs: Vec<Heir>,
    /// Without it, the edit has come back before its memory.
    pub(crate) pasts: Option<Box<Pasts<S>>>,
    /// Takes away what has faded out.
    pub(crate) after: Exchange<S>,
}

/// What a transition is made of, besides the parts.
pub(crate) struct Ingredients<'a, S> {
    pub(crate) session: &'a Session,
    pub(crate) checked: &'a Checked,
    /// The first sample for which the edit holds.
    pub(crate) since: u64,
    /// Any one, as the audio side knows which.
    pub(crate) transport: Transport,
    /// The nodes that were made for this edit.
    pub(crate) made: BTreeMap<NodeId, Box<dyn AnyNode<S>>>,
    /// The size of longer lists, if the audio side needs them.
    pub(crate) hands: Option<HandSize>,
}

impl<S: Sample> Transition<S> {
    pub(crate) fn new(
        from: &Parts,
        edited: Edited,
        rooms: &mut Rooms,
        mut ingredients: Ingredients<'_, S>,
    ) -> (Self, Parts) {
        let session = ingredients.session;
        let mut to = edited.parts;
        let mut pool = Pool::new(session);
        let (fade, step) = (edited.fade, step_of(session));
        let start = fade.sample - fade.sample % step;
        let (mut order, relies) = to.arrange(start, session);
        let plan = Plan::new(&to.all, &order, &mut pool);
        let mut first = Exchange::between(from, &to, plan, &mut pool);
        // The audio side can have finished these fades by then, which the plan does not know.
        for (slot, part) in to.all.iter() {
            let before = from.all.get(slot);
            if before.is_some_and(|before| before.links == part.links) && part.is_fading() {
                first.wiring.push((slot, Wiring::new(part, &mut pool)));
            }
        }
        for &(place, slot) in &edited.fresh {
            first
                .places
                .add_node(slot, &to, &mut ingredients, place, &mut pool);
        }
        let slots: BTreeSet<_> = edited.fresh.iter().map(|(_, slot)| *slot).collect();
        let turns = first.plan.nodes().copied();
        let turns = turns.filter(|turn| slots.contains(&turn.node)).collect();
        let first_pasts = Memories::between(&edited.before, (&to, &to.reach), session);
        for &(place, slot) in &edited.gains {
            let edge = &ingredients.checked.edges[place];
            let description = describe_gain(edge.gain_unit);
            let description = description.get(GAIN).expect("it is the only one");
            let gain = LiveValue::waiting(description, edge.gain);
            first.places.gains.push((slot, Playing::new(gain, false)));
        }
        let settled = to.settled(|_| true);
        to.rest = Reach::of(&settled.all);
        if to.all.iter().any(|(_, part)| part.storing.is_some()) {
            // Loops can be shorter while old edges are there.
            let own = settled.all.arranged(step);
            order = own.expect("the graph was checked");
        } else {
            order.retain(|own| own.all(&|slot| settled.all.get(*slot).is_some()));
        }
        let plan = Plan::new(&settled.all, &order, &mut pool);
        let after = Exchange::between(&to, &settled, plan, &mut pool);
        let before = std::slice::from_ref(&to.reach);
        let rest = Memories::between(before, (&settled, &to.rest), session);
        let mut kept = edited.kept;
        kept.sort_unstable();
        let moved = edited.moved.into_iter();
        let mut moved: Vec<_> = moved.map(|(slot, value)| (slot, Some(value))).collect();
        moved.sort_unstable_by_key(|(slot, _)| *slot);
        let transition = Self {
            number: fade.edit,
            since: ingredients.since,
            sample: fade.sample,
            moment: 0,
            order: 0,
            relies,
            applies_with: fade.edit,
            length: edited.fades.end,
            growth: Growth::new(rooms, ingredients.hands, session, ingredients.transport),
            first,
            turns,
            book: Book::new(&to),
            buffers: pool.buffers,
            kept,
            moved,
            heirs: edited.heirs,
            pasts: Some(Box::new(Pasts {
                edit: fade.edit,
                bytes: first_pasts.bytes() + rest.bytes(),
                first: first_pasts,
                rest,
                until: 0,
            })),
            after,
        };
        (transition, to)
    }
}

/// What the audio side does with it. Nothing here allocates or frees.
impl<S: Sample> Transition<S> {
    /// When it applies, compared with messages.
    pub(crate) const fn rank(&self) -> Rank {
        Rank {
            sample: self.moment,
            order: self.order,
        }
    }

    /// Leaves a value as it is that it was to move. Gives the place where the value is after it.
    pub(crate) fn leave(&mut self, place: Slot) -> Slot {
        let kept = self.kept.binary_search_by_key(&place, |(from, _)| *from);
        let place = kept.map_or(place, |kept| self.kept[kept].1);
        if let Ok(moved) = self.moved.binary_search_by_key(&place, |(own, _)| *own) {
            self.moved[moved].1 = None;
        }
        place
    }

    /// Takes in the places that it brings.
    pub(crate) fn arrive(&mut self, schedule: &mut Schedule<S>, hands: &mut Hands<S>) {
        let (growth, memory) = (&mut self.growth, &mut schedule.memory);
        schedule.nodes.grow(&mut growth.nodes);
        memory.values.all.grow(&mut growth.values);
        memory.outputs.grow(&mut growth.outputs);
        memory.pasts.grow(&mut growth.pasts);
        if let Some(longer) = &mut growth.waiting {
            let LiveValues {
                moving,
                in_music,
                kept,
                ..
            } = &mut memory.values;
            let own = [moving, in_music, kept];
            for (longer, own) in longer.iter_mut().zip(own) {
                longer.extend_from_slice(own);
                std::mem::swap(longer, own);
            }
        }
        if let Some(own) = &mut growth.hands {
            own.take_over(hands);
            std::mem::swap(own, hands);
        }
    }

    /// Puts what it brings in its places, at the beginning of the control step with this number and at
    /// this time. Nothing of it is heard before this edit applies at a sample.
    pub(crate) fn join(
        &mut self,
        schedule: &mut Schedule<S>,
        moment: u64,
        (number, begin): (u64, Flicks),
        transport: &Transport,
    ) {
        self.moment = moment;
        self.first.places.exchange(schedule);
        let values = &mut schedule.memory.values;
        for (slot, _) in &self.first.places.values {
            // Some places are only made empty, which this leaves as they are.
            values.all[*slot].value.start(begin, transport, None);
        }
        let last = begin.sample(transport.rate()).saturating_sub(1);
        let last = Flicks::from_sample(last, transport.rate());
        for &(from, to) in &self.kept {
            values.with(to, from, |value, old| value.go_on_from(old));
            values.go_along(to, from, last);
        }
        if let Some(pasts) = &mut self.pasts {
            pasts.until = pasts.first.join(schedule, (number - 1, last), transport);
        }
    }

    /// Leads to what it has brought, in a control step that ends at this time.
    pub(crate) fn apply(&mut self, schedule: &mut Schedule<S>, end: Flicks) {
        let fades = &schedule.memory.fades;
        let applies_with = |edit, before| {
            if edit == self.number {
                self.applies_with <= before
            } else {
                fades.applies_with(edit, before)
            }
        };
        for (_, wiring) in &mut self.first.wiring {
            wiring.settle_entrances(applies_with);
            wiring.settle_ends(|coming| match coming {
                Some(coming) if coming.fade.edit == self.number => self.moment + coming.delay,
                coming => fades.first(coming),
            });
        }
        self.first.exchange(schedule);
        for turn in &self.turns {
            schedule.rewire(turn.node, |_| {});
            // It has run in the control step before this one already, outside the plan. If it is to rest, it
            // first has to keep silence over what it gave there.
            let Schedule { plan, memory, .. } = schedule;
            let steps = memory.pasts[turn.node].steps();
            plan.hold(turn.node, (plan.awake.now() + steps).saturating_sub(1));
        }
        std::mem::swap(&mut schedule.book, &mut self.book);
        let memory = &mut schedule.memory;
        std::mem::swap(&mut memory.buffers, &mut self.buffers);
        for &(from, to) in &self.kept {
            let take_base = |value: &mut LiveValue, old: &mut LiveValue| value.take_base(old, end);
            memory.values.with(to, from, take_base);
            memory.values.begin_moving(to);
        }
    }

    /// Takes away what has faded out by the control step with this number, if no other edit has applied
    /// since.
    pub(crate) fn finish(&mut self, schedule: &mut Schedule<S>, number: u64) {
        self.after.places.exchange(schedule);
        self.after.exchange(schedule);
        if let Some(pasts) = &mut self.pasts {
            pasts.until = pasts.rest.take_places(schedule, number).max(pasts.until);
        }
    }
}

impl<S: Sample> Growth<S> {
    fn new(
        rooms: &mut Rooms,
        hands: Option<HandSize>,
        session: &Session,
        transport: Transport,
    ) -> Self {
        let (nodes, values) = (rooms.nodes.grown(), rooms.values.grown());
        // Room for every value, as each can begin to move, or to wait.
        let list = || Vec::with_capacity(rooms.values.total());
        let waiting = (!values.is_empty()).then(|| [list(), list(), list()]);
        Self {
            nodes: segments(&nodes),
            outputs: segments(&nodes),
            pasts: segments(&nodes),
            values: segments(&values),
            waiting,
            hands: hands.map(|size| Hands::new(size, session, transport)),
        }
    }
}

/// Segments of these sizes, with nothing in their places.
fn segments<T: Default>(sizes: &[u32]) -> Vec<Segment<T>> {
    sizes.iter().map(|size| Segment::new(*size)).collect()
}

fn running<S: Sample>(part: &Part, role: Role<S>, pool: &mut Pool<'_, S>) -> Running<S> {
    let parameters = part.description.parameters().all_places();
    let places = part.names.iter().zip(part.parameters.iter());
    let timed = parameters.zip(places).filter(|((parameter, _), _)| {
        matches!(parameter.kind(), Kind::Time { .. } | Kind::Rate { .. })
    });
    let timed = timed.map(|(_, (name, slot))| Timed {
        slot,
        number: ParameterNumber(name.name),
        held: None,
    });
    Running {
        id: part.id,
        role,
        wiring: Wiring::new(part, pool),
        hears_notes: part.description.hears_notes(),
        parameters: part.parameters,
        latency: part.description.latency() as u64,
        names: Arc::clone(&part.names),
        is_new: true,
        heard_until: 0,
        timed: timed.collect(),
        ..Running::default()
    }
}

impl<S: Sample> Exchange<S> {
    fn exchange(&mut self, schedule: &mut Schedule<S>) {
        std::mem::swap(&mut schedule.plan, &mut self.plan);
        let pasts = &schedule.memory.pasts;
        schedule.plan.go_on_from(&self.plan, pasts);
        for (slot, wiring) in &mut self.wiring {
            // If the one for whom this is has faded out, it goes into an empty place.
            schedule.rewire(*slot, |node| {
                std::mem::swap(&mut node.wiring, wiring);
                node.wiring.go_on_from(wiring);
            });
            let (node, memory) = (&schedule.nodes[*slot], &mut schedule.memory);
            // First those that CV has left, as some of them can be among the others.
            for slot in wiring.steers(node.parameters) {
                memory.values.all[slot].is_steered = false;
                memory.values.begin_moving(slot);
            }
            for slot in node.wiring.steers(node.parameters) {
                memory.values.all[slot].is_steered = true;
            }
        }
    }
}

impl<S: Sample> Filling<S> {
    fn exchange(&mut self, schedule: &mut Schedule<S>) {
        let memory = &mut schedule.memory;
        schedule.nodes.exchange(&mut self.nodes);
        for (slot, _) in &self.nodes {
            // What it keeps comes with the memory of the edit.
            memory.pasts.hand_to(*slot);
        }
        memory.values.exchange(&mut self.values);
        memory.values.exchange(&mut self.gains);
        memory.outputs.exchange(&mut self.outputs);
        memory.pasts.exchange(&mut self.pasts);
    }

    /// Adds a node of the graph that is not there yet.
    fn add_node(
        &mut self,
        slot: Slot,
        parts: &Parts,
        ingredients: &mut Ingredients<'_, S>,
        place: usize,
        pool: &mut Pool<'_, S>,
    ) {
        let (session, node) = (ingredients.session, &ingredients.checked.nodes[place]);
        let part = &parts.all[slot];
        let role = match node.kind {
            PartKind::Source => {
                let layout = part.audio_outputs().next().expect("it brings sound");
                Role::Source(Gathered::new(layout, session))
            }
            PartKind::Sink => Role::Sink,
            PartKind::Giver => Role::Giver,
            PartKind::Storer => {
                let storing = part.storing.expect("it stores for its other half");
                let coming = part.lags.last().and_then(|lag| lag.coming);
                Role::Storer(Storer {
                    storing,
                    coming,
                    number: part.serial,
                })
            }
            PartKind::Node => {
                let made = ingredients.made.remove(&node.id);
                Role::Node(made.expect("it was made before"))
            }
        };
        let parameters = node.description.parameters();
        let places = part.parameters.iter().enumerate();
        for ((description, place), (index, own)) in parameters.all_places().zip(places) {
            let name = description.name();
            let value = node.values.by_name(name, place);
            let value = value.and_then(|value| parameters.check(name, place, value).ok());
            let value = value.expect("the first values are complete, and were checked");
            let is_steered = part.lag > 0 || part.present(LinkPlace::Parameter(index)).is_some();
            let value = Playing {
                owner: Some(slot),
                ..Playing::new(LiveValue::waiting(description, value), is_steered)
            };
            self.values.push((own, value));
        }
        let outputs = Outputs::new(part, session);
        self.outputs.push((slot, outputs));
        self.nodes.push((slot, running(part, role, pool)));
    }

    /// Says what has come back.
    fn returned(self, returned: &mut Returned) {
        for (slot, node) in self.nodes {
            if let Role::Vacant = node.role {
                continue;
            }
            returned.emptied.nodes.push(slot);
            returned.emptied.values.push(node.parameters);
            returned.add_untold(node);
        }
        for (slot, gain) in &self.gains {
            if gain.is_there {
                returned.emptied.values.push((*slot).into());
            }
        }
        let values = self.gains.iter().chain(&self.values);
        returned.curves += values.filter(|(_, value)| value.value.has_curve()).count();
    }
}

/// What the control side learns from a transition that has come back.
#[derive(Debug, Default)]
pub(crate) struct Returned {
    /// The places of nodes and gains that are no longer on the audio side.
    pub(crate) emptied: Emptied,
    /// Curves that were still in progress.
    pub(crate) curves: usize,
    /// What nodes had no room to tell.
    pub(crate) conditions: Vec<Condition>,
}

impl Returned {
    /// Frees all that a transition has brought back.
    pub(crate) fn from<S: Sample>(transition: Transition<S>) -> Self {
        let mut returned = Self::default();
        transition.first.places.returned(&mut returned);
        transition.after.places.returned(&mut returned);
        returned
    }

    /// What a node has not told the application yet. Its faults are over in any case.
    fn add_untold<S>(&mut self, running: Running<S>) {
        let node = running.id;
        if running.dropped > 0 {
            let count = running.dropped;
            self.conditions
                .push(Condition::NotesDropped { node, count });
        }
        if running.misplaced > 0 {
            let count = running.misplaced;
            self.conditions
                .push(Condition::NotesMisplaced { node, count });
        }
        let mut add = |fault: Option<Fault>, condition: &dyn Fn(Phase) -> Condition| {
            let Some(fault) = fault else { return };
            let begins = (!fault.is_told).then_some(Phase::Begins);
            let phases = begins.into_iter().chain([Phase::Ends]);
            self.conditions.extend(phases.map(condition));
        };
        add(running.fault, &|phase| Condition::NotANumber {
            node,
            phase,
        });
        for timed in running.timed {
            let parameter = timed.number;
            add(timed.held, &|phase| Condition::Held {
                node,
                parameter,
                phase,
            });
        }
        if let Role::Source(Gathered { missing, .. }) = running.role {
            if missing > 0 {
                self.conditions.push(Condition::SourceTooShort {
                    source: node,
                    samples: missing,
                });
            }
        }
    }
}

//! What the audio side exchanges for an edit, and which plans follow each other until its fades are
//! over.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::condition::{Condition, ParameterNumber, Phase};
use crate::crossing::{Edited, Heir, step_of};
use crate::edit::{Checked, EditNumber};
use crate::fade::length;
use crate::graph::NodeId;
use crate::live::{LiveValue, Stand};
use crate::node::{AnyNode, Session, Signal};
use crate::parameter::Kind;
use crate::parts::{Coming, Kept, LinkPlace, Part, PartKind, Parts, Reach, Rooms};
use crate::past::{NotePast, Past, Taken, events_for, steps_for};
use crate::schedule::{
    Book, BySlot, Fault, GAIN, Gathered, HandSize, Hands, LiveValues, NodePast, Output, Outputs,
    Plan, Playing, Pool, Role, Running, Schedule, Slot, Timed, Turn, Wiring, describe_gain,
    on_loops, order,
};
use crate::{AudioBuffer, Flicks, Sample, Transport};

/// In which order everything is computed from an edit on.
#[derive(Debug, Default)]
struct Plans {
    first: Plan,
    /// Those that take the place of the first one, each with what begins in its first control step.
    next: Vec<(Coming, Plan)>,
    /// The order in which the nodes run in the last one.
    order: Vec<Slot>,
    /// Whether they [rely](Transition::relies) on what other edits have brought being gone.
    relies: bool,
}

impl Parts {
    /// The plans of an edit that begins in this control step.
    fn plans<S: Sample>(&mut self, step: Range<u64>, length: u64, pool: &mut Pool<'_, S>) -> Plans {
        let mut plans = Plans::default();
        let order = self.all.order().or_else(|_| {
            // Edges form loops, but not at the same time.
            plans.relies = true;
            self.cut_silent(step.start, length);
            self.all.order()
        });
        if let Ok(order) = order {
            plans.first = Plan::new(&self.all, &order, pool);
            plans.order = order;
            return plans;
        }
        // All that begins and ends on these loops does so with one edit.
        let samples = step.end - step.start;
        let edges: Vec<_> = self.all.edges().collect();
        let loops = on_loops(&self.all.numbers(), &edges);
        let boundaries = self.all.boundaries(&step, &loops);
        let starts = boundaries.iter().map(|coming| coming.begin());
        let starts = starts.map(|begin| begin - begin % samples);
        let starts: Vec<_> = [step.start].into_iter().chain(starts).collect();
        let ends = starts[1..].iter().copied().chain([u64::MAX]);
        let mut all = starts.iter().zip(ends).map(|(&start, end)| {
            let all = self.all.during(&(start..end), length, &loops);
            plans.order = all.order().expect("new edges wait for old ones on a loop");
            Plan::new(&all, &plans.order, pool)
        });
        plans.first = all.next().expect("there is one more than boundaries");
        plans.next = boundaries.into_iter().zip(all).collect();
        plans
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
    fn edges(&self) -> impl Iterator<Item = (Slot, Slot)> {
        self.iter().flat_map(|(reader, part)| {
            let layers = part.links.iter().flat_map(|link| &link.layers);
            let ways = layers.filter_map(|layer| layer.way.as_ref());
            ways.map(move |way| (way.from.node, reader))
        })
    }

    /// The nodes in an order in which they can run.
    ///
    /// # Errors
    ///
    /// If edges form loops, which old and new ones can do together.
    fn order(&self) -> Result<Vec<Slot>, Vec<Vec<usize>>> {
        let slots: Vec<_> = self.iter().map(|(slot, _)| slot).collect();
        let places: BySlot<usize> = slots.iter().copied().zip(0..).collect();
        let edges = self.edges().map(|(from, to)| (places[from], places[to]));
        let order = order(slots.len(), edges)?;
        Ok(order.into_iter().map(|place| slots[place]).collect())
    }

    /// What begins on loops after this control step, in the order of time. Of several in one control
    /// step, only one is there.
    fn boundaries(&self, step: &Range<u64>, loops: &BySlot<usize>) -> Vec<Coming> {
        let mut comings = BTreeMap::new();
        for (reader, part) in self.iter() {
            let Some(own) = loops.get(reader) else {
                continue;
            };
            let layers = part.links.iter().flat_map(|link| {
                let layers = link.layers.iter();
                layers.map(|layer| (layer, link.needs_from(layer)))
            });
            for (layer, begin) in layers {
                let (Some(way), Some(coming)) = (&layer.way, layer.coming) else {
                    continue;
                };
                if begin >= step.end && loops.get(way.from.node) == Some(own) {
                    comings.insert(begin / (step.end - step.start), coming);
                }
            }
        }
        comings.into_values().collect()
    }

    /// The parts without the edges on loops that cannot be heard in any of these samples. How far
    /// others are by then is not known.
    fn during(&self, samples: &Range<u64>, length: u64, loops: &BySlot<usize>) -> Self {
        let mut parts = self.clone();
        for (slot, part) in self.iter().filter(|(_, part)| part.is_fading()) {
            let mut view = Part::clone(part);
            for (link, own) in part.links.iter().zip(&mut view.links) {
                let length = if link.is_for_notes() { 0 } else { length };
                for ((layer, span), own) in link.spans().zip(own.layers.iter_mut().rev()) {
                    let from = own.way.as_ref().and_then(|way| loops.get(way.from.node));
                    if from.is_none() || from != loops.get(slot) {
                        continue;
                    }
                    // In the control step in which another one takes its place both are needed.
                    let is_over = span.end.saturating_add(length) <= samples.start;
                    if span.is_empty() || is_over || link.needs_from(layer) >= samples.end {
                        own.way = None;
                    }
                }
            }
            parts.insert(slot, Arc::new(view));
        }
        parts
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

    /// Takes its places. Those of nodes and values that are gone by now stay empty for the next ones: an
    /// edit can come before the control side knows of that.
    fn take_places(&mut self, schedule: &mut Schedule<S>) {
        let Schedule { nodes, memory, .. } = schedule;
        for (slot, past) in &mut self.nodes {
            let node = &mut nodes[*slot];
            if let Role::Vacant = node.role {
                continue;
            }
            let there = &mut memory.pasts[*slot];
            past.take_place(there);
            node.keeps_past = !there.is_empty();
        }
        for (slot, past) in &mut self.values {
            let playing = &mut memory.values.all[*slot];
            if !playing.is_there {
                continue;
            }
            past.take_place(&mut playing.past);
            memory.values.wake(*slot);
        }
    }

    /// Takes away what was in its places before, if nobody looks back to it any more.
    fn release(&mut self, schedule: &mut Schedule<S>) {
        let memory = &mut schedule.memory;
        for (slot, past) in &mut self.nodes {
            memory.pasts[*slot].release(past);
        }
        for (slot, past) in &mut self.values {
            memory.values.all[*slot].past.release(past);
        }
    }

    /// The same for an edit that comes. Of what nobody has kept, the last value before it is known: that
    /// at the end of the control step with this number, whose last sample has this time.
    fn join(
        &mut self,
        schedule: &mut Schedule<S>,
        (last, end): (u64, Flicks),
        transport: &Transport,
    ) {
        self.take_places(schedule);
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
    }
}

impl<S: Sample> NodePast<S> {
    /// Memory for all outputs of a node to which somebody looks back.
    fn new(slot: Slot, part: &Part, reach: &Reach, session: &Session) -> Self {
        let step = step_of(session);
        let output = |place| Output { node: slot, place };
        let mut own = Self::default();
        for (layout, place) in part.audio_outputs().zip(0..) {
            let steps = steps_for(reach.at(Kept::Sound(output(place))), step);
            let empty = || Taken {
                sound: AudioBuffer::new(layout.channels().len(), session.step().samples()),
                is_silent: true,
            };
            own.audio.push(Past::new(steps, empty));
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

    /// The most control steps for which it keeps anything.
    fn steps(&self) -> u64 {
        let audio = self.audio.iter().map(Past::steps);
        let steps = audio.chain(self.cv.iter().map(Past::steps));
        steps.max().unwrap_or(0)
    }

    fn take_place(&mut self, there: &mut Self) {
        if there.is_empty() {
            std::mem::swap(self, there);
            return;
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
    }

    fn release(&mut self, into: &mut Self) {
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
        self.first.release(schedule);
        self.rest.release(schedule);
        true
    }
}

/// Places that the audio side takes in as soon as an edit arrives, long before it needs them.
pub(crate) struct Growth<S> {
    pub(crate) nodes: Vec<Vec<Running<S>>>,
    pub(crate) outputs: Vec<Vec<Outputs<S>>>,
    pub(crate) pasts: Vec<Vec<NodePast<S>>>,
    pub(crate) values: Vec<Vec<Playing>>,
    /// Longer lists for the values that move, for those that wait for another tempo and for those that
    /// are kept.
    pub(crate) waiting: Option<[Vec<Slot>; 3]>,
    pub(crate) hands: Option<Hands<S>>,
}

/// Everything that an edit brings to the audio side. It comes back with what was there before.
pub(crate) struct Transition<S> {
    pub(crate) number: EditNumber,
    /// The sample at which it is to apply, as the control side has planned.
    pub(crate) sample: u64,
    /// The sample at which it does. If it came too late, that is a later one.
    pub(crate) moment: u64,
    /// Whether its plans leave out what other edits have brought and should be gone by then. So that
    /// this is so, it applies later by at least as much as they do.
    pub(crate) relies: bool,
    /// Whether another edit was to apply at the same sample and has done so before this one.
    pub(crate) is_behind: bool,
    /// How many samples later its fades are over.
    pub(crate) length: u64,
    pub(crate) growth: Growth<S>,
    /// Adds what the edit brings to what is there. Its nodes come before the rest.
    pub(crate) first: Exchange<S>,
    /// The turns of these nodes in the first plan.
    pub(crate) turns: Vec<Turn>,
    /// The plans that take the place of the first one, each as soon as something begins.
    pub(crate) plans: Vec<(Coming, Plan)>,
    pub(crate) next_plan: usize,
    pub(crate) book: Book,
    /// For all plans.
    pub(crate) buffers: Vec<AudioBuffer<S>>,
    /// The values of old nodes and those of new ones under the same ids that go on from there.
    pub(crate) kept: Vec<(Slot, Slot)>,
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
        let Plans {
            first,
            next: plans,
            mut order,
            relies,
        } = to.plans(start..start + step, length(session), &mut pool);
        let mut first = Exchange::between(from, &to, first, &mut pool);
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
        let turns = first.plan.turns.iter().copied();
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
        order.retain(|slot| settled.all.get(*slot).is_some());
        let plan = Plan::new(&settled.all, &order, &mut pool);
        let after = Exchange::between(&to, &settled, plan, &mut pool);
        let before = std::slice::from_ref(&to.reach);
        let rest = Memories::between(before, (&settled, &to.rest), session);
        let transition = Self {
            number: fade.edit,
            sample: fade.sample,
            moment: 0,
            relies,
            is_behind: false,
            length: edited.fades.end,
            growth: Growth::new(rooms, ingredients.hands, session, ingredients.transport),
            first,
            turns,
            plans,
            next_plan: 0,
            book: Book::new(&to),
            buffers: pool.buffers,
            kept: edited.kept,
            heirs: edited.heirs,
            pasts: Some(Box::new(Pasts {
                edit: fade.edit,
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
            pasts.first.join(schedule, (number - 1, last), transport);
            pasts.until = number + pasts.first.steps;
        }
    }

    /// Leads to what it has brought, in a control step that ends at this time.
    pub(crate) fn apply(&mut self, schedule: &mut Schedule<S>, end: Flicks) {
        self.first.exchange(schedule);
        for turn in &self.turns {
            schedule.nodes[turn.node].waits = false;
        }
        std::mem::swap(&mut schedule.book, &mut self.book);
        let memory = &mut schedule.memory;
        std::mem::swap(&mut memory.buffers, &mut self.buffers);
        for &(from, to) in &self.kept {
            let take_base = |value: &mut LiveValue, old: &mut LiveValue| value.take_base(old, end);
            memory.values.with(to, from, take_base);
            memory.values.wake(to);
        }
    }

    /// Takes away what has faded out by the control step with this number, if no other edit has applied
    /// since.
    pub(crate) fn finish(&mut self, schedule: &mut Schedule<S>, number: u64) {
        self.after.places.exchange(schedule);
        self.after.exchange(schedule);
        if let Some(pasts) = &mut self.pasts {
            pasts.rest.take_places(schedule);
            pasts.until = pasts.until.max(number + pasts.rest.steps);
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
fn segments<T: Default>(sizes: &[u32]) -> Vec<Vec<T>> {
    let segment = |&size| (0..size).map(|_| T::default()).collect();
    sizes.iter().map(segment).collect()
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
        waits: true,
        heard_until: 0,
        timed: timed.collect(),
        ..Running::default()
    }
}

impl<S: Sample> Exchange<S> {
    fn exchange(&mut self, schedule: &mut Schedule<S>) {
        std::mem::swap(&mut schedule.plan, &mut self.plan);
        let memory = &mut schedule.memory;
        for (slot, wiring) in &mut self.wiring {
            let node = &mut schedule.nodes[*slot];
            if node.waits {
                // It has come with a later edit, and the one for whom this is has faded out.
                continue;
            }
            std::mem::swap(&mut node.wiring, wiring);
            // First those that CV has left, as some of them can be among the others.
            for slot in wiring.steers(node.parameters) {
                memory.values.all[slot].is_steered = false;
                memory.values.wake(slot);
            }
            for slot in node.wiring.steers(node.parameters) {
                memory.values.all[slot].is_steered = true;
            }
            node.wiring.go_on_from(wiring);
        }
    }
}

impl<S: Sample> Filling<S> {
    fn exchange(&mut self, schedule: &mut Schedule<S>) {
        let memory = &mut schedule.memory;
        schedule.nodes.exchange(&mut self.nodes);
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

    /// Makes the places free of all that has come back, and says what that was.
    fn returned(self, rooms: &mut Rooms, returned: &mut Returned) {
        for (slot, node) in self.nodes {
            if let Role::Vacant = node.role {
                continue;
            }
            rooms.give(slot, &node);
            returned.nodes.push(slot);
            returned.parameters.extend(node.parameters.iter());
            returned.add_untold(node);
        }
        for (slot, gain) in &self.gains {
            if gain.is_there {
                rooms.values.give_one(*slot);
                returned.gains.push(*slot);
            }
        }
        let values = self.gains.iter().chain(&self.values);
        returned.curves += values.filter(|(_, value)| value.value.has_curve()).count();
    }
}

/// What the control side learns from a transition that has come back.
#[derive(Debug, Default)]
pub(crate) struct Returned {
    /// The places of nodes that are no longer on the audio side.
    pub(crate) nodes: Vec<Slot>,
    pub(crate) gains: Vec<Slot>,
    /// The places of the parameters of these nodes.
    pub(crate) parameters: Vec<Slot>,
    /// Curves that were still in progress.
    pub(crate) curves: usize,
    /// What nodes had no room to tell.
    pub(crate) conditions: Vec<Condition>,
}

impl Returned {
    /// Frees all that a transition has brought back.
    pub(crate) fn from<S: Sample>(transition: Transition<S>, rooms: &mut Rooms) -> Self {
        let mut returned = Self::default();
        transition.first.places.returned(rooms, &mut returned);
        transition.after.places.returned(rooms, &mut returned);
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

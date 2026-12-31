//! What the audio side has after an edit, as the control side keeps account of it.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::iter::repeat_n;
use std::sync::Arc;

use crate::Layout;
use crate::condition::ParameterNumber;
use crate::crossing::step_of;
use crate::edit::EditNumber;
use crate::exchange::Returned;
use crate::graph::{CvAction, EdgeId, NodeId};
use crate::node::{NodeDescription, NodeLayouts, Session};
use crate::parameter::Kind;
use crate::past::events_for;
use crate::schedule::{BySlot, Output, Room, Slot, Slots};
use crate::unit::Unit;

/// The fades of an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fade {
    pub(crate) edit: EditNumber,
    /// The first sample of the edit, as far as the control side can tell when it sends it.
    pub(crate) sample: u64,
}

/// By what a message finds a parameter. It is the same number for the same name, the same place and
/// the same kind of value, whatever node has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Name {
    pub(crate) name: u32,
    kind: u32,
}

/// The numbers for all names that nodes have had.
#[derive(Debug, Default)]
pub(crate) struct Names {
    numbers: BTreeMap<String, BTreeMap<u32, u32>>,
    count: u32,
    kinds: Vec<SameKind>,
}

/// What two parameters have in common if a value for one of them makes sense for the other.
#[derive(Debug, PartialEq)]
enum SameKind {
    Number(Unit),
    Time,
    Rate,
    Whole,
    Choice(Vec<String>),
    Switch,
}

impl Names {
    pub(crate) fn of(&mut self, description: &NodeDescription) -> Arc<[Name]> {
        let places = description.parameters().all_places();
        places
            .map(|(parameter, place)| self.add(parameter.name(), place, parameter.kind()))
            .collect()
    }

    fn add(&mut self, name: &str, place: u32, kind: &Kind) -> Name {
        let kind = match kind {
            Kind::Number(number) => SameKind::Number(number.unit),
            Kind::Time { .. } => SameKind::Time,
            Kind::Rate { .. } => SameKind::Rate,
            Kind::Whole { .. } => SameKind::Whole,
            Kind::Choice { names } => SameKind::Choice(names.clone()),
            // No parameter is data.
            Kind::Switch | Kind::Data(_) | Kind::Layout => SameKind::Switch,
        };
        let known = self.kinds.iter().position(|known| *known == kind);
        let kind = known.unwrap_or_else(|| {
            self.kinds.push(kind);
            self.kinds.len() - 1
        });
        if !self.numbers.contains_key(name) {
            self.numbers.insert(name.to_owned(), BTreeMap::new());
        }
        let places = self.numbers.get_mut(name).expect("it was added");
        let name = *places.entry(place).or_insert_with(|| {
            self.count += 1;
            self.count
        });
        Name {
            name,
            kind: u32::try_from(kind).expect("there are few kinds"),
        }
    }

    /// The number of a name. `None` if no node ever had it.
    pub(crate) fn find(&self, name: &str, place: u32) -> Option<u32> {
        self.numbers.get(name)?.get(&place).copied()
    }

    /// The name and the place that have this number. `None` if another core gave it.
    pub(crate) fn name_of(&self, number: ParameterNumber) -> Option<(&str, u32)> {
        self.numbers.iter().find_map(|(name, places)| {
            let (&place, _) = places.iter().find(|(_, own)| **own == number.0)?;
            Some((name.as_str(), place))
        })
    }
}

/// Which places are free, for everything that the audio side keeps in places.
#[derive(Debug, Default)]
pub(crate) struct Rooms {
    pub(crate) nodes: Room,
    pub(crate) values: Room,
    /// Places with nothing in them that edits can still name which are not over, but none after the one with
    /// this number.
    named: VecDeque<(EditNumber, Emptied)>,
}

/// Places in which nothing is any more.
#[derive(Debug, Default)]
#[must_use = "nobody gets a place again that is not freed"]
pub(crate) struct Emptied {
    pub(crate) nodes: Vec<Slot>,
    /// Those of the parameters of each node, and of each gain.
    pub(crate) values: Vec<Slots>,
}

impl Rooms {
    /// Makes room for all that comes with an edit.
    pub(crate) fn make<'a>(
        &mut self,
        nodes: impl Iterator<Item = &'a NodeDescription>,
        gains: usize,
    ) {
        let (mut count, mut values) = (0, gains);
        for node in nodes {
            count += 1;
            values += node.parameters().all_places().count();
        }
        self.nodes.make(count);
        self.values.make(values);
    }

    /// Places have become empty while this edit is the last one that was sent and not withdrawn. It and those
    /// before it were made when something was there, so they can still lead to it.
    pub(crate) fn hold(&mut self, emptied: Emptied, last: EditNumber) {
        self.named.push_back((last, emptied));
    }

    /// All edits before this one are over or were withdrawn, so nobody names what waits for them.
    pub(crate) fn free_before(&mut self, first: EditNumber) {
        while self.named.front().is_some_and(|(last, _)| *last < first) {
            let Some((_, emptied)) = self.named.pop_front() else {
                return;
            };
            self.free(emptied);
        }
    }

    /// Something else can come into these places, as nobody names them any more.
    pub(crate) fn free(&mut self, emptied: Emptied) {
        for slot in emptied.nodes {
            self.nodes.give(slot.into());
        }
        for slots in emptied.values {
            self.values.give(slots);
        }
    }
}

/// Everything that the audio side has after an edit, or after its fades: the nodes of the graph, and
/// those that fade out.
#[derive(Debug, Default, Clone)]
pub(crate) struct Parts {
    pub(crate) all: BySlot<Arc<Part>>,
    /// Those of the graph.
    pub(crate) nodes: BTreeMap<PartKey, Slot>,
    /// Those of the graph.
    pub(crate) edges: BTreeMap<EdgeId, Gain>,
    /// The gains of edges that are gone, for as long as somebody hears through them.
    pub(crate) old_gains: BTreeMap<Slot, EditNumber>,
    /// The first sample at which all fades are over, as far as the control side can tell.
    pub(crate) over: u64,
    /// How far anybody looks back until all fades are over. This never becomes less before that, as
    /// what an edit brings is there a control step before anything goes.
    pub(crate) reach: Reach,
    /// The same afterwards.
    pub(crate) rest: Reach,
    /// The last edit of all. With its fades, all others are over as well.
    pub(crate) last: Option<EditNumber>,
}

/// How many samples back somebody looks at each thing that is kept for that, in the order of these.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Reach(Vec<(Kept, u64)>);

/// Something that is kept for those who hear it later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kept {
    Sound(Output),
    Cv(Output),
    Notes(Output),
    /// What the half of a loop delay that is in this place still has to give.
    Held(Slot),
    /// A parameter or a gain.
    Value(Slot),
}

impl Reach {
    pub(crate) fn of(parts: &BySlot<Arc<Part>>) -> Self {
        // Each list is almost in order.
        let (mut of_nodes, mut of_edges, mut of_gains) = (Vec::new(), Vec::new(), Vec::new());
        let look = |all: &mut Vec<_>, at, delay| {
            if delay > 0 {
                all.push((at, delay));
            }
        };
        for (_, part) in parts.iter() {
            if let Some(storing) = part.storing {
                // So that a small change needs no other memory.
                let samples = storing.samples.checked_next_power_of_two();
                let samples = samples.unwrap_or(storing.samples);
                look(&mut of_edges, Kept::Held(storing.giver), samples);
            }
            for lag in part.lags.iter().filter(|lag| lag.samples > 0) {
                for parameter in part.parameters.iter() {
                    look(&mut of_nodes, Kept::Value(parameter), lag.samples);
                }
            }
            for link in &part.links {
                let place = match link.place {
                    LinkPlace::Audio { .. } => Kept::Sound,
                    LinkPlace::Cv { .. } | LinkPlace::Parameter(_) => Kept::Cv,
                    LinkPlace::Notes { .. } => Kept::Notes,
                };
                for way in link.layers.iter().filter_map(|layer| layer.way.as_ref()) {
                    look(&mut of_edges, place(way.from), way.delay);
                    look(&mut of_gains, Kept::Value(way.gain), way.lag);
                }
            }
        }
        of_edges.append(&mut of_nodes);
        of_edges.append(&mut of_gains);
        Self::furthest(of_edges)
    }

    /// The furthest that anybody looks back at each.
    fn furthest(mut all: Vec<(Kept, u64)>) -> Self {
        // This one is fast where long parts are in order.
        all.sort();
        all.dedup_by(|next, first| {
            let is_same = next.0 == first.0;
            if is_same {
                first.1 = next.1.max(first.1);
            }
            is_same
        });
        Self(all)
    }

    /// The further one of both, at each.
    fn or(&self, other: &Self) -> Self {
        Self::furthest(self.0.iter().chain(&other.0).copied().collect())
    }

    /// How far somebody looks back at something. 0 if nobody does.
    pub(crate) fn at(&self, place: Kept) -> u64 {
        let found = self.0.binary_search_by_key(&place, |(own, _)| *own);
        found.map_or(0, |found| self.0[found].1)
    }

    /// All that is different in another one.
    pub(crate) fn changes(&self, other: &Self) -> Vec<Kept> {
        // Both are in order. Most of what thousands of nodes keep is the same.
        let (mut own, mut others) = (&self.0[..], &other.0[..]);
        let mut changes = Vec::new();
        while let (Some(first), Some(second)) = (own.first(), others.first()) {
            if first != second {
                changes.push(first.0.min(second.0));
            }
            own = &own[usize::from(first.0 <= second.0)..];
            others = &others[usize::from(second.0 <= first.0)..];
        }
        changes.extend(own.iter().chain(others).map(|(place, _)| *place));
        changes
    }

    /// Forgets what others can come into the places of.
    fn forget(&mut self, gone: &Returned) {
        let values = gone.emptied.values.iter().flat_map(|slots| slots.iter());
        let values: BTreeSet<_> = values.collect();
        let nodes: BTreeSet<_> = gone.emptied.nodes.iter().collect();
        if !(values.is_empty() && nodes.is_empty()) {
            self.0.retain(|(place, _)| match place {
                Kept::Sound(output) | Kept::Cv(output) | Kept::Notes(output) => {
                    !nodes.contains(&output.node)
                }
                Kept::Held(node) => !nodes.contains(node),
                Kept::Value(value) => !values.contains(value),
            });
        }
    }
}

/// The gain of an edge. Another edge under the same id has another place.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gain {
    pub(crate) slot: Slot,
    pub(crate) unit: Unit,
}

/// One node on the audio side. Another one under the same id is another part.
#[derive(Debug, Clone)]
pub(crate) struct Part {
    pub(crate) id: NodeId,
    pub(crate) kind: PartKind,
    /// What comes later has a higher number.
    pub(crate) serial: u64,
    pub(crate) parameters: Slots,
    pub(crate) description: Arc<NodeDescription>,
    pub(crate) layouts: NodeLayouts,
    pub(crate) names: Arc<[Name]>,
    /// By how many samples it hears the music later, once the last edit has come through.
    pub(crate) lag: u64,
    /// The same with what was before it. Each takes the place of the one before it.
    pub(crate) lags: Vec<Lag>,
    /// In the order of their places.
    pub(crate) links: Vec<Link>,
    /// The edit that has taken it out of the graph. Once the fades of that one are over, which is when
    /// those of all earlier ones are, it is of no use any more.
    pub(crate) leaves: Option<EditNumber>,
    /// What it does if it is the half of a loop delay that stores. If that changes, another part takes
    /// its place.
    pub(crate) storing: Option<Storing>,
}

/// Where the half of a loop delay that stores leaves what it hears, and for how many samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Storing {
    /// The other half.
    pub(crate) giver: Slot,
    pub(crate) samples: u64,
}

/// Which node of a graph a part is. Both halves of a loop delay have its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PartKey {
    pub(crate) id: NodeId,
    /// Whether it is the half of a loop delay that stores.
    pub(crate) stores: bool,
}

impl PartKey {
    pub(crate) const fn new(id: NodeId, kind: PartKind) -> Self {
        let stores = matches!(kind, PartKind::Storer);
        Self { id, stores }
    }
}

impl From<NodeId> for PartKey {
    /// The one that has the parameters and gives something.
    fn from(id: NodeId) -> Self {
        Self { id, stores: false }
    }
}

/// By how many samples a node hears the music later, from some moment on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lag {
    pub(crate) samples: u64,
    /// How it takes the place of the one before it, or how a new node begins. `None` if it has done
    /// so.
    pub(crate) coming: Option<Coming>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PartKind {
    Source,
    Sink,
    /// The half of a loop delay that gives what was stored.
    Giver,
    /// The half of a loop delay that stores.
    Storer,
    Node,
}

/// Everything that leads to the same number of an input, or to a parameter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Link {
    pub(crate) place: LinkPlace,
    /// Each takes the place of the one before it. The last one is that of the graph.
    pub(crate) layers: Vec<Layer>,
}

/// Where an edge leads at its node. Inputs are counted among those that carry the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LinkPlace {
    Audio {
        input: usize,
        number: u32,
    },
    Cv {
        input: usize,
        number: u32,
    },
    Notes {
        input: usize,
        number: u32,
    },
    /// Counted among all places of all parameters.
    Parameter(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Layer {
    /// `None` if there is nothing from here on, or nothing to hear of an edge any more.
    pub(crate) way: Option<Way>,
    /// Which edge it is, also when nothing of it is to hear any more.
    pub(crate) edge: Option<EdgeKey>,
    /// How it takes the place of what was there. `None` if it has done so.
    pub(crate) coming: Option<Coming>,
}

/// How something takes the place of what was heard before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Coming {
    pub(crate) fade: Fade,
    /// How many samples after the edit it begins, which can be another number at each place.
    pub(crate) delay: u64,
    pub(crate) entrance: Entrance,
    /// Whether it only lets the end of what an earlier edit has taken away come forward, as its reader hears the
    /// music less late from this edit on. That end counts if it is not later, which only the audio side
    /// [knows](crate::schedule::Wiring::settle_ends).
    pub(crate) brings_forward: bool,
}

/// How sound or CV begins to be heard. Notes have no fades and always begin at their sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Entrance {
    /// It fades in, while what was there fades out.
    Fades,
    /// It is whole from its first sample on if its output was [silent](crate::schedule::AudioOut)
    /// before, as at the attack of an instrument. Otherwise it fades in.
    Begins,
    /// The same for a new effect that passes on what was there before it. If its reader has only just
    /// begun to hear that, it hears no more of it through the effect than without.
    PassesOn,
    /// It is whole from its first sample on, while what was there fades out.
    AtOnce,
    /// It has always been there for its reader, which is new as well.
    WasThere,
    /// Its reader has come with an earlier edit, this one. If both apply at the same moment, it has
    /// always been there as well. Otherwise the reader has heard something else before, and it fades in.
    /// Only the audio side [knows](crate::schedule::Wiring::settle_entrances).
    WithReader(EditNumber),
}

impl Entrance {
    /// How something enters that takes the place of `last`. Without that, it would enter like this.
    pub(crate) const fn after(self, last: Option<Coming>) -> Self {
        match last {
            Some(Coming {
                entrance: Self::WasThere,
                fade,
                ..
            }) => Self::WithReader(fade.edit),
            Some(Coming {
                entrance: Self::WithReader(edit),
                ..
            }) => Self::WithReader(edit),
            _ => self,
        }
    }
}

/// By what an edge is the same as another one, which can have another delay: its output and its gain.
pub(crate) type EdgeKey = (Output, Slot);

/// An edge, from the output of a part.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    pub(crate) from: Output,
    /// That of the output. `None` if it brings no sound.
    pub(crate) layout: Option<Layout>,
    pub(crate) gain: Slot,
    /// Counts only for a parameter.
    pub(crate) action: CvAction,
    /// How many samples it waits for others that arrive later.
    pub(crate) delay: u64,
    /// By how many samples its reader hears the music later. The gain moves with that.
    pub(crate) lag: u64,
}

impl Coming {
    /// Its first sample, as far as the control side can tell.
    pub(crate) const fn begin(self) -> u64 {
        self.fade.sample + self.delay
    }
}

impl Layer {
    /// Its first sample, as far as the control side can tell.
    pub(crate) fn begin(&self) -> u64 {
        self.coming.map_or(0, Coming::begin)
    }
}

impl Link {
    pub(crate) const fn is_for_notes(&self) -> bool {
        matches!(self.place, LinkPlace::Notes { .. })
    }

    /// The first sample from which on one of its layers has faded in, as far as the control side can tell.
    pub(crate) fn whole_from(&self, layer: &Layer, length: u64) -> u64 {
        // Notes do not fade.
        layer.begin() + if self.is_for_notes() { 0 } else { length }
    }

    /// The layers that count in this sample or later: the last one that is whole by then, and all that
    /// come after it.
    ///
    /// This also holds if the edits of these layers and that sample are all later than the control side
    /// can tell, as long as no edit is later by more than the sample.
    pub(crate) fn remaining(&self, sample: u64, length: u64) -> &[Layer] {
        let is_whole = |layer: &Layer| self.whole_from(layer, length) <= sample;
        let first = self.layers.iter().rposition(is_whole);
        &self.layers[first.unwrap_or(0)..]
    }

    /// Lets something take the place of what is there.
    pub(crate) fn push(&mut self, way: Option<Way>, coming: Coming) {
        self.layers.push(Layer {
            edge: way.as_ref().map(Way::key),
            way,
            coming: Some(coming),
        });
    }
}

impl Way {
    /// The same for all of its delays.
    fn key(&self) -> EdgeKey {
        (self.from, self.gain)
    }

    /// The layout of its sound.
    pub(crate) fn layout(&self) -> &Layout {
        self.layout.as_ref().expect("it brings sound")
    }
}

impl Part {
    pub(crate) const fn key(&self) -> PartKey {
        PartKey::new(self.id, self.kind)
    }

    /// The same as [that](crate::edit::CheckedNode::identity) of a node in a graph.
    pub(crate) const fn identity(&self) -> (NodeId, PartKind) {
        (self.id, self.kind)
    }

    /// Whether it is the half of a loop delay for CV that stores.
    pub(crate) fn stores_cv(&self) -> bool {
        self.kind == PartKind::Storer && self.audio_inputs().next().is_none()
    }

    /// The layout of the input for each edge that brings sound, whether it still does or not.
    pub(crate) fn sound_layers(&self) -> impl Iterator<Item = &Layout> {
        let layout = |input: usize| {
            let layout = self.audio_inputs().nth(input);
            layout.expect("the edge was checked")
        };
        self.links
            .iter()
            .filter_map(move |link| match link.place {
                LinkPlace::Audio { input, .. } => Some(repeat_n(layout(input), link.layers.len())),
                _ => None,
            })
            .flatten()
    }

    /// The edges that bring sound.
    pub(crate) fn sound(&self) -> impl Iterator<Item = &Way> {
        let links = self.links.iter();
        links
            .filter(|link| matches!(link.place, LinkPlace::Audio { .. }))
            .flat_map(|link| &link.layers)
            .filter_map(|layer| layer.way.as_ref())
    }

    /// The layouts of its inputs for sound.
    pub(crate) fn audio_inputs(&self) -> impl Iterator<Item = &Layout> {
        let ends = self.description.inputs();
        ends.filter_map(|end| self.layouts.of(end))
    }

    /// The layouts of its outputs for sound.
    pub(crate) fn audio_outputs(&self) -> impl Iterator<Item = &Layout> {
        let ends = self.description.outputs();
        ends.filter_map(|end| self.layouts.of(end))
    }

    /// Whether what it hears changes.
    pub(crate) fn is_fading(&self) -> bool {
        let mut layers = self.links.iter().flat_map(|link| &link.layers);
        layers.any(|layer| layer.coming.is_some())
            || self.lags.iter().any(|lag| lag.coming.is_some())
    }

    /// The unit of an input for CV.
    pub(crate) fn unit_of(&self, input: usize) -> Unit {
        let ends = self.description.inputs();
        let unit = ends.filter_map(|end| end.signal.unit()).nth(input);
        unit.expect("the edge was checked")
    }

    /// The part without what these fades have replaced. `None` if it was itself one of that.
    fn settled(this: &Arc<Self>, is_over: impl Fn(EditNumber) -> bool) -> Option<Arc<Self>> {
        if this.leaves.is_some_and(&is_over) {
            return None;
        }
        let is_over =
            |coming: &Option<Coming>| coming.is_some_and(|coming| is_over(coming.fade.edit));
        let has_begun = |lag: &Lag| is_over(&lag.coming);
        let is_over = |layer: &Layer| is_over(&layer.coming);
        let mut links = this.links.iter();
        if !links.any(|link| link.layers.iter().any(is_over)) && !this.lags.iter().any(has_begun) {
            return Some(Arc::clone(this));
        }
        let mut part = Self::clone(this);
        if let Some(last) = part.lags.iter().rposition(has_begun) {
            part.lags.drain(..last);
            part.lags[0].coming = None;
        }
        for link in &mut part.links {
            if let Some(last) = link.layers.iter().rposition(is_over) {
                link.layers.drain(..last);
                link.layers[0].coming = None;
            }
        }
        // An edge that a loop has cut off can still have notes to end.
        part.links
            .retain(|link| link.layers.iter().any(|layer| layer.edge.is_some()));
        Some(Arc::new(part))
    }

    pub(crate) fn link(&self, place: LinkPlace) -> Option<&Link> {
        let found = self.links.binary_search_by_key(&place, |link| link.place);
        Some(&self.links[found.ok()?])
    }

    /// The edge of the graph that leads to a place.
    pub(crate) fn present(&self, place: LinkPlace) -> Option<&Way> {
        self.link(place)?.layers.last()?.way.as_ref()
    }

    /// The link at a place, which is added if nothing leads there.
    pub(crate) fn link_mut(&mut self, place: LinkPlace) -> &mut Link {
        let found = self.links.binary_search_by_key(&place, |link| link.place);
        let found = found.unwrap_or_else(|next| {
            let layers = Vec::new();
            self.links.insert(next, Link { place, layers });
            next
        });
        &mut self.links[found]
    }
}

/// What the control side needs to go from one graph to the next, besides the graphs.
#[derive(Debug, Default)]
pub(crate) struct Accounts {
    pub(crate) rooms: Rooms,
    pub(crate) names: Names,
    /// How many parts there have been.
    parts: u64,
}

impl Accounts {
    pub(crate) fn next_serial(&mut self) -> u64 {
        self.parts += 1;
        self.parts
    }
}

impl Parts {
    /// The parts without what these fades have replaced.
    pub(crate) fn settled(&self, is_over: impl Fn(EditNumber) -> bool + Copy) -> Self {
        let all = self.all.iter();
        let all = all.filter_map(|(slot, part)| Some((slot, Part::settled(part, is_over)?)));
        let old_gains = self.old_gains.iter();
        Self {
            all: all.collect(),
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            over: self.over,
            reach: if self.last.is_some_and(is_over) {
                self.rest.clone()
            } else {
                self.reach.clone()
            },
            rest: self.rest.clone(),
            last: self.last,
            old_gains: old_gains
                .filter(|(_, edit)| !is_over(**edit))
                .map(|(&slot, &edit)| (slot, edit))
                .collect(),
        }
    }

    /// Finds out how far anybody looks back from an edit on, after these parts.
    pub(crate) fn find_reach(&mut self, before: &Self, edit: EditNumber) {
        self.reach = Reach::of(&self.all).or(&before.reach);
        self.last = Some(edit);
    }

    /// By how many samples the node in a place hears the music later. 0 if there is none.
    pub(crate) fn lag(&self, slot: Slot) -> u64 {
        self.all.get(slot).map_or(0, |part| part.lag)
    }

    /// The node under an id, or one half of a loop delay.
    pub(crate) fn node(&self, key: impl Into<PartKey>) -> Option<&Part> {
        Some(&*self.all[*self.nodes.get(&key.into())?])
    }

    /// Forgets what has come back from the audio side.
    pub(crate) fn forget(&mut self, gone: &Returned) {
        for slot in &gone.emptied.nodes {
            self.all.remove(*slot);
        }
        for slot in gone.emptied.values.iter().flat_map(|slots| slots.iter()) {
            self.old_gains.remove(&slot);
        }
        self.reach.forget(gone);
    }

    /// The most events for notes that edges can bring to one node in one control step. It hears old
    /// edges until others take their places.
    pub(crate) fn most_notes(&self, session: &Session) -> usize {
        let given = session.note_events();
        let kept = |reach| events_for(given, reach, step_of(session));
        let of_layer = |layer: &Layer| {
            let from = layer.way.as_ref().map(|way| way.from);
            let reach = from.map_or(0, |from| self.reach.at(Kept::Notes(from)));
            // An output gives one event more than its limit when it ends all notes, and the edge one
            // when another takes its place.
            (if reach > 0 { kept(reach) } else { given }) + 2
        };
        let counts = self.all.iter().map(|(_, part)| {
            let links = part.links.iter().filter(|link| link.is_for_notes());
            links.flat_map(|link| &link.layers).map(of_layer).sum()
        });
        counts.max().unwrap_or(0)
    }
}

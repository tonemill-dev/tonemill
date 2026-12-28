//! From one schedule to the next: which parts are heard at once and which fade in, how long what goes
//! is still there, and what the audio side has to exchange for that.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::condition::{Condition, ParameterNumber, Phase};
use crate::curve::s_shape;
use crate::edit::{Change, Checked, CheckedEdge, Edit, EditNumber};
use crate::graph::{CvAction, EdgeId, NodeId};
use crate::live::LiveValue;
use crate::node::{Node, NodeDescription, NodeLayouts, Session, Signal};
use crate::parameter::Kind;
use crate::schedule::{
    Book, BySlot, Fault, GAIN, Gathered, HandSize, Hands, Output, Outputs, Plan, Playing, Pool,
    Role, Room, Running, Schedule, Slot, Slots, Timed, Wiring, clusters, describe_gain, order,
};
use crate::unit::Unit;
use crate::{AudioBuffer, Flicks, Layout, NoteAction, NoteEvent, NoteOrigin, Sample, Transport};

/// How many samples a fade lasts: 5 ms, rounded up to whole control steps.
pub(crate) fn length(session: &Session) -> u64 {
    let samples = u64::from(session.rate().hz().div_ceil(200));
    samples.next_multiple_of(session.step().samples() as u64)
}

/// How far each fade is. This is for the audio side.
///
/// Whatever takes the place of something else is heard by a share that grows from 0 to 1, and what
/// was there by the rest. So what sounds alike keeps its level. The share follows a curve with level
/// ends, as a corner is heard as a click. CV goes in a straight line through each control step, and
/// so follows the curve in as many pieces as a fade has steps.
pub(crate) struct Fades<S> {
    /// The edits that have applied and whose fades are not over, in their order.
    edits: VecDeque<Box<Transition<S>>>,
    /// The share at each sample of a fade.
    shares: Vec<S>,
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
}

/// What there is to hear of a layer at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    /// Nothing any more, or nothing at all: something else has its place.
    Gone,
    /// Nothing yet.
    Waits,
    /// It fades in, since so many samples.
    Fades(u64),
    /// All of it.
    Whole,
}

/// Goes through the layers of a link, from the last one to the first, and says what there is to hear
/// of each.
struct Stages {
    now: u64,
    /// How long a fade lasts.
    length: u64,
    /// When the first of those that were seen begins.
    next: u64,
    /// Whether one of them is whole.
    is_whole: bool,
}

impl Stages {
    const fn new(now: u64, length: u64) -> Self {
        Self {
            now,
            length,
            next: u64::MAX,
            is_whole: false,
        }
    }

    /// The stage of a layer that begins at this sample.
    fn of(&mut self, begin: u64) -> Stage {
        // What a later one takes the place of before it has begun never sounds.
        if self.is_whole || begin >= self.next {
            return Stage::Gone;
        }
        self.next = begin;
        let Some(since) = self.now.checked_sub(begin) else {
            return Stage::Waits;
        };
        self.is_whole = since >= self.length;
        if self.is_whole {
            Stage::Whole
        } else {
            Stage::Fades(since)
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

    /// Whether it is heard whole while it takes the place of something else.
    pub(crate) fn is_at_once(&self) -> bool {
        self.coming.is_some_and(|coming| coming.at_once)
    }
}

impl<S: Sample> Fades<S> {
    /// Room for so many edits at the same time.
    pub(crate) fn new(session: &Session, edits: usize) -> Self {
        let length = length(session);
        #[expect(clippy::cast_precision_loss, reason = "a fade is short")]
        let share = |sample: u64| S::from_f64(s_shape((sample + 1) as f64 / length as f64));
        Self {
            edits: VecDeque::with_capacity(edits),
            shares: (0..length).map(share).collect(),
        }
    }

    pub(crate) fn begin(&mut self, edit: Box<Transition<S>>) {
        self.edits.push_back(edit);
    }

    /// The next edit whose fades are over at the beginning of a control step, and whether it is the
    /// last one of all.
    pub(crate) fn end(&mut self, start: u64) -> Option<(Box<Transition<S>>, bool)> {
        let first = self.edits.front()?;
        if start - first.start < first.length {
            return None;
        }
        Some((self.edits.pop_front()?, self.edits.is_empty()))
    }

    /// The plan that takes the place of the present one at the beginning of a control step.
    pub(crate) fn next_plan(&mut self, start: u64) -> Option<&mut Plan> {
        // The last edit knows about the fades of those before it.
        let last = self.edits.back()?;
        let (from, _) = last.plans.get(last.next_plan)?;
        if self.first(*from) > start {
            return None;
        }
        let last = self.edits.back_mut()?;
        last.next_plan += 1;
        Some(&mut last.plans[last.next_plan - 1].1)
    }

    /// The first sample of an edit. `None` if its fades are over.
    fn moment(&self, fade: Fade) -> Option<u64> {
        let place = self
            .edits
            .binary_search_by_key(&fade.edit, |edit| edit.number);
        Some(self.edits[place.ok()?].start)
    }

    pub(crate) fn is_over(&self, fade: Fade) -> bool {
        self.moment(fade).is_none()
    }

    /// The first sample of something that comes, or 0 if it has been there for long enough. All
    /// nodes have the same moment, as none has latency.
    fn first(&self, coming: Coming) -> u64 {
        let moment = self.moment(coming.fade);
        moment.map_or(0, |moment| moment + coming.delay)
    }

    /// Whether something has begun by the first sample of a control step.
    pub(crate) fn has_begun(&self, coming: Option<Coming>, start: u64) -> bool {
        coming.is_none_or(|coming| self.first(coming) <= start)
    }

    /// Finds out what there is to hear in a control step of edges that take the place of each other,
    /// from the last one to the first.
    pub(crate) fn arrive<'a>(&self, edges: impl Iterator<Item = &'a mut Arrival>, start: u64) {
        let mut stages = Stages::new(start, self.shares.len() as u64);
        let mut first = None;
        for edge in edges {
            edge.stage = stages.of(edge.coming.map_or(0, |coming| self.first(coming)));
            if edge.is_heard() {
                first = Some(edge);
            }
        }
        // What is heard at once has nothing to wait for if nothing was there before it.
        if let Some(first) = first.filter(|first| first.is_at_once()) {
            first.stage = Stage::Whole;
        }
    }

    /// The share of something that fades in, in a control step of so many samples.
    pub(crate) fn share(&self, stage: Stage, frames: usize) -> Option<Share<'_, S>> {
        let Stage::Fades(since) = stage else {
            return None;
        };
        let first = usize::try_from(since).ok()?;
        let samples = &self.shares[first..first + frames];
        let before = first.checked_sub(1).map_or(S::ZERO, |at| self.shares[at]);
        Some(Share {
            samples,
            before,
            now: samples[frames - 1],
        })
    }
}

/// Lets the sound in a buffer begin from silence.
pub(crate) fn fade_in<S: Sample>(buffer: &mut AudioBuffer<S>, share: Share<'_, S>) {
    for channel in buffer.write(0..share.samples.len()).channels_mut() {
        for (sample, share) in channel.iter_mut().zip(share.samples) {
            *sample *= *share;
        }
    }
}

/// Lets something else, or silence, take the place of the sound in a buffer.
pub(crate) fn fade_into<S: Sample>(
    buffer: &mut AudioBuffer<S>,
    next: Option<&AudioBuffer<S>>,
    share: Share<'_, S>,
    at_once: bool,
) {
    let frames = 0..share.samples.len();
    let mut buffer = buffer.write(frames.clone());
    for channel in buffer.channels_mut() {
        for (sample, share) in channel.iter_mut().zip(share.samples) {
            *sample *= S::ONE - *share;
        }
    }
    let Some(next) = next else {
        return;
    };
    for (channel, next) in buffer.channels_mut().zip(next.read(frames).channels()) {
        for ((sample, next), share) in channel.iter_mut().zip(next).zip(share.samples) {
            *sample += if at_once { *next } else { *next * *share };
        }
    }
}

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
    fn of(&mut self, description: &NodeDescription) -> Arc<[Name]> {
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
}

impl Rooms {
    /// Makes room for all that comes with an edit.
    fn make<'a>(&mut self, nodes: impl Iterator<Item = &'a NodeDescription>, gains: usize) {
        let (mut count, mut values) = (0, gains);
        for node in nodes {
            count += 1;
            values += node.parameters().all_places().count();
        }
        self.nodes.make(count);
        self.values.make(values);
    }

    /// The places of what has come back are free again.
    pub(crate) fn give<S>(&mut self, slot: Slot, node: &Running<S>) {
        self.nodes.give_one(slot);
        self.values.give(node.parameters);
    }
}

/// Everything that the audio side has after an edit, or after its fades: the nodes of the graph, and
/// those that fade out.
#[derive(Debug, Default, Clone)]
pub(crate) struct Parts {
    pub(crate) all: BySlot<Arc<Part>>,
    /// Those of the graph.
    pub(crate) nodes: BTreeMap<NodeId, Slot>,
    /// Those of the graph.
    pub(crate) edges: BTreeMap<EdgeId, Gain>,
    /// The gains of edges that are gone, for as long as somebody hears through them.
    old_gains: BTreeMap<Slot, Fade>,
    /// The first sample at which all fades are over, as far as the control side can tell.
    over: u64,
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
    /// In the order of their places.
    pub(crate) links: Vec<Link>,
    /// If it is no longer in the graph.
    pub(crate) leaves: Option<Leaving>,
}

/// When a part is of no use any more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Leaving {
    /// Once this is over, which is when all earlier ones are.
    pub(crate) fade: Fade,
    /// The same as a sample, as far as the control side can tell.
    end: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PartKind {
    Source,
    Sink,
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
    /// `None` if there is nothing from here on.
    pub(crate) way: Option<Way>,
    /// The fade with which it takes the place of what was there, and whether it is heard at once.
    /// `None` if it has done so.
    pub(crate) coming: Option<Coming>,
}

/// How something takes the place of what was heard before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Coming {
    pub(crate) fade: Fade,
    /// How many samples after the edit it begins.
    pub(crate) delay: u64,
    /// Whether it begins only after others have faded out.
    is_second: bool,
    /// Whether it is heard whole from the beginning, while what was there fades out.
    pub(crate) at_once: bool,
}

/// An edge, from the output of a part.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    pub(crate) from: Output,
    /// That of the output. `None` if it brings no sound.
    layout: Option<Layout>,
    pub(crate) gain: Slot,
    /// Counts only for a parameter.
    pub(crate) action: CvAction,
}

impl Coming {
    /// Its first sample, as far as the control side can tell.
    const fn begin(self) -> u64 {
        self.fade.sample + self.delay
    }
}

impl Layer {
    /// Its first sample, as far as the control side can tell.
    fn begin(&self) -> u64 {
        self.coming.map_or(0, Coming::begin)
    }
}

impl Link {
    /// The stage of each layer at a sample, as far as the control side can tell, from the last one to
    /// the first.
    fn stages(&self, now: u64, length: u64) -> impl Iterator<Item = (&Layer, Stage)> {
        let mut stages = Stages::new(now, length);
        let layers = self.layers.iter().rev();
        layers.map(move |layer| (layer, stages.of(layer.begin())))
    }

    /// Lets something take the place of what is there.
    fn push(&mut self, way: Option<Way>, coming: Coming) {
        let coming = Some(coming);
        self.layers.push(Layer { way, coming });
    }
}

impl Way {
    /// The layout of its sound.
    pub(crate) fn layout(&self) -> &Layout {
        self.layout.as_ref().expect("it brings sound")
    }
}

impl Part {
    /// The layout of the input for each edge that brings sound, whether it still does or not.
    pub(crate) fn sound_layers(&self) -> impl Iterator<Item = &Layout> {
        let layout = |input: usize| {
            let layout = self.audio_inputs().nth(input);
            layout.expect("the edge was checked")
        };
        self.links
            .iter()
            .filter_map(move |link| match link.place {
                LinkPlace::Audio { input, .. } => {
                    Some(std::iter::repeat_n(layout(input), link.layers.len()))
                }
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
    fn is_fading(&self) -> bool {
        let mut layers = self.links.iter().flat_map(|link| &link.layers);
        layers.any(|layer| layer.coming.is_some())
    }

    /// The unit of an input for CV.
    pub(crate) fn unit_of(&self, input: usize) -> Unit {
        let ends = self.description.inputs();
        let unit = ends.filter_map(|end| end.signal.unit()).nth(input);
        unit.expect("the edge was checked")
    }

    /// The part without what these fades have replaced. `None` if it was itself one of that.
    fn settled(this: &Arc<Self>, is_over: impl Fn(&Fade) -> bool) -> Option<Arc<Self>> {
        if this.leaves.is_some_and(|leaves| is_over(&leaves.fade)) {
            return None;
        }
        let is_over = |layer: &Layer| layer.coming.is_some_and(|coming| is_over(&coming.fade));
        if !this
            .links
            .iter()
            .any(|link| link.layers.iter().any(is_over))
        {
            return Some(Arc::clone(this));
        }
        let mut part = Self::clone(this);
        for link in &mut part.links {
            if let Some(last) = link.layers.iter().rposition(is_over) {
                link.layers.drain(..last);
                link.layers[0].coming = None;
            }
        }
        part.links
            .retain(|link| link.layers.iter().any(|layer| layer.way.is_some()));
        Some(Arc::new(part))
    }

    fn link(&self, place: LinkPlace) -> Option<&Link> {
        let found = self.links.binary_search_by_key(&place, |link| link.place);
        Some(&self.links[found.ok()?])
    }

    /// The edge of the graph that leads to a place.
    fn present(&self, place: LinkPlace) -> Option<&Way> {
        self.link(place)?.layers.last()?.way.as_ref()
    }

    /// The link at a place, which is added if nothing leads there.
    fn link_mut(&mut self, place: LinkPlace) -> &mut Link {
        let found = self.links.binary_search_by_key(&place, |link| link.place);
        let found = found.unwrap_or_else(|next| {
            let layers = Vec::new();
            self.links.insert(next, Link { place, layers });
            next
        });
        &mut self.links[found]
    }
}

/// What an edit exchanges although it was there before.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    /// Nodes that begin with the values that the edit brings.
    replaced: BTreeSet<NodeId>,
    /// Nodes that keep the values of those before them.
    renewed: BTreeSet<NodeId>,
    edges: BTreeSet<EdgeId>,
}

impl Touched {
    pub(crate) fn by(edit: &Edit) -> Self {
        let mut touched = Self::default();
        for change in &edit.changes {
            match change {
                Change::AddNode { id, .. } | Change::ReplaceNode { id, .. } => {
                    touched.replaced.insert(*id);
                }
                Change::ChangeSettings { id, .. } | Change::ClearNode { id } => {
                    touched.renewed.insert(*id);
                }
                Change::AddEdge { id, .. } | Change::ReplaceEdge { id, .. } => {
                    touched.edges.insert(*id);
                }
                Change::AddGroup { group, .. } | Change::ReplaceGroup { group, .. } => {
                    touched.replaced.extend(group.graph.all_nodes().into_keys());
                    touched.edges.extend(group.graph.all_edges().into_keys());
                }
                Change::RemoveNode { .. }
                | Change::RemoveEdge { .. }
                | Change::RemoveGroup { .. } => {}
            }
        }
        touched
    }

    /// Adds nodes whose layouts have changed. They keep their values.
    pub(crate) fn renew(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.renewed.extend(nodes);
    }

    /// Whether there has to be another node under this id.
    pub(crate) fn node(&self, id: NodeId) -> bool {
        self.replaced.contains(&id) || self.renewed.contains(&id)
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
    fn next_serial(&mut self) -> u64 {
        self.parts += 1;
        self.parts
    }
}

/// The parts after an edit, and what is to be done on the way there.
#[derive(Debug)]
pub(crate) struct Edited {
    pub(crate) parts: Parts,
    /// The nodes of the graph that have to be there from now on, by their places in the graph.
    fresh: Vec<(usize, Slot)>,
    /// The same for the gains of edges.
    gains: Vec<(usize, Slot)>,
    /// From which parameter another one takes its value.
    kept: Vec<(Slot, Slot)>,
    /// Edges for notes that are gone, by the node that heard them.
    pub(crate) endings: Vec<(Slot, NoteOrigin)>,
    /// How many samples after its beginning the fades of the edit are over.
    length: u64,
}

impl Parts {
    /// The parts without what these fades have replaced.
    pub(crate) fn settled(&self, is_over: impl Fn(&Fade) -> bool + Copy) -> Self {
        let all = self.all.iter();
        let all = all.filter_map(|(slot, part)| Some((slot, Part::settled(part, is_over)?)));
        let old_gains = self.old_gains.iter();
        Self {
            all: all.collect(),
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            over: self.over,
            old_gains: old_gains
                .filter(|(_, fade)| !is_over(fade))
                .map(|(&slot, &fade)| (slot, fade))
                .collect(),
        }
    }

    /// The node under an id.
    pub(crate) fn node(&self, id: NodeId) -> Option<&Part> {
        Some(&*self.all[*self.nodes.get(&id)?])
    }

    /// Forgets what has come back from the audio side.
    pub(crate) fn forget(&mut self, gone: &Returned) {
        for slot in &gone.nodes {
            self.all.remove(*slot);
        }
        for slot in &gone.gains {
            self.old_gains.remove(slot);
        }
    }

    /// The most edges for notes that one node has.
    pub(crate) fn most_note_edges(&self) -> usize {
        let counts = self.all.iter().map(|(_, part)| {
            let places = part.links.iter().map(|link| link.place);
            places
                .filter(|place| matches!(place, LinkPlace::Notes { .. }))
                .count()
        });
        counts.max().unwrap_or(0)
    }

    /// The parts after an edit that leads to this graph.
    pub(crate) fn edited(
        &self,
        checked: &Checked,
        touched: &Touched,
        fade: Fade,
        session: &Session,
        accounts: &mut Accounts,
    ) -> Edited {
        // A source and a sink hold nothing, so that another one with the same layout is the same.
        let stays = |place: &usize| {
            let node = &checked.nodes[*place];
            let before = self.node(node.id);
            before.is_some_and(|part| {
                let holds_nothing = part.kind == node.kind && part.kind != PartKind::Node;
                !touched.node(node.id) || holds_nothing && part.description == node.description
            })
        };
        let is_known = |edge: &&CheckedEdge| {
            self.edges.contains_key(&edge.id) && !touched.edges.contains(&edge.id)
        };
        let new_nodes = (0..checked.nodes.len()).filter(|place| !stays(place));
        let new_gains = checked.edges.iter().filter(|edge| !is_known(edge)).count();
        let descriptions = new_nodes.map(|place| &*checked.nodes[place].description);
        accounts.rooms.make(descriptions, new_gains);

        let mut edited = Edited {
            parts: Self {
                all: self.all.clone(),
                old_gains: self.old_gains.clone(),
                over: self.over,
                ..Self::default()
            },
            fresh: Vec::new(),
            gains: Vec::new(),
            kept: Vec::new(),
            endings: Vec::new(),
            length: 0,
        };
        // In the order in which they run, so that they lie in this order as well.
        for &place in &checked.order {
            let node = &checked.nodes[place];
            if stays(&place) {
                edited.parts.nodes.insert(node.id, self.nodes[&node.id]);
                continue;
            }
            let part = Part {
                id: node.id,
                kind: node.kind,
                serial: accounts.next_serial(),
                parameters: accounts
                    .rooms
                    .values
                    .take(node.description.parameters().all_places().count()),
                description: Arc::clone(&node.description),
                layouts: checked.layouts[place].clone(),
                names: accounts.names.of(&node.description),
                links: Vec::new(),
                leaves: None,
            };
            if let Some(before) = self.node(node.id) {
                if !touched.replaced.contains(&node.id) {
                    edited.keep_values(before, &part);
                }
            }
            let slot = accounts.rooms.nodes.take_one();
            edited.parts.all.insert(slot, Arc::new(part));
            edited.parts.nodes.insert(node.id, slot);
            edited.fresh.push((place, slot));
        }
        edited.place_gains(self, checked, is_known, fade, accounts);
        edited.connect(&self.nodes, checked, fade, session);
        edited
    }

    /// The plans of an edit that begins at `now`: the first one, and those that follow it, each with
    /// what begins together with it. Also the order in which the nodes run in the last one.
    fn plans<S: Sample>(
        &mut self,
        now: u64,
        length: u64,
        pool: &mut Pool<'_, S>,
    ) -> (Plan, Vec<(Coming, Plan)>, Vec<Slot>) {
        if let Ok(order) = self.all.order() {
            return (Plan::new(&self.all, &order, pool), Vec::new(), order);
        }
        // Old and new edges form loops, but not at the same time.
        self.cut_silent(now, length);
        let boundaries = self.all.boundaries();
        let edits = || boundaries.iter().map(|coming| Some(coming.fade.edit));
        let mut order = Vec::new();
        let ends = [None].into_iter().chain(edits());
        let plans = ends.zip(edits().chain([None])).map(|(after, before)| {
            let all = self.all.during(after, before);
            order = all.order().expect("new edges wait for old ones on a loop");
            Plan::new(&all, &order, pool)
        });
        let mut plans = plans.collect::<Vec<_>>().into_iter();
        let first = plans.next().expect("there is one more than boundaries");
        (first, boundaries.into_iter().zip(plans).collect(), order)
    }

    /// Takes away edges that should be silent by the first sample of an edit. The audio side can still
    /// hear them if an edit came to it late.
    fn cut_silent(&mut self, now: u64, length: u64) {
        for (slot, part) in self.all.clone().iter() {
            for (at, link) in part.links.iter().enumerate() {
                let stages = link.stages(now, length).map(|(_, stage)| stage);
                for (layer, stage) in (0..link.layers.len()).rev().zip(stages) {
                    if stage == Stage::Gone {
                        let part = self.all.get_mut(slot).expect("it is the same");
                        Arc::make_mut(part).links[at].layers[layer].way = None;
                    }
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

    /// For each edit that has them, in their order, what begins only when old edges have faded out.
    fn boundaries(&self) -> Vec<Coming> {
        let links = self.iter().flat_map(|(_, part)| &part.links);
        let comings = links.flat_map(|link| link.layers.iter().filter_map(|layer| layer.coming));
        let second = comings.filter(|coming| coming.is_second);
        let edits: BTreeMap<_, _> = second.map(|coming| (coming.fade.edit, coming)).collect();
        edits.into_values().collect()
    }

    /// The parts with the edges that can be heard after the boundary of one edit and before that of
    /// another.
    fn during(&self, after: Option<EditNumber>, before: Option<EditNumber>) -> Self {
        let mut parts = self.clone();
        for (slot, part) in self.iter().filter(|(_, part)| part.is_fading()) {
            let mut view = Part::clone(part);
            for link in &mut view.links {
                let mut is_over = false;
                for Layer { way, coming } in link.layers.iter_mut().rev() {
                    let edit = coming.map(|coming| coming.fade.edit);
                    let is_second = coming.is_some_and(|coming| coming.is_second);
                    if is_over || is_second && before.is_some() && edit >= before {
                        *way = None;
                    }
                    is_over |= !is_second && edit <= after;
                }
            }
            parts.insert(slot, Arc::new(view));
        }
        parts
    }
}

/// Which of the nodes that are not there yet are heard from their beginning, by their places in the
/// graph. They are wholly new: they hear notes or others of their kind, and of what was there before
/// at most CV and sound to which they only listen. All others would begin in the middle of a sound.
fn heard_at_once(
    checked: &Checked,
    edges_to: &[Vec<&CheckedEdge>],
    is_fresh: &[bool],
) -> Vec<bool> {
    let mut at_once = vec![false; checked.nodes.len()];
    for &place in &checked.order {
        let node = &checked.nodes[place];
        let edges = &edges_to[place];
        let hears_notes = node.description.hears_notes();
        let brings_old_sound = |edge: &&CheckedEdge| match edge.place {
            LinkPlace::Audio { input, .. } => {
                !at_once[edge.from] && !node.description.only_listens(input)
            }
            _ => false,
        };
        at_once[place] = is_fresh[place]
            && node.kind == PartKind::Node
            && (hears_notes || edges.iter().any(|edge| at_once[edge.from]))
            && !edges.iter().any(brings_old_sound);
    }
    at_once
}

impl Edited {
    /// Lets the parameters of a node go on where those of the one before it are.
    fn keep_values(&mut self, before: &Part, part: &Part) {
        let known = before.names.iter().zip(before.parameters.iter());
        let known: BTreeMap<_, _> = known.collect();
        for (name, slot) in part.names.iter().zip(part.parameters.iter()) {
            self.kept
                .extend(known.get(name).map(|before| (*before, slot)));
        }
    }

    /// Finds places for the gains of new edges, and keeps those of old ones for a while.
    fn place_gains(
        &mut self,
        before: &Parts,
        checked: &Checked,
        is_known: impl Fn(&&CheckedEdge) -> bool,
        fade: Fade,
        accounts: &mut Accounts,
    ) {
        for (place, edge) in checked.edges.iter().enumerate() {
            let gain = if is_known(&edge) {
                before.edges[&edge.id]
            } else {
                let slot = accounts.rooms.values.take_one();
                self.gains.push((place, slot));
                Gain {
                    slot,
                    unit: edge.gain_unit,
                }
            };
            self.parts.edges.insert(edge.id, gain);
        }
        for (id, gain) in &before.edges {
            let present = self.parts.edges.get(id);
            if present.is_none_or(|present| present.slot != gain.slot) {
                self.parts.old_gains.insert(gain.slot, fade);
            }
        }
    }

    /// Leads the edges of the graph to its nodes, and lets those fade out that are gone.
    ///
    /// Usually what is new fades in while what it replaces fades out. Two things need more time:
    ///
    /// - A node that is not there yet and hears what was there before would begin in the middle of a
    ///   sound, and an echo would repeat that. So this sound fades in first, while nobody hears the
    ///   node, and the edit is heard one fade later.
    /// - Old and new edges can form loops together, as when two effects change places. Then the old
    ///   ones fade out first, and the new ones fade in after that. So no sound goes around one of the
    ///   effects.
    fn connect(
        &mut self,
        before: &BTreeMap<NodeId, Slot>,
        checked: &Checked,
        fade: Fade,
        session: &Session,
    ) {
        let mut edges_to = vec![Vec::new(); checked.nodes.len()];
        for edge in &checked.edges {
            edges_to[edge.to].push(edge);
        }
        let mut is_fresh = vec![false; checked.nodes.len()];
        for (place, _) in &self.fresh {
            is_fresh[*place] = true;
        }
        let at_once = heard_at_once(checked, &edges_to, &is_fresh);
        let is_node = |place: usize| checked.nodes[place].kind == PartKind::Node;
        let is_source = |place: usize| checked.nodes[place].kind == PartKind::Source;
        let mut fresh = self.fresh.iter().map(|(place, _)| *place);

        // What the application brings for a source is heard one control step later.
        let has_source = fresh.clone().any(is_source);
        let step = session.step().samples() as u64;
        let first = if has_source { step } else { 0 };
        // Always the same, so that nothing of a later edit overtakes something of an earlier one.
        let second = length(session) + step;
        let hears_old_sound = |to: usize| {
            let mut edges = edges_to[to].iter();
            let is_old = |edge: &&CheckedEdge| !is_fresh[edge.from] && edge.signal == Signal::Audio;
            is_node(to) && !at_once[to] && edges.any(is_old)
        };
        let usual = if fresh.any(hears_old_sound) {
            second
        } else {
            first
        };

        let begin = |edge: &CheckedEdge| {
            let is_audio = edge.signal == Signal::Audio;
            let (from, to) = (edge.from, edge.to);
            if is_fresh[to] && is_node(to) {
                let is_in_the_middle = !is_fresh[from] || is_source(from);
                if is_audio && is_in_the_middle && !at_once[to] {
                    Begin::After(first)
                } else {
                    Begin::AtOnce
                }
            } else if is_audio && at_once[from] && !is_fresh[to] {
                Begin::AtOnce
            } else {
                Begin::After(usual)
            }
        };
        let gone = before.iter();
        let gone = gone.filter(|(id, slot)| self.parts.nodes.get(id) != Some(slot));
        let gone: Vec<_> = gone.map(|(_, slot)| *slot).collect();
        let mut rewired = self.changes(&gone, checked, &edges_to, Begin::After(usual), begin);
        self.break_loops(&mut rewired, fade.sample, length(session));
        let delays = rewired.iter().map(|rewired| match rewired.begin {
            Begin::AtOnce => 0,
            Begin::After(delay) => delay,
            Begin::AfterOld => second,
        });
        self.length = delays.max().unwrap_or(0) + length(session);
        // What an earlier edit has begun goes on until it is over.
        self.parts.over = self.parts.over.max(fade.sample + self.length);
        let end = self.parts.over;
        for slot in gone {
            let part = self.parts.all.get_mut(slot).expect("it was in the graph");
            Arc::make_mut(part).leaves = Some(Leaving { fade, end });
        }
        for rewired in rewired {
            self.rewire(rewired, fade, [first, second]);
        }
    }

    /// All places to which something else leads from now on, and when that usually begins.
    fn changes(
        &self,
        gone: &[Slot],
        checked: &Checked,
        edges_to: &[Vec<&CheckedEdge>],
        usual: Begin,
        begin: impl Fn(&CheckedEdge) -> Begin,
    ) -> Vec<Rewired> {
        let mut changes = Vec::new();
        let mut compare = |reader: Slot, mut ways: BTreeMap<LinkPlace, (Way, Begin)>| {
            let part = &self.parts.all[reader];
            let known = part.links.iter().map(|link| link.place);
            let places: BTreeSet<_> = known.chain(ways.keys().copied()).collect();
            for place in places {
                let way = ways.remove(&place);
                let begin = way.as_ref().map_or(usual, |(_, begin)| *begin);
                let way = way.map(|(way, _)| way);
                if part.present(place) != way.as_ref() {
                    changes.push(Rewired {
                        reader,
                        place,
                        way,
                        begin,
                    });
                }
            }
        };
        // A sink gives its sound away. All others have readers that let them fade out.
        for &reader in gone {
            if self.parts.all[reader].kind == PartKind::Sink {
                compare(reader, BTreeMap::new());
            }
        }
        for (edges, node) in edges_to.iter().zip(&checked.nodes) {
            let ways = edges.iter().map(|edge| {
                let way = self.parts.way(edge, checked);
                (edge.place, (way, begin(edge)))
            });
            compare(self.parts.nodes[&node.id], ways.collect());
        }
        changes
    }

    /// Finds the loops that old and new edges form together, and lets all that changes on them or
    /// behind them come only when the old edges have faded out. That also goes for what earlier edits
    /// have changed there, if it has not come yet.
    fn break_loops(&self, rewired: &mut Vec<Rewired>, now: u64, length: u64) {
        // Another node under the same id takes the place of the one before it on a loop.
        let mut numbers = BTreeMap::new();
        let all = &self.parts.all;
        let nodes = all.iter().map(|(slot, part)| {
            let next = numbers.len();
            (slot, *numbers.entry(part.id).or_insert(next))
        });
        let nodes: BySlot<usize> = nodes.collect();

        let changed = rewired.iter().map(|new| (new.reader, new.place));
        let changed: BTreeSet<_> = changed.collect();
        // The nodes that a link still hears.
        let heard = |reader: Slot, link: &Link| {
            let is_changed = changed.contains(&(reader, link.place));
            let is_note = matches!(link.place, LinkPlace::Notes { .. });
            let layers = link.stages(now, length).filter(|(layer, stage)| {
                let is_twin = layer.coming.is_some_and(|coming| coming.fade.sample == now);
                let stays = !is_changed || !is_note && !is_twin;
                *stage != Stage::Gone && stays
            });
            let ways = layers.filter_map(|(layer, _)| layer.way.as_ref());
            ways.map(|way| nodes[way.from.node]).collect::<Vec<_>>()
        };
        let mut edges = Vec::new();
        let is_there = |part: &Part| part.leaves.is_none_or(|leaves| leaves.end > now);
        for (reader, part) in all.iter().filter(|(_, part)| is_there(part)) {
            let from = part.links.iter().flat_map(|link| heard(reader, link));
            edges.extend(from.map(|from| (from, nodes[reader])));
        }
        let new = rewired.iter().filter_map(|new| {
            let from = new.way.as_ref()?.from.node;
            Some((nodes[from], nodes[new.reader]))
        });
        edges.extend(new);
        let clusters = clusters(numbers.len(), &edges);

        let mut touched = BTreeSet::new();
        for new in &mut *rewired {
            let link = all[new.reader].link(new.place);
            let from = new.way.as_ref().map(|way| nodes[way.from.node]);
            let ends = link.into_iter().flat_map(|link| heard(new.reader, link));
            let ends = ends.chain(from).chain([nodes[new.reader]]);
            let loops: Vec<_> = ends.filter_map(|end| clusters[end]).collect();
            if !loops.is_empty() {
                new.begin = Begin::AfterOld;
                touched.extend(loops);
            }
        }
        if touched.is_empty() {
            return;
        }
        for (reader, part) in all.iter().filter(|(_, part)| part.leaves.is_none()) {
            for link in &part.links {
                // Notes do not fade.
                let is_note = matches!(link.place, LinkPlace::Notes { .. });
                let has_come = |stage| match stage {
                    Stage::Fades(_) => is_note,
                    _ => stage == Stage::Whole,
                };
                let last = link.stages(now, length).next();
                if changed.contains(&(reader, link.place))
                    || last.is_some_and(|(_, stage)| has_come(stage))
                {
                    continue;
                }
                let mut ends = heard(reader, link).into_iter().chain([nodes[reader]]);
                if ends.any(|end| clusters[end].is_some_and(|own| touched.contains(&own))) {
                    rewired.push(Rewired {
                        reader,
                        place: link.place,
                        way: part.present(link.place).cloned(),
                        begin: Begin::AfterOld,
                    });
                }
            }
        }
    }

    /// Leads another edge, or none, to a place.
    fn rewire(&mut self, new: Rewired, fade: Fade, [first, second]: [u64; 2]) {
        let Rewired {
            reader,
            place,
            way,
            begin,
        } = new;
        let part = self.parts.all.get_mut(reader).expect("it was found before");
        let part = Arc::make_mut(part);
        let link = part.link_mut(place);
        let coming = |delay| Coming {
            fade,
            delay,
            is_second: delay == second,
            at_once: begin == Begin::AtOnce,
        };
        if let LinkPlace::Notes { input, number } = place {
            // Notes do not fade. Those that sound end instead.
            if !link.layers.is_empty() {
                let input = u16::try_from(input).unwrap_or(u16::MAX);
                let origin = NoteOrigin::Input { input, number };
                self.endings.push((reader, origin));
            }
            let coming = (begin == Begin::AfterOld).then(|| coming(second));
            link.layers.clear();
            if way.is_some() {
                link.layers.push(Layer { way, coming });
            }
            part.links.retain(|link| !link.layers.is_empty());
            return;
        }
        let delay = match begin {
            Begin::AtOnce => 0,
            Begin::After(delay) => delay,
            Begin::AfterOld => first,
        };
        // Nobody hears what only the first of two edits at the same time adds.
        let last = link.layers.last().filter(|last| last.way.is_some());
        let last = last.and_then(|last| last.coming);
        let twin = last.filter(|last| last.fade.sample == fade.sample);
        let delay = twin.map_or(delay, |twin| delay.min(twin.delay));
        if begin != Begin::AfterOld {
            link.push(way, coming(delay));
            return;
        }
        if !link.layers.is_empty() {
            link.push(None, coming(delay));
        }
        if way.is_some() {
            link.push(way, coming(second));
        }
    }
}

/// Something else that leads to a place of a node.
#[derive(Debug)]
struct Rewired {
    reader: Slot,
    place: LinkPlace,
    /// `None` if nothing leads there any more.
    way: Option<Way>,
    begin: Begin,
}

/// When something begins to take the place of what was there.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Begin {
    /// With the edit, and whole.
    AtOnce,
    /// So many samples after the edit.
    After(u64),
    /// Once that has faded out.
    AfterOld,
}

impl Parts {
    /// An edge of the graph as the audio side has it.
    fn way(&self, edge: &CheckedEdge, checked: &Checked) -> Way {
        let node = self.nodes[&checked.nodes[edge.from].id];
        let gain = self.edges[&edge.id];
        Way {
            from: Output {
                node,
                place: edge.output,
            },
            layout: checked.layout(edge).cloned(),
            gain: gain.slot,
            action: edge.action,
        }
    }
}

/// What the audio side exchanges at one moment. Afterwards this holds what was there before.
pub(crate) struct Exchange<S> {
    pub(crate) plan: Plan,
    pub(crate) nodes: Vec<(Slot, Running<S>)>,
    pub(crate) outputs: Vec<(Slot, Outputs<S>)>,
    pub(crate) wiring: Vec<(Slot, Wiring<S>)>,
    /// Of parameters.
    pub(crate) values: Vec<(Slot, Playing)>,
    pub(crate) gains: Vec<(Slot, Playing)>,
}

impl<S: Sample> Exchange<S> {
    /// What is different between two states, but without what is not there yet.
    fn between(from: &Parts, to: &Parts, plan: Plan, pool: &mut Pool<'_, S>) -> Self {
        let mut exchange = Self {
            plan,
            nodes: Vec::new(),
            outputs: Vec::new(),
            wiring: Vec::new(),
            values: Vec::new(),
            gains: Vec::new(),
        };
        for (slot, part) in from.all.iter() {
            match to.all.get(slot) {
                Some(next) if Arc::ptr_eq(part, next) => {}
                Some(next) => {
                    if part.links != next.links || part.leaves != next.leaves {
                        exchange.rewire(slot, next, pool);
                    }
                }
                None => {
                    exchange.nodes.push((slot, Running::default()));
                    exchange.outputs.push((slot, Outputs::default()));
                    let parameters = part.parameters.iter();
                    exchange
                        .values
                        .extend(parameters.map(|slot| (slot, Playing::default())));
                }
            }
        }
        for slot in from.old_gains.keys() {
            if !to.old_gains.contains_key(slot) {
                exchange.gains.push((*slot, Playing::default()));
            }
        }
        exchange
    }

    fn rewire(&mut self, slot: Slot, part: &Part, pool: &mut Pool<'_, S>) {
        self.wiring.push((slot, Wiring::new(part, pool)));
    }
}

/// Places that the audio side takes in as soon as an edit arrives, long before it needs them.
pub(crate) struct Growth<S> {
    pub(crate) nodes: Vec<Vec<Running<S>>>,
    pub(crate) outputs: Vec<Vec<Outputs<S>>>,
    pub(crate) values: Vec<Vec<Playing>>,
    /// Longer lists for the values that move, and for those that wait for another tempo.
    pub(crate) waiting: Option<[Vec<Slot>; 2]>,
    pub(crate) hands: Option<Hands<S>>,
}

/// Everything that an edit brings to the audio side. It comes back with what was there before.
pub(crate) struct Transition<S> {
    pub(crate) number: EditNumber,
    /// The first sample of the control step for which it was sent.
    pub(crate) sample: u64,
    /// The first sample of the control step in which it applied.
    start: u64,
    /// How many samples later its fades are over.
    length: u64,
    pub(crate) growth: Growth<S>,
    /// Adds what the edit brings to what is there.
    pub(crate) first: Exchange<S>,
    /// The plans that take the place of the first one, each as soon as something begins.
    plans: Vec<(Coming, Plan)>,
    next_plan: usize,
    pub(crate) book: Book,
    /// For all plans.
    pub(crate) buffers: Vec<AudioBuffer<S>>,
    pub(crate) kept: Vec<(Slot, Slot)>,
    pub(crate) endings: Vec<(Slot, NoteOrigin)>,
    /// Takes away what has faded out.
    pub(crate) after: Exchange<S>,
}

/// What a transition is made of, besides the parts.
pub(crate) struct Ingredients<'a, S> {
    pub(crate) session: &'a Session,
    pub(crate) checked: &'a Checked,
    pub(crate) fade: Fade,
    /// The first sample of the control step for which the edit was sent.
    pub(crate) sample: u64,
    pub(crate) note_events: usize,
    /// The nodes that were made for this edit.
    pub(crate) made: BTreeMap<NodeId, Box<dyn Node<S>>>,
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
        let (fade, length) = (ingredients.fade, length(session));
        let (plan, plans, mut order) = to.plans(fade.sample, length, &mut pool);
        let mut first = Exchange::between(from, &to, plan, &mut pool);
        // The audio side can have finished these fades by then, which the plan does not know.
        for (slot, part) in to.all.iter() {
            let before = from.all.get(slot);
            if before.is_some_and(|before| before.links == part.links) && part.is_fading() {
                first.rewire(slot, part, &mut pool);
            }
        }
        for &(place, slot) in &edited.fresh {
            first.add_node(slot, &to, &mut ingredients, place, &mut pool);
        }
        for &(place, slot) in &edited.gains {
            let edge = &ingredients.checked.edges[place];
            let description = describe_gain(edge.gain_unit);
            let description = description.get(GAIN).expect("it is the only one");
            let gain = LiveValue::waiting(description, edge.gain);
            first.gains.push((slot, Playing::new(gain, false)));
        }
        let settled = to.settled(|_| true);
        order.retain(|slot| settled.all.get(*slot).is_some());
        let plan = Plan::new(&settled.all, &order, &mut pool);
        let after = Exchange::between(&to, &settled, plan, &mut pool);
        let transition = Self {
            number: fade.edit,
            sample: ingredients.sample,
            start: 0,
            length: edited.length,
            growth: Growth::new(rooms, ingredients.hands, session),
            first,
            plans,
            next_plan: 0,
            book: Book::new(&to),
            buffers: pool.buffers,
            kept: edited.kept,
            endings: edited.endings,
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
        if let Some(longer) = &mut growth.waiting {
            let own = [&mut memory.values.moving, &mut memory.values.in_music];
            for (longer, own) in longer.iter_mut().zip(own) {
                longer.extend_from_slice(own);
                std::mem::swap(longer, own);
            }
        }
        if let Some(own) = &mut growth.hands {
            std::mem::swap(own, hands);
        }
    }

    /// Puts what it brings in its place, at the beginning of a control step.
    pub(crate) fn apply(
        &mut self,
        schedule: &mut Schedule<S>,
        hands: &mut Hands<S>,
        start: u64,
        begin: Flicks,
        transport: &Transport,
    ) {
        self.start = start;
        self.first.exchange(schedule);
        std::mem::swap(&mut schedule.book, &mut self.book);
        let memory = &mut schedule.memory;
        for (slot, _) in &self.first.values {
            // Some places are only made empty, which this leaves as they are.
            let value = &mut memory.values.all[*slot].value;
            value.start(begin, transport, None);
        }
        std::mem::swap(&mut memory.buffers, &mut self.buffers);
        for &(from, to) in &self.kept {
            memory.values.hand_over(from, to, begin, transport);
        }
        for &(node, origin) in &self.endings {
            let mut event = NoteEvent::new(start, NoteAction::AllEnd);
            event.origin = origin;
            hands.send(node, event);
        }
    }

    /// Takes away what has faded out, if no other edit has applied since.
    pub(crate) fn finish(&mut self, schedule: &mut Schedule<S>) {
        self.after.exchange(schedule);
    }
}

impl<S: Sample> Growth<S> {
    fn new(rooms: &mut Rooms, hands: Option<HandSize>, session: &Session) -> Self {
        let (nodes, values) = (rooms.nodes.grown(), rooms.values.grown());
        // Room for every value, as each can begin to move, or to wait.
        let list = || Vec::with_capacity(rooms.values.total());
        let waiting = (!values.is_empty()).then(|| [list(), list()]);
        Self {
            nodes: segments(&nodes),
            outputs: segments(&nodes),
            values: segments(&values),
            waiting,
            hands: hands.map(|size| Hands::new(size, session)),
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
        names: Arc::clone(&part.names),
        is_new: true,
        timed: timed.collect(),
        ..Running::default()
    }
}

impl<S: Sample> Exchange<S> {
    fn exchange(&mut self, schedule: &mut Schedule<S>) {
        let memory = &mut schedule.memory;
        std::mem::swap(&mut schedule.plan, &mut self.plan);
        schedule.nodes.exchange(&mut self.nodes);
        memory.values.exchange(&mut self.values);
        memory.values.exchange(&mut self.gains);
        memory.outputs.exchange(&mut self.outputs);
        for (slot, wiring) in &mut self.wiring {
            let node = &mut schedule.nodes[*slot];
            std::mem::swap(&mut node.wiring, wiring);
            // First those that CV has left, as some of them can be among the others.
            for steered in &wiring.steered {
                memory.values.all[steered.parameter].is_steered = false;
                memory.values.wake(steered.parameter);
            }
            for steered in &node.wiring.steered {
                memory.values.all[steered.parameter].is_steered = true;
            }
        }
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
        for ((description, place), (index, slot)) in parameters.all_places().zip(places) {
            let name = description.name();
            let value = node.values.by_name(name, place);
            let value = value.and_then(|value| parameters.check(name, place, value).ok());
            let value = value.expect("the first values are complete, and were checked");
            let is_steered = part.present(LinkPlace::Parameter(index)).is_some();
            let value = Playing::new(LiveValue::waiting(description, value), is_steered);
            self.values.push((slot, value));
        }
        let outputs = Outputs::new(part, ingredients.note_events, session);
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
    nodes: Vec<Slot>,
    gains: Vec<Slot>,
    /// Curves that were still in progress.
    pub(crate) curves: usize,
    /// What nodes had no room to tell.
    pub(crate) conditions: Vec<Condition>,
}

impl Returned {
    /// Frees all that a transition has brought back.
    pub(crate) fn from<S: Sample>(transition: Transition<S>, rooms: &mut Rooms) -> Self {
        let mut returned = Self::default();
        transition.first.returned(rooms, &mut returned);
        transition.after.returned(rooms, &mut returned);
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

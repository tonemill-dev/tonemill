//! From one graph to the next: which places an edit changes, and when what leads there begins.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::edit::{Change, Checked, CheckedEdge, Edit, EditNumber};
use crate::fade::{Stage, length};
use crate::graph::{EdgeId, Graph, NodeId};
use crate::node::{Session, Signal};
use crate::nodes::{sink, source};
use crate::parts::{
    Accounts, Coming, Entrance, Fade, Gain, Layer, Leaving, Link, LinkPlace, Part, PartKind, Parts,
    Way,
};
use crate::schedule::{BySlot, Output, Slot, clusters};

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

    /// Which nodes of a graph that follows another one are not there yet, by their places in it.
    pub(crate) fn fresh(&self, before: &Graph, checked: &Checked) -> Vec<bool> {
        let nodes = checked.nodes.iter();
        let mut is_fresh: Vec<_> = nodes.map(|node| self.node(node.id)).collect();
        // A source and a sink hold nothing, so that another one with the same layout is the same.
        let mut ends = checked.nodes.iter().zip(&is_fresh);
        if ends.any(|(node, is_fresh)| *is_fresh && node.kind != PartKind::Node) {
            let before = before.all_nodes();
            let nodes = checked.nodes.iter().zip(&checked.layouts);
            for ((node, layouts), is_fresh) in nodes.zip(&mut is_fresh) {
                let name = match node.kind {
                    PartKind::Node => continue,
                    PartKind::Source => source::NAME,
                    PartKind::Sink => sink::NAME,
                };
                let is_same = before.get(&node.id).is_some_and(|spec| {
                    spec.type_name == name && spec.layouts.as_ref() == Some(layouts)
                });
                *is_fresh &= !is_same;
            }
        }
        is_fresh
    }
}

pub(crate) const fn step_of(session: &Session) -> u64 {
    session.step().samples() as u64
}

/// How many samples after an edit something begins that others make way for first. It is always the
/// same, so that nothing of a later edit overtakes something of an earlier one. The control step
/// beyond a fade sees to it that nothing which fades out from the edit on is still heard in the step
/// in which this begins.
fn second(session: &Session) -> u64 {
    length(session) + step_of(session)
}

/// An edit that fits a graph, and what it makes of that.
#[derive(Debug)]
pub(crate) struct Fitted {
    pub(crate) graph: Arc<Graph>,
    pub(crate) checked: Checked,
    pub(crate) touched: Touched,
    /// Which nodes are not there yet, by their places in the graph.
    pub(crate) is_fresh: Vec<bool>,
    /// The nodes that it exchanges although it does not name them.
    pub(crate) renewed: Vec<NodeId>,
}

/// The parts after an edit, and what is to be done on the way there.
#[derive(Debug)]
pub(crate) struct Edited {
    pub(crate) parts: Parts,
    /// The nodes of the graph that have to be there from now on, by their places in the graph.
    pub(crate) fresh: Vec<(usize, Slot)>,
    /// The same for the gains of edges.
    pub(crate) gains: Vec<(usize, Slot)>,
    /// From which parameter another one takes its value.
    pub(crate) kept: Vec<(Slot, Slot)>,
    /// When it applies, as far as the control side can tell.
    pub(crate) fade: Fade,
    /// How many samples after that its first fade begins, and its last one is over.
    pub(crate) fades: Range<u64>,
}

impl Parts {
    /// The parts after an edit that leads to this graph.
    pub(crate) fn edited(
        &self,
        fitted: &Fitted,
        fade: Fade,
        session: &Session,
        accounts: &mut Accounts,
    ) -> Edited {
        let Fitted {
            checked,
            touched,
            is_fresh,
            ..
        } = fitted;
        let is_known = |edge: &&CheckedEdge| {
            self.edges.contains_key(&edge.id) && !touched.edges.contains(&edge.id)
        };
        let new_nodes = (0..checked.nodes.len()).filter(|&place| is_fresh[place]);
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
            fade,
            fades: 0..0,
        };
        // In the order in which they run, so that they lie in this order as well.
        for &place in &checked.order {
            let node = &checked.nodes[place];
            if !is_fresh[place] {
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
        edited.place_gains(self, checked, is_known, accounts);
        edited.connect(&self.nodes, checked, is_fresh, session);
        edited
    }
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
                self.parts.old_gains.insert(gain.slot, self.fade.edit);
            }
        }
    }

    /// Leads the edges of the graph to its nodes, and lets those fade out that are gone.
    ///
    /// All begin at the sample of the edit, and each way through it has only one fade: sound that was
    /// there fades in where it reaches a new node, which is silent until then and so is
    /// [heard whole](Entrance::Begins). An echo thus repeats no click, and an attack loses nothing.
    ///
    /// Only where old and new edges form loops together, as when two effects change places, the old
    /// ones fade out first, and the new ones fade in after that. So no sound goes around one of the
    /// effects.
    fn connect(
        &mut self,
        before: &BTreeMap<NodeId, Slot>,
        checked: &Checked,
        is_fresh: &[bool],
        session: &Session,
    ) {
        let mut edges_to = vec![Vec::new(); checked.nodes.len()];
        for edge in &checked.edges {
            edges_to[edge.to].push(edge);
        }
        let gone = before.iter();
        let gone = gone.filter(|(id, slot)| self.parts.nodes.get(id) != Some(slot));
        let gone: Vec<_> = gone.map(|(_, slot)| *slot).collect();
        let enters = |edge: &CheckedEdge| enters(edge, checked, is_fresh);
        let mut rewired = self.changes(&gone, checked, &edges_to, enters);
        if self.fade.edit == EditNumber::FIRST {
            self.start_softly(&mut rewired, session);
        }

        let mut present = Present::new(&self.parts.all, &rewired, self.fade.sample, session);
        if present.has_loop_of_notes(&rewired) {
            // There, only the new edges are left.
            self.fade.sample = present.step.end;
            present = Present::new(&self.parts.all, &rewired, self.fade.sample, session);
        }
        present.break_loops(&mut rewired);

        let second = second(session);
        let delays = || rewired.iter().map(|new| new.delay);
        let begin = delays().min().unwrap_or(0);
        let ends = rewired
            .iter()
            .map(|new| if new.waits { second } else { new.delay });
        self.fades = begin..ends.max().unwrap_or(0) + length(session);
        // What an earlier edit has begun goes on until it is over.
        self.parts.over = self.parts.over.max(self.fade.sample + self.fades.end);
        let (edit, end) = (self.fade.edit, self.parts.over);
        for slot in gone {
            let part = self.parts.all.get_mut(slot).expect("it was in the graph");
            Arc::make_mut(part).leaves = Some(Leaving { edit, end });
        }
        for rewired in rewired {
            self.rewire(rewired, second);
        }
    }

    /// Before the first graph there is no control step in which its nodes could run. So all sinks fade
    /// in, whatever they hear, and a source does so with its first samples, which come one step late.
    fn start_softly(&self, rewired: &mut [Rewired], session: &Session) {
        for new in rewired {
            let from = new.way.as_ref().map(|way| &self.parts.all[way.from.node]);
            if from.is_some_and(|from| from.kind == PartKind::Source) {
                new.delay = step_of(session);
            }
            if self.parts.all[new.reader].kind == PartKind::Sink {
                new.entrance = Entrance::Fades;
            }
        }
    }

    /// All places to which something else leads from now on.
    fn changes(
        &self,
        gone: &[Slot],
        checked: &Checked,
        edges_to: &[Vec<&CheckedEdge>],
        enters: impl Fn(&CheckedEdge) -> Entrance,
    ) -> Vec<Rewired> {
        let mut changes = Vec::new();
        let mut compare = |reader: Slot, mut ways: BTreeMap<LinkPlace, (Way, Entrance)>| {
            let part = &self.parts.all[reader];
            let known = part.links.iter().map(|link| link.place);
            let places: BTreeSet<_> = known.chain(ways.keys().copied()).collect();
            for place in places {
                let (way, entrance) = match ways.remove(&place) {
                    Some((way, entrance)) => (Some(way), entrance),
                    None => (None, Entrance::Fades),
                };
                if part.present(place) != way.as_ref() {
                    changes.push(Rewired {
                        reader,
                        place,
                        way,
                        entrance,
                        delay: 0,
                        waits: false,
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
                (edge.place, (way, enters(edge)))
            });
            compare(self.parts.nodes[&node.id], ways.collect());
        }
        changes
    }

    /// Leads another edge, or none, to a place.
    fn rewire(&mut self, new: Rewired, second: u64) {
        let fade = self.fade;
        let part = self.parts.all.get_mut(new.reader);
        let part = Arc::make_mut(part.expect("it was found before"));
        let link = part.link_mut(new.place);
        let coming = |delay, entrance| Coming {
            fade,
            delay,
            is_second: delay == second,
            entrance,
        };
        if new.waits {
            if !link.layers.is_empty() {
                link.push(None, coming(0, Entrance::Fades));
            }
            if new.way.is_some() {
                link.push(new.way, coming(second, Entrance::Begins));
            }
            return;
        }
        // A node that comes with another edit at the same time has always heard this as well.
        let last = link.layers.last().and_then(|last| last.coming);
        let was_there = last.is_some_and(|last| {
            last.entrance == Entrance::WasThere && last.fade.sample == fade.sample
        });
        let entrance = if was_there {
            Entrance::WasThere
        } else {
            new.entrance
        };
        link.push(new.way, coming(new.delay, entrance));
    }
}

/// What is there when an edit begins, as far as the control side can tell.
struct Present<'a> {
    parts: &'a BySlot<Arc<Part>>,
    /// The places at which the edit changes something.
    changed: BTreeSet<(Slot, LinkPlace)>,
    /// The first sample of the edit, and the control step in which it lies.
    moment: u64,
    step: Range<u64>,
    /// How long a fade lasts.
    length: u64,
}

impl<'a> Present<'a> {
    fn new(
        parts: &'a BySlot<Arc<Part>>,
        rewired: &[Rewired],
        moment: u64,
        session: &Session,
    ) -> Self {
        let step = step_of(session);
        let start = moment - moment % step;
        Self {
            parts,
            changed: rewired.iter().map(|new| (new.reader, new.place)).collect(),
            moment,
            step: start..start + step,
            length: length(session),
        }
    }

    /// The stage of each layer at the beginning of the control step, from the last one to the first. An
    /// old edge for notes is needed only until the end of the step, so for them it is that of the next
    /// one.
    fn stages<'l>(&self, link: &'l Link) -> impl Iterator<Item = (&'l Layer, Stage)> + use<'l> {
        let sample = if link.is_for_notes() {
            self.step.end
        } else {
            self.step.start
        };
        link.stages(sample..sample + 1, self.length)
    }

    fn is_changed(&self, reader: Slot, link: &Link) -> bool {
        self.changed.contains(&(reader, link.place))
    }

    /// The nodes that a link still hears.
    fn heard(&self, reader: Slot, link: &Link) -> impl Iterator<Item = Slot> {
        let is_changed = self.is_changed(reader, link);
        let layers = self.stages(link).filter(move |(layer, stage)| {
            let is_twin = layer
                .coming
                .is_some_and(|coming| coming.fade.sample == self.moment);
            let stays = !is_changed || !link.is_for_notes() && !is_twin;
            *stage != Stage::Gone && stays
        });
        layers.filter_map(|(layer, _)| Some(layer.way.as_ref()?.from.node))
    }

    /// All edges that are heard or are going to be, from one node to another.
    fn edges(&self, rewired: &[Rewired]) -> Vec<(Slot, Slot)> {
        let mut edges = Vec::new();
        let is_there = |part: &Part| {
            part.leaves
                .is_none_or(|leaves| leaves.end > self.step.start)
        };
        for (reader, part) in self.parts.iter().filter(|(_, part)| is_there(part)) {
            let links = part.links.iter();
            let from = links.flat_map(|link| self.heard(reader, link));
            edges.extend(from.map(|from| (from, reader)));
        }
        let new = rewired.iter();
        edges.extend(new.filter_map(|new| Some((new.way.as_ref()?.from.node, new.reader))));
        edges
    }

    /// Whether old edges for notes would form loops with others. In the control step in which others
    /// take their places both are needed, so there would be no order in which it can be computed.
    fn has_loop_of_notes(&self, rewired: &[Rewired]) -> bool {
        let mut old = Vec::new();
        for (reader, part) in self.parts.iter() {
            for link in part.links.iter().filter(|link| link.is_for_notes()) {
                let is_changed = self.is_changed(reader, link);
                if link.layers.len() == 1 && !is_changed {
                    continue;
                }
                let stages = link.stages(self.step.clone(), self.length);
                for ((layer, now), (_, next)) in stages.zip(self.stages(link)) {
                    let ends = is_changed || next == Stage::Gone;
                    if ends && now != Stage::Gone && layer.begin() < self.moment {
                        old.extend(layer.way.as_ref().map(|way| (way.from.node, reader)));
                    }
                }
            }
        }
        if old.is_empty() || self.moment == self.step.start {
            return false;
        }
        let places = self.parts.iter().map(|(slot, _)| slot).zip(0..);
        let places: BySlot<usize> = places.collect();
        let edges = self.edges(rewired).into_iter().chain(old.iter().copied());
        let edges: Vec<_> = edges.map(|(from, to)| (places[from], places[to])).collect();
        let clusters = clusters(self.parts.iter().count(), &edges);
        let is_on_loop = |(from, to): &(Slot, Slot)| {
            let [from, to] = [from, to].map(|slot| clusters[places[*slot]]);
            from.is_some() && from == to
        };
        old.iter().any(is_on_loop)
    }

    /// Finds the loops that old and new edges form together, and lets all that changes on them or
    /// behind them come only when the old edges have faded out. That also goes for what earlier edits
    /// have changed there, if it has not come yet.
    fn break_loops(&self, rewired: &mut Vec<Rewired>) {
        // Another node under the same id takes the place of the one before it on a loop.
        let mut numbers = BTreeMap::new();
        let nodes = self.parts.iter().map(|(slot, part)| {
            let next = numbers.len();
            (slot, *numbers.entry(part.id).or_insert(next))
        });
        let nodes: BySlot<usize> = nodes.collect();
        let edges = self.edges(rewired).into_iter();
        let edges: Vec<_> = edges.map(|(from, to)| (nodes[from], nodes[to])).collect();
        let clusters = clusters(numbers.len(), &edges);
        let cluster = |slot: Slot| clusters[nodes[slot]];

        let mut touched = BTreeSet::new();
        for new in &mut *rewired {
            let link = self.parts[new.reader].link(new.place);
            let from = new.way.as_ref().map(|way| way.from.node);
            let ends = link
                .into_iter()
                .flat_map(|link| self.heard(new.reader, link));
            let ends = ends.chain(from).chain([new.reader]);
            let loops: Vec<_> = ends.filter_map(cluster).collect();
            if !loops.is_empty() {
                new.waits = true;
                touched.extend(loops);
            }
        }
        if touched.is_empty() {
            return;
        }
        for (reader, part) in self.parts.iter().filter(|(_, part)| part.leaves.is_none()) {
            for link in &part.links {
                let last = self.stages(link).next();
                if self.is_changed(reader, link)
                    || last.is_some_and(|(_, stage)| stage == Stage::Whole)
                {
                    continue;
                }
                let mut ends = self.heard(reader, link).chain([reader]);
                if ends.any(|end| cluster(end).is_some_and(|own| touched.contains(&own))) {
                    rewired.push(Rewired {
                        reader,
                        place: link.place,
                        way: part.present(link.place).cloned(),
                        entrance: Entrance::Begins,
                        delay: 0,
                        waits: true,
                    });
                }
            }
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
    entrance: Entrance,
    /// How many samples after the edit it begins.
    delay: u64,
    /// Whether it begins only once what was there has faded out.
    waits: bool,
}

/// How an edge of a graph begins to be heard, whose nodes are partly new.
fn enters(edge: &CheckedEdge, checked: &Checked, is_fresh: &[bool]) -> Entrance {
    let (from, to) = (&checked.nodes[edge.from], &checked.nodes[edge.to]);
    let is_for_new = is_fresh[edge.to] && to.kind == PartKind::Node;
    if edge.signal != Signal::Audio {
        return if is_for_new {
            Entrance::WasThere
        } else {
            Entrance::Fades
        };
    }
    let only_listens = match edge.place {
        LinkPlace::Audio { input, .. } => to.description.only_listens(input),
        _ => false,
    };
    // What a source brings was there before the source.
    if is_fresh[edge.from] && from.kind == PartKind::Node {
        Entrance::Begins
    } else if is_for_new && only_listens {
        // Nobody hears it there.
        Entrance::AtOnce
    } else {
        Entrance::Fades
    }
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

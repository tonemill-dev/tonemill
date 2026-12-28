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
    Accounts, Coming, Entrance, Fade, Gain, Lag, Layer, Leaving, Link, LinkPlace, Part, PartKind,
    Parts, Reach, Way,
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

/// How many samples after another edge begins to fade out the one begins that waits for it. The
/// control step beyond a fade sees to it that nothing of the other one is still heard in the step in
/// which this begins.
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
    /// For how many samples something waits until others have faded out, at most. 0 if nothing does.
    pub(crate) gap: u64,
    /// How far anybody looked back before it, and after all earlier fades. Which of both the audio
    /// side has by then is not known.
    pub(crate) before: [Reach; 2],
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
            gap: 0,
            before: [self.reach.clone(), self.rest.clone()],
        };
        // In the order in which they run, so that they lie in this order as well.
        for &place in &checked.order {
            let node = &checked.nodes[place];
            let lag = checked.lags[place];
            if !is_fresh[place] {
                let slot = self.nodes[&node.id];
                edited.parts.nodes.insert(node.id, slot);
                if self.all[slot].lag != lag {
                    let part = edited.parts.all.get_mut(slot);
                    Arc::make_mut(part.expect("it stays")).lag = lag;
                }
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
                lag,
                lags: Vec::new(),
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
        edited.connect(self, checked, is_fresh, session);
        edited.parts.find_reach(self, edited.fade.edit);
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
    /// Each begins when the sound of the edit's moment reaches its place, which is as many samples
    /// after the edit as the node hears the music later. Each way through the edit has only one fade:
    /// sound that was there fades in where it reaches a new node, which is silent until then and so is
    /// [heard whole](Entrance::Begins). An echo thus repeats no click, and an attack loses nothing.
    ///
    /// Only where old and new edges form loops together, as when two effects change places, the old
    /// ones fade out first, and the new ones fade in after a [gap](Present::break_loops). So no sound
    /// goes around one of the effects.
    fn connect(&mut self, before: &Parts, checked: &Checked, is_fresh: &[bool], session: &Session) {
        let mut edges_to = vec![Vec::new(); checked.nodes.len()];
        for edge in &checked.edges {
            edges_to[edge.to].push(edge);
        }
        let gone = before.nodes.iter();
        let gone = gone.filter(|(id, slot)| self.parts.nodes.get(id) != Some(slot));
        let gone: Vec<_> = gone.map(|(_, slot)| *slot).collect();
        let enters = |edge: &CheckedEdge| enters(edge, checked, is_fresh);
        let (mut rewired, present) = loop {
            let mut rewired = self.changes(before, &gone, checked, &edges_to, enters);
            if self.fade.edit == EditNumber::FIRST {
                self.start_softly(&mut rewired);
            }
            let present = Present::new(&self.parts, before, &rewired, self.fade.sample, session);
            if !present.has_loop_of_notes(&rewired) {
                break (rewired, present);
            }
            // There, only the new edges are left.
            self.fade.sample = present.step.end;
        };
        present.break_loops(&mut rewired);

        let begins = rewired.iter().map(|new| match new.gap {
            Some(_) => before.lag(new.reader),
            None => new.delay,
        });
        let ends = rewired.iter().map(Rewired::begin);
        self.fades = begins.min().unwrap_or(0)..ends.max().unwrap_or(0) + length(session);
        self.gap = rewired.iter().filter_map(|new| new.gap).max().unwrap_or(0);
        // What an earlier edit has begun goes on until it is over.
        self.parts.over = self.parts.over.max(self.fade.sample + self.fades.end);
        self.set_lags(before, &rewired);
        let (edit, end) = (self.fade.edit, self.parts.over);
        for slot in gone {
            let part = self.parts.all.get_mut(slot).expect("it was in the graph");
            Arc::make_mut(part).leaves = Some(Leaving { edit, end });
        }
        for rewired in rewired {
            let ends = before.lag(rewired.reader);
            self.rewire(rewired, ends);
        }
    }

    /// Lets each node hear the music later by as much as it has to from now on, beginning when the
    /// sound of the edit's moment reaches it. If what leads there waits, so does that.
    fn set_lags(&mut self, before: &Parts, rewired: &[Rewired]) {
        let mut gaps = BTreeMap::new();
        for new in rewired {
            let gap = gaps.entry(new.reader).or_insert(0);
            *gap = new.gap.unwrap_or(0).max(*gap);
        }
        for &slot in self.parts.nodes.values() {
            let old = before.all.get(slot).map(|part| part.lag);
            let lag = self.parts.all[slot].lag;
            if old == Some(lag) {
                continue;
            }
            let part = self.parts.all.get_mut(slot).expect("it is in the graph");
            let lags = &mut Arc::make_mut(part).lags;
            // If the node came with another edit at the same time, it is as if it came with this one.
            let sample = self.fade.sample;
            let came = lags.last().and_then(|last| last.coming);
            let is_twin = came.is_some_and(|coming| {
                coming.entrance == Entrance::WasThere && coming.fade.sample == sample
            });
            if is_twin {
                lags.pop();
            }
            let is_new = old.is_none() || is_twin;
            // Without latency, a new node hears the music as it is from its first step on.
            let coming = (!is_new || lag > 0).then(|| Coming {
                fade: self.fade,
                delay: lag + gaps.get(&slot).copied().unwrap_or(0),
                entrance: if is_new {
                    Entrance::WasThere
                } else {
                    Entrance::Fades
                },
            });
            lags.push(Lag {
                samples: lag,
                coming,
            });
        }
    }

    /// Before the first graph there is no control step in which its nodes could run. So all sinks fade
    /// in, whatever they hear.
    fn start_softly(&self, rewired: &mut [Rewired]) {
        for new in rewired {
            if self.parts.all[new.reader].kind == PartKind::Sink {
                new.entrance = Entrance::Fades;
            }
        }
    }

    /// All places to which something else leads from now on.
    fn changes(
        &self,
        before: &Parts,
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
                // If the lag falls, what was taken away before that ends earlier as well.
                let last = part.link(place).and_then(|link| link.layers.last());
                let ends_earlier = way.is_none()
                    && part.lag < before.lag(reader)
                    && last.is_some_and(|last| last.begin() > self.fade.sample + part.lag);
                if part.present(place) != way.as_ref() || ends_earlier {
                    changes.push(Rewired {
                        reader,
                        place,
                        way,
                        entrance,
                        delay: part.lag,
                        gap: None,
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

    /// Leads another edge, or none, to a place. If it has to wait, what is there begins to fade out
    /// so many samples after the edit.
    fn rewire(&mut self, new: Rewired, ends: u64) {
        let fade = self.fade;
        let part = self.parts.all.get_mut(new.reader);
        let part = Arc::make_mut(part.expect("it was found before"));
        let link = part.link_mut(new.place);
        let coming = |delay, entrance| Coming {
            fade,
            delay,
            entrance,
        };
        let begin = new.begin();
        if new.gap.is_some() {
            if !link.layers.is_empty() {
                link.push(None, coming(ends, Entrance::Fades));
            }
            if new.way.is_some() {
                link.push(new.way, coming(begin, Entrance::Begins));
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
        link.push(new.way, coming(begin, entrance));
    }
}

/// What is there when an edit begins, as far as the control side can tell.
struct Present<'a> {
    /// With the nodes of the graph after the edit, but still with the edges before it.
    after: &'a Parts,
    before: &'a Parts,
    /// The places at which the edit changes something.
    changed: BTreeSet<(Slot, LinkPlace)>,
    /// The first sample of the edit, and the control step in which it lies.
    moment: u64,
    step: Range<u64>,
    /// How long a fade lasts.
    length: u64,
    /// How long after the beginning of a fade what waits for it begins.
    second: u64,
}

impl<'a> Present<'a> {
    fn new(
        after: &'a Parts,
        before: &'a Parts,
        rewired: &[Rewired],
        moment: u64,
        session: &Session,
    ) -> Self {
        let step = step_of(session);
        let start = moment - moment % step;
        Self {
            after,
            before,
            changed: rewired.iter().map(|new| (new.reader, new.place)).collect(),
            moment,
            step: start..start + step,
            length: length(session),
            second: second(session),
        }
    }

    /// The stage of each layer at the beginning of the control step, from the last one to the first. An
    /// old edge for notes that ends at once is needed only until the end of the step, so for it this
    /// is that of the next one.
    fn stages<'l>(
        &self,
        reader: Slot,
        link: &'l Link,
    ) -> impl Iterator<Item = (&'l Layer, Stage)> + use<'l> {
        let sample = if self.ends_at_once(reader, link) {
            self.step.end
        } else {
            self.step.start
        };
        link.stages(sample..sample + 1, self.length)
    }

    fn is_changed(&self, reader: Slot, link: &Link) -> bool {
        self.changed.contains(&(reader, link.place))
    }

    /// By how many samples a node hears the music later, before the edit and after it.
    fn lags(&self, reader: Slot) -> [u64; 2] {
        [self.before, self.after].map(|parts| parts.lag(reader))
    }

    /// Whether an edge for notes ends at the moment of the edit if that takes it away.
    fn ends_at_once(&self, reader: Slot, link: &Link) -> bool {
        link.is_for_notes() && self.lags(reader) == [0, 0]
    }

    /// The nodes that a link still hears.
    fn heard(&self, reader: Slot, link: &Link) -> impl Iterator<Item = Slot> {
        let is_changed = self.is_changed(reader, link);
        let ends_at_once = self.ends_at_once(reader, link);
        let next = self.moment + self.lags(reader).into_iter().max().unwrap_or(0);
        let layers = self.stages(reader, link).filter(move |(layer, stage)| {
            // Of another edit at the same time. The place of what it brings is taken before that
            // begins.
            let is_twin = layer
                .coming
                .is_some_and(|coming| coming.fade.sample == self.moment && coming.begin() >= next);
            let stays = !is_changed || !ends_at_once && !is_twin;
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
        for (reader, part) in self.after.all.iter().filter(|(_, part)| is_there(part)) {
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
        for (reader, part) in self.after.all.iter() {
            let links = part.links.iter();
            for link in links.filter(|link| self.ends_at_once(reader, link)) {
                let is_changed = self.is_changed(reader, link);
                if link.layers.len() == 1 && !is_changed {
                    continue;
                }
                let stages = link.stages(self.step.clone(), self.length);
                for ((layer, now), (_, next)) in stages.zip(self.stages(reader, link)) {
                    let has_given = layer.begin() < self.moment && self.moment > self.step.start;
                    let ends = is_changed && has_given || next == Stage::Gone;
                    if ends && now != Stage::Gone {
                        old.extend(layer.way.as_ref().map(|way| (way.from.node, reader)));
                    }
                }
            }
        }
        if old.is_empty() {
            return false;
        }
        let places = self.after.all.iter().map(|(slot, _)| slot).zip(0..);
        let places: BySlot<usize> = places.collect();
        let edges = self.edges(rewired).into_iter().chain(old.iter().copied());
        let edges: Vec<_> = edges.map(|(from, to)| (places[from], places[to])).collect();
        let clusters = clusters(self.after.all.iter().count(), &edges);
        let is_on_loop = |(from, to): &(Slot, Slot)| {
            let [from, to] = [from, to].map(|slot| clusters[places[*slot]]);
            from.is_some() && from == to
        };
        old.iter().any(is_on_loop)
    }

    /// Finds the loops that old and new edges form together, and lets all that changes on them or
    /// behind them come only when the old edges have faded out. That also goes for what earlier edits
    /// have changed there, if it has not come yet.
    ///
    /// Before the edit, each node hears the music later by its old lag, and after it by its new one.
    /// So its old edges end one after the other as the last sound comes through, and its new ones
    /// begin as the first sound does. All that waits on one loop does so for the same gap. It is as
    /// long as it takes until no node has a new edge while its old ones can still be heard:
    ///
    /// Suppose that some edges form a loop at one moment. Then the loop has an old edge, followed by
    /// some that stay or none, and then by a new one. Behind an old edge that can still be heard the
    /// old edges can be heard all along the loop, as lags only grow along the edges of one graph. So
    /// they can still be heard at the node where the new one comes from. This one's own new edges
    /// have not begun, and those behind it begin no earlier. So nobody hears the new edge yet, and
    /// there is no such loop.
    fn break_loops(&self, rewired: &mut Vec<Rewired>) {
        // Another node under the same id takes the place of the one before it on a loop.
        let mut numbers = BTreeMap::new();
        let nodes = self.after.all.iter().map(|(slot, part)| {
            let next = numbers.len();
            (slot, *numbers.entry(part.id).or_insert(next))
        });
        let nodes: BySlot<usize> = nodes.collect();
        let edges = self.edges(rewired).into_iter();
        let edges: Vec<_> = edges.map(|(from, to)| (nodes[from], nodes[to])).collect();
        let clusters = clusters(numbers.len(), &edges);
        let cluster = |slot: Slot| clusters[nodes[slot]];
        let mut gaps = BTreeMap::new();
        for (id, number) in &numbers {
            let Some(cluster) = clusters[*number] else {
                continue;
            };
            let gap = gaps.entry(cluster).or_insert(self.second);
            let lags = [self.before, self.after].map(|parts| Some(parts.node(*id)?.lag));
            if let [Some(old), Some(new)] = lags {
                *gap = (old.saturating_sub(new) + self.second).max(*gap);
            }
        }
        let gap = |loops: &[usize]| loops.iter().map(|cluster| gaps[cluster]).max();

        let mut touched = BTreeSet::new();
        for new in &mut *rewired {
            let link = self.after.all[new.reader].link(new.place);
            let from = new.way.as_ref().map(|way| way.from.node);
            let ends = link
                .into_iter()
                .flat_map(|link| self.heard(new.reader, link));
            let ends = ends.chain(from).chain([new.reader]);
            let loops: Vec<_> = ends.filter_map(cluster).collect();
            new.gap = gap(&loops);
            touched.extend(loops);
        }
        if touched.is_empty() {
            return;
        }
        let mut others = Vec::new();
        let stay = self.after.all.iter();
        for (reader, part) in stay.filter(|(_, part)| part.leaves.is_none()) {
            for link in &part.links {
                let last = self.stages(reader, link).next();
                if self.is_changed(reader, link)
                    || last.is_some_and(|(_, stage)| stage == Stage::Whole)
                {
                    continue;
                }
                let ends = self.heard(reader, link).chain([reader]);
                let loops: Vec<_> = ends.filter_map(cluster).collect();
                others.push((reader, part, link.place, loops));
            }
        }
        // One that leads from a loop to another one touches that as well.
        loop {
            let is_touched = |own: &usize| touched.contains(own);
            let (next, rest): (Vec<_>, Vec<_>) = others
                .into_iter()
                .partition(|(.., loops)| loops.iter().any(is_touched));
            if next.is_empty() {
                break;
            }
            for (reader, part, place, loops) in next {
                rewired.push(Rewired {
                    reader,
                    place,
                    way: part.present(place).cloned(),
                    entrance: Entrance::Begins,
                    delay: part.lag,
                    gap: gap(&loops),
                });
                touched.extend(loops);
            }
            others = rest;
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
    /// How many samples after the edit the sound of its moment reaches the place.
    delay: u64,
    /// How many samples after that it begins, if it has to wait until what was there has faded out.
    gap: Option<u64>,
}

impl Rewired {
    /// How many samples after the edit it begins.
    fn begin(&self) -> u64 {
        self.delay + self.gap.unwrap_or(0)
    }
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
            delay: edge.delay,
            lag: checked.lags[edge.to],
        }
    }
}

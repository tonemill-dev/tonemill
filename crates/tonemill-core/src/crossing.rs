//! From one graph to the next: which places an edit changes, and when what leads there begins.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::edit::{Change, Checked, CheckedEdge, CheckedNode, Edit, EditNumber};
use crate::fade::length;
use crate::graph::{EdgeId, Graph, NodeId};
use crate::node::{Session, Signal};
use crate::nodes::{sink, source};
use crate::parameter::CheckedValue;
use crate::parts::{
    Accounts, Coming, Entrance, Fade, Gain, Lag, LinkPlace, Part, PartKind, Parts, Reach, Storing,
    Way,
};
use crate::schedule::loops::ShortDelay;
use crate::schedule::{Output, Slot, clusters};

/// What an edit exchanges although it was there before.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    /// Nodes that begin with the values that the edit brings.
    replaced: BTreeSet<NodeId>,
    /// Nodes that keep the values of those before them.
    renewed: BTreeSet<NodeId>,
    /// Those of them that begin as after silence.
    cleared: BTreeSet<NodeId>,
    edges: BTreeSet<EdgeId>,
    /// Parameters and gains that move, unless they are those of something new.
    values: BTreeSet<(NodeId, String, u32)>,
    gains: BTreeSet<EdgeId>,
    /// Whether an edge can lead from another node than before, or to another one, or what comes into a node leads
    /// on that did not before.
    leads_elsewhere: bool,
}

impl Touched {
    pub(crate) fn by(edit: &Edit) -> Self {
        let mut touched = Self::default();
        for change in &edit.changes {
            match change {
                Change::AddNode { id, .. } | Change::ReplaceNode { id, .. } => {
                    touched.replaced.insert(*id);
                }
                Change::ChangeSettings { id, .. } => {
                    touched.renewed.insert(*id);
                }
                Change::ClearNode { id } => {
                    touched.renewed.insert(*id);
                    touched.cleared.insert(*id);
                }
                Change::AddEdge { id, .. } | Change::ReplaceEdge { id, .. } => {
                    touched.edges.insert(*id);
                    touched.leads_elsewhere = true;
                }
                Change::AddGroup { group, .. } | Change::ReplaceGroup { group, .. } => {
                    touched.replaced.extend(group.graph.all_nodes().into_keys());
                    touched.edges.extend(group.graph.all_edges().into_keys());
                    touched.leads_elsewhere = true;
                }
                Change::ChangeValue {
                    id, name, place, ..
                } => {
                    touched.values.insert((*id, name.clone(), *place));
                }
                Change::ChangeGain { id, .. } => {
                    touched.gains.insert(*id);
                }
                Change::ChangeNames { .. } => touched.leads_elsewhere = true,
                Change::RemoveNode { .. }
                | Change::RemoveEdge { .. }
                | Change::RemoveGroup { .. }
                | Change::Move { .. }
                // What that exchanges follows from the graph before.
                | Change::ChangeLayouts { .. }
                | Change::ChangeText { .. } => {}
            }
        }
        touched
    }

    /// Looks for loop delays that go. What comes into the node in the place of one can lead on from then, which is
    /// a new way although no edge is new.
    pub(crate) fn find_ways_through(&mut self, before: &Checked, checked: &Checked) {
        let [before, after] = [before, checked].map(|checked| {
            let delays = checked.loop_delays.iter();
            let ids = delays.map(|(delay, _)| checked.nodes[delay.giver].id);
            ids.collect::<BTreeSet<_>>()
        });
        self.leads_elsewhere |= !before.is_subset(&after);
    }

    /// Adds nodes that the edit does not name. They keep their values.
    pub(crate) fn renew(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.renewed.extend(nodes);
    }

    /// Whether there has to be another node under this id.
    pub(crate) fn node(&self, id: NodeId) -> bool {
        self.replaced.contains(&id) || self.renewed.contains(&id)
    }

    /// Whether what the node under this id holds goes with the edit, even if it can hold the same
    /// afterwards.
    fn begins_anew(&self, id: NodeId) -> bool {
        self.replaced.contains(&id) || self.cleared.contains(&id)
    }

    /// Which nodes of a graph that follows another one are not there yet, by their places in it. Only
    /// the [parts](Parts::edited) say whether another loop delay is needed.
    pub(crate) fn fresh(&self, before: &Graph, checked: &Checked) -> Vec<bool> {
        let nodes = checked.nodes.iter();
        let mut is_fresh: Vec<_> = nodes.map(|node| self.node(node.id)).collect();
        // A source and a sink hold nothing, so that another one with the same layout is the same.
        let mut ends = checked.nodes.iter().zip(&is_fresh);
        if ends.any(|(node, is_fresh)| {
            *is_fresh && matches!(node.kind, PartKind::Source | PartKind::Sink)
        }) {
            let before = before.all_nodes();
            let nodes = checked.nodes.iter().zip(&checked.layouts);
            for ((node, layouts), is_fresh) in nodes.zip(&mut is_fresh) {
                let name = match node.kind {
                    PartKind::Node | PartKind::Giver | PartKind::Storer => continue,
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

/// An edit that fits a graph, and what it makes of that.
#[derive(Debug)]
pub(crate) struct Fitted {
    pub(crate) graph: Arc<Graph>,
    pub(crate) checked: Arc<Checked>,
    pub(crate) touched: Touched,
    /// Which nodes are not there yet, by their places in the graph.
    pub(crate) is_fresh: Vec<bool>,
    /// The nodes that it exchanges although it does not name them.
    pub(crate) renewed: Vec<NodeId>,
}

impl Fitted {
    /// Exchanges more nodes than the edit names. What a loop delay among them holds goes with it.
    pub(crate) fn renew(&mut self, nodes: &[NodeId]) {
        let named = |node: &&NodeId| self.touched.node(**node);
        self.renewed
            .extend(nodes.iter().filter(|node| !named(node)));
        self.renewed.sort_unstable();
        self.touched.renew(nodes.iter().copied());
        let delays = self.checked.loop_delays.iter();
        let delays = delays.map(|(delay, _)| self.checked.nodes[delay.giver].id);
        let delays = delays.filter(|delay| nodes.contains(delay));
        self.touched.cleared.extend(delays);
        for (node, is_fresh) in self.checked.nodes.iter().zip(&mut self.is_fresh) {
            *is_fresh |= self.renewed.binary_search(&node.id).is_ok();
        }
    }

    /// The nodes that have to be exchanged as well because effects have changed places, if the edit is
    /// made for this graph and nothing else fades.
    pub(crate) fn between_places(&self, before: &Checked, session: &Session) -> Vec<NodeId> {
        let step = step_of(session);
        let key = |place: usize| before.nodes[place].identity();
        let short = before.short_loop_delays(step);
        let short: Vec<_> = short.map(|delay| delay.map(key)).collect();
        if !self.can_close_loops(&short, step) {
            return Vec::new();
        }
        let edges = before.edges.iter().map(|edge| OldEdge {
            from: key(edge.from),
            to: key(edge.to),
            brings_sound: edge.signal == Signal::Audio,
        });
        let whole_steps = before.nodes.iter();
        let whole_steps = whole_steps.filter(|node| node.description.needs_whole_steps());
        let old = Old {
            edges: edges.collect(),
            short,
            whole_steps: whole_steps.map(CheckedNode::identity).collect(),
        };
        self.on_both_ways(|node| Some(node.identity()), old, step)
    }

    /// Whether there can be loops that are in neither graph, if these loop delays were short before.
    /// Without a new way that is so only if one gets shorter or longer.
    fn can_close_loops<K>(&self, short: &[ShortDelay<K>], step: u64) -> bool {
        let has_short = || self.checked.short_loop_delays(step).next().is_some();
        self.touched.leads_elsewhere || !short.is_empty() || has_short()
    }

    /// The nodes that stay so far, but are on a loop if these old edges and those of the graph are taken
    /// together. If they are exchanged, the old ones hear only old nodes there and the new ones only
    /// new nodes, and no such loop is left.
    ///
    /// Some of them can stay nevertheless: those that hear notes and to which no sound leads, neither
    /// before nor after, such as an instrument, as its notes would end otherwise. One after the other
    /// stays if that [closes no loop](Shared::can_have).
    ///
    /// An effect does not, even if all others there are exchanged in any case: its old way out would
    /// give what comes in by the new one, without the effect that was there before. So a new node counts
    /// as the one in whose place it comes, which the first argument finds among the old ones. It has to
    /// be of the same kind: nothing goes through a source, a sink or a half of a loop delay, so an effect
    /// that takes the place of one is on no way with it.
    ///
    /// A loop can go through a loop delay. If that is shorter than a control step, no node there can
    /// need whole ones, which the check of a graph sees to. But old and new edges can bring such a node
    /// and such a loop delay together. Then everything there is exchanged, also the loop delays, so
    /// that nothing is on both ways.
    fn on_both_ways<K: Ord>(
        &self,
        find: impl Fn(&CheckedNode) -> Option<K>,
        old: Old<K>,
        step: u64,
    ) -> Vec<NodeId> {
        let nodes = self.checked.nodes.iter();
        let nodes = nodes.zip(0..);
        let known = nodes.filter_map(|(node, place)| Some((find(node)?, place)));
        let mut places: BTreeMap<K, usize> = known.collect();
        let count = self.checked.nodes.len();
        let mut place_of = |node| {
            let next = count + places.len();
            *places.entry(node).or_insert(next)
        };
        let (mut old_ways, mut hears_sound) = (Vec::new(), BTreeSet::new());
        for edge in old.edges {
            let (from, to) = (place_of(edge.from), place_of(edge.to));
            hears_sound.extend(edge.brings_sound.then_some(to));
            old_ways.push((from, to));
        }
        let new = || self.checked.edges.iter();
        let sounds = new().filter(|edge| edge.signal == Signal::Audio);
        hears_sound.extend(sounds.map(|edge| edge.to));
        let ways = [old_ways, new().map(|edge| (edge.from, edge.to)).collect()];

        let short = old.short.into_iter();
        let mut short: Vec<_> = short.map(|delay| delay.map(&mut place_of)).collect();
        short.extend(self.checked.short_loop_delays(step));
        let mut whole_steps: Vec<_> = old.whole_steps.into_iter().map(&mut place_of).collect();
        let nodes = self.checked.nodes.iter().zip(0..);
        let own = nodes.filter(|(node, _)| node.description.needs_whole_steps());
        whole_steps.extend(own.map(|(_, place)| place));

        let count = count + places.len();
        let clusters = clusters(count, &ways.concat());
        let mixed = mixed(count, ways.concat(), &short, &whole_steps);
        // What a loop delay holds stays also with another length.
        let is_there = |node: &CheckedNode, is_fresh: bool| match node.kind {
            PartKind::Giver => !self.touched.begins_anew(node.id),
            _ => !is_fresh,
        };
        let nodes = self.checked.nodes.iter().zip(&self.is_fresh).enumerate();
        let old = nodes.filter(|(_, (node, is_fresh))| is_there(node, **is_fresh));
        let mut shared = Shared::new(&ways, &clusters);
        let exchanged = old.filter(|(place, (node, _))| {
            let can_stay = node.description.hears_notes() && !hears_sound.contains(place);
            mixed[*place] || clusters[*place].is_some() && !(can_stay && shared.can_have(*place))
        });
        let mut exchanged: Vec<_> = exchanged.map(|(_, (node, _))| node.id).collect();
        // Both halves of a loop delay have the same id.
        exchanged.sort_unstable();
        exchanged.dedup();
        exchanged
    }
}

/// An edge from before an edit, between nodes under any names.
struct OldEdge<K> {
    from: K,
    to: K,
    brings_sound: bool,
}

/// The nodes on loops of old and new edges that stay. All others there are two: the old one hears only old
/// nodes, and the new one only new nodes.
struct Shared {
    /// Where the old edges lead from each node, and where the new ones do.
    ways: [Vec<Vec<usize>>; 2],
    /// Whether a node stays.
    stays: Vec<bool>,
    /// How many edges the search may still look at.
    left: usize,
}

impl Shared {
    /// So many edges are looked at in less than a millisecond. Where that is not enough, the last nodes do
    /// not stay.
    const MOST_LOOKS: usize = 100_000;

    /// None of the nodes in these clusters stays yet. A way from one to another is on no loop.
    fn new(ways: &[Vec<(usize, usize)>; 2], clusters: &[Option<usize>]) -> Self {
        let ways = ways.each_ref().map(|edges| {
            let mut next = vec![Vec::new(); clusters.len()];
            for &(from, to) in edges {
                if clusters[from].is_some() && clusters[from] == clusters[to] {
                    next[from].push(to);
                }
            }
            next
        });
        Self {
            ways,
            stays: vec![false; clusters.len()],
            left: Self::MOST_LOOKS,
        }
    }

    /// Lets a node stay, unless something that goes out of it by an old edge would come back by a new one,
    /// or the other way around, through others that stay.
    fn can_have(&mut self, node: usize) -> bool {
        let mut is_seen = vec![[false; 2]; self.stays.len()];
        let mut left = vec![(node, 0), (node, 1)];
        while let Some((from, way)) = left.pop() {
            for &to in &self.ways[way][from] {
                if to == node || self.left == 0 {
                    return false;
                }
                self.left -= 1;
                for next in [way, 1 - way] {
                    let leads_there = next == way || self.stays[to];
                    if leads_there && !std::mem::replace(&mut is_seen[to][next], true) {
                        left.push((to, next));
                    }
                }
            }
        }
        self.stays[node] = true;
        true
    }
}

/// What is there before an edit, under any names.
struct Old<K> {
    edges: Vec<OldEdge<K>>,
    short: Vec<ShortDelay<K>>,
    /// The nodes that need whole control steps.
    whole_steps: Vec<K>,
}

/// Which of so many nodes are on a loop with a node that needs whole control steps and a loop delay that
/// is shorter than that.
fn mixed(
    count: usize,
    mut edges: Vec<(usize, usize)>,
    short: &[ShortDelay<usize>],
    whole_steps: &[usize],
) -> Vec<bool> {
    if short.is_empty() {
        return vec![false; count];
    }
    edges.extend(short.iter().map(|delay| (delay.storer, delay.giver)));
    let clusters = clusters(count, &edges);
    // Only the other half hears the one that stores, so that is on a loop together with it.
    let delays = short.iter().filter_map(|delay| clusters[delay.storer]);
    let delays: BTreeSet<_> = delays.collect();
    let nodes = whole_steps.iter().filter_map(|node| clusters[*node]);
    let mixed: BTreeSet<_> = nodes.filter(|own| delays.contains(own)).collect();
    let is_mixed = |own: Option<usize>| own.is_some_and(|own| mixed.contains(&own));
    clusters.into_iter().map(is_mixed).collect()
}

/// A new node that [goes on from](crate::node::Node::go_on_from) another one until its input has faded
/// in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Heir {
    pub(crate) old: Slot,
    pub(crate) new: Slot,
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
    /// What the edit itself moves.
    pub(crate) moved: Vec<(Slot, CheckedValue)>,
    /// The new nodes that go on from others.
    pub(crate) heirs: Vec<Heir>,
    /// When it applies, as far as the control side can tell.
    pub(crate) fade: Fade,
    /// How many samples after that its first fade begins, and its last one is over.
    pub(crate) fades: Range<u64>,
    /// How far anybody looked back before it, and after all earlier fades. Which of both the audio
    /// side has by then is not known.
    pub(crate) before: [Reach; 2],
}

impl Parts {
    /// The nodes that an edit has to exchange as well if it applies at this sample, as something that still
    /// fades by then goes the other way.
    ///
    /// All that has faded out by the beginning of the control step counts as gone.
    pub(crate) fn between_places(
        &self,
        fitted: &Fitted,
        sample: u64,
        session: &Session,
    ) -> Vec<NodeId> {
        let step = step_of(session);
        let short: Vec<_> = self.all.short_loop_delays(step).collect();
        if !fitted.can_close_loops(&short, step) {
            return Vec::new();
        }
        let (start, length) = (sample - sample % step, length(session));
        let edges = self.all.iter().flat_map(|(reader, part)| {
            let layers = part.links.iter();
            let layers = layers.flat_map(move |link| link.remaining(start, length));
            let ways = layers.filter_map(|layer| layer.way.as_ref());
            ways.map(move |way| OldEdge {
                from: way.from.node,
                to: reader,
                brings_sound: way.layout.is_some(),
            })
        });
        let needs_whole_steps = |part: &Part| part.description.needs_whole_steps();
        let whole_steps = self.all.iter().filter(|(_, part)| needs_whole_steps(part));
        let old = Old {
            edges: edges.collect(),
            short,
            whole_steps: whole_steps.map(|(slot, _)| slot).collect(),
        };
        let find = |node: &CheckedNode| {
            let slot = *self.nodes.get(&node.key())?;
            (self.all[slot].identity() == node.identity()).then_some(slot)
        };
        fitted.on_both_ways(find, old, step)
    }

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
        let mut is_fresh = is_fresh.clone();
        self.refresh_loop_delays(checked, touched, &mut is_fresh);
        let is_known = |edge: &&CheckedEdge| {
            let before = self.edges.get(&edge.id);
            before.is_some_and(|gain| gain.unit == edge.gain_unit)
                && !touched.edges.contains(&edge.id)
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
            moved: Vec::new(),
            heirs: Vec::new(),
            fade,
            fades: 0..0,
            before: [self.reach.clone(), self.rest.clone()],
        };
        // In the order in which they run, so that they lie in this order as well.
        for &place in &checked.order {
            let node = &checked.nodes[place];
            let lag = checked.lags[place];
            if !is_fresh[place] {
                let slot = self.nodes[&node.key()];
                edited.parts.nodes.insert(node.key(), slot);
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
                storing: None,
            };
            if let Some(before) = self.node(node.key()) {
                if !touched.replaced.contains(&node.id) {
                    edited.keep_values(before, &part);
                }
            }
            let slot = accounts.rooms.nodes.take_one();
            let takes_over = node.kind == PartKind::Node
                && !touched.replaced.contains(&node.id)
                && !touched.cleared.contains(&node.id);
            if let Some(&old) = self.nodes.get(&node.key()).filter(|_| takes_over) {
                let new = slot;
                edited.heirs.push(Heir { old, new });
            }
            edited.parts.all.insert(slot, Arc::new(part));
            edited.parts.nodes.insert(node.key(), slot);
            edited.fresh.push((place, slot));
        }
        for (delay, holding) in &checked.loop_delays {
            let [giver, storer] = [delay.giver, delay.storer];
            let [giver, storer] = [giver, storer].map(|place| checked.nodes[place].key());
            let [giver, storer] = [giver, storer].map(|key| edited.parts.nodes[&key]);
            let storing = Storing {
                giver,
                samples: holding.samples,
            };
            let part = edited.parts.all.get_mut(storer).expect("it was added");
            if part.storing != Some(storing) {
                Arc::make_mut(part).storing = Some(storing);
            }
        }
        edited.place_gains(self, checked, is_known, accounts);
        edited.move_values(checked, touched);
        edited.connect(self, checked, &is_fresh, session);
        edited.parts.find_reach(self, edited.fade.edit);
        edited
    }

    /// Finds out which halves of loop delays have to be others.
    ///
    /// What a loop delay holds stays unless the edit takes it away. Where something comes out is fixed
    /// when it is stored, so a loop delay with another length, or in a loop with another latency, gets
    /// only another half that stores. This one begins at the same place of the music at which the one
    /// before it ends. So everything is stored once, whatever changes.
    fn refresh_loop_delays(&self, checked: &Checked, touched: &Touched, is_fresh: &mut [bool]) {
        for (delay, holding) in &checked.loop_delays {
            let part = |place: usize| self.node(checked.nodes[place].key());
            let (giver, layouts) = (&checked.nodes[delay.giver], &checked.layouts[delay.giver]);
            let stays = part(delay.giver).filter(|part| {
                part.kind == giver.kind
                    && part.description == giver.description
                    && part.layouts == *layouts
                    && !touched.begins_anew(giver.id)
            });
            is_fresh[delay.giver] = stays.is_none();
            let is_same = part(delay.storer).is_some_and(|part| {
                let samples = part.storing.map(|storing| storing.samples);
                part.lag == checked.lags[delay.storer] && samples == Some(holding.samples)
            });
            is_fresh[delay.storer] = stays.is_none() || !is_same;
        }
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

    /// Finds what the edit itself moves. What begins with it has these values anyway.
    fn move_values(&mut self, checked: &Checked, touched: &Touched) {
        for (id, name, place) in &touched.values {
            let Some(node) = checked.node(*id) else {
                continue;
            };
            if touched.replaced.contains(id) {
                continue;
            }
            let parameters = node.description.parameters();
            // With other settings, it can be gone.
            let own = parameters.position_by_name(name, *place);
            let value = node.values.by_name(name, *place);
            if let (Some(own), Some(value)) = (own, value) {
                let part = &self.parts.all[self.parts.nodes[&node.key()]];
                let slot = part.parameters.iter().nth(own).expect("each has a place");
                let value = parameters.check(name, *place, value);
                self.moved.push((slot, value.expect("it was checked")));
            }
        }
        let edges = checked.edges.iter();
        for edge in edges.filter(|edge| touched.gains.contains(&edge.id)) {
            self.moved
                .push((self.parts.edges[&edge.id].slot, edge.gain));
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
    /// Effects that change places are other nodes by now, so that old and new edges form no loops together.
    fn connect(&mut self, before: &Parts, checked: &Checked, is_fresh: &[bool], session: &Session) {
        let mut edges_to = vec![Vec::new(); checked.nodes.len()];
        for edge in &checked.edges {
            edges_to[edge.to].push(edge);
        }
        let gone = before.nodes.iter();
        let gone = gone.filter(|(id, slot)| self.parts.nodes.get(id) != Some(slot));
        let gone: Vec<_> = gone.map(|(_, slot)| *slot).collect();
        let passes_on = passes_on(checked, &edges_to, is_fresh);
        let enters = |edge: &CheckedEdge| enters(edge, checked, is_fresh, &passes_on);
        let mut rewired = self.changes(before, &gone, checked, &edges_to, enters);
        if self.fade.edit == EditNumber::FIRST {
            self.start_softly(&mut rewired);
        }
        let begins = || rewired.iter().map(|new| new.delay);
        // CV has one value at a time, so what is stored later takes the place of what was before it.
        let stored = gone.iter().map(|slot| &self.parts.all[*slot]);
        let stored = stored.filter(|part| part.stores_cv()).map(|part| part.lag);
        let last = begins().chain(stored).max().unwrap_or(0);
        self.fades = begins().min().unwrap_or(0)..last + length(session);
        // What an earlier edit has begun goes on until it is over.
        self.parts.over = self.parts.over.max(self.fade.sample + self.fades.end);
        self.set_lags(before);
        for slot in gone {
            let part = self.parts.all.get_mut(slot).expect("it was in the graph");
            Arc::make_mut(part).leaves = Some(self.fade.edit);
        }
        for rewired in rewired {
            self.rewire(rewired);
        }
    }

    /// Lets each node hear the music later by as much as it has to from now on, beginning when the
    /// sound of the edit's moment reaches it.
    fn set_lags(&mut self, before: &Parts) {
        for &slot in self.parts.nodes.values() {
            let old = before.all.get(slot).map(|part| part.lag);
            let lag = self.parts.all[slot].lag;
            if old == Some(lag) {
                continue;
            }
            let stores = self.parts.all[slot].kind == PartKind::Storer;
            let part = self.parts.all.get_mut(slot).expect("it is in the graph");
            let lags = &mut Arc::make_mut(part).lags;
            let came = lags.last().and_then(|last| last.coming);
            let is_new = old.is_none();
            // Without latency, a new node hears the music as it is from its first step on. But what a loop
            // delay stores counts from the edit on.
            let coming = (!is_new || lag > 0 || stores).then_some(Coming {
                fade: self.fade,
                delay: lag,
                entrance: if is_new {
                    Entrance::WasThere
                } else {
                    Entrance::Fades.after(came)
                },
                brings_forward: false,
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
                // If the lag falls, what was taken away before that can end earlier as well. That depends on
                // when both edits apply, so the audio side finds it out.
                let last = part.link(place).and_then(|link| link.layers.last());
                let brings_forward = way.is_none()
                    && part.lag < before.lag(reader)
                    && last.is_some_and(|last| last.way.is_none() && last.coming.is_some());
                if part.present(place) != way.as_ref() || brings_forward {
                    changes.push(Rewired {
                        reader,
                        place,
                        way,
                        entrance,
                        delay: part.lag,
                        brings_forward,
                    });
                }
            }
        };
        // A sink gives its sound away, and so does the half of a loop delay that stores. All others have
        // readers that let them fade out.
        let gives_away = |part: &Part| {
            part.kind == PartKind::Sink || part.kind == PartKind::Storer && !part.stores_cv()
        };
        for &reader in gone {
            if gives_away(&self.parts.all[reader]) {
                compare(reader, BTreeMap::new());
            }
        }
        for (edges, node) in edges_to.iter().zip(&checked.nodes) {
            let ways = edges.iter().map(|edge| {
                let way = self.parts.way(edge, checked);
                (edge.place, (way, enters(edge)))
            });
            compare(self.parts.nodes[&node.key()], ways.collect());
        }
        // Those that earlier edits have replaced fade out by this one as well. Together with what comes,
        // they would be too loud otherwise.
        let replaced = gone.iter().map(|slot| &*self.parts.all[*slot]);
        let replaced = replaced.filter(|part| gives_away(part));
        let replaced: BTreeSet<_> = replaced.map(Part::key).collect();
        for (reader, part) in self.parts.all.iter() {
            let leaves = part.leaves.is_some() && replaced.contains(&part.key());
            if leaves && gives_away(part) {
                changes.extend(part.links.iter().map(|link| Rewired {
                    reader,
                    place: link.place,
                    way: None,
                    entrance: Entrance::Fades,
                    delay: part.lag,
                    brings_forward: false,
                }));
            }
        }
        changes
    }

    /// Leads another edge, or none, to a place.
    fn rewire(&mut self, new: Rewired) {
        let fade = self.fade;
        let part = self.parts.all.get_mut(new.reader);
        let part = Arc::make_mut(part.expect("it was found before"));
        let link = part.link_mut(new.place);
        let last = link.layers.last().and_then(|last| last.coming);
        let entrance = new.entrance.after(last);
        let delay = new.delay;
        let coming = Coming {
            fade,
            delay,
            entrance,
            brings_forward: new.brings_forward,
        };
        link.push(new.way, coming);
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
    /// Nothing led there before this edit either; it only lets the end of what was there [come
    /// sooner](Coming::brings_forward).
    brings_forward: bool,
}

/// Which of the new nodes hear sound that was there before them, also through others. What an input
/// [only listens](NodeDescription::only_listens) to does not count.
fn passes_on(checked: &Checked, edges_to: &[Vec<&CheckedEdge>], is_fresh: &[bool]) -> Vec<bool> {
    let mut passes_on = vec![false; checked.nodes.len()];
    loop {
        for &place in checked.order.iter().filter(|place| is_fresh[**place]) {
            passes_on[place] |= edges_to[place].iter().any(|edge| {
                let was_there =
                    !is_fresh[edge.from] || checked.nodes[edge.from].kind == PartKind::Source;
                is_heard(edge, checked) && (was_there || passes_on[edge.from])
            });
        }
        // Only a loop delay can lead back to nodes that come before it.
        let mut is_known = true;
        for (delay, _) in &checked.loop_delays {
            if is_fresh[delay.giver] && passes_on[delay.storer] && !passes_on[delay.giver] {
                (passes_on[delay.giver], is_known) = (true, false);
            }
        }
        if is_known {
            return passes_on;
        }
    }
}

/// Whether an edge brings sound that its reader does not only listen to.
fn is_heard(edge: &CheckedEdge, checked: &Checked) -> bool {
    match edge.place {
        LinkPlace::Audio { input, .. } => !checked.nodes[edge.to].description.only_listens(input),
        _ => false,
    }
}

/// How an edge of a graph begins to be heard, whose nodes are partly new.
fn enters(
    edge: &CheckedEdge,
    checked: &Checked,
    is_fresh: &[bool],
    passes_on: &[bool],
) -> Entrance {
    let (from, to) = (&checked.nodes[edge.from], &checked.nodes[edge.to]);
    let is_for_new = is_fresh[edge.to] && to.kind != PartKind::Sink;
    if edge.signal != Signal::Audio {
        return if is_for_new {
            Entrance::WasThere
        } else {
            Entrance::Fades
        };
    }
    // What a source brings was there before the source.
    if is_fresh[edge.from] && from.kind != PartKind::Source {
        if passes_on[edge.from] {
            Entrance::PassesOn
        } else {
            Entrance::Begins
        }
    } else if is_for_new && !is_heard(edge, checked) {
        // Nobody hears it there.
        Entrance::AtOnce
    } else {
        Entrance::Fades
    }
}

impl Parts {
    /// An edge of the graph as the audio side has it.
    fn way(&self, edge: &CheckedEdge, checked: &Checked) -> Way {
        let node = self.nodes[&checked.nodes[edge.from].key()];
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

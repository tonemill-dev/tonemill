//! From one graph to the next: which places an edit changes, and when what leads there begins.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::edit::{Change, Checked, CheckedEdge, Edit, EditNumber};
use crate::fade::length;
use crate::graph::{EdgeId, EndKind, Graph, Index, NodeId, Target};
use crate::node::{Session, Signal};
use crate::nodes::{sink, source};
use crate::parts::{
    Accounts, Coming, Entrance, Fade, Gain, Lag, LinkPlace, Part, PartKind, Parts, Reach, Way,
};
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
    /// Whether an edge can lead from another node than before, or to another one.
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
                Change::RemoveNode { .. }
                | Change::RemoveEdge { .. }
                | Change::RemoveGroup { .. } => {}
            }
        }
        touched
    }

    /// Adds nodes that the edit does not name. They keep their values.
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

impl Fitted {
    /// Exchanges more nodes than the edit names.
    pub(crate) fn renew(&mut self, nodes: &[NodeId]) {
        self.touched.renew(nodes.iter().copied());
        self.renewed.extend(nodes);
        self.renewed.sort_unstable();
        for (node, is_fresh) in self.checked.nodes.iter().zip(&mut self.is_fresh) {
            *is_fresh |= self.renewed.binary_search(&node.id).is_ok();
        }
    }

    /// The nodes that have to be exchanged as well because effects have changed places, if the edit is
    /// made for this graph and nothing else fades.
    pub(crate) fn between_places(&self, before: &Graph) -> Vec<NodeId> {
        if !self.touched.leads_elsewhere {
            return Vec::new();
        }
        let index = Index::new(before);
        // One that stays has the inputs that it had.
        let nodes = self.checked.nodes.iter().map(|node| (node.id, node));
        let nodes: BTreeMap<_, _> = nodes.collect();
        let edges = index.edges.values().filter_map(|edge| {
            let (from, _) = index.resolve(&edge.from, EndKind::Output)?;
            let (to, input) = index.resolve(edge.to.end(), edge.to.kind())?;
            let node = nodes.get(&to).filter(|node| node.description.hears_notes());
            let mut inputs = node.into_iter().flat_map(|node| node.description.inputs());
            let brings_sound = matches!(edge.to, Target::Input { .. })
                && inputs.any(|own| own.name == input && own.signal == Signal::Audio);
            Some(OldEdge {
                from,
                to,
                brings_sound,
            })
        });
        self.on_both_ways(Some, edges)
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
    /// as the one in whose place it comes, which the first argument finds among the old ones.
    fn on_both_ways<K: Ord>(
        &self,
        find: impl Fn(NodeId) -> Option<K>,
        old: impl Iterator<Item = OldEdge<K>>,
    ) -> Vec<NodeId> {
        let nodes = self.checked.nodes.iter();
        let nodes = nodes.zip(0..);
        let known = nodes.filter_map(|(node, place)| Some((find(node.id)?, place)));
        let mut places: BTreeMap<K, usize> = known.collect();
        let count = self.checked.nodes.len();
        let mut place_of = |node| {
            let next = count + places.len();
            *places.entry(node).or_insert(next)
        };
        let (mut old_ways, mut hears_sound) = (Vec::new(), BTreeSet::new());
        for edge in old {
            let (from, to) = (place_of(edge.from), place_of(edge.to));
            hears_sound.extend(edge.brings_sound.then_some(to));
            old_ways.push((from, to));
        }
        let new = || self.checked.edges.iter();
        let sounds = new().filter(|edge| edge.signal == Signal::Audio);
        hears_sound.extend(sounds.map(|edge| edge.to));
        let ways = [old_ways, new().map(|edge| (edge.from, edge.to)).collect()];
        let clusters = clusters(count + places.len(), &ways.concat());
        let nodes = self.checked.nodes.iter().zip(&self.is_fresh).enumerate();
        let old = nodes.filter(|(_, (_, is_fresh))| !**is_fresh);
        let on_loops = old.filter(|(place, _)| clusters[*place].is_some());
        let mut shared = Shared::new(&ways, &clusters);
        let exchanged = on_loops.filter(|(place, (node, _))| {
            let can_stay = node.description.hears_notes() && !hears_sound.contains(place);
            !(can_stay && shared.can_have(*place))
        });
        exchanged.map(|(_, (node, _))| node.id).collect()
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
        if !fitted.touched.leads_elsewhere {
            return Vec::new();
        }
        let (start, length) = (sample - sample % step_of(session), length(session));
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
        fitted.on_both_ways(|id| self.nodes.get(&id).copied(), edges)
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
            let takes_over = node.kind == PartKind::Node
                && !touched.replaced.contains(&node.id)
                && !touched.cleared.contains(&node.id);
            if let Some(&old) = self.nodes.get(&node.id).filter(|_| takes_over) {
                let new = slot;
                edited.heirs.push(Heir { old, new });
            }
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
        let last = begins().max().unwrap_or(0);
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
            let coming = (!is_new || lag > 0).then_some(Coming {
                fade: self.fade,
                delay: lag,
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
    fn rewire(&mut self, new: Rewired) {
        let fade = self.fade;
        let part = self.parts.all.get_mut(new.reader);
        let part = Arc::make_mut(part.expect("it was found before"));
        let link = part.link_mut(new.place);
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
        let delay = new.delay;
        let coming = Coming {
            fade,
            delay,
            entrance,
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
}

/// Which of the new nodes hear sound that was there before them, also through others. What an input
/// [only listens](NodeDescription::only_listens) to does not count.
fn passes_on(checked: &Checked, edges_to: &[Vec<&CheckedEdge>], is_fresh: &[bool]) -> Vec<bool> {
    let mut passes_on = vec![false; checked.nodes.len()];
    for &place in checked.order.iter().filter(|place| is_fresh[**place]) {
        passes_on[place] = edges_to[place].iter().any(|edge| {
            let was_there =
                !is_fresh[edge.from] || checked.nodes[edge.from].kind == PartKind::Source;
            is_heard(edge, checked) && (was_there || passes_on[edge.from])
        });
    }
    passes_on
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
    let is_for_new = is_fresh[edge.to] && to.kind == PartKind::Node;
    if edge.signal != Signal::Audio {
        return if is_for_new {
            Entrance::WasThere
        } else {
            Entrance::Fades
        };
    }
    // What a source brings was there before the source.
    if is_fresh[edge.from] && from.kind == PartKind::Node {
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

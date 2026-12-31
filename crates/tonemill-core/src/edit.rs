//! Changes of a graph as data, and why the core refuses a graph.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use tracing::debug;

use crate::condition::{Condition, Lengthening, Phase};
use crate::crossing::step_of;
use crate::graph::{
    CvAction, Edge, EdgeId, End, EndKind, Graph, Group, GroupId, Id, Index, NodeId, NodeSpec,
    Target,
};
use crate::layouts::{ConflictKind, Sender, Taker, Way, find};
use crate::live::Stand;
use crate::node::{
    Channels, EndDescription, EndLayouts, NodeDescription, NodeError, NodeLayouts, Session, Signal,
};
use crate::parameter::{CheckedValue, Key, Value, ValueError, ValueType, Values, ValuesError};
use crate::parts::{LinkPlace, PartKey, PartKind};
use crate::past::held::{Held, StoredValue, steps_to_hold};
use crate::past::{Taken, events_for, steps_for};
use crate::profile::ShortestLoopDelay;
use crate::registry::{Make, Registry, TypeError};
use crate::schedule::loops::{self, Halves, Holding, LinedUp, LoopRules, ShortDelay};
use crate::schedule::{self, GAIN, NotePlace};
use crate::unit::Unit;
use crate::{ControlStep, Flicks, Layout, Layouts, NoteEvent, Sample};

/// Changes of a graph that belong together: all of them are made, or none.
///
/// ```
/// use tonemill_core::edit::{Change, Edit};
/// use tonemill_core::SampleRate;
/// use tonemill_core::graph::{Graph, NodeId, NodeSpec};
/// use tonemill_core::node::Session;
/// use tonemill_core::registry::Registry;
///
/// let types = Registry::<f32>::new();
/// let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
/// let id = NodeId::new(0x5bd1_e995_9d1b_54a3);
/// let edit = Edit::new([Change::AddNode { id, node: NodeSpec::new("sink"), group: None }]);
/// let mut graph = Graph::default();
/// edit.apply(&mut graph, &types, &session)?;
/// // The id is in use, and the graph stays as it is.
/// assert!(edit.apply(&mut graph, &types, &session).is_err());
/// assert_eq!(graph.nodes.len(), 1);
/// # Ok::<(), tonemill_core::edit::Refusals>(())
/// ```
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Edit {
    /// What changes, one after the other.
    pub changes: Vec<Change>,
}

/// Which edit it is, of those that were sent to a core. A later one has a higher number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EditNumber(u64);

impl EditNumber {
    /// That of the edit that leads to the first graph. The application knows nothing of it.
    pub(crate) const FIRST: Self = Self(0);

    pub(crate) const fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EditNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One change of a graph.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Change {
    /// Adds a node. It begins as after silence, also if one with this id was there before.
    AddNode {
        /// Its id.
        id: NodeId,
        /// What it is.
        node: NodeSpec,
        /// The group that is to hold it, if any.
        group: Option<GroupId>,
    },
    /// Puts another node in the place of one, with the values that it brings. The edges stay.
    ReplaceNode {
        /// The id of both.
        id: NodeId,
        /// What it is from here on.
        node: NodeSpec,
    },
    /// Removes a node, the edges that lead to it or from it, and the names that groups give to
    /// what it has.
    RemoveNode {
        /// Its id.
        id: NodeId,
    },
    /// Gives a node these settings instead of all that it had. It keeps the present values of its
    /// parameters.
    ChangeSettings {
        /// The node.
        id: NodeId,
        /// All its settings. What is missing takes its default.
        settings: Values,
    },
    /// Gives a node the [layouts](NodeSpec::layouts) that it keeps where no sound reaches it. If it had
    /// others, it is exchanged as if a setting had changed. Where sound reaches it, what arrives counts,
    /// and this changes nothing.
    ChangeLayouts {
        /// The node.
        id: NodeId,
        /// The layouts.
        layouts: NodeLayouts,
    },
    /// Moves a parameter to a value at the time of the edit, as if it was
    /// [sent](crate::control::ControlSide::send_value) for that time. The graph holds it as the first
    /// value from here on. The node stays.
    ChangeValue {
        /// The node.
        id: NodeId,
        /// The name of the parameter.
        name: String,
        /// Its [place](crate::parameter::Key::at), if it repeats.
        place: u32,
        /// The value. With `None` it takes its default, and the graph holds none.
        value: Option<Value>,
    },
    /// Lets a node start again from silence. It keeps its settings and the present values of its
    /// parameters.
    ///
    /// What it knew of the sound is gone too. A compressor has to find the level again, so it lets
    /// more through for as long as its attack takes.
    ClearNode {
        /// The node.
        id: NodeId,
    },
    /// Adds an edge.
    AddEdge {
        /// Its id.
        id: EdgeId,
        /// What it is.
        edge: Edge,
        /// The group that is to hold it, if any.
        group: Option<GroupId>,
    },
    /// Puts another edge in the place of one.
    ReplaceEdge {
        /// The id of both.
        id: EdgeId,
        /// What it is from here on.
        edge: Edge,
    },
    /// Moves the gain of an edge at the time of the edit, as if it was
    /// [sent](crate::control::ControlSide::send_gain) for that time. The graph holds it as the first
    /// gain from here on. The edge stays.
    ChangeGain {
        /// The edge.
        id: EdgeId,
        /// The gain.
        gain: Value,
    },
    /// Removes an edge.
    RemoveEdge {
        /// Its id.
        id: EdgeId,
    },
    /// Adds a group with all that it holds.
    AddGroup {
        /// Its id.
        id: GroupId,
        /// What it is.
        group: Group,
        /// The group that is to hold it, if any.
        parent: Option<GroupId>,
    },
    /// Puts another group in the place of one, with all that it holds. The edges outside stay.
    ReplaceGroup {
        /// The id of both.
        id: GroupId,
        /// What it is from here on.
        group: Group,
    },
    /// Gives a group these names instead of all that it had. What it holds stays.
    ChangeNames {
        /// The group.
        id: GroupId,
        /// All its inputs.
        inputs: BTreeMap<String, End>,
        /// All its outputs.
        outputs: BTreeMap<String, End>,
        /// All its parameters.
        parameters: BTreeMap<String, End>,
    },
    /// Removes a group with all that it holds, and what leads there as for a node.
    RemoveGroup {
        /// Its id.
        id: GroupId,
    },
    /// Brings a node, an edge or a group with all that it holds into another group, or out of all of
    /// them. It stays what it is, and nobody hears anything of that.
    ///
    /// Unlike a removal, a move leaves a group's name for it in place. The edit is refused unless it also
    /// gives that group [other names](Self::ChangeNames).
    Move {
        /// What is moved.
        id: Id,
        /// The group that is to hold it, if any.
        group: Option<GroupId>,
    },
    /// Gives a node, an edge or a group another text.
    ChangeText {
        /// What it is about.
        id: Id,
        /// The text.
        text: String,
    },
}

impl Edit {
    /// These changes, one after the other.
    #[must_use]
    pub fn new(changes: impl Into<Vec<Change>>) -> Self {
        Self {
            changes: changes.into(),
        }
    }

    /// Applies the changes to a graph, as a core with these node types does in this session. The
    /// graph then holds the [layouts](NodeSpec::layouts) that its nodes got. An edit without changes
    /// adds them to a graph that has none.
    ///
    /// # Errors
    ///
    /// If something is to be added under an id that is in use, if something that is to change is not
    /// there, or if the core would [refuse](Graph::check) the graph that comes of it. The error has
    /// all reasons, and the graph stays as it is.
    pub fn apply<S: Sample>(
        &self,
        graph: &mut Graph,
        types: &Registry<S>,
        session: &Session,
    ) -> Result<(), Refusals> {
        let mut edited = self.applied(graph)?;
        let (checked, _) = Checked::new(&edited, types, session)?;
        self.check_values_taken_away(graph, &checked)?;
        checked.keep_layouts(&mut edited);
        *graph = edited;
        Ok(())
    }

    /// The nodes to which it gives layouts.
    pub(crate) fn given_layouts(&self) -> impl Iterator<Item = NodeId> {
        self.changes.iter().filter_map(|change| match change {
            Change::ChangeLayouts { id, .. } => Some(*id),
            _ => None,
        })
    }

    /// The graph that comes of another one. Nobody knows yet whether it makes sense.
    pub(crate) fn applied(&self, graph: &Graph) -> Result<Graph, Refusals> {
        let mut edited = graph.clone();
        // To remove something, the whole graph is looked through. So what goes in a row goes together.
        let is_removal = |change: &Change| change.removed().is_some();
        let runs = self.changes.chunk_by(|a, b| is_removal(a) && is_removal(b));
        let refusals = runs.flat_map(|run| {
            let done = if let [change] = run {
                change.apply(&mut edited)
            } else {
                let ids: Vec<_> = run.iter().filter_map(Change::removed).collect();
                refuse(remove(&mut edited, &ids).into_iter().map(Refusal::NotThere))
            };
            done.err().into_iter().flatten()
        });
        Refusals::unless_empty(refusals.collect())?;
        Ok(edited)
    }

    /// Whether each value that it takes away was in the graph before, or is at least one that the node has.
    pub(crate) fn check_values_taken_away(
        &self,
        before: &Graph,
        after: &Checked,
    ) -> Result<(), Refusals> {
        let taken = self.changes.iter().filter_map(|change| match change {
            Change::ChangeValue {
                id,
                name,
                place,
                value: None,
            } => Some((*id, name, *place)),
            _ => None,
        });
        let mut taken = taken.peekable();
        if taken.peek().is_none() {
            return Ok(());
        }
        let before = before.all_nodes();
        let refusals = taken.filter_map(|(id, name, place)| {
            // Another setting can take a parameter away, and with it goes the value.
            let known = before
                .get(&id)
                .and_then(|node| node.values.by_name(name, place));
            let parameters = after.node(id)?.description.parameters();
            let error = parameters
                .missing(name, place)
                .filter(|_| known.is_none())?;
            Some(Refusal::Values { id, error })
        });
        Refusals::unless_empty(refusals.collect())
    }
}

impl Change {
    /// Moves a parameter to a value, or to its default.
    pub fn value<T: ValueType>(id: NodeId, key: Key<T>, value: Option<T>) -> Self {
        Self::ChangeValue {
            id,
            name: key.name().to_owned(),
            place: key.place(),
            value: value.map(Into::into),
        }
    }

    /// What it removes, if that is all that it does.
    fn removed(&self) -> Option<Id> {
        match self {
            Self::RemoveNode { id } => Some(Id::Node(*id)),
            Self::RemoveEdge { id } => Some(Id::Edge(*id)),
            Self::RemoveGroup { id } => Some(Id::Group(*id)),
            _ => None,
        }
    }

    pub(crate) fn apply(&self, graph: &mut Graph) -> Result<(), Vec<Refusal>> {
        match self {
            Self::AddNode { id, node, group } => {
                check_unused(graph, [Id::Node(*id)])?;
                inside(graph, *group)?.nodes.insert(*id, node.clone());
            }
            Self::ReplaceNode { id, node } => *node_mut(graph, *id)? = node.clone(),
            Self::ChangeSettings { id, settings } => {
                node_mut(graph, *id)?.settings = settings.clone();
            }
            Self::ChangeLayouts { id, layouts } => {
                node_mut(graph, *id)?.layouts = Some(layouts.clone());
            }
            Self::ChangeValue {
                id,
                name,
                place,
                value,
            } => {
                let values = &mut node_mut(graph, *id)?.values;
                match value {
                    Some(value) => values.insert_by_name(name, *place, value.clone()),
                    None => values.remove_by_name(name, *place),
                };
            }
            // The graph says nothing of what a node holds while it plays.
            Self::ClearNode { id } => {
                node_mut(graph, *id)?;
            }
            Self::RemoveNode { .. } | Self::RemoveEdge { .. } | Self::RemoveGroup { .. } => {
                let missing = remove(graph, self.removed().as_slice());
                refuse(missing.into_iter().map(Refusal::NotThere))?;
            }
            Self::AddEdge { id, edge, group } => {
                check_unused(graph, [Id::Edge(*id)])?;
                inside(graph, *group)?.edges.insert(*id, edge.clone());
            }
            Self::ReplaceEdge { id, edge } => {
                holder(graph, Id::Edge(*id))?
                    .edges
                    .insert(*id, edge.clone());
            }
            Self::ChangeGain { id, gain } => edge_mut(graph, *id)?.gain = gain.clone(),
            Self::AddGroup { id, group, parent } => {
                check_unused(graph, group.graph.ids().chain([Id::Group(*id)]))?;
                inside(graph, *parent)?.groups.insert(*id, group.clone());
            }
            Self::ReplaceGroup { id, group } => {
                // It goes first, as its ids can come back in the other one.
                let before = std::mem::take(group_mut(graph, *id)?);
                let unused = check_unused(graph, group.graph.ids());
                // If it is refused, what comes after it in the edit still finds the one before.
                *group_mut(graph, *id)? = if unused.is_ok() {
                    group.clone()
                } else {
                    before
                };
                unused?;
            }
            Self::ChangeNames {
                id,
                inputs,
                outputs,
                parameters,
            } => {
                let group = group_mut(graph, *id)?;
                group.inputs.clone_from(inputs);
                group.outputs.clone_from(outputs);
                group.parameters.clone_from(parameters);
            }
            Self::Move { id, group } => relocate(graph, *id, *group)?,
            Self::ChangeText { id, text } => {
                let own = match *id {
                    Id::Node(id) => &mut node_mut(graph, id)?.text,
                    Id::Edge(id) => &mut edge_mut(graph, id)?.text,
                    Id::Group(id) => &mut group_mut(graph, id)?.text,
                };
                own.clone_from(text);
            }
        }
        Ok(())
    }
}

fn check_unused(graph: &Graph, ids: impl IntoIterator<Item = Id>) -> Result<(), Vec<Refusal>> {
    let used = ids.into_iter().filter(|id| graph.uses(id.get()));
    refuse(used.map(Refusal::IdInUse))
}

/// An error if there is a reason.
fn refuse(refusals: impl Iterator<Item = Refusal>) -> Result<(), Vec<Refusal>> {
    let refusals: Vec<_> = refusals.collect();
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(refusals)
    }
}

/// The graph that itself holds something.
fn holder(graph: &mut Graph, id: Id) -> Result<&mut Graph, Vec<Refusal>> {
    let holder = graph.holder_mut(id);
    holder.ok_or_else(|| vec![Refusal::NotThere(id)])
}

fn node_mut(graph: &mut Graph, id: NodeId) -> Result<&mut NodeSpec, Vec<Refusal>> {
    let node = holder(graph, Id::Node(id))?.nodes.get_mut(&id);
    Ok(node.expect("this is the graph that holds it"))
}

fn group_mut(graph: &mut Graph, id: GroupId) -> Result<&mut Group, Vec<Refusal>> {
    let group = holder(graph, Id::Group(id))?.groups.get_mut(&id);
    Ok(group.expect("this is the graph that holds it"))
}

fn edge_mut(graph: &mut Graph, id: EdgeId) -> Result<&mut Edge, Vec<Refusal>> {
    let edge = holder(graph, Id::Edge(id))?.edges.get_mut(&id);
    Ok(edge.expect("this is the graph that holds it"))
}

/// Brings something into another group.
fn relocate(graph: &mut Graph, id: Id, group: Option<GroupId>) -> Result<(), Vec<Refusal>> {
    let from = holder(graph, id)?;
    if let (Id::Group(id), Some(group)) = (id, group) {
        if id == group || from.groups[&id].graph.all_groups().contains_key(&group) {
            return Err(vec![Refusal::IntoItself { id, group }]);
        }
    }
    // Nothing is taken out before it is known where it goes.
    inside(graph, group)?;
    let from = holder(graph, id)?;
    let mut moved = Graph::default();
    match id {
        Id::Node(id) => moved.nodes.extend(from.nodes.remove_entry(&id)),
        Id::Edge(id) => moved.edges.extend(from.edges.remove_entry(&id)),
        Id::Group(id) => moved.groups.extend(from.groups.remove_entry(&id)),
    }
    let to = inside(graph, group)?;
    to.nodes.append(&mut moved.nodes);
    to.edges.append(&mut moved.edges);
    to.groups.append(&mut moved.groups);
    Ok(())
}

/// The graph of a group, or the whole graph.
fn inside(graph: &mut Graph, group: Option<GroupId>) -> Result<&mut Graph, Vec<Refusal>> {
    match group {
        Some(id) => Ok(&mut group_mut(graph, id)?.graph),
        None => Ok(graph),
    }
}

/// Removes these, one after the other, with the edges that lead to them and the names that lead nowhere
/// then. Gives those that are not there, also because they have gone with another one before them.
pub(crate) fn remove(graph: &mut Graph, ids: &[Id]) -> Vec<Id> {
    let nodes_of_edges = if ids.iter().all(|id| matches!(id, Id::Edge(_))) {
        // Nothing goes with an edge.
        BTreeMap::new()
    } else {
        nodes_of_edges(graph)
    };
    let mut gone = BTreeSet::new();
    let is_gone = |id: &EdgeId, gone: &BTreeSet<NodeId>| {
        let nodes = nodes_of_edges.get(id).into_iter().flatten();
        nodes.flatten().any(|node| gone.contains(node))
    };
    let mut missing = Vec::new();
    for &id in ids {
        let holder = match id {
            Id::Edge(id) if is_gone(&id, &gone) => None,
            _ => graph.holder_mut(id),
        };
        let Some(holder) = holder else {
            missing.push(id);
            continue;
        };
        match id {
            Id::Node(id) => {
                holder.nodes.remove(&id);
                gone.insert(id);
            }
            Id::Edge(id) => {
                holder.edges.remove(&id);
            }
            Id::Group(id) => {
                let group = holder.groups.remove(&id);
                let group = group.expect("this is the graph that holds it");
                gone.extend(group.graph.all_nodes().into_keys());
            }
        }
    }
    if !gone.is_empty() {
        graph.visit_mut(&mut |graph| {
            graph.edges.retain(|id, _| !is_gone(id, &gone));
            for group in graph.groups.values_mut() {
                group.forget_lost_names();
            }
        });
    }
    missing
}

/// The nodes from which each edge leads and to which, also through the names of groups.
fn nodes_of_edges(graph: &Graph) -> BTreeMap<EdgeId, [Option<NodeId>; 2]> {
    let index = Index::new(graph);
    let node = |end, kind| index.resolve(end, kind).map(|(id, _)| id);
    let edges = index.edges.iter().map(|(&id, edge)| {
        let from = node(&edge.from, EndKind::Output);
        (id, [from, node(edge.to.end(), edge.to.kind())])
    });
    edges.collect()
}

/// Every reason why the core refuses a graph or an edit, of which there is at least one.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusals(Vec<Refusal>);

impl Refusals {
    pub(crate) fn unless_empty(refusals: Vec<Refusal>) -> Result<(), Self> {
        if refusals.is_empty() {
            return Ok(());
        }
        for reason in &refusals {
            debug!(reason = %Chain(reason), "refused");
        }
        Err(Self(refusals))
    }

    /// The reasons.
    #[must_use]
    pub fn reasons(&self) -> &[Refusal] {
        &self.0
    }
}

/// All reasons with their causes. An error has only one [source](Error::source), and here each reason
/// can have one.
impl fmt::Display for Refusals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, refusal) in self.0.iter().enumerate() {
            let separator = if index == 0 { "" } else { "; " };
            write!(f, "{separator}{}", Chain(refusal))?;
        }
        Ok(())
    }
}

impl Error for Refusals {}

/// Writes an error with its causes.
pub(crate) struct Chain<'a>(pub(crate) &'a dyn Error);

impl fmt::Display for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.0, f)?;
        let source = self.0.source();
        source.map_or(Ok(()), |source| write!(f, ": {}", Chain(source)))
    }
}

/// A reason why the core refuses a graph or an edit.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Refusal {
    /// There is something else with the number of this id.
    IdInUse(Id),
    /// Nothing with this id is there to be changed.
    NotThere(Id),
    /// A group is to come into itself, or into one that it holds.
    #[non_exhaustive]
    IntoItself {
        /// The group.
        id: GroupId,
        /// Where it is to go.
        group: GroupId,
    },
    /// There can be no such node.
    #[non_exhaustive]
    Node {
        /// The node.
        id: NodeId,
        /// Why.
        error: TypeError,
    },
    /// First values do not fit the parameters of a node.
    #[non_exhaustive]
    Values {
        /// The node.
        id: NodeId,
        /// All that do not fit.
        error: ValuesError,
    },
    /// A name that a group gives leads nowhere.
    #[non_exhaustive]
    Name {
        /// The group.
        id: GroupId,
        /// Where the name is to lead.
        end: End,
    },
    /// An edge has an end that is not there.
    #[non_exhaustive]
    NoEnd {
        /// The edge.
        id: EdgeId,
        /// The end.
        end: End,
    },
    /// An edge names a number or a place that its target does not have. An input that does not
    /// repeat has only number 0.
    #[non_exhaustive]
    NoPlace {
        /// The edge.
        id: EdgeId,
        /// The number or the place.
        place: u32,
    },
    /// Two edges lead to the same input or parameter.
    #[non_exhaustive]
    SecondEdge {
        /// The one with the higher id.
        id: EdgeId,
        /// The other one.
        other: EdgeId,
    },
    /// An edge leads from one kind of signal to another, or from one unit to another.
    #[non_exhaustive]
    Signals {
        /// The edge.
        id: EdgeId,
        /// What it reads.
        from: Signal,
        /// What its target takes.
        to: Signal,
        /// What it takes instead of that: a time and a rate can be replaced in two units.
        or: Option<Signal>,
    },
    /// An edge leads to a parameter that is no number, time or rate, which nothing can move.
    NotANumber(EdgeId),
    /// The gain of an edge has another unit, or is more than a sample can hold.
    #[non_exhaustive]
    Gain {
        /// The edge.
        id: EdgeId,
        /// Why it does not fit.
        error: ValueError,
    },
    /// A node cannot take what reaches it: a layout that it does not support, two different ones that
    /// are larger than stereo, or several that it does not take together. This is known only once
    /// there is no other reason.
    #[non_exhaustive]
    Layouts {
        /// The node.
        id: NodeId,
        /// What is wrong.
        cause: LayoutCause,
        /// The edges that are at fault, and the layouts that they bring.
        edges: Vec<(EdgeId, Layout)>,
    },
    /// Edges lead from these nodes back to them, each to the next one, without a loop delay.
    LoopWithoutDelay(Vec<NodeId>),
    /// A node that is always called with [whole control
    /// steps](NodeDescription::needs_whole_steps) is part of a loop in which no loop delay is as long
    /// as one of these.
    #[non_exhaustive]
    LoopTooShort {
        /// The node.
        id: NodeId,
        /// The loop delays of its loop.
        loop_delays: Vec<NodeId>,
        /// How many samples a control step has.
        step: usize,
    },
    /// To line up all paths, and what loop delays hold, takes more memory than the session
    /// [allows](Session::with_delay_memory).
    #[non_exhaustive]
    DelayMemory {
        /// About what the graph needs. `None` if a latency is too long to count that.
        bytes: Option<usize>,
        /// The most that there can be.
        most: usize,
    },
}

/// Why a node cannot take the layouts that reach it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum LayoutCause {
    /// It does not support them, nor a larger one that they fit into. Sound can be brought into a
    /// smaller layout before it.
    Unsupported,
    /// Two different surround layouts meet in one place. One of them has to be split, and put
    /// together again in the other one.
    TwoSurrounds,
    /// Its type does not take together what each input could take for itself, and says why.
    Refused(NodeError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdInUse(id) => write!(f, "the id of {id} is in use"),
            Self::NotThere(id) => write!(f, "there is no {id}"),
            Self::IntoItself { id, group } => {
                write!(
                    f,
                    "group {id} cannot come into itself, where group {group} is"
                )
            }
            Self::Node { id, .. } => write!(f, "node {id} is not possible"),
            Self::Values { id, .. } => write!(f, "first values do not fit node {id}"),
            Self::Name { id, end } => write!(
                f,
                "group {id} gives a name to {end}, which it does not have"
            ),
            Self::NoEnd { id, end } => write!(f, "edge {id}: there is no {end}"),
            Self::NoPlace { id, place } => write!(f, "edge {id}: its target has no place {place}"),
            Self::SecondEdge { id, other } => {
                write!(f, "edge {id}: edge {other} leads to the same place")
            }
            Self::Signals { id, from, to, or } => {
                write!(f, "edge {id}: it leads from {from} to {to}")?;
                or.map_or(Ok(()), |other| write!(f, " or {other}"))
            }
            Self::NotANumber(id) => write!(f, "edge {id}: its parameter is not a number"),
            Self::Gain { id, .. } => write!(f, "the gain of edge {id} does not fit"),
            Self::Layouts { id, cause, edges } => {
                match cause {
                    LayoutCause::Unsupported => write!(f, "node {id} does not support")?,
                    LayoutCause::TwoSurrounds => {
                        write!(f, "different surround layouts meet in node {id}:")?;
                    }
                    LayoutCause::Refused(_) => write!(f, "node {id} does not take together")?,
                }
                for (index, (edge, layout)) in edges.iter().enumerate() {
                    let separator = if index == 0 { "" } else { "," };
                    write!(f, "{separator} {layout} through edge {edge}")?;
                }
                Ok(())
            }
            Self::LoopWithoutDelay(nodes) => {
                f.write_str("a loop without a loop delay:")?;
                nodes.iter().try_for_each(|id| write!(f, " {id}"))
            }
            Self::LoopTooShort {
                id,
                loop_delays,
                step,
            } => {
                write!(
                    f,
                    "node {id} needs whole control steps, so its loop needs a loop delay of at least \
                     {step} samples, and its loop delays are all shorter:"
                )?;
                loop_delays.iter().enumerate().try_for_each(|(place, id)| {
                    let comma = if place > 0 { "," } else { "" };
                    write!(f, "{comma} node {id}")
                })
            }
            Self::DelayMemory { bytes, most } => {
                match bytes {
                    Some(bytes) => write!(f, "it takes about {bytes} bytes")?,
                    None => f.write_str("it takes more bytes than can be counted")?,
                }
                write!(
                    f,
                    " to line up all paths and for loop delays, and there are {most}"
                )
            }
        }
    }
}

impl Error for Refusal {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Node { error, .. } => Some(error),
            Self::Values { error, .. } => Some(error),
            Self::Gain { error, .. } => Some(error),
            Self::Layouts {
                cause: LayoutCause::Refused(error),
                ..
            } => Some(error),
            _ => None,
        }
    }
}

impl Graph {
    /// Whether a core with these node types would play the graph in this session. Only that every
    /// node can be made is not known before the core starts.
    ///
    /// # Errors
    ///
    /// If it would refuse the graph, with all reasons.
    pub fn check<S: Sample>(&self, types: &Registry<S>, session: &Session) -> Result<(), Refusals> {
        Checked::new::<S>(self, types, session).map(drop)
    }
}

/// A graph that makes sense, without groups and names, ready for a schedule.
#[derive(Debug, Default)]
pub(crate) struct Checked {
    /// In the order of their ids. After them come the halves of loop delays that store, in the order of
    /// the other halves.
    pub(crate) nodes: Vec<CheckedNode>,
    /// Those of each node, in the same order.
    pub(crate) layouts: Vec<NodeLayouts>,
    /// In the order of their ids.
    pub(crate) edges: Vec<CheckedEdge>,
    /// The places of the nodes in the order in which they run.
    pub(crate) order: Vec<usize>,
    /// By how many samples each node hears the music [later](schedule::lags), in their order.
    pub(crate) lags: Vec<u64>,
    /// The loop delays in the order of their ids, and what there is of each.
    pub(crate) loop_delays: Vec<(Halves, Holding)>,
    /// By how much all sinks do. 0 without a sink.
    pub(crate) latency: Flicks,
}

#[derive(Debug)]
pub(crate) struct CheckedNode {
    pub(crate) id: NodeId,
    pub(crate) kind: PartKind,
    pub(crate) description: Arc<NodeDescription>,
    /// The first values of all parameters.
    pub(crate) values: Values,
}

impl CheckedNode {
    pub(crate) const fn key(&self) -> PartKey {
        PartKey::new(self.id, self.kind)
    }

    /// Two parts one after the other count as the same node in the search for loops if these are equal: an effect in
    /// the place of a source, a sink or a half of a loop delay is another one.
    pub(crate) const fn identity(&self) -> (NodeId, PartKind) {
        (self.id, self.kind)
    }
}

#[derive(Debug)]
pub(crate) struct CheckedEdge {
    pub(crate) id: EdgeId,
    /// The node that it reads, by its place in the list.
    pub(crate) from: usize,
    /// The output, by its place among those that carry the same.
    pub(crate) output: usize,
    pub(crate) signal: Signal,
    /// The node to which it leads.
    pub(crate) to: usize,
    /// Where it leads there. Only one edge can lead to one place.
    pub(crate) place: LinkPlace,
    /// Counts only for a parameter.
    pub(crate) action: CvAction,
    pub(crate) gain: CheckedValue,
    pub(crate) gain_unit: Unit,
    /// How many samples it waits for others that lead to the same node.
    pub(crate) delay: u64,
}

/// From where to where edges lead, without those that come from loop delays of at least so many samples.
fn lead_without<S>(
    makes: &[Make<S>],
    edges: &[CheckedEdge],
    shortest: u32,
) -> impl Iterator<Item = (usize, usize)> {
    let is_cut = move |node: usize| match makes[node] {
        Make::LoopDelay { length } => length >= shortest,
        _ => false,
    };
    let edges = edges.iter().filter(move |edge| !is_cut(edge.from));
    edges.map(|edge| (edge.from, edge.to))
}

/// The nodes that need whole control steps and are on a loop which has no loop delay of that length.
fn loops_too_short<S>(
    nodes: &[CheckedNode],
    makes: &[Make<S>],
    edges: &[CheckedEdge],
    step: ControlStep,
) -> Vec<Refusal> {
    let is_loop_delay = |make: &Make<S>| matches!(make, Make::LoopDelay { .. });
    if !makes.iter().any(is_loop_delay) {
        return Vec::new();
    }
    let edges: Vec<_> = lead_without(makes, edges, step.get()).collect();
    let loops = schedule::clusters(nodes.len(), &edges);
    let whole = nodes.iter().zip(&loops);
    let whole = whole.filter(|(node, own)| node.description.needs_whole_steps() && own.is_some());
    let refusals = whole.map(|(node, own)| {
        let delays = nodes.iter().zip(&loops).zip(makes);
        let delays = delays.filter(|((_, other), make)| *other == own && is_loop_delay(make));
        Refusal::LoopTooShort {
            id: node.id,
            loop_delays: delays.map(|((delay, _), _)| delay.id).collect(),
            step: step.samples(),
        }
    });
    refusals.collect()
}

impl Checked {
    /// What the graph has under an id.
    pub(crate) fn node(&self, id: NodeId) -> Option<&CheckedNode> {
        let nodes = &self.nodes[..self.nodes.len() - self.loop_delays.len()];
        let place = nodes.binary_search_by_key(&id, |node| node.id).ok()?;
        Some(&nodes[place])
    }

    /// Checks a graph, and says how to make each of its nodes.
    pub(crate) fn new<S: Sample>(
        graph: &Graph,
        types: &Registry<S>,
        session: &Session,
    ) -> Result<(Self, Vec<Make<S>>), Refusals> {
        let mut refusals = Vec::new();
        let mut known = BTreeSet::new();
        let twice = graph.ids().filter(|id| !known.insert(id.get()));
        refusals.extend(twice.map(Refusal::IdInUse));

        let index = Index::new(graph);
        let (mut nodes, mut makes) = (Vec::new(), Vec::new());
        for (&id, spec) in &index.nodes {
            match check_node(id, spec, types, session) {
                Ok((node, make)) => {
                    nodes.push(node);
                    makes.push(make);
                }
                Err(refusal) => refusals.push(refusal),
            }
        }
        let places = nodes.iter().zip(0..).map(|(node, place)| (node.id, place));
        let ends = Ends {
            places: places.collect(),
            index: &index,
            nodes: &nodes,
        };
        for (&id, group) in &index.groups {
            for kind in [EndKind::Input, EndKind::Output, EndKind::Parameter] {
                for (name, end) in group.names(kind) {
                    if ends.find(group.resolve(name, kind), kind) == Found::Nothing {
                        let end = end.clone();
                        refusals.push(Refusal::Name { id, end });
                    }
                }
            }
        }
        let mut edges = Vec::new();
        for (&id, edge) in &index.edges {
            edges.extend(ends.check(id, edge, &mut refusals));
        }
        let mut taken = BTreeMap::new();
        for edge in &edges {
            let other = *taken.entry((edge.to, edge.place)).or_insert(edge.id);
            if other != edge.id {
                let id = edge.id;
                refusals.push(Refusal::SecondEdge { id, other });
            }
        }
        // What a loop delay gives does not wait for what it hears.
        let order = schedule::order(nodes.len(), lead_without(&makes, &edges, 0));
        let order = order.unwrap_or_else(|loops| {
            let ids = |places: Vec<usize>| places.into_iter().map(|node| nodes[node].id).collect();
            refusals.extend(loops.into_iter().map(ids).map(Refusal::LoopWithoutDelay));
            Vec::new()
        });
        if !order.is_empty() {
            refusals.extend(loops_too_short(&nodes, &makes, &edges, session.step()));
        }
        Refusals::unless_empty(refusals)?;
        let layouts = match find_layouts(&index, &nodes, &makes, &edges) {
            Ok(layouts) => layouts,
            Err(refusals) => {
                Refusals::unless_empty(refusals)?;
                Vec::new()
            }
        };
        let mut checked = Self {
            nodes,
            layouts,
            edges,
            order,
            lags: Vec::new(),
            loop_delays: Vec::new(),
            latency: Flicks::ZERO,
        };
        checked.split_loop_delays(&makes, session);
        checked.line_up(session);
        let (bytes, most) = (checked.delay_memory::<S>(session), session.delay_memory());
        if bytes.is_none_or(|bytes| bytes > most) {
            let refusal = Refusal::DelayMemory { bytes, most };
            Refusals::unless_empty(vec![refusal])?;
        }
        Ok((checked, makes))
    }

    /// Makes two nodes of each loop delay: one that gives, in the place of the loop delay, and one that
    /// stores.
    fn split_loop_delays<S>(&mut self, makes: &[Make<S>], session: &Session) {
        let mut storers = BTreeMap::new();
        for (giver, make) in makes.iter().enumerate() {
            let Make::LoopDelay { length } = make else {
                continue;
            };
            let node = &self.nodes[giver];
            let is_cv = node.description.needs_whole_steps();
            let storer = CheckedNode {
                id: node.id,
                kind: PartKind::Storer,
                description: Arc::new(node.description.without_outputs()),
                values: Values::new(),
            };
            let place = self.nodes.len();
            storers.insert(giver, place);
            self.nodes[giver].description = Arc::new(node.description.without_inputs());
            self.nodes.push(storer);
            self.layouts.push(self.layouts[giver].clone());
            let delay = Halves {
                giver,
                storer: place,
                length: u64::from(*length),
                least: if is_cv { step_of(session) } else { 1 },
            };
            self.loop_delays.push((delay, Holding::default()));
        }
        for edge in &mut self.edges {
            edge.to = storers.get(&edge.to).copied().unwrap_or(edge.to);
        }
    }

    /// Finds out how much later each node hears the music, how long each edge waits, and for how long
    /// each loop delay holds what it gets. All sinks are lined up with each other.
    fn line_up(&mut self, session: &Session) {
        let latencies = self.nodes.iter().map(|node| node.description.latency());
        let latencies: Vec<_> = latencies.map(|samples| samples as u64).collect();
        let edges = self.edges.iter().map(|edge| (edge.from, edge.to));
        let sinks = self.nodes.iter().enumerate();
        let sinks = sinks.filter(|(_, node)| node.kind == PartKind::Sink);
        let sinks = sinks.map(|(place, _)| place);
        if self.loop_delays.is_empty() {
            self.lags = schedule::lags(&self.order, &latencies, edges, sinks.clone());
        } else {
            let edges: Vec<_> = edges.collect();
            let whole_steps = self
                .nodes
                .iter()
                .map(|node| node.description.needs_whole_steps());
            let whole_steps: Vec<_> = whole_steps.collect();
            let step = step_of(session);
            let rules = LoopRules {
                shortest: match session.profile().shortest_loop_delay() {
                    ShortestLoopDelay::Sample => 1,
                    ShortestLoopDelay::ControlStep => step,
                },
                step,
                whole_steps: &whole_steps,
            };
            let delays: Vec<_> = self.loop_delays.iter().map(|(delay, _)| *delay).collect();
            let LinedUp {
                lags,
                holdings,
                order,
            } = loops::line_up(&latencies, &edges, &delays, sinks.clone(), &rules);
            (self.lags, self.order) = (lags, order);
            for ((_, own), holding) in self.loop_delays.iter_mut().zip(holdings) {
                *own = holding;
            }
        }
        let lag = sinks.map(|sink| self.lags[sink]).next();
        self.latency = Flicks::from_sample(lag.unwrap_or(0), session.rate());
        for edge in &mut self.edges {
            let given = self.lags[edge.from].saturating_add(latencies[edge.from]);
            edge.delay = self.lags[edge.to].saturating_sub(given);
        }
    }

    /// How many bytes it takes to keep all that somebody hears later. `None` if a latency is too long
    /// to count that.
    fn delay_memory<S: Sample>(&self, session: &Session) -> Option<usize> {
        let step = session.step().samples() as u64;
        // So the audio side can add latencies to its times, also that of a node that nobody hears. The
        // limit is half a day, and the same where a `usize` has 32 bits.
        for (node, lag) in self.nodes.iter().zip(&self.lags) {
            let given = lag.checked_add(node.description.latency() as u64)?;
            i32::try_from(given).ok()?;
        }
        let mut held: usize = 0;
        for (delay, Holding { samples, .. }) in &self.loop_delays {
            i32::try_from(*samples).ok()?;
            let node = &self.nodes[delay.giver];
            let each = node.description.outputs().map(|end| {
                let layout = self.layouts[delay.giver].of(end);
                let channels = layout.map(|layout| layout.channels().len());
                let Some(channels) = channels else {
                    let places = StoredValue::<S>::places_for(session.cv_loop_edits());
                    return Held::<StoredValue<S>>::bytes_for(places);
                };
                let sound = channels * session.step().samples() * size_of::<S>();
                Held::<Taken<S>>::bytes_for(1)?.checked_add(sound)
            });
            let each = each.sum::<Option<usize>>()?;
            let steps = usize::try_from(steps_to_hold(*samples, step)).ok()?;
            held = held.checked_add(steps.checked_mul(each)?)?;
        }
        let sample: usize = size_of::<S>();
        let steps = |delay: u64| usize::try_from(steps_for(delay, step)).ok();
        let events = |delay: u64| events_for(session.note_events(), delay, step).checked_add(1);
        let mut outputs = BTreeMap::new();
        let mut heard = vec![0_usize; self.nodes.len()];
        for edge in self.edges.iter().filter(|edge| edge.delay > 0) {
            let kind = match edge.signal {
                Signal::Audio => 0,
                Signal::Cv(_) => 1,
                Signal::Notes => 2,
            };
            let known = outputs.entry((edge.from, kind, edge.output));
            let (delay, _) = known.or_insert((0, edge));
            *delay = edge.delay.max(*delay);
            if edge.signal == Signal::Notes {
                heard[edge.to] = heard[edge.to].checked_add(events(edge.delay)?)?;
            }
        }
        // All that is kept for one node can arrive together, and the nodes run one after the other.
        let heard = heard.into_iter().max().unwrap_or(0);
        let mut sum = heard.checked_mul(size_of::<NoteEvent>() + size_of::<NotePlace>())?;
        sum = sum.checked_add(held)?;
        for &(delay, edge) in outputs.values() {
            let (count, each) = match edge.signal {
                Signal::Audio => {
                    let channels = self
                        .layout(edge)
                        .map_or(0, |layout| layout.channels().len());
                    let frames = session.step().samples();
                    let frames = channels * frames;
                    (steps(delay)?, size_of::<Taken<S>>() + frames * sample)
                }
                Signal::Cv(_) => (steps(delay)?, sample),
                Signal::Notes => (events(delay)?, size_of::<NoteEvent>()),
            };
            sum = sum.checked_add(count.checked_mul(each)?)?;
        }
        let gains = self.edges.iter().map(|edge| (self.lags[edge.to], 1));
        let parameters = self.nodes.iter().zip(&self.lags).map(|(node, lag)| {
            let parameters = node.description.parameters();
            (*lag, parameters.all_places().count())
        });
        for (lag, count) in gains.chain(parameters) {
            let values = steps(lag)?.checked_mul(count)?;
            sum = sum.checked_add(values.checked_mul(size_of::<Stand>())?)?;
        }
        Some(sum)
    }

    /// The loop delays that hold everything for less than a control step, between the places of nodes.
    pub(crate) fn short_loop_delays(&self, step: u64) -> impl Iterator<Item = ShortDelay<usize>> {
        let delays = self.loop_delays.iter();
        let delays = delays.map(|(delay, holding)| ShortDelay {
            storer: delay.storer,
            giver: delay.giver,
            samples: holding.samples,
        });
        delays.filter(move |delay| delay.samples < step)
    }

    /// What the application may want to know of the loops, for as long as the graph plays.
    pub(crate) fn loop_conditions(&self, session: &Session) -> Vec<Condition> {
        let phase = Phase::Begins;
        let mut conditions = Vec::new();
        for (delay, holding) in &self.loop_delays {
            let node = self.nodes[delay.giver].id;
            if holding.is_in_stretches {
                conditions.push(Condition::LoopInStretches {
                    node,
                    samples: holding.samples,
                    phase,
                });
            }
            let by_profile = (holding.by_profile > 0).then(|| {
                let shortest = delay.length + holding.by_profile;
                (Lengthening::Profile, holding.by_profile, shortest)
            });
            let by_latency = holding.by_latency.map(|own| {
                let slowest = self.nodes[own.slowest].id;
                (Lengthening::Latency { slowest }, own.by, own.shortest)
            });
            let time = |samples| Flicks::from_sample(samples, session.rate());
            for (cause, by, shortest) in by_profile.into_iter().chain(by_latency) {
                conditions.push(Condition::LoopLengthened {
                    node,
                    by: time(by),
                    shortest: time(shortest),
                    cause,
                    phase,
                });
            }
        }
        conditions
    }

    /// The layout that an edge brings. `None` if it brings no sound.
    pub(crate) fn layout(&self, edge: &CheckedEdge) -> Option<&Layout> {
        let (node, output) = (&self.nodes[edge.from], edge.output);
        let is_audio = edge.signal == Signal::Audio;
        is_audio.then(|| self.layouts[edge.from].of(node.description.audio_output(output)))?
    }

    /// Lets the graph hold the layouts of its nodes, and says which of them were not there before.
    pub(crate) fn keep_layouts(&self, graph: &mut Graph) -> BTreeSet<NodeId> {
        let mut changed = BTreeSet::new();
        graph.visit_mut(&mut |graph| {
            for (&id, spec) in &mut graph.nodes {
                let nodes = &self.nodes[..self.nodes.len() - self.loop_delays.len()];
                let place = nodes.binary_search_by_key(&id, |node| node.id);
                let layouts = &self.layouts[place.expect("every node was checked")];
                if spec.layouts.as_ref() != Some(layouts) {
                    spec.layouts = Some(layouts.clone());
                    changed.insert(id);
                }
            }
        });
        changed
    }
}

/// An input whose layout is not that of its node.
struct OtherInput<'a> {
    /// The node, by its place in the list.
    node: usize,
    /// Its place among those for sound.
    input: usize,
    end: &'a EndDescription,
    supports: Layouts,
}

/// Finds the layouts of all nodes, in their order.
fn find_layouts<S: Sample>(
    index: &Index<'_>,
    nodes: &[CheckedNode],
    makes: &[Make<S>],
    edges: &[CheckedEdge],
) -> Result<Vec<NodeLayouts>, Vec<Refusal>> {
    let kept = |node: usize| index.nodes[&nodes[node].id].layouts.as_ref();
    let mut others = Vec::new();
    for (node, checked) in nodes.iter().enumerate() {
        let ends = checked.description.inputs();
        let sound = ends.filter_map(|end| Some((end, end.channels.as_ref()?)));
        for (input, (end, channels)) in sound.enumerate() {
            let supports = match channels {
                Channels::OfNode => continue,
                Channels::Own => Layouts::every(),
                Channels::Fixed(layout) => Layouts::only([layout.clone()]),
            };
            others.push(OtherInput {
                node,
                input,
                end,
                supports,
            });
        }
    }
    let mut takers = Vec::with_capacity(nodes.len() + others.len());
    takers.extend(nodes.iter().enumerate().map(|(node, checked)| Taker {
        supports: checked.description.layouts(),
        kept: kept(node).map(|kept| &kept.node),
    }));
    takers.extend(others.iter().map(|other| Taker {
        supports: &other.supports,
        kept: kept(other.node).and_then(|kept| kept.inputs.get(&*other.end.name)),
    }));
    let places = others.iter().zip(nodes.len()..);
    let places: BTreeMap<_, _> = places
        .map(|(other, taker)| ((other.node, other.input), taker))
        .collect();
    let (mut sounds, mut ways) = (Vec::new(), Vec::new());
    for edge in edges {
        let LinkPlace::Audio { input, .. } = edge.place else {
            continue;
        };
        let output = nodes[edge.from].description.audio_output(edge.output);
        sounds.push(edge);
        ways.push(Way {
            from: match &output.channels {
                Some(Channels::Fixed(layout)) => Sender::Fixed(layout),
                _ => Sender::Taker(edge.from),
            },
            to: places.get(&(edge.to, input)).copied().unwrap_or(edge.to),
        });
    }

    let of_nodes = |found: &[Layout]| {
        let (of_nodes, of_inputs) = found.split_at(nodes.len());
        let of_nodes = of_nodes.iter().map(|node| NodeLayouts {
            node: node.clone(),
            inputs: BTreeMap::new(),
        });
        let mut layouts: Vec<_> = of_nodes.collect();
        for (other, layout) in others.iter().zip(of_inputs) {
            if other.end.channels == Some(Channels::Own) {
                let name = other.end.name.clone().into_owned();
                layouts[other.node].inputs.insert(name, layout.clone());
            }
        }
        layouts
    };
    let refuse = |node: usize, cause, at: &[usize], found: &[Layout]| {
        let edges = at.iter();
        let edges = edges.map(|&way| (sounds[way].id, ways[way].layout(found).clone()));
        Refusal::Layouts {
            id: nodes[node].id,
            cause,
            edges: edges.collect(),
        }
    };
    let found = find(&takers, &ways, |found, conflicts| {
        if !conflicts.is_empty() {
            let conflicts = conflicts.iter().map(|conflict| {
                let other = conflict.taker.checked_sub(nodes.len());
                let node = other.map_or(conflict.taker, |other| others[other].node);
                let cause = match conflict.kind {
                    ConflictKind::Unsupported => LayoutCause::Unsupported,
                    ConflictKind::TwoSurrounds => LayoutCause::TwoSurrounds,
                };
                refuse(node, cause, &conflict.ways, found)
            });
            return conflicts.collect();
        }
        let layouts = of_nodes(found);
        let checks = makes.iter().zip(&layouts).enumerate();
        let refused = checks.filter_map(|(node, (make, layouts))| {
            let Make::Node(author) = make else {
                return None;
            };
            let ends = EndLayouts::new(&nodes[node].description, layouts);
            let cause = LayoutCause::Refused(author.check_layouts(ends).err()?);
            let ways = (0..sounds.len()).filter(|way| sounds[*way].to == node);
            Some(refuse(node, cause, &ways.collect::<Vec<_>>(), found))
        });
        refused.collect()
    })?;
    Ok(of_nodes(&found))
}

fn check_node<S: Sample>(
    id: NodeId,
    spec: &NodeSpec,
    types: &Registry<S>,
    session: &Session,
) -> Result<(CheckedNode, Make<S>), Refusal> {
    let ready = types.read(&spec.type_name, &spec.settings, session);
    let ready = ready.map_err(|error| Refusal::Node { id, error })?;
    let values = ready.description.parameters().complete(&spec.values);
    let node = CheckedNode {
        id,
        values: values.map_err(|error| Refusal::Values { id, error })?,
        kind: match ready.make {
            Make::Source => PartKind::Source,
            Make::Sink => PartKind::Sink,
            Make::LoopDelay { .. } => PartKind::Giver,
            Make::Node(_) => PartKind::Node,
        },
        description: Arc::new(ready.description),
    };
    Ok((node, ready.make))
}

/// Finds what is at the ends of edges.
struct Ends<'a> {
    index: &'a Index<'a>,
    nodes: &'a [CheckedNode],
    places: BTreeMap<NodeId, usize>,
}

/// What is behind an end.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Found<'a> {
    /// The node, by its place in the list, and the name at the node.
    Node(usize, &'a str),
    /// A node that was refused, so nobody knows what it has.
    Refused,
    Nothing,
}

impl<'a> Ends<'a> {
    fn find(&self, end: Option<(NodeId, &'a str)>, kind: EndKind) -> Found<'a> {
        let Some((node, name)) = end else {
            return Found::Nothing;
        };
        let Some(&node) = self.places.get(&node) else {
            return Found::Refused;
        };
        let description = &self.nodes[node].description;
        let is_there = match kind {
            EndKind::Input => description.input(name).is_some(),
            EndKind::Output => description.output(name).is_some(),
            EndKind::Parameter => description.parameters().get(name).is_some(),
        };
        if is_there {
            Found::Node(node, name)
        } else {
            Found::Nothing
        }
    }

    /// The edge with what is at its ends. `None` if it is refused, or if one of its nodes is.
    fn check(
        &self,
        id: EdgeId,
        edge: &'a Edge,
        refusals: &mut Vec<Refusal>,
    ) -> Option<CheckedEdge> {
        let mut find = |end: &'a End, kind| match self.find(self.index.resolve(end, kind), kind) {
            Found::Node(node, name) => Some((node, name)),
            Found::Refused => None,
            Found::Nothing => {
                let end = end.clone();
                refusals.push(Refusal::NoEnd { id, end });
                None
            }
        };
        let from = find(&edge.from, EndKind::Output);
        let to = find(edge.to.end(), edge.to.kind());
        let ((from, output), (to, name)) = (from?, to?);
        let &(output, ref source) = self.nodes[from].description.output(output)?;
        let signal = source.signal;

        let target = self.check_target(id, signal, to, name, &edge.to);
        let (place, action, gain_unit) = target.map_err(|refusal| refusals.push(refusal)).ok()?;
        let gain = schedule::describe_gain(gain_unit).check(GAIN, 0, &edge.gain);
        let gain = gain.map_err(|error| refusals.push(Refusal::Gain { id, error }));
        Some(CheckedEdge {
            id,
            from,
            output,
            signal,
            to,
            place,
            action,
            gain: gain.ok()?,
            gain_unit,
            delay: 0,
        })
    }

    /// Where an edge with this signal leads at a node, and the unit of its gain.
    fn check_target(
        &self,
        id: EdgeId,
        from: Signal,
        node: usize,
        name: &str,
        target: &Target,
    ) -> Result<(LinkPlace, CvAction, Unit), Refusal> {
        let description = &self.nodes[node].description;
        match *target {
            Target::Input { number, .. } => {
                let input = description.input(name);
                let &(input, ref end) = input.expect("it was found before");
                let to = end.signal;
                let place = match (from, to) {
                    (Signal::Audio, Signal::Audio) => LinkPlace::Audio { input, number },
                    (Signal::Cv(from), Signal::Cv(to)) if from == to => {
                        LinkPlace::Cv { input, number }
                    }
                    (Signal::Notes, Signal::Notes) => LinkPlace::Notes { input, number },
                    _ => {
                        let or = None;
                        return Err(Refusal::Signals { id, from, to, or });
                    }
                };
                if number > 0 && !end.repeats {
                    return Err(Refusal::NoPlace { id, place: number });
                }
                Ok((place, CvAction::Replaces, Unit::Ratio))
            }
            Target::Parameter { place, action, .. } => {
                let parameters = description.parameters();
                let kind = parameters.get(name).expect("it was found before").kind();
                let own = kind.numbers().next().ok_or(Refusal::NotANumber(id))?;
                let (to, or, gain_unit) = match action {
                    CvAction::Replaces => {
                        let other = kind.numbers().nth(1).map(|other| Signal::Cv(other.unit));
                        (Signal::Cv(own.unit), other, Unit::Ratio)
                    }
                    CvAction::Moves if from == Signal::Cv(Unit::Plain) => {
                        (from, None, own.moved_by)
                    }
                    CvAction::Moves => (Signal::Cv(own.moved_by), None, Unit::Ratio),
                };
                if from != to && or != Some(from) {
                    return Err(Refusal::Signals { id, from, to, or });
                }
                let parameter = parameters.position_by_name(name, place);
                let parameter = parameter.ok_or(Refusal::NoPlace { id, place })?;
                Ok((LinkPlace::Parameter(parameter), action, gain_unit))
            }
        }
    }
}

//! The graph as an application builds it: nodes, edges and groups as plain data.
//!
//! ```
//! use tonemill_core::graph::{Edge, Graph, NodeId, NodeSpec};
//! use tonemill_core::nodes::{sink, source};
//! use tonemill_core::unit::Ratio;
//!
//! // An application takes names of its own, or random numbers.
//! const MICROPHONE: NodeId = NodeId::from_name("microphone");
//! let speakers: NodeId = "b8n5qjz1s3hd4".parse()?;
//!
//! let mut graph = Graph::default();
//! graph.nodes.insert(MICROPHONE, NodeSpec::new(source::NAME));
//! graph.nodes.insert(speakers, NodeSpec::new(sink::NAME));
//! let way = Edge::new((MICROPHONE, source::OUT), (speakers, sink::IN)).with_gain(Ratio(0.5));
//! graph.edges.insert("2zr0c1fv8kqxm".parse()?, way);
//! # Ok::<(), tonemill_core::graph::IdError>(())
//! ```

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::str::FromStr;

use crate::chance::Chance;
use crate::node::{InputKey, NodeLayouts, OutputKey};
use crate::parameter::{Key, ParameterType, Value, ValueType, Values};
use crate::preset::Preset;
use crate::unit::Ratio;

/// What a graph holds, by the ids that the application chose.
///
/// It says nothing about whether the graph makes sense. That needs the node types: see
/// [`check`](Self::check).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Graph {
    /// The nodes that are in no group.
    pub nodes: BTreeMap<NodeId, NodeSpec>,
    /// The edges that are in no group. An edge can lead into a group and out of it.
    pub edges: BTreeMap<EdgeId, Edge>,
    /// Graphs within this one.
    pub groups: BTreeMap<GroupId, Group>,
}

/// What a graph says of one node.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeSpec {
    /// The permanent name of its type.
    pub type_name: String,
    /// Its settings. What is missing takes its default.
    pub settings: Values,
    /// The first values of its parameters. What is missing takes its default.
    pub values: Values,
    /// The layouts that it got when the graph was [checked last](crate::edit::Edit::apply), and
    /// which it keeps when nothing reaches it any more. A saved graph needs them to sound the same.
    pub layouts: Option<NodeLayouts>,
    /// Whatever the application or a person wants to say of it, in Markdown.
    pub text: String,
}

impl NodeSpec {
    /// A node of this type, with everything at its default.
    #[must_use]
    pub fn new(type_name: impl Into<String>) -> Self {
        Self {
            type_name: type_name.into(),
            settings: Values::new(),
            values: Values::new(),
            layouts: None,
            text: String::new(),
        }
    }

    /// A node of this type with a copy of the settings and values of a preset.
    ///
    /// The [data](Preset::data) of the preset has to be in the store of the core as well. The module
    /// [`preset`](crate::preset) shows it.
    #[must_use]
    pub fn from_preset(type_name: impl Into<String>, preset: &Preset) -> Self {
        Self {
            settings: preset.settings.clone(),
            values: preset.values.clone(),
            ..Self::new(type_name)
        }
    }

    /// The same with a setting.
    #[must_use]
    pub fn with_setting<T: ValueType>(mut self, key: Key<T>, value: T) -> Self {
        self.settings.insert(key, value);
        self
    }

    /// The same with the first value of a parameter.
    #[must_use]
    pub fn with_value<T: ParameterType>(mut self, key: Key<T>, value: T) -> Self {
        self.values.insert(key, value);
        self
    }
}

/// The way from an output to an input or to a parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The output that it reads.
    pub from: End,
    /// Where it leads.
    pub to: Target,
    /// By how much it scales sound, a control value or the velocity of notes, until something
    /// else is sent. It is a [`Ratio`], and may be negative.
    ///
    /// If a signal without a unit moves a parameter, this is the depth, in the unit by which the
    /// parameter is moved.
    pub gain: Value,
    /// Whatever the application or a person wants to say of it, in Markdown.
    pub text: String,
}

impl Edge {
    /// An edge with a gain of 1, which is no depth. Both ends are given as an id and a key, and an
    /// input that repeats as [`KEY.at(number)`](Key::at).
    #[must_use]
    pub fn new(from: impl Into<End>, to: impl Into<Target>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            gain: Ratio(1.0).into(),
            text: String::new(),
        }
    }

    /// The same with another gain. For a level, it is `Ratio::from(Decibels(-6.0))`.
    #[must_use]
    pub fn with_gain(self, gain: impl Into<Value>) -> Self {
        Self {
            gain: gain.into(),
            ..self
        }
    }
}

/// An output, an input or a parameter, by the name that it has at a node or at a group.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct End {
    /// What has it.
    pub of: Owner,
    /// Its name there.
    pub name: String,
}

impl End {
    /// What has this name there.
    #[must_use]
    pub fn new(of: impl Into<Owner>, name: impl Into<String>) -> Self {
        Self {
            of: of.into(),
            name: name.into(),
        }
    }
}

impl<O: Into<Owner>, K: OutputKey> From<(O, Key<K>)> for End {
    fn from((of, key): (O, Key<K>)) -> Self {
        Self::new(of, key.name())
    }
}

/// What has inputs, outputs and parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// A node, also one in a group.
    Node(NodeId),
    /// A group, which has what it gives a name to.
    Group(GroupId),
}

/// Where an edge leads.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// To an input.
    Input {
        /// The input.
        end: End,
        /// Which one, if it repeats. The application chooses the numbers, and may leave gaps. They
        /// say in which order the inputs of a mix are added up. 0 if the input does not repeat.
        number: u32,
    },
    /// To a parameter that is a number, a time or a rate.
    Parameter {
        /// The parameter.
        end: End,
        /// Its [place](Key::at), if it repeats.
        place: u32,
        /// What the signal does to it.
        action: CvAction,
    },
}

impl Target {
    /// A parameter on which a CV signal acts.
    #[must_use]
    pub fn parameter<T: ParameterType>(
        of: impl Into<Owner>,
        key: Key<T>,
        action: CvAction,
    ) -> Self {
        Self::Parameter {
            end: End::new(of, key.name()),
            place: key.place(),
            action,
        }
    }

    /// The input or the parameter.
    #[must_use]
    pub const fn end(&self) -> &End {
        match self {
            Self::Input { end, .. } | Self::Parameter { end, .. } => end,
        }
    }
}

impl<O: Into<Owner>, K: InputKey> From<(O, Key<K>)> for Target {
    fn from((of, key): (O, Key<K>)) -> Self {
        Self::Input {
            end: End::new(of, key.name()),
            number: key.place(),
        }
    }
}

/// What a CV signal does to a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CvAction {
    /// It is the value, in the unit of the parameter. What was sent has no effect while the edge
    /// exists.
    Replaces,
    /// It moves the value, in the unit by which the parameter is moved, or without a unit and with
    /// the gain of the edge as its depth.
    Moves,
}

/// A graph that is used as one node.
///
/// It gives names to some of the inputs, outputs and parameters of the nodes and groups that it
/// itself holds, so that an edge need not know what is inside. An input that repeats does so under
/// the name of the group as well, with the same numbers.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Group {
    /// What it holds.
    pub graph: Graph,
    /// Its inputs, and which one inside each of them is.
    pub inputs: BTreeMap<String, End>,
    /// Its outputs.
    pub outputs: BTreeMap<String, End>,
    /// Its parameters.
    pub parameters: BTreeMap<String, End>,
    /// Whatever the application or a person wants to say of it, in Markdown.
    pub text: String,
}

/// What an [`End`] can be, as each kind has names of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndKind {
    /// An input.
    Input,
    /// An output.
    Output,
    /// A parameter.
    Parameter,
}

impl Target {
    pub(crate) const fn kind(&self) -> EndKind {
        match self {
            Self::Input { .. } => EndKind::Input,
            Self::Parameter { .. } => EndKind::Parameter,
        }
    }
}

impl Group {
    /// The node behind a name, and the name that the end has there. An application needs both to send
    /// something, as it sends to nodes. `None` if the name leads nowhere.
    ///
    /// A name leads only to what the group itself holds, and so never back to the group.
    #[must_use]
    pub fn resolve(&self, name: &str, kind: EndKind) -> Option<(NodeId, &str)> {
        self.graph.resolve(self.names(kind).get(name)?, kind)
    }

    pub(crate) const fn names(&self, kind: EndKind) -> &BTreeMap<String, End> {
        match kind {
            EndKind::Input => &self.inputs,
            EndKind::Output => &self.outputs,
            EndKind::Parameter => &self.parameters,
        }
    }

    /// Forgets the names that lead nowhere.
    pub(crate) fn forget_lost_names(&mut self) {
        for (kind, names) in [
            (EndKind::Input, &mut self.inputs),
            (EndKind::Output, &mut self.outputs),
            (EndKind::Parameter, &mut self.parameters),
        ] {
            names.retain(|_, end| self.graph.resolve(end, kind).is_some());
        }
    }
}

impl Graph {
    /// This graph and those of all groups in it, each before the ones that it holds.
    fn with_groups(&self) -> Vec<&Self> {
        let mut graphs = vec![self];
        let mut next = 0;
        while let Some(graph) = graphs.get(next) {
            let inside = graph.groups.values().map(|group| &group.graph);
            graphs.extend(inside.collect::<Vec<_>>());
            next += 1;
        }
        graphs
    }

    /// All nodes, also those in groups, in the order of their ids.
    #[must_use]
    pub fn all_nodes(&self) -> BTreeMap<NodeId, &NodeSpec> {
        let graphs = self.with_groups().into_iter();
        graphs
            .flat_map(|graph| graph.nodes.iter().map(|(&id, node)| (id, node)))
            .collect()
    }

    /// All edges, also those in groups, in the order of their ids.
    #[must_use]
    pub fn all_edges(&self) -> BTreeMap<EdgeId, &Edge> {
        let graphs = self.with_groups().into_iter();
        graphs
            .flat_map(|graph| graph.edges.iter().map(|(&id, edge)| (id, edge)))
            .collect()
    }

    /// All groups, also those in groups, in the order of their ids.
    #[must_use]
    pub fn all_groups(&self) -> BTreeMap<GroupId, &Group> {
        let graphs = self.with_groups().into_iter();
        graphs
            .flat_map(|graph| graph.groups.iter().map(|(&id, group)| (id, group)))
            .collect()
    }

    /// Shows every graph to a function, those of groups first.
    pub(crate) fn visit_mut(&mut self, visit: &mut impl FnMut(&mut Self)) {
        for group in self.groups.values_mut() {
            group.graph.visit_mut(visit);
        }
        visit(self);
    }

    /// The graph that itself holds something: this one, or that of a group.
    pub(crate) fn holder_mut(&mut self, id: Id) -> Option<&mut Self> {
        let is_here = match id {
            Id::Node(id) => self.nodes.contains_key(&id),
            Id::Edge(id) => self.edges.contains_key(&id),
            Id::Group(id) => self.groups.contains_key(&id),
        };
        if is_here {
            return Some(self);
        }
        let mut groups = self.groups.values_mut();
        groups.find_map(|group| group.graph.holder_mut(id))
    }

    /// Whether a node, an edge or a group has an id with this number.
    pub(crate) fn uses(&self, number: u64) -> bool {
        self.nodes.contains_key(&NodeId(number))
            || self.edges.contains_key(&EdgeId(number))
            || self.groups.contains_key(&GroupId(number))
            || self.groups.values().any(|group| group.graph.uses(number))
    }

    /// The ids of everything in it, an id that is there twice also twice.
    pub(crate) fn ids(&self) -> impl Iterator<Item = Id> {
        self.with_groups().into_iter().flat_map(|graph| {
            let nodes = graph.nodes.keys().copied().map(Id::Node);
            let edges = graph.edges.keys().copied().map(Id::Edge);
            let groups = graph.groups.keys().copied().map(Id::Group);
            nodes.chain(edges).chain(groups)
        })
    }

    /// The node behind the end that a group names, which is one of what this graph itself holds.
    fn resolve<'a>(&'a self, end: &'a End, kind: EndKind) -> Option<(NodeId, &'a str)> {
        match end.of {
            Owner::Node(id) => self.nodes.contains_key(&id).then_some((id, &end.name)),
            Owner::Group(id) => self.groups.get(&id)?.resolve(&end.name, kind),
        }
    }
}

/// Everything in a graph and its groups, to look it up by its id.
#[derive(Debug)]
pub(crate) struct Index<'a> {
    pub(crate) nodes: BTreeMap<NodeId, &'a NodeSpec>,
    pub(crate) edges: BTreeMap<EdgeId, &'a Edge>,
    pub(crate) groups: BTreeMap<GroupId, &'a Group>,
}

impl<'a> Index<'a> {
    pub(crate) fn new(graph: &'a Graph) -> Self {
        Self {
            nodes: graph.all_nodes(),
            edges: graph.all_edges(),
            groups: graph.all_groups(),
        }
    }

    /// The node behind an end, and the name that the end has there. `None` if there is no such node
    /// or group, or if the group does not know the name. Whether the node knows it is not known
    /// here.
    pub(crate) fn resolve(&self, end: &'a End, kind: EndKind) -> Option<(NodeId, &'a str)> {
        match end.of {
            Owner::Node(id) => self.nodes.contains_key(&id).then_some((id, &end.name)),
            Owner::Group(id) => self.groups.get(&id)?.resolve(&end.name, kind),
        }
    }
}

/// The characters of an id. Those that people mix up are missing: i, l, o and u.
const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
/// Bits in one of them.
const BITS: u32 = 5;
/// Characters in an id, of which the first one carries only four bits.
const LENGTH: usize = 13;

fn write_id(id: u64, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut text = [0; LENGTH];
    for (place, digit) in text.iter_mut().rev().enumerate() {
        let shifted = id >> (BITS as usize * place);
        *digit = DIGITS[(shifted % 32) as usize];
    }
    f.pad(std::str::from_utf8(&text).map_err(|_| fmt::Error)?)
}

fn read_id(text: &str) -> Result<u64, IdError> {
    if text.len() != LENGTH {
        return Err(IdError);
    }
    text.bytes().try_fold(0_u64, |id, digit| {
        let value = DIGITS.iter().position(|known| *known == digit);
        let value = value.ok_or(IdError)? as u64;
        Ok(id.checked_mul(32).ok_or(IdError)? + value)
    })
}

/// A text that is not an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdError;

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an id has 13 of the characters 0 to 9 and a to z without i, l, o and u")
    }
}

impl Error for IdError {}

/// The number of an id that follows from a name. The kind of the id is its seed, so that a node and an
/// edge with the same name have different ones.
const fn number_from_name(kind: u64, name: &str) -> u64 {
    let (mut number, mut rest) = (Chance::new(kind), name.as_bytes());
    while let [byte, others @ ..] = rest {
        number = number.of(*byte as u64);
        rest = others;
    }
    number.bits()
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident = $kind:literal;)*) => {$(
        $(#[$doc])*
        ///
        /// It is a random number, or one that [follows from a name](Self::from_name), and never
        /// counts up. It is different from the ids of all other nodes, edges and groups in the graph.
        /// It is written with 13 characters, which are in the same order as the numbers.
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            /// The id with this number.
            #[must_use]
            pub const fn new(id: u64) -> Self {
                Self(id)
            }

            /// The id that follows from a name, always the same one.
            ///
            /// The chance of a node follows from its id, so with another name it sounds a little
            /// different. The bytes of the name count, so an accent that is written in another way in
            /// Unicode gives another id.
            ///
            /// A node, an edge and a group may share a name, two of a kind may not: in a [`Graph`],
            /// the later one takes the place of the earlier, without an error.
            #[must_use]
            pub const fn from_name(name: &str) -> Self {
                Self(number_from_name($kind, name))
            }

            /// Its number.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_id(self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, IdError> {
                read_id(text).map(Self)
            }
        }
    )*};
}

ids! {
    /// The id of a node.
    NodeId = 1;
    /// The id of an edge.
    EdgeId = 2;
    /// The id of a group.
    GroupId = 3;
}

/// An id of any kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Id {
    /// That of a node.
    Node(NodeId),
    /// That of an edge.
    Edge(EdgeId),
    /// That of a group.
    Group(GroupId),
}

impl Id {
    /// Its number, which no other id in the graph has.
    #[must_use]
    pub const fn get(self) -> u64 {
        match self {
            Self::Node(id) => id.0,
            Self::Edge(id) => id.0,
            Self::Group(id) => id.0,
        }
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "node {id}"),
            Self::Edge(id) => write!(f, "edge {id}"),
            Self::Group(id) => write!(f, "group {id}"),
        }
    }
}

macro_rules! owners {
    ($($id:ident => $owner:ident;)*) => {$(
        impl From<$id> for Owner {
            fn from(id: $id) -> Self {
                Self::$owner(id)
            }
        }
    )*};
}

owners! {
    NodeId => Node;
    GroupId => Group;
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "node {id}"),
            Self::Group(id) => write!(f, "group {id}"),
        }
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\" of {}", self.name, self.of)
    }
}

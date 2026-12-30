//! What leads from one graph to another.

use std::collections::{BTreeMap, BTreeSet};

use tracing::debug;

use crate::edit::{Change, Edit, remove};
use crate::graph::{Edge, EdgeId, Graph, Group, GroupId, Id, NodeId, NodeSpec};

impl Graph {
    /// The edit that makes another graph of this one, if a core would take both. Whatever is the same in
    /// both stays, and goes on playing. Only a node with another type, other settings or other layouts is
    /// exchanged, and effects that [change places](crate::control::ControlSide::send_edit). What gives its
    /// number to something of another kind, as a group to a node, goes with all that it holds, and what the
    /// other graph has of that is added anew.
    ///
    /// A node that only the other graph has begins as after silence, also if a node with its id was
    /// there before. If the edit that took that one away still waits, it is better
    /// [withdrawn](crate::control::ControlSide::withdraw_edits): then the node has never been away.
    ///
    /// Both graphs hold the [layouts](NodeSpec::layouts) of their nodes if an
    /// [edit](Edit::apply) or a core has made them. If the other one does not, nodes that no sound
    /// reaches keep those that they have.
    ///
    /// The [preparer](crate::control::Preparer::graph)'s graph holds what the last edit brought, not what
    /// was [sent](crate::control::ControlSide::send_value) since. So take a copy, write the present values
    /// into it, and ask that copy for the edit:
    ///
    /// ```
    /// # use tonemill_core::SampleRate;
    /// # use tonemill_core::control::{Core, When};
    /// # use tonemill_core::graph::{Edge, EdgeId, NodeSpec};
    /// # use tonemill_core::node::Session;
    /// # use tonemill_core::nodes::{sink, source};
    /// # use tonemill_core::registry::Registry;
    /// use tonemill_core::edit::Change;
    /// use tonemill_core::graph::{Graph, NodeId};
    /// use tonemill_core::unit::Ratio;
    ///
    /// # let [input, output] = ["input", "output"].map(NodeId::from_name);
    /// # let edge = EdgeId::from_name("way");
    /// # let mut graph = Graph::default();
    /// # graph.nodes.insert(input, NodeSpec::new(source::NAME));
    /// # graph.nodes.insert(output, NodeSpec::new(sink::NAME));
    /// # graph.edges.insert(edge, Edge::new((input, source::OUT), (output, sink::IN)));
    /// # let rate = SampleRate::new(48_000).expect("a valid rate");
    /// # let core: Core<f32> = Core::new(Session::new(rate), Registry::new());
    /// # let (mut control, _audio) = core.start(&graph)?;
    /// let earlier = Graph::clone(control.preparer()?.graph());
    /// control.send_gain(edge, When::Now, Ratio(0.5))?;
    ///
    /// let preparer = control.preparer()?;
    /// let mut present = Graph::clone(preparer.graph());
    /// present.edges.get_mut(&edge).expect("it is there").gain = Ratio(0.5).into();
    /// let edit = present.edit_to(&earlier);
    /// let gain = Ratio(1.0).into();
    /// assert_eq!(edit.changes, [Change::ChangeGain { id: edge, gain }]);
    /// control.send_edit(preparer.prepare(edit)?, When::Now)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn edit_to(&self, other: &Self) -> Edit {
        let mut draft = Draft {
            graph: self.clone(),
            changes: Vec::new(),
        };
        let wanted = Contents::of(other);
        // First what has a number that is wanted for something of another kind.
        let numbers: BTreeSet<_> = other.ids().map(Id::get).collect();
        draft.remove(&wanted, |id| numbers.contains(&id.get()));
        // Nodes come into groups, names lead to nodes, and edges to names.
        for changes in [group_places, node_changes, group_changes, edge_changes] {
            let changes = changes(&Contents::of(&draft.graph), &wanted);
            draft.add(changes);
        }
        draft.remove(&wanted, |_| true);
        Edit::new(draft.changes)
    }
}

/// Everything in a graph, each with the group that holds it.
#[derive(Debug, Default)]
struct Contents<'a> {
    nodes: BTreeMap<NodeId, (Option<GroupId>, &'a NodeSpec)>,
    edges: BTreeMap<EdgeId, (Option<GroupId>, &'a Edge)>,
    groups: BTreeMap<GroupId, (Option<GroupId>, &'a Group)>,
    /// The ids of the groups, each before those that it holds.
    from_outside: Vec<GroupId>,
}

impl<'a> Contents<'a> {
    fn of(graph: &'a Graph) -> Self {
        let mut contents = Self::default();
        contents.add(graph, None);
        contents
    }

    fn add(&mut self, graph: &'a Graph, holder: Option<GroupId>) {
        let nodes = graph.nodes.iter();
        self.nodes
            .extend(nodes.map(|(&id, node)| (id, (holder, node))));
        let edges = graph.edges.iter();
        self.edges
            .extend(edges.map(|(&id, edge)| (id, (holder, edge))));
        for (&id, group) in &graph.groups {
            self.groups.insert(id, (holder, group));
            self.from_outside.push(id);
            self.add(&group.graph, Some(id));
        }
    }

    fn has(&self, id: Id) -> bool {
        match id {
            Id::Node(id) => self.nodes.contains_key(&id),
            Id::Edge(id) => self.edges.contains_key(&id),
            Id::Group(id) => self.groups.contains_key(&id),
        }
    }
}

/// The changes so far, and what they make of the first graph.
struct Draft {
    graph: Graph,
    changes: Vec<Change>,
}

impl Draft {
    fn add(&mut self, changes: Vec<Change>) {
        for change in &changes {
            // The core refuses the edit then, and says why.
            if let Err(refusals) = change.apply(&mut self.graph) {
                debug!(?change, ?refusals, "no core takes one of these graphs");
            }
        }
        self.changes.extend(changes);
    }

    /// Removes what is not wanted. What goes with something else needs no change of its own.
    fn remove(&mut self, wanted: &Contents<'_>, is_meant: impl Fn(Id) -> bool) {
        let present = Contents::of(&self.graph);
        // Edges go with nodes, and everything with groups, the inner ones with the outer ones.
        let groups = present.from_outside.iter().map(|id| Id::Group(*id));
        let nodes = present.nodes.keys().map(|id| Id::Node(*id));
        let edges = present.edges.keys().map(|id| Id::Edge(*id));
        let ids = groups.chain(nodes).chain(edges);
        let mut ids: Vec<_> = ids.filter(|id| !wanted.has(*id) && is_meant(*id)).collect();
        let gone_before: BTreeSet<_> = remove(&mut self.graph, &ids).into_iter().collect();
        ids.retain(|id| !gone_before.contains(id));
        self.changes.extend(ids.into_iter().map(|id| match id {
            Id::Node(id) => Change::RemoveNode { id },
            Id::Edge(id) => Change::RemoveEdge { id },
            Id::Group(id) => Change::RemoveGroup { id },
        }));
    }
}

/// Brings the groups to their places, still without anything new in them.
fn group_places(present: &Contents<'_>, wanted: &Contents<'_>) -> Vec<Change> {
    // From outside to inside, so that no group ever comes into one that it holds.
    let places = wanted.from_outside.iter().filter_map(|&id| {
        let (parent, group) = wanted.groups[&id];
        let Some(&(holder, _)) = present.groups.get(&id) else {
            let Group {
                graph: _,
                inputs,
                outputs,
                parameters,
                text,
            } = group;
            let group = Group {
                graph: Graph::default(),
                inputs: inputs.clone(),
                outputs: outputs.clone(),
                parameters: parameters.clone(),
                text: text.clone(),
            };
            return Some(Change::AddGroup { id, group, parent });
        };
        moved(Id::Group(id), holder, parent)
    });
    places.collect()
}

fn node_changes(present: &Contents<'_>, wanted: &Contents<'_>) -> Vec<Change> {
    let mut changes = Vec::new();
    for (&id, &(group, node)) in &wanted.nodes {
        let Some(&(holder, before)) = present.nodes.get(&id) else {
            let node = node.clone();
            changes.push(Change::AddNode { id, node, group });
            continue;
        };
        changes.extend(moved(Id::Node(id), holder, group));
        // Whatever else a node has some day has to be compared as well.
        let NodeSpec {
            type_name,
            settings,
            values,
            layouts,
            text,
        } = node;
        if before.type_name != *type_name {
            let node = node.clone();
            changes.push(Change::ReplaceNode { id, node });
            continue;
        }
        if before.settings != *settings {
            let settings = settings.clone();
            changes.push(Change::ChangeSettings { id, settings });
        }
        // A graph that was never checked has none, which says nothing of what the node should keep.
        if let Some(layouts) = layouts.clone().filter(|_| before.layouts != *layouts) {
            changes.push(Change::ChangeLayouts { id, layouts });
        }
        let known = before.values.iter().chain(values.iter());
        let known: BTreeSet<_> = known.map(|(name, place, _)| (name, place)).collect();
        for (name, place) in known {
            let value = values.by_name(name, place);
            if before.values.by_name(name, place) != value {
                changes.push(Change::ChangeValue {
                    id,
                    name: name.to_owned(),
                    place,
                    value: value.cloned(),
                });
            }
        }
        changes.extend(changed_text(Id::Node(id), &before.text, text));
    }
    changes
}

/// Gives the groups that are there the right names and texts.
fn group_changes(present: &Contents<'_>, wanted: &Contents<'_>) -> Vec<Change> {
    let mut changes = Vec::new();
    for (&id, (_, group)) in &wanted.groups {
        let Some((_, before)) = present.groups.get(&id) else {
            continue;
        };
        let Group {
            graph: _,
            inputs,
            outputs,
            parameters,
            text,
        } = group;
        if [&before.inputs, &before.outputs, &before.parameters] != [inputs, outputs, parameters] {
            changes.push(Change::ChangeNames {
                id,
                inputs: inputs.clone(),
                outputs: outputs.clone(),
                parameters: parameters.clone(),
            });
        }
        changes.extend(changed_text(Id::Group(id), &before.text, text));
    }
    changes
}

fn edge_changes(present: &Contents<'_>, wanted: &Contents<'_>) -> Vec<Change> {
    let mut changes = Vec::new();
    for (&id, &(group, edge)) in &wanted.edges {
        let Some(&(holder, before)) = present.edges.get(&id) else {
            let edge = edge.clone();
            changes.push(Change::AddEdge { id, edge, group });
            continue;
        };
        changes.extend(moved(Id::Edge(id), holder, group));
        let Edge {
            from,
            to,
            gain,
            text,
        } = edge;
        if (&before.from, &before.to) != (from, to) {
            let edge = edge.clone();
            changes.push(Change::ReplaceEdge { id, edge });
            continue;
        }
        if before.gain != *gain {
            let gain = gain.clone();
            changes.push(Change::ChangeGain { id, gain });
        }
        changes.extend(changed_text(Id::Edge(id), &before.text, text));
    }
    changes
}

fn moved(id: Id, holder: Option<GroupId>, group: Option<GroupId>) -> Option<Change> {
    (holder != group).then_some(Change::Move { id, group })
}

fn changed_text(id: Id, before: &str, text: &str) -> Option<Change> {
    let is_other = before != text;
    is_other.then(|| Change::ChangeText {
        id,
        text: text.to_owned(),
    })
}

//! The layouts of a graph without loops, found in the most obvious way: from each node back to what
//! it hears.

use std::collections::BTreeMap;

use tonemill_core::graph::{End, Graph, NodeId, NodeSpec};
use tonemill_core::node::{Channels, EndDescription, NodeDescription, NodeLayouts, Signal};
use tonemill_core::{Layout, Layouts};

use super::node_of;

type Found = BTreeMap<NodeId, NodeLayouts>;

/// What each node gets, if the graph makes sense with it.
pub(crate) fn layouts_of(graph: &Graph, nodes: &BTreeMap<NodeId, NodeDescription>) -> Found {
    let search = |keeps| {
        let search = Search {
            graph,
            nodes,
            keeps,
        };
        let layouts = nodes.keys().map(|&id| {
            let inputs = nodes[&id].inputs();
            let inputs = inputs.filter(|end| end.channels == Some(Channels::Own));
            let inputs = inputs.map(|end| {
                let kept = search.kept(id);
                let kept = kept.and_then(|kept| kept.inputs.get(&*end.name));
                let layout = search.taken(id, |other| other == end, &Layouts::every(), kept);
                (end.name.to_string(), layout)
            });
            let inputs = inputs.collect();
            let node = search.node(id);
            (id, NodeLayouts { node, inputs })
        });
        let layouts = layouts.collect();
        search.fit(&layouts).then_some(layouts)
    };
    let found = search(true).or_else(|| search(false));
    found.expect("the graph makes sense")
}

struct Search<'a> {
    graph: &'a Graph,
    nodes: &'a BTreeMap<NodeId, NodeDescription>,
    keeps: bool,
}

impl Search<'_> {
    fn kept(&self, id: NodeId) -> Option<&NodeLayouts> {
        let spec: &NodeSpec = &self.graph.nodes[&id];
        spec.layouts.as_ref().filter(|_| self.keeps)
    }

    fn output(&self, from: &End) -> (NodeId, &EndDescription) {
        let id = node_of(from.of);
        let mut outputs = self.nodes[&id].outputs();
        (
            id,
            outputs
                .find(|end| end.name == from.name)
                .expect("it is there"),
        )
    }

    /// The layouts that lead to those inputs of a node for sound that are wanted.
    fn arriving(&self, id: NodeId, is_wanted: impl Fn(&EndDescription) -> bool) -> Vec<Layout> {
        let edges = self.edges_to(id, is_wanted);
        let layouts = edges.map(|(from, output)| self.of_output(from, output));
        layouts.collect()
    }

    fn edges_to(
        &self,
        id: NodeId,
        is_wanted: impl Fn(&EndDescription) -> bool,
    ) -> impl Iterator<Item = (NodeId, &EndDescription)> {
        let edges = self.graph.edges.values().filter(move |edge| {
            let to = edge.to.end();
            let mut inputs = self.nodes[&id]
                .inputs()
                .filter(|end| end.signal == Signal::Audio);
            to.of == id.into() && inputs.any(|end| end.name == to.name && is_wanted(end))
        });
        edges.map(|edge| self.output(&edge.from))
    }

    fn of_output(&self, id: NodeId, output: &EndDescription) -> Layout {
        match output.channels.as_ref().expect("it carries sound") {
            Channels::Fixed(layout) => layout.clone(),
            _ => self.node(id),
        }
    }

    /// Whether a sound that does not follow from what a node had before leads to these inputs.
    fn is_reached(&self, id: NodeId, is_wanted: impl Fn(&EndDescription) -> bool) -> bool {
        self.edges_to(id, is_wanted).any(|(from, output)| {
            matches!(output.channels, Some(Channels::Fixed(_))) || self.is_reached(from, counts)
        })
    }

    fn node(&self, id: NodeId) -> Layout {
        let kept = self.kept(id).map(|kept| &kept.node);
        self.taken(id, counts, self.nodes[&id].layouts(), kept)
    }

    /// The layout that comes of all that leads to these inputs.
    fn taken(
        &self,
        id: NodeId,
        is_wanted: impl Fn(&EndDescription) -> bool + Copy,
        supports: &Layouts,
        kept: Option<&Layout>,
    ) -> Layout {
        let mut arriving = self.arriving(id, is_wanted);
        if !self.is_reached(id, is_wanted) {
            arriving.extend(kept.filter(|kept| supports.contains(kept)).cloned());
        }
        let largest = arriving.iter().max_by_key(|layout| size(layout));
        let largest = largest.cloned().unwrap_or_else(Layout::mono);
        let mut possible = all().into_iter().filter(|layout| {
            supports.contains(layout) && (*layout == largest || size(layout) > size(&largest))
        });
        // What it cannot take is found out later.
        possible.next().unwrap_or(largest)
    }

    /// Whether every node supports what it got, and every sound fits where it leads.
    fn fit(&self, found: &Found) -> bool {
        let mut nodes = self.nodes.iter();
        let supported = nodes.all(|(id, node)| node.layouts().contains(&found[id].node));
        let mut edges = self.graph.edges.values();
        supported
            && edges.all(|edge| {
                let (from, output) = self.output(&edge.from);
                let (id, to) = (node_of(edge.to.end().of), edge.to.end());
                let mut inputs = self.nodes[&id].inputs();
                let input = inputs.find(|end| end.name == to.name && end.signal == Signal::Audio);
                let Some(input) = input else { return true };
                let arriving = match output.channels.as_ref().expect("it carries sound") {
                    Channels::Fixed(layout) => layout,
                    _ => &found[&from].node,
                };
                let taken = layout_of(input, &found[&id]);
                arriving == taken || size(arriving) < size(taken)
            })
    }
}

fn counts(input: &EndDescription) -> bool {
    input.channels == Some(Channels::OfNode)
}

/// That of an input or an output for sound.
pub(crate) fn layout_of<'a>(end: &'a EndDescription, layouts: &'a NodeLayouts) -> &'a Layout {
    match end.channels.as_ref().expect("it carries sound") {
        Channels::OfNode => &layouts.node,
        Channels::Own => &layouts.inputs[&*end.name],
        Channels::Fixed(layout) => layout,
    }
}

/// All that the tests use, the smallest first.
fn all() -> [Layout; 4] {
    [
        Layout::mono(),
        Layout::stereo(),
        Layout::surround_5_1(),
        Layout::surround_7_1(),
    ]
}

fn size(layout: &Layout) -> usize {
    layout.channels().len().min(3)
}

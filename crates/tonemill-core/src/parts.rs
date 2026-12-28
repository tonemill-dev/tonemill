//! What the audio side has after an edit, as the control side keeps account of it.

use std::collections::BTreeMap;
use std::iter::repeat_n;
use std::ops::Range;
use std::sync::Arc;

use crate::Layout;
use crate::condition::ParameterNumber;
use crate::edit::EditNumber;
use crate::exchange::Returned;
use crate::fade::{Stage, Stages};
use crate::graph::{CvAction, EdgeId, NodeId};
use crate::node::{NodeDescription, NodeLayouts};
use crate::parameter::Kind;
use crate::schedule::{BySlot, Output, Room, Running, Slot, Slots};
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
    pub(crate) old_gains: BTreeMap<Slot, EditNumber>,
    /// The first sample at which all fades are over, as far as the control side can tell.
    pub(crate) over: u64,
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
    /// In the order of their places.
    pub(crate) links: Vec<Link>,
    /// If it is no longer in the graph.
    pub(crate) leaves: Option<Leaving>,
}

/// When a part is of no use any more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Leaving {
    /// Once the fades of this one are over, which is when those of all earlier ones are.
    pub(crate) edit: EditNumber,
    /// The same as a sample, as far as the control side can tell.
    pub(crate) end: u64,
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
    /// `None` if there is nothing from here on, or nothing to hear of an edge any more.
    pub(crate) way: Option<Way>,
    /// Whether it is an edge, also when nothing of it is to hear any more.
    pub(crate) is_edge: bool,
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
}

/// How sound or CV begins to be heard. Notes have no fades and always begin at their sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Entrance {
    /// It fades in, while what was there fades out.
    Fades,
    /// It is whole from its first sample on if its output was [silent](crate::schedule::AudioOut)
    /// before, as at the attack of an instrument. Otherwise it fades in.
    Begins,
    /// It is whole from its first sample on, while what was there fades out.
    AtOnce,
    /// It has always been there for its reader, which is new as well.
    WasThere,
}

/// An edge, from the output of a part.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    pub(crate) from: Output,
    /// That of the output. `None` if it brings no sound.
    pub(crate) layout: Option<Layout>,
    pub(crate) gain: Slot,
    /// Counts only for a parameter.
    pub(crate) action: CvAction,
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

    /// The first sample from which on one of its layers has to be computed before the reader.
    pub(crate) fn needs_from(&self, layer: &Layer) -> u64 {
        match layer.coming {
            Some(coming) if coming.entrance == Entrance::WasThere && !self.is_for_notes() => {
                coming.fade.sample
            }
            _ => layer.begin(),
        }
    }

    /// The stage of each layer in a control step, as far as the control side can tell, from the last
    /// one to the first.
    pub(crate) fn stages(
        &self,
        step: Range<u64>,
        length: u64,
    ) -> impl Iterator<Item = (&Layer, Stage)> {
        let length = if self.is_for_notes() { 0 } else { length };
        let mut stages = Stages::new(step, length);
        let layers = self.layers.iter().rev();
        layers.map(move |layer| (layer, stages.of(layer.begin())))
    }

    /// Lets something take the place of what is there.
    pub(crate) fn push(&mut self, way: Option<Way>, coming: Coming) {
        self.layers.push(Layer {
            is_edge: way.is_some(),
            way,
            coming: Some(coming),
        });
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
    }

    /// The unit of an input for CV.
    pub(crate) fn unit_of(&self, input: usize) -> Unit {
        let ends = self.description.inputs();
        let unit = ends.filter_map(|end| end.signal.unit()).nth(input);
        unit.expect("the edge was checked")
    }

    /// The part without what these fades have replaced. `None` if it was itself one of that.
    fn settled(this: &Arc<Self>, is_over: impl Fn(EditNumber) -> bool) -> Option<Arc<Self>> {
        if this.leaves.is_some_and(|leaves| is_over(leaves.edit)) {
            return None;
        }
        let is_over = |layer: &Layer| layer.coming.is_some_and(|coming| is_over(coming.fade.edit));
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
        // An edge that a loop has cut off can still have notes to end.
        part.links
            .retain(|link| link.layers.iter().any(|layer| layer.is_edge));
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
            old_gains: old_gains
                .filter(|(_, edit)| !is_over(**edit))
                .map(|(&slot, &edit)| (slot, edit))
                .collect(),
        }
    }

    /// By how many samples the node in a place hears the music later. 0 if there is none.
    pub(crate) fn lag(&self, slot: Slot) -> u64 {
        self.all.get(slot).map_or(0, |part| part.lag)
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

    /// The most edges for notes that one node can hear in one control step. It hears old ones until
    /// others take their places.
    pub(crate) fn most_note_edges(&self) -> usize {
        let counts = self.all.iter().map(|(_, part)| {
            let links = part.links.iter().filter(|link| link.is_for_notes());
            links.map(|link| link.layers.len()).sum()
        });
        counts.max().unwrap_or(0)
    }
}

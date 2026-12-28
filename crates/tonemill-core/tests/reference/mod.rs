//! What a graph of the [simplest nodes](crate::simple) has to give while it is edited, computed in
//! the most obvious way: one control step after the other, and in it each node after all that it
//! hears. There is no order to find, no silence, no place that is used twice, and nothing is thrown
//! away: a node that an edit replaces stays beside the next one, and fades are computed sample by
//! sample.

mod layouts;

use std::collections::{BTreeMap, BTreeSet};

use layouts::layout_of;
pub(crate) use layouts::layouts_of;

use tonemill_core::curve::Curve;
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Owner, Target};
use tonemill_core::live::{Cv, LiveValue};
use tonemill_core::node::{NodeDescription, NodeLayouts, Session, Signal};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::{Description, Descriptions, Kind, Name, Reading, Value};
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Hertz, QuarterNotes, Unit};
use tonemill_core::{
    AudioBuffer, Conversion, Flicks, Layout, NoteAction, NoteEvent, NoteOrigin, Sample, Transport,
    math,
};

use crate::simple::{self, Voices};

/// Something that an application sends.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sent {
    pub(crate) time: Flicks,
    /// The control step in which it applies, as the audio side knows of it by then. For the end of
    /// curves, that in which the audio side learns of it.
    pub(crate) arrives: usize,
    pub(crate) what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum What {
    Note(NodeId, NoteAction),
    Value(NodeId, String, Value),
    Curve(NodeId, String, Curve),
    Gain(EdgeId, Value),
    GainCurve(EdgeId, Curve),
    Transport(Transport),
    Edit(Edit),
    /// The end of the curves that were sent before it, at its time.
    Stop(Stopped),
}

/// For what curves end.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stopped {
    Everything,
    Node(NodeId),
    Parameter(NodeId, String),
    Gain(EdgeId),
}

impl Stopped {
    pub(crate) fn has(&self, what: &What) -> bool {
        match (self, what) {
            (_, What::Edit(_) | What::Stop(_)) => false,
            (Self::Everything, _) => true,
            (Self::Node(node), What::Note(id, _) | What::Value(id, ..) | What::Curve(id, ..)) => {
                id == node
            }
            (Self::Parameter(node, own), What::Value(id, name, _) | What::Curve(id, name, _)) => {
                id == node && name == own
            }
            (Self::Gain(edge), What::Gain(id, _) | What::GainCurve(id, _)) => id == edge,
            _ => false,
        }
    }
}

/// A session, and what holds before anything is sent.
pub(crate) struct Reference<'a, S> {
    pub(crate) types: &'a Registry<S>,
    pub(crate) session: &'a Session,
    pub(crate) transport: Transport,
    /// The sound of a source, by its channel and its sample.
    pub(crate) source: fn(NodeId, usize, u64) -> f64,
    /// How many control steps to compute.
    pub(crate) steps: usize,
}

/// The sound of every sink, by its number of channels as well, as an edit can change that. Where two
/// sinks have the same, they are added up.
pub(crate) type Sounds<S> = BTreeMap<(NodeId, usize), Vec<Vec<S>>>;

/// Samples of each channel, or values at the start and the end of a control step.
type Sound<S> = Vec<Vec<S>>;
type Ends<S> = [S; 2];

/// What a node gives in a control step, by the names of its outputs.
#[derive(Default, Clone)]
struct Given<S> {
    audio: BTreeMap<&'static str, Sound<S>>,
    cv: BTreeMap<&'static str, Ends<S>>,
    notes: BTreeMap<&'static str, Vec<NoteEvent>>,
}

impl<S> World<S> {
    /// All that can be moved by what is withdrawn.
    fn moving(&mut self, what: &Stopped) -> Vec<&mut Moving> {
        match what {
            Stopped::Everything => {
                let players = self.players.iter_mut();
                let parameters = players.flat_map(|player| player.parameters.values_mut());
                let gains = self.gains.iter_mut().map(|(_, gain)| gain);
                parameters.chain(gains).collect()
            }
            Stopped::Node(id) => {
                let player = self.nodes.get(id).map(|player| &mut self.players[*player]);
                let parameters = player
                    .into_iter()
                    .flat_map(|own| own.parameters.values_mut());
                parameters.collect()
            }
            Stopped::Parameter(id, name) => {
                let player = self.nodes.get(id).map(|player| &mut self.players[*player]);
                let parameter = player.and_then(|own| own.parameters.get_mut(name));
                parameter.into_iter().collect()
            }
            Stopped::Gain(id) => {
                let gain = self.edges.get(id).map(|gain| &mut self.gains[*gain].1);
                gain.into_iter().collect()
            }
        }
    }
}

/// A value that can move.
#[derive(Clone)]
struct Moving {
    /// What its node began with, before anything that was sent reached it.
    first: LiveValue,
    live: LiveValue,
    /// Which withdrawals end its curve.
    ends: BTreeSet<usize>,
    reading: Reading<f64>,
    /// Of a rate that comes from a length in quarter notes.
    cycle: Option<QuarterNotes>,
    /// The same one step before.
    last_cycle: Option<QuarterNotes>,
    /// Whether it goes on from where that of another node was.
    goes_on: bool,
    /// Whether one of another node goes on from here, so that this one stands from the next step on.
    is_followed: bool,
}

/// One node. Another one with the same id is another player.
#[derive(Clone)]
struct Player<S> {
    id: NodeId,
    type_name: String,
    description: NodeDescription,
    layouts: NodeLayouts,
    parameters: BTreeMap<String, Moving>,
    voices: Voices,
    /// What was sent to it for this control step.
    events: Vec<NoteEvent>,
    /// What leads to its inputs and parameters, by their names and numbers. Each layer takes the
    /// place of the one before it.
    links: BTreeMap<(String, u32), Vec<Layer>>,
    /// The first control step in which it plays.
    born: usize,
    /// What held when it came.
    transport: Transport,
    /// The sample of the edit that took it away, and the one from which on nobody can hear it.
    leaves: Option<[usize; 2]>,
    /// The first note in its first control step, or in that of a new node that it hears.
    first_note: Option<u64>,
    /// The outputs that sounded before that.
    alone: BTreeSet<&'static str>,
    /// What it gave in the step before.
    last: Option<Given<S>>,
    /// In this step.
    given: Option<Given<S>>,
}

#[derive(Clone)]
struct Layer {
    way: Way,
    /// The first sample of the edit that brought it.
    edit: usize,
    /// The first sample from which on it takes the place of what was there.
    begin: usize,
    entrance: Entrance,
}

/// How something begins to be heard.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Entrance {
    Fades,
    /// Whole, from its first sample on.
    AtOnce,
    /// Its reader is as new, and has always heard it.
    WasThere,
}

#[derive(Clone, PartialEq)]
enum Way {
    Nothing,
    From {
        player: usize,
        output: String,
        gain: usize,
        action: CvAction,
    },
}

impl Way {
    fn player(&self) -> Option<usize> {
        match self {
            Self::Nothing => None,
            Self::From { player, .. } => Some(*player),
        }
    }
}

/// What an edit changes in one place.
struct Changed {
    player: usize,
    place: (String, u32),
    way: Way,
    /// How many samples after the edit it begins.
    after: usize,
    entrance: Entrance,
    /// Whether it waits until what was there has faded out.
    waits: bool,
}

/// The control step in which an edit applies, and its sample.
#[derive(Debug, Clone, Copy)]
struct Moment {
    step: usize,
    sample: usize,
}

/// Everything that there is at one time.
#[derive(Clone)]
struct World<S> {
    graph: Graph,
    players: Vec<Player<S>>,
    /// Those of the graph.
    nodes: BTreeMap<NodeId, usize>,
    gains: Vec<(Unit, Moving)>,
    /// Those of the graph.
    edges: BTreeMap<EdgeId, usize>,
    /// The sample at which the last fade is over.
    over: usize,
    /// The withdrawals of which the audio side knows.
    withdrawn: Vec<(usize, Stopped)>,
    /// Every change of the transport with its sample.
    transports: Vec<(u64, Transport)>,
    /// How much was sent to somebody who is not there.
    lost: u64,
}

impl<S: Sample> Reference<'_, S> {
    /// The sound of every sink, and how many messages found nobody.
    pub(crate) fn compute(&self, graph: &Graph, sent: &[Sent]) -> (Sounds<S>, u64) {
        let mut world = World {
            graph: Graph::default(),
            players: Vec::new(),
            nodes: BTreeMap::new(),
            gains: Vec::new(),
            edges: BTreeMap::new(),
            over: 0,
            withdrawn: Vec::new(),
            transports: Vec::new(),
            lost: 0,
        };
        let start = Moment { step: 0, sample: 0 };
        let has_begun = self.enter(&mut world, graph.clone(), &Edit::default(), start);
        assert!(has_begun, "nothing is there before the first graph");
        let mut sounds = Sounds::new();
        let mut waiting: Vec<_> = sent.iter().enumerate().collect();
        let mut last_edit = 0;
        for step in 0..self.steps {
            for (order, sent) in sent.iter().enumerate() {
                let What::Stop(what) = &sent.what else {
                    continue;
                };
                if sent.arrives == step {
                    for moving in world.moving(what) {
                        moving.ends.insert(order);
                    }
                    world.withdrawn.push((order, what.clone()));
                }
            }
            let end = ((step + 1) * self.step()) as u64;
            let is_due = |sent: &Sent| sent.arrives <= step && self.sample(sent.time) < end;
            let due;
            (due, waiting) = waiting.into_iter().partition(|(_, sent)| is_due(sent));
            // An edit comes before everything else at its sample, but after all edits that were sent
            // before it.
            let due = due.into_iter().map(|(order, sent): (usize, &Sent)| {
                let is_edit = matches!(sent.what, What::Edit(_));
                let mut sample = self.sample(sent.time);
                if is_edit {
                    last_edit = last_edit.max(sample);
                    sample = last_edit;
                }
                ((sample, !is_edit, order), sent)
            });
            let due: BTreeMap<_, _> = due.collect();
            // What stops between two control steps stands before anything late goes on from it.
            for ((.., order), sent) in &due {
                if matches!(sent.what, What::Stop(_)) && sent.time <= self.begin(step) {
                    self.apply(&mut world, *order, sent, step);
                }
            }
            for ((sample, _, order), sent) in due {
                if let What::Edit(edit) = &sent.what {
                    // Those after one that has to wait do so as well.
                    let has_applied = last_edit < end && self.edit(&mut world, edit, sample, step);
                    if !has_applied {
                        last_edit = end;
                        waiting.push((order, sent));
                    }
                } else {
                    self.apply(&mut world, order, sent, step);
                }
            }
            waiting.sort_by_key(|(order, _)| *order);
            let transport = self.present(&world);
            for (_, gain) in &mut world.gains {
                let _ = gain.live.step(self.end(step), &transport, None);
                gain.reading = gain.live.reading();
            }
            for player in 0..world.players.len() {
                if !world.players[player].is_over(step * self.step()) {
                    self.give(&mut world, player, step);
                    self.collect(&world, player, step, &mut sounds);
                }
            }
            for player in &mut world.players {
                player.last = player.given.take().or(player.last.take());
                player.events.clear();
                for moving in player.parameters.values_mut() {
                    if std::mem::take(&mut moving.is_followed) {
                        let _ = moving.live.stop(self.end(step));
                    }
                }
            }
        }
        (sounds, world.lost)
    }

    fn collect(&self, world: &World<S>, player: usize, step: usize, sounds: &mut Sounds<S>) {
        let sink = &world.players[player];
        if sink.type_name != sink::NAME {
            return;
        }
        let sound = self.sound(world, player, "in", 0, step);
        let all = sounds.entry((sink.id, sound.len()));
        let all = all.or_insert_with(|| vec![vec![S::ZERO; self.steps * self.step()]; sound.len()]);
        for (all, sound) in all.iter_mut().zip(sound) {
            for (sum, sample) in all[step * self.step()..].iter_mut().zip(sound) {
                *sum += sample;
            }
        }
    }

    // What is sent.

    fn apply(&self, world: &mut World<S>, order: usize, sent: &Sent, step: usize) {
        let begin = self.begin(step);
        let start = (step * self.step()) as u64;
        let node = |world: &World<S>, id: &NodeId| world.nodes.get(id).copied();
        let transport = self.present(world);
        let withdrawn = world.withdrawn.iter();
        let ends = withdrawn.filter(|(by, what)| order < *by && what.has(&sent.what));
        let ends = ends.map(|(by, _)| *by).collect();
        let is_there = match &sent.what {
            What::Note(id, action) => {
                let hears = |player: &usize| {
                    let mut inputs = world.players[*player].description.inputs();
                    inputs.any(|input| input.signal == Signal::Notes)
                };
                let player = node(world, id).filter(hears);
                if let Some(player) = player {
                    let event = NoteEvent::new(self.sample(sent.time).max(start), *action);
                    world.players[player].events.push(event);
                }
                player.is_some()
            }
            What::Value(id, name, value) => {
                let player = node(world, id).map(|player| &mut world.players[player]);
                player.is_some_and(|player| {
                    let Some(moving) = player.parameters.get_mut(name) else {
                        return false;
                    };
                    let value = player.description.parameters().check(name, 0, value);
                    let _ = moving.live.set(value.expect("it fits"));
                    moving.ends = ends;
                    true
                })
            }
            What::Curve(id, name, curve) => {
                let player = node(world, id).map(|player| &mut world.players[player]);
                player.is_some_and(|player| {
                    let Some(moving) = player.parameters.get_mut(name) else {
                        return false;
                    };
                    let parameters = player.description.parameters();
                    let curve = parameters.check_curve(name, 0, curve.clone());
                    let _ = moving
                        .live
                        .follow(curve.expect("it fits"), begin, &transport);
                    moving.ends = ends;
                    true
                })
            }
            What::Gain(id, value) => {
                let gain = world.edges.get(id).map(|gain| &mut world.gains[*gain]);
                gain.is_some_and(|(unit, moving)| {
                    let Ok(value) = describe_gain(*unit).check("gain", 0, value) else {
                        return false;
                    };
                    let _ = moving.live.set(value);
                    moving.ends = ends;
                    true
                })
            }
            What::GainCurve(id, curve) => {
                let gain = world.edges.get(id).map(|gain| &mut world.gains[*gain]);
                gain.is_some_and(|(unit, moving)| {
                    let curve = describe_gain(*unit).check_curve("gain", 0, curve.clone());
                    let Ok(curve) = curve else { return false };
                    let _ = moving.live.follow(curve, begin, &transport);
                    moving.ends = ends;
                    true
                })
            }
            What::Transport(transport) => {
                world.transports.push((self.sample(sent.time), *transport));
                true
            }
            What::Edit(_) => panic!("it changes more than what is there"),
            What::Stop(_) => {
                let time = sent.time.max(self.begin(sent.arrives));
                let stopped = world.moving(&Stopped::Everything).into_iter();
                for moving in stopped.filter(|moving| moving.ends.contains(&order)) {
                    let _ = moving.live.stop(time);
                }
                true
            }
        };
        world.lost += u64::from(!is_there);
    }

    /// Changes the graph. `false` if that has to wait for the next control step, and then nothing
    /// has changed.
    fn edit(&self, world: &mut World<S>, edit: &Edit, sample: u64, step: usize) -> bool {
        let mut graph = world.graph.clone();
        let applied = edit.apply(&mut graph, self.types, self.session);
        applied.expect("it was accepted");
        let sample = usize::try_from(sample).expect("a short time");
        let sample = sample.max(step * self.step());
        let mut edited = world.clone();
        let has_applied = self.enter(&mut edited, graph, edit, Moment { step, sample });
        if has_applied {
            *world = edited;
        }
        has_applied
    }

    /// Goes on with another graph. `false` if there is no order in which that is possible.
    fn enter(&self, world: &mut World<S>, mut graph: Graph, edit: &Edit, moment: Moment) -> bool {
        let step = moment.step;
        let (mut replaced, mut renewed) = (BTreeSet::new(), BTreeSet::new());
        let mut edges = BTreeSet::new();
        for change in &edit.changes {
            match change {
                Change::AddNode { id, .. } | Change::ReplaceNode { id, .. } => {
                    replaced.insert(*id);
                }
                Change::ChangeSettings { id, .. } | Change::ClearNode { id } => {
                    renewed.insert(*id);
                }
                Change::AddEdge { id, .. } | Change::ReplaceEdge { id, .. } => {
                    edges.insert(*id);
                }
                Change::RemoveNode { .. } | Change::RemoveEdge { .. } => {}
                other => panic!("the reference knows no groups, as in {other:?}"),
            }
        }

        let transport = self.present(world);
        let old = std::mem::take(&mut world.nodes);
        let descriptions = graph.nodes.iter().map(|(&id, spec)| {
            let types = self.types;
            let description = types.describe(&spec.type_name, &spec.settings, self.session);
            (id, description.expect("the graph makes sense"))
        });
        let descriptions: BTreeMap<_, _> = descriptions.collect();
        // The core has told the graph already, but this is to find the same without it.
        let before = |id: &NodeId| {
            let before = world.graph.nodes.get(id).filter(|_| !replaced.contains(id));
            before.and_then(|spec| spec.layouts.clone())
        };
        let nodes = graph.nodes.iter_mut();
        let told: Vec<_> = nodes
            .map(|(id, spec)| std::mem::replace(&mut spec.layouts, before(id)))
            .collect();
        let layouts = layouts_of(&graph, &descriptions).expect("the graph makes sense");
        for ((spec, (id, layouts)), told) in graph.nodes.values_mut().zip(&layouts).zip(told) {
            assert!(
                told.is_none_or(|told| told == *layouts),
                "node {id}: {layouts:?}"
            );
            if spec
                .layouts
                .as_ref()
                .is_some_and(|before| before != layouts)
            {
                renewed.insert(*id);
            }
            spec.layouts = Some(layouts.clone());
        }
        let mut fresh = BTreeSet::new();
        for ((&id, spec), (description, layouts)) in graph
            .nodes
            .iter()
            .zip(descriptions.into_values().zip(layouts.into_values()))
        {
            let before = old.get(&id).copied();
            let is_touched = replaced.contains(&id) || renewed.contains(&id);
            let is_end = [source::NAME, sink::NAME].contains(&spec.type_name.as_str());
            let stays = before.filter(|&before| {
                let before = &world.players[before];
                let is_same = is_end
                    && before.type_name == spec.type_name
                    && before.description == description;
                !is_touched || is_same
            });
            let player = stays.unwrap_or_else(|| {
                fresh.insert(id);
                let since = (step, transport, self.begin(step));
                let mut player = new_player(id, spec, (description, layouts), since);
                if let Some(before) = before.filter(|_| !replaced.contains(&id)) {
                    hand_over(&mut world.players[before], &mut player);
                }
                world.players.push(player);
                world.players.len() - 1
            });
            world.nodes.insert(id, player);
        }
        let gone = old
            .iter()
            .filter(|(id, player)| world.nodes.get(id) != Some(player));
        let gone: Vec<_> = gone.map(|(_, player)| *player).collect();

        let old_edges = std::mem::take(&mut world.edges);
        for (&id, edge) in &graph.edges {
            let known = old_edges.get(&id).filter(|_| !edges.contains(&id));
            let gain = known.copied().unwrap_or_else(|| {
                let unit = unit_of(&edge.gain);
                let gain = describe_gain(unit);
                let first = gain.check("gain", 0, &edge.gain).expect("it fits");
                let gain = gain.get("gain").expect("it is there");
                let live = LiveValue::new(gain, first, Flicks::new(0), &self.present(world));
                world.gains.push((unit, Moving::new(live)));
                world.gains.len() - 1
            });
            world.edges.insert(id, gain);
        }

        world.graph = graph;
        self.connect(world, &fresh, &gone, moment)
    }

    /// Leads the edges of the graph to its nodes, of which some are fresh, and lets others go.
    /// `false` if old edges for notes would have to go around with the new ones in this control step.
    fn connect(
        &self,
        world: &mut World<S>,
        fresh: &BTreeSet<NodeId>,
        gone: &[usize],
        moment: Moment,
    ) -> bool {
        // The sound of a source comes one control step late, and so does the edit then.
        let is_source = |id: &NodeId| world.graph.nodes[id].type_name == source::NAME;
        let first = if fresh.iter().any(is_source) {
            self.step()
        } else {
            0
        };
        // Nobody hears a node before the old sound that it hears has faded in.
        let usual = if fresh.iter().any(|id| hears_old_sound(world, *id, fresh)) {
            self.late()
        } else {
            first
        };
        let mut changes = Vec::new();
        for &player in gone {
            if world.players[player].type_name != sink::NAME {
                continue;
            }
            for (place, layers) in &world.players[player].links {
                if layers.last().is_some_and(|last| last.way != Way::Nothing) {
                    changes.push(Changed {
                        player,
                        place: place.clone(),
                        way: Way::Nothing,
                        after: usual,
                        entrance: Entrance::Fades,
                        waits: false,
                    });
                }
            }
        }
        for &id in world.graph.nodes.keys() {
            changes.extend(changes_at(world, id, fresh, [first, usual]));
        }
        if self.old_notes_go_around(world, &changes, moment) {
            return false;
        }
        self.wait_for_loops(world, &mut changes, moment);
        let last = changes.iter().map(|changed| {
            if changed.waits {
                self.late()
            } else {
                changed.after
            }
        });
        let last = last.max().unwrap_or(0) + self.fade();
        // What an earlier edit has begun goes on until it is over.
        world.over = world.over.max(moment.sample + last);
        for &player in gone {
            world.players[player].leaves = Some([moment.sample, world.over]);
        }
        for changed in changes {
            self.change(world, changed, moment.sample);
        }
        true
    }

    /// The players that lead to a place, now or later, when these changes apply.
    fn sources_of(
        &self,
        world: &World<S>,
        changes: &[Changed],
        (player, place): (usize, &(String, u32)),
        moment: Moment,
    ) -> Vec<usize> {
        let is_changed = is_changed(changes, player, place);
        let is_note = signal_at(&world.players[player], &place.0) == Some(Signal::Notes);
        let layers = world.players[player].links.get(place);
        let layers = layers.map_or(&[][..], |layers| layers);
        // Old edges for notes are asked about on their own, up to the end of the control step.
        let start = moment.step * self.step();
        let (now, fade) = if is_note {
            (start + self.step(), 0)
        } else {
            (start, self.fade())
        };
        let layers = layers.iter().enumerate().filter(|(at, layer)| {
            let ends = |later: &Layer| later.begin <= layer.begin || later.begin + fade <= now;
            let is_gone = layers[at + 1..].iter().any(ends);
            !is_gone && !(is_changed && (is_note || layer.edit == moment.sample))
        });
        let ways = layers.filter_map(|(_, layer)| layer.way.player());
        ways.collect()
    }

    /// Whether an old edge for notes that gives some in this control step, before the edit, would be
    /// on a loop with all others. There, no node could be the first.
    fn old_notes_go_around(&self, world: &World<S>, changes: &[Changed], moment: Moment) -> bool {
        let start = moment.step * self.step();
        if moment.sample == start {
            return false;
        }
        let mut leads: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let mut old = Vec::new();
        for (player, own) in world.players.iter().enumerate() {
            if own.is_over(start) {
                continue;
            }
            for (place, layers) in &own.links {
                for from in self.sources_of(world, changes, (player, place), moment) {
                    leads.entry(from).or_default().insert(player);
                }
                if signal_at(own, &place.0) != Some(Signal::Notes) {
                    continue;
                }
                for (at, layer) in layers.iter().enumerate() {
                    let later = layers[at + 1..].iter().map(|later| later.begin);
                    let end = later.min().unwrap_or(usize::MAX);
                    let is_changed = is_changed(changes, player, place);
                    let ends = is_changed || end <= start + self.step();
                    let gives = layer.begin < moment.sample && layer.begin < end && start < end;
                    if ends && gives {
                        old.extend(layer.way.player().map(|from| (from, player)));
                    }
                }
            }
        }
        for changed in changes {
            if let Some(from) = changed.way.player() {
                leads.entry(from).or_default().insert(changed.player);
            }
        }
        for (from, to) in &old {
            leads.entry(*from).or_default().insert(*to);
        }
        let goes_around = |(from, to): &(usize, usize)| reached(&leads, *to).contains(from);
        old.iter().any(goes_around)
    }

    /// Where old and new edges form loops, the new ones wait. So does all that changes there and
    /// right behind.
    fn wait_for_loops(&self, world: &World<S>, changes: &mut Vec<Changed>, moment: Moment) {
        let start = moment.step * self.step();
        let heard = |player: usize, place: &(String, u32)| {
            let from = self.sources_of(world, changes, (player, place), moment);
            let from = from.into_iter().map(|from| world.players[from].id);
            from.collect::<Vec<_>>()
        };
        let mut leads: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
        for (player, own) in world.players.iter().enumerate() {
            if own.is_over(start) {
                continue;
            }
            for place in own.links.keys() {
                for from in heard(player, place) {
                    leads.entry(from).or_default().insert(own.id);
                }
            }
        }
        for changed in &*changes {
            if let Some(from) = changed.way.player() {
                let to = world.players[changed.player].id;
                leads.entry(world.players[from].id).or_default().insert(to);
            }
        }
        let players = world.players.iter();
        let reached: BTreeMap<_, _> = players
            .map(|own| (own.id, reached(&leads, own.id)))
            .collect();
        let is_on_loop = |node: &NodeId| reached[node].contains(node);

        let ends = |player: usize, place: &(String, u32), way: &Way| {
            let mut ends = heard(player, place);
            ends.extend(way.player().map(|from| world.players[from].id));
            ends.push(world.players[player].id);
            ends.retain(is_on_loop);
            ends
        };
        let mut touched = BTreeSet::new();
        let mut waiting = Vec::new();
        for (at, changed) in changes.iter().enumerate() {
            let ends = ends(changed.player, &changed.place, &changed.way);
            if !ends.is_empty() {
                waiting.push(at);
                touched.extend(ends);
            }
        }
        let is_same = |a: &NodeId, b: &NodeId| reached[a].contains(b) && reached[b].contains(a);
        let mut more = Vec::new();
        for (player, own) in world.players.iter().enumerate() {
            if own.leaves.is_some() {
                continue;
            }
            for (place, layers) in &own.links {
                let last = layers.last().expect("there is always one");
                // Notes do not fade.
                let is_note = signal_at(own, &place.0) == Some(Signal::Notes);
                let fade = if is_note { 0 } else { self.fade() };
                let now = if is_note { start + self.step() } else { start };
                let is_done = last.begin + fade <= now;
                if is_done || is_changed(changes, player, place) {
                    continue;
                }
                let ends = ends(player, place, &Way::Nothing);
                if ends
                    .iter()
                    .any(|end| touched.iter().any(|other| is_same(end, other)))
                {
                    more.push(Changed {
                        player,
                        place: place.clone(),
                        way: last.way.clone(),
                        after: 0,
                        entrance: Entrance::Fades,
                        waits: true,
                    });
                }
            }
        }
        for at in waiting {
            changes[at].waits = true;
        }
        changes.extend(more);
    }

    fn change(&self, world: &mut World<S>, changed: Changed, now: usize) {
        let late = self.late();
        let player = &mut world.players[changed.player];
        let is_note = signal_at(player, &changed.place.0) == Some(Signal::Notes);
        let layers = player.links.entry(changed.place.clone()).or_default();
        let layer = |way, after, entrance| Layer {
            way,
            edit: now,
            begin: now + after,
            entrance,
        };
        if changed.waits {
            if !layers.is_empty() {
                layers.push(layer(Way::Nothing, 0, Entrance::Fades));
            }
            if changed.way != Way::Nothing {
                layers.push(layer(changed.way, late, Entrance::Fades));
            }
            return;
        }
        // Notes do not fade, and have nothing to wait for.
        let after = if is_note { 0 } else { changed.after };
        // Of what the first of two edits at the same time adds, nothing is heard.
        let twin = layers.last();
        let twin = twin.filter(|last| last.edit == now && last.way != Way::Nothing);
        let after = twin.map_or(after, |twin| after.min(twin.begin - now));
        layers.push(layer(changed.way, after, changed.entrance));
    }

    // Fades.

    /// How many samples a fade lasts: 10 ms, and as much more as makes a whole number.
    fn fade(&self) -> usize {
        let mut samples = 0;
        while samples * 100 < self.session.rate().hz() as usize {
            samples += 1;
        }
        samples
    }

    /// How many samples after an edit something begins that others make way for first. A source can
    /// make that one control step longer than a fade, so it always is.
    fn late(&self) -> usize {
        self.fade() + self.step()
    }

    /// How far something is that fades in from one sample on, when all before another one have
    /// passed.
    fn share(&self, begin: usize, end: usize) -> S {
        #[expect(clippy::cast_precision_loss, reason = "a fade is short")]
        let x = end.saturating_sub(begin).min(self.fade()) as f64 / self.fade() as f64;
        S::from_f64(x * x * (3.0 - 2.0 * x))
    }

    /// All that is heard in one place in a control step, each with its first sample if it is not
    /// there from before.
    fn heard<'w>(
        &self,
        world: &'w World<S>,
        player: usize,
        name: &str,
        number: u32,
        step: usize,
    ) -> Vec<(&'w Layer, Option<usize>)> {
        let (now, end) = (step * self.step(), (step + 1) * self.step());
        let layers = world.players[player].links.get(&(name.to_owned(), number));
        let layers = layers.map_or(&[][..], |layers| layers);
        let mut heard = Vec::new();
        for (at, layer) in layers.iter().enumerate() {
            // Something never sounds if another thing takes its place before it has begun.
            let is_gone = layers[at + 1..]
                .iter()
                .any(|later| later.begin <= layer.begin);
            if is_gone || layer.begin >= end {
                continue;
            }
            // Notes do not fade.
            let is_note = signal_at(&world.players[player], name) == Some(Signal::Notes);
            let has_come = layer.begin + if is_note { 0 } else { self.fade() } <= now;
            if has_come {
                heard.clear();
            }
            let is_whole = has_come || layer.entrance == Entrance::WasThere;
            heard.push((layer, (!is_whole).then_some(layer.begin)));
        }
        heard
    }

    /// What reaches one number of an input for sound.
    fn sound(
        &self,
        world: &World<S>,
        player: usize,
        input: &str,
        number: u32,
        step: usize,
    ) -> Sound<S> {
        let to = layout_at(&world.players[player], input);
        let mut sum = vec![vec![S::ZERO; self.step()]; to.channels().len()];
        for (layer, begin) in self.heard(world, player, input, number, step) {
            let (from, given, gain) = match &layer.way {
                Way::Nothing => (None, Vec::new(), None),
                Way::From {
                    player,
                    output,
                    gain,
                    ..
                } => {
                    let from = &world.players[*player];
                    let given = from.given.as_ref().expect("it comes before");
                    let layout = layout_at(from, output);
                    (
                        Some(layout),
                        given.audio[output.as_str()].clone(),
                        Some(*gain),
                    )
                }
            };
            let mut sound = AudioBuffer::<S>::new(to.channels().len(), self.step());
            let all = 0..self.step();
            if let Some(from) = from {
                let mut output = AudioBuffer::new(given.len(), self.step());
                for (channel, given) in output.write(all.clone()).channels_mut().zip(&given) {
                    channel.copy_from_slice(given);
                }
                let conversion = Conversion::new(from, to).expect("it fits");
                conversion.apply(output.read(all.clone()), &mut sound.write(all.clone()));
            }
            let gain = gain.map(|gain| world.gains[gain].1.reading);
            // What a new node gives before its first note does not begin with that.
            let is_alone = match &layer.way {
                Way::Nothing => false,
                Way::From { player, output, .. } => {
                    world.players[*player].alone.contains(output.as_str())
                }
            };
            for (sum, sound) in sum.iter_mut().zip(sound.read(all).channels()) {
                for (at, (sum, sound)) in sum.iter_mut().zip(sound).enumerate() {
                    let sound = gain.map_or(S::ZERO, |gain| *sound * self.on_line(gain, at));
                    let sample = step * self.step() + at;
                    let share = begin.map_or(S::ONE, |begin| self.share(begin, sample + 1));
                    let own = match begin {
                        Some(begin) if layer.entrance == Entrance::AtOnce && !is_alone => {
                            if sample < begin { S::ZERO } else { S::ONE }
                        }
                        _ => share,
                    };
                    *sum = *sum * (S::ONE - share) + sound * own;
                }
            }
        }
        sum
    }

    /// What reaches one number of an input for CV.
    fn cv(
        &self,
        world: &World<S>,
        player: usize,
        input: &str,
        number: u32,
        step: usize,
    ) -> Ends<S> {
        let mut sum = [S::ZERO; 2];
        for (layer, begin) in self.heard(world, player, input, number, step) {
            let next = behind(world, &layer.way);
            let next = next.map_or([S::ZERO; 2], |([a, b], [c, d], _)| {
                [a * S::from_f64(c), b * S::from_f64(d)]
            });
            for ((sum, next), at) in sum.iter_mut().zip(next).zip([step, step + 1]) {
                let share = begin.map(|begin| self.share(begin, at * self.step()));
                let share: f64 = share.map_or(1.0, Into::into);
                let (from, to): (f64, f64) = ((*sum).into(), next.into());
                *sum = S::from_f64(from + (to - from) * share);
            }
        }
        sum
    }

    /// Computes a parameter for a control step.
    fn steer(&self, world: &World<S>, player: usize, name: &str, step: usize) -> Moving {
        let own = &world.players[player];
        let mut moving = own.parameters[name].clone();
        let layers = self.heard(world, player, name, 0, step);
        let cv = |layer: &Layer, end: usize| {
            let (values, gain, action) = behind(world, &layer.way)?;
            // The parameter is a number of more digits than a signal, and so is the gain.
            let amount = values[end].into() * gain[end];
            Some(match action {
                CvAction::Replaces => Cv::Replaces(amount, unit_behind(world, &layer.way)),
                CvAction::Moves => Cv::Moves(amount),
            })
        };
        let mut before = moving.reading.now;
        let whole = layers.first().filter(|(_, begin)| begin.is_none());
        if let (true, Some((whole, _))) = (own.born == step && !moving.goes_on, whole) {
            // What it hears whole has always been there.
            let mut live = moving.first.clone();
            live.start(self.begin(step), &own.transport, cv(whole, 0));
            before = live.reading().before;
        }
        let transport = self.present(world);
        let at_end = |cv| {
            let mut live = moving.live.clone();
            let _ = live.step(self.end(step), &transport, cv);
            (live.reading().now, live.cycle())
        };
        let (mut now, mut cycle) = at_end(None);
        let parameter = own.description.parameters().get(name).expect("it is there");
        // These go in equal intervals, where that is possible.
        let is_frequency = match parameter.kind() {
            Kind::Number(number) => number.unit == Unit::Hertz,
            kind => matches!(kind, Kind::Time { .. } | Kind::Rate { .. }),
        };
        let go = |now: f64, next: f64, share: f64| {
            if is_frequency && now > 0.0 && next > 0.0 {
                let octaves = share * (math::log2(next) - math::log2(now));
                let ratio = math::exp2(octaves);
                if ratio.is_normal() {
                    now * ratio
                } else {
                    // Two halves are never too much for a number.
                    now * math::exp2(octaves / 2.0) * math::exp2(octaves / 2.0)
                }
            } else {
                now + (next - now) * share
            }
        };
        for (layer, begin) in layers {
            let (next, next_cycle) = at_end(cv(layer, 1));
            let share = begin.map(|begin| self.share(begin, (step + 1) * self.step()));
            let Some(share) = share.map(Into::<f64>::into) else {
                (now, cycle) = (next, next_cycle);
                continue;
            };
            now = go(now, next, share);
            let cycles = cycle.zip(next_cycle);
            cycle = cycles.map(|(from, to)| QuarterNotes(go(from.0, to.0, share)));
        }
        let _ = moving.live.step(self.end(step), &transport, None);
        moving.reading = Reading { before, now };
        moving.last_cycle = std::mem::replace(&mut moving.cycle, cycle);
        moving
    }

    // Nodes.

    /// Computes a node, after all that it hears.
    fn give(&self, world: &mut World<S>, player: usize, step: usize) {
        if world.players[player].given.is_some() {
            return;
        }
        let places: Vec<_> = world.players[player].links.keys().cloned().collect();
        for (name, number) in places {
            let layers = self.heard(world, player, &name, number, step);
            let from = layers.iter().filter_map(|(layer, _)| layer.way.player());
            for from in from.collect::<Vec<_>>() {
                self.give(world, from, step);
            }
        }
        let names: Vec<_> = world.players[player].parameters.keys().cloned().collect();
        for name in names {
            let moving = self.steer(world, player, &name, step);
            world.players[player].parameters.insert(name, moving);
        }
        let mut voices = std::mem::replace(&mut world.players[player].voices, Voices::new());
        let mut given = self.node(world, player, step, &mut voices);
        if world.players[player].born == step {
            // CV that a node sets in its first control step has always been there.
            given.cv.values_mut().for_each(|ends| ends[0] = ends[1]);
            let first = self.first_note(world, player, step);
            let end = first.map_or(usize::MAX, |first| {
                usize::try_from(first).expect("a short time")
            });
            let count = end.saturating_sub(step * self.step()).min(self.step());
            let sounds = |sound: &Sound<S>| {
                let mut samples = sound.iter().flat_map(|channel| &channel[..count]);
                samples.any(|sample| *sample != S::ZERO)
            };
            let alone = given.audio.iter().filter(|(_, sound)| sounds(sound));
            let own = &mut world.players[player];
            own.alone = alone.map(|(name, _)| *name).collect();
            own.first_note = first;
            if own.type_name == source::NAME {
                own.alone.clear();
            }
        }
        let own = &mut world.players[player];
        own.voices = voices;
        own.given = Some(given);
    }

    /// The first note that a new node hears, or that new ones before it do.
    fn first_note(&self, world: &World<S>, player: usize, step: usize) -> Option<u64> {
        let notes = notes(world, player, step * self.step(), self.step());
        let begins = |event: &&NoteEvent| {
            matches!(
                event.action,
                NoteAction::Start { .. } | NoteAction::Chord { .. }
            )
        };
        let own = notes.iter().find(begins).map(|event| event.sample);
        let links = world.players[player].links.keys();
        let sounds = links
            .filter(|(name, _)| signal_at(&world.players[player], name) == Some(Signal::Audio));
        let layers =
            sounds.flat_map(|(name, number)| self.heard(world, player, name, *number, step));
        let before = layers.filter_map(|(layer, _)| layer.way.player());
        let before = before.filter(|from| world.players[*from].born == step);
        let before = before.filter_map(|from| world.players[from].first_note);
        before.chain(own).min()
    }

    #[expect(clippy::too_many_lines, reason = "one case for each type")]
    fn node(&self, world: &World<S>, player: usize, step: usize, voices: &mut Voices) -> Given<S> {
        let own = &world.players[player];
        let mut given = Given {
            audio: BTreeMap::new(),
            cv: BTreeMap::new(),
            notes: BTreeMap::new(),
        };
        let first = step * self.step();
        let parameter = |name: &str| own.parameters[name].reading;
        let numbers = |input: &str| {
            let own = own.links.keys().filter(|(name, _)| name == input);
            own.map(|(_, number)| *number).collect::<Vec<_>>()
        };
        match own.type_name.as_str() {
            sink::NAME => {}
            source::NAME => {
                // What the application brought a control step earlier.
                let layout = layout_at(own, "out");
                let sound = self.fill(layout.channels().len(), |channel, at| {
                    let was_there = step > own.born;
                    let sample = (first + at).checked_sub(self.step()).filter(|_| was_there);
                    sample.map_or(S::ZERO, |sample| {
                        S::from_f64((self.source)(own.id, channel, sample as u64))
                    })
                });
                given.audio.insert("out", sound);
            }
            "level" => {
                let input = self.sound(world, player, "in", 0, step);
                let level = parameter("level");
                let sound = self.fill(input.len(), |channel, at| {
                    self.on_line(level, at) * input[channel][at]
                });
                given.audio.insert("out", sound);
            }
            "mix" => {
                let layout = layout_at(own, "ins");
                let mut sum = self.fill(layout.channels().len(), |_, _| S::ZERO);
                for number in numbers("ins") {
                    let sound = self.sound(world, player, "ins", number, step);
                    for (sum, sound) in sum.iter_mut().flatten().zip(sound.iter().flatten()) {
                        *sum += *sound * simple::weight(number);
                    }
                }
                given.audio.insert("out", sum);
            }
            "split" => {
                let input = self.sound(world, player, "in", 0, step);
                let is_wide = simple::WIDE.read(parameter("wide")).now;
                let sum = self.fill(1, |_, at| input[0][at] + input[1][at]);
                let side = self.fill(1, |_, at| {
                    if is_wide {
                        input[0][at] - input[1][at]
                    } else {
                        S::ZERO
                    }
                });
                given.audio.extend([("out", sum), ("side", side)]);
            }
            "tone" => {
                given
                    .audio
                    .insert("out", self.tone(world, player, step, voices));
            }
            "beats" => {
                let beats = self.fill(1, |_, at| self.beat(world, (first + at) as u64));
                given.audio.insert("out", beats);
            }
            "to audio" => {
                let [from, to] = self.cv(world, player, "cv", 0, step);
                let sound = self.fill(1, |_, at| self.way(from, to, at));
                given.audio.insert("out", sound);
            }
            "wave" => {
                let (depth, height) = (parameter("depth").now, parameter("height").now);
                let before = own
                    .last
                    .as_ref()
                    .map_or(S::ZERO, |last| last.cv["cv out"][1]);
                let wave = simple::wave(step as u64);
                let now = wave.map_or(before, |wave| S::from_f64(wave * depth + height));
                let turned = [before, now].map(|value| S::ZERO - value);
                given
                    .cv
                    .extend([("cv out", [before, now]), ("turned", turned)]);
            }
            "swing" => {
                let ways = [parameter("time"), parameter("rate")];
                let sound = self.fill(2, |channel, at| self.on_line(ways[channel], at));
                given.audio.insert("out", sound);
                let last = (first + self.step() - 1) as u64;
                let before = last_cv(own);
                let rate = &own.parameters["rate"];
                let pace = S::from_f64(simple::pace(rate.cycle));
                given.audio.insert("pace", self.fill(1, |_, _| pace));
                let now = match rate.cycle {
                    // One that moves would run through many cycles.
                    Some(cycle) if rate.last_cycle.is_none_or(|last| last == cycle) => {
                        simple::phase(self.present(world), last, cycle)
                    }
                    _ => simple::next_phase(before.into(), Hertz(ways[1].now), self.session),
                };
                given.cv.insert("cv out", [before, S::from_f64(now)]);
            }
            "cv mix" => {
                let mut sum = self.cv(world, player, "cv", 0, step)[1];
                for number in numbers("cvs") {
                    let value = self.cv(world, player, "cvs", number, step)[1];
                    sum += value * simple::weight(number);
                }
                given.cv.insert("cv out", [last_cv(own), sum]);
            }
            "follower" => {
                let input = self.sound(world, player, "in", 0, step);
                let mut sum = S::ZERO;
                input[0].iter().for_each(|sample| sum += *sample);
                given.cv.insert("cv out", [last_cv(own), sum]);
            }
            "harmony" => {
                let notes = notes(world, player, step * self.step(), self.step());
                let seconds = notes.iter().filter_map(simple::harmony).map(|mut event| {
                    let last = (first + self.step() - 1) as u64;
                    event.sample = last.min(event.sample + simple::LATER);
                    event
                });
                given.notes.insert("second notes", seconds.collect());
                let both = notes
                    .iter()
                    .map(|event| [Some(*event), simple::harmony(event)]);
                let both = both.flatten().flatten().collect();
                given.notes.insert("notes out", both);
            }
            other => panic!("nobody knows what {other} does"),
        }
        given
    }

    fn tone(&self, world: &World<S>, player: usize, step: usize, voices: &mut Voices) -> Sound<S> {
        let notes = notes(world, player, step * self.step(), self.step());
        let pitch = world.players[player].parameters["pitch"].reading;
        let sidechain = self.sound(world, player, "sidechain", 0, step);
        let mut waves = Vec::new();
        for at in (step * self.step()..).take(self.step()) {
            for event in notes.iter().filter(|event| event.sample == at as u64) {
                // Through the second input, which repeats, with the number 3.
                let is_quiet = event.origin == note_origin("quiet notes", 3);
                voices.hear(event, is_quiet, self.session.rate(), self.session.step());
            }
            let quieter = S::ONE - sidechain[0][waves.len()];
            waves.push(S::from_f64(voices.at(at as u64)) * quieter);
        }
        let layout = layout_at(&world.players[player], "out");
        self.fill(layout.channels().len(), |channel, at| {
            if channel == 0 {
                self.on_line(pitch, at) * waves[at]
            } else {
                waves[at]
            }
        })
    }

    /// What the beats node gives at a sample.
    fn beat(&self, world: &World<S>, at: u64) -> S {
        let (mut present, mut jumps) = (self.transport, false);
        let changes = world.transports.iter().copied();
        for (sample, transport) in changes.filter(|(sample, _)| *sample <= at) {
            let time = transport.since();
            jumps |= sample == at && present.position(time) != transport.position(time);
            present = transport;
        }
        let mut sound = S::from_f64(simple::place(present, at));
        sound += if jumps { S::ONE } else { S::ZERO };
        for _ in present.beats(at..at + 1) {
            sound += S::ONE;
        }
        sound
    }

    // Time.

    /// The transport after all that has been applied.
    fn present(&self, world: &World<S>) -> Transport {
        let last = world.transports.last();
        last.map_or(self.transport, |(_, transport)| *transport)
    }

    fn step(&self) -> usize {
        self.session.step().samples()
    }

    /// The time of the first sample of a control step.
    fn begin(&self, step: usize) -> Flicks {
        Flicks::from_sample((step * self.step()) as u64, self.session.rate())
    }

    /// The time of its last sample.
    fn end(&self, step: usize) -> Flicks {
        Flicks::from_sample(((step + 1) * self.step() - 1) as u64, self.session.rate())
    }

    fn sample(&self, time: Flicks) -> u64 {
        time.sample(self.session.rate())
    }

    fn fill(&self, channels: usize, value: impl Fn(usize, usize) -> S) -> Sound<S> {
        let channel = |channel| (0..self.step()).map(|at| value(channel, at)).collect();
        (0..channels).map(channel).collect()
    }

    /// Goes in a straight line from the value before a control step to that at its last sample.
    fn way(&self, from: S, to: S, at: usize) -> S {
        let count =
            |number: usize| S::from_f64(u32::try_from(number).expect("within a step").into());
        if at + 1 == self.step() {
            to
        } else {
            from + (to - from) / count(self.step()) * count(at + 1)
        }
    }

    fn on_line(&self, reading: Reading<f64>, at: usize) -> S {
        let (from, to) = (S::from_f64(reading.before), S::from_f64(reading.now));
        self.way(from, to, at)
    }
}

impl Moving {
    fn new(live: LiveValue) -> Self {
        Self {
            first: live.clone(),
            reading: live.reading(),
            cycle: None,
            last_cycle: None,
            goes_on: false,
            is_followed: false,
            live,
            ends: BTreeSet::new(),
        }
    }
}

impl<S> Player<S> {
    /// Whether nobody can hear it any more in the control step that begins at a sample.
    fn is_over(&self, start: usize) -> bool {
        self.leaves.is_some_and(|[_, over]| over <= start)
    }
}

/// Lets the values of a node go on in the next one.
fn hand_over<S>(before: &mut Player<S>, player: &mut Player<S>) {
    for (name, moving) in &mut player.parameters {
        if let Some(old) = before.parameters.get_mut(name) {
            moving.live = old.live.clone();
            moving.reading = old.reading;
            // CV that fades can be rounded beyond the end of a range, but no node begins there.
            let own = player.description.parameters().get(name);
            let mut numbers = own.expect("it is there").kind().numbers();
            if let Some(range) = numbers.next() {
                moving.reading.now = math::clamp(moving.reading.now, range.low, range.high);
            }
            moving.ends.clone_from(&old.ends);
            moving.goes_on = true;
            old.is_followed = true;
        }
    }
}

fn is_changed(changes: &[Changed], player: usize, place: &(String, u32)) -> bool {
    let mut changes = changes.iter();
    changes.any(|changed| changed.player == player && changed.place == *place)
}

/// What an input carries. `None` for a parameter.
fn signal_at<S>(player: &Player<S>, name: &str) -> Option<Signal> {
    let mut inputs = player.description.inputs();
    inputs
        .find(|input| input.name == name)
        .map(|input| input.signal)
}

fn new_player<S: Sample>(
    id: NodeId,
    spec: &NodeSpec,
    (description, layouts): (NodeDescription, NodeLayouts),
    (born, transport, begin): (usize, Transport, Flicks),
) -> Player<S> {
    let own = description.parameters();
    let values = own.complete(&spec.values).expect("the graph makes sense");
    let parameters = own.iter().map(|parameter| {
        let name = parameter.name();
        let first = values.by_name(name, 0).expect("it is complete");
        let first = own.check(name, 0, first).expect("it fits");
        let live = LiveValue::new(parameter, first, begin, &transport);
        (name.to_owned(), Moving::new(live))
    });
    Player {
        id,
        type_name: spec.type_name.clone(),
        parameters: parameters.collect(),
        voices: Voices::new(),
        events: Vec::new(),
        links: BTreeMap::new(),
        born,
        transport,
        leaves: None,
        first_note: None,
        alone: BTreeSet::new(),
        last: None,
        given: None,
        description,
        layouts,
    }
}

/// The nodes to which others lead from one node, by whatever way.
fn reached<T: Ord + Copy>(leads: &BTreeMap<T, BTreeSet<T>>, from: T) -> BTreeSet<T> {
    let mut reached = BTreeSet::new();
    let mut next = vec![from];
    while let Some(node) = next.pop() {
        for &to in leads.get(&node).into_iter().flatten() {
            if reached.insert(to) {
                next.push(to);
            }
        }
    }
    reached
}

fn describe_gain(unit: Unit) -> Descriptions {
    let range = f64::MIN..=f64::MAX;
    let gain = Description::number_in(unit, Name("gain"), "What it does.", range, 1.0)
        .expect("a valid range");
    Descriptions::parameters([gain]).expect("one name")
}

fn unit_of(gain: &Value) -> Unit {
    match gain {
        Value::Number { unit, .. } => *unit,
        other => panic!("{other:?} is no gain"),
    }
}

fn edges_to(graph: &Graph, id: NodeId) -> impl Iterator<Item = &Edge> {
    let edges = graph.edges.values();
    edges.filter(move |edge| edge.to.end().of == Owner::Node(id))
}

fn note_origin(input: &str, number: u32) -> NoteOrigin {
    let input = u16::from(input == "quiet notes");
    NoteOrigin::Input { input, number }
}

fn node_of(owner: Owner) -> NodeId {
    match owner {
        Owner::Node(id) => id,
        Owner::Group(id) => panic!("the reference knows no groups, such as {id}"),
    }
}

/// The layout of an input or an output.
fn layout_at<'a, S>(player: &'a Player<S>, name: &str) -> &'a Layout {
    let ends = &player.description;
    let mut ends = ends.inputs().chain(ends.outputs());
    let end = ends.find(|end| end.name == name && end.signal == Signal::Audio);
    layout_of(end.expect("it carries sound"), &player.layouts)
}

/// Whether a node would begin in the middle of a sound.
fn hears_old_sound<S: Sample>(world: &World<S>, id: NodeId, fresh: &BTreeSet<NodeId>) -> bool {
    let own = &world.players[world.nodes[&id]];
    let mut edges = edges_to(&world.graph, id);
    let is_old = |edge: &Edge| {
        let is_sound = matches!(signal_at(own, &edge.to.end().name), Some(Signal::Audio));
        is_sound && is_old_sound(world, node_of(edge.from.of), fresh)
    };
    own.type_name != sink::NAME && !at_once(world, id, fresh) && edges.any(is_old)
}

/// What leads elsewhere at a node, compared with the edges of the graph.
fn changes_at<S: Sample>(
    world: &World<S>,
    id: NodeId,
    fresh: &BTreeSet<NodeId>,
    [first, usual]: [usize; 2],
) -> Vec<Changed> {
    let mut ways = BTreeMap::new();
    for (edge_id, edge) in &world.graph.edges {
        if edge.to.end().of != Owner::Node(id) {
            continue;
        }
        let (place, action) = match &edge.to {
            Target::Input { end, number } => ((end.name.clone(), *number), CvAction::Replaces),
            Target::Parameter {
                end, place, action, ..
            } => ((end.name.clone(), *place), *action),
        };
        let from = node_of(edge.from.of);
        let way = Way::From {
            player: world.nodes[&from],
            output: edge.from.name.clone(),
            gain: world.edges[edge_id],
            action,
        };
        ways.insert(place, (way, from));
    }
    let player = world.nodes[&id];
    let own = &world.players[player];
    let is_sink = own.type_name == sink::NAME;
    let is_fresh = fresh.contains(&id);
    let places: BTreeSet<_> = own.links.keys().chain(ways.keys()).cloned().collect();
    let mut changes = Vec::new();
    for place in places {
        let is_audio = matches!(signal_at(own, &place.0), Some(Signal::Audio));
        let (way, from) = match ways.remove(&place) {
            Some((way, from)) => (way, Some(from)),
            None => (Way::Nothing, None),
        };
        let present = own.links.get(&place).and_then(|layers| layers.last());
        if *present.map_or(&Way::Nothing, |layer| &layer.way) == way {
            continue;
        }
        let (after, entrance) = if is_fresh && !is_sink {
            let is_old = from.is_some_and(|from| is_old_sound(world, from, fresh));
            if is_audio && is_old && !at_once(world, id, fresh) {
                (first, Entrance::Fades)
            } else if is_audio && from.is_some_and(|from| !fresh.contains(&from)) {
                (0, Entrance::AtOnce)
            } else {
                (0, Entrance::WasThere)
            }
        } else {
            let is_new = from.is_some_and(|from| at_once(world, from, fresh));
            if is_new && is_audio && !is_fresh {
                (0, Entrance::AtOnce)
            } else {
                (usual, Entrance::Fades)
            }
        };
        changes.push(Changed {
            player,
            place,
            way,
            after,
            entrance,
            waits: false,
        });
    }
    changes
}

/// Whether the sound of a node was there before, or comes from outside.
fn is_old_sound<S>(world: &World<S>, id: NodeId, fresh: &BTreeSet<NodeId>) -> bool {
    !fresh.contains(&id) || world.graph.nodes[&id].type_name == source::NAME
}

/// Whether a node is heard from its beginning.
fn at_once<S: Sample>(world: &World<S>, id: NodeId, fresh: &BTreeSet<NodeId>) -> bool {
    let player = &world.players[world.nodes[&id]];
    let ends = [source::NAME, sink::NAME];
    if !fresh.contains(&id) || ends.contains(&player.type_name.as_str()) {
        return false;
    }
    let mut inputs = player.description.inputs();
    let mut is_new = inputs.any(|input| input.signal == Signal::Notes);
    for edge in edges_to(&world.graph, id) {
        let from = node_of(edge.from.of);
        let from_new = at_once(world, from, fresh);
        is_new |= from_new;
        let mut inputs = player.description.inputs();
        let is_heard = inputs.any(|input| {
            let is_it = matches!(&edge.to, Target::Input { end, .. } if end.name == input.name);
            is_it && input.signal == Signal::Audio && !input.listens
        });
        if is_heard && !from_new {
            return false;
        }
    }
    is_new
}

/// The values of a CV signal behind the gain of an edge.
fn behind<S: Sample>(world: &World<S>, way: &Way) -> Option<(Ends<S>, Ends<f64>, CvAction)> {
    let (values, gain, action) = match way {
        Way::Nothing => return None,
        Way::From {
            player,
            output,
            gain,
            action,
        } => {
            let given = world.players[*player].given.as_ref();
            let given = given.expect("it comes before");
            (given.cv[output.as_str()], *gain, *action)
        }
    };
    let gain = world.gains[gain].1.reading;
    Some((values, [gain.before, gain.now], action))
}

/// What a CV signal carries.
fn unit_behind<S>(world: &World<S>, way: &Way) -> Unit {
    let Way::From { player, output, .. } = way else {
        panic!("nothing leads there");
    };
    let mut outputs = world.players[*player].description.outputs();
    match outputs
        .find(|own| own.name == *output)
        .map(|own| own.signal)
    {
        Some(Signal::Cv(unit)) => unit,
        other => panic!("{output} carries {other:?}"),
    }
}

fn last_cv<S: Sample>(player: &Player<S>) -> S {
    let last = player.last.as_ref();
    last.map_or(S::ZERO, |last| last.cv["cv out"][1])
}

/// All that a node hears of notes in a control step that begins at a sample, in its order.
fn notes<S: Sample>(world: &World<S>, player: usize, start: usize, step: usize) -> Vec<NoteEvent> {
    let own = &world.players[player];
    let mut events = own.events.clone();
    // An edit that takes the node away lets it hear nothing from then on.
    let leaves = own.leaves.map_or(usize::MAX, |[moment, _]| moment);
    for name in ["notes", "quiet notes"] {
        for ((input, number), layers) in own.links.iter().filter(|((input, _), _)| input == name) {
            let origin = note_origin(input, *number);
            for (at, layer) in layers.iter().enumerate() {
                let later = layers[at + 1..].iter().map(|later| later.begin);
                let end = later.min().unwrap_or(usize::MAX);
                if end <= layer.begin || end < start {
                    continue;
                }
                let (given, gain) = match &layer.way {
                    Way::Nothing => (&[][..], 1.0),
                    Way::From {
                        player,
                        output,
                        gain,
                        ..
                    } => {
                        let given = world.players[*player].given.as_ref();
                        // One whose time is over need not be computed any more.
                        let given = given.map_or(&[][..], |given| &given.notes[output.as_str()]);
                        (given, world.gains[*gain].1.reading.now)
                    }
                };
                for event in given {
                    let sample = usize::try_from(event.sample).expect("a short time");
                    if sample < layer.begin || sample >= end.min(leaves) {
                        continue;
                    }
                    let mut event = *event;
                    event.origin = origin;
                    if let NoteAction::Start { velocity, .. } = &mut event.action {
                        *velocity = velocity.scaled(gain);
                    }
                    events.push(event);
                }
                if layer.way != Way::Nothing && end < leaves && end < start + step {
                    let mut event = NoteEvent::new(end as u64, NoteAction::AllEnd);
                    event.origin = origin;
                    events.push(event);
                }
            }
        }
    }
    // What is at the same sample stays in this order.
    events.sort_by_key(|event| event.sample);
    events
}

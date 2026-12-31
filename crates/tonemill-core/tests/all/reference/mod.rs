//! What a graph of the [simplest nodes](crate::simple) has to give while it is edited, computed in
//! the most obvious way: one control step after the other, and in it each node after all that it
//! hears. There is no order to find, no silence, no place that is used twice, and nothing is thrown
//! away: a node that an edit replaces stays beside the next one, fades are computed sample by sample,
//! and everything that anybody has given is kept, so that who hears it later looks it up.
//!
//! A loop delay is two nodes: what one of them hears, the other one gives later. If that is less than a
//! control step later, the whole step is computed over and over until nothing changes any more.
//!
//! Control steps are counted from 0. What holds at the end of one is found under the number of steps
//! that are over by then, so 0 is what there was before the first one.

mod layouts;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use layouts::layout_of;
pub(crate) use layouts::layouts_of;

use tonemill_core::curve::Curve;
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, EdgeId, End, Graph, Group, NodeId, NodeSpec, Owner, Target};
use tonemill_core::live::{Cv, LiveValue};
use tonemill_core::node::{NodeDescription, NodeLayouts, Session, Signal};
use tonemill_core::nodes::{loop_delay, sink, source};
use tonemill_core::parameter::{
    CheckedValue, Description, Descriptions, Kind, Name, Reading, Value,
};
use tonemill_core::profile::ShortestLoopDelay;
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Hertz, QuarterNotes, Unit};
use tonemill_core::{
    AudioBuffer, Conversion, Flicks, Layout, NoteAction, NoteEvent, NoteOrigin, Position, Sample,
    Transport, math,
};

use crate::simple::{self, Voices};

/// The type of the half of a loop delay that stores what it hears.
const STORER: &str = "storer";

/// Something that an application sends.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sent {
    pub(crate) time: Flicks,
    /// The control step in which it applies, as the audio side knows of it by then. For the end of
    /// curves, that in which the audio side learns of it.
    pub(crate) arrives: usize,
    pub(crate) what: What,
    /// The nodes that an edit exchanges without naming them, as the core has said.
    pub(crate) renewed: Vec<NodeId>,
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
/// What there is to hear.
pub(crate) struct Computed<S> {
    pub(crate) sounds: Sounds<S>,
    /// How many messages found nobody.
    pub(crate) lost: u64,
    /// Whether something was added up that is rounded in one way or another, depending on the order.
    /// This is so if edits that follow each other closely each let another half of a loop delay store.
    pub(crate) is_rounded: bool,
}

pub(crate) type Sounds<S> = BTreeMap<(NodeId, usize), Vec<Vec<S>>>;

/// Samples of each channel, or values at the start and the end of a control step.
type Sound<S> = Vec<Vec<S>>;
type Ends<S> = [S; 2];

/// What a node gives in a control step, by the names of its outputs.
#[derive(Default, Clone, PartialEq)]
struct Given<S> {
    audio: BTreeMap<&'static str, Sound<S>>,
    cv: BTreeMap<&'static str, Ends<S>>,
    notes: BTreeMap<&'static str, Vec<NoteEvent>>,
}

impl<S: Sample> World<S> {
    /// What the core makes of a number, wherever a node gives or hears it: 0 of one that is none, and it
    /// says so. No CV of these nodes is a level, which could be silence.
    fn only_number(&self, number: S) -> S {
        if number.into().is_finite() {
            number
        } else {
            self.is_beyond.set(true);
            S::ZERO
        }
    }
}

impl<S> World<S> {
    /// All that can be moved by what is withdrawn.
    fn moving(&mut self, what: &Stopped) -> Vec<&mut Moving> {
        let Book { nodes, edges } = &self.present;
        match what {
            Stopped::Everything => {
                let players = self.players.iter_mut();
                let parameters = players.flat_map(|player| player.parameters.values_mut());
                let gains = self.gains.iter_mut().map(|(_, gain)| gain);
                parameters.chain(gains).collect()
            }
            Stopped::Node(id) => {
                let player = nodes.get(id).map(|player| &mut self.players[*player]);
                let parameters = player
                    .into_iter()
                    .flat_map(|own| own.parameters.values_mut());
                parameters.collect()
            }
            Stopped::Parameter(id, name) => {
                let player = nodes.get(id).map(|player| &mut self.players[*player]);
                let parameter = player.and_then(|own| own.parameters.get_mut(name));
                parameter.into_iter().collect()
            }
            Stopped::Gain(id) => {
                let gain = edges.get(id).map(|gain| &mut self.gains[*gain].1);
                gain.into_iter().collect()
            }
        }
    }

    /// The edit for which a message has to wait, because whom it is for comes only with that edit, which
    /// was sent before it and has a time up to its own.
    fn waits_for(&self, order: usize, sample: usize, what: &What) -> Option<&Entered> {
        let place = |book: &Book| match what {
            What::Note(id, _) | What::Value(id, ..) | What::Curve(id, ..) => {
                book.nodes.get(id).copied()
            }
            What::Gain(id, _) | What::GainCurve(id, _) => book.edges.get(id).copied(),
            What::Transport(_) | What::Edit(_) | What::Stop(_) => None,
        };
        let before = |edit: &&Entered| edit.order < order && edit.asked <= sample;
        let meant = self.edits.iter().rfind(before)?;
        let to = place(&meant.book);
        if meant.has_applied || to == place(&self.present) {
            return None;
        }
        let mut edits = self.edits.iter().filter(|edit| !edit.has_applied);
        edits.find(|edit| place(&edit.book) == to)
    }

    /// Nodes under the same id have the same values and curves. Until the sample of the edit, those
    /// of the first one count, and then those of the other one.
    fn keep_together(&mut self, end: usize) {
        for (old, new, sample) in self.together.clone().into_iter().rev() {
            if sample < end {
                self.copy_values(new, old);
            }
        }
        for (old, new, sample) in self.together.clone() {
            if sample >= end {
                self.copy_values(old, new);
            }
        }
    }

    fn copy_values(&mut self, from: usize, to: usize) {
        let from = self.players[from].parameters.clone();
        for (name, own) in &mut self.players[to].parameters {
            if let Some(moving) = from.get(name) {
                own.live = moving.live.clone();
                own.ends.clone_from(&moving.ends);
                own.reached.clone_from(&moving.reached);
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
    /// How much was sent before each message that has moved it, and the sample from which on that counts.
    reached: Vec<(usize, usize)>,
    reading: Reading<f64>,
    /// Of a rate that comes from a length in quarter notes.
    cycle: Option<QuarterNotes>,
    /// The same one step before.
    last_cycle: Option<QuarterNotes>,
    /// Whether it goes on from where that of another node was.
    goes_on: bool,
    /// The value in each control step, once everything had reached it, and the transport by then.
    past: Vec<Rc<(LiveValue, Transport)>>,
    /// How many control steps were over when the first of these was there.
    since: usize,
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
    /// Everything about notes that was ever sent to it.
    events: Vec<NoteEvent>,
    /// What leads to its inputs and parameters, by their names and numbers. Each layer takes the
    /// place of the one before it.
    links: BTreeMap<(String, u32), Vec<Layer>>,
    /// The first control step in which it plays.
    born: usize,
    /// The sample of the edit that brings it, and the number of edits before that one.
    comes: (usize, usize),
    /// What held when it came.
    transport: Transport,
    /// By how many samples it hears the music later, after the last edit.
    lag: usize,
    /// The same with all that was before. Each takes the place of the one before it.
    clocks: Vec<Clock>,
    /// The first of them, which counts in its first step, before the edit applies. Another edit at the
    /// same time can put a different one in its place.
    first_clock: Option<Clock>,
    /// If an edit took it away, the sample from which on it hears nothing any more, and the one from
    /// which on nobody can hear it.
    leaves: Option<[usize; 2]>,
    /// The level that it follows, if it does.
    level: S,
    /// What it gave in each control step.
    given: BTreeMap<usize, Rc<Given<S>>>,
    /// If it stores for a loop delay, the player that gives this, and how many samples later.
    stores: Option<(usize, usize)>,
}

/// By how much later a node hears the music.
#[derive(Clone)]
struct Clock {
    lag: usize,
    /// The first sample of the edit that brought it, and the number of edits before that one.
    edit: (usize, usize),
    /// The first sample at which that is so. 0 if it is so from the first sample of the node on.
    begin: usize,
    /// If its node came with it and has to wait for it, the first sample of the node. Until it
    /// begins, the music stands still.
    stands_from: Option<usize>,
}

#[derive(Clone)]
struct Layer {
    way: Way,
    /// The first sample of the edit that brought it, and the number of edits before that one.
    edit: (usize, usize),
    /// The first sample from which on it takes the place of what was there.
    begin: usize,
    entrance: Entrance,
    /// How many control steps were over when its reader came, if that has always heard it. What was
    /// there then counts for all the time before. Otherwise 0.
    since: usize,
}

/// A value, and its length in quarter notes if it is a rate that has one.
type Stood = (f64, Option<QuarterNotes>);

/// What was sent and has not applied yet, with the number of what was sent before it.
struct Post<'s> {
    edits: VecDeque<(usize, &'s Sent)>,
    /// All else.
    waiting: Vec<(usize, &'s Sent)>,
    /// Messages that wait for an edit: the sample at which that applies, and how much was sent before it.
    held: BTreeMap<usize, (usize, usize)>,
    /// The sample for which the last edit was sent, or an earlier one if that is later.
    last_edit: usize,
}

/// The messages of one control step in their order. What applies at the same sample does so in the order
/// in which it was sent, and what has waited for an edit follows that. Notes come after all that.
type Due<'s> = BTreeMap<(Turn, usize, usize), &'s Sent>;

/// The sample at which something applies, and how much was sent before it.
type Turn = (usize, usize);

fn turn_of(order: usize, asked: usize, what: &What, held: Option<Turn>) -> Turn {
    let (sample, order) = held.unwrap_or_default().max((asked, order));
    let is_note = matches!(what, What::Note(..));
    (sample, if is_note { usize::MAX } else { order })
}

impl<'s> Post<'s> {
    fn new(sent: &'s [Sent]) -> Self {
        let all = sent.iter().enumerate();
        let (edits, waiting): (Vec<_>, _) =
            all.partition(|(_, sent)| matches!(sent.what, What::Edit(_)));
        Self {
            edits: edits.into(),
            waiting,
            held: BTreeMap::new(),
            last_edit: 0,
        }
    }
}

/// The withdrawals that arrive in a control step.
fn withdrawn_in(sent: &[Sent], step: usize) -> impl Iterator<Item = (usize, &Stopped)> {
    let arrived = sent.iter().enumerate();
    let arrived = arrived.filter(move |(_, sent)| sent.arrives == step);
    arrived.filter_map(|(order, sent)| match &sent.what {
        What::Stop(what) => Some((order, what)),
        _ => None,
    })
}

/// How something begins to be heard.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Entrance {
    Fades,
    /// Whole if it was silent before, and otherwise it fades in.
    Begins,
    /// The same from an effect that is as new as this. What it has from others counts only as far as
    /// their sound has come to the reader without it.
    PassesOn,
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
        /// By how many samples it brings everything later, so that all paths are lined up.
        delay: usize,
        /// By how many samples its reader hears the music later, and so the gain.
        lag: usize,
    },
}

impl Way {
    fn player(&self) -> Option<usize> {
        match self {
            Self::Nothing => None,
            Self::From { player, .. } => Some(*player),
        }
    }

    fn delay(&self) -> usize {
        match self {
            Self::Nothing => 0,
            Self::From { delay, .. } => *delay,
        }
    }

    /// Whether both are the same edge, if maybe with another delay.
    fn is_same_edge(&self, other: &Self) -> bool {
        let edge = |way: &Self| match way {
            Self::Nothing => None,
            Self::From {
                player,
                output,
                gain,
                ..
            } => Some((*player, output.clone(), *gain)),
        };
        edge(self).is_some() && edge(self) == edge(other)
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
}

impl Touched {
    fn by(edit: &Edit) -> Self {
        let mut touched = Touched::default();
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
                }
                Change::RemoveNode { .. }
                | Change::RemoveEdge { .. }
                | Change::ChangeValue { .. }
                | Change::ChangeGain { .. }
                | Change::ChangeLayouts { .. }
                | Change::ChangeText { .. }
                // Nobody hears a group, and what leads elsewhere by a name is found in the graph.
                | Change::RemoveGroup { .. }
                | Change::ChangeNames { .. }
                | Change::Move { .. } => {}
                Change::AddGroup { group, .. } if group.graph == Graph::default() => {}
                other => panic!("the reference does not know {other:?}"),
            }
        }
        touched
    }
}

/// What an edit finds.
struct Before {
    moment: Moment,
    /// By how many samples each player heard the music later. 0 for those that come with the edit.
    lags: Vec<usize>,
}

/// The nodes that an edit exchanges, besides those that it takes away.
#[derive(Default)]
struct Touched {
    /// Those that begin with the values that it brings.
    replaced: BTreeSet<NodeId>,
    /// Those that keep the values of the ones before them.
    renewed: BTreeSet<NodeId>,
    /// Those of them that know nothing of the sound before.
    cleared: BTreeSet<NodeId>,
    edges: BTreeSet<EdgeId>,
}

/// The music as a node hears it at a sample.
struct Music {
    transport: Transport,
    /// The sample at which that is so without latency.
    sample: usize,
    /// If it stands still for the node alone, there are no beats.
    stands: bool,
}

/// The control step from which on the nodes of an edit run, and the sample at which it applies.
#[derive(Debug, Clone, Copy)]
struct Moment {
    born: usize,
    sample: usize,
}

/// Which player and which gain are under each id.
#[derive(Debug, Clone, Default)]
struct Book {
    nodes: BTreeMap<NodeId, usize>,
    edges: BTreeMap<EdgeId, usize>,
}

/// Parameters by their players and names, each with the value to which it moves.
type MovedValues = Vec<(usize, String, CheckedValue)>;
type MovedGains = Vec<(usize, CheckedValue)>;

/// An edit whose nodes are there.
#[derive(Clone)]
struct Entered {
    /// The nodes that it exchanged and that keep their values.
    together: Vec<(usize, usize, usize)>,
    /// What it moves when it applies.
    values: MovedValues,
    gains: MovedGains,
    /// How many were sent before it.
    order: usize,
    /// The sample for which it was sent, that of the edit before it if that is later, and that at which
    /// it applies.
    asked: usize,
    planned: usize,
    sample: usize,
    book: Book,
    has_applied: bool,
}

/// Everything that there is at one time.
#[derive(Clone)]
struct World<S> {
    /// After all edits whose nodes are there, with the groups that the application has made.
    grouped: Graph,
    /// The same without them.
    graph: Graph,
    /// The same with two nodes for each loop delay.
    split: Graph,
    latest: Book,
    /// What messages reach at present.
    present: Book,
    edits: Vec<Entered>,
    /// Players that go on from others, with the sample at which they do so.
    together: Vec<(usize, usize, usize)>,
    /// The same for the levels that they follow.
    heirs: Vec<(usize, usize, usize)>,
    players: Vec<Player<S>>,
    gains: Vec<(Unit, Moving)>,
    /// The sample at which the last fade is over.
    over: usize,
    /// The withdrawals of which the audio side knows.
    withdrawn: Vec<(usize, Stopped)>,
    /// The times of those that have taken effect.
    stops: BTreeMap<usize, Flicks>,
    /// Every change of the transport with its sample.
    transports: Vec<(u64, Transport)>,
    /// How much was sent to somebody who is not there.
    lost: u64,
    /// Whether something was no number any more. A loop that gives more each time comes to that.
    is_beyond: Cell<bool>,
    /// Whether more than two halves of a loop delay stored for the same sample.
    is_rounded: Cell<bool>,
    /// What those that store hear in the present control step, as far as it is known.
    stored: BTreeMap<usize, Rc<Given<S>>>,
}

impl<S: Sample> Reference<'_, S> {
    /// The sound of every sink, and how many messages found nobody. `None` if some of it is no number.
    pub(crate) fn compute(&self, graph: &Graph, sent: &[Sent]) -> Option<Computed<S>> {
        let mut world = World {
            grouped: graph.clone(),
            graph: Graph::default(),
            split: Graph::default(),
            latest: Book::default(),
            present: Book::default(),
            edits: Vec::new(),
            together: Vec::new(),
            heirs: Vec::new(),
            players: Vec::new(),
            gains: Vec::new(),
            over: 0,
            withdrawn: Vec::new(),
            stops: BTreeMap::new(),
            transports: Vec::new(),
            lost: 0,
            is_beyond: Cell::new(false),
            is_rounded: Cell::new(false),
            stored: BTreeMap::new(),
        };
        let start = Moment { born: 0, sample: 0 };
        self.enter(&mut world, without_groups(graph), &Edit::default(), start);
        world.present = world.latest.clone();
        let mut sounds = Sounds::new();
        let mut post = Post::new(sent);
        for step in 0..self.steps {
            let (start, end) = (step * self.step(), (step + 1) * self.step());
            for (order, what) in withdrawn_in(sent, step) {
                for moving in world.moving(what) {
                    moving.ends.insert(order);
                }
                world.withdrawn.push((order, what.clone()));
            }
            let due = self.due(&mut post, step);
            // What stops between two control steps stands before anything late goes on from it.
            for ((.., order), sent) in &due {
                if matches!(sent.what, What::Stop(_)) && sent.time <= self.begin(step) {
                    self.apply(&mut world, *order, sent, step);
                }
            }
            self.join_edits(&mut world, &mut post, step);
            self.apply_due(&mut world, &mut post, due, step);
            world.keep_together(end);
            let transport = self.present(&world);
            for (_, gain) in &mut world.gains {
                gain.keep(transport);
                let _ = gain.live.step(self.end(step), &transport, None);
                gain.reading = gain.live.reading();
            }
            for (old, new, moment) in world.heirs.clone() {
                let own = &world.players[new];
                let is_sound = |name: &str| signal_at(own, name) == Some(Signal::Audio);
                let links = own.links.iter().filter(|((name, _), _)| is_sound(name));
                let layers = links.flat_map(|(_, layers)| layers);
                let ways = layers.filter(|layer| matches!(layer.way, Way::From { .. }));
                // It goes on for as long as it does not hear all of what comes in first, and the old one
                // is there.
                let begin = ways.map(|layer| layer.begin).min().unwrap_or(moment);
                let is_over = world.players[old].is_over(start);
                if moment < end && start < begin + self.fade() && !is_over {
                    let level = world.players[old].level;
                    let own = &mut world.players[new].level;
                    *own = math::max(*own, level);
                }
            }
            self.give_all(&mut world, step);
            for player in 0..world.players.len() {
                if !world.players[player].is_over(start) {
                    self.collect(&world, player, step, &mut sounds);
                }
            }
        }
        (!world.is_beyond.get()).then_some(Computed {
            sounds,
            lost: world.lost,
            is_rounded: world.is_rounded.get(),
        })
    }

    /// Computes all nodes. What comes out of a loop delay in the same control step in which it went in is
    /// known only once this was done, so then it is done again.
    fn give_all(&self, world: &mut World<S>, step: usize) {
        let start = step * self.step();
        let is_short = |own: &Player<S>| {
            let samples = own.stores.map(|(_, samples)| samples);
            !own.is_over(start) && samples.is_some_and(|samples| samples < self.step())
        };
        let short: Vec<_> = (0..world.players.len())
            .filter(|player| is_short(&world.players[*player]))
            .collect();
        // All that giving something changes, besides what is given.
        let states = |world: &World<S>| {
            let players = world.players.iter();
            let players =
                players.map(|own| (own.parameters.clone(), own.voices.clone(), own.level));
            players.collect::<Vec<_>>()
        };
        let before = (!short.is_empty()).then(|| (states(world), world.is_beyond.get()));
        // Each time at least one more sample is right.
        for _ in 0..=self.step() + 1 {
            for player in 0..world.players.len() {
                if !world.players[player].is_over(start) {
                    self.give(world, player, step);
                }
            }
            let heard = short.iter();
            let heard = heard.map(|&player| (player, world.players[player].given[&step].clone()));
            let heard = heard.collect();
            if heard == world.stored {
                world.stored.clear();
                return;
            }
            let (states, is_beyond) = before.as_ref().expect("something is held for so short");
            for (own, (parameters, voices, level)) in world.players.iter_mut().zip(states) {
                (own.parameters, own.voices) = (parameters.clone(), voices.clone());
                own.level = *level;
                own.given.remove(&step);
            }
            world.is_beyond.set(*is_beyond);
            world.stored = heard;
        }
        panic!("a node hears what comes later");
    }

    /// The first sample for which something was sent.
    fn asked(&self, sent: &Sent) -> usize {
        usize::try_from(self.sample(sent.time)).expect("a short time")
    }

    /// The same for something that waits in the order of its samples. Values and curves that come too late
    /// are for the beginning of the control step in which they arrive.
    fn counts_from(&self, sent: &Sent) -> usize {
        let asked = self.asked(sent);
        match sent.what {
            What::Value(..) | What::Curve(..) | What::Gain(..) | What::GainCurve(..) => {
                asked.max(sent.arrives * self.step())
            }
            _ => asked,
        }
    }

    /// Takes the messages that are there for a control step, with the sample at which each applies.
    fn due<'s>(&self, post: &mut Post<'s>, step: usize) -> Due<'s> {
        let end = (step + 1) * self.step();
        let mut due = Due::new();
        post.waiting.retain(|(order, sent)| {
            let asked = self.counts_from(sent);
            let turn = turn_of(*order, asked, &sent.what, post.held.get(order).copied());
            let is_due = sent.arrives <= step && turn.0 < end;
            if is_due {
                due.insert((turn, asked, *order), *sent);
            }
            !is_due
        });
        due
    }

    /// Brings the nodes of the edits that apply in the next control step. They run in this one.
    fn join_edits(&self, world: &mut World<S>, post: &mut Post<'_>, step: usize) {
        let end = (step + 1) * self.step();
        while let Some((order, sent)) = post.edits.front() {
            let What::Edit(edit) = &sent.what else {
                panic!("only edits are among them");
            };
            let asked = self.asked(sent);
            let planned = asked.max(post.last_edit);
            let sample = planned.max(end);
            if sent.arrives > step || sample >= end + self.step() {
                break;
            }
            let before = world.together.len();
            let renewed = self.edit(world, edit, Moment { born: step, sample });
            let together = world.together[before..].to_vec();
            assert_eq!(renewed, sent.renewed, "{edit:?}");
            post.last_edit = planned;
            let (values, gains) = moved(world, edit);
            world.edits.push(Entered {
                order: *order,
                together,
                values,
                gains,
                asked,
                planned,
                sample,
                book: world.latest.clone(),
                has_applied: false,
            });
            post.edits.pop_front();
        }
    }

    /// Lets everything apply in the order of its samples, the edits of this control step among it.
    fn apply_due<'s>(
        &self,
        world: &mut World<S>,
        post: &mut Post<'s>,
        mut due: Due<'s>,
        step: usize,
    ) {
        let (start, end) = (step * self.step(), (step + 1) * self.step());
        loop {
            let message = due.first_key_value();
            let message = message.map_or((end, 0), |((turn, ..), _)| *turn);
            let edit = world.edits.iter().find(|edit| !edit.has_applied);
            let edit = edit.map(|edit| (edit.sample, edit.order));
            let edit = edit.filter(|(sample, _)| *sample < end);
            if edit.is_some_and(|edit| edit <= message) {
                Self::turn(world);
                continue;
            }
            let Some((((sample, _), asked, order), sent)) = due.pop_first() else {
                break;
            };
            let Some(edit) = world.waits_for(order, self.asked(sent), &sent.what) else {
                self.apply_at(world, order, sent, step, sample.max(start));
                continue;
            };
            let held = (edit.sample, edit.order);
            post.held.insert(order, held);
            if edit.sample < end {
                let turn = turn_of(order, asked, &sent.what, Some(held));
                due.insert((turn, asked, order), sent);
            } else {
                post.waiting.push((order, sent));
            }
        }
    }

    /// Lets the next edit apply: from its sample on, messages reach its nodes.
    fn turn(world: &mut World<S>) {
        let edit = world.edits.iter_mut().find(|edit| !edit.has_applied);
        let edit = edit.expect("it was found before");
        edit.has_applied = true;
        let edit = edit.clone();
        world.present.clone_from(&edit.book);
        for &(old, new, _) in &edit.together {
            // What was sent for an earlier sample of this control step has only reached the old one.
            world.copy_values(old, new);
        }
        for (player, name, value) in &edit.values {
            let moving = world.players[*player].parameters.get_mut(name);
            let moving = moving.expect("the edit was accepted");
            moving.move_with(&edit, *value);
        }
        for &(gain, value) in &edit.gains {
            world.gains[gain].1.move_with(&edit, value);
        }
    }

    fn collect(&self, world: &World<S>, player: usize, step: usize, sounds: &mut Sounds<S>) {
        let sink = &world.players[player];
        if sink.type_name != sink::NAME || sink.comes.0 >= (step + 1) * self.step() {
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
        self.apply_at(world, order, sent, step, step * self.step());
    }

    /// The same for what applies at a sample of the control step.
    fn apply_at(
        &self,
        world: &mut World<S>,
        order: usize,
        sent: &Sent,
        step: usize,
        sample: usize,
    ) {
        let begin = self.begin(step);
        let node = |world: &World<S>, id: &NodeId| world.present.nodes.get(id).copied();
        let transport = self.present(world);
        let withdrawn = world.withdrawn.iter();
        let ends = withdrawn.filter(|(by, what)| order < *by && what.has(&sent.what));
        let ends = ends.map(|(by, _)| *by).collect();
        let stops = world.stops.clone();
        let is_there = match &sent.what {
            What::Note(id, action) => {
                let hears = |player: &usize| {
                    let mut inputs = world.players[*player].description.inputs();
                    inputs.any(|input| input.signal == Signal::Notes)
                };
                let player = node(world, id).filter(hears);
                if let Some(player) = player {
                    let event = NoteEvent::new(sample as u64, *action);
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
                    moving.reached.push((order, self.counts_from(sent)));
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
                    moving.reached.push((order, self.counts_from(sent)));
                    let _ = moving
                        .live
                        .follow(curve.expect("it fits"), begin, &transport);
                    moving.end_with(ends, &stops);
                    true
                })
            }
            What::Gain(id, value) => {
                let gain = world
                    .present
                    .edges
                    .get(id)
                    .map(|gain| &mut world.gains[*gain]);
                gain.is_some_and(|(unit, moving)| {
                    let Ok(value) = describe_gain(*unit).check("gain", 0, value) else {
                        return false;
                    };
                    moving.reached.push((order, self.counts_from(sent)));
                    let _ = moving.live.set(value);
                    moving.ends = ends;
                    true
                })
            }
            What::GainCurve(id, curve) => {
                let gain = world
                    .present
                    .edges
                    .get(id)
                    .map(|gain| &mut world.gains[*gain]);
                gain.is_some_and(|(unit, moving)| {
                    let curve = describe_gain(*unit).check_curve("gain", 0, curve.clone());
                    let Ok(curve) = curve else { return false };
                    moving.reached.push((order, self.counts_from(sent)));
                    let _ = moving.live.follow(curve, begin, &transport);
                    moving.end_with(ends, &stops);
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
                world.stops.insert(order, time);
                true
            }
        };
        world.lost += u64::from(!is_there);
    }

    /// Changes the graph, and says which nodes that exchanges without naming them.
    fn edit(&self, world: &mut World<S>, edit: &Edit, moment: Moment) -> Vec<NodeId> {
        let applied = edit.apply(&mut world.grouped, self.types, self.session);
        applied.expect("it was accepted");
        let graph = without_groups(&world.grouped);
        self.enter(world, graph, edit, moment)
    }

    /// Goes on with another graph, and says which nodes that exchanges without a name in the edit.
    fn enter(
        &self,
        world: &mut World<S>,
        mut graph: Graph,
        edit: &Edit,
        moment: Moment,
    ) -> Vec<NodeId> {
        let step = moment.born;
        let mut touched = Touched::by(edit);
        let named = touched.renewed.clone();

        let transport = self.present(world);
        let old = std::mem::take(&mut world.latest.nodes);
        let descriptions = graph.nodes.iter().map(|(&id, spec)| {
            let types = self.types;
            let description = types.describe(&spec.type_name, &spec.settings, self.session);
            (id, description.expect("the graph makes sense"))
        });
        let descriptions: BTreeMap<_, _> = descriptions.collect();
        let before = |id: &NodeId| {
            // One that comes back from a graph brings the layouts that it had there.
            let brought = edit.changes.iter().rev().find_map(|change| match change {
                Change::AddNode { id: own, node, .. } | Change::ReplaceNode { id: own, node } => {
                    (own == id).then(|| node.layouts.clone())
                }
                Change::ChangeLayouts { id: own, layouts } => {
                    (own == id).then(|| Some(layouts.clone()))
                }
                _ => None,
            });
            brought.unwrap_or_else(|| world.graph.nodes.get(id)?.layouts.clone())
        };
        let layouts = give_layouts(&mut graph, &descriptions, before, &mut touched.renewed);
        relay(edit, [&world.graph, &graph], &named, &mut touched.renewed);
        let split = split(&graph);
        let lined_up = self.line_up(&split, &descriptions);
        let next = Next {
            descriptions: &descriptions,
            layouts: &layouts,
            split: &split,
            lined_up: &lined_up,
        };
        // Preparing an edit knows only the graphs, and what it exchanges then stays exchanged. What still
        // fades can add to that.
        let start = moment.sample - moment.sample % self.step();
        for start in [None, Some(start)] {
            let staying = next.staying(world, &old, &touched);
            let between = self.between_places(world, &next, (&old, &staying), start);
            // What a loop delay holds goes with it.
            let delays = between.iter().filter(|id| is_loop_delay(&graph.nodes[id]));
            touched.cleared.extend(delays);
            touched.renewed.extend(between);
        }
        let staying = next.staying(world, &old, &touched);
        let (mut fresh, mut heirs) = (BTreeSet::new(), Vec::new());
        // Those that store come after those for which they do so.
        let nodes = || split.nodes.iter();
        let is_storer = |(_, spec): &(&NodeId, &NodeSpec)| spec.type_name == STORER;
        let nodes = nodes()
            .filter(|node| !is_storer(node))
            .chain(nodes().filter(is_storer));
        for (&id, spec) in nodes {
            let of = whole_of(id, spec);
            let (description, layouts) = (descriptions[&of].clone(), layouts[&of].clone());
            let before = old.get(&id).copied();
            let stores = lined_up.held.get(&of).filter(|_| of != id);
            let stores = stores.map(|samples| (world.latest.nodes[&of], *samples));
            let player = staying.get(&id).copied().unwrap_or_else(|| {
                fresh.insert(id);
                let since = (moment, world.edits.len(), transport, self.begin(step));
                let mut player = new_player(id, spec, (description, layouts), since);
                player.stores = stores;
                if let Some(before) = before.filter(|_| !touched.replaced.contains(&id)) {
                    hand_over(&world.players[before], &mut player);
                    let next = world.players.len();
                    world.together.push((before, next, moment.sample));
                    if !touched.cleared.contains(&id) {
                        heirs.push((before, next));
                    }
                }
                world.players.push(player);
                world.players.len() - 1
            });
            world.latest.nodes.insert(id, player);
        }
        let gone = old
            .iter()
            .filter(|(id, player)| world.latest.nodes.get(id) != Some(player));
        let gone: Vec<_> = gone.map(|(_, player)| *player).collect();

        self.give_gains(world, &graph, &touched.edges, step);
        (world.graph, world.split) = (graph, split);
        let mut lags: Vec<_> = world.players.iter().map(|player| player.lag).collect();
        for id in &fresh {
            lags[world.latest.nodes[id]] = 0;
        }
        for (id, lag) in lined_up.lags {
            world.players[world.latest.nodes[&id]].lag = lag;
        }
        let heirs = heirs.into_iter();
        world
            .heirs
            .extend(heirs.map(|(old, new)| (old, new, moment.sample)));
        self.connect(world, &fresh, &gone, &Before { moment, lags });
        let renewed = touched.renewed.difference(&named);
        renewed
            .filter(|id| !touched.replaced.contains(id))
            .copied()
            .collect()
    }

    /// Gives each edge its gain: the one that it had, unless the edit names it, or a name leads it to
    /// something in another unit.
    fn give_gains(
        &self,
        world: &mut World<S>,
        graph: &Graph,
        named: &BTreeSet<EdgeId>,
        step: usize,
    ) {
        let old_edges = std::mem::take(&mut world.latest.edges);
        for (&id, edge) in &graph.edges {
            let known = old_edges.get(&id).filter(|gain| {
                !named.contains(&id) && world.gains[**gain].0 == unit_of(&edge.gain)
            });
            let gain = known.copied().unwrap_or_else(|| {
                let unit = unit_of(&edge.gain);
                let gain = describe_gain(unit);
                let first = gain.check("gain", 0, &edge.gain).expect("it fits");
                let gain = gain.get("gain").expect("it is there");
                let live = LiveValue::new(gain, first, Flicks::new(0), &self.present(world));
                let transport = self.present(world);
                world.gains.push((unit, Moving::new(live, transport, step)));
                world.gains.len() - 1
            });
            world.latest.edges.insert(id, gain);
        }
    }

    /// The nodes that would stay, but that old and new edges lead around: what goes out of one of them
    /// comes back to it, if by edges that no graph has together. Those that can hear notes and to which
    /// no sound leads, before or after, stay one after the other, as long as nothing comes back when
    /// all others are two of a kind, one for the old edges and one for the new ones.
    ///
    /// The players under each id before the edit come first, and then those of them that stay. Another
    /// one that comes with this edit counts as the one before it, as it does when effects change places. But
    /// nothing goes through a source, a sink or a half of a loop delay. So where one of those takes
    /// the place of something else, or the other way around, they are two.
    ///
    /// The old edges are those that [were there before](Self::led_before).
    fn between_places(
        &self,
        world: &World<S>,
        next: &Next<'_>,
        (old, staying): (&BTreeMap<NodeId, usize>, &BTreeMap<NodeId, usize>),
        start: Option<usize>,
    ) -> Vec<NodeId> {
        let Next {
            descriptions,
            split,
            lined_up,
            ..
        } = next;
        let (old_pairs, led_there) = self.led_before(world, old, start);
        // Numbers for those that are not there yet.
        let nodes = split.nodes.iter().zip(world.players.len()..);
        let nodes = nodes.map(|((id, spec), next)| {
            let before = old.get(id).copied();
            let before = before.filter(|before| {
                let before = &world.players[*before].type_name;
                kind_without_a_way_through(before) == kind_without_a_way_through(&spec.type_name)
            });
            (*id, before.unwrap_or(next))
        });
        let nodes: BTreeMap<_, _> = nodes.collect();
        let ends = split.edges.values();
        let ends = ends.map(|edge| [edge.from.of, edge.to.end().of].map(node_of));
        let new_pairs: Vec<_> = ends.map(|[from, to]| (nodes[&from], nodes[&to])).collect();
        let mut leads = tree(old_pairs.iter().chain(&new_pairs).copied());
        let all = || (0..world.players.len()).chain(nodes.values().copied());
        let loops = Loops::new(&leads, all());

        // Where a node that needs whole control steps would be on a loop with a loop delay that is shorter,
        // everything is exchanged.
        let held = lined_up.held.iter();
        let short = held.filter(|(_, samples)| **samples < self.step());
        let short = short.map(|(id, _)| (nodes[&twin(*id)], nodes[id]));
        let mut short: Vec<_> = short.collect();
        let there = || world.players.iter().zip(0..);
        let there = || there().filter(|(own, player)| is_there(old, start, *player, own));
        short.extend(there().filter_map(|(own, player)| {
            let (giver, samples) = own.stores?;
            (samples < self.step()).then_some((player, giver))
        }));
        let old = there().filter(|(own, _)| needs_whole_steps(own));
        let new = descriptions.iter();
        let new = new.filter(|(_, description)| description.needs_whole_steps());
        let whole = old.map(|(_, player)| player);
        let whole: Vec<_> = whole.chain(new.map(|(id, _)| nodes[id])).collect();
        for (storer, giver) in &short {
            leads.entry(*storer).or_default().insert(*giver);
        }
        let wide = Loops::new(&leads, all());
        let is_mixed = |player: &usize| {
            let is_there = |[storer, giver]: [&usize; 2]| {
                wide.is_same(player, storer) && wide.is_same(player, giver)
            };
            whole.iter().any(|whole| wide.is_same(player, whole))
                && short.iter().any(|(a, b)| is_there([a, b]))
        };

        let around = staying.values();
        let around = around.filter(|player| !loops.is_on_one(player) && !is_mixed(player));
        let mut stay: BTreeSet<usize> = around.copied().collect();
        let second = world.players.len() + nodes.len();
        let mut exchanged = Vec::new();
        for (id, player) in staying {
            if is_mixed(player) {
                exchanged.push(whole_of(*id, &split.nodes[id]));
                continue;
            }
            if !loops.is_on_one(player) {
                continue;
            }
            let hears = |signal, name: Option<&str>| {
                let mut inputs = world.players[*player].description.inputs();
                inputs.any(|input| {
                    input.signal == signal && name.is_none_or(|name| input.name == name)
                })
            };
            let ends = split.edges.values().map(|edge| edge.to.end());
            let mut ends = ends.filter(|end| end.of == Owner::Node(*id));
            let hears_sound = ends.any(|end| hears(Signal::Audio, Some(end.name.as_str())));
            stay.insert(*player);
            let next = |node: usize| node + if stay.contains(&node) { 0 } else { second };
            let new = new_pairs.iter().map(|(from, to)| (next(*from), next(*to)));
            let leads = tree(old_pairs.iter().copied().chain(new));
            let hears_sound = hears_sound || led_there.contains(player);
            let can_stay = hears(Signal::Notes, None) && !hears_sound;
            if !can_stay || reached(&leads, *player).contains(player) {
                stay.remove(player);
                exchanged.push(*id);
            }
        }
        exchanged
    }

    /// Which player leads to which one before an edit, and those to which sound leads. With the beginning
    /// of a control step, that is all that still sounds then. Without one, only the graph counts.
    fn led_before(
        &self,
        world: &World<S>,
        old: &BTreeMap<NodeId, usize>,
        start: Option<usize>,
    ) -> (Vec<(usize, usize)>, BTreeSet<usize>) {
        let mut old_pairs = Vec::new();
        let mut led_there = BTreeSet::new();
        for (player, own) in world.players.iter().enumerate() {
            if !is_there(old, start, player, own) {
                continue;
            }
            for (place, layers) in &own.links {
                let from = match start {
                    Some(start) => self.sources_of(own, place, start),
                    None => layers
                        .last()
                        .and_then(|layer| layer.way.player())
                        .into_iter()
                        .collect(),
                };
                if !from.is_empty() && signal_at(own, &place.0) == Some(Signal::Audio) {
                    led_there.insert(player);
                }
                old_pairs.extend(from.into_iter().map(|from| (from, player)));
            }
        }
        (old_pairs, led_there)
    }

    /// Finds out by how many samples each node of the graph hears the music later: as many as it takes
    /// until the last of all that leads to it is there. All sinks wait for the last one of them.
    ///
    /// A loop delay on a loop waits for the last of all that enters the loop, and holds everything for as
    /// much less than it says as the sound took to get there. One that would have to give something
    /// before it is there waits longer. If a loop is too short for that, there is no end of it. Then the
    /// loop delays get longer, each just enough for the loops that lead only through it and those before it.
    fn line_up(&self, graph: &Graph, descriptions: &BTreeMap<NodeId, NodeDescription>) -> LinedUp {
        let delays = graph.nodes.iter().filter(|(_, spec)| is_loop_delay(spec));
        let delays: Vec<_> = delays.map(|(id, spec)| (*id, length_of(spec))).collect();
        let mut leads: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
        for edge in graph.edges.values() {
            let to = node_of(edge.to.end().of);
            leads.entry(node_of(edge.from.of)).or_default().insert(to);
        }
        for (id, _) in &delays {
            leads.entry(twin(*id)).or_default().insert(*id);
        }
        let loops = Loops::new(&leads, graph.nodes.keys().copied());
        let needs_whole_steps = |id: &NodeId| {
            let description = descriptions.get(id);
            description.is_some_and(NodeDescription::needs_whole_steps)
        };
        let holds_step = self.those_that_hold_a_step(graph, &delays, &leads, needs_whole_steps);
        let least = |id: &NodeId| {
            if holds_step.contains(id) {
                self.step()
            } else {
                1
            }
        };
        let shortest = match self.session.profile().shortest_loop_delay() {
            ShortestLoopDelay::Sample => 1,
            ShortestLoopDelay::ControlStep => self.step(),
        };
        // Each with how long it lasts, and for how long it holds everything at least.
        let mut lengths = BTreeMap::new();
        for (id, length) in &delays {
            let lasts = if loops.is_on_one(id) {
                shortest.max(*length)
            } else {
                *length
            };
            lengths.insert(*id, (lasts, least(id)));
        }

        let latency = |id: &NodeId| descriptions.get(id).map_or(0, NodeDescription::latency);
        // Nobody can wait longer, unless there is no end of it.
        let most = graph.nodes.keys().map(latency).sum::<usize>() + delays.len() * self.step() + 1;
        let try_with = |lengths: &BTreeMap<NodeId, (usize, usize)>| {
            let mut lags: BTreeMap<_, _> = graph.nodes.keys().map(|id| (*id, 0)).collect();
            loop {
                let mut next = lags.clone();
                for edge in graph.edges.values() {
                    let (from, to) = (node_of(edge.from.of), node_of(edge.to.end().of));
                    let given = lags[&from] + latency(&from);
                    let mut wait = |id: &NodeId| next.insert(*id, given.max(next[id]));
                    wait(&to);
                    if loops.is_on_one(&to) && !loops.is_same(&from, &to) {
                        let own = delays.iter().filter(|(id, _)| loops.is_same(id, &to));
                        own.for_each(|(id, _)| {
                            wait(id);
                        });
                    }
                }
                for (id, _) in &delays {
                    let stored = lags[&twin(*id)];
                    let given = match lengths.get(id) {
                        _ if !loops.is_on_one(id) => stored,
                        Some((lasts, least)) => (stored + least).saturating_sub(*lasts),
                        None => 0,
                    };
                    next.insert(*id, given.max(next[id]));
                }
                let is_sink = |id: &NodeId| graph.nodes[id].type_name == sink::NAME;
                let sinks = next.iter().filter(|(id, _)| is_sink(id));
                let latest = sinks.map(|(_, lag)| *lag).max().unwrap_or(0);
                for (_, lag) in next.iter_mut().filter(|(id, _)| is_sink(id)) {
                    *lag = latest;
                }
                if next == lags {
                    return Some(lags);
                }
                if next.values().any(|lag| *lag > most) {
                    return None;
                }
                lags = next;
            }
        };
        let lags = try_with(&lengths).unwrap_or_else(|| {
            let mut known = BTreeMap::new();
            for (id, _) in delays.iter().filter(|(id, _)| loops.is_on_one(id)) {
                let (lasts, least) = lengths[id];
                let mut longer = (lasts..=lasts + most).filter(|lasts| {
                    known.insert(*id, (*lasts, least));
                    try_with(&known).is_some()
                });
                let lasts = longer.next().expect("one that is so long is enough");
                known.insert(*id, (lasts, least));
                lengths.insert(*id, (lasts, least));
            }
            try_with(&lengths).expect("each of them is long enough")
        });
        let lags = Self::wait_for_readers(graph, &loops, lags, latency);
        let held = lengths
            .iter()
            .map(|(id, (lasts, _))| (*id, lasts + lags[id] - lags[&twin(*id)]));
        LinedUp {
            held: held.collect(),
            lags,
        }
    }

    /// Everything that comes back to a node that needs whole control steps has to be held for one somewhere
    /// on its way. If several loop delays could do that, the longest do.
    fn those_that_hold_a_step(
        &self,
        graph: &Graph,
        delays: &[(NodeId, usize)],
        leads: &BTreeMap<NodeId, BTreeSet<NodeId>>,
        needs_whole_steps: impl Fn(&NodeId) -> bool,
    ) -> BTreeSet<NodeId> {
        let long = delays.iter().filter(|(_, length)| *length >= self.step());
        let mut long: Vec<_> = long.collect();
        long.sort_by_key(|(_, length)| *length);
        let mut holds_step: BTreeSet<NodeId> = long.iter().map(|(id, _)| *id).collect();
        for (id, _) in long {
            if graph.nodes[id].type_name == loop_delay::CV_NAME {
                continue;
            }
            holds_step.remove(id);
            let mut leads = leads.clone();
            for own in &holds_step {
                let stored = leads.get_mut(&twin(*own)).expect("it leads there");
                stored.remove(own);
            }
            let loops = Loops::new(&leads, graph.nodes.keys().copied());
            let mut nodes = graph.nodes.keys();
            if nodes.any(|id| loops.is_on_one(id) && needs_whole_steps(id)) {
                holds_step.insert(*id);
            }
        }
        holds_step
    }

    /// Lets loop delays on loops give everything as late as those that hear it need it, and so with all
    /// that hears nothing but them.
    fn wait_for_readers(
        graph: &Graph,
        loops: &Loops<NodeId>,
        mut lags: BTreeMap<NodeId, usize>,
        latency: impl Fn(&NodeId) -> usize,
    ) -> BTreeMap<NodeId, usize> {
        let ways = graph.edges.values();
        let ways = ways.map(|edge| (node_of(edge.from.of), node_of(edge.to.end().of)));
        let ways: BTreeSet<_> = ways.collect();
        let mut waits: BTreeSet<NodeId> = graph
            .nodes
            .iter()
            .filter(|(id, spec)| is_loop_delay(spec) && loops.is_on_one(id))
            .map(|(id, _)| *id)
            .collect();
        loop {
            let hears_only_these = |id: &&NodeId| {
                let mut heard = ways.iter().filter(|(_, to)| to == *id).peekable();
                heard.peek().is_some() && heard.all(|(from, _)| waits.contains(from))
            };
            let more: Vec<_> = graph
                .nodes
                .keys()
                .filter(hears_only_these)
                .copied()
                .collect();
            let count = waits.len();
            waits.extend(more);
            if waits.len() == count {
                break;
            }
        }
        loop {
            let before = lags.clone();
            for id in &waits {
                let readers = ways.iter().filter(|(from, _)| from == id);
                if let Some(first) = readers.map(|(_, to)| before[to] - latency(id)).min() {
                    lags.insert(*id, first);
                }
            }
            if lags == before {
                return lags;
            }
        }
    }

    /// Leads the edges of the graph to its nodes, of which some are fresh, and lets others go.
    fn connect(
        &self,
        world: &mut World<S>,
        fresh: &BTreeSet<NodeId>,
        gone: &[usize],
        before: &Before,
    ) {
        let moment = before.moment;
        let mut changes = Vec::new();
        for &player in gone {
            let own = &world.players[player];
            let stores_sound = own.type_name == STORER && !stores_cv(own);
            if own.type_name != sink::NAME && !stores_sound {
                continue;
            }
            for (place, layers) in &world.players[player].links {
                if layers.last().is_some_and(|last| last.way != Way::Nothing) {
                    changes.push(Changed {
                        player,
                        place: place.clone(),
                        way: Way::Nothing,
                        after: world.players[player].lag,
                        entrance: Entrance::Fades,
                    });
                }
            }
        }
        // What another edit has taken away gives as much less from now on as those that go with this one.
        for (player, own) in world.players.iter().enumerate() {
            let gives_away =
                own.type_name == sink::NAME || own.type_name == STORER && !stores_cv(own);
            let goes = |gone: &usize| {
                let gone = &world.players[*gone];
                gone.id == own.id && gone.type_name == own.type_name
            };
            let leaves = own.leaves.is_some() && !own.is_over(moment.sample);
            if !(gives_away && leaves && gone.iter().any(goes)) {
                continue;
            }
            changes.extend(own.links.keys().map(|place| Changed {
                player,
                place: place.clone(),
                way: Way::Nothing,
                after: own.lag,
                entrance: Entrance::Fades,
            }));
        }
        for &id in world.split.nodes.keys() {
            changes.extend(changes_at(world, id, fresh, before));
        }
        if world.edits.is_empty() && moment.sample == 0 {
            // At the start every sink fades in.
            for changed in &mut changes {
                if world.players[changed.player].type_name == sink::NAME {
                    changed.entrance = Entrance::Fades;
                }
            }
        }
        // CV that is stored later takes the place of what was stored before.
        let stored = gone.iter().map(|player| &world.players[*player]);
        let stored = stored.filter(|own| stores_cv(own)).map(|own| own.lag);
        let last = changes.iter().map(|changed| changed.after).chain(stored);
        let last = last.max().unwrap_or(0) + self.fade();
        // What an earlier edit has begun goes on until it is over.
        world.over = world.over.max(moment.sample + last);
        for &player in gone {
            let own = &mut world.players[player];
            own.leaves = Some([moment.sample + own.lag, world.over]);
        }
        self.set_clocks(world, fresh, before);
        for changed in changes {
            change(world, changed, before);
        }
    }

    /// Lets the nodes hear the music later by as much as they have to from now on. That begins when the
    /// sound of the edit's moment reaches them.
    fn set_clocks(&self, world: &mut World<S>, fresh: &BTreeSet<NodeId>, before: &Before) {
        let (moment, edits) = (before.moment, world.edits.len());
        for (id, &player) in &world.latest.nodes {
            let own = &mut world.players[player];
            let mut is_new = fresh.contains(id);
            if !is_new && before.lags[player] == own.lag {
                continue;
            }
            // Another edit at the same time counts as one with that which brought the node, if that has
            // let it hear the music later. Otherwise it hears it as it is from its first step on.
            let first = own.first_clock.as_ref();
            if own.comes.0 == moment.sample
                && first.is_some_and(|clock| clock.stands_from.is_some())
            {
                own.clocks.pop();
                is_new = true;
            }
            // What a loop delay stores counts from the edit on.
            let is_there = is_new && own.lag == 0 && own.type_name != STORER;
            own.clocks.push(Clock {
                lag: own.lag,
                edit: (moment.sample, edits),
                begin: if is_there { 0 } else { moment.sample + own.lag },
                stands_from: (is_new && !is_there).then(|| moment.born * self.step()),
            });
            if own.first_clock.is_none() {
                own.first_clock = own.clocks.last().cloned();
            }
        }
    }

    /// The players that lead to a place, from this sample on or later.
    fn sources_of(&self, own: &Player<S>, place: &(String, u32), start: usize) -> Vec<usize> {
        let fade = self.fade_at(own, place);
        let mut sources = Vec::new();
        for layer in own.links.get(place).into_iter().flatten() {
            if layer.begin + fade <= start {
                // Nothing is left of those before it.
                sources.clear();
            }
            sources.extend(layer.way.player());
        }
        sources
    }

    /// How long what comes to a place takes to be whole.
    fn fade_at(&self, own: &Player<S>, place: &(String, u32)) -> usize {
        // Notes do not fade.
        let is_note = signal_at(own, &place.0) == Some(Signal::Notes);
        if is_note { 0 } else { self.fade() }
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
        let layers = world.players[player].links.get(&(name.to_owned(), number));
        let layers = layers.map_or(&[][..], |layers| layers);
        let layers = layers.iter().map(|layer| {
            let was_there = layer.entrance == Entrance::WasThere;
            (layer, layer.edit, layer.begin, was_there)
        });
        // Notes do not fade.
        let own = &world.players[player];
        let is_note = signal_at(own, name) == Some(Signal::Notes);
        let fade = if is_note { 0 } else { self.fade() };
        self.heard_of(own.comes, &layers.collect::<Vec<_>>(), fade, step)
    }

    /// By how many samples a node hears the music later in a control step, each with its first sample
    /// if that is not so from before.
    fn lags(&self, own: &Player<S>, step: usize) -> Vec<(usize, Option<usize>)> {
        if let Some(first) = own.first_clock.as_ref().filter(|_| step == own.born) {
            return vec![(first.lag, None)];
        }
        let clocks = own.clocks.iter();
        let clocks = clocks.map(|clock| {
            let was_there = clock.stands_from.is_some() || clock.begin == 0;
            (clock.lag, clock.edit, clock.begin, was_there)
        });
        self.heard_of(own.comes, &clocks.collect::<Vec<_>>(), self.fade(), step)
    }

    /// What there is in a control step of things that take the place of each other, each with its
    /// first sample if it is not there from before. They come with their edits, their first samples,
    /// and whether they have always been there for a new node.
    fn heard_of<T: Copy>(
        &self,
        comes: (usize, usize),
        all: &[(T, (usize, usize), usize, bool)],
        fade: usize,
        step: usize,
    ) -> Vec<(T, Option<usize>)> {
        let (now, end) = (step * self.step(), (step + 1) * self.step());
        // A node knows of an edit when that applies, and from its first step on of its own.
        let is_known = |edit: (usize, usize)| edit.0 < end || edit == comes;
        let known: Vec<_> = all.iter().filter(|(_, edit, ..)| is_known(*edit)).collect();
        let mut heard = Vec::new();
        for (at, &&(one, _, begin, was_there)) in known.iter().enumerate() {
            // Something never sounds if another thing takes its place before it has begun.
            let is_gone = known[at + 1..]
                .iter()
                .any(|(_, _, later, _)| *later <= begin);
            if is_gone || begin >= end && !was_there {
                continue;
            }
            let has_come = was_there || begin + fade <= now;
            if has_come {
                heard.clear();
            }
            heard.push((one, (!has_come).then_some(begin)));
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
        let mut is_first = true;
        // The first sample of what rises where nothing was before.
        let mut rising = None;
        for (layer, begin) in self.heard(world, player, input, number, step) {
            let mut sound = AudioBuffer::<S>::new(to.channels().len(), self.step());
            let all = 0..self.step();
            let mut gain = None;
            // The sample from which on there is all of it.
            let mut whole_from = begin.filter(|_| layer.entrance == Entrance::AtOnce);
            if let Way::From {
                player,
                output,
                gain: own,
                delay,
                lag,
                ..
            } = &layer.way
            {
                let from = &world.players[*player];
                let given = self.sound_before(from, output, step * self.step(), *delay);
                let mut before = AudioBuffer::new(given.len(), self.step());
                for (channel, given) in before.write(all.clone()).channels_mut().zip(&given) {
                    channel.copy_from_slice(given);
                }
                let conversion = Conversion::new(layout_at(from, output), to).expect("it fits");
                conversion.apply(before.read(all.clone()), &mut sound.write(all.clone()));
                gain = Some(self.gain(world, *own, *lag, 0, step));
                let may_begin = matches!(layer.entrance, Entrance::Begins | Entrance::PassesOn);
                if let Some(begin) = begin.filter(|_| may_begin) {
                    whole_from = self.silent_from(from, output, *delay, begin, step);
                }
            }
            let passes_on = layer.entrance == Entrance::PassesOn;
            let is_attack = whole_from.is_some() && whole_from == begin && !passes_on;
            let rise = rising;
            if matches!(layer.way, Way::Nothing) {
                (is_first, rising) = (true, None);
            } else if std::mem::take(&mut is_first) && !is_attack {
                rising = begin;
            }
            for (sum, sound) in sum.iter_mut().zip(sound.read(all).channels()) {
                for (at, (sum, sound)) in sum.iter_mut().zip(sound).enumerate() {
                    let sound = gain.map_or(S::ZERO, |gain| *sound * self.on_line(gain, at));
                    let sample = step * self.step() + at;
                    let share = begin.map_or(S::ONE, |begin| self.share(begin, sample + 1));
                    let is_whole = whole_from.is_some_and(|from| from <= sample);
                    let sound = match rise {
                        Some(begin) if passes_on || !is_whole => {
                            sound * self.share(begin, sample + 1)
                        }
                        _ => sound,
                    };
                    let own = if is_whole { S::ONE } else { share };
                    *sum = world.only_number(*sum * (S::ONE - share) + sound * own);
                }
            }
        }
        sum
    }

    /// The samples of an output in a control step that begins at a sample, for somebody who hears it
    /// later.
    fn sound_before(&self, from: &Player<S>, output: &str, start: usize, delay: usize) -> Sound<S> {
        let steps = (start + self.step()).saturating_sub(delay) / self.step();
        // Those in which it lies, one after the other.
        let given: Vec<_> = (steps.saturating_sub(1)..=steps)
            .map(|step| from.given.get(&step))
            .collect();
        self.fill(layout_at(from, output).channels().len(), |channel, at| {
            let sample = (start + at).checked_sub(delay);
            let given = sample.and_then(|sample| {
                let given = given[sample / self.step() + given.len() - 1 - steps]?;
                Some(given.audio[output][channel][sample % self.step()])
            });
            given.unwrap_or(S::ZERO)
        })
    }

    /// What an output gave at a sample.
    fn sample_of(&self, from: &Player<S>, output: &str, channel: usize, sample: usize) -> S {
        let given = from.given.get(&(sample / self.step()));
        given.map_or(S::ZERO, |given| {
            given.audio[output][channel][sample % self.step()]
        })
    }

    /// The first sample from `begin` on before which somebody who hears an output later has heard nothing
    /// for as long as a control step, if there is one by the end of this one.
    fn silent_from(
        &self,
        from: &Player<S>,
        output: &str,
        delay: usize,
        begin: usize,
        step: usize,
    ) -> Option<usize> {
        let channels = layout_at(from, output).channels().len();
        let is_heard = |sample: usize| {
            let sample = sample.checked_sub(delay);
            sample.is_some_and(|sample| {
                (0..channels)
                    .any(|channel| is_audible(self.sample_of(from, output, channel, sample)))
            })
        };
        let first = begin.saturating_sub(self.step());
        let mut silent = first;
        for sample in first..(step + 1) * self.step() {
            // Before the first sample of all there was nothing.
            if sample >= begin && (silent == first || sample - silent >= self.step()) {
                return Some(sample);
            }
            if is_heard(sample) {
                silent = sample + 1;
            }
        }
        None
    }

    /// What a gain is in a control step for somebody who hears the music later.
    fn gain(
        &self,
        world: &World<S>,
        gain: usize,
        lag: usize,
        since: usize,
        step: usize,
    ) -> Reading<f64> {
        let gain = &world.gains[gain].1;
        if lag == 0 {
            return gain.reading;
        }
        let at = |steps| {
            self.at_the_end(steps, lag, |steps| {
                self.stood(gain, steps.max(since), None).0
            })
        };
        Reading {
            before: at(step),
            now: at(step + 1),
        }
    }

    /// What there is when so many control steps are over, for somebody who hears it later. Between the
    /// ends of two steps it goes in a straight line.
    fn at_the_end<T: Sample>(&self, steps: usize, later: usize, at: impl Fn(usize) -> T) -> T {
        let sample = (steps * self.step()).saturating_sub(later);
        let (steps, more) = (sample / self.step(), sample % self.step());
        if more == 0 {
            at(steps)
        } else {
            self.way(at(steps), at(steps + 1), more - 1)
        }
    }

    /// Where a value stood when so many control steps were over, with CV that acts on it, and its
    /// length in quarter notes. It stood still before it was there.
    fn stood(&self, moving: &Moving, steps: usize, cv: Option<Cv>) -> Stood {
        let steps = steps.max(moving.since);
        let (live, transport) = &*moving.past[steps - moving.since];
        let mut live = live.clone();
        let last = (steps * self.step()).saturating_sub(1) as u64;
        let last = Flicks::from_sample(last, self.session.rate());
        let _ = live.step(last, transport, cv);
        (live.reading().now, live.cycle())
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
            let next = self.behind(world, layer, step);
            let next = next.map_or([S::ZERO; 2], |([a, b], [c, d], _)| {
                [a * S::from_f64(c), b * S::from_f64(d)].map(|value| world.only_number(value))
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

    /// Computes a parameter for a control step, of which the value is there: what it is before the step
    /// and after it, and its length in quarter notes.
    fn steer(
        &self,
        world: &World<S>,
        player: usize,
        name: &str,
        step: usize,
    ) -> (Reading<f64>, Option<QuarterNotes>) {
        let own = &world.players[player];
        let moving = &own.parameters[name];
        let layers = self.heard(world, player, name, 0, step);
        let cv = |layer: &Layer, end: usize| {
            let (values, gain, action) = self.behind(world, layer, step)?;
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
        let parameter = own.description.parameters().get(name).expect("it is there");
        let is_switch = *parameter.kind() == Kind::Switch;
        // These go in equal intervals, where that is possible.
        let is_frequency = match parameter.kind() {
            Kind::Number(number) => number.unit == Unit::Hertz,
            kind => matches!(kind, Kind::Time { .. } | Kind::Rate { .. }),
        };
        let go = |now: f64, next: f64, share: f64| {
            if is_switch {
                next
            } else if is_frequency && now > 0.0 && next > 0.0 {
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
        // One takes the place of the other as far as it has come.
        let go = |now: Stood, next: Stood, begin: Option<usize>| {
            let share = begin.map(|begin| self.share(begin, (step + 1) * self.step()));
            let Some(share) = share.map(Into::<f64>::into) else {
                return next;
            };
            let cycles = now.1.zip(next.1);
            // One that never ends lasts for the largest number.
            let between = |from, to| math::min(go(from, to, share), f64::MAX);
            let cycle = cycles.map(|(from, to)| QuarterNotes(between(from.0, to.0)));
            (
                go(now.0, next.0, share),
                if is_switch { next.1 } else { cycle },
            )
        };
        let mut now = (moving.reading.now, None);
        for (lag, begin) in self.lags(own, step) {
            let at_end = |cv: Option<Cv>| {
                let stood = |steps| self.stood(moving, steps, cv);
                let last = stood(
                    ((step + 1) * self.step())
                        .saturating_sub(lag)
                        .div_ceil(self.step()),
                );
                let value = |steps| if is_switch { last.0 } else { stood(steps).0 };
                let cycle = |steps| stood(steps).1.or(last.1).map_or(0.0, |cycle| cycle.0);
                (
                    self.at_the_end(step + 1, lag, value),
                    last.1
                        .map(|_| QuarterNotes(self.at_the_end(step + 1, lag, cycle))),
                )
            };
            let mut next = at_end(None);
            for (layer, begin) in &layers {
                next = go(next, at_end(cv(layer, 1)), *begin);
            }
            now = go(now, next, begin);
        }
        (Reading { before, now: now.0 }, now.1)
    }

    /// The values of a CV signal behind the gain of an edge, in a control step.
    fn behind(
        &self,
        world: &World<S>,
        layer: &Layer,
        step: usize,
    ) -> Option<(Ends<S>, Ends<f64>, CvAction)> {
        let Way::From {
            player,
            output,
            gain,
            action,
            delay,
            lag,
        } = &layer.way
        else {
            return None;
        };
        let from = &world.players[*player];
        let values = if *delay == 0 {
            from.given[&step].cv[output.as_str()]
        } else {
            let at = |steps: usize| cv_at(from, output, steps.max(layer.since));
            [step, step + 1].map(|steps| self.at_the_end(steps, *delay, at))
        };
        let gain = self.gain(world, *gain, *lag, layer.since, step);
        Some((values, [gain.before, gain.now], *action))
    }

    // Nodes.

    /// Computes a node, after all that it hears.
    fn give(&self, world: &mut World<S>, player: usize, step: usize) {
        if world.players[player].given.contains_key(&step) {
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
        let transport = self.present(world);
        for name in names {
            let own = |world: &mut World<S>, act: &dyn Fn(&mut Moving)| {
                let own = world.players[player].parameters.get_mut(&name);
                act(own.expect("it is there"));
            };
            own(world, &|own| own.keep(transport));
            let (reading, cycle) = self.steer(world, player, &name, step);
            own(world, &|own| {
                let _ = own.live.step(self.end(step), &transport, None);
                own.reading = reading;
                own.last_cycle = std::mem::replace(&mut own.cycle, cycle);
            });
        }
        let mut voices = std::mem::replace(&mut world.players[player].voices, Voices::new());
        let mut level = world.players[player].level;
        let mut given = self.node(world, player, step, (&mut voices, &mut level));
        let own = &world.players[player];
        if own.born == step && own.type_name != STORER {
            // CV that a node sets in its first control step has always been there. What a loop delay hears
            // is no such CV: the gain on its way can move in that step.
            given.cv.values_mut().for_each(|ends| ends[0] = ends[1]);
        }
        // What a node keeps for itself is looked at when it gives it.
        for output in own.description.outputs() {
            let name = &*output.name;
            let samples = given.audio.get_mut(name).into_iter().flatten().flatten();
            let values = given.cv.get_mut(name).into_iter().flatten();
            for number in samples.chain(values) {
                *number = world.only_number(*number);
            }
        }
        let own = &mut world.players[player];
        own.voices = voices;
        own.level = level;
        own.given.insert(step, Rc::new(given));
    }

    #[expect(clippy::too_many_lines, reason = "one case for each type")]
    fn node(
        &self,
        world: &World<S>,
        player: usize,
        step: usize,
        (voices, level): (&mut Voices, &mut S),
    ) -> Given<S> {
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
            STORER if stores_cv(own) => {
                let cv = self.cv(world, player, "cv", 0, step);
                given.cv.insert("cv", cv);
            }
            STORER => {
                let sound = self.sound(world, player, "in", 0, step);
                given.audio.insert("in", sound);
            }
            loop_delay::NAME => {
                given
                    .audio
                    .insert("out", self.held_sound(world, player, step));
            }
            loop_delay::CV_NAME => {
                let before = last_cv(own, step);
                let now = self.held_cv(world, player, step, before);
                given.cv.insert("cv out", [before, now]);
            }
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
            "leveler" => {
                let input = self.sound(world, player, "in", 0, step);
                let mut gains = Vec::new();
                for at in 0..self.step() {
                    let sizes = input.iter().map(|channel| channel[at].abs());
                    gains.push(simple::next_gain(level, sizes.fold(S::ZERO, math::max)));
                }
                *level = simple::left_over(*level);
                let sound = self.fill(input.len(), |channel, at| input[channel][at] * gains[at]);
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
                let beats = self.fill(1, |_, at| self.beat(world, own, first + at));
                given.audio.insert("out", beats);
            }
            "to audio" => {
                let [from, to] = self.cv(world, player, "cv", 0, step);
                let sound = self.fill(1, |_, at| self.way(from, to, at));
                given.audio.insert("out", sound);
            }
            "wave" => {
                let (depth, height) = (parameter("depth").now, parameter("height").now);
                let before = last_cv(own, step);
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
                let last = first + self.step() - 1;
                let before = last_cv(own, step);
                let rate = &own.parameters["rate"];
                let pace = S::from_f64(simple::pace(rate.cycle));
                given.audio.insert("pace", self.fill(1, |_, _| pace));
                let now = match rate.cycle {
                    // One that moves would run through many cycles.
                    Some(cycle) if rate.last_cycle.is_none_or(|last| last == cycle) => {
                        let music = self.music(world, own, last);
                        simple::phase(music.transport, music.sample as u64, cycle)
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
                given.cv.insert("cv out", [last_cv(own, step), sum]);
            }
            "follower" => {
                let input = self.sound(world, player, "in", 0, step);
                let mut sum = S::ZERO;
                input[0].iter().for_each(|sample| sum += *sample);
                given.cv.insert("cv out", [last_cv(own, step), sum]);
            }
            "harmony" => {
                let notes = self.notes(world, player, step);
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
            "behind" => {
                let by = own.description.latency();
                let input = self.sound(world, player, "in", 0, step);
                let sound = self.fill(1, |_, at| match (first + at).checked_sub(by) {
                    None => S::ZERO,
                    Some(sample) if sample >= first => input[0][sample - first],
                    Some(sample) => self.sample_of(own, "heard", 0, sample),
                });
                given.audio.extend([("out", sound), ("heard", input)]);
            }
            "late" => {
                let by = own.description.latency();
                let input = self.sound(world, player, "in", 0, step);
                let level = parameter("level");
                let louder = self.fill(1, |_, at| self.on_line(level, at) * input[0][at]);
                let mut value = self.cv(world, player, "cv", 0, step);
                if step == own.born {
                    // What there is at the end of its first control step has always been there.
                    value[0] = value[1];
                }
                let notes = self.notes(world, player, step);
                // It is as if somebody heard this later.
                let now = |sample: usize| sample >= first;
                let sound = self.fill(1, |_, at| match (first + at).checked_sub(by) {
                    None => S::ZERO,
                    Some(sample) if now(sample) => louder[0][sample - first],
                    Some(sample) => self.sample_of(own, "louder", 0, sample),
                });
                // The last sample of the step, so many samples before.
                let last = (first + self.step() - 1).saturating_sub(by);
                let given_in = own.given.get(&(last / self.step()));
                let [from, to] = match given_in.map(|given| given.cv["value"]) {
                    Some(then) => then,
                    None if last >= first => value,
                    None => {
                        [own.given
                            .values()
                            .next()
                            .map_or(value[0], |given| given.cv["value"][0]);
                            2]
                    }
                };
                let later = self.way(from, to, last % self.step());
                let events = own.given.values().flat_map(|given| &given.notes["heard"]);
                let events = events.chain(&notes).filter_map(|event| {
                    let event = event.later(by as u64, self.session.rate());
                    let step = first as u64..(first + self.step()) as u64;
                    step.contains(&event.sample).then_some(event)
                });
                given.notes.insert("notes out", events.collect());
                given.notes.insert("heard", notes);
                given.cv.insert("cv out", [last_cv(own, step), later]);
                given.cv.insert("value", value);
                given.audio.extend([("out", sound), ("louder", louder)]);
            }
            other => panic!("nobody knows what {other} does"),
        }
        given
    }

    /// What a loop delay gives: the sum of what all have heard that store for it, each so many samples
    /// before.
    fn held_sound(&self, world: &World<S>, player: usize, step: usize) -> Sound<S> {
        let layout = layout_at(&world.players[player], "out");
        let mut sum = self.fill(layout.channels().len(), |_, _| S::ZERO);
        let mut counts = vec![vec![0; self.step()]; sum.len()];
        for (storer, samples) in stored_for(world, player) {
            let own = &world.players[storer];
            for (channel, sum) in sum.iter_mut().enumerate() {
                for (at, sum) in sum.iter_mut().enumerate() {
                    let Some(sample) = (step * self.step() + at).checked_sub(samples) else {
                        continue;
                    };
                    let from = sample / self.step();
                    let known = if from == step {
                        world.stored.get(&storer)
                    } else {
                        own.given.get(&from)
                    };
                    if let Some(given) = known {
                        let stored = given.audio["in"][channel][sample % self.step()];
                        // The smallest numbers would go around for ever.
                        let is_there = stored.abs() >= S::from_f64(f32::MIN_POSITIVE.into());
                        let stored = if is_there { stored } else { S::ZERO };
                        *sum += stored;
                        counts[channel][at] += usize::from(stored != S::ZERO);
                    }
                }
            }
        }
        if counts.iter().flatten().any(|count| *count > 2) {
            world.is_rounded.set(true);
        }
        sum
    }

    /// The same for CV at the end of a control step. What is stored later takes the place of what was
    /// stored before, and where there is nothing, it stays as it was.
    fn held_cv(&self, world: &World<S>, player: usize, step: usize, before: S) -> S {
        let (mut value, mut all) = (before, Vec::new());
        for (storer, samples) in stored_for(world, player) {
            let own = &world.players[storer];
            let Some(sample) = ((step + 1) * self.step() - 1).checked_sub(samples) else {
                continue;
            };
            let Some(given) = own.given.get(&(sample / self.step())) else {
                continue;
            };
            let clock = own.clocks.last().expect("there is always one");
            let share = self.share(clock.begin, sample + 1);
            let is_gone = own
                .leaves
                .is_some_and(|[gone, _]| gone + self.fade() <= sample);
            if share == S::ZERO || is_gone {
                continue;
            }
            let [from, to] = given.cv["cv"];
            let next = self.way(from, to, sample % self.step());
            let (from, to): (f64, f64) = (value.into(), next.into());
            let [kept, added] = [1.0 - share.into(), to * share.into()];
            all.push((sample / self.step(), storer, kept, added));
            value = if share == S::ONE {
                next
            } else {
                S::from_f64(from + (to - from) * share.into())
            };
        }
        if all.len() <= self.session.cv_loop_edits() {
            return value;
        }
        world.is_rounded.set(true);
        S::from_f64(self.crowded(all, before.into()))
    }

    /// What comes of more values than the core has room for, each with the control step in which it was stored, who
    /// stored it, what it keeps of a value before it, and what it adds. The two oldest that are there become one, so a
    /// value from between them that is stored later comes before both.
    fn crowded(&self, mut all: Vec<(usize, usize, f64, f64)>, before: f64) -> f64 {
        all.sort_by_key(|(step, storer, ..)| (*step, *storer));
        let mut there = BTreeMap::new();
        for (_, storer, kept, added) in all {
            there.insert(storer, (kept, added));
            if there.len() > self.session.cv_loop_edits() {
                let (_, (first_kept, first_added)) = there.pop_first().expect("there are two");
                let mut second = there.first_entry().expect("there is another one");
                let (kept, added) = *second.get();
                second.insert((first_kept * kept, first_added * kept + added));
            }
        }
        let all = there.values();
        all.fold(before, |value, (kept, added)| value * kept + added)
    }

    fn tone(&self, world: &World<S>, player: usize, step: usize, voices: &mut Voices) -> Sound<S> {
        let notes = self.notes(world, player, step);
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
    fn beat(&self, world: &World<S>, own: &Player<S>, at: usize) -> S {
        let music = self.music(world, own, at);
        let sample = music.sample as u64;
        let mut sound = S::from_f64(simple::place(music.transport, sample));
        if own.leaves.is_some_and(|[gone, _]| at >= gone) || music.stands {
            return sound;
        }
        // Where the music was one sample before, and has gone on since then.
        let place = |music: &Music, more: usize| -> Position {
            let sample = (music.sample + if music.stands { 0 } else { more }) as u64;
            music
                .transport
                .position(Flicks::from_sample(sample, self.session.rate()))
        };
        let changes = own.clocks.iter().any(|clock| clock.begin == at) && at > 0;
        let jumps = changes && place(&self.music(world, own, at - 1), 1) != place(&music, 0);
        if jumps || self.jumps(world, music.sample) {
            sound += S::ONE;
        }
        for _ in music.transport.beats(sample..sample + 1) {
            sound += S::ONE;
        }
        sound
    }

    /// Whether the music jumps at a sample.
    fn jumps(&self, world: &World<S>, sample: usize) -> bool {
        let (mut present, mut jumps) = (self.transport, false);
        for (at, transport) in &world.transports {
            let time = transport.since();
            jumps |= *at == sample as u64 && present.position(time) != transport.position(time);
            present = *transport;
        }
        jumps
    }

    /// The music as a node hears it at a sample. If the node has gone, the music has stood still for it
    /// since then.
    fn music(&self, world: &World<S>, own: &Player<S>, at: usize) -> Music {
        // What counts in its first step alone says nothing about where the music has come to after that.
        let first = own.first_clock.as_ref();
        let first = first.filter(|_| at / self.step() == own.born);
        match own.leaves {
            Some([gone, _]) if at >= gone => {
                let mut music = self.music_before(world, own, first, gone - 1);
                music.sample += usize::from(!music.stands);
                music
            }
            _ => self.music_before(world, own, first, at),
        }
    }

    /// The same as long as the node is there: the music as it was so many samples before, in its first
    /// step by the clock that counts there.
    fn music_before(
        &self,
        world: &World<S>,
        own: &Player<S>,
        first: Option<&Clock>,
        at: usize,
    ) -> Music {
        let begun = own.clocks.iter().rev().find(|clock| clock.begin <= at);
        let clock = first.or(begun).or(own.clocks.first());
        let clock = clock.expect("there is always one");
        let stands_from = clock.stands_from.filter(|_| at < clock.begin);
        let sample = stands_from.unwrap_or(at).checked_sub(clock.lag);
        let mut known = world.transports.iter().rev();
        let last = known.find(|(from, _)| sample.is_some_and(|sample| *from <= sample as u64));
        Music {
            transport: last.map_or(self.transport, |(_, transport)| *transport),
            sample: sample.unwrap_or(0),
            stands: stands_from.is_some() || sample.is_none(),
        }
    }

    // Notes.

    /// All that a node hears of notes in a control step, in its order.
    fn notes(&self, world: &World<S>, player: usize, step: usize) -> Vec<NoteEvent> {
        let own = &world.players[player];
        let mut heard = Vec::new();
        // What was sent to it hears the music as late as the node does. The first of these has
        // nothing before it.
        let clocks = own.clocks.iter();
        let clocks = clocks.filter(|clock| clock.edit.0 < (step + 1) * self.step());
        let clocks = clocks.enumerate();
        let clocks = clocks.map(|(at, clock)| (if at == 0 { 0 } else { clock.begin }, clock.lag));
        let ways = until_the_next(&clocks.collect::<Vec<_>>());
        for event in &own.events {
            let arrival = arrival(event, &ways);
            heard.extend(arrival.map(|(_, sample)| (sample, *event)));
        }
        for name in ["notes", "quiet notes"] {
            for ((_, number), layers) in own.links.iter().filter(|((input, _), _)| input == name) {
                let origin = note_origin(name, *number);
                let events = self.notes_through(world, layers, step);
                heard.extend(events.into_iter().map(|(sample, mut event)| {
                    event.origin = origin;
                    (sample, event)
                }));
            }
        }
        // An edit that takes the node away lets it hear nothing from then on.
        let leaves = own.leaves.map_or(usize::MAX, |[gone, _]| gone);
        let start = step * self.step();
        let samples = start..(start + self.step()).min(leaves);
        heard.retain(|(sample, _)| samples.contains(sample));
        let mut heard: Vec<_> = heard
            .into_iter()
            .map(|(sample, mut event)| {
                event.sample = sample as u64;
                event
            })
            .collect();
        heard.sort_by_key(|event| event.sample);
        // At the same sample, ends come first with which an origin begins. All else stays in this order.
        let is_end = |event: &NoteEvent| matches!(event.action, NoteAction::AllEnd);
        let is_after_ends = |(at, event): (usize, &NoteEvent)| {
            let place = |event: &NoteEvent| (event.sample, event.origin);
            let mut same = heard[..at]
                .iter()
                .filter(|other| place(other) == place(event));
            !is_end(event) || same.any(|other| !is_end(other))
        };
        let keys: Vec<_> = heard.iter().enumerate().map(is_after_ends).collect();
        let mut heard: Vec<_> = keys.into_iter().zip(heard).collect();
        heard.sort_by_key(|(is_after_ends, event)| (event.sample, *is_after_ends));
        heard.into_iter().map(|(_, event)| event).collect()
    }

    /// Everything that comes through edges for notes that take the place of each other, with the sample
    /// at which it arrives.
    fn notes_through(
        &self,
        world: &World<S>,
        layers: &[Layer],
        step: usize,
    ) -> Vec<(usize, NoteEvent)> {
        // Those of an edit are known from the control step on in which it applies.
        let known = layers
            .iter()
            .filter(|layer| layer.edit.0 < (step + 1) * self.step());
        let known: Vec<_> = known.collect();
        let begins = known
            .iter()
            .enumerate()
            .map(|(at, layer)| (layer.begin, at));
        let sounding = until_the_next(&begins.collect::<Vec<_>>());
        let is_same = |a: usize, b: usize| known[a].way.is_same_edge(&known[b].way);
        let is_edge = |at: usize| known[at].way != Way::Nothing;

        let mut heard = Vec::new();
        for (place, &(begin, end, at)) in sounding.iter().enumerate() {
            // The notes end that were given before, unless the same edge goes on.
            let before = place.checked_sub(1).map(|before| sounding[before].2);
            if before.is_some_and(|before| is_edge(before) && !is_same(before, at)) {
                let end = NoteEvent::new(begin as u64, NoteAction::AllEnd);
                heard.push((begin, end));
            }

            let Way::From {
                player,
                output,
                gain,
                lag,
                ..
            } = &known[at].way
            else {
                continue;
            };
            // The same edge with all its delays.
            let ways = sounding.iter().filter(|(.., other)| is_same(at, *other));
            let ways = ways.map(|(begin, end, at)| (*begin, *end, known[*at].way.delay()));
            let ways: Vec<_> = ways.collect();
            let gain = self.gain(world, *gain, *lag, 0, step).now;
            let given = world.players[*player].given.values();
            for event in given.flat_map(|given| &given.notes[output.as_str()]) {
                let arrival = arrival(event, &ways).filter(|(way, _)| ways[*way].1 == end);
                let mut event = *event;
                if let NoteAction::Start { velocity, .. } = &mut event.action {
                    *velocity = velocity.scaled(gain);
                }
                heard.extend(arrival.map(|(_, sample)| (sample, event)));
            }
        }
        heard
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
    fn way<T: Sample>(&self, from: T, to: T, at: usize) -> T {
        let count =
            |number: usize| T::from_f64(u32::try_from(number).expect("within a step").into());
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
    fn new(live: LiveValue, transport: Transport, since: usize) -> Self {
        Self {
            past: vec![Rc::new((live.clone(), transport))],
            since,
            first: live.clone(),
            reading: live.reading(),
            cycle: None,
            last_cycle: None,
            goes_on: false,
            live,
            ends: BTreeSet::new(),
            reached: Vec::new(),
        }
    }

    /// Lets an edit move it, unless something has that was sent later and not for an earlier time.
    fn move_with(&mut self, edit: &Entered, value: CheckedValue) {
        let mut reached = self.reached.iter();
        if reached.any(|(order, sample)| *order > edit.order && *sample >= edit.planned) {
            return;
        }
        let _ = self.live.set(value);
        self.ends.clear();
    }

    /// Keeps the value of a control step, once everything has reached it.
    fn keep(&mut self, transport: Transport) {
        self.past.push(Rc::new((self.live.clone(), transport)));
    }

    /// Lets these withdrawals end its curve. One that waited for its edit can have been withdrawn
    /// before it began.
    fn end_with(&mut self, ends: BTreeSet<usize>, stops: &BTreeMap<usize, Flicks>) {
        for time in ends.iter().filter_map(|order| stops.get(order)) {
            let _ = self.live.stop(*time);
        }
        self.ends = ends;
    }
}

impl<S> Player<S> {
    /// Whether nobody can hear it any more in the control step that begins at a sample.
    fn is_over(&self, start: usize) -> bool {
        self.leaves.is_some_and(|[_, over]| over <= start)
    }
}

/// A node to which an edit gives layouts is another one only if these are not those that it had.
fn relay(
    edit: &Edit,
    [before, after]: [&Graph; 2],
    named: &BTreeSet<NodeId>,
    renewed: &mut BTreeSet<NodeId>,
) {
    for change in &edit.changes {
        let Change::ChangeLayouts { id, .. } = change else {
            continue;
        };
        let known = before.nodes.get(id);
        if known.is_some_and(|known| known.layouts != after.nodes[id].layouts) {
            renewed.insert(*id);
        } else if !named.contains(id) {
            renewed.remove(id);
        }
    }
}

/// What an edit moves that has just been entered: parameters by their players and names, and gains.
fn moved<S: Sample>(world: &World<S>, edit: &Edit) -> (MovedValues, MovedGains) {
    let begins = Touched::by(edit);
    let (mut values, mut gains) = (Vec::new(), Vec::new());
    for change in &edit.changes {
        match change {
            Change::ChangeValue { id, name, .. } if !begins.replaced.contains(id) => {
                let player = world.latest.nodes[id];
                let parameters = world.players[player].description.parameters();
                let all = parameters.complete(&world.graph.nodes[id].values);
                let all = all.expect("the edit was accepted");
                if let Some(value) = all.by_name(name, 0) {
                    let value = parameters.check(name, 0, value).expect("it is complete");
                    values.push((player, name.clone(), value));
                }
            }
            Change::ChangeGain { id, .. } if !begins.edges.contains(id) => {
                let gain = world.latest.edges[id];
                let value = &world.graph.edges[id].gain;
                let value = describe_gain(world.gains[gain].0).check("gain", 0, value);
                gains.push((gain, value.expect("the edit was accepted")));
            }
            _ => {}
        }
    }
    (values, gains)
}

/// Lets the values of a node go on in the next one.
fn hand_over<S>(before: &Player<S>, player: &mut Player<S>) {
    for (name, moving) in &mut player.parameters {
        if let Some(old) = before.parameters.get(name) {
            moving.reading = old.reading;
            // From this one it can go on in yet another one before anything runs.
            moving.live = old.live.clone();
            // Who hears it later hears first what there was at the end of the last control step. Something
            // that changes at the moment of the edit comes after that.
            moving.past = old.past.last().cloned().into_iter().collect();
            // CV that fades can be rounded beyond the end of a range, but no node begins there.
            let own = player.description.parameters().get(name);
            let mut numbers = own.expect("it is there").kind().numbers();
            if let Some(range) = numbers.next() {
                moving.reading.now = math::clamp(moving.reading.now, range.low, range.high);
            }
            moving.goes_on = true;
        }
    }
}

/// What an input carries. `None` for a parameter.
fn signal_at<S>(player: &Player<S>, name: &str) -> Option<Signal> {
    let mut inputs = player.description.inputs();
    inputs
        .find(|input| input.name == name)
        .map(|input| input.signal)
}

fn change<S: Sample>(world: &mut World<S>, changed: Changed, before: &Before) {
    let (now, edits) = (before.moment.sample, world.edits.len());
    let player = &mut world.players[changed.player];
    let layers = player.links.entry(changed.place.clone()).or_default();
    let layer = |way, after, entrance| Layer {
        way,
        edit: (now, edits),
        begin: now + after,
        entrance,
        since: if entrance == Entrance::WasThere {
            before.moment.born
        } else {
            0
        },
    };
    // If its reader comes at the same time with another edit, this is as if it came with it.
    let was_there = layers
        .last()
        .is_some_and(|last| last.edit.0 == now && last.entrance == Entrance::WasThere);
    let entrance = if was_there {
        Entrance::WasThere
    } else {
        changed.entrance
    };
    layers.push(layer(changed.way, changed.after, entrance));
}

/// Gives each node its layouts, and notes for which of them these are others than before. The core has
/// told the graph already, but this finds the same without it.
fn give_layouts(
    graph: &mut Graph,
    descriptions: &BTreeMap<NodeId, NodeDescription>,
    before: impl Fn(&NodeId) -> Option<NodeLayouts>,
    renewed: &mut BTreeSet<NodeId>,
) -> BTreeMap<NodeId, NodeLayouts> {
    let nodes = graph.nodes.iter_mut();
    let told: Vec<_> = nodes
        .map(|(id, spec)| std::mem::replace(&mut spec.layouts, before(id)))
        .collect();
    let layouts = layouts_of(graph, descriptions).expect("the graph makes sense");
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
    layouts
}

fn new_player<S: Sample>(
    id: NodeId,
    spec: &NodeSpec,
    (description, layouts): (NodeDescription, NodeLayouts),
    (moment, edits, transport, begin): (Moment, usize, Transport, Flicks),
) -> Player<S> {
    let own = description.parameters();
    let values = own.complete(&spec.values).expect("the graph makes sense");
    let parameters = own.iter().map(|parameter| {
        let name = parameter.name();
        let first = values.by_name(name, 0).expect("it is complete");
        let first = own.check(name, 0, first).expect("it fits");
        let live = LiveValue::new(parameter, first, begin, &transport);
        (name.to_owned(), Moving::new(live, transport, moment.born))
    });
    Player {
        id,
        type_name: spec.type_name.clone(),
        parameters: parameters.collect(),
        voices: Voices::new(),
        events: Vec::new(),
        links: BTreeMap::new(),
        born: moment.born,
        comes: (moment.sample, edits),
        transport,
        leaves: None,
        level: S::ZERO,
        lag: 0,
        clocks: Vec::new(),
        first_clock: None,
        given: BTreeMap::new(),
        stores: None,
        description,
        layouts,
    }
}

/// To which others each one leads.
fn tree<T: Ord>(pairs: impl Iterator<Item = (T, T)>) -> BTreeMap<T, BTreeSet<T>> {
    let mut leads: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (from, to) in pairs {
        leads.entry(from).or_default().insert(to);
    }
    leads
}

/// The graph after an edit, and what follows from it.
struct Next<'a> {
    descriptions: &'a BTreeMap<NodeId, NodeDescription>,
    layouts: &'a BTreeMap<NodeId, NodeLayouts>,
    split: &'a Graph,
    lined_up: &'a LinedUp,
}

impl Next<'_> {
    /// The players that go on, out of those under each id.
    fn staying<S>(
        &self,
        world: &World<S>,
        old: &BTreeMap<NodeId, usize>,
        touched: &Touched,
    ) -> BTreeMap<NodeId, usize> {
        let stays = |id: &NodeId| {
            let (player, spec) = (*old.get(id)?, &self.split.nodes[id]);
            let (own, description) = (&world.players[player], &self.descriptions[id]);
            let is_touched = touched.replaced.contains(id) || touched.renewed.contains(id);
            let stays = if is_loop_delay(spec) {
                // What it holds is only lost with it.
                let begins_anew = touched.replaced.contains(id) || touched.cleared.contains(id);
                !begins_anew && own.description == *description && own.layouts == self.layouts[id]
            } else {
                let is_end = [source::NAME, sink::NAME].contains(&spec.type_name.as_str());
                let is_same = own.type_name == spec.type_name && own.description == *description;
                !is_touched || is_end && is_same
            };
            stays.then_some(player)
        };
        let ids = self.split.nodes.iter();
        let ids = ids.filter(|(_, spec)| spec.type_name != STORER);
        let mut staying: BTreeMap<_, _> =
            ids.filter_map(|(id, _)| Some((*id, stays(id)?))).collect();
        for (id, samples) in &self.lined_up.held {
            let own = old.get(&twin(*id)).filter(|player| {
                let own = &world.players[**player];
                let stores = staying.get(id).map(|giver| (*giver, *samples));
                stores.is_some()
                    && own.stores == stores
                    && own.lag == self.lined_up.lags[&twin(*id)]
            });
            if let Some(player) = own {
                staying.insert(twin(*id), *player);
            }
        }
        staying
    }
}

/// The id in the graph of a node, or of the loop delay for which it stores.
fn whole_of(id: NodeId, spec: &NodeSpec) -> NodeId {
    if spec.type_name == STORER {
        twin(id)
    } else {
        id
    }
}

/// How much later each node hears the music, and for how long each loop delay holds everything.
struct LinedUp {
    lags: BTreeMap<NodeId, usize>,
    held: BTreeMap<NodeId, usize>,
}

fn is_loop_delay(spec: &NodeSpec) -> bool {
    [loop_delay::NAME, loop_delay::CV_NAME].contains(&spec.type_name.as_str())
}

/// The kind of a node through which nothing goes. `None` for an effect, as what comes into that goes out of it. A source
/// and a sink have one side only, and what one half of a loop delay stores comes out of the other one.
fn kind_without_a_way_through(type_name: &str) -> Option<&str> {
    match type_name {
        loop_delay::CV_NAME => Some(loop_delay::NAME),
        source::NAME | sink::NAME | loop_delay::NAME | STORER => Some(type_name),
        _ => None,
    }
}

/// How many samples a loop delay lasts.
fn length_of(spec: &NodeSpec) -> usize {
    let length = spec.settings.by_name(loop_delay::LENGTH.name(), 0);
    match length {
        Some(Value::Whole(length)) => usize::try_from(*length).expect("a short time"),
        other => panic!("{other:?} is no length"),
    }
}

/// The id of the node that stores for a loop delay, and that of the loop delay for this one.
fn twin(id: NodeId) -> NodeId {
    NodeId::new(id.get() ^ (1 << 63))
}

/// The same graph without groups. What a name of one leads to is addressed directly.
pub(crate) fn without_groups(graph: &Graph) -> Graph {
    let groups = graph.all_groups();
    let lead = |end: &mut End, names: fn(&Group) -> &BTreeMap<String, End>| {
        while let Owner::Group(id) = end.of {
            *end = names(groups[&id])[&end.name].clone();
        }
    };
    let edges = graph.all_edges().into_iter().map(|(id, edge)| {
        let mut edge = edge.clone();
        lead(&mut edge.from, |group| &group.outputs);
        match &mut edge.to {
            Target::Input { end, .. } => lead(end, |group| &group.inputs),
            Target::Parameter { end, .. } => lead(end, |group| &group.parameters),
        }
        (id, edge)
    });
    let nodes = graph.all_nodes().into_iter();
    Graph {
        nodes: nodes.map(|(id, node)| (id, node.clone())).collect(),
        edges: edges.collect(),
        ..Graph::default()
    }
}

/// A graph in which each loop delay is two nodes. What leads to it leads to the one that stores.
fn split(graph: &Graph) -> Graph {
    let mut split = graph.clone();
    for (id, spec) in graph.nodes.iter().filter(|(_, spec)| is_loop_delay(spec)) {
        let mut storer = spec.clone();
        STORER.clone_into(&mut storer.type_name);
        let before = split.nodes.insert(twin(*id), storer);
        assert!(before.is_none(), "two nodes with nearly the same id");
        for edge in split.edges.values_mut() {
            if let Target::Input { end, .. } = &mut edge.to {
                if end.of == Owner::Node(*id) {
                    end.of = Owner::Node(twin(*id));
                }
            }
        }
    }
    split
}

/// Those that store for a loop delay, the oldest first, and how much later it gives that.
fn stored_for<S>(world: &World<S>, giver: usize) -> impl Iterator<Item = (usize, usize)> {
    let players = world.players.iter().enumerate();
    players.filter_map(move |(player, own)| {
        let (to, samples) = own.stores?;
        (to == giver).then_some((player, samples))
    })
}

/// Whether it stores CV for a loop delay.
fn stores_cv<S>(own: &Player<S>) -> bool {
    own.type_name == STORER && signal_at(own, "in").is_none()
}

/// Whether a player is there before an edit: one that still sounds at the beginning of a control step.
/// Without one, only the graph counts, whose players are given.
fn is_there<S>(
    graph: &BTreeMap<NodeId, usize>,
    start: Option<usize>,
    player: usize,
    own: &Player<S>,
) -> bool {
    match start {
        Some(start) => !own.is_over(start),
        None => graph.values().any(|there| *there == player),
    }
}

fn needs_whole_steps<S>(own: &Player<S>) -> bool {
    own.type_name != STORER && own.description.needs_whole_steps()
}

/// Which of some nodes lead into each other.
struct Loops<T> {
    reached: BTreeMap<T, BTreeSet<T>>,
}

impl<T: Ord + Copy> Loops<T> {
    fn new(leads: &BTreeMap<T, BTreeSet<T>>, nodes: impl Iterator<Item = T>) -> Self {
        Self {
            reached: nodes.map(|node| (node, reached(leads, node))).collect(),
        }
    }

    fn reaches(&self, from: &T, to: &T) -> bool {
        let reached = self.reached.get(from);
        reached.is_some_and(|reached| reached.contains(to))
    }

    fn is_on_one(&self, node: &T) -> bool {
        self.reaches(node, node)
    }

    fn is_same(&self, a: &T, b: &T) -> bool {
        self.reaches(a, b) && self.reaches(b, a)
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

/// Whether a new node hears sound that was there before, also through other new nodes.
fn passes_on<S: Sample>(world: &World<S>, id: NodeId, fresh: &BTreeSet<NodeId>) -> bool {
    let was_there =
        |id: &NodeId| !fresh.contains(id) || world.split.nodes[id].type_name == source::NAME;
    // Everything new that is heard there, from it back to where it comes from.
    let (mut heard, mut next) = (BTreeSet::from([id]), vec![id]);
    while let Some(id) = next.pop() {
        let own = &world.players[world.latest.nodes[&id]];
        let edges = world.split.edges.values().filter(|edge| {
            let Target::Input { end, .. } = &edge.to else {
                return false;
            };
            let mut inputs = own.description.inputs();
            end.of == Owner::Node(id)
                && inputs.any(|input| {
                    input.name == end.name && input.signal == Signal::Audio && !input.listens
                })
        });
        let mut from: Vec<_> = edges.map(|edge| node_of(edge.from.of)).collect();
        if is_loop_delay(&world.split.nodes[&id]) {
            from.push(twin(id));
        }
        if from.iter().any(was_there) {
            return true;
        }
        next.extend(from.into_iter().filter(|from| heard.insert(*from)));
    }
    false
}

/// What leads elsewhere at a node, compared with the edges of the graph.
fn changes_at<S: Sample>(
    world: &World<S>,
    id: NodeId,
    fresh: &BTreeSet<NodeId>,
    before: &Before,
) -> Vec<Changed> {
    let mut ways = BTreeMap::new();
    for (edge_id, edge) in &world.split.edges {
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
        let giver = &world.players[world.latest.nodes[&from]];
        let lag = world.players[world.latest.nodes[&id]].lag;
        let way = Way::From {
            player: world.latest.nodes[&from],
            output: edge.from.name.clone(),
            gain: world.latest.edges[edge_id],
            action,
            delay: lag - giver.lag - giver.description.latency(),
            lag,
        };
        ways.insert(place, (way, from));
    }
    let player = world.latest.nodes[&id];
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
        // If the node hears the music less late than before, what was taken away ends earlier as well.
        let ends_earlier = way == Way::Nothing
            && !is_fresh
            && own.lag < before.lags[player]
            && present.is_some_and(|layer| layer.begin > before.moment.sample + own.lag);
        if *present.map_or(&Way::Nothing, |layer| &layer.way) == way && !ends_earlier {
            continue;
        }
        let inputs = own
            .description
            .inputs()
            .filter(|input| input.name == place.0);
        let only_listens = inputs.last().is_some_and(|input| input.listens);
        let is_from_new_node = from.is_some_and(|from| {
            fresh.contains(&from) && world.split.nodes[&from].type_name != source::NAME
        });
        let entrance = if is_audio {
            if is_from_new_node && from.is_some_and(|from| passes_on(world, from, fresh)) {
                Entrance::PassesOn
            } else if is_from_new_node {
                Entrance::Begins
            } else if is_fresh && !is_sink && only_listens && from.is_some() {
                Entrance::AtOnce
            } else {
                Entrance::Fades
            }
        } else if is_fresh && !is_sink {
            Entrance::WasThere
        } else {
            Entrance::Fades
        };
        changes.push(Changed {
            player,
            place,
            way,
            after: own.lag,
            entrance,
        });
    }
    changes
}

/// Whether somebody could hear a sample, which is so above -100 dB.
fn is_audible<S: Sample>(sample: S) -> bool {
    math::max(sample, S::ZERO - sample) > S::from_f64(1e-5)
}

/// The value of a CV signal when so many control steps were over. It stood still before its node was
/// there, and does so after it.
fn cv_at<S: Sample>(from: &Player<S>, output: &str, steps: usize) -> S {
    let steps = steps.max(from.born + 1);
    let last = from.given.range(..steps).next_back();
    last.expect("it comes before").1.cv[output][1]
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

fn last_cv<S: Sample>(player: &Player<S>, step: usize) -> S {
    let last = player.given.range(..step).next_back();
    last.map_or(S::ZERO, |(_, last)| last.cv["cv out"][1])
}

/// Things that take the place of each other from their first samples on, each with the first sample of
/// the next one as well. Those are left out that another one takes the place of before they begin.
fn until_the_next<T: Copy>(all: &[(usize, T)]) -> Vec<(usize, usize, T)> {
    let ends = all.iter().enumerate().map(|(at, (begin, one))| {
        let later = all[at + 1..].iter().map(|(begin, _)| *begin);
        (*begin, later.min().unwrap_or(usize::MAX), *one)
    });
    ends.filter(|(begin, end, _)| begin < end).collect()
}

/// By which of some ways an event comes, and at which sample. Each way has a first sample, one at which
/// the next takes its place, and a delay. The event comes by the first one that is still there when it
/// arrives. If that has not begun by then, the event waits for it. Only what comes before the first way
/// of all is lost.
fn arrival(event: &NoteEvent, ways: &[(usize, usize, usize)]) -> Option<(usize, usize)> {
    let sample = usize::try_from(event.sample).expect("a short time");
    let (first, _, delay) = ways.first()?;
    if sample + delay < *first {
        return None;
    }
    let mut ways = ways.iter().enumerate();
    ways.find_map(|(at, (begin, end, delay))| {
        let arrives = sample + delay;
        (arrives < *end).then(|| (at, arrives.max(*begin)))
    })
}

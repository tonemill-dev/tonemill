//! The control side: it checks, makes and frees, and sends to the audio side what is to be heard.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, PoisonError};

use tracing::{debug, info, trace};

use crate::audio::AudioSide;
use crate::chance::Chance;
use crate::condition::{Condition, Conditions, ParameterNumber, Recipient};
use crate::crossing::{Edited, Fitted, Touched, step_of};
use crate::curve::Curve;
use crate::data::DataStore;
use crate::edit::{Chain, Checked, Edit, EditNumber, Refusal, Refusals};
use crate::exchange::{Ingredients, Returned, Transition};
use crate::graph::{EdgeId, Graph, Index, NodeId};
use crate::heard::Heard;
use crate::node::{AnyNode, EndLayouts, NodeDescription, NodeLayouts, Session, Start};
use crate::parameter::{Descriptions, Key, ParameterType, Value, ValueError, Values};
use crate::parts::{Accounts, Emptied, Fade, Part, PartKind, Parts};
use crate::queue::{Address, Back, Content, ControlEnd, Full, Message, Selected, queue};
use crate::registry::{Make, Registry, TypeError};
use crate::schedule::{GAIN, HandSize, describe_gain};
use crate::{Flicks, Meter, NoteAction, Sample, SampleRate, Tempo, Transport};

/// Everything that a core needs before it starts.
///
/// ```
/// use tonemill_core::audio::AudioIo;
/// use tonemill_core::control::Core;
/// use tonemill_core::graph::{Edge, Graph, NodeId, NodeSpec};
/// use tonemill_core::node::Session;
/// use tonemill_core::nodes::{sink, source};
/// use tonemill_core::registry::Registry;
/// use tonemill_core::unit::Ratio;
/// use tonemill_core::{Audio, AudioMut, Flicks, SampleRate};
///
/// /// Brings a sound of 1 and takes what comes out.
/// struct Test(Vec<f32>);
///
/// impl AudioIo<f32> for Test {
///     fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
///         sound.channels_mut().for_each(|channel| channel.fill(1.0));
///         sound.frames()
///     }
///
///     fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
///         self.0.extend(sound.channel(0).into_iter().flatten());
///     }
/// }
///
/// let (source, sink, way) = ("9f3k0c7wz1xqa".parse()?, "4tdr8vh2n6yjm".parse()?, "0m5es7pbg9k3c".parse()?);
/// let mut graph = Graph::default();
/// graph.nodes.insert(source, NodeSpec::new(source::NAME));
/// graph.nodes.insert(sink, NodeSpec::new(sink::NAME));
/// graph.edges.insert(way, Edge::new((source, source::OUT), (sink, sink::IN)));
///
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let core = Core::new(Session::new(rate), Registry::new());
/// let (mut control, mut audio) = core.start(&graph)?;
///
/// // From the third control step on, the sound goes to half its level within one step.
/// control.send_gain(way, Flicks::from_sample(64, rate), Ratio(0.5))?;
/// let mut test = Test(Vec::new());
/// audio.compute(100, &mut test);
/// // Every sink fades in for 10 ms, from the first sample of the source on.
/// audio.compute(500, &mut test);
/// assert_eq!(test.0[0], 0.0);
/// assert_eq!(test.0[512..], [0.5; 88]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Core<S> {
    workshop: Workshop<S>,
    /// The messages for which there is room.
    messages: usize,
    seed: u64,
}

/// What it takes to check a graph and to make its nodes.
#[derive(Debug)]
struct Workshop<S> {
    /// Another one for each core, by which it knows what was prepared for it.
    core: Arc<()>,
    session: Session,
    types: Registry<S>,
    data: DataStore,
}

/// A node that nothing plays yet, and of what it was made.
#[expect(clippy::disallowed_types, reason = "it is never locked")]
struct Made<S> {
    type_name: String,
    settings: Values,
    description: Arc<NodeDescription>,
    layouts: NodeLayouts,
    /// A node is not `Sync`, but an error that holds one has to be, so that `?` works with the usual
    /// types for all errors.
    node: std::sync::Mutex<Box<dyn AnyNode<S>>>,
}

impl<S> Made<S> {
    fn into_node(self) -> Box<dyn AnyNode<S>> {
        let node = self.node.into_inner();
        node.unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: Sample> Workshop<S> {
    /// Checks a graph, and says how to make each of its nodes.
    fn check(&self, graph: &Graph) -> Result<(Checked, Vec<Make<S>>), Refusals> {
        Checked::new(graph, &self.types, &self.session)
    }

    /// Makes those nodes of a graph that are needed, unless there is one that was made of the same.
    fn make(
        &self,
        graph: &Graph,
        checked: &Checked,
        makes: Vec<Make<S>>,
        is_needed: impl Fn(NodeId) -> bool,
        made: &mut BTreeMap<NodeId, Made<S>>,
    ) -> Result<(), Refusals> {
        let index = Index::new(graph);
        let (mut others, mut refusals) = (Vec::new(), Vec::new());
        for ((node, layouts), make) in checked.nodes.iter().zip(&checked.layouts).zip(makes) {
            let (id, spec) = (node.id, index.nodes[&node.id]);
            let Make::Node(author) = make else { continue };
            // Names in a layout are no part of what makes two of them the same, but the inputs and
            // outputs of a node can be called after them.
            let is_made = made.get(&id).is_some_and(|made| {
                made.type_name == spec.type_name
                    && made.settings == spec.settings
                    && made.layouts == *layouts
                    && made.description == node.description
            });
            if is_made || !is_needed(id) {
                continue;
            }
            let ends = EndLayouts::new(&node.description, layouts);
            let start = Start::new(&self.session, ends, &self.data);
            match author.make(&start) {
                Ok(made) => others.push((
                    id,
                    Made {
                        type_name: spec.type_name.clone(),
                        settings: spec.settings.clone(),
                        description: Arc::clone(&node.description),
                        layouts: layouts.clone(),
                        node: made.into(),
                    },
                )),
                Err(error) => {
                    let error = TypeError::Node(error);
                    refusals.push(Refusal::Node { id, error });
                }
            }
        }
        Refusals::unless_empty(refusals)?;
        made.extend(others);
        Ok(())
    }

    /// Makes an edit fit a graph that was checked, and those of its nodes that are not made yet.
    fn fit(
        &self,
        edit: &Edit,
        (base, before): (&Graph, &Checked),
        made: &mut BTreeMap<NodeId, Made<S>>,
    ) -> Result<Fitted, Refusals> {
        let mut graph = edit.applied(base)?;
        let (checked, makes) = self.check(&graph)?;
        edit.check_values_taken_away(base, &checked)?;
        let mut renewed = checked.keep_layouts(&mut graph);
        let given: BTreeSet<_> = edit.given_layouts().collect();
        if !given.is_empty() {
            // The graph has these already, and what counts is whether the node had others.
            let (before, after) = (base.all_nodes(), graph.all_nodes());
            let is_other = |id: &NodeId| {
                let [before, after] = [&before, &after].map(|nodes| nodes.get(id));
                before.map(|node| &node.layouts) != after.map(|node| &node.layouts)
            };
            renewed.retain(|id| !given.contains(id));
            renewed.extend(given.into_iter().filter(is_other));
        }
        let mut touched = Touched::by(edit);
        renewed.retain(|id| !touched.node(*id));
        if !renewed.is_empty() {
            debug!(nodes = ?renewed, "layouts change");
        }
        touched.renew(renewed.iter().copied());
        touched.find_ways_through(before, &checked);
        let mut fitted = Fitted {
            is_fresh: touched.fresh(base, &checked),
            graph: Arc::new(graph),
            checked: Arc::new(checked),
            touched,
            renewed: renewed.into_iter().collect(),
        };
        let between = fitted.between_places(before, &self.session);
        if !between.is_empty() {
            debug!(nodes = ?between, "places change");
            fitted.renew(&between);
        }
        let is_needed = |id| fitted.touched.node(id);
        self.make(&fitted.graph, &fitted.checked, makes, is_needed, made)?;
        Ok(fitted)
    }

    /// Exchanges more nodes than an edit names.
    fn renew(
        &self,
        nodes: &[NodeId],
        fitted: &mut Fitted,
        made: &mut BTreeMap<NodeId, Made<S>>,
    ) -> Result<(), Refusals> {
        let (checked, makes) = self.check(&fitted.graph)?;
        let is_needed = |id| nodes.contains(&id);
        self.make(&fitted.graph, &checked, makes, is_needed, made)?;
        fitted.renew(nodes);
        Ok(())
    }
}

impl<S: Sample> Core<S> {
    /// A core for this session, with these node types.
    #[must_use]
    pub fn new(session: Session, types: Registry<S>) -> Self {
        Self {
            workshop: Workshop {
                core: Arc::default(),
                session,
                types,
                data: DataStore::new(),
            },
            messages: 1024,
            seed: 0,
        }
    }

    /// The same with data that settings can name.
    #[must_use]
    pub fn with_data(mut self, data: DataStore) -> Self {
        self.workshop.data = data;
        self
    }

    /// The data that settings can name.
    pub fn data_mut(&mut self) -> &mut DataStore {
        &mut self.workshop.data
    }

    /// The same with another seed than 0, from which all [chance](crate::chance) in its nodes
    /// follows. With the same seed, a graph with the same ids sounds the same each time.
    #[must_use]
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// The same with room for so many messages that wait, instead of 1,024. A note is among them until
    /// its node hears it, which is later behind [latency](ControlSide::latency_of), or goes, and a curve
    /// until it is over. An edit is until its fades are over and nobody hears any more, by latency, what was
    /// before it. One that changes how much memory a [loop delay](crate::nodes::loop_delay) takes is
    /// until everything has come out that was in there. Edits take three quarters of the room at most, so
    /// that messages find some.
    #[must_use]
    pub fn with_queue_size(mut self, messages: usize) -> Self {
        self.messages = messages;
        self
    }

    /// Starts with a graph at the start of the clock. The music stands still at position 0, at 120
    /// beats a minute in 4/4, until another transport is sent.
    ///
    /// Everything runs from the first control step on, and a source is heard from the second one on.
    /// The sinks fade in within 10 ms, so a note at the very beginning is heard under that fade. What a
    /// node with latency gives before any music has reached it fades in there as well. Nothing else
    /// does: an instrument that hums without a note begins hard, which an echo behind it repeats after
    /// the fade. An edit that adds it lets it fade in.
    ///
    /// # Errors
    ///
    /// If the graph does not make sense, with all reasons, or if a node cannot be made. The error
    /// gives the core back.
    #[expect(
        clippy::result_large_err,
        reason = "it moves a core once, and in a box the application would have to take it out"
    )]
    pub fn start(self, graph: &Graph) -> Result<(ControlSide<S>, AudioSide<S>), StartError<S>> {
        let (mut graph, mut made) = (graph.clone(), BTreeMap::new());
        let checked = self.workshop.check(&graph).and_then(|(checked, makes)| {
            checked.keep_layouts(&mut graph);
            let made = &mut made;
            self.workshop
                .make(&graph, &checked, makes, |_| true, made)?;
            Ok(checked)
        });
        let checked = match checked {
            Ok(checked) => checked,
            Err(refusals) => {
                let core = self;
                return Err(StartError { core, refusals });
            }
        };
        let Self {
            workshop,
            messages,
            seed,
        } = self;
        let session = workshop.session.clone();
        info!(
            nodes = checked.nodes.len(),
            edges = checked.edges.len(),
            rate = session.rate().hz(),
            step = session.step().samples(),
            seed,
            "started"
        );
        let transport = standing(&session);
        let (control, audio) = queue(messages);
        let mut control = ControlSide {
            workshop,
            messages,
            queue: control,
            conditions: Conditions::default(),
            lasting: Vec::new(),
            accounts: Accounts::default(),
            states: VecDeque::new(),
            heard: Heard::new(&session, checked.latency.sample(session.rate())),
            hands: HandSize::default(),
            next_edit: EditNumber::FIRST,
            first_not_over: EditNumber::FIRST,
            on_their_way: 0,
            withdrawing_from: None,
        };
        let fitted = Fitted {
            is_fresh: vec![true; checked.nodes.len()],
            graph: Arc::new(graph),
            checked: Arc::new(checked),
            touched: Touched::default(),
            renewed: Vec::new(),
        };
        let start = Moment {
            time: None,
            asked: 0,
            sample: 0,
        };
        let start = Place {
            moment: start,
            begin: 0,
            before: Parts::default(),
        };
        let (first, _) = control.transition(&fitted, made, start);
        control.go_on_with(fitted.checked.loop_conditions(&session));
        Ok((
            control,
            AudioSide::new(
                session,
                Chance::new(seed),
                first,
                audio,
                transport,
                messages,
            ),
        ))
    }
}

/// Music that stands still.
fn standing(session: &Session) -> Transport {
    let tempo = Tempo::from_bpm(120).expect("a valid tempo");
    let meter = Meter::new(4, 4).expect("a valid meter");
    Transport::new(session.rate(), tempo, meter)
}

/// A core did not start.
pub struct StartError<S> {
    /// The core, with its node types and its data, for the next graph.
    pub core: Core<S>,
    /// Why it refuses the graph.
    pub refusals: Refusals,
}

// A derived one would ask for the same of `S`.
impl<S> fmt::Debug for StartError<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartError")
            .field("refusals", &self.refusals)
            .finish_non_exhaustive()
    }
}

impl<S> fmt::Display for StartError<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.refusals.fmt(f)
    }
}

impl<S> Error for StartError<S> {}

/// When something that is sent applies: at a time on the clock, which can stand here for itself, or
/// now.
///
/// The time is that of the music. Behind [latency](ControlSide::latency) a node hears the music later,
/// and with it all that is sent, so what is sent for the same time is heard together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum When {
    /// At the first sample that is not computed yet when it arrives. So it never comes too late. An
    /// [edit](ControlSide::send_edit) needs one control step more.
    Now,
    /// At the first sample that does not begin before this time. If that is computed already, it
    /// came too late: it applies as [`Now`](Self::Now), and is
    /// [reported](crate::condition::Condition::Late).
    At(Flicks),
}

impl From<Flicks> for When {
    fn from(time: Flicks) -> Self {
        Self::At(time)
    }
}

/// Once edits on their way have brought more than so many times the memory for delays that the session
/// allows, the next one has to wait.
const MOST_ON_THEIR_WAY: usize = 4;

/// The side of the core that an application talks to, from [`Core::start`].
///
/// What is sent applies [now or at a time](When) on the clock. A curve and a transport say
/// themselves when they begin. At the same sample, everything applies in the order in which it was
/// sent, and so do values, gains and curves that come too late, whatever their times were. Only a note
/// finds the nodes that an edit brings at its sample even if it was sent before the edit.
///
/// The graph changes with [edits](Self::send_edit) while it plays. The time decides which graph
/// something reaches, and not the order of sending: notes that were sent ahead play on an
/// instrument that takes the place of another before their time.
pub struct ControlSide<S> {
    workshop: Workshop<S>,
    /// The messages for which there is room.
    messages: usize,
    queue: ControlEnd<S>,
    conditions: Conditions,
    /// What lasts for as long as the graph plays that has applied last, each as it begins.
    lasting: Vec<Condition>,
    accounts: Accounts,
    /// What the audio side has after each edit, from the one on that a message can still reach.
    states: VecDeque<State>,
    heard: Heard,
    /// The room for notes that the audio side has when all that was sent has arrived.
    hands: HandSize,
    next_edit: EditNumber,
    /// The fades of all edits before this one are over.
    first_not_over: EditNumber,
    /// How many bytes for delays are in edits that have not come back.
    on_their_way: usize,
    /// The first of the edits that are to come back, until the audio side has answered.
    withdrawing_from: Option<EditNumber>,
}

/// What the audio side has after an edit.
struct State {
    edit: EditNumber,
    moment: Moment,
    /// The sample at which the edit applies, once the audio side has said so.
    applies: Option<u64>,
    graph: Arc<Graph>,
    /// What the check of the graph has found.
    checked: Arc<Checked>,
    parts: Parts,
    /// That of the graph.
    latency: Flicks,
    /// What lasts for as long as the graph plays, each as it begins.
    lasting: Vec<Condition>,
    /// How many samples after the edit the music begins to be heard with that. `None` if it was so
    /// before.
    heard_after: Option<u64>,
}

/// When an edit applies.
#[derive(Debug, Clone, Copy)]
struct Moment {
    /// The time for which it was sent. `None` for now.
    time: Option<Flicks>,
    /// The sample of that time.
    asked: u64,
    /// The first sample for which it holds, unless it comes too late. That of the edit before it if that
    /// is later.
    sample: u64,
}

/// Where an edit comes in.
struct Place {
    moment: Moment,
    /// Its first sample, as far as this side can tell. One that is late begins as soon as its nodes
    /// have run for a control step.
    begin: u64,
    /// What there is before it.
    before: Parts,
}

impl<S> fmt::Debug for ControlSide<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControlSide")
            .field("session", &self.workshop.session)
            .field("types", &self.workshop.types)
            .finish_non_exhaustive()
    }
}

impl<S: Sample> ControlSide<S> {
    /// The time of the first sample that the audio side has not computed yet.
    ///
    /// It moves on while the application looks at it. So what is sent for this time can come too
    /// late by as much as the audio side computes in one call. A note or a value can apply
    /// [now](When::Now) instead, and a transport can begin slightly later. A curve may begin at this
    /// time, as only its targets have to be reached in time.
    #[must_use]
    pub fn time(&self) -> Flicks {
        Flicks::from_sample(self.queue.next_sample(), self.session().rate())
    }

    /// The time of the music that is heard at a time on the clock, which is earlier by the latency. What
    /// was sent for that time sounds then, and the transport that the application sent for it says
    /// where the music is. So a jump, also that of a loop, shows when it is heard.
    ///
    /// A page with a playhead asks for the time on the clock that its device plays: [`time`](Self::time)
    /// without what waits there to be played. One with a meter asks for that of the sound whose
    /// level it shows. All sinks give the same music, but a node inside the graph is ahead of them,
    /// so a meter there takes the [latency of that node](Self::latency_of) from the time instead. For
    /// any time before `time` and within the last minute, the answer stays the same.
    ///
    /// Later times have later answers, or the same, also while an edit changes the
    /// [latency](Self::latency). For the 10 ms of that fade the music is heard at two places, and this
    /// is the later one. If the latency rises, a part as long as the difference is heard twice, and this
    /// stands still until the music comes to something that was not heard before. If it falls, a part
    /// is left out, over which this jumps as the fade begins. While
    /// [fades of an edit](SentEdit::ends) that changes the latency can be heard, this is right to
    /// about the difference of the two latencies, as not every way through the graph changes at the
    /// same moment. At all other times it is exact. An edit counts from its first sample on, and not
    /// when it is sent.
    ///
    /// ```
    /// # use tonemill_core::control::Core;
    /// # use tonemill_core::graph::Graph;
    /// # use tonemill_core::node::Session;
    /// # use tonemill_core::registry::Registry;
    /// use tonemill_core::{Flicks, Meter, Position, SampleRate, Tempo, Transport};
    ///
    /// # let rate = SampleRate::new(48_000).expect("a valid rate");
    /// # let core: Core<f32> = Core::new(Session::new(rate), Registry::new());
    /// # let (mut control, _audio) = core.start(&Graph::default())?;
    /// let (tempo, meter) = (Tempo::from_bpm(120).expect("not 0"), Meter::new(4, 4)?);
    /// let first = Transport::new(rate, tempo, meter).started(Flicks::ZERO);
    /// // The first bar twice.
    /// let sent = [first, first.moved_to(Flicks::from_seconds(2), Position::ZERO)];
    /// for transport in sent {
    ///     control.send_transport(transport)?;
    /// }
    ///
    /// let in_the_device = Flicks::new(Flicks::PER_SECOND / 100);
    /// let heard = control.heard_at(control.time() - in_the_device);
    /// let holds = sent.iter().rev().find(|transport| transport.since() <= heard);
    /// let playhead = holds.expect("the first one holds from the start").position(heard);
    /// # assert_eq!(playhead, Position::ZERO);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn heard_at(&mut self, time: Flicks) -> Flicks {
        self.collect();
        let rate = self.session().rate();
        Flicks::from_sample(self.heard.at(time.sample(rate)), rate)
    }

    /// By how much the sinks give the sound later than it comes in, or than notes are sent for. It is
    /// the same for all of them, as the core lines them up, and always so many whole
    /// [samples](Flicks::sample).
    ///
    /// This is that of the graph after all edits that were sent. What is heard now can still have that of
    /// an earlier graph, until the edits have applied and their fades are over, which
    /// [`heard_at`](Self::heard_at) knows. A source has a latency of one control step, which counts like
    /// that of any other node. Without a sink nothing is heard, and this is 0.
    #[must_use]
    pub fn latency(&self) -> Flicks {
        self.last().latency
    }

    /// By how much the outputs of a node give the sound later than it comes in, in the graph after all
    /// edits that were sent. For a sink, that is the [latency](Self::latency) of all. `None` if there is
    /// no such node.
    #[must_use]
    pub fn latency_of(&self, node: NodeId) -> Option<Flicks> {
        let node = self.last().parts.node(node)?;
        let given = node.lag + node.description.latency() as u64;
        Some(Flicks::from_sample(given, self.session().rate()))
    }

    /// What holds from the start of the core to its end.
    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.workshop.session
    }

    /// The node types of the core, with which an application can [check](Graph::check) a graph.
    #[must_use]
    pub const fn types(&self) -> &Registry<S> {
        &self.workshop.types
    }

    /// Sends something about notes to a node, as if it came through one of its inputs for notes. The
    /// node hears it as much later as it hears the music.
    ///
    /// # Errors
    ///
    /// If there is no such node, if it has no input for notes, or if the queue is full. A note keeps its
    /// place there until the node hears it or goes.
    pub fn send_note(
        &mut self,
        node: NodeId,
        when: impl Into<When>,
        action: NoteAction,
    ) -> Result<(), SendError> {
        self.collect();
        let when = when.into();
        if !self.node(node, when)?.description.hears_notes() {
            return Err(refused(SendError::NoNotes(node)));
        }
        self.send(when, Content::Note(node, action))
    }

    /// Moves a parameter to a value, which it reaches at the end of the control step. If the node hears
    /// the music later, the parameter moves as much later.
    ///
    /// # Errors
    ///
    /// If there is no such node or parameter, if the value is out of its range, or if the queue is
    /// full.
    pub fn send_value<T: ParameterType>(
        &mut self,
        node: NodeId,
        key: Key<T>,
        when: impl Into<When>,
        value: T,
    ) -> Result<(), SendError> {
        self.send_value_by_name(node, key.name(), key.place(), when, &value.into())
    }

    /// Moves a parameter to a value, for programs that do not know the type of the node.
    ///
    /// # Errors
    ///
    /// As for [`send_value`](Self::send_value), and if the value has another unit or kind.
    pub fn send_value_by_name(
        &mut self,
        node: NodeId,
        name: &str,
        place: u32,
        when: impl Into<When>,
        value: &Value,
    ) -> Result<(), SendError> {
        self.collect();
        let when = when.into();
        let part = self.node(node, when)?;
        let value = part.description.parameters().check(name, place, value);
        let value = value.map_err(|error| does_not_fit(node.into(), error))?;
        let to = part.address(node, name, place);
        self.send(when, Content::Value(to, value))
    }

    /// Moves a parameter along a curve, from the start of the curve on. It takes a copy, so the
    /// curve can be sent again if the queue is full.
    ///
    /// A curve that arrives after its start begins where the value stands, and still reaches its
    /// targets in time. It is [late](Condition::Late) only if the first of them has passed.
    ///
    /// # Errors
    ///
    /// If there is no such node or parameter, if the curve leaves its range or has another unit, or
    /// if the queue is full.
    pub fn send_curve<T: ParameterType>(
        &mut self,
        node: NodeId,
        key: Key<T>,
        curve: &Curve,
    ) -> Result<(), SendError> {
        self.send_curve_by_name(node, key.name(), key.place(), curve)
    }

    /// Moves a parameter along a curve, for programs that do not know the type of the node.
    ///
    /// # Errors
    ///
    /// As for [`send_curve`](Self::send_curve).
    pub fn send_curve_by_name(
        &mut self,
        node: NodeId,
        name: &str,
        place: u32,
        curve: &Curve,
    ) -> Result<(), SendError> {
        self.collect();
        let when = curve.start().into();
        let part = self.node(node, when)?;
        let parameters = part.description.parameters();
        let curve = parameters.check_curve(name, place, curve.clone());
        let curve = curve.map_err(|error| does_not_fit(node.into(), error))?;
        let to = part.address(node, name, place);
        self.send(when, Content::Curve(to, curve))
    }

    /// Moves the gain of an edge, which is a [`Ratio`](crate::unit::Ratio). If a signal without a
    /// unit moves a parameter, it is the depth, in the unit by which the parameter is moved. The gain
    /// moves together with the node to which the edge leads.
    ///
    /// # Errors
    ///
    /// If there is no such edge, if its gain has another unit, or if the queue is full.
    pub fn send_gain(
        &mut self,
        edge: EdgeId,
        when: impl Into<When>,
        gain: impl Into<Value>,
    ) -> Result<(), SendError> {
        self.collect();
        let when = when.into();
        let (to, description) = self.gain(edge, when)?;
        let value = description.check(GAIN, 0, &gain.into());
        let value = value.map_err(|error| does_not_fit(edge.into(), error))?;
        self.send(when, Content::Value(to, value))
    }

    /// Moves the gain of an edge along a curve.
    ///
    /// # Errors
    ///
    /// As for [`send_gain`](Self::send_gain).
    pub fn send_gain_curve(&mut self, edge: EdgeId, curve: &Curve) -> Result<(), SendError> {
        self.collect();
        let when = curve.start().into();
        let (to, description) = self.gain(edge, when)?;
        let curve = description.check_curve(GAIN, 0, curve.clone());
        let curve = curve.map_err(|error| does_not_fit(edge.into(), error))?;
        self.send(when, Content::Curve(to, curve))
    }

    /// Changes the transport, at the time [since](Transport::since) which it holds. A node hears that as
    /// much later as it hears the music.
    ///
    /// Up to 256 changes can be on their way through the latency of a graph. If there are more, some are
    /// [skipped](Condition::TransportSkipped).
    ///
    /// # Errors
    ///
    /// If it was made for another sample rate, or if the queue is full.
    pub fn send_transport(&mut self, transport: Transport) -> Result<(), SendError> {
        self.collect();
        if transport.rate() != self.session().rate() {
            return Err(refused(SendError::Rate(transport.rate())));
        }
        self.send(transport.since().into(), Content::Transport(transport))
    }

    /// Takes back what waits from a time on: notes, values and curves, and for
    /// [everything](Selection::Everything) also changes of the transport.
    ///
    /// A curve in progress stops at that time, and the value stays where it is. Notes that sound go
    /// on until their end is sent again. What has applied by the time that this arrives stays,
    /// also if it is still on its way through latency.
    /// Edits stay as well: [`withdraw_edits`](Self::withdraw_edits) takes them back.
    ///
    /// What is not there counts as withdrawn, also if there never was such a node, edge or parameter.
    ///
    /// # Errors
    ///
    /// If 16 withdrawals are on their way to the audio side, as each of them goes through all that
    /// waits. The next call of the audio side takes them in, however far ahead their time is. A queue
    /// that is full does not matter.
    pub fn withdraw(&mut self, what: Selection<'_>, from: Flicks) -> Result<(), SendError> {
        self.collect();
        let what = match what {
            Selection::Everything => Selected::Everything,
            Selection::Node(id) => Selected::Node(id),
            Selection::Parameter { node, name, place } => {
                let Some(name) = self.accounts.names.find(name, place) else {
                    debug!(%node, name, place, "nothing was ever sent there");
                    return Ok(());
                };
                Selected::Parameter(node, name)
            }
            Selection::Gain(id) => Selected::Gain(id),
        };
        let sample = from.sample(self.session().rate());
        let sent = self.queue.withdraw(what, from, sample);
        sent.map_err(|Full| refused(SendError::Full))?;
        trace!(?what, from = from.get(), "withdrawn");
        Ok(())
    }

    /// What prepares edits of the graph as it is after the last edit that was sent. It can go to
    /// another thread. The data that it can name stays for as long as it exists.
    ///
    /// # Errors
    ///
    /// While edits are being [withdrawn](Self::withdraw_edits), as nobody knows yet which of them
    /// have changed the graph.
    pub fn preparer(&mut self) -> Result<Preparer<S>, SendError> {
        self.collect();
        if self.withdrawing_from.is_some() {
            return Err(refused(SendError::Withdrawing));
        }
        Ok(Preparer {
            workshop: Workshop {
                core: Arc::clone(&self.workshop.core),
                session: self.workshop.session.clone(),
                types: self.workshop.types.clone(),
                data: self.workshop.data.share(),
            },
            graph: Arc::clone(&self.last().graph),
            checked: Arc::clone(&self.last().checked),
        })
    }

    /// Changes the graph at a time, to the sample.
    ///
    /// From that time on, what goes fades out within 10 ms. What comes is whole at once if it was
    /// silent until then, as an instrument is before its first note, or an effect that nothing has
    /// reached. Otherwise it fades in while the old one fades out, and both together keep the level.
    /// So an instrument that sounds before that time, if only with a hum above -100 dB, loses the
    /// attack of a note at its beginning. What stays does not notice.
    ///
    /// Notes that were given before that time go the old way, and those from then on the new one.
    /// Where an edge for notes goes, the notes end that came through it. For a node that goes, the
    /// music stops: it hears no more notes, and its transport stands still. So a drum machine that is
    /// exchanged on a beat gives that beat once. A node that only [begins again](crate::edit::Change)
    /// or gets other settings goes on with its values, and the old one and the new one follow what is
    /// sent for them together. CV reaches what it leads to at the end of the control step.
    ///
    /// A node that has gone and comes back is a new one, which knows nothing of the sound before. That is
    /// so even if both edits are for the same time. If the one that takes it away still waits, it can be
    /// [withdrawn](Self::withdraw_edits) instead.
    ///
    /// The new nodes run for a whole control step before anybody hears them. So an edit that arrives
    /// later than that is late, and applies at the end of the control step that is computed next. A value or
    /// a gain that it moves stays as it is by then if something was sent for that after the edit, for the
    /// edit's time or a later one. What comes too late counts as if it was for the beginning of that control
    /// step.
    ///
    /// Behind [latency](Self::latency), each place of the graph changes when the sound of the edit's time
    /// comes there. Until then the old nodes play on.
    ///
    /// If effects change places, or nodes for notes, old and new edges lead both ways between them. So the
    /// edit exchanges these nodes for new ones, as if a [setting](crate::edit::Change::ChangeSettings) had
    /// changed: they keep their values, and what still rings in the old ones fades out. A node that can
    /// hear notes and to which no sound leads, as an instrument, stays if the others are enough. The
    /// [answer](SentEdit::renewed) says which ones are new. The notes end that sounded in them.
    ///
    /// Everything else goes on while others still fade, and until that is over the audio side also
    /// computes all that was replaced. An instrument that is replaced 40 times within 10 ms runs 41
    /// times. Their fades also multiply: two effects that come within a few milliseconds, each with an
    /// edit of its own and behind the one before it, let the sound dip, the more the more of them there
    /// are. If each comes in front of the one before it, the level stays. So changes that belong
    /// together go into one edit, which does not dip.
    ///
    /// If an edit comes late, only those later ones move with it that rely on something being silent by
    /// then. That is so if effects have changed places shortly before.
    ///
    /// An effect that makes noise of its own fades in at its input and at its output, and dips as well.
    ///
    /// The answer also holds the graph that comes of it, for an application that shows or saves it.
    ///
    /// ```
    /// # use tonemill_core::audio::AudioIo;
    /// # use tonemill_core::control::{Core, When};
    /// # use tonemill_core::graph::{Graph, NodeId, NodeSpec};
    /// # use tonemill_core::node::Session;
    /// # use tonemill_core::nodes::sink;
    /// # use tonemill_core::registry::Registry;
    /// # use tonemill_core::{Audio, SampleRate};
    /// use tonemill_core::edit::{Change, Edit};
    ///
    /// # let rate = SampleRate::new(48_000).expect("a valid rate");
    /// # let core: Core<f32> = Core::new(Session::new(rate), Registry::new());
    /// # let (mut control, _audio) = core.start(&Graph::default())?;
    /// let (id, node) = ("4tdr8vh2n6yjm".parse()?, NodeSpec::new(sink::NAME));
    /// let edit = Edit::new([Change::AddNode { id, node, group: None }]);
    /// let prepared = control.preparer()?.prepare(edit)?;
    /// control.send_edit(prepared, When::Now)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// If it was prepared for another core, if its time is before that of an edit that waits, if the
    /// queue is full, if the edits before it have brought too much
    /// [memory for delays](EditErrorReason::DelayMemory), or if edits are being [withdrawn](Self::withdraw_edits). If another edit was sent
    /// since it was prepared, also if it no longer fits the graph, or if a node cannot be made that it
    /// has to exchange. The error gives the edit back, which can be sent again.
    #[expect(
        clippy::missing_panics_doc,
        reason = "only this side takes the room in the queue that it has found"
    )]
    pub fn send_edit(
        &mut self,
        mut edit: PreparedEdit<S>,
        when: impl Into<When>,
    ) -> Result<SentEdit, EditError<S>> {
        self.collect();
        let place = match self.place_edit(&mut edit, when.into()) {
            Ok(place) => place,
            Err(reason) => {
                debug!(reason = %Chain(&reason), "not sent");
                let edit = Box::new(edit);
                return Err(EditError { edit, reason });
            }
        };
        let PreparedEdit { fitted, made, .. } = edit;
        let (transition, [at, begins, ends]) = self.transition(&fitted, made, place);
        let taken = self.queue.send_edit(transition);
        taken.expect("there was room, and only this side takes it");
        let number = self.last().edit;
        let (nodes, edges) = (fitted.checked.nodes.len(), fitted.checked.edges.len());
        let latency = fitted.checked.latency;
        info!(edit = %number, nodes, edges, latency_flicks = latency.get(), "accepted");
        Ok(SentEdit {
            number,
            at,
            begins,
            ends,
            latency,
            graph: fitted.graph,
            renewed: fitted.renewed,
        })
    }

    /// Takes back the edits that wait, from this one on. They are freed with their nodes, so an
    /// application that wants to send some of them again keeps each [`Edit`] and prepares it anew.
    ///
    /// The audio side [answers](Condition::EditsWithdrawn) which of them had applied. Those count as
    /// well that apply in the next control step, as their nodes run already. Until then no
    /// edit can be sent, and after that one with an earlier time can. So the application has to go
    /// on calling the audio side, or let it [compute](crate::audio::AudioSide::compute) 0 samples
    /// if no device is running.
    ///
    /// What was sent for nodes that are now not going to be there still waits. It finds nobody,
    /// unless it is [withdrawn](Self::withdraw) as well.
    ///
    /// # Errors
    ///
    /// If edits are being withdrawn already, or if 16 withdrawals are on their way.
    pub fn withdraw_edits(&mut self, from: EditNumber) -> Result<(), SendError> {
        self.collect();
        if self.withdrawing_from.is_some() {
            return Err(refused(SendError::Withdrawing));
        }
        let sent = self.queue.withdraw_edits(from);
        sent.map_err(|Full| refused(SendError::Full))?;
        debug!(%from, "edits are to come back");
        self.withdrawing_from = Some(from);
        Ok(())
    }

    /// What happened since the last time that the application asked. What happened several times is
    /// there once, with its number. Each edit adds to it, so an application that sends edits has to
    /// ask from time to time.
    #[must_use = "they are told only once"]
    pub fn take_conditions(&mut self) -> Vec<Condition> {
        self.collect();
        self.conditions.take()
    }

    /// The name and the place of the parameter that a [condition](Condition::Held) is about. `None` if
    /// the condition comes from another core.
    #[must_use]
    pub fn name_of(&self, parameter: ParameterNumber) -> Option<(&str, u32)> {
        self.accounts.names.name_of(parameter)
    }

    /// The data that settings can name. It has to live as long as the audio side.
    pub fn data_mut(&mut self) -> &mut DataStore {
        &mut self.workshop.data
    }

    fn send(&mut self, when: When, content: Content) -> Result<(), SendError> {
        let time = when.time();
        let to = content.recipient();
        let message = Message {
            sample: time.map_or(0, |time| time.sample(self.session().rate())),
            time,
            edit: Some(self.state_at(when))
                .filter(|state| self.is_for(state, when))
                .map(|state| state.edit),
            content,
        };
        let sent = self.queue.send(message);
        sent.map_err(|Full| refused(SendError::Full))?;
        trace!(?to, time = time.map(Flicks::get), "sent");
        Ok(())
    }

    /// Frees what has come back from the audio side, and learns how far it is.
    fn collect(&mut self) {
        while let Some(back) = self.queue.next_returned() {
            match back {
                Back::Curve(curve) => {
                    drop(curve);
                    self.queue.free(1);
                }
                Back::Applied { edit, sample } => self.note_applied(edit, sample),
                Back::Over(transition) => {
                    // What the nodes in it have told comes before their end.
                    self.collect_conditions();
                    let edit = transition.number;
                    self.first_not_over = edit.next();
                    let emptied = self.free(*transition);
                    let last = self.last().edit;
                    self.accounts.rooms.hold(emptied, last);
                    self.accounts.rooms.free_before(self.first_not_over);
                    if edit > EditNumber::FIRST {
                        self.report(Condition::EditOver { edit });
                    }
                }
                Back::Past(pasts) => {
                    self.on_their_way -= pasts.bytes;
                    if pasts.edit > EditNumber::FIRST {
                        self.queue.free_edit();
                    }
                }
                Back::Unused(transition) => {
                    self.states.retain(|state| state.edit != transition.number);
                    // Only this edit and later ones name what it would have brought. Those have come back before
                    // it, and none can be sent until all that are withdrawn have.
                    let emptied = self.free(*transition);
                    self.accounts.rooms.free(emptied);
                }
                Back::Withdrawn(applied) => {
                    if let Some(from) = self.withdrawing_from.take() {
                        self.report(Condition::EditsWithdrawn { from, applied });
                    }
                }
            }
        }
        self.collect_conditions();
        self.forget_past();
    }

    fn collect_conditions(&mut self) {
        while let Some(condition) = self.queue.next_condition() {
            self.report(condition);
        }
    }

    /// Forgets what the graph was before an edit that has applied, as no message comes in time for it.
    fn forget_past(&mut self) {
        let next_sample = self.queue.next_sample();
        let has_applied = |state: &State| state.applies.is_some_and(|first| first < next_sample);
        while self.states.get(1).is_some_and(has_applied) {
            self.states.pop_front();
        }
    }

    fn report(&mut self, condition: Condition) {
        self.conditions.add(condition, &self.accounts.names);
    }

    fn note_applied(&mut self, edit: EditNumber, sample: u64) {
        let rate = self.session().rate();
        let at = Flicks::from_sample(sample, rate);
        let mut lasting = Vec::new();
        let mut states = self.states.iter_mut();
        let state = states.find(|state| state.edit == edit);
        let moment = state.map(|state| {
            state.applies = Some(sample);
            lasting = std::mem::take(&mut state.lasting);
            if let Some(after) = state.heard_after {
                let (latency, now) = (state.latency.sample(rate), self.queue.next_sample());
                self.heard.change(sample + after, latency, now);
            }
            state.moment
        });
        let late = moment.filter(|moment| moment.sample < sample);
        if let Some(time) = late.and_then(|moment| moment.time) {
            self.report(Condition::Late {
                to: Recipient::Edit(edit),
                count: 1,
                by: at - time,
            });
        }
        self.report(Condition::EditApplied { edit, at });
        self.go_on_with(lasting);
    }

    /// Tells what is over now that another graph plays, and what begins.
    fn go_on_with(&mut self, lasting: Vec<Condition>) {
        let before = std::mem::replace(&mut self.lasting, lasting);
        let over = before.iter().filter(|own| !self.lasting.contains(own));
        let over: Vec<_> = over.filter_map(|own| own.end()).collect();
        let begins = self.lasting.iter().filter(|own| !before.contains(own));
        let begins: Vec<_> = begins.copied().collect();
        for condition in over.into_iter().chain(begins) {
            self.report(condition);
        }
    }

    /// Frees what a transition has brought back, and gives the places in which nothing is any more.
    fn free(&mut self, transition: Transition<S>) -> Emptied {
        // Otherwise its place in the queue is for its memory.
        let is_whole = transition.number > EditNumber::FIRST && transition.pasts.is_some();
        self.on_their_way -= transition.pasts.as_ref().map_or(0, |pasts| pasts.bytes);
        let returned = Returned::from(transition);
        for state in &mut self.states {
            state.parts.forget(&returned);
        }
        self.queue.free(returned.curves);
        if is_whole {
            self.queue.free_edit();
        }
        for condition in returned.conditions {
            self.report(condition);
        }
        returned.emptied
    }

    /// What there is after all that was sent.
    fn last(&self) -> &State {
        let last = self.states.back();
        last.expect("what has applied last stays")
    }

    /// Finds out when an edit applies, and makes it fit what there is at that moment.
    fn place_edit(&self, edit: &mut PreparedEdit<S>, when: When) -> Result<Place, EditErrorReason> {
        if !Arc::ptr_eq(&edit.core, &self.workshop.core) {
            return Err(EditErrorReason::OtherCore);
        }
        if self.withdrawing_from.is_some() {
            return Err(EditErrorReason::Withdrawing);
        }
        if !self.queue.has_room_for_edit() {
            return Err(EditErrorReason::Full);
        }
        let session = self.session();
        let most = session.delay_memory().saturating_mul(MOST_ON_THEIR_WAY);
        if self.on_their_way > most {
            let bytes = self.on_their_way;
            return Err(EditErrorReason::DelayMemory { bytes, most });
        }
        let (last, time) = (self.last(), when.time());
        let asked = time.map_or(self.queue.next_sample(), |time| time.sample(session.rate()));
        // One that is late applies as soon as it arrives, which is after all that are late as well.
        let earliest = asked.max(self.queue.next_sample());
        if earliest < last.moment.asked {
            let last = Flicks::from_sample(last.moment.asked, session.rate());
            return Err(EditErrorReason::BeforeLastEdit(last));
        }
        let sample = asked.max(last.moment.sample);
        if !Arc::ptr_eq(&edit.base, &last.graph) {
            debug!("another edit was sent since this one was prepared");
            let base = (&*last.graph, &*last.checked);
            let fitted = self.workshop.fit(&edit.edit, base, &mut edit.made);
            edit.fitted = fitted.map_err(EditErrorReason::Refused)?;
            edit.base = Arc::clone(&last.graph);
        }
        let begin = sample.max(self.queue.next_sample() + step_of(session));
        let before = last.parts.settled(|edit| edit < self.first_not_over);
        let between = before.between_places(&edit.fitted, begin, session);
        if !between.is_empty() {
            debug!(nodes = ?between, "what still fades goes the other way");
            let renewed = self
                .workshop
                .renew(&between, &mut edit.fitted, &mut edit.made);
            renewed.map_err(EditErrorReason::Refused)?;
        }
        Ok(Place {
            moment: Moment {
                time,
                asked,
                sample,
            },
            begin,
            before,
        })
    }

    /// What leads the audio side from the last graph to this one. Also when that applies, and when its
    /// fades begin and are over.
    fn transition(
        &mut self,
        fitted: &Fitted,
        made: BTreeMap<NodeId, Made<S>>,
        place: Place,
    ) -> (Box<Transition<S>>, [Flicks; 3]) {
        let number = self.next_edit;
        self.next_edit = number.next();
        let session = &self.workshop.session;
        let Place {
            moment,
            begin: sample,
            before,
        } = place;
        let fade = Fade {
            edit: number,
            sample,
        };
        let nothing = Parts::default();
        let from = self.states.back().map_or(&nothing, |last| &last.parts);
        let edited = before.edited(fitted, fade, session, &mut self.accounts);
        let Edited { fades, .. } = &edited;
        let times = [sample, sample + fades.start, sample + fades.end];
        let times = times.map(|sample| Flicks::from_sample(sample, session.rate()));
        let latency = fitted.checked.latency;
        let is_same = self
            .states
            .back()
            .is_some_and(|last| last.latency == latency);
        let mut nodes = fitted.checked.nodes.iter();
        let heard_after = if nodes.any(|node| node.kind == PartKind::Sink) {
            latency.sample(session.rate())
        } else {
            // What is on its way to the sinks that go is heard as before.
            fades.end
        };
        let heard_after = (!is_same).then_some(heard_after);
        let size = self.hands.max(HandSize {
            sent: self.messages,
            heard: edited.parts.most_notes(session),
        });
        let hands = (size != self.hands).then_some(size);
        self.hands = size;

        let nodes = made.into_iter().map(|(id, made)| (id, made.into_node()));
        let ingredients = Ingredients {
            session,
            checked: &fitted.checked,
            since: moment.sample,
            transport: standing(session),
            made: nodes.collect(),
            hands,
        };
        let (transition, parts) =
            Transition::new(from, edited, &mut self.accounts.rooms, ingredients);
        self.on_their_way += transition.pasts.as_ref().map_or(0, |pasts| pasts.bytes);
        debug!(
            nodes = transition.first.places.nodes.len(),
            wirings = transition.first.wiring.len(),
            buffers = transition.buffers.len(),
            bytes_on_their_way = self.on_their_way,
            "scheduled"
        );
        self.states.push_back(State {
            edit: number,
            moment,
            applies: None,
            graph: Arc::clone(&fitted.graph),
            checked: Arc::clone(&fitted.checked),
            parts,
            latency,
            lasting: fitted.checked.loop_conditions(&self.workshop.session),
            heard_after,
        });
        (Box::new(transition), times)
    }

    /// What there is after the last edit that was sent for the time at which something applies, or for
    /// an earlier one.
    fn state_at(&self, when: When) -> &State {
        let state = self
            .states
            .iter()
            .rev()
            .find(|state| self.is_for(state, when));
        let state = state.or_else(|| self.states.front());
        state.expect("what has applied last stays")
    }

    /// Whether an edit was sent for the time at which something applies, or for an earlier one.
    fn is_for(&self, state: &State, when: When) -> bool {
        let sample = when.time().map_or(self.queue.next_sample(), |time| {
            time.sample(self.session().rate())
        });
        state.moment.asked <= sample
    }

    fn node(&self, id: NodeId, when: When) -> Result<&Part, SendError> {
        let part = self.state_at(when).parts.node(id);
        part.ok_or_else(|| refused(SendError::NoNode(id)))
    }

    fn gain(&self, id: EdgeId, when: When) -> Result<(Address, Descriptions), SendError> {
        let gain = self.state_at(when).parts.edges.get(&id);
        let unit = gain.ok_or_else(|| refused(SendError::NoEdge(id)))?.unit;
        Ok((Address::Gain(id, unit), describe_gain(unit)))
    }
}

impl Part {
    /// By what a message finds a parameter that was found before.
    fn address(&self, id: NodeId, name: &str, place: u32) -> Address {
        let own = self.description.parameters().position_by_name(name, place);
        let own = own.expect("a value for it was checked");
        Address::Parameter(id, self.names[own])
    }
}

/// What prepares edits for a core, from [`ControlSide::preparer`]. The application goes on meanwhile.
///
/// It knows one graph, that of the moment at which it was made. For an edit that builds on one that
/// was not sent yet, there is [`after`](Self::after).
#[derive(Debug)]
pub struct Preparer<S> {
    workshop: Workshop<S>,
    graph: Arc<Graph>,
    /// What the check of the graph has found.
    checked: Arc<Checked>,
}

impl<S: Sample> Preparer<S> {
    /// The same for the graph that this edit leaves. So a thread can prepare several edits that build
    /// on each other, which are then sent in the same order.
    #[must_use]
    pub fn after(mut self, edit: &PreparedEdit<S>) -> Self {
        self.graph = Arc::clone(&edit.fitted.graph);
        self.checked = Arc::clone(&edit.fitted.checked);
        self
    }

    /// The graph that the edits which this prepares change, with the layouts of its nodes.
    #[must_use]
    pub const fn graph(&self) -> &Arc<Graph> {
        &self.graph
    }

    /// Checks an edit and makes its nodes. One that is not sent can be dropped.
    ///
    /// # Errors
    ///
    /// If the edit does not fit the graph, if the graph would make no sense, or if a node cannot be
    /// made, with all reasons. The error gives the edit back.
    pub fn prepare(&self, edit: Edit) -> Result<PreparedEdit<S>, PrepareError> {
        let mut made = BTreeMap::new();
        let base = (&*self.graph, &*self.checked);
        match self.workshop.fit(&edit, base, &mut made) {
            Ok(fitted) => Ok(PreparedEdit {
                core: Arc::clone(&self.workshop.core),
                edit,
                base: Arc::clone(&self.graph),
                fitted,
                made,
            }),
            Err(refusals) => Err(PrepareError { edit, refusals }),
        }
    }
}

/// What became of an edit that was [sent](ControlSide::send_edit).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SentEdit {
    /// Says in a [condition](crate::condition::Condition) which edit it is about.
    pub number: EditNumber,
    /// The time of its first sample. It is a later one than that for which it was sent if it comes too
    /// late.
    ///
    /// The audio side goes on meanwhile. So an edit that applies [now](When::Now) can still apply
    /// later, which its [condition](Condition::EditApplied) tells.
    pub at: Flicks,
    /// When the first of its fades begins.
    pub begins: Flicks,
    /// When the last of its fades is over.
    pub ends: Flicks,
    /// The [latency](ControlSide::latency) of the graph from this edit on. What is heard has it once
    /// the fades are over.
    pub latency: Flicks,
    /// The graph from this edit on, with the layouts of its nodes.
    pub graph: Arc<Graph>,
    /// The nodes that it exchanges although it does not name them, as in
    /// [`PreparedEdit::renewed`].
    pub renewed: Vec<NodeId>,
}

/// An edit with its nodes, ready to be [sent](ControlSide::send_edit).
pub struct PreparedEdit<S> {
    /// The core for which its nodes were made.
    core: Arc<()>,
    edit: Edit,
    /// The graph for which it was checked.
    base: Arc<Graph>,
    fitted: Fitted,
    made: BTreeMap<NodeId, Made<S>>,
}

impl<S> PreparedEdit<S> {
    /// What it changes.
    #[must_use]
    pub const fn edit(&self) -> &Edit {
        &self.edit
    }

    /// The nodes that it exchanges although it does not name them: because their layouts change, or
    /// because effects [change places](ControlSide::send_edit). They keep their values, and what still
    /// rings in them fades out.
    ///
    /// If another edit is sent before this one, or if one still fades when this one applies, these can
    /// become others, which are then in the [answer](SentEdit::renewed).
    #[must_use]
    pub fn renewed(&self) -> &[NodeId] {
        &self.fitted.renewed
    }

    /// The [latency](ControlSide::latency) that the core has from this edit on, known before anybody
    /// hears it.
    ///
    /// If another edit is sent before this one, it can change, and the [answer](SentEdit::latency) has
    /// the right one.
    #[must_use]
    pub fn latency(&self) -> Flicks {
        self.fitted.checked.latency
    }

    /// What it changes, without its nodes.
    #[must_use]
    pub fn into_edit(self) -> Edit {
        self.edit
    }
}

impl<S> fmt::Debug for PreparedEdit<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreparedEdit")
            .field("edit", &self.edit)
            .finish_non_exhaustive()
    }
}

/// An edit cannot be made.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepareError {
    /// The edit.
    pub edit: Edit,
    /// Why it is refused.
    pub refusals: Refusals,
}

impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.refusals.fmt(f)
    }
}

impl Error for PrepareError {}

/// An edit was not sent.
#[derive(Debug)]
pub struct EditError<S> {
    /// The edit, which can be sent again.
    pub edit: Box<PreparedEdit<S>>,
    /// Why it was not sent.
    pub reason: EditErrorReason,
}

impl<S> fmt::Display for EditError<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reason.fmt(f)
    }
}

impl<S: fmt::Debug> Error for EditError<S> {}

/// Why an edit was not sent.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum EditErrorReason {
    /// It was prepared for another core, whose nodes can differ.
    OtherCore,
    /// The queue is full, as in [`SendError::Full`], or three quarters of it are full of edits.
    Full,
    /// Those before it have brought more memory for delays than can be on its way at once, which is four
    /// times what the session [allows](Session::with_delay_memory). There is room again when some of it
    /// has come back, which takes up to twice as long as the longest of these delays. An edit that waits
    /// for its time keeps its memory until it has applied. [Withdrawing](ControlSide::withdraw_edits)
    /// the edit frees that.
    #[non_exhaustive]
    DelayMemory {
        /// How much is on its way.
        bytes: usize,
        /// Up to how much an edit can be sent.
        most: usize,
    },
    /// Edits are being withdrawn, and the audio side has not answered yet.
    Withdrawing,
    /// An edit that waits has this later time. Edits apply in the order in which they are sent.
    BeforeLastEdit(Flicks),
    /// It does not fit the graph that the edits before it leave.
    Refused(Refusals),
}

impl fmt::Display for EditErrorReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherCore => f.write_str("the edit was prepared for another core"),
            Self::Full => SendError::Full.fmt(f),
            Self::DelayMemory { bytes, most } => write!(
                f,
                "edits on their way hold {bytes} bytes for delays, which is more than {most}"
            ),
            Self::Withdrawing => SendError::Withdrawing.fmt(f),
            Self::BeforeLastEdit(time) => {
                write!(f, "the last edit is for a later time: {}", time.get())
            }
            Self::Refused(refusals) => refusals.fmt(f),
        }
    }
}

impl Error for EditErrorReason {}

/// Of what was sent, that which is to be [withdrawn](ControlSide::withdraw).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Selection<'a> {
    /// All notes, values, curves and changes of the transport. Edits stay:
    /// [`withdraw_edits`](ControlSide::withdraw_edits) takes them back.
    Everything,
    /// All for a node: notes, and values and curves of its parameters.
    Node(NodeId),
    /// Values and curves of one parameter.
    Parameter {
        /// The node.
        node: NodeId,
        /// The name of the parameter.
        name: &'a str,
        /// Its place, for one that repeats, and otherwise 0.
        place: u32,
    },
    /// Values and curves of the gain of an edge.
    Gain(EdgeId),
}

impl Selection<'static> {
    /// Values and curves of a parameter whose key is known.
    #[must_use]
    pub const fn parameter<T>(node: NodeId, key: Key<T>) -> Self {
        Self::Parameter {
            node,
            name: key.name(),
            place: key.place(),
        }
    }
}

fn does_not_fit(to: Recipient, error: ValueError) -> SendError {
    refused(SendError::Value { to, error })
}

fn refused(reason: SendError) -> SendError {
    debug!(reason = %Chain(&reason), "not sent");
    reason
}

impl When {
    const fn time(self) -> Option<Flicks> {
        match self {
            Self::Now => None,
            Self::At(time) => Some(time),
        }
    }
}

/// Why something was not sent.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SendError {
    /// There is no node with this id at the time at which it was to apply.
    NoNode(NodeId),
    /// There is no edge with this id at the time at which it was to apply.
    NoEdge(EdgeId),
    /// This node has no input for notes.
    NoNotes(NodeId),
    /// The value or the curve does not fit.
    #[non_exhaustive]
    Value {
        /// What it was sent to.
        to: Recipient,
        /// Why it does not fit.
        error: ValueError,
    },
    /// The transport was made for this rate, which is not that of the session.
    Rate(SampleRate),
    /// The queue is full. There is room again when some of what waits has applied, or when curves
    /// and edits are over. Withdrawals have room of their own.
    Full,
    /// Edits are being withdrawn, and the audio side has not answered yet.
    Withdrawing,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoNode(id) => write!(f, "there is no node {id}"),
            Self::NoEdge(id) => write!(f, "there is no edge {id}"),
            Self::NoNotes(id) => write!(f, "node {id} has no input for notes"),
            Self::Value { to, .. } => write!(f, "{to} cannot take this"),
            Self::Rate(rate) => write!(f, "the transport was made for {} Hz", rate.hz()),
            Self::Full => f.write_str("the queue is full"),
            Self::Withdrawing => f.write_str("edits are being withdrawn"),
        }
    }
}

impl Error for SendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Value { error, .. } => Some(error),
            _ => None,
        }
    }
}

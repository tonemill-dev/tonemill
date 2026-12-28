//! The control side: it checks, makes and frees, and sends to the audio side what is to be heard.

use std::collections::{BTreeMap, VecDeque};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, PoisonError};

use tracing::{debug, info, trace};

use crate::audio::AudioSide;
use crate::condition::{Condition, Conditions, ParameterNumber, Recipient};
use crate::curve::Curve;
use crate::data::DataStore;
use crate::edit::{Chain, Checked, Edit, EditNumber, Refusal, Refusals};
use crate::fade::{
    Accounts, Crossing, Fade, Ingredients, Part, Parts, Returned, Touched, Transition,
};
use crate::graph::{EdgeId, Graph, Index, NodeId};
use crate::node::{EndLayouts, Node, NodeDescription, NodeLayouts, Session, Start};
use crate::parameter::{Descriptions, Key, ParameterType, Value, ValueError, Values};
use crate::queue::{Address, Back, Content, ControlEnd, Full, Message, Selected, queue};
use crate::registry::{Make, Registry, TypeError};
use crate::schedule::{GAIN, HandSize, Limits, describe_gain};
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
/// // Every sink fades in for a little more than 10 ms.
/// audio.compute(500, &mut test);
/// assert_eq!(test.0[0], 0.0);
/// assert_eq!(test.0[512..], [0.5; 88]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Core<S> {
    workshop: Workshop<S>,
    limits: Limits,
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
    node: std::sync::Mutex<Box<dyn Node<S>>>,
}

impl<S> Made<S> {
    fn into_node(self) -> Box<dyn Node<S>> {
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
            limits: Limits {
                messages: 1024,
                note_events: 64,
            },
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

    /// The same with room for so many messages that wait, instead of 1,024. A curve and an edit
    /// are among them until they are over.
    #[must_use]
    pub fn with_queue_size(mut self, messages: usize) -> Self {
        self.limits.messages = messages;
        self
    }

    /// The same with another number of events that a note output can give in one control step,
    /// instead of 64.
    #[must_use]
    pub fn with_note_events(mut self, note_events: usize) -> Self {
        self.limits.note_events = note_events;
        self
    }

    /// Starts with a graph at the start of the clock. The music stands still at position 0, at 120
    /// beats a minute in 4/4, until another transport is sent.
    ///
    /// # Errors
    ///
    /// If the graph does not make sense, with all reasons, or if a node cannot be made. The error
    /// gives the core back.
    #[expect(
        clippy::missing_panics_doc,
        reason = "the tempo and the meter are valid"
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
        let Self { workshop, limits } = self;
        let session = workshop.session.clone();
        info!(
            nodes = checked.nodes.len(),
            edges = checked.edges.len(),
            rate = session.rate().hz(),
            step = session.step().samples(),
            "started"
        );
        let tempo = Tempo::from_bpm(120).expect("a valid tempo");
        let meter = Meter::new(4, 4).expect("a valid meter");
        let transport = Transport::new(session.rate(), tempo, meter);
        let (control, audio) = queue(limits.messages);
        let mut control = ControlSide {
            workshop,
            limits,
            queue: control,
            conditions: Conditions::default(),
            accounts: Accounts::default(),
            states: VecDeque::new(),
            hands: HandSize::default(),
            next_edit: EditNumber::FIRST,
            first_not_over: EditNumber::FIRST,
            withdrawing_from: None,
        };
        let graph = Arc::new(graph);
        let is_fresh = vec![true; checked.nodes.len()];
        let crossing = Crossing::new(&checked, is_fresh, control.session());
        let how = (&Touched::default(), &crossing);
        let start = Moment {
            time: None,
            asked: 0,
            sample: 0,
        };
        let first = control.transition(graph, &checked, how, made, start);
        let edits = limits.messages;
        Ok((
            control,
            AudioSide::new(session, first, audio, transport, edits),
        ))
    }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum When {
    /// At the first sample that is not computed yet when it arrives. So it never comes too late.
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

/// The side of the core that an application talks to, from [`Core::start`].
///
/// What is sent applies [now or at a time](When) on the clock. A curve and a transport say
/// themselves when they begin. At the same sample, everything applies in the order in which it was
/// sent.
///
/// The graph changes with [edits](Self::send_edit) while it plays. The time decides which graph
/// something reaches, and not the order of sending: notes that were sent ahead play on an
/// instrument that takes the place of another before their time.
pub struct ControlSide<S> {
    workshop: Workshop<S>,
    limits: Limits,
    queue: ControlEnd<S>,
    conditions: Conditions,
    accounts: Accounts,
    /// What the audio side has after each edit, from the last one that has applied on.
    states: VecDeque<State>,
    /// The room for notes that the audio side has when all that was sent has arrived.
    hands: HandSize,
    next_edit: EditNumber,
    /// The fades of all edits before this one are over.
    first_not_over: EditNumber,
    /// The first of the edits that are to come back, until the audio side has answered.
    withdrawing_from: Option<EditNumber>,
}

/// What the audio side has after an edit.
struct State {
    edit: EditNumber,
    moment: Moment,
    graph: Arc<Graph>,
    parts: Parts,
}

/// When an edit applies.
#[derive(Debug, Clone, Copy)]
struct Moment {
    /// The time for which it was sent. `None` for now.
    time: Option<Flicks>,
    /// The sample of that time.
    asked: u64,
    /// The first sample for which it holds, unless it comes too late. It is a later one than that of
    /// the time if this edit, or the one before it, has to wait for the next control step.
    sample: u64,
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

    /// Sends something about notes to a node, as if it came through one of its inputs for notes.
    ///
    /// # Errors
    ///
    /// If there is no such node, if it has no input for notes, or if the queue is full.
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

    /// Moves a parameter to a value, which it reaches at the end of the control step.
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
    /// unit moves a parameter, it is the depth, in the unit by which the parameter is moved.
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

    /// Changes the transport, at the time [since](Transport::since) which it holds.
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
    /// on until their end is sent again. What has applied by the time that this arrives stays.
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
        })
    }

    /// Changes the graph at a time, to the sample.
    ///
    /// What goes and what comes fade over within 10 ms. What is wholly new, such as an instrument
    /// with its effects, is heard from its beginning, unless it sounds before its first note. Then it
    /// fades in as well. What stays does not notice.
    ///
    /// Two kinds of edits are heard about 11 ms later. Where a node begins in the middle of a sound,
    /// or hears a new source, that sound fades in for the node first, so that no echo repeats a
    /// click. The edit [says so](PreparedEdit::crossfade_delay). And where effects change places, the
    /// old edges fade out before the new ones fade in, which leaves a gap of a few milliseconds.
    ///
    /// Notes that were given before that time go the old way, and those from then on the new one.
    /// Where an edge for notes goes, the notes end that came through it. If nodes for notes change
    /// places, the edit applies at the beginning of the next control step. CV reaches what it leads
    /// to at the end of the control step.
    ///
    /// No edit waits for the fades of another, and until they are over the audio side also computes
    /// all that was replaced. An instrument that is replaced 40 times within 10 ms runs 41 times. So
    /// changes that belong together go into one edit.
    ///
    /// The [answer](SentEdit) holds the graph that comes of it, for an application that shows or saves
    /// it.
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
    /// queue is full, or if edits are being [withdrawn](Self::withdraw_edits). If another edit was
    /// sent since it was prepared, also if it no longer fits the graph. The error gives the edit
    /// back, which can be sent again.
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
        let PreparedEdit {
            graph,
            checked,
            touched,
            crossing,
            crossfade_delay,
            renewed,
            made,
            ..
        } = edit;
        let sent = Arc::clone(&graph);
        let how = (&touched, &crossing);
        let transition = self.transition(graph, &checked, how, made, place);
        let taken = self.queue.send_edit(transition);
        taken.expect("there was room, and only this side takes it");
        let number = self.last().edit;
        info!(edit = %number, nodes = checked.nodes.len(), edges = checked.edges.len(), "accepted");
        Ok(SentEdit {
            number,
            graph: sent,
            renewed,
            crossfade_delay,
        })
    }

    /// Takes back the edits that wait, from this one on. They are freed with their nodes, so an
    /// application that wants to send some of them again keeps each [`Edit`] and prepares it anew.
    ///
    /// The audio side [answers](Condition::EditsWithdrawn) which of them had applied. Until then no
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
                    let edit = transition.number;
                    self.first_not_over = edit.next();
                    self.free(*transition);
                    if edit > EditNumber::FIRST {
                        self.report(Condition::EditOver { edit });
                    }
                }
                Back::Unused(transition) => {
                    self.states.retain(|state| state.edit != transition.number);
                    self.free(*transition);
                }
                Back::Withdrawn(applied) => {
                    if let Some(from) = self.withdrawing_from.take() {
                        self.report(Condition::EditsWithdrawn { from, applied });
                    }
                }
            }
        }
        while let Some(condition) = self.queue.next_condition() {
            self.report(condition);
        }
    }

    fn report(&mut self, condition: Condition) {
        self.conditions.add(condition, &self.accounts.names);
    }

    fn note_applied(&mut self, edit: EditNumber, sample: u64) {
        self.states.retain(|state| state.edit >= edit);
        let rate = self.session().rate();
        let at = Flicks::from_sample(sample, rate);
        let moment = self.states.front().map(|state| state.moment);
        let late = moment.filter(|moment| moment.sample < sample);
        if let Some(time) = late.and_then(|moment| moment.time) {
            self.report(Condition::Late {
                to: Recipient::Edit(edit),
                count: 1,
                by: at - time,
            });
        }
        self.report(Condition::EditApplied { edit, at });
    }

    fn free(&mut self, transition: Transition<S>) {
        let is_sent = transition.number > EditNumber::FIRST;
        let returned = Returned::from(transition, &mut self.accounts.rooms);
        for state in &mut self.states {
            state.parts.forget(&returned);
        }
        self.queue.free(returned.curves + usize::from(is_sent));
        for condition in returned.conditions {
            self.report(condition);
        }
    }

    /// What there is after all that was sent.
    fn last(&self) -> &State {
        let last = self.states.back();
        last.expect("what has applied last stays")
    }

    /// Finds out when an edit applies, and makes it fit the graph of that moment.
    fn place_edit(
        &self,
        edit: &mut PreparedEdit<S>,
        when: When,
    ) -> Result<Moment, EditErrorReason> {
        if !Arc::ptr_eq(&edit.core, &self.workshop.core) {
            return Err(EditErrorReason::OtherCore);
        }
        if self.withdrawing_from.is_some() {
            return Err(EditErrorReason::Withdrawing);
        }
        if !self.queue.has_room() {
            return Err(EditErrorReason::Full);
        }
        let session = self.session();
        let (last, time) = (self.last(), when.time());
        let asked = time.map_or(self.queue.next_sample(), |time| time.sample(session.rate()));
        // One that is late applies as soon as it arrives, which is after all that are late as well.
        if asked.max(self.queue.next_sample()) < last.moment.asked {
            let last = Flicks::from_sample(last.moment.asked, session.rate());
            return Err(EditErrorReason::BeforeLastEdit(last));
        }
        let sample = asked.max(last.moment.sample);
        if !Arc::ptr_eq(&edit.base, &last.graph) {
            debug!("another edit was sent since this one was prepared");
            edit.fit(&self.workshop, &last.graph)
                .map_err(EditErrorReason::Refused)?;
        }
        Ok(Moment {
            time,
            asked,
            sample,
        })
    }

    /// What leads the audio side from the last graph to this one.
    fn transition(
        &mut self,
        graph: Arc<Graph>,
        checked: &Checked,
        how: (&Touched, &Crossing),
        made: BTreeMap<NodeId, Made<S>>,
        mut moment: Moment,
    ) -> Box<Transition<S>> {
        let number = self.next_edit;
        self.next_edit = number.next();
        let fade = Fade {
            edit: number,
            // One that is late begins when it arrives.
            sample: moment.sample.max(self.queue.next_sample()),
        };
        let session = &self.workshop.session;
        let nothing = Parts::default();
        let from = self.states.back().map_or(&nothing, |last| &last.parts);
        let first_not_over = self.first_not_over;
        let settled = from.settled(|edit| edit < first_not_over);
        let edited = settled.edited(checked, how, fade, session, &mut self.accounts);
        if edited.fade != fade {
            debug!(edit = %number, "waits for the next control step, as old notes go the other way");
            moment.sample = edited.fade.sample;
        }

        // An output gives one event more than its limit when it ends all notes, and the edge one when
        // another takes its place.
        let from_edge = self.limits.note_events + 2;
        let size = self.hands.max(HandSize {
            sent: self.limits.messages,
            heard: edited.parts.most_note_edges() * from_edge,
        });
        let hands = (size != self.hands).then_some(size);
        self.hands = size;

        let nodes = made.into_iter().map(|(id, made)| (id, made.into_node()));
        let ingredients = Ingredients {
            session,
            checked,
            sample: moment.sample,
            note_events: self.limits.note_events,
            made: nodes.collect(),
            hands,
        };
        let (transition, parts) =
            Transition::new(from, edited, &mut self.accounts.rooms, ingredients);
        debug!(
            nodes = transition.first.nodes.len(),
            wirings = transition.first.wiring.len(),
            buffers = transition.buffers.len(),
            "scheduled"
        );
        self.states.push_back(State {
            edit: number,
            moment,
            graph,
            parts,
        });
        Box::new(transition)
    }

    /// What there is at the time at which something applies.
    fn parts_at(&self, when: When) -> &Parts {
        let sample = when.time().map_or(self.queue.next_sample(), |time| {
            time.sample(self.session().rate())
        });
        let mut states = self.states.iter().rev();
        let state = states.find(|state| state.moment.sample <= sample);
        let state = state.or_else(|| self.states.front());
        &state.expect("what has applied last stays").parts
    }

    fn node(&self, id: NodeId, when: When) -> Result<&Part, SendError> {
        let part = self.parts_at(when).node(id);
        part.ok_or_else(|| refused(SendError::NoNode(id)))
    }

    fn gain(&self, id: EdgeId, when: When) -> Result<(Address, Descriptions), SendError> {
        let gain = self.parts_at(when).edges.get(&id);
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
}

impl<S: Sample> Preparer<S> {
    /// The same for the graph that this edit leaves. So a thread can prepare several edits that build
    /// on each other, which are then sent in the same order.
    #[must_use]
    pub fn after(mut self, edit: &PreparedEdit<S>) -> Self {
        self.graph = Arc::clone(&edit.graph);
        self
    }

    /// Checks an edit and makes its nodes. One that is not sent can be dropped.
    ///
    /// # Errors
    ///
    /// If the edit does not fit the graph, if the graph would make no sense, or if a node cannot be
    /// made, with all reasons. The error gives the edit back.
    pub fn prepare(&self, edit: Edit) -> Result<PreparedEdit<S>, PrepareError> {
        let mut prepared = PreparedEdit {
            core: Arc::clone(&self.workshop.core),
            edit,
            base: Arc::clone(&self.graph),
            graph: Arc::clone(&self.graph),
            checked: Checked::default(),
            touched: Touched::default(),
            crossing: Crossing::default(),
            crossfade_delay: Flicks::new(0),
            renewed: Vec::new(),
            made: BTreeMap::new(),
        };
        match prepared.fit(&self.workshop, &self.graph) {
            Ok(()) => Ok(prepared),
            Err(refusals) => Err(PrepareError {
                edit: prepared.edit,
                refusals,
            }),
        }
    }
}

/// What became of an edit that was [sent](ControlSide::send_edit).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SentEdit {
    /// Says in a [condition](crate::condition::Condition) which edit it is about.
    pub number: EditNumber,
    /// The graph from this edit on, with the layouts of its nodes.
    pub graph: Arc<Graph>,
    /// The nodes that it exchanges although it does not name them, as in
    /// [`PreparedEdit::renewed`].
    pub renewed: Vec<NodeId>,
    /// How long after its time its crossfade begins, as in [`PreparedEdit::crossfade_delay`].
    pub crossfade_delay: Flicks,
}

/// An edit with its nodes, ready to be [sent](ControlSide::send_edit).
pub struct PreparedEdit<S> {
    /// The core for which its nodes were made.
    core: Arc<()>,
    edit: Edit,
    /// The graph for which it was checked.
    base: Arc<Graph>,
    /// What it makes of that.
    graph: Arc<Graph>,
    checked: Checked,
    touched: Touched,
    crossing: Crossing,
    crossfade_delay: Flicks,
    renewed: Vec<NodeId>,
    made: BTreeMap<NodeId, Made<S>>,
}

impl<S> PreparedEdit<S> {
    /// What it changes.
    #[must_use]
    pub const fn edit(&self) -> &Edit {
        &self.edit
    }

    /// The nodes that it exchanges although it does not name them, because their layouts change. They
    /// keep their values, and what still rings in them fades out.
    ///
    /// If another edit is sent before this one, these can become others, which are then in the
    /// [answer](SentEdit::renewed).
    #[must_use]
    pub fn renewed(&self) -> &[NodeId] {
        &self.renewed
    }

    /// How long after the time of the edit its crossfade begins. An application that wants to hear
    /// this at a certain time sends the edit for as much earlier.
    ///
    /// It is 0 for most edits, one control step if a source is new, and about 11 ms if a new effect
    /// hears a sound that was there before, or that of a new source. All that fades does so at the
    /// same time. Only what is heard [from its beginning](ControlSide::send_edit), and notes, come at
    /// the time of the edit itself. And where effects change places, the old edges fade out from that
    /// time on, and the new ones fade in about 11 ms later.
    ///
    /// If another edit is sent before this one, this can become another time, which is then in the
    /// [answer](SentEdit::crossfade_delay).
    #[must_use]
    pub const fn crossfade_delay(&self) -> Flicks {
        self.crossfade_delay
    }

    /// What it changes, without its nodes.
    #[must_use]
    pub fn into_edit(self) -> Edit {
        self.edit
    }
}

impl<S: Sample> PreparedEdit<S> {
    /// Makes it fit a graph. If that is not possible, it stays as it is.
    fn fit(&mut self, workshop: &Workshop<S>, base: &Arc<Graph>) -> Result<(), Refusals> {
        let mut graph = self.edit.applied(base)?;
        let (checked, makes) = workshop.check(&graph)?;
        let mut renewed = checked.keep_layouts(&mut graph);
        let mut touched = Touched::by(&self.edit);
        renewed.retain(|id| !touched.node(*id));
        if !renewed.is_empty() {
            debug!(nodes = ?renewed, "layouts change");
        }
        touched.renew(renewed.iter().copied());
        let is_needed = |id| touched.node(id);
        workshop.make(&graph, &checked, makes, is_needed, &mut self.made)?;
        let is_fresh = touched.fresh(base, &checked);
        self.crossing = Crossing::new(&checked, is_fresh, &workshop.session);
        self.crossfade_delay = self.crossing.delay_in(&workshop.session);
        (self.checked, self.touched, self.renewed) = (checked, touched, renewed);
        self.graph = Arc::new(graph);
        self.base = Arc::clone(base);
        Ok(())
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
    /// The queue is full, as in [`SendError::Full`].
    Full,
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

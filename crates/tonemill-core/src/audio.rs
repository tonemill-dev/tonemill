//! The audio side: it computes, and nothing else. It never allocates, frees, waits or logs.

use std::fmt;
use std::ops::Range;

use crate::chance::Chance;
use crate::condition::{Condition, Phase};
use crate::curve::blend;
use crate::exchange::Transition;
use crate::fade::{Fades, Lent, Stage, fade_in, fade_into};
use crate::graph::{CvAction, NodeId};
use crate::live::{Cv, LiveValue};
use crate::node::{Activity, Heard, Session, Stretch};
use crate::parameter::Reading;
use crate::parts::{Entrance, Name};
use crate::queue::{Address, Arrival, AudioEnd, Back, Content, Message, Selected};
use crate::schedule::{
    AudioEdge, AudioWay, CvEdge, CvOut, CvWay, Fault, Gathered, HandSize, Hands, LiveValues,
    Memory, NoteEdge, NotePlace, Outputs, Role, Running, Schedule, Slot, Steered, Turn, Wiring,
};
use crate::unit::Movement;
use crate::{
    Audio, AudioBuffer, AudioMut, Flicks, Line, NoteAction, NoteBuffer, NoteEvent, NoteOrigin,
    Sample, Transport, TransportBuffer, Transports,
};

/// How the audio side reaches sound outside the graph.
///
/// The application hands a value of its own to each call of [`AudioSide::compute`], such as one
/// that holds the buffers of its device. The samples can be there in any order:
///
/// ```
/// use tonemill_core::audio::AudioIo;
/// use tonemill_core::graph::NodeId;
/// use tonemill_core::{Audio, AudioMut};
///
/// /// The left and the right sample of each frame next to each other, as most devices want them.
/// struct Speakers<'a>(&'a mut [f32]);
///
/// impl AudioIo<f32> for Speakers<'_> {
///     fn write(&mut self, _: NodeId, first: usize, sound: Audio<'_, f32>) {
///         for (channel, samples) in sound.channels().enumerate() {
///             let frames = self.0.chunks_exact_mut(2).skip(first);
///             for (frame, sample) in frames.zip(samples) {
///                 frame[channel] = *sample;
///             }
///         }
///     }
/// }
/// ```
///
/// A device gets what the sinks give and nothing else, so clear its buffer before the call: a graph
/// can be without a sink, and a sink can have fewer channels. If several sinks lead to the same
/// buffer, add their sound to what is there.
///
/// While an [edit](crate::edit::Edit) exchanges a source or a sink for one with another layout, both
/// are there under the same id for a few milliseconds. A source is then read twice, and a sink
/// written twice: the sound of both together is what is to be heard.
pub trait AudioIo<S: Sample> {
    /// Fills a part of the sound of a source, in its layout, and says how many samples of each
    /// channel it had. The core takes the rest for silent.
    ///
    /// `first` is the place of the part in the call, counted in samples of each channel. The parts
    /// of one source come in order, and each before the sinks get theirs. So a device can use the
    /// same memory for both.
    fn read(&mut self, source: NodeId, first: usize, sound: &mut AudioMut<'_, S>) -> usize {
        let _ = (source, first, sound);
        0
    }

    /// Takes a part of the sound of a sink, in its layout.
    ///
    /// `first` is the place of the part in the call. The parts of one sink come in order.
    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, S>);
}

/// The side of the core that computes sound, from [`Core::start`](crate::control::Core::start).
///
/// It belongs to the thread on which a device asks for sound, or to whoever writes a file.
pub struct AudioSide<S> {
    session: Session,
    /// That of the seed.
    chance: Chance,
    schedule: Schedule<S>,
    queue: AudioEnd<S>,
    transports: TransportBuffer,
    /// The sample at which the control step begins that is computed next.
    next_step: u64,
    /// Samples of the last control step that the application has.
    given: usize,
    /// What comes late and was not told yet.
    late: Option<Condition>,
    /// What found nobody and was not told yet.
    lost: Option<Condition>,
    hands: Hands<S>,
}

/// The control step that is being computed.
struct Step<'a> {
    session: &'a Session,
    chance: Chance,
    transports: Transports<'a>,
    /// Its first sample.
    start: u64,
    /// The time of its last sample, at which its values hold.
    end: Flicks,
}

impl<S: Sample> AudioSide<S> {
    /// Starts with a transition that leads from nothing to the first graph. After that, no more than
    /// `edits` are ever on their way.
    pub(crate) fn new(
        session: Session,
        chance: Chance,
        mut first: Box<Transition<S>>,
        queue: AudioEnd<S>,
        transport: Transport,
        edits: usize,
    ) -> Self {
        let step = session.step();
        let mut audio = Self {
            transports: TransportBuffer::new(step, transport),
            // The first graph fades in as well.
            schedule: Schedule::new(&session, edits + 1),
            queue,
            next_step: 0,
            given: step.samples(),
            late: None,
            lost: None,
            hands: Hands::new(HandSize::default(), &session),
            session,
            chance,
        };
        first.arrive(&mut audio.schedule, &mut audio.hands);
        let transport = audio.transports.present();
        first.join(&mut audio.schedule, 0, Flicks::ZERO, &transport);
        audio.apply_edit(first, 0);
        audio
    }

    /// The time of the first sample that the next call gives.
    #[must_use]
    pub fn time(&self) -> Flicks {
        let kept = (self.session.step().samples() - self.given) as u64;
        Flicks::from_sample(self.next_step.saturating_sub(kept), self.session.rate())
    }

    /// Computes so many samples, as many as a device asks for. It can be another number each time,
    /// which makes no difference to the sound.
    ///
    /// Each call takes in what was sent, and answers when edits are
    /// [withdrawn](crate::control::ControlSide::withdraw_edits). While no device runs, a call for 0
    /// samples does only that.
    pub fn compute(&mut self, frames: usize, io: &mut (impl AudioIo<S> + ?Sized)) {
        let Self {
            queue,
            schedule,
            hands,
            ..
        } = self;
        let now = Flicks::from_sample(self.next_step, self.session.rate());
        queue.receive(self.next_step, now, |arrival| match arrival {
            Arrival::Edit(edit) => edit.arrive(schedule, hands),
            Arrival::Withdrawal(what, end) => schedule.end_curves(what, end),
        });
        let step = self.session.step().samples();
        let mut done = 0;
        while done < frames {
            if self.given == step {
                self.compute_step();
                self.given = 0;
            }
            let part = self.given..step.min(self.given.saturating_add(frames - done));
            let Schedule {
                nodes,
                plan,
                memory,
                ..
            } = &mut self.schedule;
            for &source in &plan.sources {
                if nodes[source].plays(&memory.fades) {
                    nodes[source].gather(done, part.clone(), io);
                }
            }
            for turn in memory.fades.coming().flat_map(|edit| &edit.turns) {
                nodes[turn.node].gather(done, part.clone(), io);
            }
            for &sink in &self.schedule.plan.sinks {
                let node = &self.schedule.nodes[sink];
                if !node.plays(&self.schedule.memory.fades) {
                    continue;
                }
                io.write(
                    node.id,
                    done,
                    self.schedule.memory.sound_of(node, part.clone()),
                );
            }
            done += part.len();
            self.given = part.end;
        }
    }
}

impl Step<'_> {
    const fn samples(&self) -> usize {
        self.session.step().samples()
    }

    const fn contains(&self, sample: u64) -> bool {
        self.start <= sample && sample - self.start < self.samples() as u64
    }
}

impl<S: Sample> AudioSide<S> {
    fn compute_step(&mut self) {
        let (start, rate) = (self.next_step, self.session.rate());
        let frames = 0..self.session.step().samples();
        self.next_step = start.saturating_add(frames.len() as u64);
        self.queue.tell_next_sample(self.next_step);
        let begin = Flicks::from_sample(start, rate);
        self.transports.next_step(start);
        self.hands.sent.clear();
        self.end_fades(start);
        // Before the messages, as some of them can be for what an edit brings.
        self.join_edits(begin);
        // At the same sample an edit comes before all messages.
        while let Some(moment) = self.schedule.memory.fades.next_moment(self.next_step) {
            self.apply_messages(moment, start, begin);
            if let Some(edit) = self.schedule.memory.fades.next_coming() {
                self.apply_edit(edit, start);
            }
        }
        self.apply_messages(self.next_step, start, begin);
        for untold in [&mut self.late, &mut self.lost] {
            if untold.is_some_and(|condition| self.queue.report(condition)) {
                *untold = None;
            }
        }

        while let Some(next) = self.schedule.memory.fades.next_plan(start) {
            std::mem::swap(&mut self.schedule.plan, next);
        }

        let Schedule {
            nodes,
            plan,
            memory,
            ..
        } = &mut self.schedule;
        let sent = &mut self.hands.sent;
        sent.sort_unstable_by_key(|note| (note.node, note.order));
        let mut first = 0;
        for notes in sent.chunk_by(|note, next| note.node == next.node) {
            nodes[notes[0].node].sent = first..first + notes.len();
            first += notes.len();
        }

        let step = Step {
            session: &self.session,
            chance: self.chance,
            transports: self.transports.read(frames),
            start,
            end: Flicks::from_sample(self.next_step - 1, rate),
        };
        let transport = step.transports.at_end();
        memory.fades.stop_transports(&self.transports, start);
        memory.fades.keep_together(&mut memory.values, step.end);
        memory.values.step(step.end, transport, &mut self.queue);
        let mut run = |turns: &[Turn], buffers: &[usize], memory: &mut Memory<S>, waits: bool| {
            for turn in turns {
                let node = &mut nodes[turn.node];
                if waits || node.plays(&memory.fades) {
                    let buffers = &buffers[turn.buffers..];
                    let (hands, queue) = (&mut self.hands, &mut self.queue);
                    node.run(turn.node, &step, buffers, memory, hands, queue);
                }
            }
        };
        run(&plan.turns, &plan.buffers, memory, false);
        // What comes with the next step runs beside all that, on buffers of its own.
        let mut lent = Lent::default();
        let count = memory.fades.coming().len();
        for place in 0..count {
            memory.fades.lend(place, &mut lent);
            std::mem::swap(&mut memory.buffers, &mut lent.buffers);
            run(&lent.turns, &lent.places, memory, true);
            std::mem::swap(&mut memory.buffers, &mut lent.buffers);
            memory.fades.lend(place, &mut lent);
        }
    }

    /// Applies all messages for samples before this one, in a control step that begins at `start`.
    fn apply_messages(&mut self, before: u64, start: u64, begin: Flicks) {
        while let Some(waiting) = self.queue.next_message(before) {
            let message = &waiting.message;
            let to = message.content.recipient();
            let due = message.due().filter(|_| message.held == 0);
            if let Some(due) = due.filter(|due| due.sample(self.session.rate()) < start) {
                let (count, by) = (1, begin - due);
                let late = Condition::Late { to, count, by };
                tell(&mut self.queue, &mut self.late, late);
            }
            let Schedule { book, memory, .. } = &self.schedule;
            if let Some(moment) = memory.fades.first_with(message, book) {
                self.queue.hold(waiting, moment);
                continue;
            }
            let message = self.queue.take_out(waiting);
            if !self.apply(message, start, begin) {
                let lost = Condition::NotFound { to, count: 1 };
                tell(&mut self.queue, &mut self.lost, lost);
            }
        }
    }

    /// Takes in the nodes of all edits that apply in the next control step, or should have applied
    /// by then. They run in this one already, so that it is known which of them sound before the edit,
    /// and so that new sources have their first samples in time.
    fn join_edits(&mut self, begin: Flicks) {
        let transport = self.transports.present();
        let end = self.next_step + self.session.step().samples() as u64;
        while let Some(mut edit) = self.queue.next_edit(end) {
            let sample = edit.sample.max(self.next_step);
            let applied = Back::Applied {
                edit: edit.number,
                sample,
            };
            self.queue.send_back(applied);
            edit.join(&mut self.schedule, sample, begin, &transport);
            self.schedule.memory.fades.wait(edit);
        }
    }

    /// Leads to what an edit has brought, in the control step in which it applies.
    fn apply_edit(&mut self, mut edit: Box<Transition<S>>, start: u64) {
        let last = start + self.session.step().samples() as u64 - 1;
        let end = Flicks::from_sample(last, self.session.rate());
        edit.apply(&mut self.schedule, end);
        self.schedule.memory.fades.begin(edit);
    }

    /// Gives back what has faded out by the beginning of a control step.
    fn end_fades(&mut self, start: u64) {
        while let Some((mut edit, is_last)) = self.schedule.memory.fades.end(start) {
            // Otherwise another edit has taken along what still fades, and what this one leaves
            // over as well.
            if is_last {
                edit.finish(&mut self.schedule);
            }
            self.queue.send_back(Back::Over(edit));
        }
    }

    /// `false` if there is nobody for whom the message is.
    fn apply(&mut self, message: Message, start: u64, begin: Flicks) -> bool {
        let Schedule {
            nodes,
            book,
            memory,
            ..
        } = &mut self.schedule;
        let place = |to: Address| match to {
            Address::Parameter(node, name) => nodes[book.node(node)?].parameter(|own| own == name),
            Address::Gain(edge, unit) => book.gain(edge, unit),
        };
        let values = &mut memory.values;
        let applies = message.applies();
        match message.content {
            Content::Note(node, action) => {
                let node = book.node(node).filter(|&node| nodes[node].hears_notes);
                let Some(node) = node else { return false };
                let event = NoteEvent::new(applies.max(start), action);
                self.hands.send(node, event);
            }
            Content::Value(to, value) => {
                let Some(place) = place(to) else { return false };
                let over = values.moves(place).set(value);
                self.queue.give_back(over);
            }
            Content::Curve(to, curve) => {
                let Some(place) = place(to) else {
                    self.queue.give_back(Some(curve.into_curve()));
                    return false;
                };
                let transport = self.transports.present();
                let over = values.moves(place).follow(curve, begin, &transport);
                self.queue.give_back(over);
            }
            Content::Transport(transport) => {
                self.transports.change(transport);
                values.wake_in_music();
            }
        }
        true
    }
}

/// Tells the application what came late or found nobody. If there is no room, it learns later how
/// much that was, and only of the first where it was sent.
fn tell<S: Sample>(queue: &mut AudioEnd<S>, untold: &mut Option<Condition>, condition: Condition) {
    use Condition::{Late, NotFound};

    match (untold, condition) {
        (Some(Late { count, by, .. }), Late { by: other, .. }) => {
            *count += 1;
            *by = other.max(*by);
        }
        (Some(NotFound { count, .. }), _) => *count += 1,
        (untold, condition) => {
            if !queue.report(condition) {
                *untold = Some(condition);
            }
        }
    }
}

impl<S> fmt::Debug for AudioSide<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioSide")
            .field("session", &self.session)
            .field("next_step", &self.next_step)
            .finish_non_exhaustive()
    }
}

impl<S: Sample> Schedule<S> {
    /// Lets the curves in progress for some of the values stop at a time.
    fn end_curves(&mut self, what: Selected, time: Flicks) {
        let Self {
            nodes,
            book,
            memory,
            ..
        } = self;
        let LiveValues { all, moving, .. } = &mut memory.values;
        let end = |place: Slot| all[place].value.end_at(time);
        match what {
            Selected::Everything => moving.iter().copied().for_each(end),
            Selected::Node(node) => {
                if let Some(node) = book.node(node) {
                    nodes[node].parameters.iter().for_each(end);
                }
            }
            Selected::Parameter(node, name) => {
                let node = book.node(node).map(|node| &nodes[node]);
                let slot = node.and_then(|node| node.parameter(|own| own.name == name));
                slot.into_iter().for_each(end);
            }
            Selected::Gain(edge) => book.any_gain(edge).into_iter().for_each(end),
        }
    }
}

impl LiveValues {
    /// A value that something is sent to, so that it has to be computed from here on.
    fn moves(&mut self, place: Slot) -> &mut LiveValue {
        self.wake(place);
        &mut self.all[place].value
    }

    /// Computes all values that move, for the control step that ends at this time.
    fn step<S: Sample>(&mut self, end: Flicks, transport: &Transport, queue: &mut AudioEnd<S>) {
        let Self {
            all,
            moving,
            in_music,
            were_held,
        } = self;
        moving.retain(|&place| {
            let playing = &mut all[place];
            playing.is_moving = if playing.is_steered {
                // Its node computes it. It is here for a withdrawal of everything.
                playing.value.has_curve()
            } else {
                queue.give_back(playing.value.step(end, transport, None));
                *were_held |= playing.value.is_held();
                !playing.value.is_settled()
            };
            if !playing.is_moving && playing.value.has_quarter_notes() && !playing.is_in_music {
                playing.is_in_music = true;
                in_music.push(place);
            }
            playing.is_moving
        });
    }
}

impl<S: Sample> Gathered<S> {
    /// Asks the application for a part of the next control step.
    fn gather(
        &mut self,
        id: NodeId,
        first: usize,
        part: Range<usize>,
        io: &mut (impl AudioIo<S> + ?Sized),
    ) {
        let mut sound = self.buffer.write(part.clone());
        let had = io.read(id, first, &mut sound).min(part.len());
        sound.slice_mut(had..part.len()).silence();
        self.sounds |= had > 0;
        self.missing += (part.len() - had) as u64;
    }
}

impl<S: Sample> Running<S> {
    /// Asks the application for a part of the next control step, if the node is a source.
    fn gather(&mut self, first: usize, part: Range<usize>, io: &mut (impl AudioIo<S> + ?Sized)) {
        if let Role::Source(gathered) = &mut self.role {
            gathered.gather(self.id, first, part, io);
        }
    }

    /// Whether it is there in the control step that begins here. A plan can name nodes that have
    /// faded out, until the next one takes its place.
    fn plays(&self, fades: &Fades<S>) -> bool {
        let has_left = |fade| fades.is_over(fade);
        !matches!(self.role, Role::Vacant)
            && !self.waits
            && !self.wiring.leaves.is_some_and(has_left)
    }

    /// The place of the parameter with such a name.
    fn parameter(&self, is_it: impl Fn(Name) -> bool) -> Option<Slot> {
        let place = self.names.iter().position(|name| is_it(*name))?;
        Some(self.parameters.at(place))
    }

    /// Computes one control step in the place of the node. `buffers` begins with those of the node.
    fn run(
        &mut self,
        place: Slot,
        step: &Step<'_>,
        buffers: &[usize],
        memory: &mut Memory<S>,
        hands: &mut Hands<S>,
        queue: &mut AudioEnd<S>,
    ) {
        let is_new = std::mem::take(&mut self.is_new);
        let sent = std::mem::take(&mut self.sent);
        // Outputs give only numbers, but a gain can lead beyond them. A filter that heard that once
        // would never forget it.
        let mut is_right = true;
        for steered in self
            .wiring
            .steered
            .chunk_by_mut(|a, b| a.parameter == b.parameter)
        {
            memory.steer(steered, step, is_new, queue);
        }
        let mut buffers = buffers.iter().copied();
        for input in &mut self.wiring.inputs.audio {
            if input.is_fading {
                for edges in input.edges.chunk_by_mut(|a, b| a.number == b.number) {
                    memory.hear_fading(edges, &mut buffers, step, &mut hands.gains, &mut is_right);
                }
                continue;
            }
            for (edge, own) in input.edges.iter_mut().zip(&mut buffers) {
                let way = edge.way.as_ref();
                edge.heard = way.and_then(|way| {
                    memory.hear(
                        way,
                        own,
                        way.may_share,
                        step,
                        &mut hands.gains,
                        &mut is_right,
                    )
                });
            }
        }
        for edges in &mut self.wiring.inputs.cv {
            for edges in edges.chunk_by_mut(|a, b| a.number == b.number) {
                memory.read_cv(edges, step, &mut is_right);
            }
        }
        for (output, buffer) in memory.outputs[place].audio.iter_mut().zip(buffers) {
            output.buffer = buffer;
        }
        is_right &= match &mut self.role {
            Role::Sink | Role::Vacant => true,
            Role::Source(gathered) => {
                let output = &mut memory.outputs[place].audio[0];
                let buffer = &mut memory.buffers[output.buffer];
                std::mem::swap(buffer, &mut gathered.buffer);
                output.silent = !std::mem::take(&mut gathered.sounds);
                let is_right = output.silent || mend(buffer);
                let (source, samples) = (self.id, gathered.missing);
                if samples > 0 && queue.report(Condition::SourceTooShort { source, samples }) {
                    gathered.missing = 0;
                }
                is_right
            }
            Role::Node(_) => {
                memory.collect_notes(&self.wiring, sent, step, hands);
                self.compute(place, step, memory, hands, is_new)
            }
        };
        let fades = &memory.fades;
        if fades.is_running() {
            for output in &mut memory.outputs[place].audio {
                let sound = memory.buffers[output.buffer].read(0..step.samples());
                output.find_onset(sound, step.start, fades.inaudible);
            }
        }
        let node = self.id;
        if !is_right || self.fault.is_some() {
            let condition = |phase| Condition::NotANumber { node, phase };
            note_fault(&mut self.fault, !is_right, step, queue, condition);
        }
        if memory.values.were_held {
            for timed in &mut self.timed {
                let is_held = memory.values.all[timed.slot].value.is_held();
                if is_held || timed.held.is_some() {
                    let parameter = timed.number;
                    let condition = |phase| Condition::Held {
                        node,
                        parameter,
                        phase,
                    };
                    note_fault(&mut timed.held, is_held, step, queue, condition);
                }
            }
        }
        let count = self.dropped;
        if count > 0 && queue.report(Condition::NotesDropped { node, count }) {
            self.dropped = 0;
        }
    }

    /// Lets the node fill its outputs. `false` if some of it were not numbers, which are 0 then.
    fn compute(
        &mut self,
        place: Slot,
        step: &Step<'_>,
        memory: &mut Memory<S>,
        hands: &mut Hands<S>,
        is_new: bool,
    ) -> bool {
        let Role::Node(node) = &mut self.role else {
            return true;
        };
        let Outputs { audio, cv, notes } = &mut memory.outputs[place];
        // The buffers leave their places while the node writes to them and reads others.
        for output in &mut *audio {
            std::mem::swap(&mut memory.buffers[output.buffer], &mut output.taken);
            output.asked = false;
        }
        for output in &mut *cv {
            output.line = output.line.still();
        }
        notes.iter_mut().for_each(NoteBuffer::clear);

        let frames = 0..step.samples();
        let gone = self.wiring.leaves;
        let gone = gone.and_then(|edit| memory.fades.transports(edit, frames));
        let transports = gone.as_ref().unwrap_or(&step.transports);
        let heard = Heard {
            session: step.session,
            chance: step.chance,
            node: self.id,
            inputs: &self.wiring.inputs,
            buffers: &memory.buffers,
            parameters: memory.values.all.all(self.parameters),
            notes: &hands.notes,
            transport: &transports.at_start,
            changes: transports.changes,
            step_start: step.start,
            offset: 0,
            frames: step.session.step().samples(),
        };
        if !self.rests || heard.wakes() {
            node.begin_step(&heard.controls());
            node.compute(&mut Stretch::new(heard, audio, cv, notes));
            self.rests = node.end_step() == Activity::Resting;
        }

        let mut is_right = true;
        for output in audio {
            output.silent = !output.asked;
            is_right &= output.silent || mend(&mut output.taken);
            let buffer = &mut memory.buffers[output.buffer];
            std::mem::swap(buffer, &mut output.taken);
        }
        for output in cv {
            let line = output.line;
            if !output.unit.takes(line.end().into()) {
                output.line = Line::new(line.start(), S::ZERO, step.session.step());
                is_right = false;
            }
            if is_new {
                // It has always been there.
                output.line = output.line.still();
            }
        }
        let dropped = notes.iter().map(|notes| notes.dropped() as u64);
        self.dropped += dropped.sum::<u64>();
        is_right
    }
}

/// Tells the application when something that lasts begins, and when it is over. If there is no room,
/// it does so later, also when it is over by then.
fn note_fault<S: Sample>(
    noted: &mut Option<Fault>,
    is_there: bool,
    step: &Step<'_>,
    queue: &mut AudioEnd<S>,
    condition: impl Fn(Phase) -> Condition,
) {
    let fault = noted.get_or_insert(Fault {
        last: step.start,
        is_told: false,
    });
    if is_there {
        fault.last = step.start;
    }
    if !fault.is_told {
        fault.is_told = queue.report(condition(Phase::Begins));
    } else if step.start - fault.last >= u64::from(step.session.rate().hz())
        && queue.report(condition(Phase::Ends))
    {
        *noted = None;
    }
}

impl<S: Sample> Memory<S> {
    /// The sound that a sink has for the application.
    fn sound_of<'a>(&'a self, sink: &'a Running<S>, frames: Range<usize>) -> Audio<'a, S> {
        let input = &sink.wiring.inputs.audio[0];
        let buffer = input.edges.last().and_then(|edge| edge.heard);
        let sound = buffer.map_or(&*input.silence, |buffer| &self.buffers[buffer]);
        sound.read(frames)
    }

    /// Computes a parameter on which CV acts, or has until now. All of these edges lead to it, each
    /// in the place of the one before it.
    fn steer(
        &mut self,
        edges: &mut [Steered],
        step: &Step<'_>,
        is_new: bool,
        queue: &mut AudioEnd<S>,
    ) {
        let Self {
            outputs,
            values,
            fades,
            ..
        } = self;
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        fades.arrive(arrivals, step.start);
        let act = |way: &CvWay, end: fn(Line<S>) -> S, gain: f64| {
            let &CvOut { line, unit } = outputs.cv(way.from);
            let amount = scaled(end(line).into(), gain);
            match way.action {
                CvAction::Replaces => Cv::Replaces(amount, unit),
                CvAction::Moves => Cv::Moves(amount),
            }
        };
        let read = |edge: &Steered, values: &LiveValues| {
            let way = edge.way.as_ref()?;
            let gain = values.all[way.gain].value.reading().now;
            Some(act(way, Line::end, gain))
        };
        let parameter = edges[0].parameter;
        // The value leaves its place, as the gains are among the same values.
        let mut value = std::mem::replace(&mut values.all[parameter].value, LiveValue::vacant());
        let mut heard = edges.iter().filter(|edge| edge.arrival.is_heard());
        let whole = heard
            .clone()
            .find(|edge| edge.arrival.stage == Stage::Whole);
        if let (true, Some(whole)) = (is_new, whole) {
            // The CV that a node hears from its first step on was always there.
            value.join(whole.way.as_ref().map(|way| {
                let gain = values.all[way.gain].value.reading().before;
                act(way, Line::start, gain)
            }));
        }
        let is_fading = heard.any(|edge| edge.arrival.stage != Stage::Whole);
        let transport = step.transports.at_end();
        let over = if is_fading {
            let ways = edges
                .iter()
                .filter(|edge| edge.arrival.is_heard())
                .map(|edge| {
                    let share = fades.share(edge.arrival.stage, step.samples());
                    (read(edge, values), share.map(|share| share.now.into()))
                });
            value.step_through(step.end, transport, ways)
        } else {
            let cv = whole.and_then(|whole| read(whole, values));
            value.step(step.end, transport, cv)
        };
        values.were_held |= value.is_held();
        values.all[parameter].value = value;
        queue.give_back(over);
    }

    /// Reads the edges to one number of a CV input, each in the place of the one before it. The
    /// last one says what is heard.
    fn read_cv(&self, edges: &mut [CvEdge<S>], step: &Step<'_>, is_right: &mut bool) {
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        self.fades.arrive(arrivals, step.start);
        // Without an edge there is 0.
        let mut ends = [S::ZERO; 2];
        for edge in edges.iter().filter(|edge| edge.arrival.is_heard()) {
            let next = edge.way.map_or([S::ZERO; 2], |(from, gain)| {
                let line = self.outputs.cv(from).line;
                let gain = self.values.all[gain].value.reading();
                [(line.start(), gain.before), (line.end(), gain.now)].map(|(value, gain)| {
                    let value = scaled(value, gain);
                    let takes = edge.unit.takes(value.into());
                    *is_right &= takes;
                    if takes { value } else { S::ZERO }
                })
            });
            let Some(share) = self.fades.share(edge.arrival.stage, step.samples()) else {
                ends = next;
                continue;
            };
            let fade = |from: S, to: S, share: S| {
                let ends = [from.into(), to.into()];
                S::from_f64(blend(Movement::Sum, ends, share.into()))
            };
            ends = [
                fade(ends[0], next[0], share.before),
                fade(ends[1], next[1], share.now),
            ];
        }
        if let Some((last, before)) = edges.split_last_mut() {
            // A last one that leads nowhere is there only until its fade is over.
            let is_there = last.way.is_some() || last.arrival.stage != Stage::Whole;
            last.heard = is_there.then(|| Line::new(ends[0], ends[1], step.session.step()));
            for edge in before {
                edge.heard = None;
            }
        }
    }

    /// Hears the edges to one number of an input, each in the place of the one before it. The last
    /// one says what is heard.
    fn hear_fading(
        &mut self,
        edges: &mut [AudioEdge],
        buffers: &mut impl Iterator<Item = usize>,
        step: &Step<'_>,
        gains: &mut [S],
        is_right: &mut bool,
    ) {
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        self.fades.arrive(arrivals, step.start);
        // What is still to be changed needs memory of its own.
        let is_fading = edges
            .iter()
            .any(|edge| matches!(edge.arrival.stage, Stage::Fades(_)));
        let mut heard: Option<usize> = None;
        for (edge, own) in edges.iter_mut().zip(buffers) {
            edge.heard = None;
            if !edge.arrival.is_heard() {
                continue;
            }
            let stage = edge.arrival.stage;
            let onset = |way: &AudioWay| self.outputs[way.from.node].audio[way.from.place].onset;
            let at_once = match (edge.arrival.coming, &edge.way) {
                (Some(coming), Some(way)) => match coming.entrance {
                    Entrance::Begins => onset(way) >= self.fades.first(coming),
                    entrance => entrance == Entrance::AtOnce,
                },
                _ => false,
            };
            let next = edge.way.as_ref().and_then(|way| {
                self.hear(way, own, way.may_share && !is_fading, step, gains, is_right)
            });
            let Some(share) = self.fades.share(stage, step.samples()) else {
                heard = next;
                continue;
            };
            heard = match (heard, next) {
                (Some(before), next) => {
                    let mut sound =
                        std::mem::replace(&mut self.buffers[before], AudioBuffer::new(0, 1));
                    let next = next.map(|next| &self.buffers[next]);
                    fade_into(&mut sound, next, share, at_once);
                    self.buffers[before] = sound;
                    Some(before)
                }
                (None, Some(next)) => {
                    fade_in(&mut self.buffers[next], share, at_once);
                    Some(next)
                }
                (None, None) => None,
            };
        }
        if let Some(last) = edges.last_mut() {
            last.heard = heard;
        }
    }

    /// The buffer with the sound behind an edge: `own`, or that of the output if the reader may
    /// share it. `None` if it is silent.
    #[inline]
    fn hear(
        &mut self,
        way: &AudioWay,
        own: usize,
        may_share: bool,
        step: &Step<'_>,
        gains: &mut [S],
        is_right: &mut bool,
    ) -> Option<usize> {
        let output = &self.outputs[way.from.node].audio[way.from.place];
        if output.silent {
            return None;
        }
        let gain = self.values.all[way.gain].value.reading();
        let is_one = gain == Reading::ONE;
        if is_one && may_share {
            return Some(output.buffer);
        }
        let frames = step.samples();
        let mut buffer = std::mem::replace(&mut self.buffers[own], AudioBuffer::new(0, 1));
        let mut sound = buffer.write(0..frames);
        let from = &self.buffers[output.buffer];
        way.conversion.apply(from.read(0..frames), &mut sound);
        if !is_one {
            let (before, now) = (S::from_f64(gain.before), S::from_f64(gain.now));
            Line::new(before, now, step.session.step()).write(0, gains);
            for channel in sound.channels_mut() {
                for (sample, gain) in channel.iter_mut().zip(&*gains) {
                    *sample *= *gain;
                }
            }
        }
        // Smaller gains lead from numbers to numbers, and most edges have one of those.
        let is_small = gain.before.abs() <= 1.0 && gain.now.abs() <= 1.0;
        if !(is_small && way.conversion.is_unchanged()) {
            *is_right &= mend(&mut buffer);
        }
        self.buffers[own] = buffer;
        Some(own)
    }

    /// Everything of notes that reaches a node, in the order of time and with where it came from.
    ///
    /// Each edge gives notes until the sample at which another one takes its place. There, all notes
    /// end that it has given. A node that an edit takes away hears nothing from then on, and what
    /// sounds in it ends with its fade.
    fn collect_notes(
        &self,
        wiring: &Wiring<S>,
        sent: Range<usize>,
        step: &Step<'_>,
        hands: &mut Hands<S>,
    ) {
        let Hands { notes, order, .. } = hands;
        let (sent, edges) = (&hands.sent[sent], &wiring.inputs.notes);
        notes.clear();
        if sent.is_empty() && edges.is_empty() {
            // As at most nodes.
            return;
        }
        order.clear();
        order.extend(sent.iter().enumerate().map(|(event, note)| NotePlace {
            sample: note.event.sample,
            edge: None,
            event: Some(event),
        }));
        let leaves = wiring.leaves.and_then(|edit| self.fades.moment(edit));
        let leaves = leaves.unwrap_or(u64::MAX);
        let mut next: Option<(NoteOrigin, u64)> = None;
        for (place, edge) in edges.iter().enumerate().rev() {
            let end = next.filter(|(origin, _)| *origin == edge.origin);
            let end = end.map_or(u64::MAX, |(_, end)| end);
            let begin = edge.coming.map_or(0, |coming| self.fades.first(coming));
            next = Some((edge.origin, begin.min(end)));
            if begin >= end {
                continue;
            }
            let place = |sample, event| NotePlace {
                sample,
                edge: Some(place),
                event,
            };
            let heard = begin..end.min(leaves);
            // The output of an edge that was there before can be gone.
            if let Some((from, _)) = edge.way.filter(|_| heard.end > step.start) {
                let events = self.outputs.notes(from).events().iter().enumerate();
                let events = events.filter(|(_, note)| heard.contains(&note.sample));
                order.extend(events.map(|(event, note)| place(note.sample, Some(event))));
            }
            if edge.has_given && end < leaves && step.contains(end) {
                order.push(place(end, None));
            }
        }
        // An event is large, so only its place is moved about.
        order.sort_unstable();
        notes.extend(order.iter().filter_map(|place| {
            let Some(edge) = place.edge else {
                return Some(sent[place.event?].event);
            };
            let NoteEdge { way, origin, .. } = &edges[edge];
            let Some(event) = place.event else {
                let end = NoteEvent::new(place.sample, NoteAction::AllEnd);
                return Some(end.through(*origin, 1.0));
            };
            let (from, gain) = (*way)?;
            let gain = self.values.all[gain].value.reading().now;
            Some(self.outputs.notes(from).events()[event].through(*origin, gain))
        }));
    }
}

/// A control value behind a gain. Silence in decibels is minus infinity, and a gain of 0 makes 0 of
/// that as well.
fn scaled<S: Sample>(value: S, gain: f64) -> S {
    if gain == 0.0 {
        S::ZERO
    } else {
        value * S::from_f64(gain)
    }
}

/// Puts 0 in the place of what is infinite or not a number, and says whether there was nothing of
/// it.
fn mend<S: Sample>(buffer: &mut AudioBuffer<S>) -> bool {
    // Only what is finite gives 0.
    let is_right = |sample: S| sample * S::ZERO == S::ZERO;
    let samples = buffer.samples_mut();
    // All of them are looked at, so that it is computed with vectors.
    let all_right = samples
        .iter()
        .fold(true, |right, sample| right & is_right(*sample));
    if !all_right {
        for sample in samples.iter_mut().filter(|sample| !is_right(**sample)) {
            *sample = S::ZERO;
        }
    }
    all_right
}

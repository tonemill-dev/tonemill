//! The audio side: it computes, and nothing else. It never allocates, frees, waits or logs.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;

use crate::chance::Chance;
use crate::condition::{Condition, Phase};
use crate::curve::{Curve, blend};
use crate::exchange::{Pasts, Transition};
use crate::fade::{Fades, Lent, Stage, fade_in, fade_into, span_of};
use crate::graph::{CvAction, NodeId};
use crate::live::{Cv, LiveValue};
use crate::node::{Activity, Heard, Session, Stretch};
use crate::parameter::Reading;
use crate::parts::{Coming, Entrance, Name};
use crate::past::{NotePast, Onset, StepEnd, arrive};
use crate::queue::{Address, Arrival, AudioEnd, Back, Content, Rank, Selected, Waiting};
use crate::schedule::awake::Nodes;
use crate::schedule::{
    AudioEdge, AudioWay, CvEdge, CvWay, Fault, Gathered, HandSize, Hands, LagStage, Lead,
    LiveValues, Memory, NoteEdge, NotePlace, Output, Outputs, Plan, Planned, Playing, Role,
    Running, Schedule, Slot, Steered, Storer, Turn, Wiring,
};
use crate::transport::{LagSpan, TransportPast};
use crate::unit::Movement;
use crate::{
    Audio, AudioBuffer, AudioMut, Flicks, Line, NoteAction, NoteBuffer, NoteEvent, Sample,
    Transport, TransportBuffer, Transports,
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
    /// The changes of the transport for nodes that hear the music later.
    past: TransportPast,
    /// The sample at which the control step begins that is computed next.
    next_step: u64,
    /// Samples of the last control step that the application has.
    given: usize,
    /// What comes late and was not told yet.
    late: Option<Condition>,
    /// What found nobody and was not told yet.
    lost: Option<Condition>,
    /// Changes of the transport that some nodes have not heard, and of which the application was not
    /// told yet.
    skipped: u64,
    hands: Hands<S>,
    /// The memory of edits that are over, to which somebody can still look back.
    pasts: VecDeque<Box<Pasts<S>>>,
}

/// The control step that is being computed, or a stretch of it in a loop. If that is known to be `WHOLE`,
/// the compiler leaves out what only stretches need.
struct Step<'a, const WHOLE: bool> {
    session: &'a Session,
    chance: Chance,
    /// Which samples of the control step.
    frames: Range<usize>,
    /// The transport of the whole control step.
    buffer: &'a TransportBuffer,
    /// That of these samples.
    transports: Transports<'a>,
    past: &'a TransportPast,
    /// The number of the control step, from 1 on.
    number: u64,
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
            past: TransportPast::new(transport),
            // The first graph fades in as well.
            schedule: Schedule::new(&session, edits + 1),
            queue,
            next_step: 0,
            given: step.samples(),
            late: None,
            lost: None,
            skipped: 0,
            hands: Hands::new(HandSize::default(), &session, transport),
            pasts: VecDeque::with_capacity(edits + 1),
            session,
            chance,
        };
        first.arrive(&mut audio.schedule, &mut audio.hands);
        let transport = audio.transports.present();
        first.join(&mut audio.schedule, 0, (1, Flicks::ZERO), &transport);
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
                    let source = nodes.in_turn(source);
                    source.gather(done, part.clone(), io);
                }
            }
            for turn in memory.fades.coming().flat_map(|edit| &edit.turns) {
                let node = nodes.in_turn(turn.node);
                node.gather(done, part.clone(), io);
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

impl<const WHOLE: bool> Step<'_, WHOLE> {
    /// Samples in the control step.
    const fn samples(&self) -> usize {
        self.session.step().samples()
    }

    /// Whether what a node does once in a control step before all sound is still to be done.
    const fn begins(&self) -> bool {
        WHOLE || self.frames.start == 0
    }

    /// Whether nothing of the control step comes after this.
    const fn ends(&self) -> bool {
        WHOLE || self.frames.end == self.samples()
    }

    const fn is_whole(&self) -> bool {
        self.begins() && self.ends()
    }

    /// Which samples of the control step.
    const fn frames(&self) -> Range<usize> {
        if WHOLE {
            0..self.samples()
        } else {
            self.frames.start..self.frames.end
        }
    }

    /// The samples of the clock.
    const fn on_clock(&self) -> Range<u64> {
        let Range { start, end } = self.frames();
        self.start + start as u64..self.start + end as u64
    }

    /// A stretch of this one.
    fn during(&self, frames: Range<usize>) -> Step<'_, false> {
        Step {
            session: self.session,
            chance: self.chance,
            transports: self.buffer.read(frames.clone()),
            frames,
            buffer: self.buffer,
            past: self.past,
            number: self.number,
            start: self.start,
            end: self.end,
        }
    }
}

/// Runs the nodes of a plan in a control step, but for those that are left out.
fn run_awake<S: Sample>(
    plan: &mut Plan,
    step: &Step<'_, true>,
    nodes: &mut Nodes<S>,
    memory: &mut Memory<S>,
    hands: &mut Hands<S>,
    queue: &mut AudioEnd<S>,
) {
    debug_assert_eq!(plan.awake.now(), step.number);
    let mut next = 0;
    while let Some(places) = plan.next_turn(next) {
        let place = places.start;
        next = places.end;
        match plan.turns[place] {
            Planned::Turn(turn) => {
                let node = nodes.in_turn(turn.node);
                node.take_turn(&turn, step, &plan.buffers, memory, hands, queue);
                node.end_turn(&turn, place, step, memory, plan);
            }
            Planned::Loop { .. } => {
                let own = &plan.turns[places.clone()];
                run_all(own, &plan.buffers, step, nodes, memory, hands, queue);
                for at in places {
                    if let Planned::Turn(turn) = plan.turns[at] {
                        nodes[turn.node].end_turn(&turn, place, step, memory, plan);
                    }
                }
            }
        }
        plan.awake.rest(place);
    }
}

/// Runs all of some nodes of a plan in a control step, or in a stretch of it.
fn run_all<S: Sample, const WHOLE: bool>(
    planned: &[Planned],
    buffers: &[usize],
    step: &Step<'_, WHOLE>,
    nodes: &mut Nodes<S>,
    memory: &mut Memory<S>,
    hands: &mut Hands<S>,
    queue: &mut AudioEnd<S>,
) {
    let mut rest = planned;
    while let Some((next, after)) = rest.split_first() {
        rest = after;
        match *next {
            Planned::Turn(turn) => {
                let node = nodes.in_turn(turn.node);
                node.take_turn(&turn, step, buffers, memory, hands, queue);
            }
            Planned::Loop { count, stretch } => {
                let (own, after) = rest.split_at(count);
                rest = after;
                let Range {
                    mut start,
                    end: last,
                } = step.frames();
                while start < last {
                    let end = start.saturating_add(stretch).min(last);
                    let step = step.during(start..end);
                    run_all(own, buffers, &step, nodes, memory, hands, queue);
                    start = end;
                }
            }
        }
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
        self.hands.lag = None;
        let number = start / self.session.step().samples() as u64 + 1;
        self.schedule.plan.awake.begin_step(number);
        self.end_fades(start, number);
        // Before the messages, as some of them can be for what an edit brings.
        self.join_edits(number, begin);
        while let Some(rank) = self.schedule.memory.fades.next_rank(self.next_step) {
            self.apply_messages(rank, start, begin);
            if let Some(edit) = self.schedule.memory.fades.next_coming() {
                self.apply_edit(edit, start);
            }
        }
        let after = Rank {
            sample: self.next_step,
            order: 0,
        };
        self.apply_messages(after, start, begin);
        let changes = self.transports.changes();
        if !changes.is_empty() {
            self.schedule.plan.wake_all();
        }
        self.skipped += self.past.keep(changes, start, self.schedule.plan.lag);
        let count = self.skipped;
        if count > 0 && self.queue.report(Condition::TransportSkipped { count }) {
            self.skipped = 0;
        }
        for untold in [&mut self.late, &mut self.lost] {
            if untold.is_some_and(|condition| self.queue.report(condition)) {
                *untold = None;
            }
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
            nodes.reach(plan, notes[0].node).sent = first..first + notes.len();
            first += notes.len();
        }

        let step = Step::<true> {
            session: &self.session,
            chance: self.chance,
            transports: self.transports.read(frames.clone()),
            frames,
            buffer: &self.transports,
            past: &self.past,
            number,
            start,
            end: Flicks::from_sample(self.next_step - 1, rate),
        };
        let transport = step.transports.at_end();
        memory.fades.keep_together(&mut memory.values, step.end);
        memory.values.stir(nodes, plan, number);
        memory.values.keep(number, step.end, transport);
        memory.values.step(step.end, transport, &mut self.queue);
        for (moment, heir) in memory.fades.heirs(start) {
            // Another edit since then can let sound reach the new node sooner.
            let begin = nodes[heir.new].wiring.first_sound(&memory.fades);
            if memory.fades.is_fading_in(begin.unwrap_or(moment), start) {
                nodes.hand_over(plan, heir, number);
            }
        }
        let (hands, queue) = (&mut self.hands, &mut self.queue);
        run_awake(plan, &step, nodes, memory, hands, queue);
        // What comes with the next step runs beside all that, on buffers of its own.
        let mut lent = Lent::default();
        let count = memory.fades.coming().len();
        for place in 0..count {
            memory.fades.lend(place, &mut lent);
            std::mem::swap(&mut memory.buffers, &mut lent.buffers);
            for turn in &lent.turns {
                let buffers = &lent.places[turn.buffers..];
                let node = nodes.in_turn(turn.node);
                node.run(turn.node, &step, buffers, memory, hands, queue);
            }
            std::mem::swap(&mut memory.buffers, &mut lent.buffers);
            memory.fades.lend(place, &mut lent);
        }
        self.hands.sent.retain(|note| {
            let is_heard = note.event.sample < nodes[note.node].heard_until;
            if is_heard {
                self.queue.make_room();
            }
            !is_heard
        });
    }

    /// Applies all messages that come before a rank, in a control step that begins at `start`.
    fn apply_messages(&mut self, before: Rank, start: u64, begin: Flicks) {
        while let Some(waiting) = self.queue.next_message(before) {
            let message = &waiting.message;
            let to = message.content.recipient();
            let due = message.due().filter(|_| waiting.held.is_none());
            if let Some(due) = due.filter(|due| due.sample(self.session.rate()) < start) {
                let (count, by) = (1, begin - due);
                let late = Condition::Late { to, count, by };
                tell(&mut self.queue, &mut self.late, late);
            }
            let Schedule { book, memory, .. } = &self.schedule;
            // One that has not joined applies in the next control step at the earliest, and never before
            // its time.
            let queued = self.queue.edits();
            let queued = queued.map(|edit| (edit, edit.sample.max(self.next_step)));
            if let Some(edit) = memory.fades.first_with(message, book, queued) {
                self.queue.hold(waiting, edit);
                continue;
            }
            self.queue.take_out(message);
            if !self.apply(waiting, start, begin) {
                let lost = Condition::NotFound { to, count: 1 };
                tell(&mut self.queue, &mut self.lost, lost);
            }
        }
    }

    /// Takes in the nodes of all edits that apply in the next control step, or should have applied
    /// by then. They run in this one already, so that it is known which of them sound before the edit,
    /// and so that new sources have their first samples in time.
    fn join_edits(&mut self, number: u64, begin: Flicks) {
        let transport = self.transports.present();
        let end = self.next_step + self.session.step().samples() as u64;
        loop {
            let fades = &self.schedule.memory.fades;
            let moment = |edit: &_| fades.moment_of(edit, self.next_step);
            let Some((mut edit, sample)) = self.queue.next_edit(end, moment) else {
                break;
            };
            let applied = Back::Applied {
                edit: edit.number,
                sample,
            };
            self.queue.send_back(applied);
            edit.join(&mut self.schedule, sample, (number, begin), &transport);
            self.schedule.memory.fades.wait(edit);
        }
    }

    /// Leads to what an edit has brought, in the control step in which it applies.
    fn apply_edit(&mut self, mut edit: Box<Transition<S>>, start: u64) {
        let last = start + self.session.step().samples() as u64 - 1;
        let end = Flicks::from_sample(last, self.session.rate());
        edit.apply(&mut self.schedule, end);
        for &(place, value) in &edit.moved {
            if let Some(value) = value {
                let over = self.schedule.memory.values.moves(place).set(value);
                self.queue.give_back(over);
            }
        }
        self.schedule.memory.fades.begin(edit);
    }

    /// Gives back what has faded out by the beginning of the control step with this number, and memory to
    /// which nobody looks back any more.
    fn end_fades(&mut self, start: u64, number: u64) {
        for place in (0..self.pasts.len()).rev() {
            if self.pasts[place].release(&mut self.schedule, number) {
                if let Some(pasts) = self.pasts.swap_remove_back(place) {
                    self.queue.send_back(Back::Past(pasts));
                }
            }
        }
        while let Some((mut edit, is_last)) = self.schedule.memory.fades.end(start) {
            // Otherwise another edit has taken along what still fades, and what this one leaves
            // over as well.
            if is_last {
                edit.finish(&mut self.schedule, number);
            }
            let schedule = &mut self.schedule;
            let stays = |pasts: &mut Box<Pasts<S>>| !pasts.release(schedule, number);
            self.pasts.extend(edit.pasts.take_if(stays));
            self.queue.send_back(Back::Over(edit));
        }
    }

    /// `false` if there is nobody for whom the message is.
    fn apply(&mut self, waiting: Waiting, start: u64, begin: Flicks) -> bool {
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
        let Memory { values, fades, .. } = memory;
        // What an edit moves gives way to what counts from later on, however long that has waited.
        let own = waiting.own_rank();
        match waiting.message.content {
            Content::Note(node, action) => {
                let node = book.node(node).filter(|&node| nodes[node].hears_notes);
                let Some(node) = node else {
                    self.queue.make_room();
                    return false;
                };
                let event = NoteEvent::new(waiting.rank().sample.max(start), action);
                self.hands.send(node, &event);
            }
            Content::Value(to, value) => {
                let Some(place) = place(to) else { return false };
                fades.overtake(place, own, self.queue.edits_mut());
                let over = values.moves(place).set(value);
                self.queue.give_back(over);
            }
            Content::Curve(to, curve) => {
                let Some(place) = place(to) else {
                    self.queue.give_back(Some(curve.into_curve()));
                    return false;
                };
                fades.overtake(place, own, self.queue.edits_mut());
                let transport = self.transports.present();
                let over = values.moves(place).follow(curve, begin, &transport);
                self.queue.give_back(over);
            }
            Content::Transport(transport) => {
                self.transports.change(transport);
                values.move_in_music();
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
        self.begin_moving(place);
        &mut self.all[place].value
    }

    /// Reaches all nodes for which a parameter or a gain of CV may move in a control step. They have to
    /// look at it, and to say when the tempo holds a time. With CV or latency they work out where it stands
    /// themselves.
    fn stir<S: Sample>(&self, nodes: &mut Nodes<S>, plan: &mut Plan, number: u64) {
        for &place in self.moving.iter().chain(&self.kept) {
            if let Some(owner) = self.all[place].owner {
                nodes.reach(plan, owner).stirred = number;
            }
        }
    }

    /// Keeps where all bases stand at the end of a control step, for those that hear the music later.
    fn keep(&mut self, number: u64, end: Flicks, transport: &Transport) {
        let Self {
            all,
            kept,
            in_music,
            ..
        } = self;
        kept.retain(|&place| {
            let playing = &mut all[place];
            if !playing.past.is_empty() {
                playing
                    .past
                    .keep(number, playing.value.stand(end, transport));
            }
            // At the end of this step the tempo may begin to move, which nothing has shown yet.
            playing.is_kept = !playing.past.is_empty()
                && (playing.is_moving
                    || !playing.past.is_still()
                    || playing.value.is_timed() && !transport.has_steady_tempo(end));
            // CV in quarter notes needs the tempo also where the base is in seconds or hertz.
            if !playing.is_kept && playing.value.is_timed() && !playing.is_in_music {
                playing.is_in_music = true;
                in_music.push(place);
            }
            playing.is_kept
        });
    }

    /// What a gain is at the ends of a control step. While it does not move, it is the same for all who
    /// hear the music later.
    #[inline]
    fn gain<const WHOLE: bool>(
        &self,
        lead: &Lead,
        since: u64,
        step: &Step<'_, WHOLE>,
    ) -> Reading<f64> {
        let gain = &self.all[lead.gain];
        if lead.lag == 0 || !gain.is_kept {
            return gain.value.reading();
        }
        gain.reading_behind(lead.lag, since, step)
    }

    /// Computes all values that move, for the control step that ends at this time.
    fn step<S: Sample>(&mut self, end: Flicks, transport: &Transport, queue: &mut AudioEnd<S>) {
        let Self {
            all,
            moving,
            in_music,
            were_held,
            ..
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

impl Playing {
    /// What a gain that moves is for somebody who hears the music later.
    #[cold]
    fn reading_behind<const WHOLE: bool>(
        &self,
        lag: u64,
        since: u64,
        step: &Step<'_, WHOLE>,
    ) -> Reading<f64> {
        let now = (step.number, step.session.step());
        self.past.reading(now, lag, since)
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
        let has_left = |(edit, _)| fades.is_over(edit);
        !matches!(self.role, Role::Vacant) && !self.wiring.leaves.is_some_and(has_left)
    }

    /// The place of the parameter with such a name.
    fn parameter(&self, is_it: impl Fn(Name) -> bool) -> Option<Slot> {
        let place = self.names.iter().position(|name| is_it(*name))?;
        Some(self.parameters.at(place))
    }

    /// Computes one control step in the place of the node, or a stretch of it, if it is there. `buffers`
    /// has those of the whole plan.
    #[inline]
    fn take_turn<const WHOLE: bool>(
        &mut self,
        turn: &Turn,
        step: &Step<'_, WHOLE>,
        buffers: &[usize],
        memory: &mut Memory<S>,
        hands: &mut Hands<S>,
        queue: &mut AudioEnd<S>,
    ) {
        if self.plays(&memory.fades) {
            let buffers = &buffers[turn.buffers..];
            self.run(turn.node, step, buffers, memory, hands, queue);
        }
    }

    /// Computes one control step in the place of the node, or a stretch of it. `buffers` begins with those
    /// of the node.
    ///
    /// Thousands of nodes run in each step, and most of them hear the music all alike. What only others
    /// need stays outside this function, so that it stays small.
    fn run<const WHOLE: bool>(
        &mut self,
        place: Slot,
        step: &Step<'_, WHOLE>,
        buffers: &[usize],
        memory: &mut Memory<S>,
        hands: &mut Hands<S>,
        queue: &mut AudioEnd<S>,
    ) {
        let begins = step.begins();
        let is_new = begins && std::mem::take(&mut self.is_new);
        let sent = self.sent.clone();
        if step.ends() {
            self.sent = 0..0;
        }
        if self.wiring.has_cv || self.wiring.settled.is_none() {
            self.stirred = step.number;
        }
        // Outputs give only numbers, but a gain can lead beyond them. A filter that heard that once
        // would never forget it.
        let mut is_right = true;
        // Values hold for the whole control step.
        if begins && self.wiring.lags.is_empty() {
            for steered in self
                .wiring
                .steered
                .chunk_by_mut(|a, b| a.parameter == b.parameter)
            {
                memory.steer(steered[0].parameter, steered, step, is_new, queue);
            }
        } else if begins && self.stirred == step.number {
            self.steer_behind(step, is_new, memory, queue);
        }
        let mut buffers = buffers.iter().copied();
        for input in &mut self.wiring.inputs.audio {
            if input.is_fading {
                for edges in input.edges.chunk_by_mut(|a, b| a.number == b.number) {
                    memory.hear_fading(edges, &mut buffers, step, &mut hands.gains, &mut is_right);
                }
                continue;
            }
            let gains = &mut hands.gains;
            if input.edges.len() > 1 {
                memory.hear_all(&mut input.edges, &mut buffers, step, gains, &mut is_right);
                continue;
            }
            for (edge, own) in input.edges.iter_mut().zip(&mut buffers) {
                let way = edge.way.as_ref();
                edge.heard = way.and_then(|way| {
                    memory.hear(way, own, way.may_share, step, gains, &mut is_right)
                });
            }
        }
        for edges in self.wiring.inputs.cv.iter_mut().filter(|_| begins) {
            for edges in edges.chunk_by_mut(|a, b| a.number == b.number) {
                memory.read_cv(edges, step, &mut is_right);
            }
        }
        for (output, buffer) in memory.outputs[place].audio.iter_mut().zip(buffers) {
            output.buffer = buffer;
        }
        is_right &= match &mut self.role {
            Role::Sink | Role::Vacant => true,
            Role::Giver => memory.give(place, step),
            Role::Storer(storer) => {
                memory.store(storer, &self.wiring, step);
                true
            }
            Role::Source(gathered) => {
                let output = &mut memory.outputs[place].audio[0];
                let buffer = &mut memory.buffers[output.buffer];
                std::mem::swap(buffer, &mut gathered.buffer);
                output.silent = !std::mem::take(&mut gathered.sounds);
                let is_right = output.silent || mend(buffer, &step.frames());
                let (source, samples) = (self.id, gathered.missing);
                if samples > 0 && queue.report(Condition::SourceTooShort { source, samples }) {
                    gathered.missing = 0;
                }
                is_right
            }
            Role::Node(_) => {
                // Most nodes hear none.
                hands.notes.clear();
                if !sent.is_empty() || !self.wiring.inputs.notes.is_empty() {
                    memory.collect_notes(
                        &mut self.wiring,
                        &mut self.heard_until,
                        sent,
                        step,
                        hands,
                    );
                }
                self.compute(place, step, memory, hands, is_new)
            }
        };
        let fades = &memory.fades;
        if fades.is_running() {
            for output in &mut memory.outputs[place].audio {
                let sound = memory.buffers[output.buffer].read(step.frames());
                let start = step.on_clock().start;
                let heard = (!output.silent).then(|| heard_in(sound, start, fades.inaudible));
                output.onset.go_on(heard.flatten(), step.samples() as u64);
            }
        }
        if self.keeps_past {
            self.dropped += memory.keep(place, step);
        }
        self.tell(is_right, &memory.values, step, queue);
    }

    /// Wakes who hears what it gave in a control step, and stays awake for as long as it has something to
    /// do itself. `place` is that of its turn, or of the loop that it is on.
    #[inline]
    fn end_turn(
        &self,
        turn: &Turn,
        place: usize,
        step: &Step<'_, true>,
        memory: &Memory<S>,
        plan: &mut Plan,
    ) {
        let next = step.number + 1;
        if memory.outputs[turn.node].give() {
            let [first, end] = turn.readers;
            for &reader in &plan.readers[first..end] {
                plan.awake.wake(reader);
            }
            // Its outputs stay as they are until it empties them, and so does all that is kept of them.
            let last = step.number + memory.pasts[turn.node].steps();
            plan.awake.hold(place, last.max(next));
        }
        if let Role::Storer(storer) = &self.role {
            let giver = storer.storing.giver;
            plan.hold(giver, memory.pasts[giver].sounds_until);
        }
        if self.is_busy(turn.node, step, memory) {
            plan.awake.hold(place, next);
        }
    }

    /// Whether it has something to do in the next control step, also if nothing reaches it.
    #[inline]
    fn is_busy(&self, node: Slot, step: &Step<'_, true>, memory: &Memory<S>) -> bool {
        let works = match &self.role {
            Role::Node(_) => !self.rests,
            // The application can bring sound at any time, and takes some at any time.
            Role::Source(_) | Role::Sink => true,
            // CV is stored for each control step anew, and also where it stands still.
            Role::Giver => !memory.outputs[node].cv.is_empty(),
            Role::Storer(_) => self.wiring.inputs.audio.is_empty(),
            Role::Vacant => false,
        };
        works
            // Fades go on also where nothing sounds.
            || !self.wiring.is_unchanging
            // The application has not heard of all this yet, or not that it is over.
            || self.fault.is_some()
            || self.timed.iter().any(|timed| timed.held.is_some())
            || (self.dropped, self.misplaced) != (0, 0)
            // CV in quarter notes moves a time with the tempo.
            || self.wiring.has_cv
                && !self.timed.is_empty()
                && !step.transports.at_end().has_steady_tempo(step.end)
    }

    /// Tells the application what is wrong, as far as there is room.
    fn tell<const WHOLE: bool>(
        &mut self,
        is_right: bool,
        values: &LiveValues,
        step: &Step<'_, WHOLE>,
        queue: &mut AudioEnd<S>,
    ) {
        let node = self.id;
        if !is_right || self.fault.is_some() {
            let condition = |phase| Condition::NotANumber { node, phase };
            note_fault(&mut self.fault, !is_right, step, queue, condition);
        }
        if values.were_held {
            for timed in &mut self.timed {
                let is_held = values.all[timed.slot].value.is_held();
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
        let count = self.misplaced;
        if count > 0 && queue.report(Condition::NotesMisplaced { node, count }) {
            self.misplaced = 0;
        }
    }

    /// Computes all parameters of a node that hears the music later.
    #[inline(never)]
    fn steer_behind<const WHOLE: bool>(
        &mut self,
        step: &Step<'_, WHOLE>,
        is_new: bool,
        memory: &mut Memory<S>,
        queue: &mut AudioEnd<S>,
    ) {
        let Wiring {
            lags,
            settled,
            steered,
            ..
        } = &mut self.wiring;
        if settled.is_none() {
            let arrivals = lags.iter_mut().rev().map(|lag| &mut lag.arrival);
            memory.fades.arrive(arrivals, step.start);
        }
        // They are in the order of the parameters.
        let mut steered = &mut steered[..];
        for parameter in self.parameters.iter() {
            let is_own = |edge: &&Steered| edge.parameter == parameter;
            let count = steered.iter().take_while(is_own).count();
            let (own, rest) = steered.split_at_mut(count);
            steered = rest;
            let playing = &memory.values.all[parameter];
            if playing.past.is_empty() {
                // By now it hears the music as it is.
                memory.steer(parameter, own, step, is_new, queue);
            } else if !own.is_empty() || playing.is_kept || !playing.value.is_settled() {
                memory.steer_behind(parameter, own, lags, step, is_new, queue);
            }
        }
    }

    /// Finds out what the transport is for a node that does not hear it as it is.
    #[inline(never)]
    fn shift_transport<const WHOLE: bool>(
        &mut self,
        step: &Step<'_, WHOLE>,
        fades: &Fades<S>,
        hands: &mut Hands<S>,
    ) {
        let Wiring {
            lags,
            settled,
            leaves,
            ..
        } = &self.wiring;
        let gone = leaves.and_then(|leaves| fades.gone(leaves));
        hands.lag = *settled;
        if let Some(stood) = self.stood {
            hands.transports.stand(step.start, stood);
            hands.at_start = stood;
            return;
        }
        let span = |lag: &LagStage| {
            let is_new = |coming: &Coming| coming.entrance == Entrance::WasThere;
            let new = lag.arrival.coming.filter(is_new);
            LagSpan {
                samples: lag.samples,
                begin: fades.first(lag.arrival.coming),
                stands_from: new.map(|coming| fades.joined(coming)),
            }
        };
        let as_it_is = lags.is_empty().then_some(LagSpan {
            samples: 0,
            begin: 0,
            stands_from: None,
        });
        let spans = lags.iter().map(span).chain(as_it_is);
        step.past
            .shift(&spans, gone, step.start, &mut hands.transports);
        hands.at_start = hands.transports.read(0..step.samples()).at_start;
        if step.ends() && gone.is_some_and(|gone| gone < step.start + step.samples() as u64) {
            self.stood = Some(hands.transports.present());
        }
    }

    /// Lets the node fill its outputs. `false` if some of it were not numbers, which are 0 then.
    fn compute<const WHOLE: bool>(
        &mut self,
        place: Slot,
        step: &Step<'_, WHOLE>,
        memory: &mut Memory<S>,
        hands: &mut Hands<S>,
        is_new: bool,
    ) -> bool {
        let settled = self.wiring.settled;
        // Most nodes share it with others.
        if settled != Some(0) && (settled.is_none() || settled != hands.lag) {
            self.shift_transport(step, &memory.fades, hands);
        }
        let Role::Node(node) = &mut self.role else {
            return true;
        };
        let Outputs { audio, cv, notes } = &mut memory.outputs[place];
        // The buffers leave their places while the node writes to them and reads others.
        for output in &mut *audio {
            std::mem::swap(&mut memory.buffers[output.buffer], &mut output.taken);
            // What it writes in a stretch stays there for the whole control step.
            output.asked &= !step.begins();
        }
        if step.begins() {
            for output in &mut *cv {
                output.line = output.line.still();
            }
            notes.iter_mut().for_each(NoteBuffer::clear);
        }

        let stretch;
        let (transport, changes) = if settled == Some(0) {
            (&step.transports.at_start, step.transports.changes)
        } else if step.is_whole() {
            (&hands.at_start, hands.transports.changes())
        } else {
            stretch = hands.transports.read(step.frames());
            (&stretch.at_start, stretch.changes)
        };
        // Also a node that wakes later begins with the control step.
        let first;
        let (at_begin, all_changes) = if step.is_whole() {
            (transport, changes)
        } else {
            let whole = if settled == Some(0) {
                step.buffer
            } else {
                &hands.transports
            };
            first = whole.read(0..step.samples());
            (&first.at_start, first.changes)
        };
        let may_hear_early = settled != Some(0) && step.start <= step.past.early_until;
        if !all_changes.is_empty() || may_hear_early {
            self.stirred = step.number;
        }
        let heard = Heard {
            session: step.session,
            chance: step.chance,
            node: self.id,
            inputs: &self.wiring.inputs,
            buffers: &memory.buffers,
            parameters: memory.values.all.all(self.parameters),
            notes: &hands.notes,
            transport,
            changes,
            step_start: step.start,
            offset: step.frames().start,
            frames: step.frames().len(),
            is_still: self.stirred < self.ran,
        };
        let wakes = self.rests && heard.wakes();
        if step.begins() && !self.rests || wakes {
            let mut controls = heard;
            (controls.transport, controls.changes) = (at_begin, all_changes);
            (controls.offset, controls.frames) = (0, step.samples());
            node.begin_step(&controls.controls());
            self.rests = false;
        }
        if !self.rests {
            node.compute(&mut Stretch::new(heard, audio, cv, notes));
            if step.ends() {
                self.ran = step.number;
                self.rests = node.end_step() == Activity::Resting;
            }
        }

        let mut is_right = true;
        for output in audio {
            output.silent = !output.asked;
            is_right &= output.silent || mend(&mut output.taken, &step.frames());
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
        self.pass_on(notes, step, &memory.fades);
        is_right
    }

    /// Counts the notes that a node could not give, and says which ones come late.
    fn pass_on<const WHOLE: bool>(
        &mut self,
        notes: &mut [NoteBuffer],
        step: &Step<'_, WHOLE>,
        fades: &Fades<S>,
    ) {
        for notes in notes.iter().filter(|_| step.ends()) {
            self.dropped += notes.dropped() as u64;
            self.misplaced += notes.misplaced() as u64;
        }
        if !notes.is_empty() && (self.latency > 0 || self.wiring.settled != Some(0)) {
            let lags = &self.wiring.lags;
            let late = |sample: u64| {
                let holds = |lag: &&LagStage| fades.first(lag.arrival.coming) <= sample;
                let lag = lags.iter().rev().find(holds).or(lags.first());
                self.latency + lag.map_or(0, |lag| lag.samples)
            };
            for notes in notes {
                notes.set_late(late);
            }
        }
    }
}

/// Tells the application when something that lasts begins, and when it is over. If there is no room,
/// it does so later, also when it is over by then.
fn note_fault<S: Sample, const WHOLE: bool>(
    noted: &mut Option<Fault>,
    is_there: bool,
    step: &Step<'_, WHOLE>,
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

    /// Lets the half of a loop delay that gives fill its output with what was stored for this stretch.
    /// `false` if some of it were not numbers, which are 0 then.
    fn give<const WHOLE: bool>(&mut self, place: Slot, step: &Step<'_, WHOLE>) -> bool {
        let (outputs, held) = (&mut self.outputs[place], &self.pasts[place]);
        for output in &mut outputs.cv {
            let before = output.line.end();
            let stored = held.held_cv.get(step.number);
            let now = stored.map_or(before, |stored| stored.after(before));
            output.line = Line::new(before, now, step.session.step());
        }
        let Some(output) = outputs.audio.first_mut() else {
            return true;
        };
        output.silent |= step.begins();
        let taken = held.held_sound.get(step.number);
        let Some(taken) = taken.filter(|taken| !taken.is_silent) else {
            // If there was sound in this control step, zeros are there for the rest of it.
            return true;
        };
        let buffer = &mut self.buffers[output.buffer];
        if std::mem::replace(&mut output.silent, false) && !step.is_whole() {
            buffer.write(0..step.samples()).silence();
        }
        taken.copy_to(step.frames(), buffer);
        mend(buffer, &step.frames())
    }

    /// Lets the half of a loop delay that stores leave what it hears for the other half.
    fn store<const WHOLE: bool>(
        &mut self,
        storer: &Storer,
        wiring: &Wiring<S>,
        step: &Step<'_, WHOLE>,
    ) {
        let (inputs, storing) = (&wiring.inputs, storer.storing);
        let held = &mut self.pasts[storing.giver];
        if let Some(input) = inputs.audio.first() {
            if let Some(heard) = input.edges.last().and_then(|edge| edge.heard) {
                let sound = self.buffers[heard].read(step.frames());
                let first = step.on_clock().start + storing.samples;
                held.held_sound.add(first, sound, step.samples());
                let until = (step.on_clock().end + storing.samples) / step.samples() as u64 + 1;
                held.sounds_until = held.sounds_until.max(until);
            }
            return;
        }
        // The last sample of the one control step whose end lies within this one, for those that hear it
        // later.
        let length = step.samples() as u64;
        let number = (step.start + storing.samples) / length + 1;
        let sample = number * length - 1 - storing.samples;
        let leaves = wiring.leaves.and_then(|leaves| self.fades.faded(leaves));
        let share = self.fades.share_at(storer.coming, sample);
        if share == S::ZERO || leaves.is_some_and(|leaves| leaves <= sample) {
            return;
        }
        let edge = inputs.cv.iter().flatten().next_back();
        let line = edge.and_then(|edge| edge.heard);
        let frame = usize::try_from(sample - step.start).unwrap_or(0);
        let value = line.map_or(S::ZERO, |line| line.at(frame));
        if let Some(stored) = held.held_cv.store(number) {
            stored.add(storer.number, value, share);
        }
    }

    /// Keeps what a node has given in a control step for those that hear it later, and says how many
    /// events found no room.
    #[inline(never)]
    fn keep<const WHOLE: bool>(&mut self, place: Slot, step: &Step<'_, WHOLE>) -> u64 {
        let (outputs, past) = (&self.outputs[place], &mut self.pasts[place]);
        for (output, past) in outputs.audio.iter().zip(&mut past.audio) {
            debug_assert!(past.missing(step.number).all(|taken| taken.is_silent));
            if let Some(taken) = past.next(step.number) {
                let was_silent = step.begins() || taken.is_silent;
                taken.is_silent = output.silent;
                if !output.silent {
                    // Before the first sound in a control step there are zeros.
                    let start = if was_silent { 0 } else { step.frames().start };
                    let frames = start..step.frames().end;
                    let sound = self.buffers[output.buffer].read(frames.clone());
                    let mut own = taken.sound.write(frames);
                    for (own, sound) in own.channels_mut().zip(sound.channels()) {
                        own.copy_from_slice(sound);
                    }
                }
            }
        }
        for (output, past) in outputs.cv.iter().zip(&mut past.cv) {
            past.keep(step.number, output.line.end());
        }
        let mut dropped = 0;
        let clock = step.on_clock();
        for (events, past) in outputs.notes.iter().zip(&mut past.notes) {
            let events = events.events().iter();
            for event in events.filter(|event| clock.contains(&event.sample)) {
                dropped += u64::from(!past.push(event));
            }
        }
        dropped
    }

    /// The way of CV through a control step, for the reader of an edge.
    fn line<const WHOLE: bool>(&self, lead: &Lead, since: u64, step: &Step<'_, WHOLE>) -> Line<S> {
        let line = self.outputs.cv(lead.from).line;
        if lead.delay == 0 {
            return line;
        }
        let past = self.pasts[lead.from.node].cv.get(lead.from.place);
        let past =
            past.and_then(|past| past.line(step.number, lead.delay, since, step.session.step()));
        past.unwrap_or(line)
    }

    /// What an edge does to a parameter, at one end of a control step.
    fn act<const WHOLE: bool>(
        &self,
        way: &CvWay,
        since: u64,
        step: &Step<'_, WHOLE>,
        is_start: bool,
    ) -> Cv {
        let line = self.line(&way.lead, since, step);
        let gain = self.values.gain(&way.lead, since, step);
        self.act_with(way, line, gain, is_start)
    }

    /// The same for a node that hears the music as it is. Then nothing on its way to it waits.
    fn act_now(&self, way: &CvWay, is_start: bool) -> Cv {
        debug_assert_eq!((way.lead.delay, way.lead.lag), (0, 0));
        let line = self.outputs.cv(way.lead.from).line;
        let gain = self.values.all[way.lead.gain].value.reading();
        self.act_with(way, line, gain, is_start)
    }

    fn act_with(&self, way: &CvWay, line: Line<S>, gain: Reading<f64>, is_start: bool) -> Cv {
        let (value, gain) = if is_start {
            (line.start(), gain.before)
        } else {
            (line.end(), gain.now)
        };
        let amount = scaled(value.into(), gain);
        match way.action {
            CvAction::Replaces => Cv::Replaces(amount, self.outputs.cv(way.lead.from).unit),
            CvAction::Moves => Cv::Moves(amount),
        }
    }

    /// What there is to hear of all edges to a parameter at the end of a control step, each with its
    /// share.
    fn acts<'a, const WHOLE: bool>(
        &'a self,
        edges: &'a [Steered],
        step: &'a Step<'_, WHOLE>,
        act: impl Fn(&CvWay, Option<Coming>) -> Cv + 'a,
    ) -> impl Iterator<Item = (Option<Cv>, Option<f64>)> + 'a {
        let heard = edges.iter().filter(|edge| edge.arrival.is_heard());
        heard.map(move |edge| {
            let cv = edge.way.as_ref();
            let share = self.fades.share(edge.arrival.stage, step.samples());
            (
                cv.map(|way| act(way, edge.arrival.coming)),
                share.map(|share| share.now.into()),
            )
        })
    }

    /// Lets the CV that a new node hears from its first step on have always been there.
    #[inline(never)]
    fn join_cv<const WHOLE: bool>(
        &mut self,
        parameter: Slot,
        edges: &[Steered],
        step: &Step<'_, WHOLE>,
    ) {
        let mut heard = edges.iter().filter(|edge| edge.arrival.is_heard());
        if let Some(whole) = heard.find(|edge| edge.arrival.stage == Stage::Whole) {
            let since = self.fades.since(whole.arrival.coming);
            let way = whole.way.as_ref();
            let cv = way.map(|way| self.act(way, since, step, true));
            self.values.all[parameter].value.join(cv);
        }
    }

    /// Computes a parameter of a node that hears the music later, with the CV that acts on it.
    fn steer_behind<const WHOLE: bool>(
        &mut self,
        parameter: Slot,
        edges: &mut [Steered],
        lags: &[LagStage],
        step: &Step<'_, WHOLE>,
        is_new: bool,
        queue: &mut AudioEnd<S>,
    ) {
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        self.fades.arrive(arrivals, step.start);
        if is_new {
            self.join_cv(parameter, edges, step);
        }
        let heard = lags.iter().filter(|lag| lag.arrival.is_heard());
        let heard = heard.map(|lag| {
            let share = self.fades.share(lag.arrival.stage, step.samples());
            let share = share.map(|share| share.now.into());
            let act = |way: &CvWay, coming| self.act(way, self.fades.since(coming), step, false);
            (lag.samples, share, self.acts(edges, step, act))
        });
        let now = (step.number, step.session.step());
        let Playing {
            value,
            past,
            is_kept,
            ..
        } = &self.values.all[parameter];
        let (outcome, is_kept) = (value.through_behind(past, now, heard), *is_kept);
        let value = &mut self.values.all[parameter].value;
        let over = value.step_to(outcome, step.end);
        // While one lag takes the place of another, the value can stand still beside where it arrives.
        let fades = |lag: &LagStage| matches!(lag.arrival.stage, Stage::Fades(_));
        if edges.is_empty() && !is_kept && !lags.iter().any(fades) {
            value.settle();
        }
        self.values.were_held |= value.is_held();
        queue.give_back(over);
    }

    /// Computes a parameter on which CV acts, or has until now. All of these edges lead to it, each
    /// in the place of the one before it.
    fn steer<const WHOLE: bool>(
        &mut self,
        parameter: Slot,
        edges: &mut [Steered],
        step: &Step<'_, WHOLE>,
        is_new: bool,
        queue: &mut AudioEnd<S>,
    ) {
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        self.fades.arrive(arrivals, step.start);
        let mut heard = edges.iter().filter(|edge| edge.arrival.is_heard());
        let whole = heard.clone().next();
        let over = if is_new || heard.any(|edge| edge.arrival.stage != Stage::Whole) {
            self.steer_fading(parameter, edges, step, is_new)
        } else {
            let way = whole.and_then(|whole| whole.way.as_ref());
            let cv = way.map(|way| self.act_now(way, false));
            let value = &mut self.values.all[parameter].value;
            value.step(step.end, step.transports.at_end(), cv)
        };
        self.values.were_held |= self.values.all[parameter].value.is_held();
        queue.give_back(over);
    }

    /// The same while one edge takes the place of another, and in the first control step of a node.
    #[inline(never)]
    fn steer_fading<const WHOLE: bool>(
        &mut self,
        parameter: Slot,
        edges: &[Steered],
        step: &Step<'_, WHOLE>,
        is_new: bool,
    ) -> Option<Curve> {
        if is_new {
            self.join_cv(parameter, edges, step);
        }
        let acts = self.acts(edges, step, |way, _| self.act_now(way, false));
        let transport = step.transports.at_end();
        let value = &self.values.all[parameter].value;
        let outcome = value.through(step.end, transport, acts);
        self.values.all[parameter].value.step_to(outcome, step.end)
    }

    /// Reads the edges to one number of a CV input, each in the place of the one before it. The
    /// last one says what is heard.
    fn read_cv<const WHOLE: bool>(
        &self,
        edges: &mut [CvEdge<S>],
        step: &Step<'_, WHOLE>,
        is_right: &mut bool,
    ) {
        let arrivals = edges.iter_mut().rev().map(|edge| &mut edge.arrival);
        self.fades.arrive(arrivals, step.start);
        // Without an edge there is 0.
        let mut ends = [S::ZERO; 2];
        for edge in edges.iter().filter(|edge| edge.arrival.is_heard()) {
            let since = self.fades.since(edge.arrival.coming);
            let next = edge.way.map_or([S::ZERO; 2], |lead| {
                let line = self.line(&lead, since, step);
                let gain = self.values.gain(&lead, since, step);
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
    #[inline(never)]
    fn hear_fading<const WHOLE: bool>(
        &mut self,
        edges: &mut [AudioEdge],
        buffers: &mut impl Iterator<Item = usize>,
        step: &Step<'_, WHOLE>,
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
        // How the first of all rises, where nothing was before it or what was there goes. A new effect
        // that passes it on gives it like that already.
        let (mut is_first, mut rising) = (true, None);
        for (edge, own) in edges.iter_mut().zip(buffers) {
            edge.heard = None;
            if !edge.arrival.is_heard() {
                continue;
            }
            let stage = edge.arrival.stage;
            let begin = self.fades.first(edge.arrival.coming);
            let passes_on = edge.arrival.enters() == Some(Entrance::PassesOn);
            if edge.whole_from.is_none() {
                edge.whole_from = match (edge.arrival.enters(), &edge.way) {
                    (Some(Entrance::Begins | Entrance::PassesOn), Some(way)) => {
                        self.silent_from(&way.lead, &mut edge.onset, begin, step)
                    }
                    (Some(Entrance::AtOnce), Some(_)) => Some(begin),
                    _ => None,
                };
            }
            // Counted among these samples.
            let whole_from = edge.whole_from.map_or(usize::MAX, |first| {
                let after = first.saturating_sub(step.on_clock().start);
                usize::try_from(after).unwrap_or(usize::MAX)
            });
            let next = edge.way.as_ref().and_then(|way| {
                self.hear(way, own, way.may_share && !is_fading, step, gains, is_right)
            });
            let Some(share) = self.fades.share(stage, step.samples()) else {
                (heard, is_first) = (next, edge.way.is_none());
                continue;
            };
            let is_attack = !passes_on && edge.whole_from == Some(begin);
            let rise = rising.and_then(|stage| self.fades.share(stage, step.samples()));
            if edge.way.is_none() {
                (is_first, rising) = (true, None);
            } else if std::mem::take(&mut is_first) {
                rising = (!is_attack).then_some(stage);
            } else if let (Some(next), Some(rise)) = (next, rise) {
                let rise = rise.during(&step.frames());
                let until = if passes_on { usize::MAX } else { whole_from };
                fade_in(&mut self.buffers[next], &step.frames(), rise, until);
            }
            let share = share.during(&step.frames());
            heard = match (heard, next) {
                (Some(before), next) => {
                    let mut sound =
                        std::mem::replace(&mut self.buffers[before], AudioBuffer::new(0, 1));
                    let next = next.map(|next| &self.buffers[next]);
                    fade_into(&mut sound, next, &step.frames(), share, whole_from);
                    // One that is whole at once adds to what still goes.
                    *is_right &= mend(&mut sound, &step.frames());
                    self.buffers[before] = sound;
                    Some(before)
                }
                (None, Some(next)) => {
                    fade_in(&mut self.buffers[next], &step.frames(), share, whole_from);
                    Some(next)
                }
                (None, None) => None,
            };
        }
        if let Some(last) = edges.last_mut() {
            last.heard = heard;
        }
    }

    /// The sound that an edge brings later than it was given: the end of one control step and the
    /// beginning of the next one, each with its place in the present one. Of both there is only what
    /// belongs to the present stretch. `None` where it is silent.
    #[inline(never)]
    fn pieces<const WHOLE: bool>(
        &self,
        lead: &Lead,
        step: &Step<'_, WHOLE>,
    ) -> [Option<(usize, Audio<'_, S>)>; 2] {
        let frames = step.samples();
        let past = self.pasts[lead.from.node].audio.get(lead.from.place);
        let Some(past) = past.filter(|_| step.start + frames as u64 > lead.delay) else {
            return [None; 2];
        };
        let piece = |number: Option<u64>, at: usize, frames: Range<usize>| {
            let taken = past.exactly(number?).filter(|taken| !taken.is_silent)?;
            let from = at.max(step.frames().start);
            let to = (at + frames.len()).min(step.frames().end);
            let frames = frames.start + (from - at)..frames.start + to.saturating_sub(at);
            (from < to).then(|| (from, taken.sound.read(frames)))
        };
        match StepEnd::behind(step.number, lead.delay, frames) {
            StepEnd::AtEnd(of) => [None, piece(Some(of), 0, 0..frames)],
            StepEnd::Within(of, last) => {
                let first = last + 1;
                [
                    piece(of.checked_sub(1), 0, first..frames),
                    piece(Some(of), frames - first, 0..first),
                ]
            }
        }
    }

    /// The first sample from `begin` on before which what an edge brings had been silent for a control
    /// step, if that is so by the end of this stretch. `known` is what the edge knows of its sound.
    fn silent_from<const WHOLE: bool>(
        &self,
        lead: &Lead,
        known: &mut Option<Onset>,
        begin: u64,
        step: &Step<'_, WHOLE>,
    ) -> Option<u64> {
        let length = step.samples() as u64;
        let clock = step.on_clock();
        if lead.delay == 0 {
            let output = &self.outputs[lead.from.node].audio[lead.from.place];
            return output.onset.silent_from(begin, clock.end, length);
        }
        // Counted from when it was given.
        let given = |sample: u64| sample.saturating_sub(lead.delay);
        let samples = given(clock.start)..given(clock.end);
        let onset = known.get_or_insert_with(|| {
            let before = samples.start.saturating_sub(length)..samples.start;
            let heard = self.heard_between(lead.from, before, length);
            heard.map_or_else(Onset::default, |[_, last]| Onset::sounding_until(last))
        });
        onset.go_on(
            self.heard_between(lead.from, samples.clone(), length),
            length,
        );
        let silent = onset.silent_from(given(begin), samples.end, length)?;
        Some(silent + lead.delay)
    }

    /// The first and the last of these samples at which there is something to hear of an output.
    fn heard_between(&self, from: Output, samples: Range<u64>, step: u64) -> Option<[u64; 2]> {
        let past = self.pasts[from.node].audio.get(from.place)?;
        let steps = samples.start / step..samples.end.div_ceil(step);
        let heard = steps.filter_map(|before| {
            let start = before * step;
            let taken = past.exactly(before + 1).filter(|taken| !taken.is_silent)?;
            let within = |sample: u64| {
                let sample = sample.clamp(start, start + step) - start;
                usize::try_from(sample).unwrap_or(0)
            };
            let frames = within(samples.start)..within(samples.end);
            let first = start + frames.start as u64;
            heard_in(taken.sound.read(frames), first, self.fades.inaudible)
        });
        heard.reduce(|[first, _], [_, last]| [first, last])
    }

    /// Finds the sound behind all edges to an input that repeats. A mix can have a thousand of them, most of
    /// which are silent.
    #[inline(never)]
    fn hear_all<const WHOLE: bool>(
        &mut self,
        edges: &mut [AudioEdge],
        buffers: &mut impl Iterator<Item = usize>,
        step: &Step<'_, WHOLE>,
        gains: &mut [S],
        is_right: &mut bool,
    ) {
        for (edge, own) in edges.iter_mut().zip(buffers) {
            edge.heard = None;
            let Some(way) = &edge.way else { continue };
            if way.lead.delay > 0 || !self.outputs.is_silent(way.lead.from) {
                edge.heard = self.hear(way, own, way.may_share, step, gains, is_right);
            }
        }
    }

    /// The buffer with the sound behind an edge: `own`, or that of the output if the reader may
    /// share it. `None` if it is silent.
    #[inline]
    fn hear<const WHOLE: bool>(
        &mut self,
        way: &AudioWay,
        own: usize,
        may_share: bool,
        step: &Step<'_, WHOLE>,
        gains: &mut [S],
        is_right: &mut bool,
    ) -> Option<usize> {
        let lead = &way.lead;
        let output = &self.outputs[lead.from.node].audio[lead.from.place];
        if lead.delay == 0 && output.silent {
            return None;
        }
        let gain = self.values.gain(lead, 0, step);
        let is_one = gain == Reading::ONE;
        if is_one && may_share && lead.delay == 0 {
            return Some(output.buffer);
        }
        // A gain that stands still is applied on the way, which saves another one through the sound.
        let is_still = way.conversion.is_unchanged() && gain.is_still();
        let level = S::from_f64(gain.now);
        let put = |from: Audio<'_, S>, to: &mut AudioMut<'_, S>| {
            if is_still {
                scale(from, level, to);
            } else {
                way.conversion.apply(from, to);
            }
        };
        let (frames, from) = (&step.frames(), output.buffer);
        let mut buffer = std::mem::replace(&mut self.buffers[own], AudioBuffer::new(0, 1));
        let mut sound = buffer.write(frames.clone());
        if lead.delay == 0 {
            put(self.buffers[from].read(frames.clone()), &mut sound);
        } else {
            let pieces = self.pieces(lead, step);
            let known = pieces.iter().flatten().map(|(_, piece)| piece.frames());
            let known: usize = known.sum();
            if known == 0 {
                self.buffers[own] = buffer;
                return None;
            }
            if known < frames.len() {
                sound.silence();
            }
            for (at, piece) in pieces.into_iter().flatten() {
                let at = at - frames.start;
                put(piece, &mut sound.slice_mut(at..at + piece.frames()));
            }
        }
        if !is_still && !is_one {
            let (before, now) = (S::from_f64(gain.before), S::from_f64(gain.now));
            let line = Line::new(before, now, step.session.step());
            line.write(frames.start, &mut gains[..frames.len()]);
            for channel in sound.channels_mut() {
                for (sample, gain) in channel.iter_mut().zip(&*gains) {
                    *sample *= *gain;
                }
            }
        }
        // Smaller gains lead from numbers to numbers, and most edges have one of those.
        let is_small = gain.before.abs() <= 1.0 && gain.now.abs() <= 1.0;
        if !(is_small && way.conversion.is_unchanged()) {
            *is_right &= mend(&mut buffer, frames);
        }
        self.buffers[own] = buffer;
        Some(own)
    }

    /// Everything of notes that reaches a node, in the order of time and with where it came from.
    ///
    /// Each edge gives notes until the sample at which another one takes its place. There, all notes
    /// end that it has given, unless it is the same edge with another delay. Then it goes on, and each
    /// note comes once. A node that an edit takes away hears nothing from its moment on, and what
    /// sounds in it ends with its fade.
    #[inline(never)]
    fn collect_notes<const WHOLE: bool>(
        &mut self,
        wiring: &mut Wiring<S>,
        heard_until: &mut u64,
        sent: Range<usize>,
        step: &Step<'_, WHOLE>,
        hands: &mut Hands<S>,
    ) {
        let Hands { notes, order, .. } = hands;
        let (sent, edges) = (&hands.sent[sent], &mut wiring.inputs.notes);
        order.clear();
        let clock = step.on_clock();
        let end = clock.end;
        let leaves = wiring.leaves.and_then(|leaves| self.fades.gone(leaves));
        let leaves = leaves.unwrap_or(u64::MAX);
        if !sent.is_empty() {
            let mut hear = |lag, samples| {
                let events = sent.iter().map(|note| &note.event).enumerate();
                arrive(events, heard_until, lag, samples, |sample, event| {
                    order.push(NotePlace::after(order, sample, None, event));
                });
            };
            if wiring.lags.is_empty() {
                hear(0, clock.start..end.min(leaves));
            }
            let first = |lag: &LagStage| self.fades.first(lag.arrival.coming);
            for (at, lag) in wiring.lags.iter().enumerate() {
                let span = span_of(&wiring.lags, at, first);
                // One that comes with its node has nothing before it.
                let begin = if at == 0 { 0 } else { span.start };
                let until = span.end.min(leaves).min(end);
                hear(lag.samples, begin.max(clock.start)..until);
            }
            if leaves <= end {
                // It does not hear the rest any more.
                *heard_until = u64::MAX;
            }
        }
        let mut first = 0;
        for same in edges.chunk_by_mut(|a, b| a.origin == b.origin) {
            self.collect_from(same, first, leaves, step, order);
            first += same.len();
        }
        // An event is large, so only its place is moved about.
        order.sort_unstable();
        let rate = step.session.rate();
        let later = |event: &NoteEvent, sample: u64| {
            let samples = sample.saturating_sub(event.sample);
            event.later(samples, rate)
        };
        notes.extend(order.iter().filter_map(|place| {
            let Some(edge) = place.edge else {
                let note = sent.get(place.event?)?;
                return Some(later(&note.event, place.sample));
            };
            let NoteEdge { way, origin, .. } = &edges[edge];
            let Some(event) = place.event else {
                // What was there before gives no more.
                let end = NoteEvent::new(place.sample, NoteAction::AllEnd);
                return Some(end.through(*origin, 1.0));
            };
            let lead = (*way)?;
            let gain = self.values.gain(&lead, 0, step).now;
            let event = match self.kept_notes(&lead) {
                Some(kept) => kept.event(event)?,
                None => self.outputs.notes(lead.from).events().get(event)?,
            };
            Some(later(event, place.sample).through(*origin, gain))
        }));
    }

    /// Finds the notes of edges that take the place of each other, the oldest first. The first of them
    /// is the one with this place among all edges.
    fn collect_from<const WHOLE: bool>(
        &self,
        edges: &mut [NoteEdge],
        first: usize,
        leaves: u64,
        step: &Step<'_, WHOLE>,
        order: &mut Vec<NotePlace>,
    ) {
        let clock = step.on_clock();
        let begins = |edge: &NoteEdge| self.fades.first(edge.coming);
        let mut before = None;
        for at in 0..edges.len() {
            let (edge, span) = (&edges[at], span_of(edges, at, begins));
            if span.is_empty() {
                continue;
            }
            let begin = span.start;
            let own = Some(first + at);
            let before = before.replace(at);
            if begin < leaves && clock.contains(&begin) {
                // With another delay it is still the same one, whose notes go on.
                let ends =
                    |before: usize| edges[before].edge.is_some() && !edge.is_same(&edges[before]);
                if before.is_some_and(ends) {
                    order.push(NotePlace {
                        sample: begin,
                        is_after_ends: false,
                        edge: own,
                        event: None,
                    });
                }
            }
            let heard = begin.max(clock.start)..span.end.min(leaves).min(clock.end);
            // The output of an edge that was there before can be gone.
            let Some(lead) = edge.way.filter(|_| !heard.is_empty()) else {
                continue;
            };
            if let Some(kept) = self.kept_notes(&lead) {
                let first = edges.iter().position(|other| other.is_same(edge));
                let until = &mut edges[first.unwrap_or(at)].heard_until;
                // Of what was there before the edge, it brings nothing.
                let is_new = begin >= clock.start;
                let known = until.get_or_insert(if is_new {
                    begin.saturating_sub(lead.delay)
                } else {
                    0
                });
                let events = kept.from(*known);
                arrive(events, known, lead.delay, heard, |sample, event| {
                    order.push(NotePlace::after(order, sample, own, event));
                });
            } else {
                let events = self.outputs.notes(lead.from).events().iter().enumerate();
                let events = events.filter(|(_, note)| heard.contains(&note.sample));
                for event in events {
                    order.push(NotePlace::after(order, event.1.sample, own, event));
                }
            }
        }
    }

    /// The events of an output that somebody hears later.
    fn kept_notes(&self, lead: &Lead) -> Option<&NotePast> {
        let kept = self.pasts[lead.from.node].notes.get(lead.from.place)?;
        (!kept.is_empty()).then_some(kept)
    }
}

/// The first and the last sample at which there is something to hear, in sound that begins at a sample
/// of the clock.
fn heard_in<S: Sample>(sound: Audio<'_, S>, start: u64, level: S) -> Option<[u64; 2]> {
    let is_heard = |sample: &S| *sample > level || *sample < -level;
    let channels = || sound.channels();
    let firsts = channels().filter_map(|channel| channel.iter().position(is_heard));
    let first = firsts.min()?;
    let lasts = channels().filter_map(|channel| channel.iter().rposition(is_heard));
    let last = lasts.max().unwrap_or(first);
    Some([start + first as u64, start + last as u64])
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

/// Copies sound in the same layout with a gain that stands still.
fn scale<S: Sample>(from: Audio<'_, S>, gain: S, to: &mut AudioMut<'_, S>) {
    for (to, from) in to.channels_mut().zip(from.channels()) {
        for (to, from) in to.iter_mut().zip(from) {
            *to = *from * gain;
        }
    }
}

/// Puts 0 in the place of what is infinite or not a number among these samples, and says whether there was
/// nothing of it.
fn mend<S: Sample>(buffer: &mut AudioBuffer<S>, frames: &Range<usize>) -> bool {
    // Only what is finite gives 0.
    let is_right = |sample: S| sample * S::ZERO == S::ZERO;
    let mend = |samples: &mut [S]| {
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
    };
    // Most nodes fill all of it, and one pass takes less time than one for each channel.
    if let Some(samples) = buffer.whole_mut(frames) {
        return mend(samples);
    }
    let mut channels = buffer.write(frames.clone());
    let channels = channels.channels_mut();
    channels.fold(true, |all_right, samples| mend(samples) & all_right)
}

//! What was sent and waits for its time, and what comes back.
//!
//! The control side has one end and the audio side the other. Neither waits for the other.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as Memory};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::condition::{Condition, Recipient};
use crate::curve::Curve;
use crate::edit::EditNumber;
use crate::exchange::{Pasts, Transition};
use crate::graph::{EdgeId, NodeId};
use crate::parameter::{CheckedCurve, CheckedValue};
use crate::parts::Name;
use crate::unit::Unit;
use crate::{Flicks, NoteAction, Sample, Transport};

/// Conditions that can wait for the control side. What finds no room is told later.
const CONDITIONS: usize = 256;

/// So many withdrawals can be on their way to the audio side. They have room of their own, as they
/// make room. Each goes through all that waits, so that many of them would hold up the sound.
const WITHDRAWALS: usize = 16;

/// Something that applies at a sample.
#[derive(Debug)]
pub(crate) struct Message {
    /// For what applies now, the audio side fills it in.
    pub(crate) sample: u64,
    /// The time from which the sample follows. `None` for now.
    pub(crate) time: Option<Flicks>,
    /// The edit after which there is whom it is for. `None` if that does not matter.
    pub(crate) edit: Option<EditNumber>,
    pub(crate) content: Content,
}

impl Message {
    /// When it has to be there at the latest. `None` if it applies whenever it comes.
    pub(crate) fn due(&self) -> Option<Flicks> {
        match &self.content {
            // Its way begins where the value stands, so only its targets have a time.
            Content::Curve(_, curve) => curve.first_target(),
            _ => self.time,
        }
    }
}

/// What a message says. It names its target, which the audio side finds when the message applies: an
/// edit can be sent later and still come before.
#[derive(Debug)]
pub(crate) enum Content {
    Note(NodeId, NoteAction),
    Value(Address, CheckedValue),
    Curve(Address, CheckedCurve),
    Transport(Transport),
}

impl Content {
    /// To whom it was sent.
    pub(crate) const fn recipient(&self) -> Recipient {
        match self {
            Self::Note(node, _) => Recipient::Node(*node),
            Self::Value(to, _) | Self::Curve(to, _) => to.recipient(),
            Self::Transport(_) => Recipient::Transport,
        }
    }

    /// Whether it moves a parameter or a gain.
    const fn is_for_value(&self) -> bool {
        matches!(self, Self::Value(..) | Self::Curve(..))
    }
}

/// Where something comes among all that applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Rank {
    pub(crate) sample: u64,
    /// At the same sample, what was sent first comes first: how many were sent before it.
    pub(crate) order: u64,
}

/// Something that has a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Address {
    Parameter(NodeId, Name),
    Gain(EdgeId, Unit),
}

impl Address {
    pub(crate) const fn recipient(&self) -> Recipient {
        match self {
            Self::Parameter(node, _) => Recipient::Node(*node),
            Self::Gain(edge, _) => Recipient::Edge(*edge),
        }
    }
}

/// For what something is withdrawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selected {
    Everything,
    Node(NodeId),
    /// A parameter by the number of its name.
    Parameter(NodeId, u32),
    Gain(EdgeId),
}

impl Selected {
    fn has(self, content: &Content) -> bool {
        let to = match content {
            Content::Value(to, _) | Content::Curve(to, _) => Some(*to),
            Content::Note(..) | Content::Transport(_) => None,
        };
        match self {
            Self::Everything => true,
            Self::Node(id) => content.recipient() == Recipient::Node(id),
            Self::Parameter(id, wanted) => {
                matches!(to, Some(Address::Parameter(node, name)) if node == id && name.name == wanted)
            }
            Self::Gain(id) => matches!(to, Some(Address::Gain(edge, _)) if edge == id),
        }
    }
}

/// What the control side sends.
#[expect(
    clippy::large_enum_variant,
    reason = "a message in a box could not be freed on the audio side"
)]
enum Sent<S> {
    Message(Message),
    Edit(Box<Transition<S>>),
    /// Takes back all messages from a time on.
    Withdraw(Selected, Flicks, u64),
    /// Takes back all edits from this one on.
    WithdrawEdits(EditNumber),
}

/// What the audio side sends back.
pub(crate) enum Back<S> {
    /// A curve is over.
    Curve(Curve),
    /// An edit applied at this sample.
    Applied { edit: EditNumber, sample: u64 },
    /// The fades of an edit are over.
    Over(Box<Transition<S>>),
    /// Memory that an edit has left behind, as somebody could still look back to it.
    Past(Box<Pasts<S>>),
    /// An edit was withdrawn.
    Unused(Box<Transition<S>>),
    /// Edits were withdrawn. The number is that of the last one from there on that had applied.
    Withdrawn(Option<EditNumber>),
}

/// A message among those that wait.
#[derive(Debug)]
pub(crate) struct Waiting {
    /// How many were sent before it.
    pub(crate) order: u64,
    /// The rank of the edit that brings its recipient, once the audio side has seen that the message
    /// would come before it.
    pub(crate) held: Option<Rank>,
    pub(crate) message: Message,
}

impl Waiting {
    /// From when on it counts. That is also when it applies, unless it waits for an edit.
    pub(crate) const fn own_rank(&self) -> Rank {
        Rank {
            sample: self.message.sample,
            order: self.order,
        }
    }

    /// When it applies, unless it is a note that comes too late.
    pub(crate) fn rank(&self) -> Rank {
        let own = self.own_rank();
        let rank = self.held.map_or(own, |held| held.max(own));
        match self.message.content {
            // A note is for the nodes that there are at its sample, whether it was sent before them or not.
            Content::Note(..) => Rank {
                order: u64::MAX,
                ..rank
            },
            _ => rank,
        }
    }
}

/// The one that applies first is the greatest, as a heap gives that one.
impl Ord for Waiting {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |waiting: &Self| (waiting.rank(), waiting.message.sample, waiting.order);
        key(other).cmp(&key(self))
    }
}

impl PartialOrd for Waiting {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Waiting {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Waiting {}

/// What both sides can see at any time.
#[derive(Debug, Default)]
struct Shared {
    /// Everything that was sent and has not done its work, but for withdrawals. Notes are among it until
    /// their nodes hear them. Curves and edits are until their memory is back, so that there is always
    /// room for their way back.
    used: AtomicUsize,
    /// Withdrawals that the audio side has not taken in.
    withdrawals: AtomicUsize,
    /// The first sample that is not computed yet.
    next_sample: AtomicU64,
}

/// Both ends of a queue for so many messages.
pub(crate) fn queue<S>(size: usize) -> (ControlEnd<S>, AudioEnd<S>) {
    let most = size.saturating_add(WITHDRAWALS);
    let (messages, sent) = RingBuffer::new(most);
    // An edit comes back in three parts. The first graph does so as well, although nobody sent it.
    let (back, returned) = RingBuffer::new(3 * most + 3);
    let (conditions, reported) = RingBuffer::new(CONDITIONS);
    let shared = Arc::new(Shared::default());
    let control = ControlEnd {
        messages,
        returned,
        reported,
        shared: Arc::clone(&shared),
        size,
        edits: 0,
    };
    let audio = AudioEnd {
        sent,
        waiting: BinaryHeap::with_capacity(size),
        edits: VecDeque::with_capacity(size),
        back,
        conditions,
        shared,
        received: 0,
        applied: None,
    };
    (control, audio)
}

/// The end of the control side.
pub(crate) struct ControlEnd<S> {
    messages: Producer<Sent<S>>,
    returned: Consumer<Back<S>>,
    reported: Consumer<Condition>,
    shared: Arc<Shared>,
    size: usize,
    /// How many of those that are counted are edits.
    edits: usize,
}

impl<S> ControlEnd<S> {
    /// Whether there is room for another message.
    fn has_room(&self) -> bool {
        // `Acquire` shows the room that the audio side has made in the ring as well.
        self.shared.used.load(Memory::Acquire) < self.size
    }

    /// Whether there is room for another edit. They leave a quarter of all room to messages.
    pub(crate) fn has_room_for_edit(&self) -> bool {
        self.has_room() && self.edits < self.size - self.size / 4
    }

    /// Sends a message, unless there is no room.
    pub(crate) fn send(&mut self, message: Message) -> Result<(), Full> {
        self.push(Sent::Message(message))
    }

    /// Sends an edit, unless there is no room.
    pub(crate) fn send_edit(&mut self, edit: Box<Transition<S>>) -> Result<(), Full> {
        self.push(Sent::Edit(edit))?;
        self.edits += 1;
        Ok(())
    }

    /// Takes back messages from a time on, which is that of this sample.
    pub(crate) fn withdraw(
        &mut self,
        what: Selected,
        time: Flicks,
        sample: u64,
    ) -> Result<(), Full> {
        self.push_withdrawal(Sent::Withdraw(what, time, sample))
    }

    /// Takes back all edits from this one on.
    pub(crate) fn withdraw_edits(&mut self, from: EditNumber) -> Result<(), Full> {
        self.push_withdrawal(Sent::WithdrawEdits(from))
    }

    fn push(&mut self, sent: Sent<S>) -> Result<(), Full> {
        if !self.has_room() {
            return Err(Full);
        }
        self.shared.used.fetch_add(1, Memory::Relaxed);
        self.push_counted(sent);
        Ok(())
    }

    fn push_withdrawal(&mut self, sent: Sent<S>) -> Result<(), Full> {
        if self.shared.withdrawals.load(Memory::Acquire) >= WITHDRAWALS {
            return Err(Full);
        }
        self.shared.withdrawals.fetch_add(1, Memory::Relaxed);
        self.push_counted(sent);
        Ok(())
    }

    fn push_counted(&mut self, sent: Sent<S>) {
        let sent = self.messages.push(sent);
        assert!(sent.is_ok(), "the ring has room for as many as are counted");
    }

    /// What has come back. Whoever frees it says [so](Self::free).
    pub(crate) fn next_returned(&mut self) -> Option<Back<S>> {
        self.returned.pop().ok()
    }

    /// Makes room for so many others.
    pub(crate) fn free(&self, count: usize) {
        self.shared.used.fetch_sub(count, Memory::Relaxed);
    }

    /// The same for an edit.
    pub(crate) fn free_edit(&mut self) {
        self.edits -= 1;
        self.free(1);
    }

    /// The first sample that is not computed yet.
    pub(crate) fn next_sample(&self) -> u64 {
        // `Acquire` shows all that came back before this was told, such as which edits have applied.
        self.shared.next_sample.load(Memory::Acquire)
    }

    pub(crate) fn next_condition(&mut self) -> Option<Condition> {
        self.reported.pop().ok()
    }
}

/// As many wait as there is room for.
#[derive(Debug)]
pub(crate) struct Full;

/// The end of the audio side. Nothing here allocates or frees.
pub(crate) struct AudioEnd<S> {
    sent: Consumer<Sent<S>>,
    waiting: BinaryHeap<Waiting>,
    /// In the order in which they were sent, which is that in which they apply.
    edits: VecDeque<Box<Transition<S>>>,
    back: Producer<Back<S>>,
    conditions: Producer<Condition>,
    shared: Arc<Shared>,
    /// Messages and edits.
    received: u64,
    /// The last edit that has applied.
    applied: Option<EditNumber>,
}

/// What concerns the audio side as soon as it arrives, whenever it applies.
pub(crate) enum Arrival<'a, S> {
    /// An edit that is going to wait.
    Edit(&'a mut Transition<S>),
    /// The curves in progress for these stop at a time.
    Withdrawal(Selected, Flicks),
}

impl<S: Sample> AudioEnd<S> {
    /// Takes in what was sent since the last time. What applies now does so at this sample, which
    /// has this time.
    pub(crate) fn receive(
        &mut self,
        now: u64,
        time_now: Flicks,
        mut look_at: impl FnMut(Arrival<'_, S>),
    ) {
        while let Ok(sent) = self.sent.pop() {
            match sent {
                Sent::Message(mut message) => {
                    let is_late = message.content.is_for_value() && message.sample < now;
                    if message.time.is_none() || is_late {
                        message.sample = now;
                    }
                    self.wait(message);
                }
                Sent::Edit(mut edit) => {
                    edit.order = self.next_order();
                    look_at(Arrival::Edit(&mut edit));
                    self.edits.push_back(edit);
                }
                Sent::Withdraw(what, time, sample) => {
                    let end = time.max(time_now);
                    self.take_back(what, time, sample, end);
                    look_at(Arrival::Withdrawal(what, end));
                    self.end_withdrawal();
                }
                Sent::WithdrawEdits(from) => self.take_back_edits(from),
            }
        }
    }

    fn wait(&mut self, message: Message) {
        let order = self.next_order();
        self.waiting.push(Waiting {
            order,
            held: None,
            message,
        });
    }

    const fn next_order(&mut self) -> u64 {
        self.received += 1;
        self.received - 1
    }

    /// Takes messages from a time on out of those that wait. Curves that begin before it are going
    /// to stop at the end.
    fn take_back(&mut self, what: Selected, time: Flicks, sample: u64, end: Flicks) {
        let mut waiting = std::mem::take(&mut self.waiting).into_vec();
        let mut place = 0;
        while let Some(Waiting { message, .. }) = waiting.get_mut(place) {
            if !what.has(&message.content) {
                place += 1;
                continue;
            }
            let is_later = message
                .time
                .map_or(message.sample >= sample, |own| own >= time);
            if is_later {
                match waiting.swap_remove(place).message.content {
                    Content::Curve(_, curve) => self.give_back(Some(curve.into_curve())),
                    _ => self.make_room(),
                }
            } else {
                if let Content::Curve(_, curve) = &mut message.content {
                    curve.end_at(end);
                }
                place += 1;
            }
        }
        self.waiting = BinaryHeap::from(waiting);
    }

    fn take_back_edits(&mut self, from: EditNumber) {
        while self.edits.back().is_some_and(|edit| edit.number >= from) {
            if let Some(edit) = self.edits.pop_back() {
                self.send_back(Back::Unused(edit));
            }
        }
        let applied = self.applied.filter(|&applied| applied >= from);
        self.end_withdrawal();
        self.send_back(Back::Withdrawn(applied));
    }

    /// The edits that wait, in their order.
    pub(crate) fn edits(&self) -> impl Iterator<Item = &Transition<S>> + Clone {
        self.edits.iter().map(|edit| &**edit)
    }

    /// The same, to take something out of them.
    pub(crate) fn edits_mut(&mut self) -> impl Iterator<Item = &mut Transition<S>> {
        self.edits.iter_mut().map(|edit| &mut **edit)
    }

    /// The next edit if it applies before a sample, and the sample at which it does. From here on it
    /// cannot be withdrawn.
    pub(crate) fn next_edit(
        &mut self,
        before: u64,
        moment: impl Fn(&Transition<S>) -> u64,
    ) -> Option<(Box<Transition<S>>, u64)> {
        let moment = Some(moment(self.edits.front()?)).filter(|moment| *moment < before)?;
        let edit = self.edits.pop_front()?;
        self.applied = Some(edit.number);
        Some((edit, moment))
    }

    /// The next message that comes before this rank. It is taken [out](Self::take_out) or put
    /// [back](Self::hold).
    pub(crate) fn next_message(&mut self, before: Rank) -> Option<Waiting> {
        let next = self.waiting.peek()?;
        if next.rank() >= before {
            return None;
        }
        self.waiting.pop()
    }

    /// Lets a message wait for an edit.
    pub(crate) fn hold(&mut self, mut waiting: Waiting, edit: Rank) {
        waiting.held = Some(edit);
        self.waiting.push(waiting);
    }

    /// Makes room for another message, unless this one goes on to need its own: the memory of a curve
    /// has to come back first, and a note has to be [heard](Self::make_room).
    pub(crate) fn take_out(&self, message: &Message) {
        if !matches!(message.content, Content::Curve(..) | Content::Note(..)) {
            self.make_room();
        }
    }

    /// Makes room for another message, as one has done its work.
    pub(crate) fn make_room(&self) {
        self.shared.used.fetch_sub(1, Memory::Release);
    }

    fn end_withdrawal(&self) {
        self.shared.withdrawals.fetch_sub(1, Memory::Release);
    }

    /// Lets the control side know the first sample that is not computed yet.
    pub(crate) fn tell_next_sample(&self, sample: u64) {
        self.shared.next_sample.store(sample, Memory::Release);
    }

    /// Sends the memory of a curve back.
    pub(crate) fn give_back(&mut self, curve: Option<Curve>) {
        if let Some(curve) = curve {
            self.send_back(Back::Curve(curve));
        }
    }

    pub(crate) fn send_back(&mut self, back: Back<S>) {
        let sent = self.back.push(back);
        assert!(sent.is_ok(), "the ring has room for all that was sent");
    }

    /// Reports a condition. `false` if there is no room now.
    pub(crate) fn report(&mut self, condition: Condition) -> bool {
        self.conditions.push(condition).is_ok()
    }
}

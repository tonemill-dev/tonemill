//! What the audio side works on: every node in its place, the order in which they run, and the memory
//! that they share.

pub(crate) mod awake;
pub(crate) mod loops;
#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;

use crate::condition::{ParameterNumber, Recipient};
use crate::edit::EditNumber;
use crate::fade::{Arrival, Fades};
use crate::graph::{CvAction, EdgeId, NodeId};
use crate::live::{LiveValue, Stand};
use crate::node::{AnyNode, Session, Signal};
use crate::parameter::{self, Description, Descriptions};
use crate::parts::{
    Coming, EdgeKey, Entrance, Layer, LinkPlace, Name, Part, PartKind, Parts, Storing, Way,
};
use crate::past::held::{Held, StoredValues};
use crate::past::{NotePast, Onset, Past, Taken};
use crate::unit::Unit;
use crate::{
    AudioBuffer, Conversion, Flicks, Layout, Line, NoteAction, NoteBuffer, NoteEvent, NoteOrigin,
    Sample, Transport, TransportBuffer,
};
use awake::{Awake, Nodes};
use loops::Arranged;

/// Puts so many nodes in an order in which each one comes after all that it hears. An edge is a pair
/// of the node that is heard and the one that hears it.
///
/// What a node hears comes right before it where possible, so that few buffers are in use at the
/// same time.
///
/// # Errors
///
/// If there are loops, with the nodes of each one that was found.
pub(crate) fn order(
    count: usize,
    edges: impl IntoIterator<Item = (usize, usize)>,
) -> Result<Vec<usize>, Vec<Vec<usize>>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        OnPath,
        Done,
    }

    let mut heard = vec![BTreeSet::new(); count];
    let mut is_heard = vec![false; count];
    for (from, to) in edges {
        heard[to].insert(from);
        is_heard[from] = true;
    }
    let mut heard: Vec<_> = heard.into_iter().map(BTreeSet::into_iter).collect();
    let mut marks = vec![Mark::New; count];
    let (mut order, mut loops) = (Vec::with_capacity(count), Vec::new());
    // Against the edges, from the nodes that nobody hears. What these do not reach is in a loop or
    // leads into one.
    let ends = (0..count).filter(|&node| !is_heard[node]);
    for end in ends.chain(0..count) {
        if marks[end] != Mark::New {
            continue;
        }
        marks[end] = Mark::OnPath;
        let mut path = vec![end];
        while let Some(&node) = path.last() {
            let Some(before) = heard[node].next() else {
                marks[node] = Mark::Done;
                order.push(node);
                path.pop();
                continue;
            };
            match marks[before] {
                Mark::New => {
                    marks[before] = Mark::OnPath;
                    path.push(before);
                }
                Mark::OnPath => {
                    let back = path.iter().rev().copied();
                    let back = back.take_while(|&node| node != before);
                    loops.push(back.chain([before]).collect());
                }
                Mark::Done => {}
            }
        }
    }
    if loops.is_empty() {
        Ok(order)
    } else {
        Err(loops)
    }
}

/// By how many samples each node hears the music later than a node that hears nothing, if every path
/// that arrives early waits for the others.
///
/// The nodes run in this order, and each has its latency. Those of `ends` are lined up with each
/// other.
pub(crate) fn lags(
    order: &[usize],
    latencies: &[u64],
    edges: impl Iterator<Item = (usize, usize)> + Clone,
    ends: impl Iterator<Item = usize> + Clone,
) -> Vec<u64> {
    let mut lags = vec![0; latencies.len()];
    if latencies.iter().all(|latency| *latency == 0) {
        return lags;
    }
    // The readers of all nodes in one list, those of the first node first.
    let mut firsts = vec![0; latencies.len() + 1];
    for (from, _) in edges.clone() {
        firsts[from + 1] += 1;
    }
    for node in 1..firsts.len() {
        firsts[node] += firsts[node - 1];
    }
    let mut readers = vec![0; firsts[latencies.len()]];
    let mut next = firsts.clone();
    for (from, to) in edges {
        readers[next[from]] = to;
        next[from] += 1;
    }
    for &node in order {
        let given = u64::saturating_add(lags[node], latencies[node]);
        for &reader in &readers[firsts[node]..firsts[node + 1]] {
            lags[reader] = given.max(lags[reader]);
        }
    }
    let last = ends.clone().map(|end| lags[end]).max().unwrap_or(0);
    ends.for_each(|end| lags[end] = last);
    lags
}

/// Says for each of so many nodes to which cluster it belongs, or `None` if it is on no loop. Two
/// nodes are in the same one if edges lead from each of them to the other, by whatever way.
pub(crate) fn clusters(count: usize, edges: &[(usize, usize)]) -> Vec<Option<usize>> {
    let mut next = vec![Vec::new(); count];
    let mut before = vec![Vec::new(); count];
    for &(from, to) in edges {
        next[from].push(to);
        before[to].push(from);
    }
    // First the order in which the ways out of each node end. Then, from the last of them, whatever
    // leads there and is not taken yet belongs to it.
    let (mut is_seen, mut ended) = (vec![false; count], Vec::with_capacity(count));
    for start in 0..count {
        let mut path = Vec::new();
        if !std::mem::replace(&mut is_seen[start], true) {
            path.push((start, 0));
        }
        while let Some((node, place)) = path.last_mut() {
            let node = *node;
            let Some(&to) = next[node].get(*place) else {
                ended.push(node);
                path.pop();
                continue;
            };
            *place += 1;
            if !std::mem::replace(&mut is_seen[to], true) {
                path.push((to, 0));
            }
        }
    }
    let mut clusters = vec![usize::MAX; count];
    for &start in ended.iter().rev() {
        let mut left = vec![start];
        while let Some(node) = left.pop() {
            if clusters[node] == usize::MAX {
                clusters[node] = start;
                left.extend(&before[node]);
            }
        }
    }
    let mut sizes = vec![0; count];
    for &cluster in &clusters {
        sizes[cluster] += 1;
    }
    let is_loop = |cluster: &usize| sizes[*cluster] > 1;
    let clusters = clusters.into_iter();
    clusters
        .map(|cluster| Some(cluster).filter(is_loop))
        .collect()
}

/// A place that nothing else takes for as long as something is in it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Slot {
    segment: u32,
    index: u32,
    given: Given,
}

/// Which time it is that a place was given away. Without debug assertions, nobody counts.
///
/// Whoever still names a place after somebody else has got it has made a mistake that is hard to hear: the
/// sound changes, but only in a graph in which somebody else came there at that moment. So with debug
/// assertions, each place knows for whom it is, and whoever else looks into it panics.
#[derive(Debug, Default, Clone, Copy)]
struct Given {
    #[cfg(debug_assertions)]
    count: u32,
}

impl Given {
    /// Counts one more.
    #[cfg_attr(
        not(debug_assertions),
        expect(
            clippy::needless_pass_by_ref_mut,
            reason = "it counts with debug assertions"
        )
    )]
    fn next(&mut self) -> Self {
        #[cfg(debug_assertions)]
        {
            self.count += 1;
        }
        *self
    }

    /// Panics if it is not the same time as the one that somebody names.
    #[inline]
    #[track_caller]
    fn check_same(self, named: Self) {
        #[cfg(debug_assertions)]
        assert!(
            self.count == named.count,
            "somebody else has this place: {self:?} and not {named:?}"
        );
        let _ = (self, named);
    }

    /// Panics if it is a later time than the one that somebody names.
    #[inline]
    #[track_caller]
    fn check_not_after(self, named: Self) {
        #[cfg(debug_assertions)]
        assert!(
            self.count <= named.count,
            "somebody else has this place: {self:?} and not {named:?}"
        );
        let _ = (self, named);
    }
}

/// It makes no difference to which place it is, so that nothing depends on it.
impl PartialEq for Given {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Given {}

impl PartialOrd for Given {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Given {
    fn cmp(&self, _: &Self) -> Ordering {
        Ordering::Equal
    }
}

/// Places next to each other.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Slots {
    first: Slot,
    count: u32,
}

impl From<Slot> for Slots {
    fn from(first: Slot) -> Self {
        Self { first, count: 1 }
    }
}

impl Slots {
    pub(crate) fn iter(self) -> impl Iterator<Item = Slot> {
        let first = self.first;
        (first.index..first.index + self.count).map(move |index| Slot { index, ..first })
    }

    /// One of them, counted from 0.
    pub(crate) fn at(self, place: usize) -> Slot {
        let place = u32::try_from(place)
            .ok()
            .filter(|&place| place < self.count);
        Slot {
            index: self.first.index + place.expect("within what was taken"),
            ..self.first
        }
    }
}

/// Something for each of some places, for the control side.
#[derive(Debug, Clone)]
pub(crate) struct BySlot<T>(Vec<Vec<Option<(Given, T)>>>);

impl<T> Default for BySlot<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> BySlot<T> {
    #[track_caller]
    pub(crate) fn get(&self, slot: Slot) -> Option<&T> {
        let segment = self.0.get(slot.segment as usize)?;
        let (given, value) = segment.get(slot.index as usize)?.as_ref()?;
        given.check_same(slot.given);
        Some(value)
    }

    #[track_caller]
    pub(crate) fn get_mut(&mut self, slot: Slot) -> Option<&mut T> {
        let segment = self.0.get_mut(slot.segment as usize)?;
        let (given, value) = segment.get_mut(slot.index as usize)?.as_mut()?;
        given.check_same(slot.given);
        Some(value)
    }

    #[track_caller]
    pub(crate) fn insert(&mut self, slot: Slot, value: T) {
        let (segment, index) = (slot.segment as usize, slot.index as usize);
        if self.0.len() <= segment {
            self.0.resize_with(segment + 1, Vec::new);
        }
        if self.0[segment].len() <= index {
            self.0[segment].resize_with(index + 1, || None);
        }
        let place = &mut self.0[segment][index];
        if let Some((given, _)) = place {
            given.check_not_after(slot.given);
        }
        *place = Some((slot.given, value));
    }

    #[track_caller]
    pub(crate) fn remove(&mut self, slot: Slot) {
        let segment = self.0.get_mut(slot.segment as usize);
        if let Some(place) = segment.and_then(|segment| segment.get_mut(slot.index as usize)) {
            if let Some((given, _)) = place {
                given.check_same(slot.given);
            }
            *place = None;
        }
    }

    /// In the order of the places.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Slot, &T)> {
        self.0.iter().zip(0..).flat_map(|(all, segment)| {
            all.iter().zip(0..).filter_map(move |(value, index)| {
                let (given, value) = value.as_ref()?;
                let slot = Slot {
                    segment,
                    index,
                    given: *given,
                };
                Some((slot, value))
            })
        })
    }
}

impl<T> Index<Slot> for BySlot<T> {
    type Output = T;

    #[track_caller]
    fn index(&self, slot: Slot) -> &T {
        self.get(slot).expect("something is there")
    }
}

impl<T> FromIterator<(Slot, T)> for BySlot<T> {
    fn from_iter<I: IntoIterator<Item = (Slot, T)>>(values: I) -> Self {
        let mut all = Self::default();
        for (slot, value) in values {
            all.insert(slot, value);
        }
        all
    }
}

/// What is in such places. When there have to be more, nothing that is there moves, as that would
/// take the audio side long in a large graph.
#[derive(Debug)]
pub(crate) struct Places<T> {
    segments: Vec<Segment<T>>,
}

/// Places next to each other, and for whom each of them is.
#[derive(Debug)]
pub(crate) struct Segment<T> {
    values: Vec<T>,
    owners: Owners,
}

/// For each of some places, which time it was that it was given to whoever has it.
///
/// Not a list of its own in each segment: that would make each larger also without debug assertions, and every
/// look into a place slower.
#[derive(Debug, Default)]
struct Owners {
    #[cfg(debug_assertions)]
    given: Vec<Given>,
}

impl Owners {
    fn new(size: u32) -> Self {
        let _ = size;
        Self {
            #[cfg(debug_assertions)]
            given: (0..size).map(|_| Given::default()).collect(),
        }
    }

    #[inline]
    fn of(&self, slot: Slot) -> Given {
        let _ = self;
        #[cfg(debug_assertions)]
        let slot = Slot {
            given: self.given[slot.index as usize],
            ..slot
        };
        slot.given
    }

    #[inline]
    fn hand_to(&mut self, slot: Slot) {
        #[cfg(debug_assertions)]
        {
            self.given[slot.index as usize] = slot.given;
        }
        let _ = (self, slot);
    }
}

impl<T: Default> Segment<T> {
    /// So many places with nothing in them.
    pub(crate) fn new(size: u32) -> Self {
        Self {
            values: (0..size).map(|_| T::default()).collect(),
            owners: Owners::new(size),
        }
    }
}

/// Each segment is at least as large as all before it, so there are never more.
const SEGMENTS: usize = 40;

impl<T> Places<T> {
    pub(crate) fn new() -> Self {
        let mut segments = Vec::with_capacity(SEGMENTS);
        // For what has no places.
        segments.push(Segment {
            values: Vec::new(),
            owners: Owners::default(),
        });
        Self { segments }
    }

    /// Takes in more places. Allocates nothing.
    pub(crate) fn grow(&mut self, segments: &mut Vec<Segment<T>>) {
        debug_assert!(self.segments.len() + segments.len() <= SEGMENTS);
        self.segments.append(segments);
    }

    #[track_caller]
    pub(crate) fn all(&self, slots: Slots) -> &[T] {
        if slots.count > 0 {
            self.check(slots.first);
        }
        let first = slots.first.index as usize;
        let segment = &self.segments[slots.first.segment as usize];
        &segment.values[first..first + slots.count as usize]
    }

    /// Gives this place to those who name it as this one does, and to nobody else.
    #[track_caller]
    pub(crate) fn hand_to(&mut self, slot: Slot) -> &mut T {
        let segment = &mut self.segments[slot.segment as usize];
        // Nobody clears it for those who have it now but they themselves.
        segment.owners.of(slot).check_not_after(slot.given);
        segment.owners.hand_to(slot);
        &mut segment.values[slot.index as usize]
    }

    /// The name of a place for whoever has it at present, whoever had it when it got this name.
    #[inline]
    pub(crate) fn present(&self, slot: Slot) -> Slot {
        let given = self.segments[slot.segment as usize].owners.of(slot);
        Slot { given, ..slot }
    }

    /// Puts something in each of these places, and keeps what was there instead.
    #[track_caller]
    pub(crate) fn exchange(&mut self, others: &mut [(Slot, T)]) {
        for (slot, other) in others {
            std::mem::swap(self.hand_to(*slot), other);
        }
    }

    #[inline]
    #[track_caller]
    fn check(&self, slot: Slot) {
        let owners = &self.segments[slot.segment as usize].owners;
        owners.of(slot).check_same(slot.given);
    }
}

impl<T> Index<Slot> for Places<T> {
    type Output = T;

    #[inline]
    #[track_caller]
    fn index(&self, slot: Slot) -> &T {
        self.check(slot);
        &self.segments[slot.segment as usize].values[slot.index as usize]
    }
}

impl<T> IndexMut<Slot> for Places<T> {
    #[inline]
    #[track_caller]
    fn index_mut(&mut self, slot: Slot) -> &mut T {
        self.check(slot);
        &mut self.segments[slot.segment as usize].values[slot.index as usize]
    }
}

/// Which places are free, as the control side keeps account of them. A place is free again once nobody names
/// it any more: see [`Rooms`](crate::parts::Rooms).
#[derive(Debug, Default)]
pub(crate) struct Room {
    /// Places of all segments together.
    total: u32,
    /// What nobody has used in the last segment.
    unused: Slots,
    /// By how many there are next to each other.
    free: BTreeMap<u32, Vec<Slot>>,
    /// The sizes of the segments that the audio side does not have yet.
    grown: Vec<u32>,
    /// How often places were given away.
    given: Given,
}

impl Room {
    const LEAST: u32 = 16;

    /// Makes room for so many in a row, so that what comes together lies together.
    pub(crate) fn make(&mut self, count: usize) {
        let count = u32::try_from(count).expect("fewer than 2^32 of a kind");
        if self.unused.count >= count {
            return;
        }
        let rest = std::mem::take(&mut self.unused);
        self.free.entry(1).or_default().extend(rest.iter());
        let size = count.max(self.total).max(Self::LEAST);
        self.total = self.total.checked_add(size).expect("fewer than 2^32");
        self.unused = Slots {
            first: Slot {
                segment: rest.first.segment + 1,
                ..Slot::default()
            },
            count: size,
        };
        self.grown.push(size);
    }

    /// Takes so many places next to each other.
    pub(crate) fn take(&mut self, count: usize) -> Slots {
        if count == 0 {
            return Slots::default();
        }
        let wanted = u32::try_from(count).expect("fewer than 2^32 of a kind");
        let free = self.free.get_mut(&wanted).and_then(Vec::pop);
        let first = free.unwrap_or_else(|| {
            self.make(count);
            let first = self.unused.first;
            self.unused.first.index += wanted;
            self.unused.count -= wanted;
            first
        });
        Slots {
            first: Slot {
                given: self.given.next(),
                ..first
            },
            count: wanted,
        }
    }

    pub(crate) fn take_one(&mut self) -> Slot {
        self.take(1).first
    }

    pub(crate) fn give(&mut self, slots: Slots) {
        if slots.count > 0 {
            let free = self.free.entry(slots.count).or_default();
            free.push(slots.first);
        }
    }

    pub(crate) const fn total(&self) -> usize {
        self.total as usize
    }

    /// How many places somebody has or can still name.
    #[cfg(test)]
    pub(crate) fn used(&self) -> usize {
        let free = self
            .free
            .iter()
            .map(|(&count, all)| count as usize * all.len());
        self.total() - self.unused.count as usize - free.sum::<usize>()
    }

    /// The sizes of the segments that the audio side does not have yet.
    pub(crate) fn grown(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.grown)
    }
}

/// Everything that the audio side needs to run a graph.
pub(crate) struct Schedule<S> {
    pub(crate) nodes: Nodes<S>,
    pub(crate) plan: Plan,
    pub(crate) book: Book,
    pub(crate) memory: Memory<S>,
}

/// The order in which nodes run, and on which buffers.
///
/// What a node was heard by can be gone before the plan that no longer names it: such a place is
/// left out.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) turns: Vec<Planned>,
    /// For each node a buffer for each edge that brings it sound, and then one for each of its
    /// outputs for audio.
    pub(crate) buffers: Vec<usize>,
    pub(crate) sources: Vec<Slot>,
    pub(crate) sinks: Vec<Slot>,
    /// By how many samples the last of the nodes hears the music later.
    pub(crate) lag: u64,
    /// For each node the place of its turn, or that of the loop that it is on.
    pub(crate) turn_of: BySlot<usize>,
    /// For each node the turns of those that hear it.
    pub(crate) readers: Vec<usize>,
    /// Which turns are taken in a control step.
    pub(crate) awake: Awake,
}

/// What comes next in a plan.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Planned {
    Turn(Turn),
    /// So many of the following take turns in stretches of so many samples.
    Loop {
        count: usize,
        stretch: usize,
    },
}

impl Planned {
    /// How many places it has among the turns, with all that is on a loop.
    pub(crate) const fn count(&self) -> usize {
        match self {
            Self::Turn(_) => 1,
            Self::Loop { count, .. } => *count + 1,
        }
    }
}

/// All nodes with the places of their turns, where a loop has one for all that is on it.
fn turn_places(turns: &[Planned]) -> impl Iterator<Item = (Slot, usize)> {
    let (mut own, mut end) = (0, 0);
    turns
        .iter()
        .enumerate()
        .filter_map(move |(place, planned)| {
            if place >= end {
                (own, end) = (place, place + planned.count());
            }
            match planned {
                Planned::Turn(turn) => Some((turn.node, own)),
                Planned::Loop { .. } => None,
            }
        })
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Turn {
    pub(crate) node: Slot,
    /// The place of its first buffer in the list of the plan.
    pub(crate) buffers: usize,
    /// The places of its readers in the list of the plan, from the first one to the one after the last.
    pub(crate) readers: [usize; 2],
}

/// Which node and which gain messages reach at present. A message says for whom it is, and finds its
/// way only when it applies.
#[derive(Debug, Default)]
pub(crate) struct Book {
    /// In the order of their ids.
    pub(crate) nodes: Vec<(NodeId, Slot)>,
    /// In the order of their ids.
    pub(crate) gains: Vec<(EdgeId, Unit, Slot)>,
}

impl Book {
    pub(crate) fn new(parts: &Parts) -> Self {
        let nodes = parts.nodes.iter().filter(|(key, _)| !key.stores);
        let nodes = nodes.map(|(key, &slot)| (key.id, slot));
        let gains = parts.edges.iter();
        Self {
            nodes: nodes.collect(),
            gains: gains
                .map(|(&id, gain)| (id, gain.unit, gain.slot))
                .collect(),
        }
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<Slot> {
        let place = self.nodes.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        Some(self.nodes[place].1)
    }

    /// The gain of an edge, if it counts in this unit.
    pub(crate) fn gain(&self, id: EdgeId, unit: Unit) -> Option<Slot> {
        let gains = &self.gains;
        let place = gains.binary_search_by_key(&id, |(id, ..)| *id).ok()?;
        let (_, own, slot) = gains[place];
        (own == unit).then_some(slot)
    }

    /// The place of what a message is for. `None` if nobody is there.
    pub(crate) fn place(&self, to: Recipient) -> Option<Slot> {
        match to {
            Recipient::Node(node) => self.node(node),
            Recipient::Edge(edge) => self.any_gain(edge),
            _ => None,
        }
    }

    /// The gain of an edge in whatever unit.
    pub(crate) fn any_gain(&self, id: EdgeId) -> Option<Slot> {
        let place = self.gains.binary_search_by_key(&id, |(id, ..)| *id).ok()?;
        Some(self.gains[place].2)
    }
}

impl<S: Sample> Schedule<S> {
    /// Changes what a node hears, and lets the gains of its CV wake it from here on.
    pub(crate) fn rewire(&mut self, slot: Slot, change: impl FnOnce(&mut Running<S>)) {
        let node = self.nodes.reach(&mut self.plan, slot);
        change(node);
        for lead in node.wiring.cv() {
            self.memory.values.all[lead.gain].owner = Some(slot);
        }
    }

    /// One without places, for the first transition to fill. So many edits can fade at the same time.
    pub(crate) fn new(session: &Session, edits: usize) -> Self {
        Self {
            nodes: Nodes::new(),
            plan: Plan::default(),
            book: Book::default(),
            memory: Memory {
                buffers: Vec::new(),
                outputs: Places::new(),
                pasts: Places::new(),
                values: LiveValues {
                    all: Places::new(),
                    moving: Vec::new(),
                    kept: Vec::new(),
                    in_music: Vec::new(),
                    were_held: false,
                },
                fades: Fades::new(session, edits),
            },
        }
    }
}

/// What the nodes of a schedule share.
pub(crate) struct Memory<S> {
    /// For the sound of one control step each. Several outputs can use one after the other.
    pub(crate) buffers: Vec<AudioBuffer<S>>,
    /// The outputs of each node, in the place that the node has.
    pub(crate) outputs: Places<Outputs<S>>,
    /// What each node has given, in the place that the node has.
    pub(crate) pasts: Places<NodePast<S>>,
    /// The parameters of all nodes and the gains of all edges.
    pub(crate) values: LiveValues,
    pub(crate) fades: Fades<S>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each says something of its own, and they change at different times"
)]
pub(crate) struct Running<S> {
    pub(crate) id: NodeId,
    pub(crate) role: Role<S>,
    pub(crate) wiring: Wiring<S>,
    pub(crate) hears_notes: bool,
    /// How many samples later than what it hears its sound comes.
    pub(crate) latency: u64,
    /// Its places among all values.
    pub(crate) parameters: Slots,
    /// By which of its parameters messages find it.
    pub(crate) names: Arc<[Name]>,
    /// The last control step in which something that moves it may have done so, and the last one in
    /// which it was not left out. Once the second is later, it knows where everything stands.
    pub(crate) stirred: u64,
    pub(crate) ran: u64,
    /// Whether it has not run yet.
    pub(crate) is_new: bool,
    /// Whether it does nothing until something reaches it.
    pub(crate) rests: bool,
    /// Whether somebody hears later what it gives.
    pub(crate) keeps_past: bool,
    /// The notes that were sent to it and that it has not heard before this control step.
    pub(crate) sent: Range<usize>,
    /// The first sample for which none of what was sent to it has reached it.
    pub(crate) heard_until: u64,
    /// Where the music stands still for it, once an edit has taken it away. It is found while all
    /// edits are known that decide on it.
    pub(crate) stood: Option<Transport>,
    /// Note events that found no room, and of which the application was not told yet.
    pub(crate) dropped: u64,
    /// The same for those that it gave for samples of other stretches.
    pub(crate) misplaced: u64,
    /// Set while there are values that are not numbers, and for a second after the last one.
    pub(crate) fault: Option<Fault>,
    /// Its times and rates.
    pub(crate) timed: Box<[Timed]>,
}

/// A time or a rate of a node.
pub(crate) struct Timed {
    /// Its place among all values.
    pub(crate) slot: Slot,
    /// As which the application hears of it.
    pub(crate) number: ParameterNumber,
    /// Set while the tempo brings it beyond its range, and for a second after that.
    pub(crate) held: Option<Fault>,
}

/// What is in a place that no node has taken.
impl<S> Default for Running<S> {
    fn default() -> Self {
        Self {
            id: NodeId::new(0),
            role: Role::Vacant,
            wiring: Wiring::default(),
            hears_notes: false,
            latency: 0,
            parameters: Slots::default(),
            names: Arc::default(),
            stirred: 0,
            ran: 0,
            is_new: false,
            stood: None,
            rests: false,
            keeps_past: false,
            sent: 0..0,
            heard_until: u64::MAX,
            dropped: 0,
            misplaced: 0,
            fault: None,
            timed: Box::default(),
        }
    }
}

/// Something that lasts and of which the application is told, such as values that are not numbers.
#[derive(Debug)]
pub(crate) struct Fault {
    /// The first sample of the last control step that had it.
    pub(crate) last: u64,
    /// Whether the application knows that it began.
    pub(crate) is_told: bool,
}

/// Who does the work of a node.
pub(crate) enum Role<S> {
    Source(Gathered<S>),
    Sink,
    /// The half of a loop delay that gives what was stored.
    Giver,
    /// The half of a loop delay that stores.
    Storer(Storer),
    Node(Box<dyn AnyNode<S>>),
    /// There is no node.
    Vacant,
}

/// What the half of a loop delay does that stores.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Storer {
    pub(crate) storing: Storing,
    /// From when on what it stores counts. `None` if it always has.
    pub(crate) coming: Option<Coming>,
    /// Those that take the place of others have higher numbers.
    pub(crate) number: u64,
}

/// What the application has brought for the next control step of a source.
pub(crate) struct Gathered<S> {
    pub(crate) buffer: AudioBuffer<S>,
    pub(crate) sounds: bool,
    /// Samples that were missing, and of which the application was not told yet.
    pub(crate) missing: u64,
}

impl<S: Sample> Gathered<S> {
    pub(crate) fn new(layout: &Layout, session: &Session) -> Self {
        Self {
            buffer: buffer(layout.channels().len(), session),
            sounds: false,
            missing: 0,
        }
    }
}

/// What a node hears. An edit exchanges it as a whole.
#[derive(Debug)]
pub(crate) struct Wiring<S> {
    pub(crate) inputs: Inputs<S>,
    /// The parameters on which CV acts. Those edges that lead to the same one are next to each
    /// other, the oldest first.
    pub(crate) steered: Vec<Steered>,
    /// The edit that took the node out of the graph, and how many samples later its last sound reaches
    /// the node. After the fades of that edit the node is of no use.
    pub(crate) leaves: Option<(EditNumber, u64)>,
    /// By how much later the node hears the music. Each takes the place of the one before it. Empty
    /// if it hears the music as it is.
    pub(crate) lags: Vec<LagStage>,
    /// The same where it does not change and the node stays, as for most nodes. They do not have to
    /// look at the list.
    pub(crate) settled: Option<u64>,
    /// Whether CV reaches the node, which can move in every control step.
    pub(crate) has_cv: bool,
    /// Whether nothing of this takes the place of something else, and the node stays.
    pub(crate) is_unchanging: bool,
}

/// By how many samples a node hears the music later, from some moment on.
#[derive(Debug)]
pub(crate) struct LagStage {
    pub(crate) samples: u64,
    pub(crate) arrival: Arrival,
}

impl<S> Default for Wiring<S> {
    fn default() -> Self {
        Self {
            inputs: Inputs {
                audio: Vec::new(),
                cv: Vec::new(),
                notes: Vec::new(),
            },
            steered: Vec::new(),
            leaves: None,
            lags: Vec::new(),
            settled: Some(0),
            has_cv: false,
            is_unchanging: false,
        }
    }
}

/// The inputs of a node.
#[derive(Debug)]
pub(crate) struct Inputs<S> {
    pub(crate) audio: Vec<AudioIn<S>>,
    /// For each input its edges, in the order of their numbers. Of several with the same number, the
    /// last one says what is heard.
    pub(crate) cv: Vec<Vec<CvEdge<S>>>,
    /// The edges of all inputs, in the order of these and of their numbers. While one edge takes the
    /// place of another, both are there with the same origin, the oldest first.
    pub(crate) notes: Vec<NoteEdge>,
}

#[derive(Debug)]
pub(crate) struct AudioIn<S> {
    /// What the reader hears if nothing sounds. Inputs with the same number of channels share it.
    pub(crate) silence: Arc<AudioBuffer<S>>,
    /// In the order of their numbers. While one edge takes the place of another, both are there with
    /// the same number, the oldest first. The last one says what is heard.
    pub(crate) edges: Vec<AudioEdge>,
    /// Whether an edge takes the place of another.
    pub(crate) is_fading: bool,
}

#[derive(Debug)]
pub(crate) struct AudioEdge {
    pub(crate) number: u32,
    /// `None` if there is silence from here on.
    pub(crate) way: Option<AudioWay>,
    pub(crate) arrival: Arrival,
    /// Since when it sounds. This is found only while it fades in and comes later than it is given.
    pub(crate) onset: Option<Onset>,
    /// The first sample from which on all of it is heard before its fade is over, once that is known.
    pub(crate) whole_from: Option<u64>,
    /// The buffer that the reader hears in this control step. `None` if it is silent.
    pub(crate) heard: Option<usize>,
}

/// From where an edge brings something, and when.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lead {
    pub(crate) from: Output,
    /// The gain, among all values.
    pub(crate) gain: Slot,
    /// How many samples later it arrives, to be there together with others.
    pub(crate) delay: u64,
    /// By how many samples the reader hears the music later. The gain moves with that.
    pub(crate) lag: u64,
}

impl Lead {
    const fn new(way: &Way) -> Self {
        Self {
            from: way.from,
            gain: way.gain,
            delay: way.delay,
            lag: way.lag,
        }
    }
}

#[derive(Debug)]
pub(crate) struct AudioWay {
    pub(crate) lead: Lead,
    pub(crate) conversion: Conversion,
    /// Whether the reader can use the memory of the output while the gain is 1.
    pub(crate) may_share: bool,
}

#[derive(Debug)]
pub(crate) struct CvEdge<S> {
    pub(crate) number: u32,
    pub(crate) unit: Unit,
    /// `None` if there is nothing from here on.
    pub(crate) way: Option<Lead>,
    pub(crate) arrival: Arrival,
    /// What the reader hears in this control step. `None` if another edge says so.
    pub(crate) heard: Option<Line<S>>,
}

#[derive(Debug)]
pub(crate) struct NoteEdge {
    /// `None` if there are no notes to be heard.
    pub(crate) way: Option<Lead>,
    /// Which edge it is. `None` if there is none from here on. One that is not to be heard has no way,
    /// but the notes that it has given can still sound.
    pub(crate) edge: Option<EdgeKey>,
    pub(crate) origin: NoteOrigin,
    /// `None` if it has been there for long enough.
    pub(crate) coming: Option<Coming>,
    /// If its notes arrive later, the first sample of the output that has not come through yet. The
    /// first of several with other delays knows it for all.
    pub(crate) heard_until: Option<u64>,
}

impl NoteEdge {
    /// Whether it is the same edge as another one, which can have another delay.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.edge.is_some() && self.edge == other.edge && self.origin == other.origin
    }
}

/// A parameter on which CV acts.
#[derive(Debug)]
pub(crate) struct Steered {
    /// The parameter, among all values.
    pub(crate) parameter: Slot,
    /// `None` if nothing acts on it from here on.
    pub(crate) way: Option<CvWay>,
    pub(crate) arrival: Arrival,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CvWay {
    pub(crate) lead: Lead,
    pub(crate) action: CvAction,
}

/// An output of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Output {
    pub(crate) node: Slot,
    /// Its place among the outputs of the node that carry the same.
    pub(crate) place: usize,
}

/// What a node gives, for others to read while it does not run.
#[derive(Debug)]
pub(crate) struct Outputs<S> {
    pub(crate) audio: Vec<AudioOut<S>>,
    pub(crate) cv: Vec<CvOut<S>>,
    pub(crate) notes: Vec<NoteBuffer>,
}

impl<S> Default for Outputs<S> {
    fn default() -> Self {
        Self {
            audio: Vec::new(),
            cv: Vec::new(),
            notes: Vec::new(),
        }
    }
}

impl<S: Sample> Outputs<S> {
    pub(crate) fn new(part: &Part, session: &Session) -> Self {
        let mut outputs = Self::default();
        for layout in part.audio_outputs() {
            outputs.audio.push(AudioOut::new(layout));
        }
        for output in part.description.outputs() {
            match output.signal {
                Signal::Audio => {}
                Signal::Cv(unit) => outputs.cv.push(CvOut::new(unit, output.first, session)),
                Signal::Notes => outputs.notes.push(NoteBuffer::new(session.note_events())),
            }
        }
        outputs
    }

    /// Whether there is anything to hear in this control step: sound, CV that moves, or notes.
    #[inline]
    pub(crate) fn give(&self) -> bool {
        let Self { audio, cv, notes } = self;
        audio.iter().any(|output| !output.silent)
            || cv.iter().any(|output| !output.line.is_still())
            || notes.iter().any(|notes| !notes.events().is_empty())
    }
}

impl<S> Places<Outputs<S>> {
    #[inline]
    pub(crate) fn is_silent(&self, from: Output) -> bool {
        self[from.node].audio[from.place].silent
    }

    pub(crate) fn cv(&self, from: Output) -> &CvOut<S> {
        &self[from.node].cv[from.place]
    }

    pub(crate) fn notes(&self, from: Output) -> &NoteBuffer {
        &self[from.node].notes[from.place]
    }
}

#[derive(Debug)]
pub(crate) struct AudioOut<S> {
    /// Its place among the buffers in the present control step.
    pub(crate) buffer: usize,
    /// While the node runs, that buffer, as the node has to write to it and to read others.
    pub(crate) taken: AudioBuffer<S>,
    /// Whether the node asked for it in this control step, so that it may sound.
    pub(crate) asked: bool,
    pub(crate) silent: bool,
    /// Since when it sounds. This is found only while an edit is on its way.
    pub(crate) onset: Onset,
}

impl<S: Sample> AudioOut<S> {
    fn new(layout: &Layout) -> Self {
        Self {
            buffer: 0,
            taken: AudioBuffer::new(layout.channels().len(), 1),
            asked: false,
            silent: true,
            onset: Onset::default(),
        }
    }
}

/// What a node has given in the last control steps, for each output that somebody hears later.
#[derive(Debug)]
pub(crate) struct NodePast<S> {
    /// For each output for sound, or for none.
    pub(crate) audio: Vec<Past<Taken<S>>>,
    /// The value at the end of each control step, for each output for CV, or for none.
    pub(crate) cv: Vec<Past<S>>,
    /// For each output for notes, or for none.
    pub(crate) notes: Vec<NotePast>,
    /// What the half of a loop delay still has to give.
    pub(crate) held_sound: Held<Taken<S>>,
    pub(crate) held_cv: Held<StoredValues<S>>,
    /// The last control step for which it holds sound.
    pub(crate) sounds_until: u64,
}

impl<S> Default for NodePast<S> {
    fn default() -> Self {
        Self {
            audio: Vec::new(),
            cv: Vec::new(),
            notes: Vec::new(),
            held_sound: Held::default(),
            held_cv: Held::default(),
            sounds_until: 0,
        }
    }
}

impl<S: Sample> NodePast<S> {
    pub(crate) fn is_empty(&self) -> bool {
        self.held_sound.is_empty()
            && self.held_cv.is_empty()
            && self.audio.iter().all(Past::is_empty)
            && self.cv.iter().all(Past::is_empty)
            && self.notes.iter().all(NotePast::is_empty)
    }
}

#[derive(Debug)]
pub(crate) struct CvOut<S> {
    /// Its way through the present control step.
    pub(crate) line: Line<S>,
    pub(crate) unit: Unit,
}

impl<S: Sample> CvOut<S> {
    pub(crate) fn new(unit: Unit, first: f64, session: &Session) -> Self {
        let first = S::from_f64(first);
        let line = Line::new(first, first, session.step());
        Self { line, unit }
    }
}

/// Silence for one control step.
fn buffer<S: Sample>(channels: usize, session: &Session) -> AudioBuffer<S> {
    AudioBuffer::new(channels, session.step().samples())
}

/// Values, and which of them move.
pub(crate) struct LiveValues {
    pub(crate) all: Places<Playing>,
    /// The places of those that have to be computed in the next control step, each once. Those on
    /// which CV acts are not among them, as their nodes compute them.
    pub(crate) moving: Vec<Slot>,
    /// The places of those whose last values are kept, for somebody who hears the music later, and which
    /// have not stood still for as long as that. Each once.
    pub(crate) kept: Vec<Slot>,
    /// The places of those that stand still for as long as the tempo does, each once. Some may have
    /// left the music since.
    pub(crate) in_music: Vec<Slot>,
    /// Whether the tempo has held any value so far. Until then no node has to look at its own.
    pub(crate) were_held: bool,
}

impl LiveValues {
    /// Lets a value be computed from here on.
    pub(crate) fn begin_moving(&mut self, place: Slot) {
        let playing = &mut self.all[place];
        if !playing.past.is_empty() && !std::mem::replace(&mut playing.is_kept, true) {
            self.kept.push(place);
        }
        if !std::mem::replace(&mut playing.is_moving, true) {
            self.moving.push(place);
        }
    }

    /// Lets all values that follow the tempo be computed again, as it may be another one.
    pub(crate) fn move_in_music(&mut self) {
        while let Some(place) = self.in_music.pop() {
            // It is in the list until the tempo changes, whatever is in its place by now.
            let place = self.all.present(place);
            self.all[place].is_in_music = false;
            self.begin_moving(place);
        }
    }

    /// Puts other values in some places, and keeps those that were there instead.
    pub(crate) fn exchange(&mut self, others: &mut [(Slot, Playing)]) {
        for (slot, other) in others {
            let place = self.all.hand_to(*slot);
            // These belong to the place, whatever is in it.
            std::mem::swap(&mut place.is_moving, &mut other.is_moving);
            std::mem::swap(&mut place.is_in_music, &mut other.is_in_music);
            std::mem::swap(&mut place.is_kept, &mut other.is_kept);
            std::mem::swap(place, other);
            if self.all[*slot].is_there {
                self.begin_moving(*slot);
            }
        }
    }

    /// Does something to one value with another one.
    pub(crate) fn with<R>(
        &mut self,
        place: Slot,
        other: Slot,
        act: impl FnOnce(&mut LiveValue, &mut LiveValue) -> R,
    ) -> R {
        let mut value = std::mem::replace(&mut self.all[place].value, LiveValue::vacant());
        let result = act(&mut value, &mut self.all[other].value);
        self.all[place].value = value;
        result
    }

    /// Lets one value stand where the base of another one is at the end of the control step. While
    /// both nodes under an id are there, what is sent reaches one of them, and the other goes along.
    pub(crate) fn go_along(&mut self, place: Slot, other: Slot, end: Flicks) {
        if self.with(place, other, |value, other| value.stand_beside(other, end)) {
            self.begin_moving(place);
        }
    }
}

/// A value in its place.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so whatever the others are"
)]
pub(crate) struct Playing {
    pub(crate) value: LiveValue,
    /// The node whose parameter it is, or the one that hears CV through it. `None` for all other gains.
    pub(crate) owner: Option<Slot>,
    /// Where its base stood in the last control steps, if somebody hears the music later.
    pub(crate) past: Past<Stand>,
    /// Whether that moves, or has not stood still for long enough.
    pub(crate) is_kept: bool,
    /// Whether its node computes it, as CV acts on it or the node hears the music later, or because
    /// that was so until now.
    pub(crate) is_steered: bool,
    /// Whether it is among those that move.
    pub(crate) is_moving: bool,
    /// Whether it is among those that wait for another tempo.
    pub(crate) is_in_music: bool,
    /// Whether there is a value at all.
    pub(crate) is_there: bool,
}

impl Playing {
    pub(crate) fn new(value: LiveValue, is_steered: bool) -> Self {
        Self {
            value,
            owner: None,
            past: Past::default(),
            is_kept: false,
            is_steered,
            is_moving: false,
            is_in_music: false,
            is_there: true,
        }
    }
}

/// What is in a place without a value.
impl Default for Playing {
    fn default() -> Self {
        Self {
            is_there: false,
            ..Self::new(LiveValue::vacant(), false)
        }
    }
}

/// Memory for the work on one node after the other.
pub(crate) struct Hands<S> {
    /// The notes that the application sent and that their nodes have not heard yet. Each keeps its place
    /// in the queue until then, so there are never more than that has room for.
    pub(crate) sent: Vec<SentNote>,
    /// How many there have been.
    count: u64,
    /// The notes that one node hears.
    pub(crate) notes: Vec<NoteEvent>,
    pub(crate) order: Vec<NotePlace>,
    /// A gain that moves.
    pub(crate) gains: Vec<S>,
    /// The transport for nodes that do not hear the music as it is.
    pub(crate) transports: TransportBuffer,
    /// What holds there at the first sample of the control step.
    pub(crate) at_start: Transport,
    /// By how many samples that is later. `None` if it is for one node only, or was not found yet.
    pub(crate) lag: Option<u64>,
}

/// Where to find an event that a node hears. The smaller of two comes first.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct NotePlace {
    pub(crate) sample: u64,
    /// False for the end of all notes, unless something else came from the same place at this sample
    /// before it. A node can hand such ends on without a look at where they came from, so what begins
    /// elsewhere at the same sample comes after them.
    pub(crate) is_after_ends: bool,
    /// The edge, or `None` for what the application sent.
    pub(crate) edge: Option<usize>,
    /// `None` for the end of all notes, where another edge takes the place of this one.
    pub(crate) event: Option<usize>,
}

impl NotePlace {
    /// The place of an event that comes after these.
    pub(crate) fn after(
        others: &[Self],
        sample: u64,
        edge: Option<usize>,
        (event, note): (usize, &NoteEvent),
    ) -> Self {
        let is_same = |other: &&Self| (other.sample, other.edge) == (sample, edge);
        let last = others.last().filter(is_same);
        let is_end = matches!(note.action, NoteAction::AllEnd);
        Self {
            sample,
            is_after_ends: !is_end || last.is_some_and(|last| last.is_after_ends),
            edge,
            event: Some(event),
        }
    }
}

#[derive(Debug)]
pub(crate) struct SentNote {
    /// The node to which it was sent.
    pub(crate) node: Slot,
    /// How many were sent before it.
    pub(crate) order: u64,
    pub(crate) event: NoteEvent,
}

/// How much one node can have to do with notes in one control step.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct HandSize {
    /// Notes that are sent.
    pub(crate) sent: usize,
    /// Notes that come through the edges of one node.
    pub(crate) heard: usize,
}

impl HandSize {
    pub(crate) fn max(self, other: Self) -> Self {
        Self {
            sent: self.sent.max(other.sent),
            heard: self.heard.max(other.heard),
        }
    }
}

impl<S> Hands<S> {
    /// Gives a node something about notes, which it hears as much later as it hears the music.
    pub(crate) fn send(&mut self, node: Slot, event: &NoteEvent) {
        self.sent.push(SentNote {
            node,
            order: self.count,
            event: *event,
        });
        self.count += 1;
    }

    /// Takes over what nobody has heard yet from others, which have less room.
    pub(crate) fn take_over(&mut self, other: &mut Self) {
        self.sent.append(&mut other.sent);
        self.count = other.count;
    }
}

impl<S: Sample> Hands<S> {
    /// With any transport.
    pub(crate) fn new(size: HandSize, session: &Session, transport: Transport) -> Self {
        Self {
            sent: Vec::with_capacity(size.sent),
            count: 0,
            notes: Vec::with_capacity(size.sent + size.heard),
            order: Vec::with_capacity(size.sent + size.heard),
            gains: vec![S::ZERO; session.step().samples()],
            transports: TransportBuffer::new(session.step(), transport),
            at_start: transport,
            lag: None,
        }
    }
}

/// The name under which the gain of an edge is described.
pub(crate) const GAIN: &str = "gain";

/// The gain of an edge as a parameter, whose range is what every type of sample can hold.
pub(crate) fn describe_gain(unit: Unit) -> Descriptions {
    let most = f64::from(f32::MAX);
    let gain = Description::number_in(
        unit,
        parameter::Name(GAIN),
        "How much of what the edge carries arrives.",
        -most..=most,
        0.0,
    );
    let gain = gain.expect("0 is in the range");
    Descriptions::settings([gain]).expect("it is the only one")
}

/// Finds memory for sound that nobody needs any more.
pub(crate) struct Pool<'a, S> {
    session: &'a Session,
    pub(crate) buffers: Vec<AudioBuffer<S>>,
    /// The number of channels of each.
    channels: Vec<usize>,
    /// By their number of channels.
    free: BTreeMap<usize, Vec<usize>>,
    /// For inputs that hear nothing, by their number of channels.
    silence: BTreeMap<usize, Arc<AudioBuffer<S>>>,
    /// What the nodes of a loop use, until all of them have done the whole control step.
    in_loop: Option<Vec<usize>>,
}

impl<'a, S: Sample> Pool<'a, S> {
    pub(crate) const fn new(session: &'a Session) -> Self {
        Self {
            session,
            buffers: Vec::new(),
            channels: Vec::new(),
            free: BTreeMap::new(),
            silence: BTreeMap::new(),
            in_loop: None,
        }
    }

    fn take(&mut self, layout: &Layout) -> usize {
        let channels = layout.channels().len();
        let free = self.free.get_mut(&channels).and_then(Vec::pop);
        free.unwrap_or_else(|| {
            self.buffers.push(buffer(channels, self.session));
            self.channels.push(channels);
            self.buffers.len() - 1
        })
    }

    fn silence(&mut self, layout: &Layout) -> Arc<AudioBuffer<S>> {
        let channels = layout.channels().len();
        let silence = self.silence.entry(channels);
        Arc::clone(silence.or_insert_with(|| Arc::new(buffer(channels, self.session))))
    }

    fn release(&mut self, buffer: usize) {
        if let Some(in_loop) = &mut self.in_loop {
            in_loop.push(buffer);
            return;
        }
        let count = self.channels[buffer];
        self.free.entry(count).or_default().push(buffer);
    }

    /// Lets another plan use all that is there.
    fn release_all(&mut self) {
        self.free.clear();
        for buffer in (0..self.buffers.len()).rev() {
            self.release(buffer);
        }
    }
}

/// The sound of an output, for as long as somebody still reads it.
struct Sound {
    buffer: usize,
    /// How many edges have still to read it.
    readers: usize,
}

impl Plan {
    /// Finds buffers for nodes that run in this order.
    pub(crate) fn new<S: Sample>(
        parts: &BySlot<Arc<Part>>,
        order: &[Arranged<Slot>],
        pool: &mut Pool<'_, S>,
    ) -> Self {
        pool.release_all();
        let mut outputs = BySlot::<Vec<Sound>>::default();
        for own in order {
            own.each(&mut |&slot| {
                let sounds = parts[slot].audio_outputs().map(|_| Sound {
                    buffer: 0,
                    readers: 0,
                });
                outputs.insert(slot, sounds.collect());
            });
        }
        for own in order {
            own.each(&mut |&slot| {
                for Output { node, place } in parts[slot].sound().map(|way| way.from) {
                    if let Some(outputs) = outputs.get_mut(node) {
                        outputs[place].readers += 1;
                    }
                }
            });
        }
        let mut plan = Self::default();
        for own in order {
            plan.add(own, parts, &mut outputs, pool);
        }
        // What replaces a sink is written after it, whatever places they are in.
        plan.sinks.sort_by_key(|slot| parts[*slot].serial);
        plan.find_readers(parts);
        // An edge delays what arrives early for a node, which hears the music later by at least as much.
        debug_assert!(parts.iter().all(|(_, part)| {
            let mut ways = part.links.iter().flat_map(|link| &link.layers);
            ways.all(|layer| {
                let way = layer.way.as_ref();
                way.is_none_or(|way| way.delay.max(way.lag) <= plan.lag)
            })
        }));
        let way = plan.lag.div_ceil(pool.session.step().samples() as u64);
        plan.awake = Awake::new(plan.turns.len(), way);
        plan
    }

    /// Finds for each node who hears it.
    fn find_readers(&mut self, parts: &BySlot<Arc<Part>>) {
        self.turn_of = turn_places(&self.turns).collect();
        let edges = parts.edges();
        let mut edges: Vec<_> = edges
            .filter_map(|(from, to)| Some((from, *self.turn_of.get(to)?)))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        for planned in &mut self.turns {
            let Planned::Turn(turn) = planned else {
                continue;
            };
            turn.readers = [
                edges.partition_point(|(from, _)| *from < turn.node),
                edges.partition_point(|(from, _)| *from <= turn.node),
            ];
        }
        self.readers = edges.into_iter().map(|(_, to)| to).collect();
    }

    /// Lets a node take its turns until what sets out to it now has arrived, if it is there.
    fn wake(&mut self, slot: Slot) {
        if let Some(place) = self.turn_of.get(slot) {
            self.awake.wake(*place);
        }
    }

    /// Lets a node take its turns up to the control step with this number, if it is there.
    pub(crate) fn hold(&mut self, slot: Slot, number: u64) {
        if let Some(place) = self.turn_of.get(slot) {
            self.awake.hold(*place, number);
        }
    }

    /// Lets all that hear a node take their turns from now on, as it begins to give something. Once it stops,
    /// they do so until all of that has arrived.
    ///
    /// The node itself does so too. Its outputs stay as they are until it empties them, and so does all that
    /// is kept of them for so many control steps.
    #[inline(never)]
    pub(crate) fn count_giver(&mut self, turn: &Turn, place: usize, gives: bool, steps: u64) {
        let [first, end] = turn.readers;
        for &reader in &self.readers[first..end] {
            if gives {
                self.awake.begin(reader);
            } else {
                self.awake.stop(reader, None);
            }
        }
        if gives {
            self.awake.begin(place);
        } else {
            self.awake.stop(place, Some(steps));
        }
    }

    /// Lets all nodes take their turns.
    pub(crate) fn wake_all(&mut self) {
        let mut place = 0;
        while let Some(planned) = self.turns.get(place) {
            self.awake.wake(place);
            place += planned.count();
        }
    }

    /// Lets those take their turns that would do so in the plan before this one, for as long. Who gives
    /// something is counted anew with the next turns.
    pub(crate) fn go_on_from<S: Sample>(&mut self, before: &Self, pasts: &Places<NodePast<S>>) {
        self.awake.begin_step(before.awake.now());
        let mut next = 0;
        while let Some(places) = before.next_turn(next) {
            next = places.end;
            let until = before.awake.until(places.start);
            for at in places {
                if let Planned::Turn(turn) = &before.turns[at] {
                    let mut until = until;
                    if before.awake.gives(at) {
                        // It has to say in the next step whether it goes on.
                        let steps = pasts[turn.node].steps().max(1);
                        until = until.max((before.awake.now() + steps).saturating_sub(1));
                    }
                    self.hold(turn.node, until);
                }
            }
        }
    }

    /// The place of the next turn to take from this one on, with those of all that is on its loop.
    #[inline]
    pub(crate) fn next_turn(&self, from: usize) -> Option<Range<usize>> {
        let place = self.awake.next(from)?;
        Some(place..place + self.turns[place].count())
    }

    /// All nodes, each before those that hear it.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = &Turn> {
        self.turns.iter().filter_map(|planned| match planned {
            Planned::Turn(turn) => Some(turn),
            Planned::Loop { .. } => None,
        })
    }

    fn add<S: Sample>(
        &mut self,
        next: &Arranged<Slot>,
        parts: &BySlot<Arc<Part>>,
        outputs: &mut BySlot<Vec<Sound>>,
        pool: &mut Pool<'_, S>,
    ) {
        let (stretch, turns) = match next {
            Arranged::Node(slot) => return self.add_node(*slot, &parts[*slot], outputs, pool),
            Arranged::Loop { stretch, turns } => (*stretch, turns),
        };
        // What one of them has written in a stretch is still there when another one has its next turn.
        let is_outermost = pool.in_loop.is_none();
        pool.in_loop.get_or_insert_default();
        let place = self.turns.len();
        let planned = |count| Planned::Loop {
            count,
            stretch: usize::try_from(stretch).unwrap_or(usize::MAX),
        };
        self.turns.push(planned(0));
        for own in turns {
            self.add(own, parts, outputs, pool);
        }
        self.turns[place] = planned(self.turns.len() - place - 1);
        if is_outermost {
            let used = pool.in_loop.take();
            used.into_iter()
                .flatten()
                .for_each(|buffer| pool.release(buffer));
        }
    }

    fn add_node<S: Sample>(
        &mut self,
        slot: Slot,
        part: &Part,
        outputs: &mut BySlot<Vec<Sound>>,
        pool: &mut Pool<'_, S>,
    ) {
        let lags = part.lags.iter().map(|lag| lag.samples);
        self.lag = lags.fold(self.lag, u64::max);
        self.turns.push(Planned::Turn(Turn {
            node: slot,
            buffers: self.buffers.len(),
            readers: [0; 2],
        }));
        match part.kind {
            PartKind::Source => self.sources.push(slot),
            PartKind::Sink => self.sinks.push(slot),
            PartKind::Giver | PartKind::Storer | PartKind::Node => {}
        }
        let own = self.buffers.len();
        self.buffers
            .extend(part.sound_layers().map(|layout| pool.take(layout)));
        let mut over = own..self.buffers.len();
        if part.kind == PartKind::Sink {
            // The application takes its sound after the whole step.
            over = 0..0;
        }
        let mut unread = Vec::new();
        for (layout, place) in part.audio_outputs().zip(0..) {
            let buffer = pool.take(layout);
            self.buffers.push(buffer);
            let output = &mut outputs.get_mut(slot).expect("it was added")[place];
            output.buffer = buffer;
            if output.readers == 0 {
                unread.push(buffer);
            }
        }
        for own in over {
            pool.release(self.buffers[own]);
        }
        for buffer in unread {
            pool.release(buffer);
        }
        for way in part.sound() {
            let Some(outputs) = outputs.get_mut(way.from.node) else {
                continue;
            };
            let output = &mut outputs[way.from.place];
            output.readers -= 1;
            if output.readers == 0 {
                pool.release(output.buffer);
            }
        }
    }
}

/// Lets each end that an edit [brings forward](Coming::brings_forward) stay where the one before it is, if that
/// comes first. That one is the entry before it, as edges to one place are next to each other, the oldest first.
///
/// If that one is over, it is not there any more, and the entry before this one belongs to another place. Copying its
/// [`Coming`] does no harm: the end is the oldest entry of its own place then, with silence under it, so it makes no
/// difference when it begins.
fn settle_ends<'a>(
    entries: impl Iterator<Item = &'a mut Option<Coming>>,
    first: impl Fn(Option<Coming>) -> u64,
) {
    let mut before = None;
    for own in entries {
        if own.is_some_and(|own| own.brings_forward) && first(before) <= first(*own) {
            *own = before;
        }
        before = *own;
    }
}

impl<S: Sample> Wiring<S> {
    /// The first sample at which something reaches the inputs for sound of a new node. `None` if nothing
    /// leads there.
    pub(crate) fn first_sound(&self, fades: &Fades<S>) -> Option<u64> {
        let edges = self.inputs.audio.iter().flat_map(|input| &input.edges);
        let ways = edges.filter(|edge| edge.way.is_some());
        ways.map(|edge| fades.first(edge.arrival.coming)).min()
    }

    /// What the audio side needs of the links of a node.
    pub(crate) fn new(part: &Part, pool: &mut Pool<'_, S>) -> Self {
        let mut wiring = Self {
            leaves: part.leaves.map(|edit| (edit, part.lag)),
            is_unchanging: part.leaves.is_none() && !part.is_fading(),
            ..Self::default()
        };
        if part.lags.iter().any(|lag| lag.samples > 0) {
            let lags = part.lags.iter().map(|lag| LagStage {
                samples: lag.samples,
                arrival: Arrival::new(lag.coming),
            });
            wiring.lags.extend(lags);
        }
        wiring.settled = match &wiring.lags[..] {
            _ if wiring.leaves.is_some() => None,
            [] => Some(0),
            [only] if only.arrival.coming.is_none() => Some(only.samples),
            _ => None,
        };
        for layout in part.audio_inputs() {
            wiring.inputs.audio.push(AudioIn {
                silence: pool.silence(layout),
                edges: Vec::new(),
                is_fading: false,
            });
        }
        for input in part.description.inputs() {
            if let Signal::Cv(_) = input.signal {
                wiring.inputs.cv.push(Vec::new());
            }
        }
        for link in &part.links {
            for layer in &link.layers {
                wiring.add(part, link.place, layer);
            }
        }
        let is_led = |edges: &Vec<_>| !edges.is_empty();
        wiring.has_cv = !wiring.steered.is_empty() || wiring.inputs.cv.iter().any(is_led);
        wiring
    }

    /// The parameters that the node computes itself, of all that it has.
    pub(crate) fn steers(&self, parameters: Slots) -> impl Iterator<Item = Slot> {
        let behind = (!self.lags.is_empty()).then(|| parameters.iter());
        let steered = self.steered.iter().map(|steered| steered.parameter);
        behind.into_iter().flatten().chain(steered)
    }

    /// All that brings CV, to inputs and to parameters.
    pub(crate) fn cv(&self) -> impl Iterator<Item = &Lead> {
        let steered = self.steered.iter().filter_map(|edge| edge.way.as_ref());
        let inputs = self.inputs.cv.iter().flatten();
        let inputs = inputs.filter_map(|edge| edge.way.as_ref());
        steered.map(|way| &way.lead).chain(inputs)
    }

    /// Finds out what has always been there for the node, of all that came [after
    /// it](Entrance::WithReader). Whether an edit applies at the same moment as one before it is only
    /// known when it does.
    pub(crate) fn settle_entrances(
        &mut self,
        applies_with: impl Fn(EditNumber, EditNumber) -> bool,
    ) {
        let was_there = |coming: &mut Option<Coming>| {
            let Some(coming) = coming else { return false };
            let Entrance::WithReader(reader) = coming.entrance else {
                return false;
            };
            let was_there = applies_with(coming.fade.edit, reader);
            coming.entrance = if was_there {
                Entrance::WasThere
            } else {
                Entrance::Fades
            };
            was_there
        };
        for edge in &mut self.steered {
            was_there(&mut edge.arrival.coming);
        }
        for edge in self.inputs.cv.iter_mut().flatten() {
            was_there(&mut edge.arrival.coming);
        }
        // The node has never heard the music by those before it.
        let mut lags = self.lags.iter_mut();
        if let Some(first) = lags.rposition(|lag| was_there(&mut lag.arrival.coming)) {
            self.lags.drain(..first);
            // Without latency it hears the music as it is, from its first step on.
            if self.lags[0].samples == 0 {
                self.lags[0].arrival.coming = None;
            }
        }
    }

    /// Lets what an edit has taken away end at the earlier one of two samples, if another one has lowered the lag
    /// of the node since then. `first` says when something begins. Notes have no shares, so there the first end
    /// counts in any case.
    pub(crate) fn settle_ends(&mut self, first: impl Fn(Option<Coming>) -> u64) {
        let steered = self.steered.iter_mut();
        settle_ends(steered.map(|edge| &mut edge.arrival.coming), &first);
        for edges in &mut self.inputs.cv {
            let edges = edges.iter_mut();
            settle_ends(edges.map(|edge| &mut edge.arrival.coming), &first);
        }
        for input in &mut self.inputs.audio {
            let edges = input.edges.iter_mut();
            settle_ends(edges.map(|edge| &mut edge.arrival.coming), &first);
        }
    }

    /// Goes on where another wiring of the same node was, with what it knows of the beginning of each
    /// sound and of the notes on their way.
    pub(crate) fn go_on_from(&mut self, before: &Self) {
        let known = |edge: &&NoteEdge| edge.heard_until.is_some();
        for known in before.inputs.notes.iter().filter(known) {
            let own = &mut self.inputs.notes;
            if let Some(own) = own.iter_mut().find(|own| own.is_same(known)) {
                own.heard_until = known.heard_until;
            }
        }
        let inputs = self.inputs.audio.iter_mut().zip(&before.inputs.audio);
        for (own, before) in inputs.filter(|(own, _)| own.is_fading) {
            for edge in &mut own.edges {
                let is_same = |before: &&AudioEdge| {
                    before.number == edge.number && before.arrival.coming == edge.arrival.coming
                };
                if let Some(same) = before.edges.iter().find(is_same) {
                    (edge.onset, edge.whole_from) = (same.onset, same.whole_from);
                }
            }
        }
    }

    fn add(&mut self, part: &Part, place: LinkPlace, layer: &Layer) {
        let (way, coming) = (layer.way.as_ref(), layer.coming);
        let arrival = Arrival::new(coming);
        match place {
            LinkPlace::Audio { input, number } => {
                let to = part.audio_inputs().nth(input);
                let to = to.expect("the link leads to one");
                let input = &mut self.inputs.audio[input];
                let way = way.map(|way| {
                    let conversion = Conversion::new(way.layout(), to);
                    let conversion = conversion.expect("its sound fits into the input");
                    AudioWay {
                        lead: Lead::new(way),
                        may_share: conversion.is_unchanged() && part.kind != PartKind::Sink,
                        conversion,
                    }
                });
                input.is_fading |= coming.is_some();
                input.edges.push(AudioEdge {
                    number,
                    way,
                    arrival,
                    onset: None,
                    whole_from: None,
                    heard: None,
                });
            }
            LinkPlace::Cv { input, number } => self.inputs.cv[input].push(CvEdge {
                number,
                unit: part.unit_of(input),
                way: way.map(Lead::new),
                arrival,
                heard: None,
            }),
            LinkPlace::Notes { input, number } => {
                let input = u16::try_from(input).unwrap_or(u16::MAX);
                self.inputs.notes.push(NoteEdge {
                    way: way.map(Lead::new),
                    edge: layer.edge,
                    origin: NoteOrigin::Input { input, number },
                    coming,
                    heard_until: None,
                });
            }
            LinkPlace::Parameter(parameter) => self.steered.push(Steered {
                parameter: part.parameters.at(parameter),
                way: way.map(|way| CvWay {
                    lead: Lead::new(way),
                    action: way.action,
                }),
                arrival,
            }),
        }
    }
}

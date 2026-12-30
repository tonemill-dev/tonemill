//! Which nodes take their turns.
//!
//! A node with nothing to do is left out, and costs nothing. Everything that gives it something to do wakes
//! it:
//!
//! - Another node that gives sound, notes, or CV that moves wakes all that hear it. They come after it, so
//!   they hear it in the same control step, or as many later as it is on its way. (`Running::end_turn` and
//!   `Outputs::give`)
//! - The half of a loop delay that stores sound wakes the other half until that has given all of it.
//!   (`Running::end_turn`)
//! - Whatever else reaches a node from outside its turn changes something in it, and there is no way to
//!   that but [`Nodes::reach`], which wakes it. So it is with notes that were sent, with values and gains
//!   that move, with what it takes over from the node before it, and with what an edit brings.
//! - Where the music goes on in another way, all nodes wake. ([`Plan::wake_all`])
//!
//! Some have something to do without any of this, such as one that still sounds. They stay awake.
//! (`Running::is_busy`)
//!
//! What a node gives is kept for those that hear it later, in a place for each of the last control steps. While
//! it is left out nothing is kept, and what lies in those places counts as what it gave. So it stays awake until
//! it has kept silence in all of them. (`Running::end_turn`, and for new memory and new nodes where an edit
//! brings them)

#[cfg(test)]
mod tests;

use std::ops::Index;

use super::{Places, Plan, Role, Running, Segment, Slot};
use crate::Sample;
use crate::crossing::Heir;

/// The turns of a plan that are taken in a control step, by their places.
#[derive(Debug, Default)]
pub(crate) struct Awake {
    /// A bit for each place. Those of a loop take their turns together, and only its first place counts.
    words: Vec<u64>,
    /// For each place the last control step in which it takes its turn, unless something wakes it again.
    until: Vec<u64>,
    /// The number of the present control step.
    now: u64,
    /// For how many control steps something can be on its way from one node to the next.
    way: u64,
}

impl Awake {
    /// None of so many.
    pub(crate) fn new(count: usize, way: u64) -> Self {
        Self {
            words: vec![0; count.div_ceil(64)],
            until: vec![0; count],
            now: 0,
            way,
        }
    }

    pub(crate) fn begin_step(&mut self, number: u64) {
        self.now = number;
    }

    /// The first turn to take from this place on.
    #[inline]
    pub(crate) fn next(&self, from: usize) -> Option<usize> {
        let mut at = from / 64;
        let mut word = *self.words.get(at)? >> (from % 64);
        // Mostly it is this one, and a processor that guesses so goes on with it at once.
        if word & 1 == 1 {
            return Some(from);
        }
        word <<= from % 64;
        while word == 0 {
            at += 1;
            word = *self.words.get(at)?;
        }
        Some(at * 64 + word.trailing_zeros() as usize)
    }

    /// Lets a node take its turns until what sets out to it now has arrived.
    #[inline]
    pub(crate) fn wake(&mut self, place: usize) {
        self.hold(place, self.now + self.way);
    }

    /// Lets a node take its turns up to the control step with this number, unless that is over.
    #[inline]
    pub(crate) fn hold(&mut self, place: usize, number: u64) {
        if number >= self.now {
            self.words[place / 64] |= 1 << (place % 64);
            self.until[place] = self.until[place].max(number);
        }
    }

    /// Leaves a node out that has taken its turn, if that was the last one.
    #[inline]
    pub(crate) fn rest(&mut self, place: usize) {
        if self.until[place] <= self.now {
            self.words[place / 64] &= !(1 << (place % 64));
        }
    }

    pub(crate) fn now(&self) -> u64 {
        self.now
    }

    /// Up to which control step a node takes its turns.
    pub(crate) fn until(&self, place: usize) -> u64 {
        self.until[place]
    }
}

/// All nodes in their places. Everybody can look at them, but whoever changes something in one wakes it.
pub(crate) struct Nodes<S> {
    places: Places<Running<S>>,
}

impl<S> Index<Slot> for Nodes<S> {
    type Output = Running<S>;

    #[inline]
    fn index(&self, slot: Slot) -> &Running<S> {
        &self.places[slot]
    }
}

impl<S: Sample> Nodes<S> {
    pub(crate) fn new() -> Self {
        Self {
            places: Places::new(),
        }
    }

    /// A node to change something in it. It takes its turn from here on, if the plan has it.
    pub(crate) fn reach(&mut self, plan: &mut Plan, slot: Slot) -> &mut Running<S> {
        plan.wake(slot);
        &mut self.places[slot]
    }

    /// A node that takes its turn, or that gets its sound from the application, for which it is always
    /// awake.
    #[inline]
    pub(crate) fn in_turn(&mut self, slot: Slot) -> &mut Running<S> {
        &mut self.places[slot]
    }

    /// Takes in more places. Allocates nothing.
    pub(crate) fn grow(&mut self, segments: &mut Vec<Segment<Running<S>>>) {
        self.places.grow(segments);
    }

    /// Puts other nodes in some places, and keeps those that were there instead. No plan names the new
    /// ones yet.
    pub(crate) fn exchange(&mut self, others: &mut [(Slot, Running<S>)]) {
        self.places.exchange(others);
    }

    /// Lets a new node go on from the one in whose place it comes, before it computes the control step with
    /// this number.
    pub(crate) fn hand_over(&mut self, plan: &mut Plan, heir: &Heir, number: u64) {
        let new = self.reach(plan, heir.new);
        let mut role = std::mem::replace(&mut new.role, Role::Vacant);
        // What it has taken over can fall also while nothing reaches it.
        new.rests = false;
        // It can have worked something out from what it had before.
        new.stirred = number;
        if let (Role::Node(new), Role::Node(old)) = (&mut role, &self.places[heir.old].role) {
            // Not that of the box.
            new.go_on_from_any((**old).as_any());
        }
        self.places[heir.new].role = role;
    }
}

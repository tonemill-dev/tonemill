//! Which nodes take their turns.
//!
//! A node with nothing to do is left out, and costs nothing. Everything that gives it something to do wakes
//! it:
//!
//! - Another node that begins to give sound, notes, or CV that moves wakes all that hear it. They come after
//!   it, so they hear it in the same control step. They count who gives something, and stay awake until the
//!   last one has stopped and nothing is on its way any more. (`Running::end_turn`, `Plan::count_giver` and
//!   `Outputs::give`)
//! - The half of a loop delay that stores sound wakes the other half until that has given all of it.
//!   (`Running::end_turn`)
//! - Whatever else changes something in a node from outside its turn does so through [`Nodes::reach`], which
//!   wakes it. So it is with notes that were sent, with what it takes over from the node before it, and with what
//!   an edit brings. [`Nodes::in_turn`] wakes nobody, and is only for a node that is awake.
//! - Where the music goes on in another way, all nodes wake. ([`Plan::wake_all`])
//!
//! Values, gains and what loop delays hold lie outside the nodes. Whoever changes something in one of these places
//! has to wake the node that reads it, and only the tests notice if it does not:
//!
//! - `Schedule::rewire` says which node each gain of CV belongs to, and `LiveValues::stir` wakes the owner of each
//!   value and gain that moves.
//! - `Running::end_turn` holds the giving half of a loop delay awake until all that was stored has been given.
//!
//! Some have something to do without any of this, such as one that still sounds, or one with a time or a rate that
//! the tempo holds at the end of its range. They stay awake. (`Running::is_busy`)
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
    places: Vec<Place>,
    /// The number of the present control step.
    now: u64,
    /// For how many control steps something can be on its way from one node to the next.
    way: u64,
}

/// What keeps one of these places awake.
#[derive(Debug, Default, Clone)]
struct Place {
    /// The last control step in which it takes its turn, unless something wakes it again.
    until: u64,
    /// How many give something at present that it hears, and one more while it gives something itself. It
    /// takes its turns for as long as there is one.
    givers: u32,
    /// Whether the node of this turn gave something when it took it last. On a loop, each has its own.
    gives: bool,
}

impl Awake {
    /// None of so many.
    pub(crate) fn new(count: usize, way: u64) -> Self {
        Self {
            words: vec![0; count.div_ceil(64)],
            places: vec![Place::default(); count],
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
            let own = &mut self.places[place];
            own.until = own.until.max(number);
        }
    }

    /// Whether a node begins to give something, or stops, with the turn at this place.
    #[inline]
    pub(crate) fn turns_to(&mut self, turn: usize, gives: bool) -> bool {
        std::mem::replace(&mut self.places[turn].gives, gives) != gives
    }

    /// Lets a node take its turns until this one more that gives something stops.
    pub(crate) fn begin(&mut self, place: usize) {
        self.words[place / 64] |= 1 << (place % 64);
        self.places[place].givers += 1;
    }

    /// One of those has stopped, and gave something for the last time in the control step before this one. It
    /// can be on its way for so many steps, or for as long as from any node to the next.
    pub(crate) fn stop(&mut self, place: usize, way: Option<u64>) {
        self.places[place].givers -= 1;
        self.hold(place, self.last_given(way));
    }

    fn last_given(&self, way: Option<u64>) -> u64 {
        (self.now + way.unwrap_or(self.way)).saturating_sub(1)
    }

    /// Leaves a node out that has taken its turn, if that was the last one.
    #[inline]
    pub(crate) fn rest(&mut self, place: usize) {
        let own = &self.places[place];
        if own.givers == 0 && own.until <= self.now {
            self.words[place / 64] &= !(1 << (place % 64));
        }
    }

    pub(crate) fn now(&self) -> u64 {
        self.now
    }

    /// Up to which control step a node takes its turns if nobody has given anything since the last one.
    pub(crate) fn until(&self, place: usize) -> u64 {
        let own = &self.places[place];
        let given = if own.givers > 0 {
            self.last_given(None)
        } else {
            0
        };
        own.until.max(given)
    }

    /// Whether the node of this turn gave something when it took it last.
    pub(crate) fn gives(&self, turn: usize) -> bool {
        self.places[turn].gives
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

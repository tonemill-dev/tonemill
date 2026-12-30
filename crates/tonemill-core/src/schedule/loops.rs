//! Loops: how much later their nodes hear the music, how long each loop delay holds what it gets, and
//! in which order all of it is computed.
//!
//! A loop delay is taken as two nodes that belong together: one gives what was stored, and the other
//! one stores. What it stores comes out at its time, which is fixed when it is stored. So a loop can be
//! computed in stretches as long as anything is held at least.

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::successors;

use super::{clusters, order};

/// Both halves of a loop delay, by their places in a list of nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Halves {
    /// The half that gives what was stored.
    pub(crate) giver: usize,
    /// The half that stores.
    pub(crate) storer: usize,
    /// How many samples it lasts by its setting.
    pub(crate) length: u64,
    /// For how many samples it has to hold everything at least: one, or a control step for CV.
    pub(crate) least: u64,
}

/// What there is of a loop delay in a graph.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Holding {
    /// For how many samples it holds everything.
    pub(crate) samples: u64,
    /// Whether anything that it gives leads back to it.
    pub(crate) is_on_loop: bool,
    /// Whether that is so on a loop which is [computed](arrange) in stretches shorter than a control step.
    pub(crate) is_in_stretches: bool,
    /// By how many samples it lasts longer than its setting says, as the profile demands it.
    pub(crate) by_profile: u64,
    /// The same as the loop delays of a loop together are too short for the latency in it, if they are.
    pub(crate) by_latency: Option<TooShort>,
}

/// What makes the loop delays of a loop too short together. If there are several such loops, it is the
/// one that needs the most.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TooShort {
    /// By how many samples.
    pub(crate) by: u64,
    /// How many samples the loop has to last at least.
    pub(crate) shortest: u64,
    /// The first of the nodes with the most latency on it.
    pub(crate) slowest: usize,
}

impl TooShort {
    /// The same of a loop with these nodes, whose loop delays have to hold everything for so many samples
    /// together.
    fn new(by: u64, nodes: &[usize], latencies: &[u64], least: u64) -> Self {
        let latency = nodes.iter().map(|node| latencies[*node]);
        let slowest = nodes.iter().copied();
        let slowest = slowest.max_by_key(|node| (latencies[*node], Reverse(*node)));
        Self {
            by,
            shortest: latency.fold(least, u64::saturating_add),
            slowest: slowest.expect("a loop has nodes"),
        }
    }
}

/// How the nodes of a graph follow each other.
#[derive(Debug)]
pub(crate) struct LinedUp {
    /// By how many samples each node hears the music [later](super::lags).
    pub(crate) lags: Vec<u64>,
    /// For each loop delay.
    pub(crate) holdings: Vec<Holding>,
    /// All nodes, each one after all that it hears, except through loop delays.
    pub(crate) order: Vec<usize>,
}

/// What the loops of a graph depend on, besides its nodes and edges.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoopRules<'a> {
    /// The shortest loop delay that the profile allows on a loop.
    pub(crate) shortest: u64,
    /// Samples in a control step.
    pub(crate) step: u64,
    /// Which nodes have to be computed in whole control steps.
    pub(crate) whole_steps: &'a [bool],
}

/// From one node to another, which hears the music later than the first one by at least so much.
#[derive(Debug, Clone, Copy)]
struct Way {
    from: usize,
    to: usize,
    later: i64,
}

/// Lines up the nodes of a graph with loop delays, and finds out for how long each of these holds what it
/// gets.
///
/// What a loop delay on a loop gives is lined up with the latest sound that enters the loop from
/// outside. So what goes around has always passed the latency in the loop once more when it comes back
/// to a loop delay. That is taken off what this one holds, and the loop lasts as long as its loop delays
/// say. One that is too short for that gives everything as much too late, which is taken off the next
/// one. Only if all of them on a loop are too short together, the last one in the list gets longer.
///
/// All of this follows from the graph alone, and not from how it came to be.
///
/// The edges must form no loops without a loop delay.
pub(crate) fn line_up(
    latencies: &[u64],
    edges: &[(usize, usize)],
    loop_delays: &[Halves],
    ends: impl Iterator<Item = usize> + Clone,
    rules: &LoopRules<'_>,
) -> LinedUp {
    let count = latencies.len();
    let through = loop_delays.iter().map(|delay| (delay.storer, delay.giver));
    let all: Vec<_> = edges.iter().copied().chain(through).collect();
    let loops = clusters(count, &all);
    let holds_steps = hold_steps(count, edges, loop_delays, &loops, rules);

    let entrance = |own: usize| count + own;
    let mut ways = ways_forward(latencies, edges, &loops, entrance);
    let mut closed = Vec::new();
    let mut lengths = Vec::with_capacity(loop_delays.len());
    let mut holdings = Vec::with_capacity(loop_delays.len());
    for (place, delay) in loop_delays.iter().enumerate() {
        let (from, to) = (delay.storer, delay.giver);
        let is_on_loop = is_around(&loops, delay);
        if !is_on_loop {
            ways.push(Way { from, to, later: 0 });
            lengths.push(delay.length);
            holdings.push(Holding::default());
            continue;
        }
        let own = loops[to].unwrap_or(to);
        ways.push(Way {
            from: entrance(own),
            to,
            later: 0,
        });
        let least = if holds_steps[place] {
            rules.step
        } else {
            delay.least
        };
        closed.push((place, least));
        lengths.push(delay.length.max(rules.shortest));
        holdings.push(Holding {
            is_on_loop,
            by_profile: rules.shortest.saturating_sub(delay.length),
            ..Holding::default()
        });
    }

    let pairs = ways.iter().map(|way| (way.from, way.to));
    let sorted = order(2 * count, pairs).expect("each loop has a loop delay");
    let places = places_in(&sorted, 2 * count);
    ways.sort_by_key(|way| places[way.from]);
    let back = |lengths: &[u64], closed: &[(usize, u64)]| -> Vec<Way> {
        let ways = closed.iter().map(|&(place, least)| Way {
            from: loop_delays[place].storer,
            to: loop_delays[place].giver,
            later: later(least) - later(lengths[place]),
        });
        ways.collect()
    };
    let everywhere = || {
        (0..2 * count)
            .map(|place| Some(Reached::start(place)))
            .collect()
    };
    let found = furthest(everywhere(), &ways, &back(&lengths, &closed));
    let found = found.unwrap_or_else(|| {
        // One after the other gets as long as the loops need that lead only through it and those before.
        for (number, &(place, least)) in closed.iter().enumerate() {
            let delay = &loop_delays[place];
            let mut from_here = vec![None; 2 * count];
            from_here[delay.giver] = Some(Reached::start(delay.giver));
            let around = furthest(from_here, &ways, &back(&lengths, &closed[..number]));
            let around = around.expect("the loops of these are long enough");
            let latency = around[delay.storer].map_or(0, |storer| storer.later);
            let needed = u64::try_from(latency).unwrap_or(0).saturating_add(least);
            let missing = needed.saturating_sub(lengths[place]);
            if missing == 0 {
                continue;
            }
            lengths[place] += missing;
            let nodes: Vec<_> = way_to(delay.storer, &around).collect();
            let is_on_it = |place: usize| nodes.contains(&loop_delays[place].giver);
            let least = closed.iter().filter(|(place, _)| is_on_it(*place));
            let least = least.map(|(_, least)| *least).sum();
            holdings[place].by_latency = Some(TooShort::new(missing, &nodes, latencies, least));
        }
        furthest(everywhere(), &ways, &back(&lengths, &closed)).expect("all loops are long enough")
    });

    let lags = found[..count].iter();
    let lags = lags.map(|reached| u64::try_from(reached.map_or(0, |own| own.later)).unwrap_or(0));
    let mut lags: Vec<u64> = lags.collect();
    let last = ends.clone().map(|end| lags[end]).max().unwrap_or(0);
    ends.for_each(|end| lags[end] = last);
    let mut gives_to_loop = vec![false; count];
    for (delay, holding) in loop_delays.iter().zip(&holdings) {
        gives_to_loop[delay.giver] = holding.is_on_loop;
    }
    let order: Vec<_> = sorted.into_iter().filter(|node| *node < count).collect();
    wait_for_readers(&order, latencies, edges, &gives_to_loop, &mut lags);
    for ((delay, length), holding) in loop_delays.iter().zip(&lengths).zip(&mut holdings) {
        holding.samples = length
            .saturating_add(lags[delay.giver])
            .saturating_sub(lags[delay.storer]);
    }
    find_stretches(count, edges, loop_delays, &mut holdings, rules.step);
    LinedUp {
        lags,
        holdings,
        order,
    }
}

/// The place of each of so many nodes in an order.
fn places_in(order: &[usize], count: usize) -> Vec<usize> {
    let mut places = vec![0; count];
    for (place, &node) in order.iter().enumerate() {
        places[node] = place;
    }
    places
}

/// Which loop delays have to hold everything for a control step, so that no node that needs whole ones is
/// on a loop without such a loop delay: only those that are as long, and as few as possible. The
/// shortest ones are the first to go without that. `loops` are those through any loop delay.
fn hold_steps(
    count: usize,
    edges: &[(usize, usize)],
    loop_delays: &[Halves],
    loops: &[Option<usize>],
    rules: &LoopRules<'_>,
) -> Vec<bool> {
    let nodes = loops.iter().zip(rules.whole_steps);
    let with_such_nodes = nodes.filter_map(|(own, whole_steps)| own.filter(|_| *whole_steps));
    let with_such_nodes: BTreeSet<_> = with_such_nodes.collect();
    let is_long = |delay: &Halves| {
        let is_there = loops[delay.giver].is_some_and(|own| with_such_nodes.contains(&own));
        is_there && delay.length >= rules.step
    };
    let mut holds: Vec<_> = loop_delays.iter().map(is_long).collect();
    let mut places: Vec<_> = (0..loop_delays.len()).collect();
    places.sort_by_key(|place| loop_delays[*place].length);
    for place in places {
        // One for CV does it in any case.
        if !holds[place] || loop_delays[place].least >= rules.step {
            continue;
        }
        holds[place] = false;
        let others = loop_delays.iter().zip(&holds).filter(|(_, holds)| !**holds);
        let others = others.map(|(delay, _)| (delay.storer, delay.giver));
        let ways: Vec<_> = edges.iter().copied().chain(others).collect();
        let loops = clusters(count, &ways);
        let mut nodes = loops.iter().zip(rules.whole_steps);
        holds[place] = nodes.any(|(own, whole_steps)| own.is_some() && *whole_steps);
    }
    holds
}

/// Lets all to which nothing leads but loop delays on loops hear the music as late as those that hear
/// them allow. So none of these times depends on how long a loop delay lasts, and an edit that changes
/// this moves nothing that is held. The nodes are in the order in which they are computed.
fn wait_for_readers(
    nodes: &[usize],
    latencies: &[u64],
    edges: &[(usize, usize)],
    gives_to_loop: &[bool],
    lags: &mut [u64],
) {
    let places = places_in(nodes, lags.len());
    let mut edges = edges.to_vec();
    edges.sort_by_key(|(from, _)| places[*from]);
    let is_behind = gives_to_loop.iter().map(|gives| gives.then_some(true));
    let mut is_behind: Vec<_> = is_behind.collect();
    for &(from, to) in &edges {
        let is_all = is_behind[to].unwrap_or(true) && is_behind[from] == Some(true);
        is_behind[to] = Some(is_all);
    }
    let mut latest: Vec<Option<u64>> = vec![None; lags.len()];
    for &(from, to) in edges.iter().rev() {
        if is_behind[from] == Some(true) {
            let own = latest[to]
                .unwrap_or(lags[to])
                .saturating_sub(latencies[from]);
            latest[from] = Some(latest[from].map_or(own, |known| known.min(own)));
        }
    }
    for (lag, latest) in lags.iter_mut().zip(latest) {
        *lag = latest.unwrap_or(0).max(*lag);
    }
}

/// The ways that edges lead. Whatever enters a loop also leads to a place of its own, which leads to all
/// loop delays of that loop.
fn ways_forward(
    latencies: &[u64],
    edges: &[(usize, usize)],
    loops: &[Option<usize>],
    entrance: impl Fn(usize) -> usize,
) -> Vec<Way> {
    let ways = edges.iter().flat_map(|&(from, to)| {
        let entered = loops[to].filter(|own| loops[from] != Some(*own));
        let to = [Some(to), entered.map(&entrance)];
        to.into_iter().flatten().map(move |to| Way {
            from,
            to,
            later: later(latencies[from]),
        })
    });
    ways.collect()
}

fn later(samples: u64) -> i64 {
    i64::try_from(samples).unwrap_or(i64::MAX)
}

/// Finds out which loop delays are on a loop that is [computed](arrange) in stretches shorter than a
/// control step.
fn find_stretches(
    count: usize,
    edges: &[(usize, usize)],
    loop_delays: &[Halves],
    holdings: &mut [Holding],
    step: u64,
) {
    let is_short = |holding: &Holding| holding.is_on_loop && holding.samples < step;
    if !holdings.iter().any(is_short) {
        return;
    }
    let delays = loop_delays.iter().zip(&*holdings);
    let short = delays.filter(|(_, holding)| is_short(holding));
    let through = short.map(|(delay, _)| (delay.storer, delay.giver));
    let all: Vec<_> = edges.iter().copied().chain(through).collect();
    let loops = clusters(count, &all);
    for (delay, holding) in loop_delays.iter().zip(holdings) {
        holding.is_in_stretches = is_short(holding) && is_around(&loops, delay);
    }
}

/// Whether both halves of a loop delay are in the same one of these loops.
fn is_around(loops: &[Option<usize>], delay: &Halves) -> bool {
    loops[delay.giver].is_some() && loops[delay.giver] == loops[delay.storer]
}

/// The end of the longest way to a place.
#[derive(Debug, Clone, Copy)]
struct Reached {
    /// How much later the music is heard there than where the way starts.
    later: i64,
    /// The place before it on this way, or itself if the way starts here.
    from: usize,
}

impl Reached {
    const fn start(place: usize) -> Self {
        Self {
            later: 0,
            from: place,
        }
    }
}

/// The places on the longest way to one that was reached, from that one to the start.
fn way_to(place: usize, reached: &[Option<Reached>]) -> impl Iterator<Item = usize> {
    successors(Some(place), |place| {
        let from = reached[*place]?.from;
        (from != *place).then_some(from)
    })
}

/// The longest way to each place from any of those that are known, if one leads to it. `ways` are in
/// the order in which these places come, and `back` lead back from there. `None` if some place is behind
/// itself.
fn furthest(
    mut places: Vec<Option<Reached>>,
    ways: &[Way],
    back: &[Way],
) -> Option<Vec<Option<Reached>>> {
    // No longest way goes back twice at the same place.
    for _ in 0..back.len() + 2 {
        let mut is_same = true;
        for way in ways.iter().chain(back) {
            let Some(from) = places[way.from] else {
                continue;
            };
            let later = from.later.saturating_add(way.later);
            if places[way.to].is_none_or(|known| later > known.later) {
                let from = way.from;
                places[way.to] = Some(Reached { later, from });
                is_same = false;
            }
        }
        if is_same {
            return Some(places);
        }
    }
    None
}

/// Nodes in the order in which they are computed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Arranged<T> {
    Node(T),
    /// These take turns in stretches of so many samples, until all samples are done of what they are in.
    Loop {
        stretch: u64,
        turns: Vec<Self>,
    },
}

impl<T> Arranged<T> {
    /// Whether something is so for all nodes.
    pub(crate) fn all(&self, is_so: &impl Fn(&T) -> bool) -> bool {
        match self {
            Self::Node(node) => is_so(node),
            Self::Loop { turns, .. } => turns.iter().all(|own| own.all(is_so)),
        }
    }

    /// Does something with each node, in this order.
    pub(crate) fn each(&self, act: &mut impl FnMut(&T)) {
        match self {
            Self::Node(node) => act(node),
            Self::Loop { turns, .. } => turns.iter().for_each(|own| own.each(act)),
        }
    }

    /// The same with other names for the nodes.
    pub(crate) fn map<U>(self, name: &impl Fn(T) -> U) -> Arranged<U> {
        match self {
            Self::Node(node) => Arranged::Node(name(node)),
            Self::Loop { stretch, turns } => {
                let turns = turns.into_iter().map(|own| own.map(name)).collect();
                Arranged::Loop { stretch, turns }
            }
        }
    }
}

/// A loop delay that holds everything for less than a control step, between nodes under any names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ShortDelay<K> {
    /// The half that stores.
    pub(crate) storer: K,
    /// The half that gives what was stored.
    pub(crate) giver: K,
    /// For how many samples it holds everything.
    pub(crate) samples: u64,
}

impl<K> ShortDelay<K> {
    /// The same with other names for the nodes.
    pub(crate) fn map<L>(self, mut name: impl FnMut(K) -> L) -> ShortDelay<L> {
        ShortDelay {
            storer: name(self.storer),
            giver: name(self.giver),
            samples: self.samples,
        }
    }
}

/// Puts so many nodes in an [order](super::order) in which each one is computed after all that it hears.
///
/// Those that lead into each other through short loop delays take turns. Their stretches are as long as
/// the longest of these loop delays hold anything, so that what comes out in a stretch was stored before
/// it. What still leads into each other without these does the same in shorter stretches. So a node runs
/// in stretches only as short as the loops that it is part of.
///
/// # Errors
///
/// If there are loops without a loop delay, with the nodes of each one that was found.
pub(crate) fn arrange(
    count: usize,
    edges: &[(usize, usize)],
    short: &[ShortDelay<usize>],
) -> Result<Vec<Arranged<usize>>, Vec<Vec<usize>>> {
    let nodes: Vec<_> = (0..count).collect();
    arrange_these(&nodes, edges, short)
}

/// The same for nodes with these names, which edges and loop delays name by their places here.
fn arrange_these(
    nodes: &[usize],
    edges: &[(usize, usize)],
    short: &[ShortDelay<usize>],
) -> Result<Vec<Arranged<usize>>, Vec<Vec<usize>>> {
    let count = nodes.len();
    let names = |loops: Vec<Vec<usize>>| -> Vec<Vec<usize>> {
        let names = |nodes_of: Vec<usize>| nodes_of.into_iter().map(|node| nodes[node]).collect();
        loops.into_iter().map(names).collect()
    };
    if short.is_empty() {
        let order = order(count, edges.iter().copied()).map_err(names)?;
        let order = order.into_iter().map(|node| Arranged::Node(nodes[node]));
        return Ok(order.collect());
    }
    let through = short.iter().map(|delay| (delay.storer, delay.giver));
    let all: Vec<_> = edges.iter().copied().chain(through).collect();
    let loops = clusters(count, &all);
    // Each loop goes by the name of one of its nodes.
    let place = |node: usize| loops[node].unwrap_or(node);
    let between = all.iter().map(|&(from, to)| (place(from), place(to)));
    let between = between.filter(|(from, to)| from != to);
    let order = order(count, between).expect("nothing leads back into a loop from outside");
    let mut inside: BTreeMap<usize, Inside> = BTreeMap::new();
    let mut places = vec![0; count];
    for (node, own) in loops.iter().enumerate() {
        if let Some(own) = own {
            let own = inside.entry(*own).or_default();
            places[node] = own.nodes.len();
            own.nodes.push(nodes[node]);
        }
    }
    // The loop that both ends are in, and their places there.
    let within = |from: usize, to: usize| {
        let own = loops[from].filter(|own| loops[to] == Some(*own))?;
        Some((own, places[from], places[to]))
    };
    for &(from, to) in edges {
        if let Some((own, from, to)) = within(from, to) {
            let own = inside.entry(own).or_default();
            own.edges.push((from, to));
        }
    }
    for delay in short {
        if let Some((own, storer, giver)) = within(delay.storer, delay.giver) {
            let samples = delay.samples;
            let own = inside.entry(own).or_default();
            own.short.push(ShortDelay {
                storer,
                giver,
                samples,
            });
        }
    }
    let mut arranged = Vec::with_capacity(count);
    for node in order.into_iter().filter(|&node| place(node) == node) {
        let Some(own) = inside.get_mut(&node) else {
            arranged.push(Arranged::Node(nodes[node]));
            continue;
        };
        let stretch = own.short.iter().map(|delay| delay.samples).max();
        let stretch = stretch.unwrap_or(0);
        own.short.retain(|delay| delay.samples < stretch);
        let turns = arrange_these(&own.nodes, &own.edges, &own.short)?;
        arranged.push(Arranged::Loop { stretch, turns });
    }
    Ok(arranged)
}

/// What is in one loop, which names its nodes by their places in it.
#[derive(Default)]
struct Inside {
    nodes: Vec<usize>,
    edges: Vec<(usize, usize)>,
    short: Vec<ShortDelay<usize>>,
}

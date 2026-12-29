//! Random graphs with loop delays: what the lags and the lengths promise, and that everything is
//! computed before anybody hears it.

use std::collections::BTreeSet;

use proptest::collection::vec;
use proptest::prelude::*;

use super::*;

const STEP: u64 = 16;

/// Nodes with their latencies, edges between them, and loop delays. What a loop delay gives comes
/// from one more node, and what it stores goes to yet another one.
#[derive(Debug, Clone)]
struct Drawn {
    latencies: Vec<u64>,
    edges: Vec<(usize, usize)>,
    loop_delays: Vec<Halves>,
    whole_steps: Vec<bool>,
    shortest: u64,
}

impl Drawn {
    fn count(&self) -> usize {
        self.latencies.len()
    }

    fn line_up(&self) -> LinedUp {
        let rules = LoopRules {
            shortest: self.shortest,
            step: STEP,
            whole_steps: &self.whole_steps,
        };
        let ends = std::iter::empty();
        line_up(
            &self.latencies,
            &self.edges,
            &self.loop_delays,
            ends,
            &rules,
        )
    }

    /// Which loop delays, by their numbers, have to hold everything for a control step: without any one
    /// of them, some way around through a node that needs that would have none. The longest are the
    /// last to go.
    fn holding_steps(&self) -> BTreeSet<usize> {
        let loops = self.loops();
        let ways = loops
            .iter()
            .filter(|(_, nodes)| nodes.iter().any(|node| self.whole_steps[*node]));
        let ways: Vec<_> = ways.map(|(delays, _)| delays).collect();
        let delays = 0..self.loop_delays.len();
        let length = |number: &usize| self.loop_delays[*number].length;
        let mut long: Vec<_> = delays.filter(|number| length(number) >= STEP).collect();
        let mut holding: BTreeSet<_> = long.iter().copied().collect();
        long.sort_by_key(length);
        long.retain(|number| self.loop_delays[*number].least < STEP);
        for number in long {
            holding.remove(&number);
            if ways.iter().any(|delays| delays.is_disjoint(&holding)) {
                holding.insert(number);
            }
        }
        holding
    }

    /// Whether each way around through a node that needs whole control steps has a loop delay that is as long.
    /// Other graphs are refused before.
    fn is_accepted(&self) -> bool {
        self.loops().iter().all(|(delays, nodes)| {
            let mut lengths = delays.iter().map(|number| self.loop_delays[*number].length);
            nodes.iter().all(|node| !self.whole_steps[*node])
                || lengths.any(|length| length >= STEP)
        })
    }

    /// For how many samples each loop delay on a loop has to hold everything at least.
    fn least(&self) -> Vec<u64> {
        let holding = self.holding_steps();
        let delays = self.loop_delays.iter().enumerate();
        let least = |(number, delay): (usize, &Halves)| {
            if holding.contains(&number) {
                STEP
            } else {
                delay.least
            }
        };
        delays.map(least).collect()
    }

    /// All ways that lead around once, each with its loop delays by their numbers and with its nodes.
    fn loops(&self) -> Vec<(BTreeSet<usize>, Vec<usize>)> {
        let mut ways = self.edges.clone();
        ways.extend(
            self.loop_delays
                .iter()
                .map(|delay| (delay.storer, delay.giver)),
        );
        let mut found = Vec::new();
        for start in 0..self.count() {
            let mut paths = vec![vec![start]];
            while let Some(path) = paths.pop() {
                let last = path[path.len() - 1];
                for &(_, to) in ways.iter().filter(|(from, _)| *from == last) {
                    if to == start {
                        let delays = self.loop_delays.iter().enumerate();
                        let delays = delays.filter(|(_, delay)| path.contains(&delay.storer));
                        let delays = delays.map(|(number, _)| number).collect();
                        found.push((delays, path.clone()));
                    } else if to > start && !path.contains(&to) {
                        let mut path = path.clone();
                        path.push(to);
                        paths.push(path);
                    }
                }
            }
        }
        found
    }
}

/// Edges lead from lower nodes to higher ones, and loop delays from any to any.
fn drawn() -> impl Strategy<Value = Drawn> {
    let latency = prop_oneof![3 => Just(0), 2 => 1..12u64, 1 => 1..60u64];
    let length = prop_oneof![1..6u64, 1..STEP, 1..80u64];
    let loop_delay = (0..5usize, 0..5usize, length, prop::bool::weighted(0.2));
    let nodes = vec((latency, prop::bool::weighted(0.1)), 5);
    let edges = vec((0..5usize, 0..5usize), 0..9);
    let shortest = prop_oneof![Just(1), Just(STEP)];
    let drawn = (nodes, edges, vec(loop_delay, 0..4), shortest);
    let drawn = drawn.prop_map(|(nodes, edges, delays, shortest)| {
        let (mut latencies, mut whole_steps): (Vec<_>, Vec<_>) = nodes.into_iter().unzip();
        let edges = edges.into_iter().filter(|(from, to)| from < to);
        let mut edges: Vec<_> = edges.collect();
        let mut loop_delays = Vec::new();
        for (from, to, length, is_cv) in delays {
            let giver = latencies.len();
            let storer = giver + 1;
            latencies.extend([0, 0]);
            whole_steps.extend([is_cv, false]);
            edges.extend([(giver, to), (from, storer)]);
            loop_delays.push(Halves {
                giver,
                storer,
                length: if is_cv { length.max(STEP) } else { length },
                least: if is_cv { STEP } else { 1 },
            });
        }
        Drawn {
            latencies,
            edges,
            loop_delays,
            whole_steps,
            shortest,
        }
    });
    drawn.prop_filter("a loop is too short", Drawn::is_accepted)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn loops_last_as_long_as_their_loop_delays_unless_these_are_too_short(drawn in drawn()) {
        let LinedUp { lags, holdings, order } = drawn.line_up();
        let loops = drawn.loops();
        for (from, to) in &drawn.edges {
            prop_assert!(lags[*to] >= lags[*from] + drawn.latencies[*from]);
            let place = |node| order.iter().position(|own| own == node);
            prop_assert!(place(from) < place(to));
        }
        let mut lengths = Vec::new();
        for (number, (delay, holding)) in drawn.loop_delays.iter().zip(&holdings).enumerate() {
            let is_on_loop = loops.iter().any(|(delays, _)| delays.contains(&number));
            prop_assert_eq!(holding.is_on_loop, is_on_loop);
            let by_profile = if is_on_loop { drawn.shortest.saturating_sub(delay.length) } else { 0 };
            prop_assert_eq!(holding.by_profile, by_profile);
            // From when it stores something to when the loop hears it again.
            let by_latency = holding.by_latency.map_or(0, |own| own.by);
            let length = delay.length + holding.by_profile + by_latency;
            prop_assert_eq!(holding.samples + lags[delay.storer], length + lags[delay.giver]);
            prop_assert!(holding.samples >= delay.least);
            lengths.push(length);
        }
        let least = drawn.least();
        // One is longer only if a loop needs that, for which those before it are not enough. That loop is
        // no longer than it has to be.
        for (number, holding) in holdings.iter().enumerate() {
            let Some(told) = holding.by_latency else { continue };
            prop_assert!(told.by > 0);
            let is_it = |(delays, nodes): &(BTreeSet<usize>, Vec<usize>)| {
                let latencies = nodes.iter().map(|node| drawn.latencies[*node]);
                let least = delays.iter().map(|delay| least[*delay]);
                let shortest: u64 = latencies.clone().chain(least).sum();
                let length: u64 = delays.iter().map(|delay| lengths[*delay]).sum();
                let most = latencies.max().unwrap_or(0);
                let slowest = nodes.iter().filter(|node| drawn.latencies[**node] == most).min();
                delays.last() == Some(&number)
                    && (shortest, shortest) == (length, told.shortest)
                    && slowest == Some(&told.slowest)
            };
            prop_assert!(loops.iter().any(is_it), "{number}: {holding:?}");
        }
    }

    #[test]
    fn what_a_loop_delay_gives_is_lined_up_with_what_enters_the_loop(drawn in drawn()) {
        let LinedUp { lags, holdings, .. } = drawn.line_up();
        // Step by step from nothing, as the promise says it.
        let through: Vec<_> = drawn.loop_delays.iter().map(|own| (own.storer, own.giver)).collect();
        let all: Vec<_> = drawn.edges.iter().copied().chain(through).collect();
        let loops = clusters(drawn.count(), &all);
        let latency: u64 = drawn.latencies.iter().sum();
        let most = latency + drawn.loop_delays.len() as u64 * STEP;
        let least = drawn.least();
        let mut known = vec![0; drawn.count()];
        loop {
            let mut next = vec![0; drawn.count()];
            let mut enters = vec![0; drawn.count()];
            for &(from, to) in &drawn.edges {
                let given = known[from] + drawn.latencies[from];
                next[to] = given.max(next[to]);
                if let Some(own) = loops[to].filter(|own| loops[from] != Some(*own)) {
                    enters[own] = given.max(enters[own]);
                }
            }
            for ((delay, holding), least) in drawn.loop_delays.iter().zip(&holdings).zip(&least) {
                let stored = known[delay.storer];
                next[delay.giver] = if holding.is_on_loop {
                    let own = loops[delay.giver].expect("it is on a loop");
                    let by_latency = holding.by_latency.map_or(0, |own| own.by);
                    let length = delay.length + holding.by_profile + by_latency;
                    // As much as it is too short for what it gets so late.
                    (stored + least).saturating_sub(length).max(enters[own])
                } else {
                    stored
                };
            }
            if next == known {
                break;
            }
            prop_assert!(next.iter().all(|lag| *lag <= most), "a loop is too short");
            known = next;
        }
        // What nothing leads to but these waits for those that hear it.
        let givers = drawn.loop_delays.iter().zip(&holdings);
        let givers = givers.filter(|(_, holding)| holding.is_on_loop);
        let mut waits: BTreeSet<_> = givers.map(|(delay, _)| delay.giver).collect();
        for node in 0..drawn.count() {
            let mut heard = drawn.edges.iter().filter(|(_, to)| *to == node).peekable();
            if heard.peek().is_some() && heard.all(|(from, _)| waits.contains(from)) {
                waits.insert(node);
            }
        }
        for _ in 0..drawn.count() {
            for node in &waits {
                let readers = drawn.edges.iter().filter(|(from, _)| from == node);
                let first = readers.map(|(_, to)| known[*to] - drawn.latencies[*node]).min();
                known[*node] = first.unwrap_or(known[*node]);
            }
        }
        prop_assert_eq!(lags, known);
    }

    #[test]
    fn the_order_of_the_nodes_and_edges_makes_no_difference(
        drawn in drawn(),
        places in Just((0..13).collect::<Vec<usize>>()).prop_shuffle(),
        turned in any::<prop::sample::Index>(),
    ) {
        let places: Vec<_> = places.into_iter().filter(|place| *place < drawn.count()).collect();
        let mut other = drawn.clone();
        for (node, place) in places.iter().enumerate() {
            other.latencies[*place] = drawn.latencies[node];
            other.whole_steps[*place] = drawn.whole_steps[node];
        }
        for (from, to) in &mut other.edges {
            (*from, *to) = (places[*from], places[*to]);
        }
        if !other.edges.is_empty() {
            let count = other.edges.len();
            other.edges.rotate_left(turned.index(count));
        }
        for delay in &mut other.loop_delays {
            (delay.giver, delay.storer) = (places[delay.giver], places[delay.storer]);
        }
        let LinedUp { lags, holdings, .. } = drawn.line_up();
        let others = other.line_up();
        // Of several loops that need as much, any can be the one that is told.
        let amounts = |holdings: Vec<Holding>| {
            let amounts = holdings.into_iter().map(|own| {
                let by = own.by_latency.map(|own| own.by);
                (by, Holding { by_latency: None, ..own })
            });
            amounts.collect::<Vec<_>>()
        };
        prop_assert_eq!(amounts(holdings), amounts(others.holdings));
        for (node, lag) in lags.iter().enumerate() {
            prop_assert_eq!(*lag, others.lags[places[node]]);
        }
    }

    #[test]
    fn everything_is_computed_before_it_is_heard(drawn in drawn()) {
        let holdings = drawn.line_up().holdings;
        let held = drawn.loop_delays.iter().zip(&holdings);
        let held = held.map(|(delay, own)| ShortDelay {
            storer: delay.storer,
            giver: delay.giver,
            samples: own.samples,
        });
        let short: Vec<_> = held.filter(|delay| delay.samples < STEP).collect();
        let arranged = arrange(drawn.count(), &drawn.edges, &short).expect("all have loop delays");
        let mut run = Run {
            drawn: &drawn,
            short: &short,
            done: vec![0; drawn.count()],
            shortest: vec![STEP; drawn.count()],
        };
        for step in 0..3 {
            run.all(&arranged, step * STEP..(step + 1) * STEP)?;
        }
        prop_assert!(run.done.iter().all(|done| *done == 3 * STEP));
        // Nobody runs in shorter stretches than its own loops need.
        let through = short.iter().map(|delay| (delay.storer, delay.giver));
        let edges: Vec<_> = drawn.edges.iter().copied().chain(through).collect();
        for (node, shortest) in run.shortest.iter().enumerate() {
            let is_needed = |length: u64| {
                let shorter = short.iter().filter(|delay| delay.samples <= length);
                let shorter = shorter.map(|delay| (delay.storer, delay.giver));
                let edges: Vec<_> = drawn.edges.iter().copied().chain(shorter).collect();
                clusters(drawn.count(), &edges)[node].is_some()
            };
            let length = (1..STEP).find(|length| is_needed(*length)).unwrap_or(STEP);
            prop_assert_eq!(*shortest, length, "node {}, {:?}", node, edges);
        }
    }
}

struct Run<'a> {
    drawn: &'a Drawn,
    short: &'a [ShortDelay<usize>],
    /// The first sample that each node has not computed.
    done: Vec<u64>,
    /// The longest of its stretches, as the last one of a control step can be shorter.
    shortest: Vec<u64>,
}

impl Run<'_> {
    fn all(
        &mut self,
        arranged: &[Arranged<usize>],
        samples: std::ops::Range<u64>,
    ) -> Result<(), TestCaseError> {
        for own in arranged {
            match own {
                Arranged::Node(node) => {
                    let node = *node;
                    prop_assert_eq!(self.done[node], samples.start);
                    for (from, _) in self.drawn.edges.iter().filter(|(_, to)| *to == node) {
                        prop_assert!(self.done[*from] >= samples.end);
                    }
                    for delay in self.short.iter().filter(|delay| delay.giver == node) {
                        prop_assert!(self.done[delay.storer] + delay.samples >= samples.end);
                    }
                    self.done[node] = samples.end;
                    if samples.start % STEP == 0 {
                        self.shortest[node] = samples.end - samples.start;
                    }
                }
                Arranged::Loop { stretch, turns } => {
                    let mut start = samples.start;
                    while start < samples.end {
                        let end = samples.end.min(start + stretch);
                        self.all(turns, start..end)?;
                        start = end;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Two loops from one node back to it: one through a node that needs whole control steps, and one with
/// latency, which is as long as it has to be or a sample shorter.
#[test]
fn a_node_that_needs_whole_control_steps_makes_no_other_loop_longer() {
    let [mix, whole, late] = [0, 1, 2];
    let edges = [
        (mix, whole),
        (whole, 4),
        (3, mix),
        (mix, late),
        (late, 6),
        (5, mix),
    ];
    let latencies = [0, 0, 20, 0, 0, 0, 0];
    let mut whole_steps = [false; 7];
    whole_steps[whole] = true;
    let rules = LoopRules {
        shortest: 1,
        step: STEP,
        whole_steps: &whole_steps,
    };
    for (length, missing) in [(20, 1), (21, 0), (22, 0), (36, 0), (100, 0)] {
        let delays = [(3, 4, 700), (5, 6, length)].map(|(giver, storer, length)| Halves {
            giver,
            storer,
            length,
            least: 1,
        });
        let lined_up = line_up(&latencies, &edges, &delays, std::iter::empty(), &rules);
        let holdings = lined_up.holdings;
        let by = holdings
            .iter()
            .map(|own| own.by_latency.map_or(0, |own| own.by));
        assert_eq!(by.collect::<Vec<_>>(), [0, missing], "{length}");
        assert!(holdings[0].samples >= STEP);
    }
}

#[test]
fn a_loop_without_a_loop_delay_is_named() {
    let edges = [(0, 1), (1, 2), (2, 1), (3, 4)];
    let found = arrange(
        5,
        &edges,
        &[ShortDelay {
            storer: 4,
            giver: 3,
            samples: 2,
        }],
    );
    let mut loops = found.expect_err("two nodes lead into each other");
    for nodes in &mut loops {
        nodes.sort_unstable();
    }
    assert_eq!(loops, [[1, 2]]);
}

#[test]
fn latency_beyond_all_numbers_is_no_trouble() {
    let delay = Halves {
        giver: 1,
        storer: 2,
        length: 10,
        least: 1,
    };
    let rules = LoopRules {
        shortest: 1,
        step: STEP,
        whole_steps: &[false; 3],
    };
    let latencies = [u64::MAX, 0, 0];
    let edges = [(1, 0), (0, 2)];
    let lags = line_up(&latencies, &edges, &[delay], std::iter::empty(), &rules).lags;
    // Far beyond what a core allows.
    assert!(lags[2] > u64::from(u32::MAX));
}

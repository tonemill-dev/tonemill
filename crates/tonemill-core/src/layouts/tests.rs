//! The search on random takers and ways, which can form loops, against every possible answer.

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::{Index, select};

use super::{Conflict, ConflictKind, Layouts, Sender, Taker, Way, find};
use crate::Layout;

/// Two different surround layouts are enough for a conflict.
fn all() -> [Layout; 4] {
    [
        Layout::mono(),
        Layout::stereo(),
        Layout::surround_5_1(),
        Layout::surround_7_1(),
    ]
}

fn layout() -> impl Strategy<Value = Layout> {
    select(all().to_vec())
}

/// Smaller ones come more often, as larger ones conflict easily.
fn sent() -> impl Strategy<Value = Layout> {
    let [mono, stereo, large, other] = all();
    prop_oneof![4 => Just(mono), 4 => Just(stereo), 3 => Just(large), 1 => Just(other)]
}

fn supported() -> impl Strategy<Value = Layouts> {
    let [mono, stereo, large, _] = all();
    let every = Layouts::every();
    prop_oneof![
        4 => Just(every),
        1 => select(vec![
            Layouts::only([mono.clone()]),
            Layouts::only([stereo.clone()]),
            Layouts::only([large.clone()]),
            Layouts::only([mono.clone(), stereo.clone()]),
            Layouts::only([mono, large.clone()]),
            Layouts::only([stereo.clone(), large]),
            Layouts::only([stereo]).and_every_surround(),
        ]),
    ]
}

/// Takers and ways as they are before a search.
#[derive(Debug, Clone)]
struct Case {
    takers: Vec<(Layouts, Option<Layout>)>,
    ways: Vec<(Result<usize, Layout>, usize)>,
}

fn case(most: usize) -> impl Strategy<Value = Case> {
    let taker = (supported(), proptest::option::of(layout()));
    let way = (
        prop_oneof![3 => any::<Index>().prop_map(Ok), 1 => sent().prop_map(Err)],
        any::<Index>(),
    );
    let ways = vec(way, 0..2 * most);
    (vec(taker, 1..=most), ways).prop_map(|(takers, ways)| {
        let place = |index: Index| index.index(takers.len());
        let ways = ways
            .into_iter()
            .map(|(from, to)| (from.map(place), place(to)));
        let ways = ways.collect();
        Case { takers, ways }
    })
}

impl Case {
    /// What the search finds, or what is in conflict.
    fn find(&self) -> Result<Vec<Layout>, Vec<Conflict>> {
        find(&self.takers(), &self.ways(), |_, conflicts| {
            conflicts.to_vec()
        })
    }

    fn takers(&self) -> Vec<Taker<'_>> {
        let takers = self.takers.iter().map(|(supports, kept)| Taker {
            supports,
            kept: kept.as_ref(),
        });
        takers.collect()
    }

    fn ways(&self) -> Vec<Way<'_>> {
        let ways = self.ways.iter().map(|(from, to)| Way {
            from: match from {
                Ok(from) => Sender::Taker(*from),
                Err(layout) => Sender::Fixed(layout),
            },
            to: *to,
        });
        ways.collect()
    }

    /// The same, but takers have these layouts from before.
    fn keeping(&self, kept: impl IntoIterator<Item = Option<Layout>>) -> Self {
        let supported = self.takers.iter().map(|(supports, _)| supports.clone());
        Self {
            takers: supported.zip(kept).collect(),
            ways: self.ways.clone(),
        }
    }

    fn without_kept(&self) -> Self {
        self.keeping(self.takers.iter().map(|_| None))
    }

    /// Whether every taker supports its layout, and every sound fits.
    fn is_answer(&self, layouts: &[Layout]) -> bool {
        let mut takers = self.takers.iter().zip(layouts);
        takers.all(|((supports, _), layout)| supports.contains(layout))
            && self
                .ways()
                .iter()
                .all(|way| way.layout(layouts).fits_into(&layouts[way.to]))
    }

    fn has_loop(&self) -> bool {
        let edges = self
            .ways
            .iter()
            .filter_map(|(from, to)| Some((*from.as_ref().ok()?, *to)));
        crate::schedule::order(self.takers.len(), edges).is_err()
    }

    /// Every answer that there is.
    fn answers(&self) -> Vec<Vec<Layout>> {
        let mut candidates = vec![Vec::new()];
        for _ in &self.takers {
            let longer = candidates
                .iter()
                .flat_map(|begun| all().map(|layout| [begun.as_slice(), &[layout]].concat()));
            candidates = longer.collect();
        }
        candidates.retain(|layouts| self.is_answer(layouts));
        candidates
    }
}

proptest! {
    /// It finds an answer wherever there is one, and no taker could do with less.
    #[test]
    fn the_smallest_answer_is_found(case in case(5)) {
        let case = case.without_kept();
        let answers = case.answers();
        match case.find() {
            Ok(found) => {
                prop_assert!(case.is_answer(&found));
                for answer in &answers {
                    for (found, other) in found.iter().zip(answer) {
                        prop_assert!(found.fits_into(other), "{found} for {other}");
                    }
                }
            }
            Err(conflicts) => {
                prop_assert!(answers.is_empty(), "{:?}", answers[0]);
                prop_assert!(!conflicts.is_empty());
            }
        }
    }

    #[test]
    fn the_order_of_takers_and_ways_does_not_matter(
        (case, takers, ways) in case(12).prop_flat_map(|case| {
            let takers: Vec<_> = (0..case.takers.len()).collect();
            let ways: Vec<_> = (0..case.ways.len()).collect();
            (Just(case), Just(takers).prop_shuffle(), Just(ways).prop_shuffle())
        }),
    ) {
        // `takers[place]` is the place that a taker had before.
        let now = |before: usize| takers.iter().position(|one| *one == before).expect("all are there");
        let other = Case {
            takers: takers.iter().map(|place| case.takers[*place].clone()).collect(),
            ways: ways.iter().map(|way| {
                let (from, to) = case.ways[*way].clone();
                (from.map(now), now(to))
            }).collect(),
        };
        match (case.find(), other.find()) {
            (Ok(found), Ok(other)) => {
                prop_assert!(case.is_answer(&found));
                for (place, layout) in found.iter().enumerate() {
                    prop_assert_eq!(layout, &other[now(place)]);
                }
            }
            (Err(conflicts), Err(others)) => {
                // In a loop, any of them can be the first.
                if case.has_loop() {
                    return Ok(());
                }
                let others = others.into_iter().map(|other| {
                    let mut before: Vec<_> = other.ways.iter().map(|way| ways[*way]).collect();
                    before.sort_unstable();
                    (takers[other.taker], other.kind, before)
                });
                let mut others: Vec<_> = others.collect();
                others.sort_unstable_by_key(|(taker, ..)| *taker);
                let conflicts = conflicts.into_iter().map(|one| (one.taker, one.kind, one.ways));
                prop_assert_eq!(conflicts.collect::<Vec<_>>(), others);
            }
            (one, other) => prop_assert!(false, "{one:?} and {other:?}"),
        }
    }

    /// A graph holds what was found, and is loaded again with it.
    #[test]
    fn a_second_search_changes_nothing(case in case(12)) {
        if let Ok(found) = case.find() {
            let again = case.keeping(found.iter().cloned().map(Some));
            prop_assert_eq!(again.find(), Ok(found));
        }
    }

    /// What was there before never stands in the way.
    #[test]
    fn a_search_succeeds_with_kept_layouts_as_without(case in case(12)) {
        prop_assert_eq!(case.find().is_ok(), case.without_kept().find().is_ok());
    }
}

fn case_of(
    takers: impl IntoIterator<Item = (Layouts, Option<Layout>)>,
    ways: impl IntoIterator<Item = (Result<usize, Layout>, usize)>,
) -> Case {
    Case {
        takers: takers.into_iter().collect(),
        ways: ways.into_iter().collect(),
    }
}

#[test]
fn a_loop_without_a_source_keeps_its_layout_until_a_larger_one_comes() {
    let [mono, stereo, large, _] = all();
    let kept = |layout: &Layout| (Layouts::every(), Some(layout.clone()));
    let circle = [(Ok(0), 1), (Ok(1), 2), (Ok(2), 0)];
    let alone = case_of([&stereo; 3].map(kept), circle.clone());
    assert_eq!(alone.find(), Ok(vec![stereo.clone(); 3]));
    for (arriving, expected) in [(&mono, &mono), (&large, &large)] {
        let ways = circle
            .clone()
            .into_iter()
            .chain([(Err(arriving.clone()), 1)]);
        let fed = case_of([&stereo; 3].map(kept), ways);
        assert_eq!(fed.find(), Ok(vec![expected.clone(); 3]));
    }
}

/// The first one keeps 5.1, which the second one cannot take.
#[test]
fn kept_layouts_that_do_not_fit_are_forgotten() {
    let [mono, stereo, large, _] = all();
    let small = Layouts::only([mono.clone(), stereo]);
    let case = case_of(
        [(Layouts::every(), Some(large)), (small, None)],
        [(Ok(0), 1)],
    );
    assert_eq!(case.find(), Ok(vec![mono.clone(), mono]));
}

/// What each of them keeps is fine for itself, but no sound gets from one to the other.
#[test]
fn two_kept_layouts_that_do_not_go_together_are_forgotten() {
    let [mono, _, large, other] = all();
    let every = |kept| (Layouts::every(), Some(kept));
    let case = case_of([every(large), every(other)], [(Ok(0), 1)]);
    assert_eq!(case.find(), Ok(vec![mono.clone(), mono]));
}

#[test]
fn a_kept_layout_that_is_no_longer_supported_is_forgotten() {
    let [mono, stereo, large, _] = all();
    let case = case_of([(Layouts::only([mono, stereo.clone()]), Some(large))], []);
    assert_eq!(case.find(), Ok(vec![Layout::mono()]));
    let case = case_of([(Layouts::every(), Some(stereo.clone()))], []);
    assert_eq!(case.find(), Ok(vec![stereo]));
}

fn conflict<const N: usize>(taker: usize, kind: ConflictKind, ways: [usize; N]) -> Conflict {
    let ways = ways.to_vec();
    Conflict { taker, kind, ways }
}

#[test]
fn a_conflict_names_its_taker_and_the_ways_that_are_at_fault() {
    let [mono, stereo, large, other] = all();
    let every = || (Layouts::every(), None);
    let small = (Layouts::only([mono, stereo.clone()]), None);
    let case = case_of(
        [every(), every(), small],
        [
            (Err(large.clone()), 1),
            (Ok(0), 1),
            (Err(other.clone()), 1),
            (Err(other), 2),
            (Err(stereo), 2),
            (Err(large), 2),
        ],
    );
    let expected = vec![
        conflict(1, ConflictKind::TwoSurrounds, [0, 2]),
        // It is no help that these two differ as well.
        conflict(2, ConflictKind::Unsupported, [3, 5]),
    ];
    assert_eq!(case.find(), Err(expected));
}

/// The first one takes either 5.1 or 7.1 on to the others, but which one it is means nothing.
#[test]
fn what_comes_through_a_conflict_is_none_of_its_own() {
    let [_, stereo, large, other] = all();
    let begin = |first: &Layout, second: &Layout| {
        [
            (Err(first.clone()), 0),
            (Err(second.clone()), 0),
            (Ok(0), 1),
            (Ok(1), 2),
            (Err(large.clone()), 2),
            (Err(stereo.clone()), 2),
            (Err(large.clone()), 2),
        ]
    };
    let every = || (Layouts::every(), None);
    for (first, second) in [(&large, &other), (&other, &large)] {
        let ways = begin(first, second);
        let first = conflict(0, ConflictKind::TwoSurrounds, [0, 1]);
        let three = case_of([every(), every(), every()], ways.clone());
        assert_eq!(three.find(), Err(vec![first.clone()]));
        // But this is wrong whatever comes through the first one.
        let more = ways.into_iter().chain([(Err(other.clone()), 2)]);
        let three = case_of([every(), every(), every()], more);
        let last = conflict(2, ConflictKind::TwoSurrounds, [4, 6, 7]);
        assert_eq!(three.find(), Err(vec![first, last]));
    }
}

/// Each of them gets what it cannot take through the other one.
#[test]
fn a_conflict_that_goes_round_is_told_as_well() {
    let [mono, _, large, other] = all();
    let only = |layout: &Layout| (Layouts::only([layout.clone()]), None);
    let case = case_of(
        [only(&large), only(&other)],
        [(Err(mono), 0), (Ok(0), 1), (Ok(1), 0)],
    );
    let expected = vec![
        conflict(0, ConflictKind::Unsupported, [2]),
        conflict(1, ConflictKind::Unsupported, [1]),
    ];
    assert_eq!(case.find(), Err(expected));
}

#[test]
fn a_node_that_needs_another_layout_takes_the_next_larger_one() {
    let [mono, stereo, large, other] = all();
    for (supports, arriving, expected) in [
        (Layouts::only([stereo.clone()]), &mono, Some(&stereo)),
        (
            Layouts::only([mono.clone(), large.clone()]),
            &stereo,
            Some(&large),
        ),
        (
            Layouts::only([large.clone(), stereo.clone()]),
            &mono,
            Some(&stereo),
        ),
        (
            Layouts::only([stereo.clone()]).and_every_surround(),
            &other,
            Some(&other),
        ),
        (Layouts::only([mono.clone(), stereo.clone()]), &large, None),
        (Layouts::only([large.clone()]), &other, None),
    ] {
        assert_eq!(supports.taken(arriving).as_ref(), expected);
    }
}

#[test]
fn only_a_clear_choice_is_one() {
    let [mono, stereo, large, other] = all();
    for (layouts, is_clear) in [
        (Layouts::every(), true),
        (Layouts::only([mono.clone()]), true),
        (Layouts::only([large.clone()]), true),
        (Layouts::only([large.clone(), large.clone()]), true),
        (Layouts::only([mono.clone(), large.clone()]), true),
        (Layouts::only([stereo, large.clone(), other.clone()]), true),
        (Layouts::only([]), false),
        (Layouts::only([]).and_every_surround(), false),
        (Layouts::only([large.clone()]).and_every_surround(), false),
        (Layouts::only([mono.clone()]).and_every_surround(), false),
        (Layouts::only([large, other]), false),
    ] {
        assert_eq!(layouts.is_clear(), is_clear, "{layouts:?}");
    }
}

//! Which layouts a node can take, and which one each node of a graph gets.
//!
//! The search knows nothing of nodes and graphs, only of places that take a layout: a node, or an
//! input whose layout does not follow that of its node.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::Layout;
use crate::layout::Size;

/// The layouts that a node supports.
///
/// ```
/// use tonemill_core::{Layout, Layouts};
///
/// // Each channel for itself.
/// let gain = Layouts::every();
/// // Left and right against each other.
/// let width = Layouts::only([Layout::stereo()]);
/// // A room in which every channel has its place.
/// let room = Layouts::only([Layout::stereo()]).and_every_surround();
/// assert!(gain.contains(&Layout::mono()) && !width.contains(&Layout::mono()));
/// assert!(room.contains(&Layout::surround_7_1_4()));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Layouts {
    mono: bool,
    stereo: bool,
    surround: Surround,
}

#[derive(Debug, Clone, PartialEq)]
enum Surround {
    Every,
    /// Each once.
    Only(Vec<Layout>),
}

impl Layouts {
    /// Mono, stereo and every surround layout, which is everything larger than stereo.
    #[must_use]
    pub const fn every() -> Self {
        Self {
            mono: true,
            stereo: true,
            surround: Surround::Every,
        }
    }

    /// These and no others. A node that does not support stereo can name one that is larger, but not
    /// several: nobody could say which of them it takes for stereo.
    #[must_use]
    pub fn only(layouts: impl IntoIterator<Item = Layout>) -> Self {
        let (mut mono, mut stereo, mut large) = (false, false, Vec::new());
        for layout in layouts {
            match layout.size() {
                Size::Mono => mono = true,
                Size::Stereo => stereo = true,
                Size::Surround if large.contains(&layout) => {}
                Size::Surround => large.push(layout),
            }
        }
        Self {
            mono,
            stereo,
            surround: Surround::Only(large),
        }
    }

    /// The same and every surround layout.
    #[must_use]
    pub fn and_every_surround(self) -> Self {
        Self {
            surround: Surround::Every,
            ..self
        }
    }

    /// Whether a layout is among them.
    #[must_use]
    pub fn contains(&self, layout: &Layout) -> bool {
        match layout.size() {
            Size::Mono => self.mono,
            Size::Stereo => self.stereo,
            Size::Surround => match &self.surround {
                Surround::Every => true,
                Surround::Only(layouts) => layouts.contains(layout),
            },
        }
    }

    /// Whether there is one for a node that nothing reaches, and never more than one to choose from.
    pub(crate) fn is_clear(&self) -> bool {
        self.stereo
            || match &self.surround {
                Surround::Every => false,
                Surround::Only(layouts) => layouts.len() == 1 || layouts.is_empty() && self.mono,
            }
    }

    /// The smallest one.
    fn smallest(&self) -> Option<Layout> {
        self.mono.then(Layout::mono).or_else(|| self.larger())
    }

    /// The smallest one but mono.
    fn larger(&self) -> Option<Layout> {
        match &self.surround {
            _ if self.stereo => Some(Layout::stereo()),
            Surround::Every => None,
            Surround::Only(layouts) => layouts.first().cloned(),
        }
    }

    /// What becomes of a layout that arrives: the same, or else the next larger one.
    fn taken(&self, arriving: &Layout) -> Option<Layout> {
        match arriving.size() {
            _ if self.contains(arriving) => Some(arriving.clone()),
            Size::Mono | Size::Stereo => self.larger(),
            Size::Surround => None,
        }
    }
}

/// Every layout.
impl Default for Layouts {
    fn default() -> Self {
        Self::every()
    }
}

/// Something that takes one layout.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Taker<'a> {
    /// They are [clear](Layouts::is_clear).
    pub(crate) supports: &'a Layouts,
    /// The one that it had before.
    pub(crate) kept: Option<&'a Layout>,
}

/// An edge that brings sound to a taker.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Way<'a> {
    pub(crate) from: Sender<'a>,
    /// The taker, by its place in the list.
    pub(crate) to: usize,
}

/// What an edge brings.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Sender<'a> {
    /// Always this layout.
    Fixed(&'a Layout),
    /// That of a taker.
    Taker(usize),
}

impl<'a> Way<'a> {
    /// What it brings, once all takers have a layout.
    pub(crate) fn layout(&self, found: &'a [Layout]) -> &'a Layout {
        match self.from {
            Sender::Fixed(layout) => layout,
            Sender::Taker(from) => &found[from],
        }
    }
}

/// A taker that cannot have what reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Conflict {
    /// By its place in the list.
    pub(crate) taker: usize,
    pub(crate) kind: ConflictKind,
    /// The ways that are at fault, by their places in the list.
    pub(crate) ways: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConflictKind {
    /// It supports none that this sound fits into.
    Unsupported,
    /// They bring different surround layouts, and it supports each of them.
    TwoSurrounds,
}

/// Finds the smallest layout for each taker that every sound on its way there fits into. What no
/// sound reaches keeps what it had, unless that would be refused.
///
/// `check` gets all layouts, and what is in conflict. It says what is wrong.
pub(crate) fn find<E>(
    takers: &[Taker<'_>],
    ways: &[Way<'_>],
    check: impl Fn(&[Layout], &[Conflict]) -> Vec<E>,
) -> Result<Vec<Layout>, Vec<E>> {
    let mut leaving = vec![Vec::new(); takers.len()];
    for (index, way) in ways.iter().enumerate() {
        if let Sender::Taker(from) = way.from {
            leaving[from].push(index);
        }
    }
    let search = Search {
        takers,
        ways,
        leaving,
    };
    let kept = search.run(true);
    if search.wrong(&kept).is_empty() && check(&kept, &[]).is_empty() {
        return Ok(kept);
    }
    let found = search.run(false);
    let errors = check(&found, &search.conflicts(&found));
    if errors.is_empty() {
        Ok(found)
    } else {
        Err(errors)
    }
}

struct Search<'a> {
    takers: &'a [Taker<'a>],
    ways: &'a [Way<'a>],
    /// The ways that bring the layout of each taker.
    leaving: Vec<Vec<usize>>,
}

impl Search<'_> {
    fn run(&self, keeps: bool) -> Vec<Layout> {
        let mut found = vec![None; self.takers.len()];
        self.grow(&mut found, (0..self.ways.len()).collect());

        let mut waiting = Vec::new();
        for (index, taker) in self.takers.iter().enumerate() {
            if found[index].is_none() {
                let kept = taker
                    .kept
                    .filter(|kept| keeps && taker.supports.contains(kept));
                found[index] = kept.cloned().or_else(|| taker.supports.smallest());
                waiting.extend(&self.leaving[index]);
            }
        }
        self.grow(&mut found, waiting);
        let found = found.into_iter();
        found
            .map(|layout| layout.expect("a type supports at least one"))
            .collect()
    }

    /// Follows these ways, and then all that lead on from where a layout has grown. It can grow twice
    /// at most, so this ends, and the order does not matter. A layout that does not fit changes
    /// nothing here.
    fn grow(&self, found: &mut [Option<Layout>], mut waiting: Vec<usize>) {
        while let Some(way) = waiting.pop() {
            let way = self.ways[way];
            let arriving = match way.from {
                Sender::Fixed(layout) => Some(layout),
                Sender::Taker(from) => found[from].as_ref(),
            };
            let taken = arriving.and_then(|layout| self.takers[way.to].supports.taken(layout));
            let Some(taken) = taken else { continue };
            let present = &mut found[way.to];
            if present.as_ref().is_none_or(|one| one.size() < taken.size()) {
                *present = Some(taken);
                waiting.extend(&self.leaving[way.to]);
            }
        }
    }

    /// The takers that a sound does not fit into.
    fn wrong(&self, found: &[Layout]) -> BTreeSet<usize> {
        let ways = self.ways.iter();
        let wrong = ways.filter(|way| !way.layout(found).fits_into(&found[way.to]));
        wrong.map(|way| way.to).collect()
    }

    /// Why a sound does not fit, if no layout was kept. So there is a reason for each that does not.
    ///
    /// A taker that only gets it through another conflict is not at fault, and what it got depends on
    /// which way was followed first.
    fn conflicts(&self, found: &[Layout]) -> Vec<Conflict> {
        let wrong = self.wrong(found);
        let mut doubtful = wrong.clone();
        let mut waiting: Vec<_> = wrong.iter().copied().collect();
        while let Some(taker) = waiting.pop() {
            for way in &self.leaving[taker] {
                let to = self.ways[*way].to;
                if doubtful.insert(to) {
                    waiting.push(to);
                }
            }
        }
        let is_certain = |way: &Way<'_>| match way.from {
            Sender::Fixed(_) => true,
            Sender::Taker(from) => !doubtful.contains(&from),
        };
        let conflicts = self.conflicts_of(&wrong, found, is_certain);
        if conflicts.is_empty() {
            // In a loop, each of them gets it through the others.
            return self.conflicts_of(&wrong, found, |_| true);
        }
        conflicts
    }

    /// What is in conflict at these takers, if only some ways count.
    fn conflicts_of(
        &self,
        takers: &BTreeSet<usize>,
        found: &[Layout],
        counts: impl Fn(&Way<'_>) -> bool,
    ) -> Vec<Conflict> {
        let mut arriving = BTreeMap::<_, Vec<_>>::new();
        for (index, way) in self.ways.iter().enumerate() {
            if takers.contains(&way.to) && counts(way) {
                let all = arriving.entry(way.to).or_default();
                all.push((index, way.layout(found)));
            }
        }
        let conflicts = arriving.into_iter().filter_map(|(taker, arriving)| {
            let supports = self.takers[taker].supports;
            let ways = |is_wrong: &dyn Fn(&Layout) -> bool| -> Vec<_> {
                let ways = arriving.iter().filter(|(_, layout)| is_wrong(layout));
                ways.map(|(way, _)| *way).collect()
            };
            let unsupported = ways(&|layout| supports.taken(layout).is_none());
            if !unsupported.is_empty() {
                return Some(Conflict {
                    taker,
                    kind: ConflictKind::Unsupported,
                    ways: unsupported,
                });
            }
            let is_surround = |layout: &Layout| layout.size() == Size::Surround;
            let mut surrounds = arriving.iter().map(|(_, layout)| *layout);
            let first = surrounds.find(|layout| is_surround(layout))?;
            surrounds
                .any(|layout| is_surround(layout) && layout != first)
                .then(|| Conflict {
                    taker,
                    kind: ConflictKind::TwoSurrounds,
                    ways: ways(&is_surround),
                })
        });
        conflicts.collect()
    }
}

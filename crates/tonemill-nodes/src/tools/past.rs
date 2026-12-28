//! A stretch of sound together with what came before it.

use tonemill_core::Sample;

use super::memory::{Memory, QUIETEST, settle};

/// Room for a stretch, and right before it the last samples of the past that a filter still needs.
#[derive(Debug, Clone)]
pub(super) struct WithPast<S> {
    samples: Box<[S]>,
    past: usize,
}

/// Only the past counts. What an earlier stretch left behind makes no difference to anything.
impl<S: PartialEq> PartialEq for WithPast<S> {
    fn eq(&self, other: &Self) -> bool {
        self.samples[..self.past] == other.samples[..other.past]
    }
}

impl<S: Sample> WithPast<S> {
    /// Room for so many samples of the past, all silent, and a stretch of up to `longest`.
    pub(super) fn new(past: usize, longest: usize) -> Self {
        Self {
            samples: vec![S::ZERO; past + longest].into(),
            past,
        }
    }

    /// Where a stretch of so many samples belongs.
    #[inline]
    pub(super) fn stretch(&mut self, samples: usize) -> &mut [S] {
        &mut self.samples[self.past..self.past + samples]
    }

    /// The past, and then the stretch.
    #[inline]
    pub(super) fn all(&self) -> &[S] {
        &self.samples
    }

    /// The same, for a last use that may overwrite as many samples as the stretch has.
    #[inline]
    pub(super) fn all_mut(&mut self) -> &mut [S] {
        &mut self.samples
    }

    /// Ends a stretch of so many samples, which makes it part of the past.
    #[inline]
    pub(super) fn end(&mut self, samples: usize) {
        self.samples.copy_within(samples..samples + self.past, 0);
    }
}

impl<S: Sample> Memory for WithPast<S> {
    fn reset(&mut self) {
        self.samples[..self.past].fill(S::ZERO);
    }

    fn end_step(&mut self) -> bool {
        settle(&mut self.samples[..self.past], QUIETEST)
    }
}

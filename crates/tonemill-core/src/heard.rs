//! How far the music has been heard, also while the latency changes.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use crate::fade::length;
use crate::node::Session;

/// For how many seconds back it is known.
pub(crate) const KEPT: u32 = 60;

/// How far the music has been heard at each sample of the clock.
///
/// While one latency fades into another, the music is heard at two places, and the later one counts. The
/// place never goes back, as what has been heard stays so.
#[derive(Debug)]
pub(crate) struct Heard {
    /// Each begins after the one before it.
    latencies: VecDeque<Latency>,
    /// How many samples a fade lasts.
    length: u64,
    /// How many samples back it is known.
    kept: u64,
}

/// By how many samples the sinks give the music later, from a sample of the clock on.
#[derive(Debug, Clone, Copy)]
struct Latency {
    begin: u64,
    samples: u64,
}

impl Heard {
    /// At the start of the clock, with the latency of the first graph in samples.
    pub(crate) fn new(session: &Session, samples: u64) -> Self {
        let begin = samples;
        Self {
            latencies: VecDeque::from([Latency { begin, samples }]),
            length: length(session),
            kept: u64::from(session.rate().hz()) * u64::from(KEPT),
        }
    }

    /// Another latency begins to fade in at a sample that is not computed yet. The next such sample is
    /// `now`.
    pub(crate) fn change(&mut self, begin: u64, samples: u64, now: u64) {
        // One that would begin only after this one is never heard.
        while self
            .latencies
            .back()
            .is_some_and(|last| last.begin >= begin)
        {
            self.latencies.pop_back();
        }
        self.latencies.push_back(Latency { begin, samples });
        self.forget(now.saturating_sub(self.kept));
    }

    /// Up to which sample the music has been heard at one of the clock. 0 before any has come through.
    /// For a time that is forgotten, it is off by no more than the latency has changed since.
    pub(crate) fn at(&self, sample: u64) -> u64 {
        let nexts = self.latencies.iter().skip(1);
        let ends = nexts.map(|next| self.end(*next)).chain([u64::MAX]);
        let given = self.latencies.iter().zip(ends);
        let given = given.take_while(|(latency, _)| latency.begin <= sample);
        let places = given.map(|(latency, end)| sample.min(end).saturating_sub(latency.samples));
        places.max().unwrap_or(0)
    }

    /// The last sample at which what was there before a latency is still heard.
    const fn end(&self, next: Latency) -> u64 {
        next.begin + self.length - 1
    }

    /// Forgets what makes no difference from a sample on: each of which the others are past all that was
    /// heard with it.
    fn forget(&mut self, from: u64) {
        while let Some(&next) = self.latencies.get(1) {
            let Some(first) = self.latencies.pop_front() else {
                return;
            };
            if self.at(from) < self.end(next).saturating_sub(first.samples) {
                self.latencies.push_front(first);
                return;
            }
            // The first one that is known counts for all times before as well.
            if let Some(next) = self.latencies.front_mut().filter(|next| next.begin <= from) {
                next.begin = 0;
            }
        }
    }
}

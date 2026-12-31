//! A stretch of the clock, and what chance lets begin in it.

use tonemill_core::chance::Chance;
use tonemill_core::math;

use crate::tools::{number, whole};

/// What the chance of a thing that comes by itself is for, beside what the thing does with it.
const TIME: u64 = 1_000;

/// The samples of a control step, or of some time before it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    /// The first sample and the one after the last, counted from the start of the clock.
    first: f64,
    end: f64,
    hz: f64,
}

impl Moment {
    pub(super) fn new(first: u64, samples: usize, hz: f64) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "no session is that long")]
        let first = first as f64;
        Self {
            first,
            end: first + number(samples),
            hz,
        }
    }

    /// Up to the same end, but from so many seconds earlier on.
    pub(super) fn with_past(self, seconds: f64) -> Self {
        let first = (self.first - seconds * self.hz).ceil();
        Self { first, ..self }
    }

    /// Whether a time in seconds is still to come at the end.
    pub(super) fn is_before(&self, time: f64) -> bool {
        (time * self.hz).ceil() >= self.end
    }

    /// Whether a time in seconds was over at the beginning.
    pub(super) fn is_after(&self, time: f64) -> bool {
        (time * self.hz).ceil() < self.first
    }

    /// The first sample that does not come before a time in seconds, if it is one of these: its number among them, and
    /// how many seconds it is later than that time.
    pub(super) fn place(&self, time: f64) -> Option<(usize, f64)> {
        let sample = (time * self.hz).ceil();
        let is_here = (self.first..self.end).contains(&sample);
        // Rounding could put the sample a little before the time.
        let since = math::max(sample / self.hz - time, 0.0);
        is_here.then(|| (whole(sample - self.first), since))
    }

    /// The times in it at which something may happen that chance lets come so often in a second, each with its own
    /// chance. In every part of a second that is as long as the usual pause, there is one of them somewhere. So each
    /// follows from its number alone, however far the clock is.
    pub(super) fn chances(self, chance: Chance, often: f64) -> impl Iterator<Item = (f64, Chance)> {
        // The first sample can belong to a time a little before it.
        let from = ((self.first - 1.0) / self.hz * often).floor();
        let to = (self.end / self.hz * often).floor();
        let count = whole(to - from) + 1;
        (0..count).filter_map(move |place| {
            let part = from + number(place);
            let own = chance.of(part.to_bits());
            let time = (part + own.of(TIME).share()) / often;
            self.place(time).map(|_| (time, own))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_chance_lets_come_does_not_depend_on_how_the_clock_is_cut() {
        const HZ: f64 = 48_000.0;

        let chance = Chance::new(1);
        for often in [12.0, 2_500.0] {
            let times = |first: u64, samples: usize| {
                let moment = Moment::new(first, samples, HZ);
                moment.chances(chance, often).map(|(time, _)| time)
            };
            let whole: Vec<_> = times(0, 96_000).collect();
            let parts = (0..3_000).flat_map(|part| times(32 * part, 32));
            let mut parts: Vec<_> = parts.collect();
            parts.sort_by(f64::total_cmp);
            let mut sorted = whole.clone();
            sorted.sort_by(f64::total_cmp);
            assert_eq!(sorted, parts);
            assert!((number(whole.len()) - 2.0 * often).abs() < 2.0);
        }
    }

    #[test]
    fn a_time_belongs_to_the_first_sample_that_is_not_before_it() {
        let moment = Moment::new(100, 10, 1_000.0);
        let place = |time| moment.place(time).map(|(place, _)| place);
        assert_eq!(place(0.1), Some(0));
        assert_eq!(place(0.100_1), Some(1));
        assert_eq!(place(0.099_5), Some(0));
        assert_eq!([place(0.099), place(0.109_5)], [None; 2]);
    }

    /// Otherwise something at the edge of two control steps would come twice or not at all.
    #[test]
    fn a_time_is_either_here_or_still_to_come_or_over() {
        let steps = [100, 110].map(|first| Moment::new(first, 10, 1_000.0));
        for part in 0..200 {
            let time = 0.099_01 + 0.000_1 * f64::from(part);
            let here = steps.map(|step| step.place(time).is_some());
            assert!(here[0] != here[1], "{time}");
            assert_eq!(steps[0].is_before(time), here[1], "{time}");
            assert_eq!(steps[1].is_after(time), here[0], "{time}");
        }
    }

    /// Far from the start, a time in seconds is rounded. Whoever takes a root of what has gone by relies on this.
    #[test]
    fn no_sample_comes_before_its_time() {
        for hz in [44_100.0, 48_000.0] {
            for sample in 20_000_000..20_100_000_u64 {
                let moment = Moment::new(sample, 1, hz);
                #[expect(clippy::cast_precision_loss, reason = "it is small enough")]
                let time = sample as f64 / hz;
                for time in [time, time.next_up(), time.next_down()] {
                    if let Some((_, since)) = moment.place(time) {
                        assert!(since >= 0.0, "{hz}, {sample}: {since}");
                    }
                }
            }
        }
    }
}

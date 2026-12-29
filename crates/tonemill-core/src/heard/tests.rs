//! What is forgotten makes no difference.

use proptest::collection::vec;
use proptest::prelude::*;

use super::{Heard, KEPT, Latency};
use crate::SampleRate;
use crate::node::Session;

/// So few samples a second that minutes are a short list.
const RATE: u32 = 100;
const BACK: u64 = (RATE * KEPT) as u64;

fn heard(samples: u64) -> Heard {
    let rate = SampleRate::new(RATE).expect("a valid rate");
    Heard::new(&Session::new(rate), samples)
}

proptest! {
    #[test]
    fn the_last_minute_is_as_if_nothing_was_ever_forgotten(
        first in 0..500_u64,
        changes in vec((0..3 * BACK, 0..200_u64, prop_oneof![9 => 0..500_u64, 1 => 0..2 * BACK]), 1..30),
    ) {
        let (mut heard, mut all, mut now) = (heard(first), vec![Latency { begin: first, samples: first }], 0);
        for (later, wait, samples) in changes {
            now += later;
            let begin = now + wait + samples;
            heard.change(begin, samples, now);
            all.retain(|latency: &Latency| latency.begin < begin);
            all.push(Latency { begin, samples });

            // Each is heard from its beginning until the fade of the next one is over.
            let ends = all.iter().skip(1).map(|next| next.begin + heard.length - 1);
            let spans: Vec<_> = all.iter().zip(ends.chain([u64::MAX])).collect();
            for sample in (now.saturating_sub(BACK)..=begin + 10).step_by(7) {
                let places = spans.iter().filter(|(latency, _)| latency.begin <= sample);
                let places = places.map(|(latency, end)| sample.min(*end).saturating_sub(latency.samples));
                prop_assert_eq!(heard.at(sample), places.max().unwrap_or(0), "{}", sample);
            }
        }
    }
}

/// The first latency that is still known counts for all times before.
#[test]
fn a_time_of_which_nothing_is_known_any_more_is_not_that_of_the_start() {
    let mut heard = heard(30);
    heard.change(1000, 10, 900);
    heard.change(3 * BACK, 20, 3 * BACK - 50);
    assert_eq!(heard.at(500), 490);
}

#[test]
fn many_changes_take_no_more_room_than_those_of_the_last_minute() {
    let mut heard = heard(0);
    for change in 0..10_000 {
        // Two seconds apart, with a latency that rises and falls.
        let now = change * 200;
        heard.change(now + 50, change % 3 * 40, now);
        assert!(heard.latencies.len() <= 33, "{}", heard.latencies.len());
    }
}

//! Sound that plays along later.

use tonemill_nodes::tools::{Memory, Tail};

use crate::support::{noise, rate};

/// At 48 kHz, 5 ms have 240 samples.
const FADE: usize = 240;

#[test]
fn every_end_plays_at_its_time() {
    // Ends of different lengths, one after another and several at once.
    let ends = [
        (0, FADE),
        (0, 17),
        (50, FADE),
        (200, 100),
        (239, FADE),
        (700, FADE),
    ];
    let sounds = ends.map(|(_, samples)| {
        let sound = noise::<f64>(samples).into_iter();
        // So few digits that sums are exact.
        sound
            .map(|sample| (sample * 1_024.0).round())
            .collect::<Vec<_>>()
    });
    let mut wanted = vec![0.0; 1_000];
    for ((first, _), sound) in ends.iter().zip(&sounds) {
        for (wanted, sample) in wanted[*first..].iter_mut().zip(sound) {
            *wanted += sample;
        }
    }

    for cut in [1, 7, 64] {
        let mut tail = Tail::new(rate(48_000));
        let mut played = vec![0.0; wanted.len()];
        let mut place = 0;
        while place < played.len() {
            for ((first, _), sound) in ends.iter().zip(&sounds) {
                if *first == place {
                    for (index, part) in sound.chunks(cut).enumerate() {
                        tail.add(index * cut, part);
                    }
                }
            }
            let next = ends.iter().map(|end| end.0).find(|first| *first > place);
            let end = next.unwrap_or(played.len()).min(place + cut);
            tail.add_to(&mut played[place..end]);
            place = end;
        }
        assert_eq!(played, wanted, "cut into {cut}");
        assert!(tail.end_step());
        assert_eq!(tail, Tail::new(rate(48_000)));
    }
}

#[test]
fn it_ends_and_forgets() {
    let mut tail = Tail::<f32>::new(rate(48_000));
    assert!(tail.end_step());
    // A stretch that is longer than the fade ends with silence.
    tail.add(FADE - 1, &[0.5, 0.0, 0.0, 0.0, 0.0]);
    tail.add(FADE + 100, &[1.0]);
    assert!(!tail.end_step());
    let mut sound = [0.0; 2 * FADE];
    tail.add_to(&mut sound);
    let mut wanted = [0.0; 2 * FADE];
    wanted[FADE - 1] = 0.5;
    assert_eq!((sound, tail.end_step()), (wanted, true));

    // What is no number is gone after its step, and what is too quiet to matter as well.
    let mut sound = [0.0; FADE];
    tail.add(0, &[f32::NAN, f32::INFINITY, 0.25]);
    tail.end_step();
    tail.add_to(&mut sound);
    assert_eq!(sound[..4], [0.0, 0.0, 0.25, 0.0]);
    tail.add(100, &[1e-16]);
    assert!(tail.end_step());
    tail.add(0, &[1.0; 9]);
    tail.reset();
    assert_eq!(tail, Tail::new(rate(48_000)));
}

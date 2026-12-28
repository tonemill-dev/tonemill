//! What control steps and blocks promise to a device that asks for any number of samples.

use proptest::prelude::*;
use tonemill_core::{
    Blocks, ControlStep, Flicks, InputDelay, Meter, NoteAction, NoteEvent, Position, SampleRate,
    Tempo, Transport, TransportBuffer, pieces,
};

#[test]
fn the_step_for_each_rate_gives_a_thousand_values_a_second() {
    for (hz, samples) in [
        (100, 1),
        (1_999, 1),
        (8_000, 8),
        (44_100, 32),
        (48_000, 32),
        (96_000, 64),
        (192_000, 128),
    ] {
        let rate = SampleRate::new(hz).expect("a valid rate");
        assert_eq!(ControlStep::for_rate(rate).samples(), samples, "at {hz} Hz");
    }
}

#[test]
fn lengths_that_make_no_sense_are_refused() {
    assert_eq!(ControlStep::new(0), None);
    assert_eq!(ControlStep::new(48), None);
    for power in [32, 40] {
        // An address of 32 bits cannot count so far.
        let too_long = 1_usize.checked_shl(power);
        assert_eq!(too_long.and_then(ControlStep::new), None);
    }
    let step = ControlStep::new(32).expect("a power of two");
    assert_eq!(Blocks::new(step, 0), None);
    assert_eq!(Blocks::new(step, 100), None);
}

/// An application that calls the core for each of these lengths, with a graph that adds a sound of
/// its own to what comes in. Returns what comes out.
fn run(calls: &[usize], step: ControlStep, longest: usize) -> Vec<f32> {
    let mut blocks = Blocks::new(step, longest).expect("a whole number of steps");
    let mut delay = InputDelay::new(step);
    let mut block = vec![0.0; longest];
    let (mut heard, mut made) = (Vec::new(), 0_u16);
    let mut spoken = (1..).map(|sample: u16| f32::from(sample) * 1000.0);
    for &length in calls {
        let samples: Vec<f32> = spoken.by_ref().take(length).collect();
        let mut input = &samples[..];
        let mut missing = length;
        while missing > 0 {
            let part = blocks.next_part(missing);
            assert_eq!(part.compute % step.samples(), 0);
            if part.compute > 0 {
                let block = &mut block[..part.compute];
                delay.read(&mut input, block);
                for sample in block {
                    *sample += f32::from(made);
                    made += 1;
                }
            }
            assert!(!part.give.is_empty());
            missing -= part.give.len();
            heard.extend_from_slice(&block[part.give]);
        }
        delay.keep(input);
    }
    // Never more ahead than it has to be.
    assert!(usize::from(made) - heard.len() < step.samples());
    heard
}

#[test]
fn sound_that_comes_in_is_late_by_one_step() {
    let step = ControlStep::new(4).expect("a power of two");
    let heard = run(&[6], step, 4);
    assert_eq!(heard, [0.0, 1.0, 2.0, 3.0, 1004.0, 2005.0]);
}

#[test]
fn an_application_that_brings_too_little_or_too_much_input_hears_silence_or_loses_it() {
    let step = ControlStep::new(4).expect("a power of two");
    let mut delay = InputDelay::new(step);
    let mut block = [9.0_f32; 8];
    let mut input = &[1.0, 2.0][..];
    delay.read(&mut input, &mut block);
    assert_eq!(block, [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.0]);

    delay.keep(&[3.0, 4.0, 5.0]);
    delay.keep(&[6.0, 7.0, 8.0]);
    delay.read(&mut &[][..], &mut block);
    assert_eq!(block, [3.0, 4.0, 5.0, 6.0, 0.0, 0.0, 0.0, 0.0]);
}

/// The end of all notes at each of these samples.
fn ends(samples: &[u64]) -> Vec<NoteEvent> {
    let events = samples.iter();
    events
        .map(|&sample| NoteEvent::new(sample, NoteAction::AllEnd))
        .collect()
}

/// The step of 32 samples from sample 320 on. The music stands still, and jumps at these samples of
/// the clock to the quarter note of the same number.
fn jumping(samples: &[i32]) -> TransportBuffer {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let tempo = Tempo::from_bpm(120).expect("a valid tempo");
    let mut transport = Transport::new(rate, tempo, Meter::new(4, 4).expect("a valid meter"));
    let mut buffer = TransportBuffer::new(ControlStep::for_rate(rate), transport);
    buffer.next_step(320);
    for &sample in samples {
        let time = Flicks::from_sample(sample.unsigned_abs().into(), rate);
        transport = transport.moved_to(time, Position::from_quarter_notes(sample));
        buffer.change(transport);
    }
    buffer
}

#[test]
fn a_stretch_is_cut_where_notes_and_the_transport_change() {
    let buffer = jumping(&[325, 330]);
    // One from before the stretch, two at once, one with a jump, and one that is not due yet.
    let notes = ends(&[310, 323, 323, 330, 340]);
    let found: Vec<_> = pieces(320, 16, buffer.read(0..16), &notes)
        .map(|piece| (piece.frames, piece.is_jump, piece.notes.len()))
        .collect();
    let expected = [
        (0..3, false, 1),
        (3..5, false, 2),
        (5..10, true, 0),
        (10..16, true, 1),
    ];
    assert_eq!(found, expected);
}

proptest! {
    /// Each sample has the transport and has heard the notes that a node would find that computes
    /// sample by sample, wherever the control step is divided.
    #[test]
    fn a_node_that_computes_pieces_misses_nothing(
        notes in prop::collection::vec(320..352_u64, 0..6),
        jumps in prop::collection::btree_set(320..352_i32, 0..6),
        division in 0..=32_usize,
    ) {
        let mut notes = notes;
        notes.sort_unstable();
        let events = ends(&notes);
        let buffer = jumping(&jumps.iter().copied().collect::<Vec<_>>());
        let (mut heard, mut next) = (0, 320);
        for frames in [0..division, division..32] {
            let first = 320 + frames.start as u64;
            let here = events.partition_point(|event| event.sample < first);
            let transports = buffer.read(frames.clone());
            for piece in pieces(first, frames.len(), transports, &events[here..]) {
                heard += piece.notes.len();
                prop_assert_eq!(first + piece.frames.start as u64, next);
                prop_assert_eq!(piece.sample, next);
                prop_assert_eq!(piece.time.sample(piece.transport.rate()), next);
                let jumps_here = jumps.iter().any(|jump| u64::from(jump.unsigned_abs()) == next);
                prop_assert_eq!(piece.is_jump, jumps_here);
                for sample in piece.frames {
                    let sample = first + sample as u64;
                    prop_assert_eq!(heard, notes.iter().filter(|note| **note <= sample).count());
                    let jump = jumps.iter().rfind(|jump| u64::from(jump.unsigned_abs()) <= sample);
                    let position = Position::from_quarter_notes(jump.copied().unwrap_or(0));
                    prop_assert_eq!(piece.transport.position(Flicks::new(u64::MAX)), position);
                    next = sample + 1;
                }
            }
        }
        prop_assert_eq!(next, 352);
    }


    #[test]
    fn the_lengths_of_calls_and_blocks_do_not_matter(
        calls in prop::collection::vec(0..700_usize, 1..12),
        power in 0..7_u32,
        steps in 1..20_usize,
    ) {
        let step = ControlStep::new(1 << power).expect("a power of two");
        let all = calls.iter().sum();
        let heard = run(&calls, step, steps << power);
        prop_assert_eq!(heard.len(), all);
        prop_assert_eq!(heard, run(&[all], step, 1 << 13));
    }
}

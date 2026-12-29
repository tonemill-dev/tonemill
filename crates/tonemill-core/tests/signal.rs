//! What a node finds in buffers for audio and CV.

use proptest::prelude::*;
use tonemill_core::{AudioBuffer, ControlStep, Line, Sample, math};

fn step(samples: usize) -> ControlStep {
    ControlStep::new(samples).expect("a power of two")
}

#[test]
fn a_stretch_shows_its_part_of_every_channel() {
    let mut buffer = AudioBuffer::<f32>::new(3, 8);
    let mut output = buffer.write(2..5);
    assert_eq!(output.frames(), 3);
    let mut value = 0.0;
    for channel in output.channels_mut() {
        for sample in channel {
            value += 1.0;
            *sample = value;
        }
    }
    assert_eq!(
        buffer.read(2..5).channels().collect::<Vec<_>>(),
        [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]
    );
    // Nothing else has changed.
    let whole = buffer.read(0..8);
    let second = whole.channel(1).expect("three channels");
    assert_eq!(second, [0.0, 0.0, 4.0, 5.0, 6.0, 0.0, 0.0, 0.0]);
    assert_eq!(whole.channel(3), None);
}

#[test]
fn an_output_can_fall_silent_for_a_stretch() {
    let mut buffer = AudioBuffer::<f64>::new(2, 4);
    let mut output = buffer.write(0..4);
    output.channel_mut(1).expect("two channels").fill(1.0);
    assert!(output.channel_mut(2).is_none());
    buffer.write(1..3).silence();
    let whole = buffer.read(0..4);
    assert_eq!(whole.channel(1), Some(&[1.0, 0.0, 0.0, 1.0][..]));
}

#[test]
fn a_stretch_can_be_narrowed_again() {
    let mut buffer = AudioBuffer::<f32>::new(2, 8);
    let mut output = buffer.write(2..7);
    let mut piece = output.slice_mut(1..3);
    assert_eq!(piece.frames(), 2);
    let [left, right] = piece.channel_array_mut().expect("two channels");
    left.fill(1.0);
    right.fill(2.0);
    assert_eq!(output.slice_mut(4..100).frames(), 1);
    assert!(output.channel_array_mut::<1>().is_none());

    let input = buffer.read(0..8);
    let [left, right] = input.channel_array().expect("two channels");
    assert_eq!(left, [0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(right[2..6], [0.0, 2.0, 2.0, 0.0]);
    assert!(input.channel_array::<3>().is_none());

    // The same samples, reached in another way and stored elsewhere.
    let piece = input.slice(1..8).slice(2..4);
    assert_eq!(piece, buffer.read(3..5));
    let mut other = AudioBuffer::<f32>::new(2, 2);
    other
        .write(0..2)
        .channel_mut(0)
        .expect("two channels")
        .fill(1.0);
    assert_ne!(piece, other.read(0..2));
    other
        .write(0..2)
        .channel_mut(1)
        .expect("two channels")
        .fill(2.0);
    assert_eq!(piece, other.read(0..2));
}

#[test]
fn a_stretch_ends_with_the_buffer() {
    let mut buffer = AudioBuffer::<f32>::new(2, 8);
    assert_eq!(buffer.read(6..100).frames(), 2);
    assert_eq!(buffer.write(50..100).frames(), 0);
    assert_eq!(buffer.read(50..100).channel(1), Some(&[][..]));
    // There is always a sample.
    assert_eq!(AudioBuffer::<f32>::new(2, 0).read(0..9).frames(), 1);
}

/// The values of a line at every sample of a step.
fn values<S: Sample>(line: Line<S>, step: usize) -> Vec<S> {
    let mut values = vec![S::ZERO; step];
    line.write(0, &mut values);
    values
}

fn check_line<S: Sample>(from: f64, to: f64, power: u32, cut: usize) {
    let length = 1 << power;
    let line = Line::new(S::from_f64(from), S::from_f64(to), step(length));
    let whole = values(line, length);
    assert_eq!(whole[length - 1], line.end());

    // The same however the step is cut.
    let cut = cut % length;
    let mut parts = vec![S::ZERO; length];
    let (first, second) = parts.split_at_mut(cut);
    line.write(0, first);
    line.write(cut, second);
    assert_eq!(parts, whole);

    // From its end on, it stands still.
    line.write(length, &mut parts);
    assert!(parts.iter().all(|value| *value == line.end()));

    // Never beyond its ends, but for rounding, and equally far from sample to sample.
    let each = (to - from) / f64::from(1 << power);
    let mut before = from;
    for value in whole {
        let value: f64 = value.into();
        assert!((value - before - each).abs() < 1e-3);
        before = value;
    }
}

/// Heard as a level, it goes in a straight line, so that nothing clicks.
fn check_silence<S: Sample>(level: f64, cut: usize) {
    let silence = S::from_f64(f64::NEG_INFINITY);
    let level = S::from_f64(level);
    let rises = Line::new(silence, level, step(32));
    let falls = Line::new(level, silence, step(32));
    let gain = |level: S| -> f64 { math::db_to_gain(level).into() };
    let full = gain(level);
    let ways = values(rises, 32).into_iter().zip(values(falls, 32));
    for (place, (up, down)) in (1..).zip(ways) {
        let part = f64::from(place) / 32.0;
        assert!(
            (gain(up) - full * part).abs() < full * 1e-5,
            "{place}: {up:?}"
        );
        assert!(
            (gain(down) - full * (1.0 - part)).abs() < full * 1e-5,
            "{place}: {down:?}"
        );
    }
    let mut end = vec![S::ZERO; 32 - cut];
    rises.write(cut, &mut end);
    assert_eq!(end, values(rises, 32)[cut..]);
    assert_eq!(
        values(Line::new(silence, silence, step(32)), 32),
        [silence; 32]
    );
}

proptest! {
    #[test]
    fn a_level_comes_out_of_silence_and_goes_there(level in -60.0..20.0_f64, cut in 0..32_usize) {
        check_silence::<f32>(level, cut);
        check_silence::<f64>(level, cut);
    }

    #[test]
    fn a_line_ends_on_its_value(
        from in -100.0..100.0_f64,
        to in -100.0..100.0_f64,
        power in 0..11_u32,
        cut in any::<usize>(),
    ) {
        check_line::<f32>(from, to, power, cut);
        check_line::<f64>(from, to, power, cut);
    }

    /// A node with a gain of exactly 1 has to give its input back bit for bit.
    #[test]
    fn a_value_that_stands_still_is_exact(value in any::<f32>().prop_filter("finite", |x| x.is_finite())) {
        let line = Line::new(value, value, step(32));
        prop_assert!(line.is_still());
        prop_assert_eq!(values(line, 32), [value; 32]);
    }
}

/// A whole number becomes the nearest value, also where not all of them have one of their own.
#[test]
fn whole_numbers_are_rounded_to_the_nearest() {
    let start = 1 << 24;
    for number in [0, 1, 32, start - 1, start + 1, start + 3, u32::MAX] {
        assert_eq!(f32::from_u32(number), f32::from_f64(number.into()));
        assert_eq!(f64::from_u32(number), number.into());
    }
}

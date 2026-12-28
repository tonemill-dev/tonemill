//! What an edge does with sound between layouts, as the design promises it.

use proptest::prelude::*;
use tonemill_core::{AudioBuffer, Channel, Conversion, Layout, LayoutError, Sample};

/// Each channel holds one value, a different one for each.
fn convert<S: Sample>(from: &Layout, to: &Layout, values: &[f64]) -> Vec<f64> {
    const FRAMES: usize = 5;
    let mut input = AudioBuffer::<S>::new(from.channels().len(), FRAMES);
    for (channel, value) in input.write(0..FRAMES).channels_mut().zip(values) {
        channel.fill(S::from_f64(*value));
    }
    let mut output = AudioBuffer::new(to.channels().len(), FRAMES);
    let mut all = output.write(0..FRAMES);
    // What was there before must not shine through.
    for channel in all.channels_mut() {
        channel.fill(S::from_f64(99.0));
    }
    Conversion::new(from, to).apply(input.read(0..FRAMES), &mut all);
    let values = output.read(0..FRAMES);
    let values = values.channels().map(|channel| {
        assert!(channel.iter().all(|sample| *sample == channel[0]));
        channel[0].into()
    });
    values.collect()
}

#[track_caller]
fn assert_converts(from: &Layout, to: &Layout, values: &[f64], expected: &[f64]) {
    for result in [
        convert::<f32>(from, to, values),
        convert::<f64>(from, to, values),
    ] {
        assert_eq!(result.len(), expected.len());
        for (result, expected) in result.iter().zip(expected) {
            assert!((result - expected).abs() < 1e-6, "{result} for {expected}");
        }
    }
}

#[test]
fn mono_goes_unchanged_into_left_and_right() {
    assert_converts(&Layout::mono(), &Layout::stereo(), &[0.3], &[0.3, 0.3]);
    let surround = [0.3, 0.3, 0.0, 0.0, 0.0, 0.0];
    assert_converts(&Layout::mono(), &Layout::surround_5_1(), &[0.3], &surround);
}

#[test]
fn stereo_becomes_mono_by_half_of_each_side() {
    assert_converts(&Layout::stereo(), &Layout::mono(), &[0.3, 0.1], &[0.2]);
}

#[test]
fn left_and_right_are_found_wherever_they_are() {
    let other = Channel::Other {
        left: 0.5,
        right: 0.25,
    };
    let layout = Layout::new([other, Channel::Right, Channel::Left]).expect("a valid layout");
    assert_converts(&Layout::stereo(), &layout, &[0.3, 0.1], &[0.0, 0.1, 0.3]);
    assert_converts(&layout, &Layout::stereo(), &[0.8, 0.1, 0.3], &[0.7, 0.3]);
}

/// Left, right, centre, low effects, and then pairs of left and right.
#[test]
fn surround_becomes_stereo_by_the_shares_of_bs_775() {
    let values = [
        1.0, 2.0, 10.0, 1000.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0,
    ];
    let part = 0.5_f64.sqrt();
    for (layout, left, right) in [
        (Layout::surround_5_1(), 20.0, 30.0),
        (Layout::surround_7_1(), 60.0, 80.0),
        (Layout::surround_7_1_4(), 200.0, 240.0),
    ] {
        let left = 1.0 + part * (10.0 + left);
        let right = 2.0 + part * (10.0 + right);
        let values = &values[..layout.channels().len()];
        for result in [
            convert::<f32>(&layout, &Layout::stereo(), values),
            convert::<f64>(&layout, &Layout::stereo(), values),
        ] {
            assert!((result[0] - left).abs() < 1e-4 && (result[1] - right).abs() < 1e-4);
        }
        let mono = convert::<f64>(&layout, &Layout::mono(), values);
        assert!((mono[0] - f64::midpoint(left, right)).abs() < 1e-12);
    }
}

#[test]
fn a_layout_of_35_channels_becomes_stereo() {
    let mut channels = vec![Channel::Left, Channel::Right];
    channels.extend((0..33).map(|index| Channel::Other {
        left: f64::from(index) / 32.0,
        right: 1.0 - f64::from(index) / 32.0,
    }));
    let layout = Layout::new(channels).expect("a valid layout");
    // The shares of 33 channels add up to 16.5 on each side.
    assert_converts(&layout, &Layout::stereo(), &[0.5; 35], &[8.75, 8.75]);
}

#[test]
fn between_equal_layouts_each_channel_stays_as_it_is() {
    let surround = Layout::surround_5_1();
    let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    assert_converts(&surround, &surround, &values, &values);
}

/// Even where both have a channel in the same place.
#[test]
fn between_two_other_layouts_sound_goes_through_stereo() {
    let (from, to) = (Layout::surround_5_1(), Layout::surround_7_1());
    let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let stereo = convert::<f64>(&from, &Layout::stereo(), &values);
    let result = convert::<f64>(&from, &to, &values);
    assert_eq!(result[..2], stereo);
    assert_eq!(result[2..], [0.0; 6]);
}

#[test]
fn a_list_that_is_no_layout_is_refused_with_the_reason() {
    use Channel::{Left, Right};
    let refusal = |channels: &[Channel]| Layout::new(channels).expect_err("not a layout");
    let (endless, one) = (f64::INFINITY, 1.0);
    let other = |left, right| Channel::Other { left, right };
    let mut messages = Vec::new();
    for (channels, error) in [
        (&[][..], LayoutError::NoLeft),
        (&[Right], LayoutError::NoLeft),
        (&[Left], LayoutError::NoRight),
        (&[Left, Right, Left], LayoutError::SecondLeft(2)),
        (&[Right, Right, Left], LayoutError::SecondRight(1)),
        (
            &[Left, Right, other(one, endless)],
            LayoutError::ShareNotFinite(2),
        ),
        (
            &[Left, Right, other(endless, one)],
            LayoutError::ShareNotFinite(2),
        ),
    ] {
        assert_eq!(refusal(channels), error);
        messages.push(error.to_string());
    }
    assert!(messages[3].contains("channel 2") && messages[3].contains("left"));
    assert!(messages[4].contains("channel 1") && messages[4].contains("right"));
    assert!(messages[5].contains("channel 2"));
    assert_ne!(messages[1], messages[2]);
}

proptest! {
    /// Bit for bit, also the smallest values and through every layout. Only -0.0 can come back as
    /// 0.0, which sounds the same.
    #[test]
    fn mono_comes_back_unchanged(value in -1e30_f32..1e30, small in any::<u8>()) {
        let mono = Layout::mono();
        for value in [value, f32::from_bits(small.into())] {
            for layout in [Layout::stereo(), Layout::surround_5_1(), Layout::surround_7_1_4()] {
                let there = convert::<f32>(&mono, &layout, &[value.into()]);
                let back = convert::<f32>(&layout, &mono, &there);
                prop_assert_eq!(back[0].to_bits(), f64::from(value).to_bits());
            }
        }
    }
}

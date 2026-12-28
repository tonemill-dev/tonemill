//! What an edge does with sound between layouts, as the design promises it.

use proptest::prelude::*;
use tonemill_core::{
    AudioBuffer, Channel, Conversion, Direction, Layout, LayoutError, Sample, Side,
};

fn at(place: &'static str, azimuth: f64) -> Channel {
    Channel::at(place, Direction::new(azimuth, 0.0))
}

fn front(azimuth: f64) -> Channel {
    Channel::front(Direction::new(azimuth, 0.0))
}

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
    let conversion = Conversion::new(from, to).expect("one of them is no surround layout");
    conversion.apply(input.read(0..FRAMES), &mut all);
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
            let allowed = 1e-6 * (1.0 + expected.abs());
            assert!(
                (result - expected).abs() < allowed,
                "{result} for {expected}"
            );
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
    let layout = Layout::new([at("rear", 180.0), front(-45.0), front(45.0)]).expect("valid");
    assert_eq!(layout.pair(), Some([2, 1]));
    assert_converts(&Layout::stereo(), &layout, &[0.3, 0.1], &[0.0, 0.1, 0.3]);
    let part = 0.8 * 0.5_f64.sqrt();
    let stereo = [part + 0.3, part + 0.1];
    assert_converts(&layout, &Layout::stereo(), &[0.8, 0.1, 0.3], &stereo);
}

/// The angles are the nominal ones of ITU-R BS.2051-3, tables 1, 4, 11 and 12, and the order is that
/// of WAV files.
#[test]
fn channels_of_built_in_layouts_are_where_the_standard_puts_them() {
    let largest = [
        ("front left", Some((30.0, 0.0))),
        ("front right", Some((-30.0, 0.0))),
        ("centre", Some((0.0, 0.0))),
        ("low effects", None),
        ("rear left", Some((135.0, 0.0))),
        ("rear right", Some((-135.0, 0.0))),
        ("side left", Some((90.0, 0.0))),
        ("side right", Some((-90.0, 0.0))),
        ("top front left", Some((45.0, 30.0))),
        ("top front right", Some((-45.0, 30.0))),
        ("top rear left", Some((135.0, 30.0))),
        ("top rear right", Some((-135.0, 30.0))),
    ];
    let mut smallest = largest[..6].to_vec();
    smallest[4].1 = Some((110.0, 0.0));
    smallest[5].1 = Some((-110.0, 0.0));
    for (layout, expected) in [
        (Layout::mono(), &largest[2..3]),
        (Layout::stereo(), &largest[..2]),
        (Layout::surround_5_1(), &smallest),
        (Layout::surround_7_1(), &largest[..8]),
        (Layout::surround_7_1_4(), &largest),
    ] {
        assert_eq!(layout.channels().len(), expected.len());
        for (channel, (name, angles)) in layout.channels().iter().zip(expected) {
            assert_eq!(channel.name(), *name);
            let place = name.trim_end_matches(" left").trim_end_matches(" right");
            assert_eq!(channel.place(), place);
            let direction = angles.map(|(azimuth, elevation)| Direction::new(azimuth, elevation));
            assert_eq!(channel.direction(), direction);
            assert_eq!(channel.is_for_low_effects(), angles.is_none());
            assert_eq!(channel.is_front(), name.starts_with("front"));
        }
    }
}

#[test]
fn a_direction_says_the_side() {
    for (azimuth, side) in [
        (0.0, Side::Middle),
        (0.1, Side::Left),
        (90.0, Side::Left),
        (179.9, Side::Left),
        (180.0, Side::Middle),
        (-180.0, Side::Middle),
        (-179.9, Side::Right),
        (-0.1, Side::Right),
    ] {
        assert_eq!(at("anywhere", azimuth).side(), side, "{azimuth}");
    }
    assert_eq!(Channel::low_effects("sub").side(), Side::Middle);
}

/// A place that two pairs of angles describe is still one place.
#[test]
fn layouts_are_the_same_if_places_and_roles_are() {
    let with = |other: Channel| Layout::new([front(30.0), front(-30.0), other]).expect("valid");
    let above = |azimuth, elevation| with(Channel::at("one", Direction::new(azimuth, elevation)));
    assert_eq!(with(at("one", 180.0)), with(at("other", -180.0)));
    assert_eq!(above(0.0, 90.0), above(70.0, 90.0));
    assert_eq!(above(70.0, 90.0).channels()[2].side(), Side::Middle);
    assert_ne!(above(0.0, 90.0), above(0.0, -90.0));
    assert_ne!(above(0.0, 30.0), above(0.0, 0.0));
    assert_ne!(above(0.0, 0.0), with(Channel::low_effects("one")));
    assert_eq!(
        Layout::new([front(30.0), front(-30.0)]),
        Ok(Layout::stereo())
    );
    assert_ne!(
        Layout::new([front(-30.0), front(30.0)]),
        Ok(Layout::stereo())
    );
    assert_ne!(
        Layout::new([front(45.0), front(-45.0)]),
        Ok(Layout::stereo())
    );
}

#[test]
fn a_layout_shows_its_name_or_all_of_its_channels() {
    let own = Layout::new([
        front(45.0),
        front(-45.0),
        at("rear", 180.0),
        Channel::low_effects("sub"),
        Channel::at("top", Direction::new(-90.0, 30.5)),
        Channel::at("floor", Direction::new(0.0, -20.0)),
    ]);
    let channels = "front left at 45°, front right at -45°, rear at 180°, sub for low effects, \
                    top right at -90° and 30.5° up, floor at 0° and 20° down";
    let text = format!("a layout of 6 channels ({channels})");
    for (layout, text) in [
        (Layout::mono(), "mono"),
        (Layout::stereo(), "stereo"),
        (Layout::surround_5_1(), "5.1"),
        (Layout::surround_7_1(), "7.1"),
        (Layout::surround_7_1_4(), "7.1.4"),
        (own.expect("valid"), &text),
    ] {
        assert_eq!(layout.to_string(), text);
    }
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

/// Each channel by its side: 11 on the left, 11 on the right and 11 in the middle.
#[test]
fn a_layout_of_35_channels_becomes_stereo() {
    let mut channels = vec![front(30.0), front(-30.0)];
    for index in 0..11 {
        let place = format!("place {index}");
        let height = f64::from(index);
        channels.push(Channel::at(
            format!("{place} behind"),
            Direction::new(180.0, height),
        ));
        for azimuth in [60.0, -60.0] {
            channels.push(Channel::at(place.clone(), Direction::new(azimuth, height)));
        }
    }
    let layout = Layout::new(channels).expect("valid");
    let side = 0.5 + 11.0 * 0.5_f64.sqrt();
    assert_converts(&layout, &Layout::stereo(), &[0.5; 35], &[side, side]);
}

#[test]
fn between_equal_layouts_each_channel_stays_as_it_is() {
    let surround = Layout::surround_5_1();
    let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    assert_converts(&surround, &surround, &values, &values);
}

/// Even where both have a channel in the same place.
#[test]
fn there_is_no_way_between_two_different_surround_layouts() {
    let layouts = [Layout::surround_5_1(), Layout::surround_7_1()];
    for (from, to) in [(0, 1), (1, 0)] {
        assert_eq!(Conversion::new(&layouts[from], &layouts[to]), None);
    }
}

#[test]
fn a_list_that_is_no_layout_is_refused_with_the_reason() {
    let (left, right) = (front(30.0), front(-30.0));
    let with = |others: &[Channel]| [&[left.clone(), right.clone()], others].concat();
    let high = |elevation| Channel::at("high", Direction::new(0.0, elevation));
    for (channels, error, text) in [
        (vec![], LayoutError::NoLeft, "left"),
        (vec![right.clone()], LayoutError::NoLeft, "left"),
        (vec![left.clone()], LayoutError::NoRight, "right"),
        (
            with(&[front(20.0)]),
            LayoutError::SecondLeft(2),
            "channel 2",
        ),
        (
            with(&[front(-20.0)]),
            LayoutError::SecondRight(2),
            "channel 2",
        ),
        (vec![front(0.0)], LayoutError::FrontInTheMiddle(0), "side"),
        (vec![front(180.0)], LayoutError::FrontInTheMiddle(0), "side"),
        (
            with(&[at("far", 180.1)]),
            LayoutError::Direction(2),
            "azimuth",
        ),
        (
            with(&[at("far", -180.1)]),
            LayoutError::Direction(2),
            "azimuth",
        ),
        (
            with(&[at("none", f64::NAN)]),
            LayoutError::Direction(2),
            "azimuth",
        ),
        (with(&[high(90.1)]), LayoutError::Direction(2), "elevation"),
        (with(&[high(-90.1)]), LayoutError::Direction(2), "elevation"),
        (
            with(&[high(f64::NAN)]),
            LayoutError::Direction(2),
            "elevation",
        ),
        // Two on the same side.
        (
            with(&[at("rear", 110.0), at("rear", 120.0)]),
            LayoutError::Name(3),
            "name",
        ),
        // One in the middle has the name of a pair.
        (with(&[at("front", 0.0)]), LayoutError::Name(2), "name"),
        (
            with(&[at("rear", 180.0), at("rear", 110.0)]),
            LayoutError::Name(3),
            "name",
        ),
        (
            with(&[at("rear left", 180.0), at("rear", 110.0)]),
            LayoutError::Name(3),
            "name",
        ),
        (
            with(&[Channel::low_effects("low"), Channel::low_effects("low")]),
            LayoutError::Name(3),
            "name",
        ),
    ] {
        assert_eq!(Layout::new(channels), Err(error));
        assert!(error.to_string().contains(text), "{error}");
    }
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

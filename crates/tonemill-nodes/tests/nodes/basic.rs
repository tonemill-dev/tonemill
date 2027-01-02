//! The simple nodes, whose results are exact.

use tonemill_core::audio::AudioIo;
use tonemill_core::control::{Core, When};
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{Edge, EdgeId, End, Graph, NodeId, NodeSpec};
use tonemill_core::math;
use tonemill_core::node::{Channels, EndDescription, Session};
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::Choice;
use tonemill_core::registry::Registry;
use tonemill_core::unit::{Decibels, Plain, QuarterNotes, Ratio, Seconds};
use tonemill_core::{
    Audio, AudioBuffer, AudioMut, Channel, Conversion, Direction, Layout, Meter as Beats, Sample,
    SampleRate, Tempo, Transport,
};
use tonemill_nodes::basic::{
    Combine, Convert, Gain, Meter, Mix, Multiply, Pan, PureDelay, Split, Width, combine, convert,
    gain, meter, multiply, pan, pure_delay, split, width,
};

use crate::rig::{NODE, Rig};
use crate::support::{db, noise, number, spectrum};

const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

/// Other noise in each channel, and a zero that is negative.
fn sound<S: Sample>(channels: usize, samples: usize) -> Vec<Vec<S>> {
    let mut all = noise::<S>(channels * samples);
    all[7] = -S::ZERO;
    all.chunks(samples).map(<[S]>::to_vec).collect()
}

fn bits<S: Sample>(sound: &[Vec<S>]) -> Vec<Vec<u64>> {
    let channel = |channel: &Vec<S>| channel.iter().map(|one| (*one).into().to_bits()).collect();
    sound.iter().map(channel).collect()
}

/// At its defaults, a node gives back every bit of what it hears.
fn check_neutral<S: Sample>() {
    let rigs = |layout: Layout| {
        [
            Rig::<S>::new::<Gain>(48_000, layout.clone()),
            Rig::new::<Meter>(48_000, layout.clone()),
            Rig::new::<PureDelay>(48_000, layout.clone()),
        ]
    };
    for layout in [Layout::mono(), Layout::stereo(), Layout::surround_5_1()] {
        let sound = sound::<S>(layout.channels().len(), 320);
        for rig in rigs(layout.clone()) {
            assert_eq!(rig.latency(), 0);
            assert_eq!(bits(&rig.run(&[&sound]).sound), bits(&sound));
        }
        // One sound alone passes a mix unchanged.
        let silence = vec![vec![S::ZERO; 320]; sound.len()];
        let mix = Rig::<S>::new::<Mix>(48_000, layout).run(&[&silence, &sound, &silence]);
        assert_eq!(bits(&mix.sound), bits(&sound));
    }
    // These two give stereo, so mono sound is there on both sides.
    for layout in [Layout::mono(), Layout::stereo()] {
        let sound = sound::<S>(layout.channels().len(), 320);
        let both = [&sound[0], sound.last().expect("a channel")].map(Vec::clone);
        for rig in [
            Rig::<S>::new::<Pan>(48_000, layout.clone()),
            Rig::new::<Width>(48_000, layout.clone()),
        ] {
            assert_eq!(bits(&rig.run(&[&sound]).sound), bits(&both));
        }
    }
}

#[test]
fn neutral_nodes_change_no_bit() {
    check_neutral::<f32>();
    check_neutral::<f64>();
}

#[test]
fn a_gain_goes_straight_from_silence_to_its_level_and_back() {
    let rig = Rig::<f64>::new::<Gain>(48_000, Layout::stereo()).with(gain::GAIN, SILENCE);
    let ones = vec![vec![1.0; 32 * 8]; 2];
    let heard = rig.run_with(&[&ones], |step, time, control| {
        let value = match step {
            2 => Decibels(6.0),
            5 => SILENCE,
            _ => return,
        };
        control
            .send_value(NODE, gain::GAIN, time, value)
            .expect("it fits");
    });
    let loud = math::db_to_gain(6.0);
    for channel in heard.sound {
        for (place, sample) in channel.iter().enumerate() {
            let up = math::clamp((number(place + 1) - 64.0) / 32.0, 0.0, 1.0);
            let down = math::clamp((number(place + 1) - 160.0) / 32.0, 0.0, 1.0);
            let expected = loud * (up - down);
            assert!((sample - expected).abs() < 1e-12, "{sample} at {place}");
        }
    }
}

#[test]
fn what_gets_too_large_is_held_at_the_largest_number_with_its_sign() {
    let sound = [[f32::MAX, -f32::MAX, 1e38, -1.0].repeat(16)];
    let rig = Rig::new::<Gain>(48_000, Layout::mono()).with(gain::GAIN, Decibels(20.0));
    let heard = rig.run(&[&sound]).sound.remove(0);
    assert_eq!(heard[..3], [f32::MAX, -f32::MAX, f32::MAX]);
    assert!((heard[3] + 10.0).abs() < 1e-5);
}

#[test]
fn a_mix_adds_up_its_inputs() {
    let all = sound::<f32>(6, 64);
    let inputs = [&all[..2], &all[2..4], &all[4..]];
    let heard = Rig::new::<Mix>(48_000, Layout::stereo()).run(&inputs);
    for (channel, heard) in heard.sound.iter().enumerate() {
        for (place, sample) in heard.iter().enumerate() {
            let [first, second, third] = inputs.map(|input| input[channel][place]);
            assert_eq!(*sample, first + second + third);
        }
    }
}

/// The gains of left and right that a pan gives to sound that is 1 everywhere.
fn panned(layout: Layout, law: pan::Law, place: f64) -> [f64; 2] {
    let rig = Rig::<f64>::new::<Pan>(48_000, layout)
        .set(pan::LAW, law)
        .with(pan::PAN, Plain(place));
    let heard = rig.run(&[&vec![vec![1.0; 32]; rig.inputs()[0]]]);
    [heard.sound[0][31], heard.sound[1][31]]
}

#[test]
fn mono_sound_is_panned_along_each_law() {
    use pan::Law::{Minus3, Minus3Compensated, Minus4_5, Minus6};
    for (law, centre, side) in [
        (Minus3Compensated, 0.0, 3.0103),
        (Minus3, -3.0103, 0.0),
        (Minus4_5, -4.5154, 0.0),
        (Minus6, -6.0206, 0.0),
    ] {
        let levels = |place| panned(Layout::mono(), law, place).map(db);
        for level in levels(0.0) {
            assert!((level - centre).abs() < 1e-4, "{law:?}: {level} dB");
        }
        // Nothing at all is left at the other side.
        let [near, far] = panned(Layout::mono(), law, -1.0);
        assert!((db(near) - side).abs() < 1e-4 && far == 0.0, "{law:?}");
        let [left, right] = levels(0.3);
        let [other_right, other_left] = levels(-0.3);
        assert!(left < right);
        assert_eq!((left, right), (other_left, other_right));
    }
    // The first two keep the power everywhere, and the last one the sum.
    for place in [-0.7, 0.2, 0.5] {
        let powers = [Minus3Compensated, Minus3].map(|law| {
            let [left, right] = panned(Layout::mono(), law, place);
            left * left + right * right
        });
        assert!((powers[0] - 2.0).abs() < 1e-12 && (powers[1] - 1.0).abs() < 1e-12);
        let [left, right] = panned(Layout::mono(), Minus6, place);
        assert!((left + right - 1.0).abs() < 1e-12);
    }
}

#[test]
fn a_balance_makes_nothing_louder_and_places_sound_as_a_pan_does() {
    let places = [-1.0, -0.4, 0.1, 0.8].into_iter();
    for (place, law) in places.flat_map(|place| pan::Law::ALL.iter().map(move |law| (place, *law)))
    {
        let [left, right] = panned(Layout::stereo(), law, place);
        assert_eq!(math::max(left, right), 1.0);
        let mono = panned(Layout::mono(), law, place);
        assert!((left * mono[1] - right * mono[0]).abs() < 1e-12, "{law:?}");
    }
}

/// Every way that a [`Convert`] can take gives what a [`Conversion`] says.
#[test]
fn a_conversion_brings_everything_into_the_layout_that_is_set() {
    let all = [
        Layout::mono(),
        Layout::stereo(),
        Layout::surround_5_1(),
        Layout::surround_7_1_4(),
    ];
    for (from, to) in all
        .iter()
        .flat_map(|from| all.iter().map(move |to| (from, to)))
    {
        let rig = Rig::<f32>::new::<Convert>(48_000, from.clone());
        let supports = rig.set(convert::LAYOUT, to.clone());
        let Some(conversion) = Conversion::new(from, to) else {
            assert!(!supports.description().layouts().contains(from));
            continue;
        };
        let sound = sound::<f32>(from.channels().len(), 32);
        let mut heard = AudioBuffer::new(from.channels().len(), 32);
        let mut written = heard.write(0..32);
        for (heard, sound) in written.channels_mut().zip(&sound) {
            heard.copy_from_slice(sound);
        }
        let mut expected = AudioBuffer::new(to.channels().len(), 32);
        conversion.apply(heard.read(0..32), &mut expected.write(0..32));
        let expected: Vec<_> = expected
            .read(0..32)
            .channels()
            .map(<[f32]>::to_vec)
            .collect();
        assert_eq!(
            bits(&supports.run(&[&sound]).sound),
            bits(&expected),
            "{from} to {to}"
        );
    }
}

/// The names of the inputs and of the outputs for sound, with how many channels each has.
fn ends(rig: &Rig<f32>) -> [Vec<(String, usize)>; 2] {
    let count = |end: &EndDescription| match &end.channels {
        Some(Channels::Fixed(layout)) => layout.channels().len(),
        _ => 0,
    };
    let description = rig.description();
    let list = |end: &EndDescription| (end.name.to_string(), count(end));
    [
        description.inputs().map(list).collect(),
        description.outputs().map(list).collect(),
    ]
}

#[test]
fn parts_have_the_names_of_channels_or_of_places() {
    let rig = |pairs| {
        let split = Rig::<f32>::new::<Split>(48_000, Layout::surround_5_1());
        let split = split.set(split::LAYOUT, Layout::surround_5_1());
        let combine = Rig::<f32>::new::<Combine>(48_000, Layout::stereo());
        let combine = combine.set(combine::LAYOUT, Layout::surround_5_1());
        let [_, outputs] = ends(&split.set(split::PAIRS, pairs));
        let [inputs, _] = ends(&combine.set(combine::PAIRS, pairs));
        assert_eq!(inputs, outputs);
        inputs
    };
    let names = [
        "front left",
        "front right",
        "centre",
        "low effects",
        "rear left",
        "rear right",
    ];
    assert_eq!(rig(false), names.map(|name| (name.to_owned(), 1)));
    let places = [("front", 2), ("centre", 1), ("low effects", 1), ("rear", 2)];
    assert_eq!(
        rig(true),
        places.map(|(name, count)| (name.to_owned(), count))
    );
}

/// A layout of an application, whose channels stand in an unusual order, and in which one place has
/// a left channel only.
fn uneven() -> Layout {
    let at = |name: &'static str, azimuth| Channel::at(name, Direction::new(azimuth, 0.0));
    let front = |azimuth| Channel::front(Direction::new(azimuth, 0.0));
    let channels = [
        at("wall", -80.0),
        front(-30.0),
        at("door", 100.0),
        at("wall", 80.0),
        front(30.0),
    ];
    Layout::new(channels).expect("a layout that can be")
}

#[test]
fn what_was_split_can_be_put_together_again() {
    let sound = sound::<f32>(5, 64);
    let split = |pairs| {
        let rig = Rig::<f32>::new::<Split>(48_000, uneven());
        let rig = rig.set(split::LAYOUT, uneven()).set(split::PAIRS, pairs);
        rig.run(&[&sound]).sound
    };
    assert_eq!(bits(&split(false)), bits(&sound));
    // A pair is given as left and right, whatever the order in the layout is.
    let [wall_right, right, door, wall_left, left] = [0, 1, 2, 3, 4].map(|place| &sound[place]);
    let parts = [wall_left, wall_right, left, right, door].map(Vec::clone);
    assert_eq!(bits(&split(true)), bits(&parts));

    let combine = |pairs, inputs: &[&[Vec<f32>]]| {
        let rig = Rig::<f32>::new::<Combine>(48_000, Layout::mono());
        let rig = rig
            .set(combine::LAYOUT, uneven())
            .set(combine::PAIRS, pairs);
        rig.run(inputs).sound
    };
    let single: Vec<_> = sound.chunks(1).collect();
    assert_eq!(bits(&combine(false, &single)), bits(&sound));
    let paired = [&parts[..2], &parts[2..4], &parts[4..]];
    assert_eq!(bits(&combine(true, &paired)), bits(&sound));
    // What nothing leads to is silent.
    let silence = vec![0.0; 64];
    let heard = combine(
        true,
        &[
            &parts[..2],
            &[silence.clone(), silence.clone()],
            &parts[4..],
        ],
    );
    let expected = [&sound[0], &silence, &sound[2], &sound[3], &silence].map(Vec::clone);
    assert_eq!(bits(&heard), bits(&expected));
}

/// Two layouts are the same whatever their channels are called, but the outputs of a split are not.
#[test]
fn a_split_that_was_prepared_is_made_again_when_its_outputs_get_other_names() {
    let layout = |names: [&'static str; 2]| {
        let [left, right] = [110.0, -110.0].map(|azimuth| Direction::new(azimuth, 0.0));
        let front = [30.0, -30.0].map(|azimuth| Channel::front(Direction::new(azimuth, 0.0)));
        let behind = [Channel::at(names[0], left), Channel::at(names[1], right)];
        Layout::new([front, behind].concat()).expect("a layout that can be")
    };
    let (apart, pair) = (layout(["wall", "door"]), layout(["rear"; 2]));
    assert_eq!(apart, pair);
    let spec = |layout: Layout| {
        let spec = NodeSpec::new(split::NAME).with_setting(split::LAYOUT, layout);
        spec.with_setting(split::PAIRS, true)
    };
    let mut types = Registry::<f32>::new();
    types.insert(Split).expect("an unused name");
    let (split, sink, sound) = (NodeId::new(1), NodeId::new(2), NodeId::new(3));
    let mut graph = Graph::default();
    let source = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, pair.clone());
    let nodes = [
        (split, spec(apart)),
        (sink, NodeSpec::new(sink::NAME)),
        (sound, source),
    ];
    graph.nodes.extend(nodes);
    let edges = [
        Edge::new((sound, source::OUT), (split, split::IN)),
        Edge::new(End::new(split, "wall left"), (sink, sink::IN)),
    ];
    graph.edges.extend((10..).map(EdgeId::new).zip(edges));
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let core = Core::new(Session::new(rate), types);
    let (mut control, mut audio) = core.start(&graph).expect("a right graph");

    let mut prepare = |changes: Vec<Change>| {
        let ready = control.preparer().expect("nothing is withdrawn");
        ready.prepare(Edit::new(changes)).expect("it makes sense")
    };
    let cleared = prepare(vec![Change::ClearNode { id: split }]);
    let renamed = prepare(vec![
        Change::ChangeSettings {
            id: split,
            settings: spec(pair).settings,
        },
        Change::ReplaceEdge {
            id: EdgeId::new(11),
            edge: Edge::new(End::new(split, "rear"), (sink, sink::IN)),
        },
    ]);
    control.send_edit(renamed, When::Now).expect("it fits");
    control.send_edit(cleared, When::Now).expect("it fits");
    let mut device = Behind(0.0, 0.0);
    audio.compute(48_000, &mut device);
    // From behind on the left and on the right.
    assert_eq!((device.0, device.1), (0.3, 0.4));
}

/// Brings another constant in each channel, and keeps the last sample of a sink in stereo.
struct Behind(f32, f32);

impl AudioIo<f32> for Behind {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        for (channel, level) in sound.channels_mut().zip([0.1, 0.2, 0.3, 0.4]) {
            channel.fill(level);
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        let last = |channel| sound.channel(channel).and_then(<[f32]>::last);
        if let (Some(left), Some(right)) = (last(0), last(1)) {
            (self.0, self.1) = (*left, *right);
        }
    }
}

#[test]
fn width_scales_the_difference_and_keeps_the_sum() {
    let sound = sound::<f64>(2, 32);
    for width in [0.0, 0.5, 2.0] {
        let rig = Rig::new::<Width>(48_000, Layout::stereo()).with(width::WIDTH, Ratio(width));
        let heard = rig.run(&[&sound]).sound;
        if width == 0.0 {
            assert_eq!(heard[0], heard[1]);
        }
        for place in 0..32 {
            let sums = [&heard, &sound].map(|sound| sound[0][place] + sound[1][place]);
            let differences = [&heard, &sound].map(|sound| sound[0][place] - sound[1][place]);
            assert!((sums[0] - sums[1]).abs() < 1e-12);
            assert!((differences[0] - width * differences[1]).abs() < 1e-12);
        }
    }
}

/// A sine in one channel with whole cycles in 4,096 samples.
fn sine(bin: usize, samples: usize) -> Vec<Vec<f64>> {
    let sine = (0..samples).map(|place| crate::support::sine(bin, 4_096, place));
    vec![sine.collect()]
}

#[test]
fn a_product_has_sum_and_difference_and_no_false_tone() {
    // At 48 kHz: 10 kHz by 7 kHz, and 19.7 kHz by 15 kHz, whose sum lies above Nyquist.
    for (one, other) in [(853, 597), (1_681, 1_281)] {
        let rig = Rig::new::<Multiply>(48_000, Layout::mono());
        let samples = 4_096 + 512;
        let heard = rig.run(&[&sine(one, samples), &sine(other, samples)]);
        for (bin, level) in spectrum(&heard.sound[0][512..]).into_iter().enumerate() {
            if bin == one - other || (bin == one + other && bin < 1_850) {
                assert!((level - 0.5).abs() < 1e-4, "{bin}: {level}");
            } else {
                assert!(
                    db(level) < -115.0,
                    "{one} by {other}: {} dB in {bin}",
                    db(level)
                );
            }
        }
    }
}

#[test]
fn both_sounds_of_a_product_are_late_by_its_latency() {
    let rig = Rig::<f64>::new::<Multiply>(48_000, Layout::surround_5_1())
        .hears(multiply::BY, Layout::mono());
    // Slow enough to be the same after the filters.
    let samples = 1_024;
    let slow = |bin| sine(bin, samples).remove(0);
    let own: Vec<_> = (1..7).map(slow).collect();
    let by = [slow(9)];
    let latency = rig.latency();
    let heard = rig.run(&[&own, &by]);
    for (heard, own) in heard.sound.iter().zip(&own) {
        for place in 200..samples - latency {
            let expected = own[place] * by[0][place];
            assert!((heard[place + latency] - expected).abs() < 2e-5);
        }
    }
}

#[test]
fn a_product_takes_every_layout_with_the_same_or_with_mono() {
    let samples = 1_024;
    for layout in [Layout::surround_5_1(), Layout::mono(), Layout::stereo()] {
        for by in [layout.clone(), Layout::mono()] {
            let rig = Rig::<f64>::new::<Multiply>(48_000, layout.clone()).hears(multiply::BY, by);
            let [own, other] = rig.inputs().try_into().expect("two sounds");
            // Another constant in each channel, which is the same after the filters.
            let constant = |channel: usize| vec![0.1 * number(channel + 1); samples];
            let sound: Vec<_> = (0..own).map(constant).collect();
            let by: Vec<_> = (0..other).map(|channel| constant(channel + 2)).collect();
            let heard = rig.run(&[&sound, &by]).sound;
            assert_eq!(heard.len(), own);
            for (channel, heard) in heard.iter().enumerate() {
                let expected = sound[channel][0] * by[channel.min(other - 1)][0];
                assert!((heard[samples - 1] - expected).abs() < 1e-5, "{channel}");
            }
        }
    }
}

#[test]
fn a_product_refuses_a_second_sound_in_another_layout() {
    let (mono, stereo, large) = (Layout::mono, Layout::stereo, Layout::surround_5_1);
    for (own, by, fits) in [
        (stereo(), mono(), true),
        (stereo(), stereo(), true),
        (large(), stereo(), false),
        (mono(), stereo(), false),
        (large(), Layout::surround_7_1(), false),
    ] {
        let rig = Rig::<f32>::new::<Multiply>(48_000, own).hears(multiply::BY, by);
        assert_eq!(rig.is_possible(), fits);
    }
}

#[test]
fn a_meter_shows_peaks_that_fall_and_the_mean_level() {
    // Half a second of 1 kHz at -12 dB on the left, with one click on the right.
    let rig = Rig::<f64>::new::<Meter>(48_000, Layout::stereo()).with(meter::FALL, Seconds(1.0));
    let tone = math::db_to_gain(-12.0);
    let left = |place| tone * crate::support::sine(1, 48, place);
    let mut sound = vec![(0..24_000).map(left).collect::<Vec<_>>(), vec![0.0; 24_000]];
    sound[1][4_803] = -1.0;
    for channel in &mut sound {
        channel.resize(96_000, 0.0);
    }
    let cv = rig.run(&[&sound]).cv;
    let [peak, mean] = [&cv[0], &cv[1]];
    let at = |values: &[f64], sample: usize| values[sample / 32];
    assert!((at(peak, 4_700) + 12.0).abs() < 0.01);
    assert_eq!(at(peak, 4_803), 0.0);
    // 20 dB in a second.
    assert!((at(peak, 4_803 + 9_600) + 4.0).abs() < 0.02);
    // The click has 21 dB less power in 0.3 seconds than the tone.
    let level = at(mean, 23_900);
    assert!((-12.9..-12.0).contains(&level), "{level} dB");
    assert!(at(mean, 95_000) < -25.0);
}

#[test]
fn a_meter_shows_the_same_for_one_side_and_for_both() {
    let rig = Rig::<f64>::new::<Meter>(48_000, Layout::stereo());
    let tone: Vec<_> = (0..48_000)
        .map(|place| crate::support::sine(1, 48, place))
        .collect();
    for other in [vec![0.0; 48_000], tone.clone()] {
        let mean = rig.run(&[&[tone.clone(), other]]).cv.remove(1);
        // After more than three times its time.
        assert!((-0.2..0.0).contains(&mean[1_499]), "{} dB", mean[1_499]);
    }
}

#[test]
fn a_meter_shows_silence_from_the_start_and_again_after_sound() {
    let rig = Rig::<f32>::new::<Meter>(48_000, Layout::mono())
        .set(meter::MEAN_TIME, Seconds(0.01))
        .with(meter::FALL, Seconds(0.1));
    let mut sound = vec![0.0; 96_000];
    sound[1_600..3_200].fill(0.5);
    let heard = rig.run(&[&[sound]]);
    for values in heard.cv {
        assert_eq!(values[0], f64::NEG_INFINITY);
        assert!(values[60] > -20.0);
        assert_eq!(values[heard.awake / 32], f64::NEG_INFINITY);
        // It falls down to where nobody hears anything, and not from somewhere above.
        let mut shown = values.iter().rev().filter(|level| level.is_finite());
        let last = shown.next().expect("there was sound");
        assert!(*last < -180.0, "{last} dB");
    }
}

#[test]
fn a_meter_that_rests_shows_silence_even_for_the_quietest_level() {
    // The mean level of this click ends a step so close to the quietest one that `f32` rounds it up
    // to that.
    let rig = Rig::<f32>::new::<Meter>(48_000, Layout::mono())
        .set(meter::MEAN_TIME, Seconds(0.05))
        .with(meter::FALL, Seconds(0.1));
    let mut sound = vec![0.0; 224_000];
    sound[100] = 0.620_274_6;
    let heard = rig.run(&[&[sound]]);
    for values in heard.cv {
        assert_eq!(values.last(), Some(&f64::NEG_INFINITY));
    }
}

#[test]
fn a_delay_is_exact_and_fades_to_another_time() {
    for hz in [48_000, 96_000] {
        check_delay(hz);
    }
}

fn check_delay(hz: u32) {
    let sound = sound::<f32>(2, 19_200);
    let time = |samples: usize| Seconds(number(samples) / f64::from(hz));
    let rig = Rig::new::<PureDelay>(hz, Layout::stereo())
        .set(pure_delay::LONGEST, time(480))
        .with(pure_delay::TIME, time(100));
    assert_eq!(rig.latency(), 0);
    let step = rig.step();
    let heard = rig.run_with(&[&sound], |step, at, control| {
        // The first one starts a fade, which has to end before the last one is heard.
        let samples = match step {
            100 => 480,
            110 => 7,
            120 => 0,
            _ => return,
        };
        control
            .send_value(NODE, pure_delay::TIME, at, time(samples).into())
            .expect("it fits");
    });
    // 50 ms, from the hundredth step on.
    let fade = 75 * step;
    let start = 100 * step;
    for (heard, sound) in heard.sound.iter().zip(&sound) {
        assert_eq!(heard[..100], [0.0; 100]);
        assert_eq!(heard[100..start], sound[..start - 100]);
        // Half way, both places are as loud.
        let middle = start + fade / 2 - 1;
        let expected = f32::midpoint(sound[middle - 100], sound[middle - 480]);
        assert!((heard[middle] - expected).abs() < 1e-6);
        // Neither fade is over earlier, and the second one goes to the latest time.
        assert_ne!(heard[start + fade - 2], sound[start + fade - 2 - 480]);
        assert_eq!(heard[start + fade - 1], sound[start + fade - 1 - 480]);
        let end = start + 2 * (fade + step);
        assert_eq!(heard[end..], sound[end..]);
    }
}

#[test]
fn a_delay_in_quarter_notes_follows_the_tempo() {
    let sound = sound::<f32>(1, 9_600);
    let rig = Rig::new::<PureDelay>(48_000, Layout::mono())
        .set(pure_delay::LONGEST, Seconds(0.1))
        .with(pure_delay::TIME, QuarterNotes(0.05));
    let heard = rig.run_with(&[&sound], |step, at, control| {
        if step == 100 {
            let tempo = |bpm| Tempo::from_bpm(bpm).expect("not 0");
            let meter = Beats::new(4, 4).expect("a meter");
            let rate = control.session().rate();
            let faster = Transport::new(rate, tempo(120), meter).with_tempo(at, tempo(240));
            control.send_transport(faster).expect("room");
        }
    });
    let (heard, sound) = (&heard.sound[0], &sound[0]);
    // 25 ms at 120 per minute, and half of it at 240. The fade takes 50 ms.
    assert_eq!(heard[1_200..3_200], sound[..2_000]);
    let after = 3_200 + 2_400 + 32;
    assert_eq!(heard[after..], sound[after - 600..9_600 - 600]);
}

#[test]
fn a_peak_falls_on_after_the_mean_is_gone() {
    for hz in [48_000, 96_000] {
        let rig = Rig::<f64>::new::<Meter>(hz, Layout::mono())
            .set(meter::MEAN_TIME, Seconds(0.01))
            .with(meter::FALL, Seconds(10.0));
        // A second has as many control steps at both rates.
        let step = rig.step();
        let mut sound = vec![0.0; 2 * 1_500 * step];
        sound[..10 * step].fill(1.0);
        let peak = rig.run(&[&[sound]]).cv.remove(0);
        // 2 dB for each second.
        let level = peak[1_500 + 9];
        assert!((level + 2.0).abs() < 0.01, "{hz} Hz: {level}");
    }
}

#[test]
fn a_product_knows_what_one_sound_did_while_the_other_was_silent() {
    let rig = Rig::<f64>::new::<Multiply>(48_000, Layout::mono());
    let steady = vec![0.5; 3_200];
    // Silence before a sound, and something that is not silent but never heard.
    let [silent, quiet] = [0.0, 1e-12].map(|before| {
        let mut late = vec![0.7; 3_200];
        late[..1_600].fill(before);
        rig.run(&[&[late], std::slice::from_ref(&steady)])
            .sound
            .remove(0)
    });
    for (place, (silent, quiet)) in silent.iter().zip(&quiet).enumerate() {
        assert!((silent - quiet).abs() < 1e-9, "{place}");
    }
}

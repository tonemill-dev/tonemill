//! What holds for every node, whatever its settings: the same samples however it is called, numbers
//! only, no memory taken, and rest once it is silent.

use std::fmt::Debug;

use tonemill_core::node::Session;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Hertz, Plain, QuarterNotes, Ratio, Seconds};
use tonemill_core::{Flicks, Layout, Sample, SampleRate, Tempo, TempoLine, math};
use tonemill_nodes::basic::{
    Combine, Convert, Gain, Meter, Mix, Multiply, Pan, PureDelay, Split, Width, combine, meter,
    multiply, pan, pure_delay, split,
};
use tonemill_nodes::compressor::{self, Compressor};
use tonemill_nodes::delay::{self, Delay};
use tonemill_nodes::equalizer::{self, Equalizer};
use tonemill_nodes::limiter::{self, Limiter};
use tonemill_nodes::noise::Noise;
use tonemill_nodes::resonators::{self, Resonators};
use tonemill_nodes::reverb::{self, Reverb};
use tonemill_nodes::saturation::{self, Saturation};
use tonemill_nodes::stream::Stream;
use tonemill_nodes::surf::Surf;

use crate::every_instrument::start;
use crate::rig::{Heard, Rig, Way, measure_memory};
use crate::support::{noise, sine};

type Case<S> = (&'static str, fn(Session, Layout) -> Rig<S>);

/// Every node that hears sound, with settings that take other ways through it.
#[expect(clippy::too_many_lines, reason = "it is a list")]
fn nodes<S: Sample>() -> Vec<Case<S>> {
    vec![
        ("gain", Rig::in_session::<Gain>),
        ("mix", Rig::in_session::<Mix>),
        ("pan", |session, layout| {
            Rig::in_session::<Pan>(session, small(layout))
        }),
        ("pan from mono", |session, _| {
            Rig::in_session::<Pan>(session, Layout::mono()).set(pan::LAW, pan::Law::Minus4_5)
        }),
        ("width", |session, layout| {
            Rig::in_session::<Width>(session, small(layout))
        }),
        ("multiply", Rig::in_session::<Multiply>),
        ("multiply by mono", |session, layout| {
            Rig::in_session::<Multiply>(session, layout).hears(multiply::BY, Layout::mono())
        }),
        ("meter", |session, layout| {
            Rig::in_session::<Meter>(session, layout)
                .set(meter::MEAN_TIME, Seconds(0.01))
                .with(meter::FALL, Seconds(0.1))
        }),
        ("pure delay", |session, layout| {
            Rig::in_session::<PureDelay>(session, layout).set(pure_delay::LONGEST, Seconds(0.02))
        }),
        ("saturation", Rig::in_session::<Saturation>),
        ("compressor", |session, layout| {
            Rig::in_session::<Compressor>(session, layout)
                .with(compressor::THRESHOLD, Decibels(-30.0))
        }),
        ("equalizer", |session, layout| {
            Rig::in_session::<Equalizer>(session, layout)
                .with(equalizer::THRESHOLD, Decibels(-40.0))
        }),
        ("limiter", |session, layout| {
            Rig::in_session::<Limiter>(session, layout).with(limiter::CEILING, Decibels(-12.0))
        }),
        ("compressor of peaks", |session, layout| {
            Rig::in_session::<Compressor>(session, layout)
                .set(compressor::DETECTOR, compressor::Detector::Peaks)
                .set(compressor::LOOK_AHEAD, Seconds(0.003))
                .with(compressor::THRESHOLD, Decibels(-30.0))
        }),
        ("reverb", |session, layout| {
            Rig::in_session::<Reverb>(session, layout).with(reverb::DECAY, Seconds(0.2))
        }),
        ("reverb of 64 lines", |session, layout| {
            Rig::in_session::<Reverb>(session, layout)
                .set(reverb::ECHO_LINES, reverb::EchoLines::SixtyFour)
                .with(reverb::DECAY, Seconds(0.2))
        }),
        // With only the original, as long as nothing moves the mix.
        ("delay", |session, layout| {
            Rig::in_session::<Delay>(session, small(layout))
                .set(delay::TAPS, 2)
                .set(delay::LONGEST, Seconds(0.02))
                .with(delay::TIME.at(0), Seconds(0.01))
                .with(delay::TIME.at(1), Seconds(0.02))
                .with(delay::MIX, Ratio(0.0))
        }),
        // Short echoes at first, which are soon forgotten. What moves them takes longer ones as well.
        ("delay in time with the music", |session, layout| {
            Rig::in_session::<Delay>(session, small(layout))
                .set(delay::LONGEST, Seconds(2.0))
                .with(delay::TIME, QuarterNotes(1.0 / 32.0))
                .with(delay::MIX, Ratio(0.0))
        }),
        // Faster and faster, so that the place that is read drifts.
        ("delay while the tempo moves", |session, layout| {
            let bpm = |bpm| Tempo::from_bpm(bpm).expect("not 0");
            Rig::in_session::<Delay>(session, small(layout))
                .set(delay::LONGEST, Seconds(2.0))
                .with(delay::TIME, QuarterNotes(1.0 / 32.0))
                .with(delay::MIX, Ratio(0.0))
                .tempo(TempoLine {
                    from: bpm(60),
                    to: bpm(240),
                    over: Flicks::from_seconds(1),
                })
        }),
        ("delay from mono to stereo", |session, _| {
            Rig::in_session::<Delay>(session, Layout::mono())
                .set(delay::OUTPUT_LAYOUT, delay::OutputLayout::Stereo)
                .set(delay::LONGEST, Seconds(0.05))
                .with(delay::MIX, Ratio(0.0))
        }),
        // A chord that is held, so that it rings with each sound anew.
        ("resonators", |session, layout| {
            let chord = [48.0, 64.0, 67.0].into_iter().zip(1..);
            Rig::in_session::<Resonators>(session, layout)
                .play(chord.map(|(pitch, id)| (0, start(id, pitch, 1.0))))
                .with(resonators::DECAY, Seconds(0.1))
                .with(resonators::MIX, Ratio(0.0))
        }),
        ("compressor beside stereo", |session, layout| {
            Rig::in_session::<Compressor>(session, layout)
                .hears(compressor::SIDECHAIN, Layout::stereo())
                .with(compressor::THRESHOLD, Decibels(-30.0))
        }),
        ("equalizer beside stereo", |session, layout| {
            Rig::in_session::<Equalizer>(session, layout)
                .hears(equalizer::SIDECHAIN, Layout::stereo())
                .with(equalizer::THRESHOLD, Decibels(-40.0))
        }),
        ("convert", Rig::in_session::<Convert>),
        ("split", |session, _| {
            Rig::in_session::<Split>(session, Layout::surround_5_1())
                .set(split::LAYOUT, Layout::surround_5_1())
        }),
        ("combine", |session, layout| {
            Rig::in_session::<Combine>(session, layout)
                .set(combine::LAYOUT, Layout::surround_5_1())
                .set(combine::PAIRS, true)
        }),
    ]
}

/// Every node that makes sound and hears none.
fn without_input<S: Sample>() -> Vec<Case<S>> {
    vec![
        ("noise", |session, _| {
            Rig::in_session::<Noise>(session, Layout::stereo())
        }),
        ("surf", |session, _| {
            Rig::in_session::<Surf>(session, Layout::stereo())
        }),
        ("stream", |session, _| {
            Rig::in_session::<Stream>(session, Layout::stereo())
        }),
    ]
}

/// The layout for a node that takes nothing larger than stereo.
fn small(layout: Layout) -> Layout {
    if layout == Layout::mono() {
        layout
    } else {
        Layout::stereo()
    }
}

/// Sessions that differ in everything that a session has, each with the layout of the sound.
pub(crate) fn sessions() -> [(Session, Layout); 4] {
    let session = |hz, layout, profile| {
        let rate = SampleRate::new(hz).expect("a valid rate");
        (Session::new(rate).with_profile(profile), layout)
    };
    // A lower factor of oversampling takes less time, and the highest one is there as well.
    let render = |factor| {
        let profile = Profile::render().with_oversampling(factor);
        profile.expect("a factor that can be")
    };
    [
        session(44_100, Layout::surround_5_1(), render(4)),
        session(48_000, Layout::stereo(), Profile::draft()),
        session(96_000, Layout::mono(), render(32)),
        session(192_000, Layout::stereo(), render(2)),
    ]
}

/// How many control steps show a node, if so many show most of them. A room answers after its
/// pre-delay, and until then only the sound as it came is heard. Half of the times in quarter notes
/// are longer than a tenth of a second.
fn enough(name: &str, steps: usize) -> usize {
    match name {
        "reverb"
        | "reverb of 64 lines"
        | "delay in time with the music"
        | "delay while the tempo moves" => 16 * steps,
        _ => steps,
    }
}

/// Other noise in each channel, with silence before, in the middle and afterwards.
pub(crate) fn sounds<S: Sample>(rig: &Rig<S>, steps: usize) -> Vec<Vec<Vec<S>>> {
    let step = rig.step();
    let all = noise::<S>((steps + 200) * step);
    let inputs = rig.inputs().into_iter().enumerate();
    let sounds = inputs.map(|(input, channels)| {
        let channel = |channel| {
            let from = &all[(1 + 31 * channel + 7 * input) * step..];
            let mut sound = from[..steps * step].to_vec();
            for (number, sound) in sound.chunks_mut(step).enumerate() {
                let part = 16 * number / steps;
                let is_silent = [0, 5, 6, 7, 13, 14, 15].contains(&part)
                    // The second one also sounds alone, and is silent alone.
                    || (input == 1 && [3, 10].contains(&part))
                    || (input == 0 && [4, 11].contains(&part));
                if is_silent {
                    sound.fill(S::ZERO);
                }
            }
            sound
        };
        (0..channels).map(channel).collect()
    });
    sounds.collect()
}

pub(crate) fn slices<S>(sounds: &[Vec<Vec<S>>]) -> Vec<&[Vec<S>]> {
    sounds.iter().map(Vec::as_slice).collect()
}

pub(crate) fn bits<S: Sample>(heard: &Heard<S>) -> (Vec<Vec<u64>>, Vec<Vec<u64>>) {
    let sound = heard.sound.iter();
    let sound = sound.map(|channel| channel.iter().map(|one| (*one).into().to_bits()).collect());
    let cv = heard.cv.iter();
    let cv = cv.map(|values| values.iter().map(|one| one.to_bits()).collect());
    (sound.collect(), cv.collect())
}

/// Parts that are cut, and steps that are left out while a node rests, change no bit, while all
/// parameters move and jump.
fn check_ways<S: Sample>(sessions: &[(Session, Layout)]) {
    for (name, make) in nodes::<S>().into_iter().chain(without_input()) {
        for (session, layout) in sessions {
            let what = format!("{name} at {} Hz", session.rate().hz());
            let steps = enough(name, 192);
            let rig = |way| {
                let rig = make(session.clone(), layout.clone()).moved();
                rig.steps(steps).way(way)
            };
            let sounds = sounds(&rig(Way::Whole), steps);
            let inputs = slices(&sounds);
            let whole = rig(Way::Whole).run(&inputs);
            let is_heard = whole.sound.iter().all(|channel| {
                let loudest = channel.iter().any(|one| one.abs() > S::from_f64(0.01));
                let first = &channel[..rig(Way::Whole).step()];
                loudest && (sounds.is_empty() || first.iter().all(|one| *one == S::ZERO))
            });
            assert!(is_heard, "{what}");
            let whole = bits(&whole);
            let other = bits(&rig(Way::CutAndSkipped).run(&inputs));
            let first = differs(&whole, &other);
            assert_eq!(first, None, "{what}: the first sample that differs");
        }
    }
}

pub(crate) fn differs<T: PartialEq + Debug>(
    one: &(Vec<Vec<T>>, Vec<Vec<T>>),
    other: &(Vec<Vec<T>>, Vec<Vec<T>>),
) -> Option<(usize, usize)> {
    let channels = one
        .0
        .iter()
        .chain(&one.1)
        .zip(other.0.iter().chain(&other.1));
    channels.enumerate().find_map(|(channel, (one, other))| {
        let place = one
            .iter()
            .zip(other)
            .position(|(one, other)| one != other)?;
        Some((channel, place))
    })
}

#[test]
fn cuts_and_rest_change_nothing_while_all_parameters_move() {
    check_ways::<f32>(&sessions()[1..]);
}

#[test]
fn the_same_holds_in_f64() {
    check_ways::<f64>(&sessions()[..1]);
}

/// Compares a node that is left out while it rests with one that hears every zero.
fn check_rest(what: &str, rig: impl Fn(Way) -> Rig<f64>, sound: &[f64]) {
    let inputs = rig(Way::Whole).inputs().into_iter();
    let sounds: Vec<_> = inputs
        .map(|channels| vec![sound.to_vec(); channels])
        .collect();
    let [whole, other] = [Way::Awake, Way::CutAndSkipped].map(|way| {
        let mut heard = rig(way).run(&slices(&sounds));
        // The sign of a zero is not heard.
        for sample in heard.sound.iter_mut().flatten() {
            *sample += 0.0;
        }
        bits(&heard)
    });
    assert_eq!(differs(&whole, &other), None, "{what}");
}

/// What a node remembers of sound may come into its output only with the next sound: a level, or a
/// gain on its way back. Until that is gone, the core must not leave it out.
#[test]
fn nothing_rests_before_all_is_forgotten() {
    let slowly = |name: &str, rig: Rig<f64>| match name {
        "compressor" => rig
            .with(compressor::RELEASE, Seconds(0.5))
            .with(compressor::SIDECHAIN_LOW_CUT, Hertz(1_000.0)),
        "equalizer" => rig
            .with(equalizer::THRESHOLD, Decibels(-30.0))
            .with(equalizer::RATIO, Plain(4.0))
            .with(equalizer::FREQUENCY, Hertz(3_000.0)),
        "limiter" => rig.with(limiter::RELEASE, Seconds(0.05)),
        "pure delay" => rig.with(pure_delay::TIME, Seconds(0.01)),
        "delay" => rig
            .with(delay::MIX, Ratio(1.0))
            .with(delay::TIME.at(1), Seconds(0.011))
            .with(delay::FEEDBACK_LOW_CUT, Hertz(200.0))
            .with(delay::FEEDBACK_DRIVE, Decibels(12.0)),
        "saturation" => rig
            .with(saturation::DRIVE, Decibels(12.0))
            .with(saturation::BIAS, Plain(0.5)),
        "resonators" => rig.with(resonators::MIX, Ratio(1.0)),
        _ => rig,
    };
    let [_, (session, _), ..] = sessions();
    // What a bias adds lasts longer than all the rest. Without it, the tilts are the last.
    let tilted: Case<f64> = ("saturation with tilts", |session, layout| {
        Rig::in_session::<Saturation>(session, layout)
            .with(saturation::DRIVE, Decibels(12.0))
            .with(saturation::TILT_BEFORE, Decibels(9.0))
            .with(saturation::TILT_AFTER, Decibels(9.0))
    });
    for (name, make) in nodes::<f64>().into_iter().chain([tilted]) {
        // Sounds that are too quiet to be reduced, and loud ones, before a pause of so many steps.
        // A level is gone after about a second, and a room later.
        let longest = if name.starts_with("reverb") {
            4_000
        } else {
            1_800
        };
        // After the longest pause, sound begins within a control step. A node that rests hears nothing
        // of what was before it.
        for (level, pause, later) in [
            (0.02, 9, 0),
            (0.02, 90, 0),
            (1.0, 40, 0),
            (1.0, 300, 0),
            (1.0, longest, 19),
        ] {
            let rig = |way| slowly(name, make(session.clone(), Layout::mono())).way(way);
            let step = rig(Way::Whole).step();
            // A room answers after its pre-delay.
            let mut sound = noise::<f64>((100 + pause) * step);
            for sample in &mut sound[..20 * step] {
                *sample *= level;
            }
            sound[20 * step..(20 + pause) * step + later].fill(0.0);
            check_rest(
                &format!("{name}, {level}, after {pause} steps and {later} samples"),
                rig,
                &sound,
            );
        }
    }
}

/// In a loop, sound can begin with any stretch of a control step. A node that rests hears nothing of
/// those before it.
#[test]
fn sound_can_begin_in_the_middle_of_a_step() {
    let [_, (session, _), ..] = sessions();
    for (name, make) in nodes::<f64>() {
        let rig = |way| make(session.clone(), Layout::mono()).moved().way(way);
        let step = rig(Way::Whole).step();
        let all = noise::<f64>(300 * step);
        let mut sound = vec![0.0; all.len()];
        // A node forgets what came before within this time, or is not called anew.
        for first in (3..300).step_by(33) {
            let begin = first * step + step / 2 + first / 33;
            sound[begin..begin + step].copy_from_slice(&all[begin..begin + step]);
        }
        check_rest(name, rig, &sound);
    }
}

/// After a peak that is hardly above the ceiling, the lowest gain is soon back at 1, and the smooth
/// one within the look ahead. The node must not rest in between, as the reduction shows it. Sound
/// begins here at every time around it.
#[test]
fn a_limiter_does_not_rest_before_its_smooth_gain_is_back() {
    let [_, (session, _), ..] = sessions();
    for pause in (20..140).step_by(3) {
        let rig = |way| {
            let rig = Rig::<f64>::in_session::<Limiter>(session.clone(), Layout::mono());
            let rig = rig.way(way);
            rig.with(limiter::CEILING, Decibels(0.0))
                .with(limiter::RELEASE, Seconds(0.01))
        };
        let step = rig(Way::Whole).step();
        let mut sound = vec![0.0; (pause + 20) * step];
        sound[step] = 1.000_001;
        sound[(pause + 1) * step..].fill(0.1);
        check_rest(&format!("after {pause} steps"), rig, &sound);
    }
}

/// Which layouts a node takes from what reaches it is a promise.
#[test]
fn every_node_supports_the_layouts_that_it_says() {
    let [_, (session, stereo), ..] = sessions();
    let wide = Layout::surround_7_1();
    for (name, make) in nodes::<f32>() {
        let rig = make(session.clone(), stereo.clone());
        let description = rig.description();
        let layouts = [&Layout::mono(), &stereo, &Layout::surround_5_1(), &wide];
        let expected = match name {
            "width" | "delay from mono to stereo" => [false, true, false, false],
            "pan"
            | "pan from mono"
            | "delay"
            | "delay in time with the music"
            | "delay while the tempo moves" => [true, true, false, false],
            // What their setting says.
            "split" | "combine" => [false, false, true, false],
            _ => [true; 4],
        };
        let supported = layouts.map(|layout| description.layouts().contains(layout));
        assert_eq!(supported, expected, "{name}");
    }
}

/// Slow sound stays slow, however the parameters jump.
#[test]
fn jumps_of_parameters_leave_no_step() {
    for (name, make) in nodes::<f64>() {
        for (session, layout) in &sessions()[1..3] {
            let rig = make(session.clone(), layout.clone()).moved();
            let samples = 256 * rig.step();
            let sound = |input: usize, channel: usize| {
                let bin = 1 + input + channel;
                let sound = (0..samples).map(|place| 0.4 * sine(bin, samples, place));
                sound.collect::<Vec<f64>>()
            };
            let inputs = rig.inputs().into_iter().enumerate();
            let sounds = inputs.map(|(input, channels)| {
                (0..channels).map(|channel| sound(input, channel)).collect()
            });
            let sounds: Vec<Vec<_>> = sounds.collect();
            let most = match name {
                // The shortest attack goes a fifth of its way within a sample.
                name if name.starts_with("compressor") => 0.2,
                _ => 0.1,
            };
            for channel in rig.run(&slices(&sounds)).sound {
                let highest = channel.iter().map(|one| one.abs()).fold(0.0, math::max);
                let steps = channel.windows(2).map(|pair| (pair[1] - pair[0]).abs());
                let step = steps.fold(0.0, math::max) / highest;
                // From one end to the other within a control step takes 0.06, and a bent way there a
                // little more.
                assert!(step < most, "{name}: {step}");
            }
        }
    }
}

/// A digest of what each node gives in `f32` and in *render*, in 5.1 or the largest layout that it
/// supports, while everything moves. CI
/// computes them on every platform. A change that is meant to change the sound changes them too.
const DIGESTS: [&str; 29] = [
    "gain: D2D436493BE0F94C",
    "mix: 69C7211D748D98A9",
    "pan: E251508D6DE726D4",
    "pan from mono: 942700777D44630B",
    "width: F5DA7908E6C088C8",
    "multiply: 17698E391BC745AE",
    "multiply by mono: 2B32F1EC180C923F",
    "meter: A0157B5F01F4EA6D",
    "pure delay: 15B6A9052152A184",
    "saturation: 159A7959FDAD0A83",
    "compressor: CBC6753C574598EF",
    "equalizer: 2625FEA10B0772D0",
    "limiter: 6062F08E214550C2",
    "compressor of peaks: E964071230723B54",
    "reverb: 393E929DC4075B45",
    "reverb of 64 lines: 3DC40322785A576D",
    "delay: A5056574FBD8D00D",
    "delay in time with the music: ADECB64262A88AA2",
    "delay while the tempo moves: 78383E3B01E1524D",
    "delay from mono to stereo: 9B89C765F456319D",
    "resonators: F58695E9113B083B",
    "compressor beside stereo: C32F65753079F6F1",
    "equalizer beside stereo: 3F38CD8FB2C6683F",
    "convert: 600074D4739EF0C0",
    "split: 90D29610D6373C2E",
    "combine: 425301F193BF9371",
    "noise: D3B0DC4175F07FF9",
    "surf: F59AD39D357C3E8A",
    "stream: 25097BC90B6F5D18",
];

/// FNV-1a of all bits.
pub(crate) fn digest<S: Sample>(heard: &Heard<S>) -> u64 {
    let (sound, cv) = bits(heard);
    let bytes = sound.iter().chain(&cv).flatten();
    bytes
        .flat_map(|bits| bits.to_le_bytes())
        .fold(0xCBF2_9CE4_8422_2325, |digest, byte| {
            (digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        })
}

#[test]
fn every_platform_gives_the_same_bits() {
    let [(session, layout), ..] = sessions();
    let nodes = nodes::<f32>().into_iter().chain(without_input());
    let digests = nodes.map(|(name, make)| {
        let steps = enough(name, 96);
        let rig = make(session.clone(), layout.clone()).moved().steps(steps);
        let sounds = sounds(&rig, steps);
        let digest = digest(&rig.run(&slices(&sounds)));
        format!("{name}: {digest:016X}")
    });
    let digests: Vec<_> = digests.collect();
    assert_eq!(digests, DIGESTS, "{digests:#?}");
}

#[test]
fn nothing_takes_memory() {
    for (name, make) in nodes::<f32>().into_iter().chain(without_input()) {
        let [(session, layout), ..] = sessions();
        let steps = enough(name, 64);
        let rig = make(session, layout).moved().steps(steps);
        let sounds = sounds(&rig, steps);
        let mut taken = (0, 0);
        let measure = |compute: &mut dyn FnMut()| {
            let info = measure_memory(compute);
            taken = (taken.0 + info.count_total, taken.1 + info.count_current);
        };
        rig.run_measured(&slices(&sounds), |_, _, _| {}, measure);
        assert_eq!(taken, (0, 0), "{name}");
    }
}

/// The largest samples there are, one alone, and a passage of them. The rig looks whether all that
/// comes out are numbers.
fn check_largest<S: Sample>(largest: S) {
    let [_, (session, layout), ..] = sessions();
    for (name, make) in nodes::<S>() {
        for is_moved in [false, true] {
            let rig = || {
                let rig = make(session.clone(), layout.clone());
                if is_moved { rig.moved() } else { rig }
            };
            let step = rig().step();
            for loud in [1, 40 * step] {
                let mut sounds = sounds(&rig(), enough(name, 96));
                for channel in sounds.iter_mut().flatten() {
                    // From the last sample of a step on. What is shown of the step still counts it.
                    let loud = channel[10 * step - 1..].iter_mut().take(loud);
                    for sample in loud {
                        *sample = if *sample < S::ZERO { -largest } else { largest };
                    }
                }
                rig().run(&slices(&sounds));
            }
        }
    }
}

#[test]
fn the_largest_samples_leave_numbers() {
    check_largest(f32::MAX);
}

#[test]
fn the_largest_samples_leave_numbers_in_f64() {
    check_largest(f64::MAX);
}

/// The lowest rate that the core takes, where a control step has 8 samples, and most frequencies of
/// the defaults are above Nyquist.
#[test]
fn every_node_works_at_8_khz() {
    let rate = SampleRate::new(8_000).expect("a valid rate");
    for profile in [Profile::render(), Profile::draft()] {
        let session = Session::new(rate).with_profile(profile);
        for (name, make) in nodes::<f32>() {
            let mut rig = make(session.clone(), Layout::stereo());
            if name.starts_with("reverb") {
                rig = rig.with(reverb::MIX, Ratio(0.0));
            }
            let latency = rig.latency();
            let samples = 200 * rig.step();
            // Quiet enough for all that depends on level. Half a sample keeps it away from numbers
            // that count as silence.
            let sound = |channel| {
                let tone =
                    (0..samples).map(|place| 0.01 * sine(5 + channel, 2 * samples, 2 * place + 1));
                tone.map(f32::from_f64).collect::<Vec<_>>()
            };
            let inputs = rig.inputs().into_iter();
            let sounds: Vec<Vec<_>> = inputs
                .map(|channels| (0..channels).map(sound).collect())
                .collect();
            let heard = rig.run(&slices(&sounds)).sound;
            if ["mix", "multiply", "multiply by mono", "pan from mono"].contains(&name) {
                let loudest = heard.iter().flatten().copied().map(f32::abs);
                let expected = match name {
                    "mix" => 0.03,
                    "pan from mono" => 0.01,
                    _ => 0.000_1,
                };
                let loudest = loudest.fold(0.0, math::max);
                assert!(
                    (0.5..1.1).contains(&(loudest / expected)),
                    "{name}: {loudest}"
                );
            } else {
                for (heard, sound) in heard.iter().zip(&sounds[0]) {
                    let pairs = heard[latency..].iter().zip(sound);
                    let differs = pairs
                        .clone()
                        .position(|(heard, sound)| heard.to_bits() != sound.to_bits());
                    let most = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, math::max);
                    assert_eq!(differs, None, "{name}, latency {latency}, by up to {most}");
                }
            }
            // It also holds while everything moves.
            make(session.clone(), Layout::stereo())
                .moved()
                .run(&slices(&sounds));
        }
    }
}

/// The core puts 0 in the place of what is no number, so nodes only meet numbers.
fn check_forgotten<S: Sample>(all: &[S]) {
    for (name, make) in nodes::<S>() {
        for loud in all.iter().copied() {
            // The slowest ones need half a minute from more than 6,000 dB down to silence.
            let is_slow = ["meter", "compressor", "reverb", "delay", "resonators"]
                .iter()
                .any(|slow| name.starts_with(slow));
            if is_slow && loud.into() > 1e39 {
                continue;
            }
            let [_, (session, layout), ..] = sessions();
            let rig = make(session, layout);
            let steps = 9_000;
            let mut sounds = sounds(&rig, steps);
            for channel in sounds.iter_mut().flatten() {
                // Nothing but this sample.
                channel.fill(S::ZERO);
                channel[10 * rig.step() + 5] = loud;
            }
            let heard = rig.run(&slices(&sounds));
            assert!(
                heard.awake < steps * rig.step(),
                "{name}, {loud:?}: it never rests"
            );
            // Not before the step of the sample itself is over.
            let silent = heard.awake.max(11 * rig.step());
            for channel in heard.sound {
                let mut rest = channel[silent..].iter();
                assert!(rest.all(|one| *one == S::ZERO), "{name}, {loud:?}");
            }
        }
    }
}

#[test]
fn a_far_too_loud_sample_is_forgotten() {
    // The squares of the last two are infinite.
    check_forgotten::<f32>(&[-1e10, 1e25, f32::MAX]);
    check_forgotten::<f64>(&[f64::MAX]);
}

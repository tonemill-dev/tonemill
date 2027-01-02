//! The equalizer: its curves, its defaults, and bands that react to level.

use std::f64::consts::TAU;

use tonemill_core::audio::AudioIo;
use tonemill_core::control::{ControlSide, Core};
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::Session;
use tonemill_core::nodes::{self, loop_delay};
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Hertz, Plain, Seconds};
use tonemill_core::{Audio, AudioMut, ControlStep, Flicks, Layout, Sample, SampleRate, math};
use tonemill_nodes::equalizer::{self, Equalizer, Kind};
use tonemill_nodes::tools::{Band, FilterKind};
use tonemill_nodes::{basic, compressor};

use crate::measure::{far_tones, pad, tick};
use crate::rig::{NODE, Rig};
use crate::support::{bin, db, false_tones, noise, number, rate, sine, spectrum};

const SAMPLES: usize = 4_096;

/// An equalizer with a single band, which begins as a bell at 1 kHz.
fn single(hz: u32) -> Rig<f64> {
    Rig::new::<Equalizer>(hz, Layout::mono()).set(equalizer::BANDS, 1)
}

/// The end of a tone at half of full scale, and its level in decibels against that.
fn tone(rig: &Rig<f64>, hz: u32, hertz: f64) -> (Vec<f64>, f64) {
    let bin = bin(hertz / f64::from(hz), SAMPLES);
    // A quarter of a second at every rate.
    let parts = usize::try_from(hz / 12_000).expect("a small number");
    let sound = (0..parts * SAMPLES).map(|place| 0.5 * sine(bin, SAMPLES, place));
    let sound = [sound.collect::<Vec<_>>()];
    let silence = [vec![0.0; parts * SAMPLES]];
    let heard = rig.run(&[&sound, &silence]).sound[0][(parts - 1) * SAMPLES..].to_vec();
    let level = db(spectrum(&heard)[bin] / 0.5);
    (heard, level)
}

fn check_neutral<S: Sample>(layout: Layout) {
    let channels = layout.channels().len();
    let sound = noise::<S>(channels * 9_600);
    let sound: Vec<_> = sound.chunks(9_600).map(<[S]>::to_vec).collect();
    let rig = Rig::new::<Equalizer>(48_000, layout);
    assert_eq!(rig.latency(), 0);
    let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
        // One band does something for a while.
        let gain = match step {
            50 => 6.0,
            100 => 0.0,
            _ => return,
        };
        let sent = control.send_value(NODE, equalizer::GAIN.at(1), time, Decibels(gain));
        sent.expect("it fits");
    });
    for (heard, sound) in heard.sound.iter().zip(&sound) {
        assert_eq!(heard[..50 * 32], sound[..50 * 32]);
        assert_ne!(heard[70 * 32..100 * 32], sound[70 * 32..100 * 32]);
        // It moves by 3 dB in each step.
        assert_eq!(heard[102 * 32..], sound[102 * 32..]);
    }
}

#[test]
fn without_a_gain_every_bit_passes() {
    check_neutral::<f32>(Layout::surround_5_1());
    check_neutral::<f64>(Layout::mono());
}

/// In `f64`, where nothing is rounded between bands.
#[test]
fn several_bands_sound_like_one_after_the_other() {
    let bands = [
        (Kind::LowCut24, 60.0, 0.0),
        (Kind::Bell, 300.0, 6.0),
        (Kind::LowShelf, 200.0, -4.0),
        (Kind::Bell, 2_000.0, -9.0),
        (Kind::HighShelf, 6_000.0, 3.0),
        (Kind::HighCut24, 12_000.0, 0.0),
    ];
    let with_band = |rig: Rig<f64>, place, (kind, hertz, gain)| {
        rig.with(equalizer::KIND.at(place), kind)
            .with(equalizer::FREQUENCY.at(place), Hertz(hertz))
            .with(equalizer::GAIN.at(place), Decibels(gain))
    };
    // One band moves, and later another one becomes something else, while the rest stand still.
    let change = |wanted: usize, place| {
        move |step, time, control: &mut ControlSide<f64>| {
            let sent = match (step, wanted) {
                (40, 1) => {
                    control.send_value(NODE, equalizer::FREQUENCY.at(place), time, Hertz(900.0))
                }
                (60, 3) => {
                    control.send_value(NODE, equalizer::KIND.at(place), time, Kind::HighShelf)
                }
                _ => return,
            };
            sent.expect("it fits");
        }
    };
    let sound = [noise::<f64>(9_600)];
    let silence = [vec![0.0; 9_600]];

    let mut together = Rig::new::<Equalizer>(48_000, Layout::mono()).set(equalizer::BANDS, 6);
    for (place, band) in (0..).zip(bands) {
        together = with_band(together, place, band);
    }
    let together = together.run_with(&[&sound, &silence], |step, time, control| {
        change(1, 1)(step, time, control);
        change(3, 3)(step, time, control);
    });

    let mut one_by_one = sound.clone();
    for (index, band) in bands.into_iter().enumerate() {
        let rig = with_band(single(48_000), 0, band);
        let heard = rig.run_with(&[&one_by_one, &silence], change(index, 0));
        one_by_one[0].clone_from(&heard.sound[0]);
    }
    assert_eq!(together.sound[0], one_by_one[0]);
}

#[test]
fn each_kind_has_the_curve_of_its_analog_model() {
    let band = |kind, q| Band {
        kind,
        hertz: 2_000.0,
        q,
        gain: 9.0,
    };
    // Poles of a Butterworth filter of fourth order, for the steep ones.
    let steep = |kind| vec![band(kind, 0.541_196), band(kind, 1.306_563)];
    let flat = std::f64::consts::FRAC_1_SQRT_2;
    let cases = [
        (Kind::Bell, 2.0, vec![band(FilterKind::Bell, 2.0)]),
        (Kind::LowShelf, flat, vec![band(FilterKind::LowShelf, flat)]),
        // A shelf stops at a `q` of 2.
        (Kind::HighShelf, 5.0, vec![band(FilterKind::HighShelf, 2.0)]),
        (Kind::LowCut12, 1.5, vec![band(FilterKind::LowCut, 1.5)]),
        (Kind::HighCut12, flat, vec![band(FilterKind::HighCut, flat)]),
        (Kind::LowCut24, flat, steep(FilterKind::LowCut)),
        (Kind::HighCut24, flat, steep(FilterKind::HighCut)),
    ];
    for hz in [44_100, 96_000] {
        for (kind, q, model) in &cases {
            let rig = single(hz)
                .with(equalizer::KIND, *kind)
                .with(equalizer::FREQUENCY, Hertz(2_000.0))
                .with(equalizer::GAIN, Decibels(9.0))
                .with(equalizer::Q, Plain(*q));
            for hertz in [500.0, 1_500.0, 2_000.0, 3_000.0, 12_000.0] {
                let (_, level) = tone(&rig, hz, hertz);
                #[expect(clippy::cast_precision_loss, reason = "a small number")]
                let hertz =
                    bin(hertz / f64::from(hz), SAMPLES) as f64 * f64::from(hz) / SAMPLES as f64;
                let model: f64 = model.iter().map(|band| band.level(hertz)).sum();
                assert!(
                    model < -30.0 && level < -24.0 || (level - model).abs() < 0.4,
                    "{kind:?} at {hertz} of {hz} Hz: {level} dB, not {model}"
                );
            }
        }
    }
}

#[test]
fn a_steep_cut_has_the_level_that_its_q_says() {
    for q in [0.5, 4.0] {
        let rig = single(48_000)
            .with(equalizer::KIND, Kind::HighCut24)
            .with(equalizer::Q, Plain(q));
        let (_, level) = tone(&rig, 48_000, 1_000.0);
        assert!((level - db(q)).abs() < 0.2, "{level} dB at {q}");
    }
}

/// Whether the node gives the curve that the unit test in `tools/filter.rs` computes over a dense
/// grid. These are the places where that misses by most.
#[test]
fn a_steep_cut_sounds_like_its_analog_model_where_it_misses_by_most() {
    for (hz, kind, cutoff, hertz) in [
        (44_100, Kind::LowCut24, 12_100.0, 19_990.0),
        (48_000, Kind::HighCut24, 9_300.0, 19_700.0),
        (50_000, Kind::HighCut24, 11_800.0, 19_990.0),
    ] {
        let filter = if kind == Kind::LowCut24 {
            FilterKind::LowCut
        } else {
            FilterKind::HighCut
        };
        let more = (2.0 / std::f64::consts::FRAC_1_SQRT_2).sqrt();
        let model = [0.541_196, 1.306_563].map(|q| Band {
            kind: filter,
            hertz: cutoff,
            q: q * more,
            gain: 0.0,
        });
        let rig = single(hz)
            .with(equalizer::KIND, kind)
            .with(equalizer::FREQUENCY, Hertz(cutoff))
            .with(equalizer::Q, Plain(2.0));
        let (_, level) = tone(&rig, hz, hertz);
        #[expect(clippy::cast_precision_loss, reason = "a small number")]
        let hertz = bin(hertz / f64::from(hz), SAMPLES) as f64 * f64::from(hz) / SAMPLES as f64;
        let model: f64 = model.iter().map(|band| band.level(hertz)).sum();
        let error = (level - model).abs();
        assert!(error < 0.6, "{kind:?} at {hz} Hz misses by {error} dB");
    }
}

#[test]
fn a_band_that_is_off_does_nothing() {
    let rig = single(48_000)
        .with(equalizer::KIND, Kind::LowCut24)
        .with(equalizer::ON, false);
    assert_eq!(tone(&rig, 48_000, 100.0).1, 0.0);
}

#[test]
fn bands_begin_spread_over_the_spectrum() {
    // Raised alone, each of them shows where it is: half of the way for a shelf, all of it for a
    // bell.
    let places = [
        (0, 100.0, 3.0),
        (1, 464.2, 6.0),
        (2, 2_154.4, 6.0),
        (3, 10_000.0, 3.0),
    ];
    for (band, hertz, expected) in places {
        let rig = Rig::new::<Equalizer>(48_000, Layout::mono())
            .with(equalizer::GAIN.at(band), Decibels(6.0));
        let (_, level) = tone(&rig, 48_000, hertz);
        assert!((level - expected).abs() < 0.35, "band {band}: {level} dB");
    }
}

/// A band whose reaction is at its end after a third of a second.
fn reacting(hz: u32, kind: Kind, ratio: f64) -> Rig<f64> {
    single(hz)
        .with(equalizer::KIND, kind)
        .with(equalizer::THRESHOLD, Decibels(-18.0))
        .with(equalizer::RATIO, Plain(ratio))
        .with(equalizer::RELEASE, Seconds(0.02))
}

#[test]
fn a_band_reacts_to_the_level_of_its_own_part_of_the_sound() {
    // At -6 dB, a tone is 12 dB over the threshold. Of those, 4 to 1 leaves 3.
    for (kind, hertz) in [
        (Kind::Bell, 1_000.0),
        (Kind::LowShelf, 60.0),
        (Kind::HighShelf, 16_000.0),
    ] {
        for q in [0.5, 3.0] {
            let rig = reacting(48_000, kind, 4.0).with(equalizer::Q, Plain(q));
            let (_, level) = tone(&rig, 48_000, hertz);
            // The ends of a steep shelf still swing.
            let near = if kind == Kind::Bell { 0.1 } else { 0.4 };
            assert!((level + 9.0).abs() < near, "{kind:?}, {q}: {level} dB");
        }
    }
    // Below 1, louder gets louder yet.
    let (_, level) = tone(&reacting(48_000, Kind::Bell, 0.5), 48_000, 1_000.0);
    assert!((level - 12.0).abs() < 0.1, "{level} dB");
    // What lies elsewhere moves nothing.
    let rig = reacting(48_000, Kind::Bell, 4.0).with(equalizer::Q, Plain(3.0));
    assert_eq!(tone(&rig, 48_000, 6_000.0).1, 0.0);
}

#[test]
fn each_band_reacts_by_its_own_parameters() {
    let hz = 48_000;
    let rig = || {
        Rig::<f64>::new::<Equalizer>(hz, Layout::mono())
            .set(equalizer::BANDS, 3)
            // One band is switched off, and one is not told to react.
            .with(equalizer::ON.at(0), false)
            .with(equalizer::GAIN.at(0), Decibels(12.0))
            .with(equalizer::KIND.at(1), Kind::Bell)
            .with(equalizer::FREQUENCY.at(1), Hertz(1_000.0))
            .with(equalizer::THRESHOLD.at(1), Decibels(-18.0))
            .with(equalizer::RATIO.at(1), Plain(4.0))
            .with(equalizer::RANGE.at(1), Decibels(6.0))
            .with(equalizer::ATTACK.at(1), Seconds(0.001))
            .with(equalizer::RELEASE.at(1), Seconds(5.0))
            .with(equalizer::EXTERNAL.at(1), true)
            .with(equalizer::KIND.at(2), Kind::Bell)
            .with(equalizer::FREQUENCY.at(2), Hertz(1_000.0))
    };
    let bin = bin(1_000.0 / f64::from(hz), SAMPLES);
    let sound = (0..6 * SAMPLES).map(|place| 0.5 * sine(bin, SAMPLES, place));
    let sound: Vec<_> = sound.collect();
    // The other sound is loud for as long as two of these parts.
    let mut other = sound.clone();
    other[2 * SAMPLES..].fill(0.0);
    // What the bands do to the sound in one of the parts.
    let level = |rig: Rig<f64>, other: &Vec<f64>, part: usize| {
        let sounds = [&sound, other].map(std::slice::from_ref);
        let heard = rig.run(&sounds).sound.remove(0);
        db(spectrum(&heard[part * SAMPLES..][..SAMPLES])[bin] / 0.5)
    };

    let reacted = level(rig(), &other, 1);
    assert!((reacted + 6.0).abs() < 0.1, "{reacted} dB");
    // With the short release of the others, nothing would be left after this third of a second.
    let left = level(rig(), &other, 5);
    assert!((-6.0..-5.0).contains(&left), "{left} dB");
    // It does not hear the sound itself.
    let alone = level(rig(), &vec![0.0; 6 * SAMPLES], 5);
    assert!(alone.abs() < 1e-9, "{alone} dB");
    // 4 dB over a higher threshold, 4 to 1 takes 3 away.
    let higher = rig().with(equalizer::THRESHOLD.at(1), Decibels(-10.0));
    let reacted = level(higher, &other, 1);
    assert!((reacted + 3.0).abs() < 0.1, "{reacted} dB");
    // With the longest attack, little has happened in the first 85 ms.
    let slower = rig().with(equalizer::ATTACK.at(1), Seconds(0.5));
    let reacted = level(slower, &other, 0);
    assert!((-1.5..-0.1).contains(&reacted), "{reacted} dB");
}

#[test]
fn a_reaction_takes_its_time_at_every_rate() {
    for hz in [48_000, 96_000] {
        let cycle = usize::try_from(hz / 1_000).expect("a small number");
        // Half a second of the sound, whose level moves nothing. The other one is loud for 300 ms.
        let own: Vec<_> = (0..500 * cycle)
            .map(|place| 0.1 * sine(1, cycle, place))
            .collect();
        let mut other: Vec<_> = own.iter().map(|sample| 5.0 * sample).collect();
        other[300 * cycle..].fill(0.0);
        // What the band does to it in one millisecond, in decibels.
        let level = |attack: f64, ms: usize| {
            let rig = reacting(hz, Kind::Bell, 4.0)
                .with(equalizer::EXTERNAL, true)
                .with(equalizer::ATTACK, Seconds(attack))
                .with(equalizer::RELEASE, Seconds(0.1));
            let sounds = [&own, &other].map(std::slice::from_ref);
            let heard = &rig.run(&sounds).sound[0][ms * cycle..][..cycle];
            db(heard.iter().map(|one| one.abs()).fold(0.0, math::max) / 0.1)
        };
        // 63% of the 9 dB. The level itself takes some milliseconds before that.
        let attack = level(0.05, 53) / -9.0;
        assert!((attack - 0.632).abs() < 0.04, "{hz} Hz: {attack}");
        // The release goes by the time between two points, long after the end of a short attack.
        let release = level(0.005, 460) / level(0.005, 360);
        assert!((release - 0.368).abs() < 0.01, "{hz} Hz: {release}");
    }
}

#[test]
fn a_band_that_stops_reacting_forgets_its_reaction() {
    let tone = |place| 0.5 * sine(1, 48, place);
    let sound = [(0..9_600).map(tone).collect::<Vec<_>>()];
    let heard = |from: f64| {
        let rig = reacting(48_000, Kind::Bell, from).with(equalizer::RELEASE, Seconds(5.0));
        let send = |step: usize, time, control: &mut ControlSide<f64>| {
            let ratio = match step {
                100 => 1.0,
                150 => 1.5,
                _ => return,
            };
            let sent = control.send_value(NODE, equalizer::RATIO, time, Plain(ratio));
            sent.expect("it fits");
        };
        rig.run_with(&[&sound, &sound], send).sound[0][150 * 32..].to_vec()
    };
    // After some time without a reaction, it makes no difference that there was one before.
    let steps = heard(20.0).into_iter().zip(heard(1.0));
    let most = steps.map(|(one, other)| (one - other).abs());
    let most = most.fold(0.0, math::max);
    assert!(most < 1e-6, "{most}");
}

#[test]
fn a_reaction_stays_within_its_range_and_is_let_go_at_once() {
    for (ratio, expected) in [(4.0, -3.0), (0.5, 3.0)] {
        let rig = reacting(48_000, Kind::Bell, ratio)
            .with(equalizer::RANGE, Decibels(3.0))
            .with(equalizer::RELEASE, Seconds(0.1));
        let (_, level) = tone(&rig, 48_000, 1_000.0);
        assert!((level - expected).abs() < 0.01, "{ratio}: {level} dB");
        // A tone that gets quiet after 200 ms, and how much is left of the reaction 100 ms later.
        let tone = |place| {
            let level = if place < 9_600 { 0.5 } else { 0.01 };
            level * sine(1, 48, place)
        };
        let sound = [(0..19_200).map(tone).collect::<Vec<_>>()];
        let heard = &rig.run(&[&sound, &sound]).sound[0][14_400..14_448];
        let left = db(heard.iter().copied().fold(0.0, math::max) / 0.01) / expected;
        assert!((0.3..0.5).contains(&left), "{ratio}: {left}");
    }
}

#[test]
fn a_range_that_shrinks_holds_at_once_whatever_the_release_is() {
    let bin = bin(1_000.0 / 48_000.0, SAMPLES);
    let sound = (0..4 * SAMPLES).map(|place| 0.5 * sine(bin, SAMPLES, place));
    let sound = [sound.collect::<Vec<_>>()];
    for (ratio, expected) in [(4.0, -2.0), (0.5, 2.0)] {
        let rig = reacting(48_000, Kind::Bell, ratio).with(equalizer::RELEASE, Seconds(5.0));
        let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
            if step == 3 * SAMPLES / 32 - 20 {
                let sent = control.send_value(NODE, equalizer::RANGE, time, Decibels(2.0));
                sent.expect("it fits");
            }
        });
        let level = db(spectrum(&heard.sound[0][3 * SAMPLES..])[bin] / 0.5);
        assert!((level - expected).abs() < 0.05, "{ratio}: {level} dB");
    }
}

/// The filters in front of the level raise a narrow band by up to 40 dB. What takes that away has to
/// move with them. They themselves take a few milliseconds to follow.
#[test]
fn a_reaction_stays_while_its_band_gets_wider_or_narrower() {
    let tone = bin(1_000.0 / 48_000.0, SAMPLES);
    let sound = (0..4 * SAMPLES).map(|place| 0.5 * sine(tone, SAMPLES, place));
    let sound = [sound.collect::<Vec<_>>()];
    for (from, to) in [(0.2, 10.0), (10.0, 0.2)] {
        let rig = reacting(48_000, Kind::Bell, 4.0)
            .with(equalizer::Q, Plain(from))
            .with(equalizer::ATTACK, Seconds(0.001));
        let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
            if step == 300 {
                let sent = control.send_value(NODE, equalizer::Q, time, Plain(to));
                sent.expect("it fits");
            }
        });
        for part in heard.sound[0][250 * 32..].chunks_exact(96) {
            let level = db(part.iter().map(|one| one.abs()).fold(0.0, math::max) / 0.5);
            assert!((-15.0..-6.0).contains(&level), "{from} to {to}: {level} dB");
        }
    }
}

#[test]
fn a_band_reacts_to_another_sound_when_told() {
    let make = |hertz: f64, level: f64| {
        let bin = bin(hertz / 48_000.0, SAMPLES);
        let sound = (0..4 * SAMPLES).map(|place| level * sine(bin, SAMPLES, place));
        [sound.collect::<Vec<_>>()]
    };
    let (own, other) = (make(1_000.0, 0.01), make(1_000.0, 0.5));
    let level = |is_external: bool| {
        let rig = reacting(48_000, Kind::Bell, 4.0).with(equalizer::EXTERNAL, is_external);
        let heard = &rig.run(&[&own, &other]).sound[0][3 * SAMPLES..];
        db(spectrum(heard)[bin(1_000.0 / 48_000.0, SAMPLES)] / 0.01)
    };
    assert!(level(false).abs() < 1e-9);
    assert!((level(true) + 9.0).abs() < 0.1);
}

#[test]
fn a_band_reacts_to_a_sidechain_in_any_layout() {
    let samples = 2 * SAMPLES;
    let make = |channels: usize, level: f64| {
        let place = bin(1_000.0 / 48_000.0, SAMPLES);
        let tone = (0..samples).map(|index| level * sine(place, SAMPLES, index));
        // Only the last channel is loud.
        let mut sound = vec![vec![0.0; samples]; channels];
        sound[channels - 1] = tone.collect::<Vec<_>>();
        sound
    };
    let heard = |layout: Layout, other: Layout| {
        let channels = layout.channels().len();
        let own = make(channels, 0.01);
        let sidechain = make(other.channels().len(), 0.5);
        let rig = Rig::<f64>::new::<Equalizer>(48_000, layout)
            .hears(equalizer::SIDECHAIN, other)
            .set(equalizer::BANDS, 1)
            .with(equalizer::FREQUENCY, Hertz(1_000.0))
            .with(equalizer::THRESHOLD, Decibels(-40.0))
            .with(equalizer::RATIO, Plain(4.0))
            .with(equalizer::EXTERNAL, true);
        let mut heard = rig.run(&[&own, &sidechain]).sound;
        assert_eq!(heard.len(), channels);
        heard.remove(channels - 1)
    };
    let same = heard(Layout::mono(), Layout::mono());
    let loudest = same[SAMPLES..]
        .iter()
        .fold(0.0, |most, one| math::max(one.abs(), most));
    assert!(loudest < 0.005, "{loudest}");
    assert_eq!(heard(Layout::mono(), Layout::surround_5_1()), same);
    assert_eq!(heard(Layout::stereo(), Layout::mono()), same);
}

/// Loud bass for the subwoofer must not take bass from the front.
#[test]
fn low_effects_steer_no_band_but_follow_it() {
    let bass = |level: f64| {
        let place = bin(60.0 / 48_000.0, SAMPLES);
        let tone = (0..5 * SAMPLES).map(|index| level * sine(place, SAMPLES, index));
        tone.collect::<Vec<_>>()
    };
    let low_effects = 3;
    for is_external in [false, true] {
        // What the band does to each channel while the sound that steers it has these levels.
        let gains = |in_low_effects: f64, in_others: f64| {
            let mut loud = vec![bass(in_others); 6];
            loud[low_effects] = bass(in_low_effects);
            let own = if is_external {
                vec![bass(0.01); 6]
            } else {
                loud.clone()
            };
            let rig = Rig::<f64>::new::<Equalizer>(48_000, Layout::surround_5_1())
                .set(equalizer::BANDS, 1)
                .with(equalizer::FREQUENCY, Hertz(60.0))
                .with(equalizer::THRESHOLD, Decibels(-18.0))
                .with(equalizer::RATIO, Plain(4.0))
                .with(equalizer::EXTERNAL, is_external);
            let heard = rig.run(&[&own, &loud]).sound;
            let channels = heard.iter().zip(&own);
            let level = |sound: &Vec<f64>| {
                db(spectrum(&sound[4 * SAMPLES..])[bin(60.0 / 48_000.0, SAMPLES)])
            };
            let gains = channels.map(|(heard, own)| level(heard) - level(own));
            gains.collect::<Vec<_>>()
        };
        for gain in gains(1.0, 0.01) {
            assert!(gain.abs() < 1e-9, "external: {is_external}: {gain} dB");
        }
        // At -6 dB, a tone is 12 dB over the threshold. Of those, 4 to 1 leaves 3.
        for gain in gains(0.01, 0.5) {
            assert!(
                (gain + 9.0).abs() < 0.1,
                "external: {is_external}: {gain} dB"
            );
        }
    }
}

#[test]
fn false_tones_stay_below_100_db() {
    for hz in [44_100, 192_000] {
        for hertz in [50.0, 1_000.0, 19_000.0] {
            for kind in [Kind::Bell, Kind::HighShelf] {
                let rig = reacting(hz, kind, 4.0)
                    .with(equalizer::FREQUENCY, Hertz(hertz))
                    .with(equalizer::GAIN, Decibels(12.0));
                let (heard, _) = tone(&rig, hz, hertz);
                let level = false_tones(&heard, bin(hertz / f64::from(hz), SAMPLES));
                assert!(level < -100.0, "{hertz} of {hz} Hz: {level} dB");
            }
        }
    }
}

/// As people mix while they listen in *draft*, a band must not bend bass there either.
#[test]
fn a_reaction_bends_no_bass() {
    let session = Session::new(rate(48_000)).with_profile(Profile::draft());
    let tone = bin(40.0 / 48_000.0, SAMPLES);
    let rig = Rig::<f64>::in_session::<Equalizer>(session, Layout::mono())
        .set(equalizer::BANDS, 1)
        .with(equalizer::FREQUENCY, Hertz(40.0))
        .with(equalizer::THRESHOLD, Decibels(-18.0))
        .with(equalizer::RATIO, Plain(4.0));
    let sound = (0..18 * SAMPLES).map(|place| sine(tone, SAMPLES, place));
    let sound = [sound.collect::<Vec<_>>()];
    let heard = rig.run(&[&sound, &sound]).sound.remove(0);
    let spectrum = spectrum(&heard[17 * SAMPLES..]);
    assert!(spectrum[tone] < 0.5, "it reacts");
    let harmonics = (2..20).map(|harmonic| spectrum[harmonic * tone]);
    let level = db(harmonics.fold(0.0, math::max) / spectrum[tone]);
    assert!(level < -100.0, "{level} dB");
}

/// The lowest tone and the shortest times are the hardest for a level that stands still.
#[test]
fn a_fast_reaction_bends_not_even_the_lowest_tone() {
    const HERTZ: f64 = 20.0;
    for hz in [44_100, 192_000] {
        let rig = single(hz)
            .with(equalizer::FREQUENCY, Hertz(HERTZ))
            .with(equalizer::THRESHOLD, Decibels(-24.0))
            .with(equalizer::RATIO, Plain(4.0))
            .with(equalizer::ATTACK, Seconds(0.001))
            .with(equalizer::RELEASE, Seconds(0.01));
        let wave = |hertz: f64, place: usize| {
            math::sin(TAU * (hertz * number(place) / f64::from(hz)).fract())
        };
        // A second holds whole cycles of the tone and of all its harmonics.
        let second = usize::try_from(hz).expect("a small number");
        let samples = (2 * second).next_multiple_of(rig.step());
        let sound: Vec<_> = (0..samples).map(|place| 0.5 * wave(HERTZ, place)).collect();
        let sound = [sound];
        let heard = rig.run(&[&sound, &sound]).sound.remove(0);
        let heard = &heard[samples - second..];
        let level = |hertz: f64| {
            let sums = heard.iter().enumerate().map(|(place, sample)| {
                let angle = TAU * (hertz * number(place) / f64::from(hz)).fract();
                (sample * math::sin(angle), sample * math::cos(angle))
            });
            let (sine, cosine) =
                sums.fold((0.0, 0.0), |sums, one| (sums.0 + one.0, sums.1 + one.1));
            2.0 * (sine * sine + cosine * cosine).sqrt() / number(second)
        };
        let own = level(HERTZ);
        assert!(own < 0.25, "it reacts");
        let harmonics = (2..10).map(|harmonic| level(HERTZ * f64::from(harmonic)));
        let harmonics = db(harmonics.fold(0.0, math::max) / own);
        assert!(harmonics < -65.0, "at {hz} Hz: {harmonics} dB");
    }
}

/// The loudest tick in the pad when one value of a single band changes, at one time or another.
fn tick_of<T: ParameterType + Copy>(rig: &Rig<f64>, hz: u32, key: Key<T>, value: T) -> f64 {
    let step = rig.step();
    let sound = [pad(hz, 400 * step)];
    let ticks = [150, 155, 160, 165].map(|at| {
        let heard = rig.run_with(&[&sound, &sound], |number, time, control| {
            if number == at {
                let sent = control.send_value(NODE, key, time, value);
                sent.expect("it fits");
            }
        });
        tick(&heard.sound[0], hz, 140 * step)
    });
    ticks.into_iter().fold(f64::NEG_INFINITY, math::max)
}

#[test]
fn a_band_that_is_switched_on_begins_without_a_tick() {
    // Whether another band is on or not.
    for bands in [1, 2] {
        let rig = Rig::new::<Equalizer>(48_000, Layout::mono())
            .set(equalizer::BANDS, bands)
            .with(equalizer::KIND, Kind::HighShelf)
            .with(equalizer::GAIN, Decibels(18.0))
            .with(equalizer::FREQUENCY, Hertz(200.0))
            .with(equalizer::ON, false);
        let tick = tick_of(&rig, 48_000, equalizer::ON, true);
        assert!(tick < -50.0, "{bands} bands: {tick} dB");
    }
}

/// The bell that reaches highest is the hardest one.
#[test]
fn a_band_that_leaps_makes_no_tick() {
    for hz in [44_100, 192_000] {
        let rig = |hertz: f64, q: f64| {
            single(hz)
                .with(equalizer::GAIN, Decibels(18.0))
                .with(equalizer::FREQUENCY, Hertz(hertz))
                .with(equalizer::Q, Plain(q))
        };
        for (from, to) in [(100.0, 1_000.0), (40_000.0, 10.0)] {
            for q in [0.1, 0.7, 10.0] {
                let tick = tick_of(&rig(from, q), hz, equalizer::FREQUENCY, Hertz(to));
                assert!(tick < -50.0, "{from} to {to} Hz at {q}: {tick} dB");
            }
        }
        for (from, to) in [(0.1, 10.0), (10.0, 0.1)] {
            // On both tones of the pad.
            for hertz in [110.0, 331.0] {
                let tick = tick_of(&rig(hertz, from), hz, equalizer::Q, Plain(to));
                assert!(tick < -50.0, "a q of {from} to {to}: {tick} dB");
            }
        }
    }
}

#[test]
fn a_band_that_leaps_soon_arrives() {
    let samples = 220 * 32;
    let ms = |ms: usize| 48 * ms;
    // Which tone, and what leaps. Another width shows an octave beside the band.
    let level = |hertz: usize, start: (f64, f64), end: (f64, f64)| {
        let sound = [(0..samples)
            .map(|place| 0.1 * sine(hertz / 125, 384, place))
            .collect::<Vec<_>>()];
        let rig = single(48_000)
            .with(equalizer::GAIN, Decibels(12.0))
            .with(equalizer::FREQUENCY, Hertz(start.0))
            .with(equalizer::Q, Plain(start.1));
        let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
            if step == 100 {
                let sent = control.send_value(NODE, equalizer::FREQUENCY, time, Hertz(end.0));
                sent.expect("it fits");
                let sent = control.send_value(NODE, equalizer::Q, time, Plain(end.1));
                sent.expect("it fits");
            }
        });
        let late = &heard.sound[0][100 * 32 + ms(60)..][..384];
        let power = late.iter().map(|one| one * one).sum::<f64>() / 384.0;
        db((2.0 * power).sqrt() / 0.1)
    };
    // Six octaves up and down.
    for (from, to) in [(125.0, 8_000), (8_000.0, 125), (16_000.0, 250)] {
        #[expect(clippy::cast_precision_loss, reason = "a small number")]
        let level = level(to, (from, 1.0), (to as f64, 1.0));
        assert!((level - 12.0).abs() < 0.2, "{from} to {to} Hz: {level} dB");
    }
    // Both ways to another width, beside 1 kHz.
    let [wide, narrow] = [0.5, 4.0].map(|q| level(2_000, (1_000.0, q), (1_000.0, q)));
    for (from, to, expected) in [(0.5, 4.0, narrow), (4.0, 0.5, wide)] {
        let level = level(2_000, (1_000.0, from), (1_000.0, to));
        assert!((level - expected).abs() < 0.2, "{from} to {to}: {level} dB");
    }
}

/// A short control step brings a leap no sooner, as it would tick then.
#[test]
fn a_band_that_leaps_takes_as_long_in_a_short_control_step() {
    const LENGTH: usize = 512;
    for (hz, step) in [
        (48_000, 1),
        (48_000, 8),
        (48_000, 32),
        (44_100, 32),
        (192_000, 4),
        (192_000, 128),
        (8_000, 8),
    ] {
        let session = Session::new(rate(hz));
        let session = session.with_step(ControlStep::new(step).expect("a power of two"));
        let band = Rig::<f64>::in_session::<Equalizer>(session, Layout::mono())
            .set(equalizer::BANDS, 1)
            .with(equalizer::GAIN, Decibels(12.0))
            .with(equalizer::FREQUENCY, Hertz(50.0));
        // Five octaves, which end at the pitch that sounds.
        let samples = (hz as usize).next_multiple_of(LENGTH);
        let sound = [(0..samples)
            .map(|place| 0.1 * math::sin(TAU * 1_600.0 * number(place) / f64::from(hz)))
            .collect::<Vec<_>>()];
        let at = (samples / 2).next_multiple_of(LENGTH);
        let heard = band.run_with(&[&sound, &sound], |number, time, control| {
            if number * band.step() == at {
                let sent = control.send_value(NODE, equalizer::FREQUENCY, time, Hertz(1_600.0));
                sent.expect("it fits");
            }
        });
        let level = |ms: usize| {
            let from = at + ms * hz as usize / 1_000;
            let sound = &heard.sound[0][from..from + hz as usize / 200];
            let power = sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len());
            db((2.0 * power).sqrt() / 0.1)
        };
        let (soon, late) = (level(5), level(50));
        assert!(soon < 8.0, "{hz} Hz, steps of {step}: {soon} dB");
        assert!(
            (late - 12.0).abs() < 0.2,
            "{hz} Hz, steps of {step}: {late} dB"
        );
    }
}

#[test]
fn a_change_of_kind_lets_nothing_else_through() {
    // Noise loses its highs before, after, and also while one high cut fades into the other.
    let sound = [noise::<f64>(300 * 32)];
    let rig = single(48_000)
        .with(equalizer::KIND, Kind::HighCut24)
        .with(equalizer::FREQUENCY, Hertz(200.0));
    let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
        let kind = match step {
            100 => Kind::HighCut12,
            200 => Kind::HighCut24,
            _ => return,
        };
        let sent = control.send_value(NODE, equalizer::KIND, time, kind);
        sent.expect("it fits");
    });
    let highs = tick(&heard.sound[0], 48_000, 50 * 32);
    let whole = tick(&sound[0], 48_000, 50 * 32);
    // At 4 kHz the gentler one takes away 52 dB.
    assert!(highs < whole - 45.0, "{highs} dB of {whole}");
}

#[test]
fn a_fade_takes_as_long_at_every_rate() {
    for hz in [48_000, 96_000] {
        let rig = single(hz).with(equalizer::GAIN, Decibels(12.0));
        let step = rig.step();
        let sound = [noise::<f64>(150 * step)];
        let heard = rig.run_with(&[&sound, &sound], |number, time, control| {
            if number == 100 {
                let sent = control.send_value(NODE, equalizer::ON, time, false);
                sent.expect("it fits");
            }
        });
        let same = heard.sound[0].iter().zip(&sound[0]).rev();
        let same = same.take_while(|(heard, sound)| heard.to_bits() == sound.to_bits());
        let same = same.count();
        // 10 ms are 15 control steps.
        let end = (150 * step - same).div_ceil(step);
        assert_eq!(end, 115, "{hz} Hz");
    }
}

/// Whatever changes while nothing is heard of a band has no way to go.
#[test]
fn a_band_begins_where_its_parameters_are() {
    let first = |is_on: bool, kind: Kind, hertz: f64| {
        single(48_000)
            .with(equalizer::ON, is_on)
            .with(equalizer::KIND, kind)
            .with(equalizer::FREQUENCY, Hertz(hertz))
            .with(equalizer::GAIN, Decibels(12.0))
    };
    let mut sound = noise::<f64>(200 * 32);
    // Changes in silence, before the sound begins.
    sound[..100 * 32].fill(0.0);
    let sound = [sound];
    let changed =
        first(true, Kind::LowCut24, 5_000.0).run_with(&[&sound, &sound], |step, time, control| {
            if step == 50 {
                let sent = control.send_value(NODE, equalizer::KIND, time, Kind::Bell);
                sent.expect("it fits");
                let sent = control.send_value(NODE, equalizer::FREQUENCY, time, Hertz(200.0));
                sent.expect("it fits");
            }
        });
    let same = first(true, Kind::Bell, 200.0).run(&[&sound, &sound]);
    assert_eq!(changed.sound, same.sound);
    // That is so from the first sample on. A high cut does not let the beginning of a sound through.
    let dull = first(true, Kind::HighCut24, 100.0).run(&[&sound, &sound]);
    let begins = &dull.sound[0][100 * 32..101 * 32];
    let highest = begins.iter().map(|one| one.abs()).fold(0.0, math::max);
    assert!(highest < 0.01, "{highest}");

    // A band that leaps in the moment in which it is switched on.
    let sound = [noise::<f64>(200 * 32)];
    let switched_on = |rig: Rig<f64>| {
        let send = |step: usize, time, control: &mut ControlSide<f64>| {
            if step == 100 {
                let sent = control.send_value(NODE, equalizer::ON, time, true);
                sent.expect("it fits");
                let sent = control.send_value(NODE, equalizer::FREQUENCY, time, Hertz(200.0));
                sent.expect("it fits");
            }
        };
        rig.run_with(&[&sound, &sound], send).sound
    };
    let [leapt, stayed] = [5_000.0, 200.0].map(|hertz| first(false, Kind::Bell, hertz));
    assert_eq!(switched_on(leapt), switched_on(stayed));
}

#[test]
fn a_narrow_band_rings_on_after_the_sound() {
    let rig = single(48_000)
        .with(equalizer::FREQUENCY, Hertz(50.0))
        .with(equalizer::GAIN, Decibels(18.0))
        .with(equalizer::Q, Plain(10.0));
    let mut sound = vec![0.0; 48_000];
    for (place, sample) in sound.iter_mut().enumerate().take(24_000) {
        *sample = sine(1, 960, place);
    }
    let sound = [sound];
    let heard = &rig.run(&[&sound, &sound]).sound[0];
    let level = |at: usize| {
        let cycle = heard[at..at + 960].iter().map(|one| one.abs());
        db(cycle.fold(0.0, math::max))
    };
    // Its poles let it fall by 27.3 dB / Q with each cycle, where the root of the gain makes the Q of
    // a bell that raises so much higher.
    let expected = 10.0 * 27.3 / (10.0 * math::db_to_gain(9.0));
    let fall = level(24_000 + 960) - level(24_000 + 11 * 960);
    assert!((fall - expected).abs() < 0.1, "{fall} dB");
}

/// Between two kinds, and to nothing, there is no way without a jump. So the band has to fade.
#[test]
fn another_kind_and_switching_off_leave_no_step() {
    let samples = 256 * 32;
    let sound = [(0..samples)
        .map(|place| sine(1, samples, place))
        .collect::<Vec<_>>()];
    let first = single(48_000).with(equalizer::GAIN, Decibels(12.0));
    let heard = first.run_with(&[&sound, &sound], |step, time, control| {
        let sent = match step {
            // Over the crest of the wave, where the low cut lets nothing through.
            30 => control.send_value(NODE, equalizer::KIND, time, Kind::LowCut12),
            // One change comes while the other one goes on.
            80 => control.send_value(NODE, equalizer::KIND, time, Kind::HighCut24),
            90 => control.send_value(NODE, equalizer::KIND, time, Kind::LowCut24),
            200 => control.send_value(NODE, equalizer::ON, time, false),
            _ => return,
        };
        sent.expect("it fits");
    });
    let heard = &heard.sound[0];
    let steps = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    let step = steps.fold(0.0, math::max);
    // From full scale to nothing in 10 ms takes 0.0021 for each sample, besides what the wave does.
    assert!(step < 0.004, "{step}");
    // In the end the low cut has taken away the wave, and then it is gone.
    assert!(heard[150 * 32..199 * 32].iter().all(|one| one.abs() < 1e-3));
    assert_eq!(heard[220 * 32..], sound[0][220 * 32..]);
}

/// A narrow bell rings loudly when it becomes a shelf, 100 ms into the sound.
fn bell_that_becomes_a_shelf() -> Rig<f64> {
    single(48_000)
        .with(equalizer::Q, Plain(10.0))
        .with(equalizer::GAIN, Decibels(12.0))
}

/// A tone where that bell rings, for 200 ms, and then a second of the same at another level.
fn tone_and_then(level: f64) -> [Vec<f64>; 1] {
    let tone =
        (0..57_600).map(|place| sine(1, 48, place) * if place < 9_600 { 1.0 } else { level });
    [tone.collect()]
}

fn send_kind(control: &mut ControlSide<f64>, time: Flicks, kind: Kind) {
    let sent = control.send_value(NODE, equalizer::KIND, time, kind);
    sent.expect("it fits");
}

#[test]
fn a_band_rests_although_the_kind_that_has_gone_still_rang() {
    let sound = tone_and_then(0.0);
    let heard = bell_that_becomes_a_shelf().run_with(&[&sound, &sound], |step, time, control| {
        if step == 150 {
            send_kind(control, time, Kind::LowShelf);
        }
    });
    assert!(heard.awake < 28_800, "{}", heard.awake);
}

#[test]
fn a_kind_that_comes_back_has_forgotten_the_past() {
    // So quiet that a rest of the past would stand out, but no silence, in which all is forgotten.
    let sound = tone_and_then(1e-9);
    let heard =
        bell_that_becomes_a_shelf().run_with(&[&sound, &sound], |step, time, control| match step {
            150 => send_kind(control, time, Kind::LowShelf),
            900 => send_kind(control, time, Kind::Bell),
            _ => {}
        });
    let highest = heard.sound[0][900 * 32..].iter().map(|one| one.abs());
    let highest = highest.fold(0.0, math::max);
    assert!(highest < 1e-7, "{highest}");
}

#[test]
fn a_bell_that_swings_leaves_few_false_tones() {
    // As a wah does: 12 dB, over an octave.
    let rig = single(48_000)
        .with(equalizer::Q, Plain(2.0))
        .with(equalizer::GAIN, Decibels(12.0));
    let samples = 48_000 + 4 * SAMPLES;
    for (swings, most) in [(1.0, -115.0), (5.0, -80.0)] {
        for hertz in [1_000.0, 5_000.0] {
            let bin = bin(hertz / 48_000.0, SAMPLES);
            let sound = [(0..samples)
                .map(|place| sine(bin, SAMPLES, place))
                .collect::<Vec<_>>()];
            let heard = rig.run_with(&[&sound, &sound], |step, time, control| {
                let turn = swings * number(step) / 1_500.0;
                let octaves = 0.5 * math::sin(TAU * turn);
                let hertz = Hertz(hertz * 1.2 * math::exp2(octaves));
                let sent = control.send_value(NODE, equalizer::FREQUENCY, time, hertz);
                sent.expect("it fits");
            });
            let level = far_tones(&heard.sound[0][48_000..], 48_000, 4 * bin);
            assert!(
                level < most,
                "{hertz} Hz, {swings} times a second: {level} dB"
            );
        }
    }
}

/// Plays what comes in once, and nothing after it.
struct Once(Vec<f64>, Vec<f64>);

impl AudioIo<f64> for Once {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f64>) -> usize {
        let count = sound.frames().min(self.0.len());
        for sound in sound.channels_mut() {
            sound[..count].copy_from_slice(&self.0[..count]);
        }
        self.0.drain(..count);
        count
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f64>) {
        self.1.extend(sound.channel(0).unwrap_or_default());
    }
}

/// In a short loop it computes parts of a control step, and its input can fall silent between two of
/// them. Then the filters ring on in the second one.
#[test]
fn its_input_can_fall_silent_within_a_control_step() {
    const STEP: usize = 32;
    let [source, late, mix, node, back, sink] = [1, 2, 3, 4, 5, 6].map(NodeId::new);
    let heard = |length: usize| {
        // It makes what leads to the equalizer late, by one and a half control steps.
        let compressor =
            NodeSpec::new(compressor::NAME).with_setting(compressor::LOOK_AHEAD, Seconds(0.001));
        let bell = NodeSpec::new(equalizer::NAME)
            .with_setting(equalizer::BANDS, 1)
            .with_value(equalizer::GAIN, Decibels(12.0));
        let length = u32::try_from(length).expect("a small number");
        let loop_delay = NodeSpec::new(loop_delay::NAME).with_setting(loop_delay::LENGTH, length);
        let mut graph = Graph::default();
        graph.nodes.extend([
            (source, NodeSpec::new(nodes::source::NAME)),
            (late, compressor),
            (mix, NodeSpec::new(basic::mix::NAME)),
            (node, bell),
            (back, loop_delay),
            (sink, NodeSpec::new(nodes::sink::NAME)),
        ]);
        let inputs = basic::mix::IN;
        let edges = [
            Edge::new((source, equalizer::OUT), (node, equalizer::IN)),
            Edge::new((source, equalizer::OUT), (late, equalizer::IN)),
            Edge::new((late, equalizer::OUT), (mix, inputs.at(0))),
            // No band listens there, but it makes a loop.
            Edge::new((mix, equalizer::OUT), (node, equalizer::SIDECHAIN)),
            Edge::new((node, equalizer::OUT), (back, loop_delay::IN)),
            Edge::new((back, loop_delay::OUT), (mix, inputs.at(1))),
            Edge::new((node, equalizer::OUT), (sink, equalizer::IN)),
        ];
        graph.edges = (100..).map(EdgeId::new).zip(edges).collect();
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        let core = Core::new(session, tonemill_nodes::registry::<f64>());
        let (_control, mut audio) = core.start(&graph).expect("a graph that can be");
        // After the fades at the start, and up to the end of a control step.
        let mut sound = vec![0.0; 80 * STEP];
        sound[80 * STEP - 16..].fill(1.0);
        let mut device = Once(sound, Vec::new());
        for _ in 0..120 {
            audio.compute(STEP, &mut device);
        }
        device.1
    };
    let [whole, cut] = [STEP, STEP / 2].map(heard);
    let loudest = whole.iter().copied().fold(0.0, math::max);
    assert!(loudest > 1.0, "{loudest}");
    let mut pairs = whole.iter().zip(&cut);
    assert_eq!(
        pairs.position(|(one, other)| one.to_bits() != other.to_bits()),
        None
    );
}

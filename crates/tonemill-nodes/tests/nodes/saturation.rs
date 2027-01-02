//! The saturation: curves, levels and false tones.

use tonemill_core::node::Session;
use tonemill_core::profile::{Fidelity, Profile};
use tonemill_core::unit::{Decibels, Plain, Ratio};
use tonemill_core::{ControlStep, Layout, Sample, SampleRate, math};
use tonemill_nodes::saturation::{self, Curve, Saturation};
use tonemill_nodes::tools::{ChangeOversampler, Factor};

use crate::rig::{NODE, Rig};
use crate::support::{bin, db, false_tones_beside, noise, number, sine, spectrum};

const SAMPLES: usize = 4_096;
const CURVES: [Curve; 3] = [Curve::Soft, Curve::Cubic, Curve::Hard];

/// What a sound becomes, but for a constant part.
fn bent(curve: Curve, drive: f64, bias: f64, sound: f64) -> f64 {
    let drive = math::db_to_gain(drive);
    let x = drive * sound + bias;
    let bent = match curve {
        Curve::Soft => x / (1.0 + x * x).sqrt(),
        Curve::Cubic if x.abs() >= 1.5 => x.signum(),
        Curve::Cubic => x - 4.0 / 27.0 * x * x * x,
        Curve::Hard => math::clamp(x, -1.0, 1.0),
        _ => panic!("a curve without a test"),
    };
    // The hard curve is all there is, whatever the drive.
    let straight = if curve == Curve::Hard {
        0.0
    } else {
        1.0 / (drive * drive)
    };
    straight * sound + (1.0 - straight) * bent
}

/// A node at 48 kHz that raises the rate only as much as its levels need.
fn quick() -> Rig<f64> {
    quick_in(Layout::mono())
}

fn quick_in(layout: Layout) -> Rig<f64> {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let profile = Profile::render().with_oversampling(8);
    Rig::in_session::<Saturation>(
        Session::new(rate).with_profile(profile.expect("a factor that can be")),
        layout,
    )
}

/// In mono, with control steps of so many samples.
fn quick_in_steps(step: usize) -> Rig<f64> {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let profile = Profile::render().with_oversampling(8);
    let session = Session::new(rate)
        .with_profile(profile.expect("a factor that can be"))
        .with_step(ControlStep::new(step).expect("a power of two"));
    Rig::in_session::<Saturation>(session, Layout::mono())
}

/// The end of what comes out, after `wait` samples.
fn settled(rig: &Rig<f64>, sound: impl Fn(usize) -> f64, wait: usize) -> Vec<f64> {
    let wait = wait.next_multiple_of(SAMPLES);
    let sound = vec![(0..wait + SAMPLES).map(sound).collect()];
    rig.run(&[&sound]).sound[0][wait..].to_vec()
}

/// Without a drive every bit passes, also after there was one, once `settled` more samples have
/// passed.
fn check_neutral<S: Sample>(layout: Layout, curve: Curve, bias: f64, settled: usize) {
    let channels = layout.channels().len();
    let rig = Rig::new::<Saturation>(44_100, layout)
        .with(saturation::BIAS, Plain(bias))
        .with(saturation::CURVE, curve);
    let (latency, step) = (rig.latency(), rig.step());
    let neutral = 61 * step + 2 * latency + settled;
    let samples = neutral + 500;
    let mut sound = noise::<S>(channels * samples);
    if curve == Curve::Hard {
        // It cuts what is above full scale, also between the samples.
        for sample in &mut sound {
            *sample *= S::from_f64(0.4);
        }
    }
    let sound: Vec<_> = sound.chunks(samples).map(<[S]>::to_vec).collect();
    let heard = rig.run_with(&[&sound], |number, time, control| {
        let drive = match number {
            40 => 12.0,
            60 => 0.0,
            _ => return,
        };
        let sent = control.send_value(NODE, saturation::DRIVE, time, Decibels(drive));
        sent.expect("it fits");
    });
    for (heard, sound) in heard.sound.iter().zip(&sound) {
        assert!(heard[..latency].iter().all(|sample| *sample == S::ZERO));
        assert_eq!(heard[latency..40 * step], sound[..40 * step - latency]);
        assert_ne!(heard[50 * step], sound[50 * step - latency]);
        assert_eq!(
            heard[neutral..samples],
            sound[neutral - latency..samples - latency]
        );
    }
}

#[test]
fn without_a_drive_every_bit_passes() {
    check_neutral::<f32>(Layout::surround_5_1(), Curve::Soft, 0.0, 0);
    check_neutral::<f32>(Layout::mono(), Curve::Hard, 0.0, 0);
    check_neutral::<f64>(Layout::mono(), Curve::Hard, 0.0, 0);
    // What a bias added takes its time to vanish.
    check_neutral::<f64>(Layout::mono(), Curve::Cubic, 0.5, 60_000);
}

#[test]
fn each_curve_bends_as_it_says() {
    let tone = bin(1_000.0 / 48_000.0, SAMPLES);
    let sound = |place| 0.7 * sine(tone, SAMPLES, place);
    for curve in CURVES {
        for (drive, bias) in [(18.0, 0.0), (9.0, 0.6), (6.0, -1.0)] {
            let rig = quick()
                .with(saturation::CURVE, curve)
                .with(saturation::DRIVE, Decibels(drive))
                .with(saturation::BIAS, Plain(bias))
                .with(saturation::KEEP_LEVEL, false);
            let heard = spectrum(&settled(
                &rig,
                sound,
                if bias == 0.0 { 1_024 } else { 24_000 },
            ));
            let wanted: Vec<_> = (0..SAMPLES)
                .map(|place| bent(curve, drive, bias, sound(place)))
                .collect();
            let wanted = spectrum(&wanted);
            // The constant part is gone, and all harmonics are there.
            assert!(db(heard[0]) < -90.0, "{curve:?}: {}", db(heard[0]));
            for harmonic in 1..8 {
                let [heard, wanted] = [&heard, &wanted].map(|sound| sound[harmonic * tone]);
                assert!(
                    (heard - wanted).abs() < 5e-4,
                    "{curve:?}, {drive} dB, {bias}, {harmonic}: {heard}, {wanted}"
                );
            }
        }
    }
}

#[test]
fn the_hard_curve_cuts_at_full_scale_whatever_the_drive() {
    let tone = bin(200.0 / 48_000.0, SAMPLES);
    for drive in [0.0, 3.0, 12.0] {
        let rig = quick()
            .with(saturation::CURVE, Curve::Hard)
            .with(saturation::DRIVE, Decibels(drive))
            .with(saturation::KEEP_LEVEL, false);
        let heard = settled(&rig, |place| 4.0 * sine(tone, SAMPLES, place), 1_024);
        let highest = heard.iter().map(|one| one.abs()).fold(0.0, math::max);
        // What the filters take away above Nyquist leaves a ripple beside each edge.
        let flat = heard.iter().filter(|one| (one.abs() - 1.0).abs() < 0.02);
        assert!(highest < 1.2, "{drive} dB: {highest}");
        assert!(flat.count() > SAMPLES / 2, "{drive} dB");
    }
}

#[test]
fn a_kept_level_holds_peaks_at_12_db_below_full_scale() {
    let tone = bin(200.0 / 48_000.0, SAMPLES);
    for curve in CURVES {
        for (drive, bias) in [(6.0, 0.0), (24.0, 0.0), (12.0, 0.5)] {
            let rig = quick()
                .with(saturation::CURVE, curve)
                .with(saturation::DRIVE, Decibels(drive))
                .with(saturation::BIAS, Plain(bias));
            let wait = if bias == 0.0 { 1_024 } else { 24_000 };
            let heard = settled(&rig, |place| 0.25 * sine(tone, SAMPLES, place), wait);
            let highest = heard.iter().copied().fold(0.0, math::max);
            let lowest = heard.iter().copied().fold(0.0, math::min);
            let level = f64::midpoint(highest, -lowest);
            assert!(
                (level - 0.25).abs() < 1e-3,
                "{curve:?}, {drive} dB: {level}"
            );
        }
    }
}

/// The constant part that a bias adds is found with low passes, which bass passes too.
#[test]
fn a_small_bias_takes_no_bass_away() {
    // At 35 Hz.
    let tone = 3;
    for level in [1.0, 10.0] {
        let [without, with] = [0.0, 0.001].map(|bias| {
            let rig = quick()
                .with(saturation::DRIVE, Decibels(24.0))
                .with(saturation::BIAS, Plain(bias));
            let sound = |place| level * sine(tone, SAMPLES, place);
            db(spectrum(&settled(&rig, sound, 24_000))[tone])
        });
        assert!((with - without).abs() < 0.3, "{level}: {}", with - without);
    }
}

#[test]
fn false_tones_of_the_default_curve_stay_below_100_db() {
    // The lowest rate is the hardest.
    let hz = 44_100;
    for bias in [0.0, 0.7] {
        let rig = Rig::new::<Saturation>(hz, Layout::mono())
            .with(saturation::DRIVE, Decibels(24.0))
            .with(saturation::BIAS, Plain(bias));
        let wait = if bias == 0.0 { 1_024 } else { 28_000 };
        // The third harmonic of the second one folds back to the lowest lows.
        for tone in [11_025.0, 14_696.0, 20_000.0] {
            let tone = bin(tone / f64::from(hz), SAMPLES);
            let heard = settled(&rig, |place| sine(tone, SAMPLES, place), wait);
            let level = false_tones_beside(&heard, tone, tone);
            assert!(level < -105.0, "{bias}, {tone}: {level} dB");
        }
        // Two at once, at 17 and 19 kHz. What they make together are multiples of 227 bins.
        let both =
            |place| f64::midpoint(sine(7 * 227, SAMPLES, place), sine(8 * 227, SAMPLES, place));
        let level = false_tones_beside(&settled(&rig, both, wait), 7 * 227, 227);
        assert!(level < -105.0, "{hz} Hz, {bias}: {level} dB with two tones");
    }
}

#[test]
fn false_tones_of_the_other_curves_stay_low() {
    // They have corners, which make more harmonics that fold back. The lowest rate is the hardest.
    let hz = 44_100;
    for (curve, tone, most) in [
        (Curve::Cubic, 11_025.0, -110.0),
        (Curve::Cubic, 20_000.0, -100.0),
        (Curve::Hard, 11_025.0, -100.0),
        (Curve::Hard, 20_000.0, -90.0),
    ] {
        let rig = Rig::new::<Saturation>(hz, Layout::mono())
            .with(saturation::CURVE, curve)
            .with(saturation::DRIVE, Decibels(24.0));
        let tone = bin(tone / f64::from(hz), SAMPLES);
        let heard = settled(&rig, |place| sine(tone, SAMPLES, place), 1_024);
        let level = false_tones_beside(&heard, tone, tone);
        assert!(level < most, "{curve:?}, {tone}: {level} dB");
    }
}

/// What becomes of the bias alone is taken away again. If that began anew with each control step,
/// one would hear the rate of the steps.
#[test]
fn a_bias_leaves_no_tone_of_the_control_steps() {
    let tone = bin(3_000.0 / 48_000.0, SAMPLES);
    for curve in CURVES {
        let rig = quick()
            .with(saturation::CURVE, curve)
            .with(saturation::DRIVE, Decibels(12.0))
            .with(saturation::BIAS, Plain(0.5));
        let heard = settled(&rig, |place| 0.5 * sine(tone, SAMPLES, place), 48_000);
        let spectrum = spectrum(&heard);
        for harmonic in 1..8 {
            // A step has 32 samples.
            let level = db(spectrum[harmonic * SAMPLES / 32] / spectrum[tone]);
            assert!(level < -100.0, "{curve:?}, {harmonic}: {level} dB");
        }
    }
}

#[test]
fn a_tilt_raises_highs_and_lowers_lows_and_its_opposite_takes_it_back() {
    let level = |hertz: f64, before: f64, after: f64| {
        let tone = bin(hertz / 48_000.0, SAMPLES);
        let rig = quick_in(Layout::stereo())
            .with(saturation::TILT_BEFORE, Decibels(before))
            .with(saturation::TILT_AFTER, Decibels(after));
        let sound = (0..2 * SAMPLES).map(|place| 0.1 * sine(tone, SAMPLES, place));
        let sound: Vec<_> = sound.collect();
        let heard = rig.run(&[&[sound.clone(), sound]]).sound;
        assert_eq!(heard[0], heard[1]);
        db(spectrum(&heard[1][SAMPLES..])[tone] / 0.1)
    };
    for (before, after) in [(12.0, 0.0), (0.0, 12.0)] {
        assert!((level(20.0, before, after) + 6.0).abs() < 0.1);
        assert!(level(800.0, before, after).abs() < 0.1);
        assert!((level(16_000.0, before, after) - 6.0).abs() < 0.1);
    }
    for hertz in [100.0, 1_500.0, 15_000.0] {
        assert!(level(hertz, 9.0, -9.0).abs() < 1e-3);
    }
}

#[test]
fn a_tilt_before_bends_what_it_makes_louder() {
    // The bass is 6 dB quieter in front of the curve, so it gets fewer harmonics.
    let tone = bin(60.0 / 48_000.0, SAMPLES);
    let third = |before: f64| {
        let rig = quick()
            .with(saturation::DRIVE, Decibels(6.0))
            .with(saturation::TILT_BEFORE, Decibels(before))
            .with(saturation::TILT_AFTER, Decibels(-before));
        let heard = settled(&rig, |place| 0.3 * sine(tone, SAMPLES, place), 4_096);
        db(spectrum(&heard)[3 * tone])
    };
    let difference = third(0.0) - third(12.0);
    assert!((8.0..18.0).contains(&difference), "{difference} dB");
}

#[test]
fn the_mix_adds_the_sound_as_it_came_in_and_at_its_time() {
    let sound = noise::<f64>(9_600);
    let rig = |mix: f64| {
        quick()
            .with(saturation::DRIVE, Decibels(18.0))
            .with(saturation::TILT_BEFORE, Decibels(9.0))
            .with(saturation::MIX, Ratio(mix))
    };
    let heard = |mix: f64| {
        rig(mix)
            .run(&[std::slice::from_ref(&sound)])
            .sound
            .remove(0)
    };
    let latency = rig(1.0).latency();
    let [dry, half, wet] = [0.0, 0.5, 1.0].map(heard);
    assert!(dry[..latency].iter().all(|sample| *sample == 0.0));
    assert_eq!(dry[latency..], sound[..9_600 - latency]);
    for ((half, dry), wet) in half.iter().zip(&dry).zip(&wet) {
        assert!((half - f64::midpoint(*dry, *wet)).abs() < 1e-12);
    }
    assert!(
        wet.iter()
            .zip(&dry)
            .any(|(wet, dry)| (wet - dry).abs() > 0.1)
    );
}

#[test]
fn the_rate_is_raised_as_far_as_the_profile_allows() {
    let factors = [
        (1, Factor::X2),
        (2, Factor::X2),
        (4, Factor::X4),
        (8, Factor::X8),
        (16, Factor::X16),
        (32, Factor::X32),
        (64, Factor::X32),
    ];
    let rate = SampleRate::new(48_000).expect("a valid rate");
    for (highest, factor) in factors {
        let profile = Profile::render().with_oversampling(highest);
        let session = Session::new(rate);
        let session = session.with_profile(profile.expect("a factor that can be"));
        // Each factor has a latency of its own.
        let tool = ChangeOversampler::<f32>::new(factor, Fidelity::Full, 1);
        let rig = Rig::<f32>::in_session::<Saturation>(session, Layout::mono());
        assert_eq!(rig.latency(), tool.latency(), "at most {highest}");
    }
}

/// One curve fades into the other along a straight line, which takes a control step.
#[test]
fn another_curve_fades_in() {
    // A slow sine is near its top for all of the fade.
    const CHANGE: usize = 95;
    let sound = [(0..9_600)
        .map(|place| 0.7 * sine(10, 9_600, place))
        .collect::<Vec<_>>()];
    let rig = |curve| {
        quick()
            .with(saturation::CURVE, curve)
            .with(saturation::DRIVE, Decibels(12.0))
    };
    let [soft, hard] = [Curve::Soft, Curve::Hard].map(|curve| rig(curve).run(&[&sound]).sound);
    let changed = rig(Curve::Soft).run_with(&[&sound], |step, time, control| {
        if step == CHANGE {
            let sent = control.send_value(NODE, saturation::CURVE, time, Curve::Hard);
            sent.expect("it fits");
        }
    });
    let changed = &changed.sound[0];
    let step = quick().step();
    let begin = CHANGE * step;
    assert_eq!(changed[..begin], soft[0][..begin]);
    // How much of the other curve is there.
    let shares = (begin..begin + 5 * step).map(|place| {
        let [from, to] = [soft[0][place], hard[0][place]];
        assert!((to - from).abs() > 0.02, "{place}: {from}, {to}");
        (changed[place] - from) / (to - from)
    });
    let shares: Vec<_> = shares.collect();
    let half = shares.iter().position(|share| *share >= 0.5);
    let half = number(half.expect("the other curve"));
    for (place, share) in shares.iter().enumerate() {
        let line = 0.5 + (number(place) - half) / number(step);
        let line = math::clamp(line, 0.0, 1.0);
        assert!((share - line).abs() < 0.06, "{place}: {share}, not {line}");
    }
}

#[test]
fn a_bias_that_goes_leaves_no_step() {
    let rig = quick()
        .with(saturation::DRIVE, Decibels(12.0))
        .with(saturation::BIAS, Plain(0.8));
    let sound = [(0..24_000)
        .map(|place| 0.5 * sine(5, 24_000, place))
        .collect::<Vec<_>>()];
    let heard = rig.run_with(&[&sound], |step, time, control| {
        if step == 500 {
            let sent = control.send_value(NODE, saturation::BIAS, time, Plain(0.0));
            sent.expect("it fits");
        }
    });
    let steps = heard.sound[0].windows(2).map(|two| (two[1] - two[0]).abs());
    let step = steps.fold(0.0, math::max);
    assert!(step < 0.01, "{step}");
}

/// Without a drive the filters rest. A drive that is a trace above 0 keeps them awake, and otherwise
/// makes no difference. It goes up and down again, so that rests begin and end, also where one control
/// step is longer than what the filters remember.
#[test]
fn what_has_rested_wakes_as_if_it_had_gone_on() {
    const TRACE: f64 = 1e-9;
    let sound = [noise::<f64>(4 * SAMPLES)];
    // The hard curve cuts off what is loud at any drive, so it never rests.
    for curve in CURVES.into_iter().filter(|curve| *curve != Curve::Hard) {
        // What a bias leaves behind takes longer to go than a rest here, so one time there is none.
        for (step, bias) in [(32, 0.0), (32, 0.5), (512, 0.0), (512, 0.5)] {
            let run = |low, high| {
                let rig = quick_in_steps(step)
                    .with(saturation::CURVE, curve)
                    .with(saturation::BIAS, Plain(bias))
                    .with(saturation::TILT_AFTER, Decibels(6.0))
                    .with(saturation::DRIVE, Decibels(low));
                let heard = rig.run_with(&[&sound], |index, time, control| {
                    let drive = match index * step % SAMPLES {
                        0 => low,
                        place if place == SAMPLES / 2 => high,
                        _ => return,
                    };
                    let sent = control.send_value(NODE, saturation::DRIVE, time, Decibels(drive));
                    sent.expect("it fits");
                });
                heard.sound[0].clone()
            };
            let (rested, awake, straight) = (run(0.0, 18.0), run(TRACE, 18.0), run(0.0, 0.0));
            for (place, (one, other)) in rested.iter().zip(&awake).enumerate() {
                assert!(
                    (one - other).abs() < 1e-8,
                    "{one} and {other} at {place}, with steps of {step}"
                );
            }
            let both = rested.iter().zip(&straight);
            let bent = both.filter(|(one, other)| (**one - **other).abs() > 1e-3);
            assert!(bent.count() > SAMPLES, "a drive bends the sound");
        }
    }
}

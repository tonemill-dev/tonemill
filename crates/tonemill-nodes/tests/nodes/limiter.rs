//! The limiter: its ceiling, its times, and false tones.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;
use std::slice;

use tonemill_core::node::Session;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Seconds};
use tonemill_core::{Layout, Sample, SampleRate, math};
use tonemill_nodes::limiter::{self, Limiter};

use crate::measure::far_tones;
use crate::rig::{NODE, Rig, Way};
use crate::support::{bin, db, false_tones, noise, number, sine, spectrum};

const SAMPLES: usize = 4_096;

fn check_neutral<S: Sample>(hz: u32, layout: Layout) {
    let channels = layout.channels().len();
    // Quiet enough for the ceiling of -1 dB also between the samples.
    let sound = noise::<S>(channels * 4_800);
    let sound = sound.chunks(4_800).map(|channel| {
        let quiet = channel.iter().map(|sample| *sample * S::from_f64(0.3));
        quiet.collect::<Vec<_>>()
    });
    let sound: Vec<_> = sound.collect();
    let rig = Rig::new::<Limiter>(hz, layout);
    let latency = rig.latency();
    let heard = rig.run(&[&sound]);
    for (heard, sound) in heard.sound.iter().zip(&sound) {
        assert!(heard[..latency].iter().all(|sample| *sample == S::ZERO));
        assert_eq!(heard[latency..4_800], sound[..4_800 - latency]);
    }
}

#[test]
fn sound_below_the_ceiling_passes_bit_for_bit() {
    check_neutral::<f32>(48_000, Layout::surround_5_1());
    check_neutral::<f64>(96_000, Layout::mono());
}

/// The highest point of a wave that has nothing close to Nyquist, also between the samples.
fn highest_point(sound: &[f64]) -> f64 {
    const HALF: usize = 40;
    let near_a_crest = (HALF..sound.len() - HALF).filter(|place| {
        let [before, here, after] = [place - 1, *place, place + 1].map(|n| sound[n].abs());
        here > 0.5 && here >= before && here >= after
    });
    let mut highest = 0.0;
    for place in near_a_crest {
        for part in -8_i32..=8 {
            let part = f64::from(part) / 8.0;
            let points = sound[place - HALF..=place + HALF].iter().enumerate();
            let sum: f64 = points
                .map(|(index, sample)| {
                    let distance = number(index) - number(HALF) - part;
                    if distance.abs() < 1e-9 {
                        return *sample;
                    }
                    let window = math::cos(FRAC_PI_2 * distance / (number(HALF) + 1.0));
                    let wave = math::sin(PI * distance) / (PI * distance);
                    sample * wave * window * window
                })
                .sum();
            highest = math::max(highest, sum.abs());
        }
    }
    highest
}

#[test]
fn nothing_passes_the_ceiling_not_even_between_samples() {
    for (profile, most, has_slow_stage) in [
        (Profile::render(), 0.05, false),
        (Profile::render(), 0.05, true),
        (Profile::draft(), 0.1, false),
    ] {
        for hz in [44_100, 192_000] {
            let rate = SampleRate::new(hz).expect("a valid rate");
            let session = Session::new(rate).with_profile(profile.clone());
            let rig = Rig::<f64>::in_session::<Limiter>(session, Layout::mono())
                .with(limiter::SLOW_STAGE, has_slow_stage);
            // Parts of the rate. The last two sounds are two tones at once.
            for (one, other) in [
                (0.021, 0.021),
                (0.2503, 0.2503),
                (0.44, 0.44),
                (0.31, 0.017),
                (0.43, 0.37),
            ] {
                let sound = (0..6_000).map(|place| {
                    // Bursts whose ends are too soft to make sound close to Nyquist.
                    let place_in_burst = number(place % 3_000);
                    let to_an_end = math::min(place_in_burst, 1_200.0 - place_in_burst);
                    let part = math::clamp(to_an_end / 80.0, 0.0, 1.0);
                    let level = 2.5 * (1.0 - math::cos(PI * part));
                    let wave = |part: f64| math::sin(TAU * part * number(place) + 0.4);
                    level * f64::midpoint(wave(one), wave(other))
                });
                let heard = rig.run(&[&[sound.collect::<Vec<_>>()]]).sound.remove(0);
                let level = db(highest_point(&heard)) + 1.0;
                assert!(
                    (-0.2..most).contains(&level),
                    "{one} and {other} of {hz} Hz: {level} dB over the ceiling"
                );
            }
        }
    }
}

#[test]
fn all_channels_get_the_same_gain() {
    let tone = |level: f64, bin: usize| -> Vec<f64> {
        let sound = (0..SAMPLES).map(|place| level * sine(bin, SAMPLES, place));
        sound.collect()
    };
    let rig = Rig::new::<Limiter>(48_000, Layout::surround_5_1());
    let latency = rig.latency();
    let expected = math::db_to_gain(-1.0) / 3.0;
    for loud in 0..6 {
        let mut all = vec![tone(0.1, 31); 6];
        all[loud] = tone(3.0, 77);
        for (heard, sound) in rig.run(&[&all]).sound.iter().zip(&all) {
            for place in 2_000..SAMPLES {
                let sound = sound[place - latency];
                let gain = heard[place] / sound;
                assert!(
                    sound.abs() < 0.01 || (gain - expected).abs() < 1e-4,
                    "channel {loud} is loud: {gain}"
                );
            }
        }
    }
}

/// A quiet tone that is loud in some steps.
fn tone_with_loud_parts(steps: usize, loud: &[Range<usize>]) -> Vec<f64> {
    let mut sound: Vec<_> = (0..steps * 32).map(quiet).collect();
    // Its true peaks are a little higher than its samples.
    for part in loud {
        sound[part.start * 32..part.end * 32].fill(2.0);
    }
    sound
}

fn quiet(place: usize) -> f64 {
    1e-3 * (1.5 + sine(1, 64, place))
}

/// The gain that the quiet tone got.
fn gain_of(heard: &[f64], latency: usize) -> Vec<f64> {
    let late = heard[latency..].iter().enumerate();
    late.map(|(place, sample)| sample / quiet(place)).collect()
}

fn gain_with_loud_parts(rig: &Rig<f64>, steps: usize, loud: &[Range<usize>]) -> Vec<f64> {
    let heard = rig.run(&[&[tone_with_loud_parts(steps, loud)]]);
    gain_of(&heard.sound[0], rig.latency())
}

#[test]
fn the_gain_falls_ahead_of_a_peak_waits_and_rises_with_the_release() {
    let rig = Rig::new::<Limiter>(48_000, Layout::mono())
        .set(limiter::LOOK_AHEAD, Seconds(0.01))
        .with(limiter::RELEASE, Seconds(0.02));
    let gain = gain_with_loud_parts(&rig, 1_000, slice::from_ref(&(20..22)));
    let peak = 20 * 32;
    let ms = |ms: usize| 48 * ms;
    // It falls within the 10 ms before, and no earlier.
    assert_eq!(gain[peak - ms(10) - 40], 1.0);
    assert!((0.6..0.8).contains(&gain[peak - ms(5)]));
    let low = gain[peak + 70];
    assert!(low < 0.46);
    // It has arrived when the peak comes, and not later.
    assert!((gain[peak - 1] - low).abs() < 1e-6);
    // It stays for 15 ms, and 63% of it is gone within another 20.
    assert!((gain[peak + 64 + ms(14)] - low).abs() < 1e-6);
    let left = |after: usize| (1.0 - gain[peak + 64 + after]) / (1.0 - low);
    // The mean over the look ahead comes 5 ms later.
    let kept = left(ms(15 + 5 + 20));
    assert!((kept - 0.368).abs() < 0.05, "{kept}");
    // In the end nothing is left at all.
    assert_eq!(gain[980 * 32], 1.0);
}

fn with_a_short_release(hz: u32, has_slow_stage: bool) -> Rig<f64> {
    Rig::new::<Limiter>(hz, Layout::mono())
        .with(limiter::RELEASE, Seconds(0.02))
        .with(limiter::SLOW_STAGE, has_slow_stage)
}

#[test]
fn the_slow_stage_keeps_the_gain_down_between_dense_peaks() {
    // A peak every 80 ms for two seconds.
    let peaks: Vec<_> = (0..25).map(|peak| 100 + peak * 120).collect();
    let loud: Vec<_> = peaks.iter().map(|peak| *peak..peak + 2).collect();
    let before_the_last = (peaks[24] - 12) * 32;
    let [without, with] = [false, true].map(|has_slow_stage| {
        gain_with_loud_parts(&with_a_short_release(48_000, has_slow_stage), 3_200, &loud)
            [before_the_last]
    });
    assert!(without > 0.95, "{without}");
    assert!(with < 0.75, "{with}");
}

#[test]
fn the_slow_stage_waits_for_a_slow_beat_and_then_lets_go() {
    // A second of sound, and a tone held for so long that the slow stage has all of its reduction.
    for (hz, way, seconds) in [
        (48_000, Way::Whole, 1),
        (48_000, Way::Whole, 6),
        (48_000, Way::CutAndSkipped, 1),
        (96_000, Way::Whole, 1),
    ] {
        let rig = with_a_short_release(hz, true).way(way);
        let ms = |ms: usize| ms * rig.hz() as usize / 1_000;
        let end = ms(1_000 * seconds);
        // It fades out, because a sudden end is one more peak.
        let level = |place: usize| {
            let faded = number(place.saturating_sub(end)) / number(ms(10));
            800.0 * math::max(1.0 - faded, 1.0 / 800.0)
        };
        let sound = (0..end + ms(3_000)).map(|place| level(place) * quiet(place));
        let heard = rig.run(&[&[sound.collect::<Vec<_>>()]]).sound.remove(0);
        let gain = gain_of(&heard, rig.latency());
        let [waits, lets_go, is_back] = [800, 1_000, 2_000].map(|after| gain[end + ms(after)]);
        let case = format!("{seconds} s at {hz} Hz, {way:?}: {waits}, {lets_go}, {is_back}");
        assert!(waits < 0.85, "{case}");
        // It goes slowly, and not all at once.
        assert!(lets_go < 0.85, "{case}");
        assert!(is_back > 0.95, "{case}");
    }
}

#[test]
fn the_slow_stage_lets_a_single_peak_go_with_the_release() {
    let rig = with_a_short_release(48_000, true);
    let gain = gain_with_loud_parts(&rig, 1_000, slice::from_ref(&(20..22)));
    assert!(gain[22 * 32 + 48 * 100] > 0.9);
}

#[test]
fn a_slow_stage_that_is_switched_on_again_has_forgotten_what_was_loud() {
    let rig = with_a_short_release(48_000, true);
    let sound = tone_with_loud_parts(3_000, slice::from_ref(&(100..1_600)));
    let heard = rig.run_with(&[&[sound]], |step, time, control| {
        let is_on = match step {
            1_500 => false,
            1_900 => true,
            _ => return,
        };
        let sent = control.send_value(NODE, limiter::SLOW_STAGE, time, is_on);
        sent.expect("it fits");
    });
    let gain = gain_of(&heard.sound[0], rig.latency());
    assert!(gain[1_950 * 32] > 0.95, "{}", gain[1_950 * 32]);
}

#[test]
fn it_tells_by_how_much_it_reduces() {
    let rig = Rig::new::<Limiter>(48_000, Layout::stereo());
    let quiet: Vec<_> = (0..9_600).map(|place| 0.1 * sine(1, 48, place)).collect();
    // One channel is 12 dB over full scale for a while.
    let mut loud = quiet.clone();
    for sample in &mut loud[3_200..6_400] {
        *sample *= 40.0;
    }
    let heard = rig.run(&[&[quiet.clone(), loud]]);
    let reduction = &heard.cv[0];
    for (step, reduction) in reduction.iter().enumerate().skip(20) {
        let place = step * 32 + 31;
        let before = quiet[place - rig.latency()];
        if before.abs() > 0.01 {
            let gain = db(heard.sound[0][place] / before);
            assert!(
                (reduction - gain).abs() < 1e-6,
                "{step}: {reduction} dB, not {gain}"
            );
        }
    }
    let lowest = reduction.iter().copied().fold(0.0, math::min);
    // It begins at once, and so a little higher than its samples.
    assert!((-13.9..-13.0).contains(&lowest), "{lowest} dB");
    assert_eq!(reduction[0], 0.0);
}

#[test]
fn a_ceiling_that_moves_holds_for_what_comes_in() {
    let rig = Rig::new::<Limiter>(48_000, Layout::mono());
    let sound = [(0..9_600)
        .map(|place| sine(100, 4_800, place))
        .collect::<Vec<_>>()];
    let heard = rig.run_with(&[&sound], |step, time, control| {
        if step == 150 {
            let sent = control.send_value(NODE, limiter::CEILING, time, Decibels(-12.0));
            sent.expect("it fits");
        }
    });
    let highest = |from: usize, to: usize| {
        let part = heard.sound[0][from * 32..to * 32].iter();
        db(part.map(|one| one.abs()).fold(0.0, math::max))
    };
    assert!((highest(100, 150) + 1.0).abs() < 0.01);
    let late = rig.latency().div_ceil(32) + 1;
    assert!((highest(150 + late, 300) + 12.0).abs() < 0.01);
}

#[test]
fn it_leaves_few_false_tones_and_none_in_bass() {
    for (hz, has_slow_stage) in [(44_100, false), (96_000, false), (44_100, true)] {
        // The start of a tone is higher than the rest, and has to be forgotten before the end.
        let rig = Rig::<f64>::new::<Limiter>(hz, Layout::mono())
            .with(limiter::RELEASE, Seconds(0.01))
            .with(limiter::SLOW_STAGE, has_slow_stage);
        let latency = rig.latency();
        for hertz in [40.0, 110.0, 5_000.0, 11_025.0, 20_000.0] {
            let bin = bin(hertz / f64::from(hz), SAMPLES);
            let tone = |place| 2.0 * sine(bin, SAMPLES, place);
            let steady = [(0..5 * SAMPLES).map(tone).collect::<Vec<_>>()];
            let heard = &rig.run(&[&steady]).sound[0][4 * SAMPLES..];
            let level = false_tones(heard, bin);
            assert!(level < -90.0, "{hertz} of {hz} Hz: {level} dB");
            if hertz < 1_000.0 {
                let spectrum = spectrum(heard);
                let harmonics = (2..10).map(|harmonic| spectrum[harmonic * bin]);
                let level = db(harmonics.fold(0.0, math::max));
                assert!(level < -100.0, "harmonics of {hertz} Hz: {level} dB");
                continue;
            }
            let burst = (0..5 * SAMPLES).map(|place| {
                if (place / SAMPLES).is_multiple_of(2) {
                    tone(place)
                } else {
                    0.0
                }
            });
            let heard = rig.run(&[&[burst.collect::<Vec<_>>()]]).sound.remove(0);
            let heard = &heard[2 * SAMPLES + latency..][..SAMPLES];
            let level = far_tones(heard, hz, bin);
            assert!(level < -100.0, "a burst of {hertz} of {hz} Hz: {level} dB");
        }
    }
}

/// A stroke as steep as a rate allows, on top of a high tone.
#[test]
fn the_shortest_look_ahead_holds_a_sudden_peak_at_every_rate() {
    const PERIOD: usize = 2_048;
    for (profile, most) in [(Profile::render(), 0.05), (Profile::draft(), 0.1)] {
        for hz in [8_000, 22_050, 44_100] {
            let session = Session::new(SampleRate::new(hz).expect("a valid rate"));
            let sound = (0..3 * PERIOD).map(|place| {
                let angle = TAU * (number(place % PERIOD) - 1_024.5) / number(PERIOD);
                let pulse = math::sin(225.0 * angle) / (450.0 * math::sin(0.5 * angle));
                0.75 * math::sin(910.0 * angle) + 10.0 * pulse * pulse
            });
            let rig = Rig::<f64>::in_session::<Limiter>(
                session.with_profile(profile.clone()),
                Layout::mono(),
            );
            let rig = rig
                .set(limiter::LOOK_AHEAD, Seconds(0.000_5))
                .with(limiter::CEILING, Decibels(0.0))
                .with(limiter::RELEASE, Seconds(0.01));
            let heard = rig.run(&[&[sound.collect()]]);
            let top = db(highest_point(&heard.sound[0][2_000..4_200]));
            assert!(top < most, "{hz} Hz: {top} dB");
        }
    }
}

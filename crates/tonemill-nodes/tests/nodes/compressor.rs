//! The compressor: its curve, its times, what it listens to, and false tones.

use std::f64::consts::TAU;

use tonemill_core::node::Session;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds};
use tonemill_core::{Channel, Direction, Layout, math};
use tonemill_nodes::compressor::{self, Compressor, Detector};

use crate::measure::far_tones;
use crate::rig::{Heard, NODE, Rig};
use crate::support::{bin, db, false_tones, noise, number, rate, sine, spectrum};

const HZ: u32 = 48_000;
const SAMPLES: usize = 4_096;
const STEP: usize = 32;

fn mono() -> Rig<f64> {
    Rig::new::<Compressor>(HZ, Layout::mono())
}

/// A sine with a peak in decibels.
fn tone(hertz: f64, level: f64, samples: usize) -> Vec<f64> {
    tone_at(HZ, hertz, level, samples)
}

fn tone_at(hz: u32, hertz: f64, level: f64, samples: usize) -> Vec<f64> {
    let tone = bin(hertz / f64::from(hz), SAMPLES);
    let peak = math::db_to_gain(level);
    let sound = (0..samples).map(|place| peak * sine(tone, SAMPLES, place));
    sound.collect()
}

/// Runs a compressor that hears nothing beside its own sound.
fn alone(rig: &Rig<f64>, sound: &[Vec<f64>]) -> Heard<f64> {
    let silence = vec![vec![0.0; sound[0].len()]; sound.len()];
    rig.run(&[sound, &silence])
}

#[test]
fn a_steady_tone_is_reduced_along_the_curve() {
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        let rig = mono()
            .set(compressor::DETECTOR, detector)
            .with(compressor::THRESHOLD, Decibels(-20.0))
            .with(compressor::RATIO, Plain(4.0))
            .with(compressor::KNEE, Decibels(8.0))
            .with(compressor::RELEASE, Seconds(0.05));
        // Below the knee, at three places in it, and above. The last one also for a bass.
        for (hertz, level, reduction) in [
            (1_000.0, -24.5, 0.0),
            (1_000.0, -22.0, 0.1875),
            (1_000.0, -20.0, 0.75),
            (1_000.0, -16.0, 3.0),
            (1_000.0, -4.0, 12.0),
            (50.0, -4.0, 12.0),
        ] {
            let samples = 24_000 + SAMPLES;
            let heard = alone(&rig, &[tone(hertz, level, samples)]);
            let part = spectrum(&heard.sound[0][24_000..]);
            let heard_level = db(part[bin(hertz / f64::from(HZ), SAMPLES)]);
            let shown = heard.cv[0][samples / STEP - 1];
            for change in [heard_level - level, shown] {
                assert!(
                    (change + reduction).abs() < 0.05,
                    "{detector:?}, {hertz} Hz at {level} dB: {change} dB"
                );
            }
        }
    }
}

#[test]
fn quiet_sound_passes_bit_for_bit_whatever_the_mix_is() {
    // The knee begins at -21 dB.
    let sound = noise::<f64>(6 * 9_600);
    let sound = sound.chunks(9_600).map(|channel| {
        let quiet = channel.iter().map(|sample| 0.025 * sample);
        quiet.collect::<Vec<_>>()
    });
    let sound: Vec<_> = sound.collect();
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        let rig = Rig::new::<Compressor>(HZ, Layout::surround_5_1())
            .set(compressor::DETECTOR, detector)
            .set(compressor::LOOK_AHEAD, Seconds(0.002))
            .with(compressor::MIX, Ratio(0.7));
        let latency = rig.latency();
        assert!(latency >= 96);
        let heard = alone(&rig, &sound);
        for (heard, sound) in heard.sound.iter().zip(&sound) {
            assert!(heard[..latency].iter().all(|sample| *sample == 0.0));
            assert_eq!(heard[latency..], sound[..9_600 - latency]);
        }
        assert!(heard.cv[0].iter().all(|reduction| *reduction == 0.0));
    }
}

/// The seconds until the reduction has gone below or above a level, at up to 96 kHz.
fn time(reductions: &[f64], is_there: impl Fn(f64) -> bool) -> f64 {
    let steps = reductions.iter().position(|one| is_there(*one));
    number(steps.expect("it gets there") * STEP) / f64::from(HZ)
}

#[test]
fn attack_and_release_take_their_time() {
    for hz in [HZ, 2 * HZ] {
        let rig = Rig::new::<Compressor>(hz, Layout::mono())
            .with(compressor::KNEE, Decibels(0.0))
            .with(compressor::ATTACK, Seconds(0.05))
            .with(compressor::RELEASE, Seconds(0.4));
        let second = usize::try_from(hz).expect("a small number");
        let mut sound = tone_at(hz, 1_000.0, 0.0, second);
        sound.resize(2 * second, 0.0);
        // 18 dB over the threshold at 2 to 1.
        let reduction = &alone(&rig, &[sound]).cv[0];
        // A control step takes as long at both rates.
        let (loud, silent) = reduction.split_at(second / rig.step());
        let attack = time(loud, |reduction| reduction < -9.0 * 0.632);
        // The level itself takes a few milliseconds.
        assert!((0.05..0.056).contains(&attack), "{hz} Hz: {attack}");
        // From one point to another one, both long after the end of the attack.
        let release = time(silent, |reduction| reduction > -9.0 * 0.135)
            - time(silent, |reduction| reduction > -9.0 * 0.368);
        assert!((release - 0.4).abs() < 0.01, "{hz} Hz: {release}");
    }
}

#[test]
fn a_slow_stage_holds_a_loud_passage_and_lets_a_stroke_go() {
    // What is left of the reduction half a second after a loud sound.
    let left = |has_slow_stage: bool, seconds: usize| {
        let rig = mono()
            .with(compressor::SLOW_STAGE, has_slow_stage)
            .with(compressor::SLOW_STAGE_ATTACK, Seconds(0.3))
            .with(compressor::SLOW_STAGE_RELEASE, Seconds(5.0));
        let mut sound = tone(1_000.0, 0.0, seconds * 4_800);
        sound.resize(seconds * 4_800 + 24_000, 0.0);
        let reduction = alone(&rig, &[sound]).cv.remove(0);
        assert!(reduction[seconds * 150 - 1] < -8.0);
        *reduction.last().expect("a value")
    };
    assert!(left(false, 15) > -0.2);
    assert!(left(true, 1) > -2.5);
    assert!((-8.5..-7.5).contains(&left(true, 15)));
}

#[test]
fn a_slow_stage_leaves_a_stroke_to_the_release() {
    // What is left of the reduction 100 ms after a stroke of 100 ms. The slow stage has hardly begun.
    let left = |has_slow_stage: bool| {
        let rig = mono()
            .with(compressor::RELEASE, Seconds(0.5))
            .with(compressor::SLOW_STAGE, has_slow_stage)
            .with(compressor::SLOW_STAGE_ATTACK, Seconds(5.0));
        let mut sound = tone(1_000.0, 0.0, 4_800);
        sound.resize(9_600, 0.0);
        *alone(&rig, &[sound]).cv[0].last().expect("a value")
    };
    let [without, with] = [false, true].map(left);
    assert!(
        without < -6.0 && (with - without).abs() < 0.2,
        "{without}, {with}"
    );
}

#[test]
fn a_slow_stage_that_is_switched_off_leaves_the_rest_to_the_release() {
    let rig = mono()
        .with(compressor::RELEASE, Seconds(0.5))
        .with(compressor::SLOW_STAGE, true)
        .with(compressor::SLOW_STAGE_ATTACK, Seconds(0.1));
    let mut sound = tone(1_000.0, 0.0, 48_000);
    sound.resize(96_000, 0.0);
    let silence = vec![0.0; 96_000];
    let heard = rig.run_with(&[&[sound], &[silence]], |step, time, control| {
        if step == 2_000 {
            let sent = control.send_value(NODE, compressor::SLOW_STAGE, time, false);
            sent.expect("it fits");
        }
    });
    let reduction = &heard.cv[0];
    let before = reduction[1_999];
    assert!(before < -8.0, "{before}");
    // It goes on from where it was, and 63% of it is gone after the release and the attack.
    assert!((reduction[2_005] - before).abs() < 0.1);
    let left = reduction[2_000 + 750 + 15] / before;
    assert!((left - 0.368).abs() < 0.01, "{left}");
}

#[test]
fn a_knee_and_a_threshold_go_straight_to_their_next_value() {
    // A tone in the middle of the knee. A wider one reduces it more, by an eighth of its width.
    let sound = tone(1_000.0, -18.0, 28_800);
    let rig = mono()
        .with(compressor::ATTACK, Seconds(0.0001))
        .with(compressor::RELEASE, Seconds(0.01));
    let reduction = |knee: f64, threshold: f64| {
        let silence = vec![0.0; sound.len()];
        let sounds = [&sound, &silence].map(std::slice::from_ref);
        let heard = rig.run_with(&sounds, |step, time, control| {
            if step == 750 {
                let sent = control.send_value(NODE, compressor::KNEE, time, Decibels(knee));
                sent.expect("it fits");
                let threshold = Decibels(threshold);
                let sent = control.send_value(NODE, compressor::THRESHOLD, time, threshold);
                sent.expect("it fits");
            }
        });
        let [from, to] = [heard.cv[0][740], heard.cv[0][899]];
        // In the step of the change, no sample leaves the way between both ends.
        for (heard, sound) in heard.sound[0]
            .iter()
            .zip(&sound)
            .skip(750 * STEP)
            .take(STEP)
        {
            let reduction = db(heard / sound);
            let is_between = (to - 0.01..from + 0.01).contains(&reduction);
            assert!(sound.abs() < 0.01 || is_between, "{reduction} dB");
        }
        (from, to)
    };
    let (from, to) = reduction(24.0, -18.0);
    assert!((from + 0.375).abs() < 0.01, "{from}");
    assert!((to + 1.5).abs() < 0.01, "{to}");
    let (_, to) = reduction(0.0, -24.0);
    assert!((to + 3.0).abs() < 0.01, "{to}");
}

#[test]
fn a_slow_stage_reduces_a_steady_sound_by_no_more() {
    for (release, slow_attack) in [(0.1, 0.1), (5.0, 0.1), (5.0, 1.5)] {
        let rig = mono()
            .with(compressor::KNEE, Decibels(0.0))
            .with(compressor::RELEASE, Seconds(release))
            .with(compressor::SLOW_STAGE, true)
            .with(compressor::SLOW_STAGE_ATTACK, Seconds(slow_attack));
        // 18 dB over the threshold at 2 to 1.
        let reduction = alone(&rig, &[tone(1_000.0, 0.0, 96_000)]).cv.remove(0);
        let lowest = reduction.iter().copied().fold(0.0, math::min);
        assert!(
            (lowest + 9.0).abs() < 0.05,
            "{release} s, {slow_attack} s: {lowest} dB"
        );
    }
}

#[test]
fn it_listens_to_another_sound_when_told_and_with_less_bass() {
    let own = [tone(1_000.0, -6.0, 24_000)];
    let reduction = |rig: Rig<f64>, other: &[f64]| {
        let heard = rig.run(&[&own, &[other.to_vec()]]);
        *heard.cv[0].last().expect("a value")
    };
    let external = || mono().with(compressor::EXTERNAL, true);
    let (silence, bass) = (vec![0.0; 24_000], tone(50.0, 0.0, 24_000));
    // 12 dB over the threshold, and nothing of the bass.
    assert!((reduction(mono(), &bass) + 6.0).abs() < 0.1);
    assert_eq!(reduction(external(), &silence), 0.0);
    assert!(reduction(external(), &bass) < -8.9);
    // At two octaves below its frequency, the low cut takes 24 dB.
    let cut = external().with(compressor::SIDECHAIN_LOW_CUT, Hertz(200.0));
    assert_eq!(reduction(cut, &bass), 0.0);
}

/// The loudest channel counts, so it makes no difference in how many it comes.
#[test]
fn it_listens_to_a_sidechain_in_any_layout() {
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        let reduction = |layout: Layout, other: Layout| {
            let (channels, others) = (layout.channels().len(), other.channels().len());
            let own = vec![tone(1_000.0, -40.0, 12_000); channels];
            let mut sidechain = vec![vec![0.0; 12_000]; others];
            sidechain[others - 1] = tone(1_000.0, 0.0, 12_000);
            let rig = Rig::new::<Compressor>(HZ, layout)
                .hears(compressor::SIDECHAIN, other)
                .set(compressor::DETECTOR, detector)
                .with(compressor::EXTERNAL, true);
            let heard = rig.run(&[&own, &sidechain]);
            assert_eq!(heard.sound.len(), channels);
            heard.cv[0].clone()
        };
        let same = reduction(Layout::mono(), Layout::mono());
        assert!((same.last().expect("a value") + 9.0).abs() < 0.1);
        assert_eq!(reduction(Layout::mono(), Layout::surround_5_1()), same);
        assert_eq!(reduction(Layout::stereo(), Layout::mono()), same);
        assert_eq!(reduction(Layout::surround_5_1(), Layout::stereo()), same);
    }
}

/// A mix has its bass for the subwoofer in there. What is heard from the front must not get quieter with
/// each stroke of it.
#[test]
fn low_effects_steer_no_level_but_follow_that_of_the_others() {
    // With a name that says nothing, at a place where no other layout has it, and twice.
    let layout = Layout::new([
        Channel::low_effects("deep"),
        Channel::front(Direction::new(30.0, 0.0)),
        Channel::front(Direction::new(-30.0, 0.0)),
        Channel::low_effects("deeper"),
    ]);
    let layout = layout.expect("a layout that can be");
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        for is_external in [false, true] {
            // What comes out while the sound that steers has these levels.
            let heard = |low_effects: f64, front: f64| {
                let levels = [low_effects, front, -60.0, low_effects];
                let loud = levels.map(|level| tone(50.0, level, 24_000));
                let quiet = levels.map(|_| tone(1_000.0, -40.0, 24_000));
                let rig = Rig::new::<Compressor>(HZ, layout.clone())
                    .set(compressor::DETECTOR, detector)
                    .with(compressor::EXTERNAL, is_external);
                let own = if is_external { &quiet } else { &loud };
                (own.clone(), rig.latency(), rig.run(&[own, &loud]))
            };
            let what = format!("{detector:?}, external: {is_external}");
            let (sound, latency, untouched) = heard(0.0, -60.0);
            assert!(
                untouched.cv[0].iter().all(|reduction| *reduction == 0.0),
                "{what}"
            );
            for (heard, sound) in untouched.sound.iter().zip(&sound) {
                // What lies below -300 dB becomes silence.
                let mut same = heard[latency..].iter().zip(sound);
                let is_same = same.all(|(heard, sound)| (heard - sound).abs() < 1e-15);
                assert!(is_same, "{what}");
            }
            let (sound, latency, reduced) = heard(-60.0, 0.0);
            for (heard, sound) in reduced.sound.iter().zip(&sound) {
                let samples = heard[12_000..].iter().zip(&sound[12_000 - latency..]);
                let [heard, sound] =
                    samples.fold([0.0; 2], |[most_heard, most], (heard, sound)| {
                        [
                            math::max(heard.abs(), most_heard),
                            math::max(sound.abs(), most),
                        ]
                    });
                let gain = db(heard / sound);
                assert!((gain + 9.0).abs() < 0.1, "{what}: {gain} dB");
            }
        }
    }
}

#[test]
fn all_channels_get_the_same_gain() {
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        // Low effects are louder than all others, and count for nothing.
        for loud in [0, 1, 2, 4, 5] {
            let mut all = vec![tone(700.0, -40.0, 24_000); 6];
            all[3] = tone(1_000.0, 6.0, 24_000);
            all[loud] = tone(1_000.0, 0.0, 24_000);
            let rig = Rig::new::<Compressor>(HZ, Layout::surround_5_1())
                .set(compressor::DETECTOR, detector);
            let latency = rig.latency();
            let heard = alone(&rig, &all).sound;
            for (heard, sound) in heard.iter().zip(&all) {
                for place in (12_000..24_000).step_by(7) {
                    let sound = sound[place - latency];
                    if sound.abs() < 1e-3 {
                        continue;
                    }
                    let gain = db(heard[place] / sound);
                    assert!(
                        (gain + 9.0).abs() < 0.1,
                        "{detector:?}, channel {loud} is loud: {gain} dB"
                    );
                }
            }
        }
    }
}

#[test]
fn the_same_sound_on_one_side_or_on_both_is_reduced_alike() {
    let (sound, silence) = (tone(1_000.0, -6.0, 24_000), vec![0.0; 24_000]);
    for detector in [Detector::MeanLevel, Detector::Peaks] {
        let rig = Rig::new::<Compressor>(HZ, Layout::stereo()).set(compressor::DETECTOR, detector);
        let [one, both] = [&silence, &sound]
            .map(|other| alone(&rig, &[sound.clone(), other.clone()]).cv.remove(0));
        assert_eq!(one, both);
        assert!((one.last().expect("a value") + 6.0).abs() < 0.01);
    }
}

#[test]
fn make_up_is_added_to_what_is_mixed_in() {
    // 18 dB over the threshold, so 9 dB less, and 3 more.
    let rig = mono()
        .with(compressor::MAKE_UP, Decibels(3.0))
        .with(compressor::MIX, Ratio(0.25));
    let heard = alone(&rig, &[tone(1_000.0, 0.0, 24_000 + SAMPLES)]);
    let level = spectrum(&heard.sound[0][24_000..])[bin(1_000.0 / f64::from(HZ), SAMPLES)];
    let expected = 0.75 + 0.25 * math::db_to_gain(-6.0);
    assert!((level - expected).abs() < 1e-3, "{level}");
    assert!((heard.cv[0][24_000 / STEP] + 9.0).abs() < 0.01);
}

#[test]
fn looking_ahead_lowers_a_sudden_sound_before_it_comes() {
    let highest = |look_ahead: f64| {
        let rig = mono()
            .set(compressor::LOOK_AHEAD, Seconds(look_ahead))
            .with(compressor::RATIO, Plain(20.0))
            .with(compressor::ATTACK, Seconds(0.001));
        let mut sound = vec![0.0; 4_800];
        sound.extend(tone(1_000.0, 0.0, 9_600));
        let heard = alone(&rig, &[sound]).sound.remove(0);
        db(heard.iter().map(|one| one.abs()).fold(0.0, math::max))
    };
    let [without, with] = [0.0, 0.015].map(highest);
    assert!(without > -5.0 && with < -14.0, "{without}, {with}");
}

/// The level comes later than the sound, by as much as finding it takes. What looks ahead has to
/// make up for that, so the gain falls when it should.
#[test]
fn the_gain_falls_as_long_before_a_sound_as_it_looks_ahead() {
    for hz in [HZ, 2 * HZ] {
        // A mean level takes a little longer to rise.
        for (detector, least) in [(Detector::MeanLevel, 0.009), (Detector::Peaks, 0.0096)] {
            let rig = Rig::new::<Compressor>(hz, Layout::mono())
                .set(compressor::DETECTOR, detector)
                .set(compressor::LOOK_AHEAD, Seconds(0.01))
                .with(compressor::KNEE, Decibels(0.0))
                .with(compressor::ATTACK, Seconds(0.0001));
            let second = usize::try_from(hz).expect("a small number");
            // Quiet sound that never crosses zero, and loud sound from here on.
            let loud = second / 5;
            let quiet = |place| 1e-3 * (1.5 + sine(1, 64, place));
            let mut sound: Vec<_> = (0..2 * loud).map(quiet).collect();
            for (sample, tone) in sound[loud..]
                .iter_mut()
                .zip(tone_at(hz, 1_000.0, 0.0, loud))
            {
                *sample = tone;
            }
            let latency = rig.latency();
            let heard = alone(&rig, &[sound]).sound.remove(0);
            let gains = heard[latency..].iter().zip(0..loud);
            let mut gains = gains.map(|(sample, place)| sample / quiet(place));
            let fall = gains.position(|gain| gain < 0.95);
            let ahead = number(loud - fall.expect("it falls")) / f64::from(hz);
            assert!(
                (least..0.0101).contains(&ahead),
                "{detector:?} at {hz} Hz: {ahead} s"
            );
        }
    }
}

#[test]
fn false_tones_stay_below_100_db() {
    let profiles = [Profile::render(), Profile::draft()];
    let detector = [Detector::MeanLevel, Detector::Peaks];
    for (profile, detector) in profiles
        .iter()
        .flat_map(|profile| detector.map(|detector| (profile, detector)))
    {
        let session = Session::new(rate(HZ)).with_profile(profile.clone());
        let rig = Rig::in_session::<Compressor>(session, Layout::mono())
            .set(compressor::DETECTOR, detector)
            .with(compressor::RATIO, Plain(4.0))
            .with(compressor::ATTACK, Seconds(0.001));
        let latency = rig.latency();
        // What the first moment left has gone with the release by then.
        let settled = 72_000;
        // All harmonics of a bass are false. Such a short attack lets a little more of them through.
        for hertz in [40.0, 100.0, 7_000.0, 11_000.0, 20_000.0] {
            let sound = tone(hertz, 0.0, settled + SAMPLES);
            let heard = &alone(&rig, &[sound]).sound[0][settled..];
            let bin = bin(hertz / f64::from(HZ), SAMPLES);
            let spectrum = spectrum(heard);
            let harmonics = (2..9).map(|harmonic| spectrum[harmonic * bin % (SAMPLES / 2)]);
            let harmonics = db(harmonics.fold(0.0, math::max) / spectrum[bin]);
            let others = false_tones(heard, bin);
            assert!(others < -100.0, "{detector:?}, {hertz} Hz: {others} dB");
            let most = if hertz < 7_000.0 { -88.0 } else { 0.0 };
            assert!(harmonics < most, "{detector:?}, {hertz} Hz: {harmonics} dB");
        }
        // Bursts, from the first sample of one to its end.
        for hertz in [7_000.0, 11_000.0, 19_000.0] {
            let mut sound = tone(hertz, 0.0, 6 * SAMPLES);
            for pause in sound.chunks_mut(SAMPLES).skip(1).step_by(2) {
                pause.fill(0.0);
            }
            let heard = &alone(&rig, &[sound]).sound[0][4 * SAMPLES + latency..];
            let level = far_tones(&heard[..SAMPLES], HZ, bin(hertz / f64::from(HZ), SAMPLES));
            assert!(level < -100.0, "{detector:?}, {hertz} Hz: {level} dB");
        }
    }
}

/// At high rates the quarter of a cycle by which the level turns a bass is harder to find.
#[test]
fn a_bass_is_bent_as_little_at_high_rates() {
    for hz in [48_000, 96_000, 192_000] {
        let more = if hz > HZ { 3.0 } else { 0.1 };
        for (detector, release, most) in [
            (Detector::MeanLevel, 0.1, -115.0),
            (Detector::MeanLevel, 0.01, -97.0),
            (Detector::Peaks, 0.1, -94.0),
            (Detector::Peaks, 0.01, -77.0),
        ] {
            let rig = Rig::<f64>::new::<Compressor>(hz, Layout::mono())
                .set(compressor::DETECTOR, detector)
                .with(compressor::RATIO, Plain(4.0))
                .with(compressor::ATTACK, Seconds(0.001))
                .with(compressor::RELEASE, Seconds(release));
            // Half a second holds whole cycles of each tone and of all its harmonics.
            let half = hz as usize / 2;
            for hertz in [40.0, 50.0, 60.0] {
                let wave = |place: usize, hertz: f64| {
                    TAU * (hertz * number(place) / f64::from(hz)).fract()
                };
                let sound = (0..4 * half).map(|place| math::sin(wave(place, hertz)));
                let heard = alone(&rig, &[sound.collect()]).sound.remove(0);
                let level = |hertz: f64| {
                    let (mut sine, mut cosine) = (0.0, 0.0);
                    for (place, sample) in heard[3 * half..].iter().enumerate() {
                        sine += sample * math::sin(wave(place, hertz));
                        cosine += sample * math::cos(wave(place, hertz));
                    }
                    (sine * sine + cosine * cosine).sqrt()
                };
                let harmonics = (2..8).map(|harmonic| level(hertz * f64::from(harmonic)));
                let harmonics = db(harmonics.fold(0.0, math::max) / level(hertz));
                let what = format!("{detector:?} at {hz} Hz, {release} s, {hertz} Hz");
                assert!(harmonics < most + more, "{what}: {harmonics} dB");
            }
        }
    }
}

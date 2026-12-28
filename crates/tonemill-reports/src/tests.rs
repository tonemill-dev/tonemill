//! Whether the shared measurements are right, each checked in a second way.

use std::f64::consts::TAU;

use tonemill_core::math;
use tonemill_core::unit::Time;
use tonemill_nodes::delay::{self, Delay};
use tonemill_nodes::limiter::{self, Limiter};
use tonemill_nodes::reverb::{self, Reverb};

use crate::analog::Analog;
use crate::measure::{
    self, Filtered, SHORT, compared, highs, pad, places, play_tones, power, roundings, share,
};
use crate::music::{self, LOOP, RATE, looped};
use crate::report::{Control, Ink, Place, Settings};
use crate::rig::{Decibels, Layout, Ratio, Rig, Seconds};
use crate::signal::{
    Complex, db, db_of_power, highest, loudness, samples, scaled, sine, spectrum, whole,
};

#[test]
fn a_steep_cut_is_a_butterworth_filter() {
    let cut = Analog::steep(Analog::high_cut, 1_000.0, std::f64::consts::FRAC_1_SQRT_2);
    for octaves in [-2.0, -0.5, 0.0, 1.0, 3.0] {
        let eighth_power = math::exp2(8.0 * octaves);
        let expected = -db_of_power(1.0 + eighth_power);
        let level = cut.level(1_000.0 * math::exp2(octaves));
        assert!(
            (level - expected).abs() < 1e-9,
            "{level}, not {expected} dB"
        );
    }
}

#[test]
fn the_group_delay_is_the_slope_of_the_phase() {
    let model = Analog::low_shelf(1_000.0, 1.0, 9.0);
    for hertz in [200.0, 900.0, 5_000.0] {
        let [below, above] = [hertz - 0.01, hertz + 0.01].map(|hertz| model.response(hertz));
        let slope = -(above / below).cycles() / 0.02;
        let delay = model.group_delay(hertz);
        assert!((slope - delay).abs() < 1e-9, "{delay} s, not {slope}");
    }
}

/// By adding up how the states of the filter move, in steps of a thousandth of its angle.
#[test]
fn the_step_response_solves_the_equation_of_the_filter() {
    let q = 1.3;
    let model = Analog::low_cut(1_000.0, q);
    let angle = 0.001;
    let (mut speed, mut place) = (0.0, 0.0);
    for step in 0..12_000 {
        if step % 1_000 == 0 {
            let seconds = angle * f64::from(step) / (TAU * 1_000.0);
            let expected = 1.0 - speed / q - place;
            let found = model.step_response(seconds);
            assert!((found - expected).abs() < 1e-5, "{found}, not {expected}");
        }
        // The rule of the middle point.
        let at = |speed: f64, place: f64| 1.0 - speed / q - place;
        let middle = speed + 0.5 * angle * at(speed, place);
        let middle_place = place + 0.5 * angle * speed;
        speed += angle * at(middle, middle_place);
        place += angle * middle;
    }
}

#[test]
fn angles_are_found_again() {
    for part in [-0.49, -0.25, -0.1, -1e-6, 0.0, 0.2, 0.3, 0.499] {
        let cycles = Complex::turn(TAU * part).times(3.0).cycles();
        assert!((cycles - part).abs() < 1e-12, "{cycles}, not {part}");
    }
}

#[test]
fn a_spectrum_shows_a_weak_tone_beside_a_strong_one() {
    let sound = sine(3_000.0, 48_000, 4_096).into_iter();
    let weak = sine(9_000.0, 48_000, 4_096);
    let sound: Vec<_> = sound
        .zip(weak)
        .map(|(one, other)| one + 1e-7 * other)
        .collect();
    let spectrum = spectrum(&sound);
    assert!((db(spectrum[768]) + 140.0).abs() < 1e-3);
    let rest = spectrum
        .iter()
        .enumerate()
        .filter(|(bin, _)| bin % 256 != 0);
    let floor = db(highest(rest.map(|(_, level)| *level)));
    assert!(floor < -300.0, "{floor} dB");
}

#[test]
fn only_highs_are_left_of_a_leap() {
    for rate in [44_100, 192_000] {
        let level = |sound: &[f64]| {
            let highs = highs(sound, rate);
            let middle = &highs[highs.len() / 4..highs.len() * 3 / 4];
            db(highest(middle.iter().map(|sample| sample.abs())))
        };
        let length = whole(0.1 * f64::from(rate));
        assert!(level(&pad(rate, length)) < -138.0);
        assert!(level(&sine(6_000.0, rate, length)).abs() < 0.05);
    }
}

#[test]
fn only_what_a_control_offers_is_measured() {
    let controls = [
        Control::choice("kind", "Kind", &["bell", "cut"], "bell"),
        Control::number("q", "Q", "", [0.1, 10.0], 1.0),
    ];
    let read = |argument: &str| Settings::read(&controls, [argument.to_owned()]);
    assert_eq!(read("q=2.5").expect("a value").number("q"), 2.5);
    assert_eq!(read("q=2.5").expect("a value").choice("kind"), "bell");
    for wrong in ["q", "q=11", "q=NaN", "kind=tilt", "width=3"] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

/// Sines whose loudness is known from ITU-R BS.1770-5 and EBU Tech 3341, and one in the bass, which
/// counts less by what the second filter takes away from it: a low cut at 38.135 Hz with a Q of 0.5, which
/// lets highs through 0.043 dB louder than they were.
#[test]
fn loudness_is_that_of_the_standards() {
    let tone = |hertz: f64, level: f64| -> Vec<f32> {
        let sine = sine(hertz, RATE, 10 * 48_000).into_iter();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "sound needs no more digits"
        )]
        let sine = sine.map(|sample| (math::db_to_gain(level) * sample) as f32);
        sine.collect()
    };
    let one = loudness(&[tone(997.0, 0.0)]);
    assert!((one + 3.01).abs() < 0.01, "{one}");
    let both = loudness(&vec![tone(1_000.0, -23.0); 2]);
    assert!((both + 23.0).abs() < 0.02, "{both}");
    let bass = loudness(&[tone(40.0, 0.0)]);
    let share = 38.135 / 40.0;
    let known = -3.01 - 0.691 + 0.043 - 2.0 * db_of_power(1.0 + share * share);
    assert!((bass - known).abs() < 0.03, "{bass}, not {known}");
}

#[test]
fn a_loop_has_no_seam() {
    let steepest = |channel: &[f32]| {
        let steps = channel.windows(2).map(|two| (two[1] - two[0]).abs());
        steps.max_by(f32::total_cmp).expect("many samples")
    };
    // The drums begin with a beat, which is a leap of its own.
    for name in ["bass", "vibraphone", "pad"] {
        for channel in music::named(name) {
            let seam = (channel[0] - channel[LOOP - 1]).abs();
            assert!(seam <= steepest(&channel), "{name}: {seam}");
        }
    }
}

// The measurements have to work for every kind of node. These have what an equalizer has not:
// latency, a sound that comes again much later, and one that rings on.

fn limiter<S: tonemill_core::Sample>(rate: u32, layout: Layout) -> Rig<S> {
    Rig::new::<Limiter>(rate, layout, &[limiter::IN], limiter::OUT)
}

/// Its latency is known, and nothing that is compared comes late.
#[test]
fn a_node_with_latency_is_lined_up() {
    for rate in [44_100, 192_000] {
        let rig = limiter::<f64>(rate, Layout::stereo());
        assert!(rig.latency() > 200);
        assert_eq!(rig.latency_found(), rig.latency());
        // Below its ceiling it only delays the sound.
        let sound = vec![scaled(&sine(1_000.0, rate, 9_600), 0.1); 2];
        let heard = rig.play(&sound);
        let differences = heard.iter().flatten().zip(sound.iter().flatten());
        let differences = differences.map(|(one, other)| (one - other).abs());
        assert!(db(highest(differences)) < -140.0);
        let answer = rig.impulse_response(SHORT);
        assert!((answer[0] - 1.0).abs() < 1e-6, "{}", answer[0]);
    }

    let rig = limiter::<f32>(RATE, Layout::stereo());
    let sound = music::named("all together");
    let heard = looped(&[&sound], 1, |sound| rig.play(sound[0]));
    let differences = heard.iter().flatten().zip(sound.iter().flatten());
    let differences = differences.map(|(one, other)| f64::from((one - other).abs()));
    assert!(db(highest(differences)) < -120.0);
}

/// All that a report on a limiter needs: its false tones, noise, what it leaves alone, and its cost.
#[test]
fn a_limiter_can_be_measured() {
    let rig = limiter::<f64>(RATE, Layout::mono());
    let soft = play_tones(&rig, &[(1_000.0, -12.0)], 500.0).added();
    let loud = rig.with(limiter::CEILING, Decibels(-12.0));
    let loud = play_tones(&loud, &[(1_000.0, -9.0), (1_050.0, -9.0)], 500.0).added();
    assert!(soft < -120.0 && loud > soft + 100.0, "{soft} and {loud} dB");

    let [single, once, _] = roundings(
        &limiter(RATE, Layout::mono()),
        &limiter(RATE, Layout::mono()),
    );
    let [single, once] = [single, once].map(|noise| db_of_power(power(&noise)));
    assert!((single - once).abs() < 20.0, "{single} and {once} dB");

    // It is asked only for what stays, and answers for all rates and layouts.
    let [all, _] = measure::unchanged::<f32>(limiter);
    assert_eq!(all, 1_209_600);
    let share = share(&limiter(RATE, Layout::stereo()), |_, _| {});
    assert!((0.0..100.0).contains(&share), "{share}%");
}

/// The curve of a sound and its echo is a comb, which shows only if the echo is heard at all.
#[test]
fn an_echo_belongs_to_the_answer() {
    let rig = Rig::<f64>::new::<Delay>(RATE, Layout::mono(), &[delay::IN], delay::OUT)
        .with(delay::TIME.at(0), Time::Seconds(0.3))
        .with(delay::FEEDBACK, Ratio(0.0))
        .with(delay::MIX, Ratio(0.5));
    let quiet_for = samples(400.0, RATE);
    let answer = rig.impulse_response(quiet_for);
    let loudest = |sound: &[f64]| {
        let samples = sound.iter().enumerate();
        let (place, sample) = samples
            .max_by(|(_, one), (_, other)| one.abs().total_cmp(&other.abs()))
            .expect("a sound");
        (place, *sample)
    };
    let (dry_at, dry) = loudest(&answer[..1_000]);
    let (echo_at, echo) = loudest(&answer[1_000..]);
    assert_eq!((dry_at, echo_at + 1_000), (0, 14_400));

    // At a multiple of a third of 10 Hz both add up, and half way between two they cancel.
    let waves = measure::response(&rig, quiet_for, &[1_000.0, 1_000.0 + 5.0 / 3.0]);
    for (wave, expected) in waves.iter().zip([dry + echo, dry - echo]) {
        let size = wave.power().sqrt();
        assert!((size - expected).abs() < 0.01, "{size}, not {expected}");
    }
}

/// The decay is found in the answer by adding up all that is still to come, after Schroeder.
#[test]
fn a_reverb_can_be_measured() {
    let rig = Rig::<f64>::new::<Reverb>(RATE, Layout::stereo(), &[reverb::IN], reverb::OUT)
        .with(reverb::DECAY, Seconds(1.0))
        .with(reverb::HIGH_DECAY_RATIO, Ratio(1.0))
        .with(reverb::MOVEMENT, Ratio(0.0));
    let answer = rig.impulse_response(samples(200.0, RATE));
    assert!(answer.len() > samples(2_000.0, RATE));
    let left = |ms: f64| {
        let rest = answer[samples(ms, RATE)..].iter();
        db_of_power(rest.map(|sample| sample * sample).sum())
    };
    let fallen = left(300.0) - left(800.0);
    assert!((fallen - 30.0).abs() < 3.0, "{fallen} dB in half a second");

    let places = places(RATE, 1_000.0);
    let waves = measure::response(&rig, samples(200.0, RATE), &places);
    let line = Filtered {
        name: "Reverb".to_owned(),
        ink: Ink::Kind(0),
        places,
        waves,
    };
    let [gain, phase] = &measure::bode(&[line])[..] else {
        panic!("a line in each part")
    };
    assert_eq!((gain.place, phase.place), (Place::Graph, Place::Below));
    assert!(
        phase
            .points
            .windows(2)
            .all(|two| (two[1].1 - two[0].1).abs() <= 180.0)
    );

    let rig = Rig::<f32>::new::<Reverb>(RATE, Layout::stereo(), &[reverb::IN], reverb::OUT)
        .with(reverb::MOVEMENT, Ratio(0.0));
    let sound = music::named("drums");
    let [once, twice] = [2, 3].map(|before| looped(&[&sound], before, |sound| rig.play(sound[0])));
    let apart = (loudness(&once) - loudness(&twice)).abs();
    assert!(apart < 0.1, "{apart} dB");
    // At nothing but the original, every bit stays.
    let dry = |rate, layout| {
        Rig::<f32>::new::<Reverb>(rate, layout, &[reverb::IN], reverb::OUT)
            .with(reverb::MIX, Ratio(0.0))
    };
    let sound = measure::hard_noise(2, 9_600);
    let [_, changed] = compared(&dry(RATE, Layout::stereo()).play(&sound), &sound);
    assert_eq!(changed, 0);
}

/// The phase of a steep cut goes on for two half turns and more, and begins or ends near 0° where the
/// cut lets the sound through.
#[test]
fn the_phase_lies_near_nothing_where_a_filter_does_nothing() {
    let phases = |model: Analog| -> Vec<(f64, f64)> {
        let places = places(192_000, 1_000.0);
        let line = Filtered {
            name: "Cut".to_owned(),
            ink: Ink::Model,
            waves: places.iter().map(|hertz| model.response(*hertz)).collect(),
            places,
        };
        measure::bode(&[line]).remove(1).points
    };
    let low_cut = phases(Analog::steep(Analog::low_cut, 1_000.0, 0.707));
    let high_cut = phases(Analog::steep(Analog::high_cut, 1_000.0, 0.707));
    let last = low_cut.len() - 1;
    assert!(low_cut[0].1 > 350.0 && low_cut[last].1.abs() < 5.0);
    assert!(high_cut[0].1.abs() < 5.0 && high_cut[last].1 < -350.0);
}

/// A swing that gets smaller by a tenth part of e in each millisecond passes its end every half
/// millisecond, and is seen until 1.2 / 200 of it are left.
#[test]
fn a_tail_that_swings_ends_with_its_last_swing_that_is_seen() {
    let swing = |size: f64, rest: f64| -> Vec<_> {
        let times = (0..200_000).map(|place| 0.01 * f64::from(place));
        let levels = times.map(|ms| (ms, rest + size * math::exp(-0.1 * ms) * math::cos(TAU * ms)));
        levels.collect()
    };
    // At 10 * ln(0.2 / 0.006) = 35.1 ms.
    assert_eq!(measure::end_of_tail(&swing(0.2, 0.0), 0.0), 40.0);
    assert_eq!(measure::end_of_tail(&swing(0.2, 1.0), 0.0), 40.0);
    // A shift of the end does not matter, but the height does: 10 * ln(200 * 0.2 / 4.2) = 22.5 ms.
    assert_eq!(measure::end_of_tail(&swing(0.2, 4.0), 0.0), 25.0);
    // Nothing moves, or it never rests.
    assert_eq!(measure::end_of_tail(&swing(0.0, 1.0), 3.7), 4.0);
    assert_eq!(
        measure::end_of_tail(&[(0.0, 1.0), (3_000.0, 1.0), (4_000.0, 0.0)], 0.0),
        2_000.0
    );
}

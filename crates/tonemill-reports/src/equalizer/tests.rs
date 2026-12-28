//! Whether the measurements of the equalizer are right, each checked in a second way.

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Kind};
use tonemill_nodes::tools::{self, FilterKind};

use super::REPORT;
use super::measure::{Band, Reaction, added, empty, gain_over_time, plain_bell, repeated};
use crate::measure::{RATES, SHORT, burst, power, roundings};
use crate::poles::Section;
use crate::report::Settings;
use crate::rig::{Decibels, Layout, Plain, Rig};
use crate::signal::{
    Complex, db, db_of_power, logarithmic, noise, number, scaled, sine, spectrum, transform, whole,
    whole_cycles,
};

/// Gain and phase of a band for a steady sine, once everything has settled.
fn with_a_sine(band: Band, rate: u32, hertz: f64) -> (f64, Complex) {
    const LENGTH: usize = 1 << 13;
    let hertz = whole_cycles(hertz, rate, LENGTH);
    let sound = sine(hertz, rate, 4 * LENGTH);
    let rig: Rig<f64> = band.alone(rate, Layout::mono());
    let heard = rig.play(std::slice::from_ref(&sound)).remove(0);
    let bin = whole(hertz / f64::from(rate) * number(LENGTH));
    let [heard, sound] = [heard, sound].map(|sound| transform(&sound[3 * LENGTH..])[bin]);
    (hertz, heard / sound)
}

#[test]
fn a_steady_sine_gives_the_same_curve_as_an_impulse() {
    let bands = [
        // Where the search finds the largest difference.
        (48_000, Band::new(Kind::HighCut24, 10_000.0, 0.0, 2.0)),
        (44_100, Band::new(Kind::LowCut24, 12_600.0, 0.0, 2.0)),
        (44_100, plain_bell(12_000.0)),
        (96_000, Band::new(Kind::LowShelf, 300.0, -18.0, 0.3)),
        (192_000, Band::new(Kind::HighShelf, 9_000.0, 18.0, 5.0)),
    ];
    for (rate, band) in bands {
        for hertz in [1_000.0, 9_500.0, 19_400.0] {
            let (hertz, with_sine) = with_a_sine(band, rate, hertz);
            let with_impulse = band.response(rate, &[hertz])[0];
            let distance = (with_sine - with_impulse).level();
            assert!(
                distance < -150.0,
                "{band:?}, {hertz} of {rate} Hz: {distance} dB"
            );
        }
    }
}

/// The nodes have formulas of their own for the analog filters. Both were written down separately.
#[test]
fn the_formulas_agree_with_those_that_the_filters_follow() {
    let pairs = [
        (FilterKind::Bell, Kind::Bell),
        (FilterKind::LowShelf, Kind::LowShelf),
        (FilterKind::HighShelf, Kind::HighShelf),
        (FilterKind::LowCut, Kind::LowCut12),
        (FilterKind::HighCut, Kind::HighCut12),
    ];
    for (theirs, ours) in pairs {
        for (gain, q) in [(-18.0, 0.3), (6.0, 0.707), (12.0, 2.0)] {
            let model = Band::new(ours, 3_000.0, gain, q).model();
            let band = tools::Band {
                kind: theirs,
                hertz: 3_000.0,
                q,
                gain,
            };
            for hertz in logarithmic(20.0, 96_000.0, 40) {
                let (ours, theirs) = (model.level(hertz), band.level(hertz));
                assert!((ours - theirs).abs() < 1e-9, "{theirs} dB at {hertz} Hz");
            }
        }
    }
}

/// A band that does not react stands still, and one that does is seen to end where a plain tone at
/// the same level ends.
#[test]
fn a_gain_over_time_ends_where_a_plain_measurement_does() {
    let rate = 48_000;
    let side = burst(1_000.0, rate, [100.0, 600.0, 600.0]);
    let reaction = |ratio| Reaction::new(ratio, 5.0, 50.0);
    let band = Band::new(Kind::Bell, 1_000.0, 3.0, 1.0);
    let still = gain_over_time(band, reaction(1.0), rate, 2_000.0, &side);
    let expected = band.response(rate, &[2_000.0])[0].level();
    assert!((still[4_000] - expected).abs() < 1e-9);

    let moved = gain_over_time(band, reaction(4.0), rate, 1_000.0, &side);
    let rig: Rig<f64> = reaction(4.0).put(band.alone(rate, Layout::mono()));
    let tone = scaled(&sine(1_000.0, rate, 24_000), 0.5);
    let heard = rig.play(&[tone]).remove(0);
    let plain = db_of_power(2.0 * power(&heard[19_200..])) - db(0.5);
    let end = moved[moved.len() - 1];
    assert!((end - plain).abs() < 0.01, "{end} dB, not {plain}");
}

/// The noise of `f64` is found by comparing two runs. For `f32` there is something exact to compare
/// with, and both ways have to agree.
#[test]
fn two_runs_show_as_much_noise_as_a_comparison_with_something_exact() {
    let band = Band::new(Kind::Bell, 1_000.0, 12.0, 1.0);
    let [exact, _, _] = roundings(&repeated(band, 4, 48_000), &repeated(band, 4, 48_000));
    let level = |sound: &[f64]| db_of_power(power(sound));
    // The same in `f32`: once as it is, and once at three quarters of the level.
    let run = |factor: f32| -> Vec<f64> {
        let rig = [6.0, -6.0, 3.0, -3.0].iter().zip(0..).fold(
            empty::<f32>(48_000, Layout::mono(), 4),
            |rig, (gain, place)| {
                rig.with(equalizer::GAIN.at(place), Decibels(*gain))
                    .with(equalizer::Q.at(place), Plain(1.0))
            },
        );
        let sound = noise(3, 65_536).into_iter();
        // Few enough digits that three quarters of it are exact too.
        #[expect(clippy::cast_possible_truncation, reason = "it fits")]
        let sound = sound.map(|sample| ((sample * 65_536.0).floor() / 262_144.0) as f32 * factor);
        let heard = rig.play(&[sound.collect()]).remove(0);
        heard
            .iter()
            .map(|sample| f64::from(*sample) / f64::from(factor))
            .collect()
    };
    let two: Vec<_> = run(1.0)
        .iter()
        .zip(run(0.75))
        .map(|(one, other)| one - other)
        .collect();
    let (two, exact) = (level(&two), level(&exact));
    // Two runs have the noise of both, and that of the quieter one counts more.
    assert!((0.0..8.0).contains(&(two - exact)), "{two} and {exact} dB");
}

/// What is added is found by taking the tone away. Here the lines of a spectrum are added up instead,
/// for the same tone beside a transform of another length.
#[test]
fn what_is_added_is_all_that_a_spectrum_shows_beside_the_tone() {
    const LENGTH: usize = 1 << 16;
    let reaction = Reaction::new(4.0, 1.0, 10.0);
    let rig: Rig<f64> = reaction.put(plain_bell(60.0).alone(48_000, Layout::mono()));
    // This moves it by a fraction of a hertz, which matters little so far above 20 Hz.
    let hertz = whole_cycles(60.0, 48_000, LENGTH);
    let sound = scaled(&sine(hertz, 48_000, 4 * LENGTH), 0.5);
    let heard = rig.play(&[sound]).remove(0).split_off(3 * LENGTH);
    let spectrum = spectrum(&heard);
    let own = whole(hertz / 48_000.0 * number(LENGTH));
    let others = spectrum.iter().enumerate();
    let others = others.filter(|(bin, _)| *bin > 0 && *bin != own);
    let others = others.map(|(_, level)| level * level).sum::<f64>();
    let expected = db_of_power(others) - db(spectrum[own]);
    let [_, found] = added(&rig, 60.0, false, 3_000.0);
    assert!((found - expected).abs() < 0.5, "{found}, not {expected} dB");
}

/// Poles and zeros say all about a filter, so its curve has to follow from them.
#[test]
fn poles_and_zeros_give_the_curve_again() {
    let bands = [
        Band::new(Kind::Bell, 12_000.0, 12.0, 1.0),
        Band::new(Kind::Bell, 20.0, -18.0, 10.0),
        Band::new(Kind::Bell, 20.0, 18.0, 0.1),
        Band::new(Kind::LowShelf, 300.0, -18.0, 0.3),
        Band::new(Kind::HighShelf, 30_000.0, 18.0, 5.0),
        Band::new(Kind::LowCut12, 20.0, 0.0, 0.707),
        Band::new(Kind::LowCut24, 60.0, 0.0, 10.0),
        Band::new(Kind::HighCut24, 10_000.0, 0.0, 2.0),
        Band::new(Kind::HighCut12, 40_000.0, 0.0, 0.1),
    ];
    let places = [20.0, 1_000.0, 9_500.0, 19_400.0];
    for rate in RATES {
        for band in bands {
            let sections = band.sections(rate);
            for (hertz, measured) in places.iter().zip(band.response(rate, &places)) {
                let turn = hertz / f64::from(rate);
                let found = sections
                    .iter()
                    .fold(Complex::ONE, |all, section| all * section.response(turn));
                let distance = (found - measured).level();
                assert!(
                    distance < -115.0,
                    "{band:?}, {hertz} of {rate} Hz: {distance} dB"
                );
            }
        }
    }
}

#[test]
fn a_neutral_band_has_no_poles() {
    let band = Band::new(Kind::Bell, 1_000.0, 0.0, 1.0);
    let answer = band
        .alone::<f64>(48_000, Layout::mono())
        .impulse_response(SHORT);
    let [poles, zeros] = Section::curves(&[Section::of(&answer)]);
    assert!(poles.points.is_empty() && zeros.points.is_empty());
}

#[test]
fn a_band_without_gain_gives_the_loop_back() {
    let comparison = REPORT
        .comparisons
        .iter()
        .find(|one| one.name == "hear-band");
    let comparison = comparison.expect("one with a band");
    let gain = [String::from("gain=0")];
    let settings = Settings::read(comparison.controls, gain).expect("a gain of 0");
    let [before, after] = (comparison.make)(&settings);
    assert_eq!(before, after);
}

/// Nothing that comes after the end of the axis would be seen, and little before it stays empty.
#[test]
fn a_step_is_shown_until_it_rests() {
    // Each with where it goes, by the gain of its model at 0 Hz.
    let bands = [
        (Band::new(Kind::Bell, 12_000.0, 12.0, 1.0), 1.0),
        (Band::new(Kind::Bell, 20.0, 18.0, 10.0), 1.0),
        (Band::new(Kind::LowShelf, 100.0, 12.0, 1.0), 3.981_07),
        (Band::new(Kind::HighShelf, 5_000.0, -18.0, 0.707), 1.0),
        (Band::new(Kind::LowCut12, 300.0, 0.0, 3.0), 0.0),
        (Band::new(Kind::LowCut24, 20.0, 0.0, 10.0), 0.0),
        (Band::new(Kind::HighCut24, 20_000.0, 0.0, 0.707), 1.0),
        (Band::new(Kind::HighCut12, 1_000.0, 0.0, 10.0), 1.0),
        (Band::new(Kind::Bell, 1_000.0, 0.0, 1.0), 1.0),
    ];
    for (band, rest) in bands {
        for rate in [44_100, 192_000] {
            let [model, heard] = band.step(rate);
            let highest = model
                .points
                .iter()
                .fold(1.2, |high, (_, level)| math::max(high, *level));
            let lowest = model
                .points
                .iter()
                .fold(0.0, |low, (_, level)| math::min(low, *level));
            let height = highest - lowest;
            let (end, _) = model.points[model.points.len() - 1];
            assert_eq!(end, heard.points[heard.points.len() - 1].0);
            let off = |ms: f64| (band.model().step_response(0.001 * ms) - rest).abs() / height;
            let most = |from: f64, to: f64| {
                let places =
                    (0..=5_000).map(|place| from + (to - from) * f64::from(place) / 5_000.0);
                places.map(off).fold(0.0, math::max)
            };
            let [later, earlier] = [most(end, 4.0 * end), most(0.6 * end, end)];
            assert!(
                later < 0.01,
                "{band:?} at {rate} Hz still moves by {later} after {end} ms"
            );
            let shortest = end <= 1.25 * math::max(1_000.0 / band.hertz, 0.2);
            assert!(
                earlier > 0.003 || shortest,
                "{band:?} at {rate} Hz rests before {end} ms"
            );
            assert!(heard.points.len() < 3_000, "{} points", heard.points.len());
        }
    }
}

#[test]
fn a_step_follows_its_model() {
    for kind in [
        Kind::Bell,
        Kind::LowShelf,
        Kind::HighShelf,
        Kind::LowCut24,
        Kind::HighCut12,
    ] {
        let band = Band::new(kind, 500.0, -9.0, 2.0);
        let [_, heard] = band.step(192_000);
        for (ms, level) in &heard.points[..heard.points.len() - 1] {
            let wanted = band.model().step_response(0.001 * ms);
            assert!(
                (level - wanted).abs() < 0.01,
                "{kind:?} at {ms} ms: {level}, not {wanted}"
            );
        }
    }
}

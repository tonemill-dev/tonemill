//! Whether the measurements are right, each checked in a second way, and whether the pages still say
//! what is measured.

use std::f64::consts::TAU;

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Kind};
use tonemill_nodes::tools::{self, FilterKind};

use crate::analog::Analog;
use crate::equalizer::REPORT;
use crate::equalizer::measure::{
    Band, Reaction, burst, gain_over_time, highs, pad, plain_bell, roundings, strongest_other,
};
use crate::music::{self, LOOP, RATE};
use crate::report::{Settings, fill, playable};
use crate::rig::{Decibels, Layout, Plain, Rig};
use crate::signal::{
    Complex, db, db_of_power, highest, logarithmic, loudness, number, scaled, sine, spectrum,
    transform, whole, whole_cycles,
};

const MEASURED: &str = include_str!("../../../docs/reports/equalizer/measured.json");
const COST: &str = include_str!("../../../docs/reports/equalizer/cost.json");
const PATH: &str = include_str!("../../../docs/reports/equalizer/path.json");
const TEXT: &str = include_str!("../../../docs/reports/equalizer/index.html");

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
    let model = Band::new(Kind::LowShelf, 1_000.0, 9.0, 1.0).model();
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

/// A band that does not react stands still, and one that does is seen to end where a plain tone at
/// the same level ends.
#[test]
fn a_gain_over_time_ends_where_a_plain_measurement_does() {
    let rate = 48_000;
    let side = burst(1_000.0, rate, [100.0, 600.0, 600.0]);
    let reaction = |ratio| Reaction {
        threshold: -24.0,
        ratio,
        attack: 5.0,
        release: 50.0,
    };
    let band = Band::new(Kind::Bell, 1_000.0, 3.0, 1.0);
    let still = gain_over_time(band, reaction(1.0), rate, 2_000.0, &side);
    let expected = band.response(rate, &[2_000.0])[0].level();
    assert!((still[4_000] - expected).abs() < 1e-9);

    let moved = gain_over_time(band, reaction(4.0), rate, 1_000.0, &side);
    let rig: Rig<f64> = reaction(4.0).put(band.alone(rate, Layout::mono()));
    let tone = scaled(&sine(1_000.0, rate, 24_000), 0.5);
    let heard = rig.play(&[tone]).remove(0);
    let power = heard[19_200..]
        .iter()
        .map(|sample| sample * sample)
        .sum::<f64>()
        / 4_800.0;
    let plain = db_of_power(2.0 * power) - db(0.5);
    let end = moved[moved.len() - 1];
    assert!((end - plain).abs() < 0.01, "{end} dB, not {plain}");
}

/// The noise of `f64` is found by comparing two runs. For `f32` there is something exact to compare
/// with, and both ways have to agree.
#[test]
fn two_runs_show_as_much_noise_as_a_comparison_with_something_exact() {
    let band = Band::new(Kind::Bell, 1_000.0, 12.0, 1.0);
    let [exact, _, _] = roundings(band, 4, 48_000);
    let level = |sound: &[f64]| {
        let power = sound.iter().map(|sample| sample * sample).sum::<f64>();
        db_of_power(power / number(sound.len()))
    };
    // The same in `f32`: once as it is, and once at three quarters of the level.
    let run = |factor: f32| -> Vec<f64> {
        let rig = [6.0, -6.0, 3.0, -3.0].iter().zip(0..).fold(
            crate::equalizer::measure::empty::<f32>(48_000, Layout::mono(), 4),
            |rig, (gain, place)| {
                rig.with(equalizer::GAIN.at(place), Decibels(*gain))
                    .with(equalizer::Q.at(place), Plain(1.0))
            },
        );
        let sound = crate::signal::noise(3, 65_536).into_iter();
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

#[test]
fn a_known_distortion_is_measured_as_large_as_it_is() {
    // Below 30 Hz the level of a band moves within each cycle, which bends the tone.
    let reaction = Reaction {
        threshold: -24.0,
        ratio: 4.0,
        attack: 1.0,
        release: 150.0,
    };
    let rig: Rig<f64> = reaction.put(plain_bell(20.0).alone(48_000, Layout::mono()));
    let found = strongest_other(&rig, 48_000, 20.0, 3_000.0);
    // The same by taking the tone away: what is left is little more than the strongest harmonic.
    let tone = whole_cycles(20.0, 48_000, 1 << 14);
    let sound = scaled(&sine(tone, 48_000, 1 << 18), 0.5);
    let heard = rig
        .play(&[sound])
        .remove(0)
        .split_off((1 << 18) - (1 << 14));
    let waves = transform(&heard);
    let own = 7;
    let wave = waves[own].times(2.0 / number(heard.len()));
    let left = heard.iter().enumerate().map(|(place, sample)| {
        let turn = Complex::turn(TAU * number(own * place) / number(heard.len()));
        sample - (wave * turn).real
    });
    let power = left.map(|sample| sample * sample).sum::<f64>() / number(heard.len());
    let left = db_of_power(2.0 * power) - wave.level();
    assert!(
        (found..found + 3.0).contains(&left),
        "{found}, and {left} dB in all"
    );
}

#[test]
fn the_page_says_what_is_measured() {
    let measured = REPORT.measured();
    assert!(
        measured == MEASURED,
        "measured.json is out of date. Run `cargo run --release -p tonemill-reports -- equalizer \
         write`, and read again what the text says about the numbers that change"
    );
    let facts = (REPORT.facts)();
    let (filled, others) = fill(TEXT, &facts);
    for (old, new) in TEXT.lines().zip(filled.lines()) {
        assert_eq!(old, new, "a number in the text is out of date");
    }
    // Time cannot be measured again, so those are only known by name.
    let costs = others.iter().all(|name| name.starts_with("cost-"));
    assert!(costs, "nothing measures {others:?}");
    for (name, _) in facts {
        let place = format!("<data value=\"{name}\">");
        assert!(TEXT.contains(&place), "no text uses {name}");
    }
}

#[test]
fn every_graph_can_be_drawn_and_has_its_place_in_the_text() {
    for graph in REPORT.graphs {
        let place = format!("data-graph=\"{}\"", graph.name);
        assert_eq!(TEXT.matches(&place).count(), 1, "{}", graph.name);
    }
    assert_eq!(TEXT.matches("data-graph=").count(), REPORT.graphs.len());
    assert!(COST.contains("\"machine\""));
}

/// The drawing of the signal path shows on what each parameter acts, so none may be missing.
#[test]
fn the_drawing_names_every_parameter() {
    let rig: Rig<f32> = plain_bell(1_000.0).alone(RATE, Layout::mono());
    let mut parameters = rig.parameters();
    parameters.dedup();
    assert!(parameters.len() > 5, "{parameters:?}");
    for name in parameters {
        assert!(PATH.contains(&format!("\"{name}\"")), "{name} is missing");
    }
}

#[test]
fn only_what_a_control_offers_is_measured() {
    let controls = REPORT.graph("magnitude").expect("a graph").controls;
    let read = |argument: &str| Settings::read(controls, [argument.to_owned()]);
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
    let known = -3.01 - 0.691 + 0.043 - 20.0 * (1.0_f64 + share * share).log10();
    assert!((bass - known).abs() < 0.03, "{bass}, not {known}");
}

/// Every comparison, as the page gets it at first.
#[test]
fn both_sides_of_a_comparison_fit_each_other() {
    for comparison in REPORT.comparisons {
        let name = comparison.name;
        let sides = (comparison.make)(&Settings::defaults(comparison.controls));
        for side in &sides {
            assert_eq!(side.len(), 2, "{name}");
            assert!(side.iter().all(|channel| channel.len() == LOOP), "{name}");
            let level = loudness(side);
            assert!((-32.0..-10.0).contains(&level), "{name}: {level} LUFS");
        }
        assert_ne!(sides[0], sides[1], "{name}: nothing to hear");
        let bytes = playable(&sides);
        assert_eq!(bytes.len(), 4 * (1 + 4 * LOOP), "{name}");
        let times = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let after = loudness(&sides[1]) - db(f64::from(times));
        assert!((after - loudness(&sides[0])).abs() < 1e-3, "{name}");
        let place = format!("data-comparison=\"{name}\"");
        assert!(TEXT.contains(&place), "{name} has no place in the text");
    }
}

/// Where a loop begins again, it goes on as if it had never ended.
#[test]
fn a_loop_has_no_seam() {
    let steepest = |channel: &[f32]| {
        let steps = channel.windows(2).map(|two| (two[1] - two[0]).abs());
        steps.fold(0.0, f32::max)
    };
    // The drums begin with a beat, which is a leap of its own.
    for name in ["bass", "vibraphone", "pad"] {
        for channel in music::named(name) {
            let seam = (channel[0] - channel[LOOP - 1]).abs();
            assert!(seam <= steepest(&channel), "{name}: {seam}");
        }
    }
    for comparison in REPORT.comparisons {
        let [_, after] = (comparison.make)(&Settings::defaults(comparison.controls));
        for channel in after {
            let seam = (channel[0] - channel[LOOP - 1]).abs();
            assert!(seam <= steepest(&channel), "{}: {seam}", comparison.name);
        }
    }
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

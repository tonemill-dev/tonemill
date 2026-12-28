//! The filters of voices: against their analog models, at full resonance, and side by side.

use std::f64::consts::{SQRT_2, TAU};

use tonemill_core::{ControlStep, SampleRate, math};
use tonemill_nodes::tools::{
    Memory, Pass, Slope, VoiceBand, VoiceFilter, VoiceFilterPart, VoiceResponseLine,
};

use crate::support::{STEP, bin, db, false_tones, noise, number, rate, step};

const PASSES: [Pass; 3] = [Pass::Low, Pass::Band, Pass::High];
const SLOPES: [Slope; 2] = [Slope::Db12, Slope::Db24];

fn process(filter: &mut VoiceFilter, line: &VoiceResponseLine, first: usize, sound: &mut [f64]) {
    VoiceFilter::process_all(
        [VoiceFilterPart {
            filter,
            line,
            sound,
        }],
        first,
    );
}

/// The level of an analog filter in decibels, by the usual formulas for its sections.
fn analog(band: &VoiceBand, frequency: f64) -> f64 {
    let f = frequency / band.hertz;
    let left = 1.0 - band.resonance;
    // Of all filters of fourth order that raise nothing, the one with the sharpest corner.
    let widths = [2.0 * math::cos(TAU / 16.0), 2.0 * math::sin(TAU / 16.0)];
    let section = |widest: f64, width: f64| {
        let above = match band.pass {
            Pass::Low => 1.0,
            Pass::Band => widest * f,
            Pass::High => f * f,
            _ => panic!("no formula for {:?}", band.pass),
        };
        let one = 1.0 - f * f;
        above / (one * one + width * width * f * f).sqrt()
    };
    db(match band.slope {
        Slope::Db12 => section(SQRT_2, SQRT_2 * left * left.sqrt()),
        Slope::Db24 => {
            section(widths[0], widths[0]) * section(widths[1], widths[1] * left * left.sqrt())
        }
        _ => panic!("no formula for {:?}", band.slope),
    })
}

fn level(band: &VoiceBand, rate: SampleRate, frequency: f64) -> f64 {
    let hz = f64::from(rate.hz());
    let response = band.response(rate);
    let line = VoiceResponseLine::new(response, response, 0, step());
    // Long enough for the narrowest one here to fade.
    let samples = (0..).take_while(|place| number(*place) < 32.0 / band.hertz * hz);
    let mut answer: Vec<f64> = samples.map(|_| 0.0).collect();
    answer[0] = 1.0;
    process(&mut VoiceFilter::default(), &line, 0, &mut answer);
    let turned = |turn: f64| {
        let turn = |(place, sample): (usize, &f64)| {
            sample * math::sin(TAU * ((number(place) * frequency / hz).fract() + turn))
        };
        answer.iter().enumerate().map(turn).sum::<f64>()
    };
    let (sin, cos) = (turned(0.0), turned(0.25));
    db((sin * sin + cos * cos).sqrt())
}

#[test]
fn curves_are_those_of_analog_filters_up_to_20_khz() {
    // The rates at which voices are computed.
    for hz in [88_200, 192_000, 384_000, 1_411_200] {
        for pass in PASSES {
            for slope in SLOPES {
                for resonance in [0.0, 0.5, 0.8] {
                    for hertz in [200.0, 2_000.0, 9_000.0, 19_000.0] {
                        let band = VoiceBand {
                            pass,
                            slope,
                            hertz,
                            resonance,
                        };
                        for frequency in [150.0, 1_000.0, hertz, 12_000.0, 20_000.0] {
                            let analog = analog(&band, frequency);
                            let error = level(&band, rate(hz), frequency) - analog;
                            assert!(
                                error.abs() < 0.5 || analog < -40.0,
                                "{band:?} at {hz} Hz misses by {error} dB at {frequency} Hz"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// What a filter makes of a sound, in control steps as long as those of 48 kHz, whatever the rate.
fn heard(band: &VoiceBand, rate: SampleRate, seconds: f64, sound: impl Fn(f64) -> f64) -> Vec<f64> {
    let step = ControlStep::for_rate(rate);
    let mut filter = VoiceFilter::default();
    filter.start(band);
    let mut from = band.response(rate);
    let samples = (0..).take_while(|place| number(*place) < seconds * f64::from(rate.hz()));
    let mut sound: Vec<f64> = samples
        .map(|place| sound(number(place) / f64::from(rate.hz())))
        .collect();
    for sound in sound.chunks_exact_mut(step.samples()) {
        let to = band.response(rate);
        process(
            &mut filter,
            &VoiceResponseLine::new(from, to, 0, step),
            0,
            sound,
        );
        filter.end_step();
        from = to;
    }
    sound
}

fn peak(sound: &[f64]) -> f64 {
    sound
        .iter()
        .fold(0.0, |peak, sample| math::max(peak, sample.abs()))
}

#[test]
fn at_full_resonance_a_filter_sounds_by_itself_from_the_start() {
    for hz in [96_000, 384_000] {
        for pass in PASSES {
            for slope in SLOPES {
                for hertz in [110.0, 1_000.0, 9_000.0] {
                    let band = VoiceBand {
                        pass,
                        slope,
                        hertz,
                        resonance: 1.0,
                    };
                    let sound = heard(&band, rate(hz), 1.0, |_| 0.0);
                    let peaks: Vec<f64> = sound.chunks_exact(sound.len() / 20).map(peak).collect();
                    let (first, last) = (peaks[0], peaks[19]);
                    assert!((0.4..1.1).contains(&last), "{band:?} at {hz} Hz: {last}");
                    for peak in &peaks {
                        let change = db(peak / first);
                        assert!(change.abs() < 0.3, "{band:?} at {hz} Hz: {peaks:?}");
                    }
                    let crossings = sound
                        .windows(2)
                        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
                        .count();
                    let error = number(crossings) / (number(sound.len()) / f64::from(hz)) / hertz;
                    let limit = 0.002 + 2.0 / hertz;
                    assert!(
                        (error - 1.0).abs() < limit,
                        "{band:?} at {hz} Hz: {crossings}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_resonance_that_meets_a_tone_gets_no_louder_than_it_can_hold() {
    let hz = rate(96_000);
    for hertz in [100.0, 1_000.0, 10_000.0] {
        for (resonance, tone, limit) in [(0.9, 0.5, 10.0), (1.0, 0.5, 10.0), (1.0, 4.0, 24.0)] {
            let band = VoiceBand {
                pass: Pass::Low,
                slope: Slope::Db12,
                hertz,
                resonance,
            };
            let sound = heard(&band, hz, 1.0, |seconds| {
                tone * math::sin(TAU * (hertz * seconds).fract())
            });
            let peaks: Vec<f64> = sound.chunks_exact(4_800).map(peak).collect();
            let level = db(peaks[19]);
            assert!(level < limit, "{hertz} Hz, {resonance}, {tone}: {level} dB");
            // It gets there without swinging.
            let highest = db(peak(&peaks[1..]));
            assert!(
                highest < level + 3.0,
                "{hertz} Hz, {resonance}, {tone}: {peaks:?}"
            );
        }
    }
}

/// What holds a resonance must not beat with the harmonics of a note at some rate of its own.
#[test]
fn a_resonance_that_is_held_adds_no_tones_to_a_note() {
    let samples = 1 << 15;
    for hz in [88_200, 96_000] {
        for hertz in [110.0, 990.0, 1_700.0] {
            let tone = bin(hertz / f64::from(hz), samples);
            let hertz = number(tone) * f64::from(hz) / number(samples);
            // The first harmonics of a saw.
            let saw = |seconds: f64| {
                let sines = (1..=8).map(|harmonic: usize| {
                    let harmonic = number(harmonic);
                    math::sin(TAU * (harmonic * hertz * seconds).fract()) / harmonic
                });
                sines.sum::<f64>()
            };
            for resonance in [0.5, 0.8, 0.95] {
                let band = VoiceBand {
                    pass: Pass::Low,
                    slope: Slope::Db24,
                    hertz: 1.5 * hertz,
                    resonance,
                };
                let sound = heard(&band, rate(hz), 1.0, saw);
                let false_tones = false_tones(&sound[samples..2 * samples], tone);
                let what = format!("{resonance}, {hertz} at {hz} Hz");
                assert!(false_tones < -90.0, "{what}: {false_tones}");
            }
        }
    }
}

#[test]
fn a_quiet_sound_passes_as_through_a_filter_without_limit() {
    let hz = rate(96_000);
    let band = VoiceBand {
        pass: Pass::Low,
        slope: Slope::Db24,
        hertz: 1_000.0,
        resonance: 0.8,
    };
    let wave = |level: f64| move |seconds: f64| level * ((220.0 * seconds).fract() - 0.5);
    let quiet = heard(&band, hz, 0.2, wave(1.0 / 1_024.0));
    let louder = heard(&band, hz, 0.2, wave(0.125));
    for (quiet, louder) in quiet.iter().zip(&louder) {
        assert_eq!((128.0 * quiet).to_bits(), louder.to_bits());
    }
}

#[test]
fn filters_side_by_side_are_the_same_to_the_bit() {
    let hz = rate(96_000);
    let band = |voice: usize, moved: f64| VoiceBand {
        pass: PASSES[voice % 3],
        slope: SLOPES[voice / 2 % 2],
        hertz: 200.0 * number(voice + 1) + moved,
        resonance: 0.12 * number(voice),
    };
    let lines: Vec<_> = (0..9)
        .map(|voice| {
            // Some move, and some do not.
            let moved = if voice % 4 == 1 { 0.0 } else { 90.0 };
            let [from, to] = [0.0, moved].map(|moved| band(voice, moved).response(hz));
            VoiceResponseLine::new(from, to, 0, step())
        })
        .collect();
    let alone: Vec<_> = lines
        .iter()
        .map(|line| {
            let (mut filter, mut sound) = (VoiceFilter::default(), noise::<f64>(STEP));
            process(&mut filter, line, 0, &mut sound);
            (filter, sound)
        })
        .collect();
    for voices in 0..=9 {
        let mut together = vec![(VoiceFilter::default(), noise::<f64>(STEP)); voices];
        let parts = together
            .iter_mut()
            .zip(&lines)
            .map(|((filter, sound), line)| VoiceFilterPart {
                filter,
                line,
                sound,
            });
        VoiceFilter::process_all(parts, 0);
        assert_eq!(together, alone[..voices], "{voices} voices");
    }
}

#[test]
fn a_way_can_leave_from_the_middle_of_a_step() {
    let hz = rate(96_000);
    let band = |hertz| VoiceBand {
        pass: Pass::Low,
        slope: Slope::Db24,
        hertz,
        resonance: 0.3,
    };
    let [from, to, other] = [300.0, 900.0, 5_000.0].map(|hertz| band(hertz).response(hz));
    let line = VoiceResponseLine::new(from, to, 0, step());
    assert_eq!(line.at(0), from);

    // It bends without a leap, and still arrives at the end.
    let bent = VoiceResponseLine::new(line.at(12), other, 12, step());
    let answer = |line: &VoiceResponseLine, place: usize| {
        let mut sound = [1.0];
        process(&mut VoiceFilter::default(), line, place, &mut sound);
        sound[0]
    };
    let is_close = |one: f64, other: f64| (one - other).abs() < 1e-12;
    assert!(is_close(answer(&bent, 11), answer(&line, 11)));
    let arrived = VoiceResponseLine::new(other, other, 0, step());
    assert!(is_close(answer(&bent, STEP - 1), answer(&arrived, 0)));
}

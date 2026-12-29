//! Oscillators on their whole way, from the tables to the rate of the session.

use std::any::type_name;
use std::f64::consts::{PI, TAU};

use tonemill_core::profile::Fidelity;
use tonemill_core::{ControlStep, Line, Sample, math};
use tonemill_nodes::tools::{
    Factor, Harmonic, Lowerer, Memory, Phase, PhaseResponse, SoftSaturation, TableChoice, Wave,
};

use crate::support::{STEP, db, false_tones, noise, number, rate, spectrum, step};

/// Samples at the raised rate, and as many cycles as a tone has in them.
const SAMPLES: usize = 1 << 13;

/// Computes control steps of raised samples until the filters have settled, and then a whole
/// `SAMPLES` at the rate of the session.
fn lowered<S: Sample>(
    factor: Factor,
    fidelity: Fidelity,
    mut raised_step: impl FnMut(usize, &mut [S]),
) -> Vec<f64> {
    let mut lowerer = Lowerer::new(factor, fidelity, PhaseResponse::Minimum);
    let mut raised = vec![S::ZERO; STEP * factor.get()];
    let mut result = Vec::new();
    for index in 0..2 * SAMPLES / STEP {
        let mut sound = [S::ZERO; STEP];
        raised_step(index, &mut raised);
        lowerer.process(&raised, &mut sound);
        result.extend(sound.map(Into::into));
    }
    result.split_off(SAMPLES)
}

fn raised_step(factor: Factor) -> ControlStep {
    factor.step(step()).expect("a short step")
}

/// A pitch with so many cycles in `SAMPLES`, in cycles for each raised sample.
fn pitch(cycles: usize, factor: Factor) -> f64 {
    number(cycles) / number(SAMPLES * factor.get())
}

/// A pitch that stays, in cycles for each raised sample.
fn still(pitch: f64, factor: Factor) -> Line<f64> {
    Line::new(pitch, pitch, raised_step(factor))
}

/// The cycles in `SAMPLES` of the tone that is closest to this one. Their number is odd, so that what
/// folds back lands beside the harmonics.
fn whole_cycles(hertz: f64, hz: u32) -> usize {
    let cycles = (3..SAMPLES / 2).step_by(2);
    let closest = cycles.min_by_key(|cycles| {
        let far = number(*cycles) * f64::from(hz) / number(SAMPLES) - hertz;
        far.abs().to_bits()
    });
    closest.expect("a pitch")
}

/// A wave at a steady pitch, or a pulse of this width.
fn steady<S: Sample>(wave: &Wave<S>, hz: u32, cycles: usize, width: Option<f64>) -> Vec<f64> {
    let factor = Factor::X2;
    let choice = TableChoice::new(factor, rate(hz), step());
    let mut phase = Phase::default();
    let mut phases = [0; 2 * STEP];
    let pitch = still(pitch(cycles, factor), factor);
    lowered(factor, Fidelity::Full, |_, raised| {
        let tables = choice.follow(pitch);
        phase.advance(pitch, 0, &mut phases);
        match width {
            None => wave.read(tables, 0, &phases, raised),
            Some(width) => {
                let width = Line::new(width, width, raised_step(factor));
                wave.read_pulse(tables, width, 0, &phases, raised);
            }
        }
    })
}

/// Checks every line up to 0.9 of Nyquist. `level` is that of each harmonic, from the first one on.
fn check_lines(name: &str, sound: &[f64], cycles: usize, level: impl Fn(usize) -> f64) {
    let lines = spectrum(sound);
    let strongest = level(1);
    for (bin, line) in lines.iter().enumerate().take(SAMPLES * 9 / 20) {
        let wanted = if bin > 0 && bin % cycles == 0 {
            level(bin / cycles)
        } else {
            0.0
        };
        if wanted > 1e-4 * strongest {
            let change = db(line / wanted);
            assert!(change.abs() < 0.01, "{name}: line {bin} is off by {change}");
        } else {
            let wrong = db((line - wanted) / strongest);
            assert!(wrong < -120.0, "{name}: {wrong} dB in {bin}");
        }
    }
}

fn check_harmonics<S: Sample>(hz: u32, pitches: &[f64]) {
    let own = [(0.3, 0.4), (0.0, 0.0), (-0.2, 0.0), (0.0, 0.1), (0.05, 0.0)];
    let own = own.map(|(cosine, sine)| Harmonic { cosine, sine });
    let waves = [
        Wave::<S>::saw(rate(hz)),
        Wave::triangle(rate(hz)),
        Wave::sine(rate(hz)),
        Wave::from_harmonics(&own, rate(hz)).expect("finite levels"),
    ];
    let [saw, triangle, sine, other] = &waves;
    for hertz in pitches {
        let cycles = whole_cycles(*hertz, hz);
        let name = |wave: &str| format!("{wave} at {hertz} Hz, rate {hz}, {}", type_name::<S>());

        let sound = steady(saw, hz, cycles, None);
        check_lines(&name("saw"), &sound, cycles, |n| 2.0 / (PI * number(n)));
        let sound = steady(triangle, hz, cycles, None);
        check_lines(&name("triangle"), &sound, cycles, |n| {
            let odd = if n % 2 == 1 { 8.0 } else { 0.0 };
            odd / (PI * PI * number(n * n))
        });
        let sound = steady(sine, hz, cycles, None);
        check_lines(&name("sine"), &sound, cycles, |n| {
            if n == 1 { 1.0 } else { 0.0 }
        });
        let sound = steady(other, hz, cycles, None);
        check_lines(&name("own wave"), &sound, cycles, |n| {
            let level = |own: &Harmonic| (own.cosine * own.cosine + own.sine * own.sine).sqrt();
            own.get(n - 1).map_or(0.0, level)
        });
        let sound = steady(saw, hz, cycles, Some(0.3));
        check_lines(&name("pulse"), &sound, cycles, |n| {
            4.0 / (PI * number(n)) * math::sin(PI * 0.3 * number(n)).abs()
        });
    }
}

#[test]
fn every_harmonic_is_as_strong_as_its_formula_says_and_nothing_else_sounds() {
    // Pitches by chance, from 20 Hz to 10 kHz.
    let chance = noise::<f64>(16);
    let mut pitches = (chance.iter()).map(|chance| 447.2 * math::powf(500.0, 0.5 * *chance));
    let mut some = || -> Vec<f64> { pitches.by_ref().take(2).collect() };
    check_harmonics::<f32>(44_100, &some());
    check_harmonics::<f64>(48_000, &some());
    check_harmonics::<f64>(96_000, &some());
    check_harmonics::<f32>(192_000, &some());
    check_harmonics::<f32>(48_000, &[20.0, 10_000.0]);
}

/// The wave of a saw at a phase, with so many harmonics.
fn exact_saw(harmonics: usize, phase: u32) -> f64 {
    let angle = TAU * f64::from(phase) / 4_294_967_296.0;
    let sines = (1..=harmonics).map(|n| math::sin(angle * number(n)) / number(n));
    sines.sum::<f64>() * 2.0 / PI
}

/// Reads the raised samples of a control step at some phases.
type Read<'a> = &'a mut dyn FnMut(usize, &[u32], &mut [f64]);

#[test]
fn while_the_pitch_and_the_width_move_every_sample_is_right() {
    // At 48 kHz and twice that. All of these harmonics stay below 48 kHz, and at least 26 are heard.
    const HARMONICS: usize = 38;
    let (factor, wave) = (Factor::X2, Wave::<f64>::saw(rate(48_000)));
    // An octave has two tables, so it goes through all that is between them.
    let hertz = |step: usize| 900.0 + 300.0 * math::sin(TAU * number(step) / 97.0);
    let pitch = |step: usize| hertz(step) / 96_000.0;
    let width = |step: usize| 0.5 + 0.4 * math::sin(TAU * number(step) / 211.0);
    let pitches = |step: usize| Line::new(pitch(step), pitch(step + 1), raised_step(factor));
    let run = |read: Read<'_>| {
        let mut phase = Phase::default();
        let mut phases = [0; 2 * STEP];
        lowered(factor, Fidelity::Full, |step, raised| {
            phase.advance(pitches(step), 0, &mut phases);
            read(step, &phases, raised);
        })
    };
    let widths = |step: usize| Line::new(width(step), width(step + 1), raised_step(factor));

    let choice = TableChoice::new(factor, rate(48_000), step());
    let saw = run(&mut |step, phases, raised| {
        wave.read(choice.follow(pitches(step)), 0, phases, raised);
    });
    let pulse = run(&mut |step, phases, raised| {
        let tables = choice.follow(pitches(step));
        wave.read_pulse(tables, widths(step), 0, phases, raised);
    });
    let exact = run(&mut |_, phases, raised| {
        for (sample, phase) in raised.iter_mut().zip(phases) {
            *sample = exact_saw(HARMONICS, *phase);
        }
    });
    let exact_pulse = run(&mut |step, phases, raised| {
        let mut places = [0.0; 2 * STEP];
        widths(step).write(0, &mut places);
        for ((sample, phase), width) in raised.iter_mut().zip(phases).zip(&places) {
            let later = phase.wrapping_sub(Phase::offset(*width));
            *sample = exact_saw(HARMONICS, *phase) - exact_saw(HARMONICS, later);
        }
    });
    for (name, sound, exact) in [("saw", saw, exact), ("pulse", pulse, exact_pulse)] {
        let wrong: Vec<f64> = sound.iter().zip(&exact).map(|(a, b)| a - b).collect();
        // Close to Nyquist, the tables have other harmonics than the sum.
        let lines = spectrum(&wrong);
        let highest = lines
            .iter()
            .take(SAMPLES * 9 / 20)
            .copied()
            .fold(0.0, math::max);
        assert!(db(highest) < -110.0, "{name}: {}", db(highest));
    }
}

/// A steady saw or square whose tables end at 43.5 kHz, bent by this drive, if any.
fn ended(factor: Factor, hz: u32, cycles: usize, is_square: bool, drive: Option<f32>) -> Vec<f64> {
    let wave = Wave::<f32>::saw(rate(hz));
    let choice = TableChoice::new(factor, rate(hz), step()).with_end(43_500.0);
    let pitch = still(pitch(cycles, factor), factor);
    let half = Line::new(0.5, 0.5, raised_step(factor));
    let (mut phase, mut phases) = (Phase::default(), vec![0; STEP * factor.get()]);
    let (mut saturation, mut before) = (SoftSaturation::default(), 0.0);
    lowered(factor, Fidelity::Full, |_, raised| {
        phase.advance(pitch, 0, &mut phases);
        if is_square {
            wave.read_pulse(choice.follow(pitch), half, 0, &phases, raised);
        } else {
            wave.read(choice.follow(pitch), 0, &phases, raised);
        }
        if let Some(drive) = drive {
            let line = |value| Line::new(value, value, raised_step(factor));
            let straight = raised.to_vec();
            saturation.change(raised, line(drive), line(1.0), 0);
            // The change belongs to the sound one sample before.
            for (sample, straight) in raised.iter_mut().zip(straight) {
                *sample += before;
                before = straight;
            }
        }
    })
}

#[test]
fn tables_that_end_keep_what_is_heard_whole_and_have_nothing_above() {
    const HZ: u32 = 192_000;
    // Room for 3 to 64 harmonics: just enough for a table, almost enough, and between two.
    for hertz in [1_390.0, 1_340.0, 925.0, 690.0, 670.0, 14_400.0] {
        let cycles = whole_cycles(hertz, HZ);
        let sound = ended(Factor::X8, HZ, cycles, false, None);
        for (bin, line) in spectrum(&sound).iter().enumerate().take(SAMPLES * 9 / 20) {
            let frequency = number(bin) * f64::from(HZ) / number(SAMPLES);
            let is_harmonic = bin > 0 && bin % cycles == 0;
            if is_harmonic && frequency < 21_700.0 {
                let change = db(line * PI * number(bin / cycles) / 2.0);
                assert!(change.abs() < 0.01, "{hertz}: {change} dB at {frequency}");
            } else if !is_harmonic || frequency > 43_500.0 {
                let level = db(*line);
                assert!(level < -120.0, "{hertz}: {level} dB at {frequency}");
            }
        }
    }
}

#[test]
fn a_curve_behind_tables_that_end_leaves_no_false_tones() {
    // 1.4 and 1.5 MHz. The last pitches have a single harmonic or two.
    for (factor, hz) in [
        (Factor::X32, 44_100),
        (Factor::X32, 48_000),
        (Factor::X16, 96_000),
    ] {
        for hertz in [440.0, 3_100.0, 8_100.0, 13_700.0, 14_900.0] {
            for is_square in [false, true] {
                let cycles = whole_cycles(hertz, hz);
                let sound = ended(factor, hz, cycles, is_square, Some(16.0));
                let level = false_tones(&sound, cycles);
                assert!(level < -100.0, "{hertz}, square {is_square}: {level} dB");
            }
        }
    }
}

#[test]
fn a_pitch_above_the_end_keeps_its_first_harmonic() {
    let (factor, wave) = (Factor::X2, Wave::<f64>::saw(rate(48_000)));
    let choice = TableChoice::new(factor, rate(48_000), step());
    let phases = [0, 1, 2, 3, 4, 5, 6, 7].map(|eighth| eighth << 29);
    let read = |choice: TableChoice| {
        let mut sound = [0.0; 8];
        wave.read(choice.follow(still(0.1, factor)), 0, &phases, &mut sound);
        sound
    };
    let first = phases.map(|phase| exact_saw(1, phase));
    for end in [1_000.0, 0.0, -5.0, f64::NEG_INFINITY] {
        for (sample, first) in read(choice.with_end(end)).iter().zip(first) {
            assert!(
                (sample - first).abs() < 1e-6,
                "{end}: {sample}, not {first}"
            );
        }
    }
    // An end beyond the one that a choice has by itself changes nothing, nor does one that is not a
    // number.
    for end in [1e9, f64::INFINITY, f64::NAN] {
        assert_eq!(read(choice.with_end(end)), read(choice), "{end}");
    }
}

#[test]
fn sound_can_modulate_the_pitch_by_twice_its_frequency() {
    let (factor, hz) = (Factor::X8, 48_000);
    let saw = Wave::<f64>::saw(rate(hz));
    // All frequencies are multiples of the grid, which has a line every 346 or 41 Hz. What folds
    // back is not.
    for (grid, carrier, modulator, depth) in [
        (59, 6, 8, 2.0),
        (59, 1, 13, 2.0),
        (59, 6, 1, 0.8),
        (59, 7, 13, 0.8),
        (7, 211, 1, 1.0),
        (7, 50, 1, 2.0),
    ] {
        let mut choice = TableChoice::new(factor, rate(hz), step());
        let mut phase = Phase::default();
        let samples = STEP * factor.get();
        let mut phases = vec![0; samples];
        let sound = lowered(factor, Fidelity::Full, |step, raised| {
            let period = SAMPLES * factor.get();
            let pitches: Vec<f64> = (0..samples)
                .map(|sample| {
                    let place = (step * samples + sample) * modulator * grid % period;
                    let swing = depth * math::sin(TAU * number(place) / number(period));
                    pitch(carrier * grid, factor) * (1.0 + swing)
                })
                .collect();
            let tables = choice.hold(&pitches);
            choice.end_step();
            phase.advance_by(&pitches, &mut phases);
            saw.read(tables, 0, &phases, raised);
        });
        let lines = spectrum(&sound);
        let highest = |is_true: bool| {
            let lines = lines.iter().enumerate().take(SAMPLES * 9 / 20);
            let lines = lines.filter(|(bin, _)| (bin % grid == 0) == is_true);
            lines.map(|(_, line)| *line).fold(0.0, math::max)
        };
        let wrong = db(highest(false) / highest(true));
        assert!(wrong < -90.0, "{carrier}, {modulator}: {wrong} dB");
    }
}

#[test]
fn held_tables_wait_for_the_next_swing_and_then_sink() {
    let (rate, factor) = (rate(48_000), Factor::X8);
    // The times are the same with other control steps.
    for samples in [16, 32, 128, 512] {
        let step = ControlStep::new(samples).expect("a power of two");
        let raised = factor.step(step).expect("a short step");
        let new = TableChoice::new(factor, rate, step);
        let tables = |pitch: f64| new.follow(Line::new(pitch, pitch, raised));

        let mut choice = new;
        let calm = vec![0.001_f64; samples * 8];
        let mut swing = calm.clone();
        assert_eq!(choice.hold(&calm), tables(0.001));
        // Backwards is as high as forwards, and it counts from the start of the step.
        swing[5] = -0.016;
        assert_eq!(choice.hold(&swing), tables(0.016));
        assert_eq!(choice.hold(&swing), tables(0.016), "asked again");
        assert!(!choice.end_step());

        let seconds =
            |steps: Option<usize>| number(steps.expect("an end") * samples) / f64::from(rate.hz());
        let held = (0..10_000).find(|_| {
            let line = choice.hold(&calm);
            choice.end_step();
            line != tables(0.016)
        });
        let held = seconds(held);
        assert!((0.19..0.22).contains(&held), "{samples}: {held}");
        // Four octaves, down to a pitch that only bends.
        let sunk = (0..10_000).find(|_| {
            choice.end_step();
            choice.follow(Line::new(0.001, 0.001, raised)) == tables(0.001)
        });
        let sunk = seconds(sunk);
        assert!((0.77..0.83).contains(&sunk), "{samples}: {sunk}");

        // One that bends does not go below what is held.
        choice.hold(&swing);
        choice.end_step();
        assert_eq!(
            choice.follow(Line::new(0.001, 0.001, raised)),
            tables(0.016)
        );
        // In the end nothing is left of it.
        let mut other = choice;
        assert!((0..100_000).any(|_| other.end_step()));
        assert_eq!(other, new);
        choice.reset();
        assert_eq!(choice, new);
    }
}

#[test]
fn a_jump_within_a_step_takes_its_own_tables() {
    let factor = Factor::X2;
    let saw = Wave::<f64>::saw(rate(48_000));
    let choice = TableChoice::new(factor, rate(48_000), step());
    let phases: [u32; 2 * STEP] = std::array::from_fn(|place| (1 << 17) << (place / 5));
    let read = |pitches: &[(f64, usize)]| {
        let mut sound = [0.0; 2 * STEP];
        for (pitch, first) in pitches {
            let tables = choice.follow(still(*pitch, factor));
            saw.read(tables, *first, &phases[*first..], &mut sound[*first..]);
        }
        sound
    };
    let jump = read(&[(0.002, 0), (0.05, 21)]);
    assert_eq!(jump[..21], read(&[(0.002, 0)])[..21]);
    assert_eq!(jump[21..], read(&[(0.05, 0)])[21..]);
    assert_ne!(jump[21..], read(&[(0.002, 0)])[21..]);
}

/// A whole control step reads the tables that each of its samples would read alone, to the last bit.
/// So it makes no difference that a step may need only one table.
#[test]
fn each_sample_has_the_tables_of_its_pitch() {
    fn check<S: Sample + Into<f64>>(factor: Factor) {
        let own = [Harmonic {
            cosine: 0.5,
            sine: 0.5,
        }; 3];
        let own = Wave::<S>::from_harmonics(&own, rate(48_000)).expect("finite levels");
        let waves = [Wave::saw(rate(48_000)), Wave::sine(rate(48_000)), own];
        let choice = TableChoice::new(factor, rate(48_000), step());
        let samples = STEP * factor.get();
        let phases = (0_u32..).map(|place| place.wrapping_mul(0x0123_4567));
        let phases: Vec<_> = phases.take(samples).collect();
        // By how far a pitch moves in the step: not at all, within a table, and through several.
        for moves in [1.0, 1.001, 1.1, 1.4, 2.0, 0.3] {
            // Through two octaves in small steps, and at both ends of the range.
            let hertz = (0..48).map(|place| 700.0 * math::exp2(number(place) / 24.0));
            for hertz in hertz.chain([5.0, 21.0, 15_000.0, 40_000.0]) {
                let start = hertz / (48_000.0 * number(factor.get()));
                let line = Line::new(start, start * moves, raised_step(factor));
                let mut pitches = vec![0.0; samples];
                line.write(0, &mut pitches);
                for wave in &waves {
                    for width in [None, Some(0.3)] {
                        let read = |line, first, phases: &[u32], sound: &mut [S]| {
                            let tables = choice.follow(line);
                            match width {
                                None => wave.read(tables, first, phases, sound),
                                Some(width) => {
                                    let width = Line::new(width, width, raised_step(factor));
                                    wave.read_pulse(tables, width, first, phases, sound);
                                }
                            }
                        };
                        let mut whole = vec![S::ZERO; samples];
                        read(line, 0, &phases, &mut whole);
                        for (place, sample) in whole.iter().enumerate() {
                            let mut alone = [S::ZERO];
                            let here = still(pitches[place], factor);
                            read(here, place, &phases[place..=place], &mut alone);
                            assert!(*sample == alone[0], "{hertz} Hz by {moves}: {place}");
                        }
                    }
                }
            }
        }
    }
    check::<f32>(Factor::X2);
    check::<f64>(Factor::X8);
}

#[test]
fn neighbouring_tables_fade_into_each_other() {
    let wave = Wave::<f64>::saw(rate(48_000));
    // Close to the jump of the wave, where the tables differ the most.
    let phases: [u32; 32] = std::array::from_fn(|place| (1 << 17) << (place / 3));
    let read = |pitch: f64| {
        let mut sound = [0.0; 32];
        let choice = TableChoice::new(Factor::X2, rate(48_000), step());
        let tables = choice.follow(still(pitch, Factor::X2));
        wave.read(tables, 0, &phases, &mut sound);
        sound
    };
    // From 10 Hz to 20 kHz, in steps of two cents.
    let mut pitch = 10.0 / 96_000.0;
    let mut before = read(pitch);
    while pitch < 20_000.0 / 96_000.0 {
        pitch *= 1.001_2;
        let sound = read(pitch);
        for (one, other) in sound.iter().zip(&before) {
            assert!((one - other).abs() < 0.01, "{pitch}: {one}, {other}");
        }
        before = sound;
    }
    // Over the whole way, much has changed.
    let far = read(10.0 / 96_000.0);
    assert!(
        far.iter()
            .zip(&before)
            .any(|(one, other)| (one - other).abs() > 0.5)
    );
}

#[test]
fn no_pitch_is_too_strange() {
    let factor = Factor::X2;
    let wave = Wave::<f32>::saw(rate(48_000));
    let strange = [
        f64::NAN,
        f64::INFINITY,
        -f64::INFINITY,
        1e300,
        -1e300,
        1.0,
        0.5,
        0.0,
        -0.0,
        1e-300,
    ];
    let mut choice = TableChoice::new(factor, rate(48_000), step());
    let mut phase = Phase::default();
    let (mut phases, mut sound) = ([0; 2 * STEP], [0.0; 2 * STEP]);
    for (index, from) in strange.into_iter().enumerate() {
        let to = strange[(index + 3) % strange.len()];
        let line = Line::new(from, to, raised_step(factor));
        for tables in [choice.follow(line), choice.hold(&[from, to, from])] {
            phase.advance(line, 0, &mut phases);
            wave.read(tables, 0, &phases, &mut sound);
            assert!(
                sound.iter().all(|sample| sample.abs() < 1.5),
                "{from} to {to}"
            );
            wave.read_pulse(tables, line, 0, &phases, &mut sound);
            assert!(
                sound.iter().all(|sample| sample.abs() < 2.5),
                "{from} to {to}"
            );
        }
    }

    // Nothing of it stays but the highest pitch that there is.
    let highest = choice.hold(&[0.5]);
    choice.end_step();
    assert_eq!(choice.hold(&[0.01]), highest);
    choice.reset();
    let fresh = TableChoice::new(factor, rate(48_000), step());
    assert_eq!(choice, fresh);

    // What is not finite counts for nothing beside the rest of a step.
    let [mut one, mut other] = [fresh; 2];
    assert_eq!(
        one.hold(&[0.02, f32::INFINITY, f32::NAN]),
        other.hold(&[0.02_f32])
    );

    // The largest rate there is, and one without any harmonic.
    let high = Wave::<f32>::saw(rate(705_600_000));
    let low = fresh.follow(still(1e-9, factor));
    high.read(low, 0, &[1, 2, 3], &mut sound[..3]);
    let tables = fresh.follow(still(0.1, factor));
    let empty = Wave::<f32>::from_harmonics(&[], rate(48_000)).expect("silence");
    empty.read(tables, 0, &phases, &mut sound);
    assert_eq!(sound, [0.0; 2 * STEP]);
    let slow = Wave::<f32>::saw(rate(1));
    slow.read(tables, 0, &phases, &mut sound);
    assert!(sound.iter().all(|sample| sample.is_finite()));
}

#[test]
fn waves_that_are_not_finite_are_refused() {
    let sines = |sine: f64| [0.5, sine].map(|sine| Harmonic { cosine: 0.0, sine });
    for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY] {
        assert_eq!(Wave::<f64>::from_harmonics(&sines(bad), rate(48_000)), None);
        // Also where the rate leaves this harmonic out.
        assert_eq!(Wave::<f64>::from_harmonics(&sines(bad), rate(40)), None);
    }
    // More than a single number can hold.
    assert_eq!(
        Wave::<f32>::from_harmonics(&sines(1e39), rate(48_000)),
        None
    );
    assert!(Wave::<f64>::from_harmonics(&sines(1e39), rate(48_000)).is_some());
}

#[test]
fn an_offset_leaves_whole_turns_out() {
    let quarter = 1_u32 << 30;
    for turns in [0.0, 1.0, -1.0, 700.0, -700.0, 2e9, -2e9] {
        assert_eq!(Phase::offset(turns + 0.25), quarter, "{turns}");
        assert_eq!(Phase::offset(turns - 0.25), 3 * quarter, "{turns}");
    }
    assert_eq!(Phase::offset(f64::NAN), 0);
}

#[test]
fn harmonics_beyond_those_of_a_note_of_20_hz_are_left_out() {
    // At this rate it has 25 below Nyquist, and there is a table for 32.
    let all = [Harmonic {
        cosine: 0.1,
        sine: 0.1,
    }; 100];
    let wave = |harmonics: usize| {
        Wave::<f32>::from_harmonics(&all[..harmonics], rate(1_000)).expect("finite levels")
    };
    let are_same = |one: usize, other: usize| wave(one) == wave(other);
    assert!(are_same(100, 32));
    assert!(!are_same(32, 31));
}

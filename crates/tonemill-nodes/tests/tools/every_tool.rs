//! What holds for every tool: the same bits however sound is cut, from a clone, and on every
//! platform. A bad sample is gone after its control step, and silence becomes exact.

use std::fmt::Debug;
use std::sync::LazyLock;

use tonemill_core::chance::Chance;
use tonemill_core::profile::Fidelity;
use tonemill_core::{
    Amount, ControlStep, Line, NoteAction, NoteEvent, NoteId, Pitch, Sample, math,
};
use tonemill_nodes::tools::{
    Band, Bending, Blow, Burst, ChangeOversampler, DelayLine, Envelope, EnvelopeTimes, Factor,
    Filter, FilterKind, Interpolator, Lowerer, MeanLevel, Memory, Noise, NoiseColour, Oversampler,
    Partial, Partials, Pass, PeakLevel, Phase, PhaseResponse, Playing, Raiser, ResponseLine, Side,
    Slope, SoftSaturation, Strokes, TableChoice, TableLine, Tail, Tone, TruePeak, VoiceBand,
    VoiceFilter, VoiceFilterPart, VoiceResponseLine, Voices, Wave,
};

use crate::support::{STEP, noise, number, rate, step};

const STEPS: usize = 64;

/// Lets a tool compute the same noise in different ways, and gives a digest of the result.
///
/// `run` computes a stretch that begins at a place and lies in one control step, and adds what
/// comes out to a list.
fn check<S: Sample, T: Memory + Clone + PartialEq + Debug>(
    name: &str,
    tool: &T,
    run: impl Fn(&mut T, usize, &[S], &mut Vec<S>),
) -> (String, u64) {
    let (heard, digest) = check_cuts(name, tool, |tool, place, sound, result| {
        run(tool, place, sound, result);
        if (place + sound.len()) % STEP == 0 {
            tool.end_step();
        }
    });
    check_memory(name, tool, heard, &run);
    digest
}

/// Lets a tool compute the same in different ways, and gives it as it is afterwards, with a digest
/// of the result.
fn check_cuts<S: Sample, T: Clone + PartialEq + Debug>(
    name: &str,
    tool: &T,
    run: impl Fn(&mut T, usize, &[S], &mut Vec<S>),
) -> (T, (String, u64)) {
    let sound = noise::<S>(STEPS * STEP);
    let bits = |sound: &[S]| -> Vec<u64> {
        sound
            .iter()
            .map(|sample| (*sample).into().to_bits())
            .collect()
    };
    let compute = |tool: &mut T, steps: std::ops::Range<usize>, cut: &[usize]| {
        let mut result = Vec::new();
        for start in steps.map(|step| step * STEP) {
            let mut place = start;
            for samples in cut.iter().copied() {
                run(tool, place, &sound[place..place + samples], &mut result);
                place += samples;
            }
            assert_eq!(place, start + STEP);
        }
        result
    };

    let mut whole = tool.clone();
    let mut result = compute(&mut whole, 0..STEPS / 2, &[STEP]);
    let mut copy = whole.clone();
    result.extend(compute(&mut whole, STEPS / 2..STEPS, &[STEP]));
    let result = bits(&result);
    let of_copy = bits(&compute(&mut copy, STEPS / 2..STEPS, &[STEP]));
    assert_eq!(of_copy, result[result.len() / 2..], "{name}, from a clone");

    for cut in [&[1, 31][..], &[16, 16], &[5, 20, 7]] {
        let mut tool = tool.clone();
        assert_eq!(
            bits(&compute(&mut tool, 0..STEPS, cut)),
            result,
            "{name}, cut into {cut:?}"
        );
        assert_eq!(tool, whole, "{name}, cut into {cut:?}");
    }

    // FNV-1a.
    let digest = result.iter().flat_map(|bits| bits.to_le_bytes());
    let digest = digest.fold(0xCBF2_9CE4_8422_2325_u64, |digest, byte| {
        (digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    });
    (whole, (name.to_owned(), digest))
}

/// Checks how a tool forgets what it has `heard`.
fn check_memory<S: Sample, T: Memory + Clone + PartialEq + Debug>(
    name: &str,
    new: &T,
    heard: T,
    run: &impl Fn(&mut T, usize, &[S], &mut Vec<S>),
) {
    let mut tool = heard.clone();
    assert_ne!(tool, *new, "{name}, after noise");
    assert!(!tool.end_step(), "{name} is silent too early");
    tool.reset();
    assert_eq!(tool, *new, "{name}, after a reset");
    assert!(tool.end_step(), "{name} is not silent after a reset");

    let silence = |tool: &mut T| {
        let mut result = Vec::new();
        run(tool, STEPS * STEP, &[S::ZERO; STEP], &mut result);
        result
    };
    // A bad sample may do anything within its own step.
    for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e20] {
        let mut tool = heard.clone();
        let mut sound = noise::<S>(STEP);
        sound[STEP / 3] = S::from_f64(bad);
        run(&mut tool, STEPS * STEP, &sound, &mut Vec::new());
        tool.end_step();
        for _ in 0..8 {
            let result = silence(&mut tool);
            let is_finite = result.iter().all(|sample| (*sample).into().is_finite());
            assert!(is_finite, "{name} after {bad}: {result:?}");
            tool.end_step();
        }
    }

    // Sound at -200 dB is not silence yet.
    let quiet: Vec<S> = noise::<S>(16 * STEP)
        .into_iter()
        .map(|sample| sample * S::from_f64(1e-10))
        .collect();
    let mut tools = [new.clone(), new.clone()];
    let mut results = [Vec::new(), Vec::new()];
    for (step, sound) in quiet.chunks(STEP).enumerate() {
        for (tool, result) in tools.iter_mut().zip(&mut results) {
            run(tool, step * STEP, sound, result);
        }
        tools[0].end_step();
    }
    let highest = |values: &mut dyn Iterator<Item = f64>| values.fold(0.0, math::max);
    let level = highest(&mut results[1].iter().map(|sample| (*sample).into().abs()));
    let differences = results[0].iter().zip(&results[1]);
    let change = highest(&mut differences.map(|(one, other)| (*one - *other).into().abs()));
    assert!(
        change <= 1e-4 * level,
        "{name}: {change} of {level} is lost"
    );

    // One and a half seconds are enough for the slowest one.
    let mut tool = heard;
    let becomes_silent = (0..2_000).any(|_| {
        silence(&mut tool);
        tool.end_step()
    });
    assert!(becomes_silent, "{name} never falls silent");
    let result = silence(&mut tool);
    let is_silent = result.iter().all(|sample| *sample == S::ZERO);
    assert!(is_silent, "{name} is not silent: {result:?}");
}

/// Two tools that work together.
#[derive(Debug, Clone, PartialEq)]
struct Both<A, B>(A, B);

impl<A: Memory, B: Memory> Memory for Both<A, B> {
    fn reset(&mut self) {
        self.0.reset();
        self.1.reset();
    }

    fn end_step(&mut self) -> bool {
        self.0.end_step() & self.1.end_step()
    }
}

fn check_oversampler<S: Sample>(factor: Factor, fidelity: Fidelity) -> [(String, u64); 3] {
    let of = format!("{factor:?}, {fidelity:?}");
    let saturation = check(
        &format!("saturation, {of}"),
        &Both(
            ChangeOversampler::new(factor, fidelity, SoftSaturation::<S>::LATE),
            SoftSaturation::default(),
        ),
        |Both(oversampler, saturation), place, sound: &[S], result| {
            let raised_step = ControlStep::new(STEP * factor.get()).expect("a power of two");
            let line =
                |from: f64, to: f64| Line::new(S::from_f64(from), S::from_f64(to), raised_step);
            let start = place % STEP * factor.get();
            let mut sound = sound.to_vec();
            oversampler.process(&mut sound, |place, raised| {
                saturation.change(raised, line(1.0, 3.0), line(1.0, 0.5), start + place);
            });
            result.extend(sound);
        },
    );
    let both_ways = check(
        &format!("raised and lowered, {of}"),
        &Both(
            Raiser::new(factor, fidelity, PhaseResponse::Linear),
            Lowerer::new(factor, fidelity, PhaseResponse::Linear),
        ),
        |Both(raiser, lowerer), _, sound: &[S], result| {
            let mut higher = vec![S::ZERO; sound.len() * factor.get()];
            raiser.process(sound, &mut higher);
            let mut sound = sound.to_vec();
            lowerer.process(&higher, &mut sound);
            result.extend(sound);
        },
    );
    let side = check(
        &format!("side, {of}"),
        &Side::new(factor, fidelity, PhaseResponse::Linear),
        |side, _, sound: &[S], result| {
            let mut raised = vec![S::ZERO; sound.len() * factor.get()];
            side.process(sound, &mut raised);
            result.extend(raised);
        },
    );
    [saturation, both_ways, side]
}

fn check_bend<S: Sample>() -> (String, u64) {
    check(
        "bent sound",
        &SoftSaturation::<S>::default(),
        |saturation, place, sound: &[S], result| {
            let line = |from: f64, to: f64| Line::new(S::from_f64(from), S::from_f64(to), step());
            let bending = Bending {
                drive: line(1.0, 5.0),
                level: line(1.0, 0.7),
                share: line(0.2, 0.9),
            };
            let mut sound = sound.to_vec();
            saturation.bend(&mut sound, bending, place % STEP);
            result.extend(sound);
        },
    )
}

fn check_minimum_phase<S: Sample>(factor: Factor, fidelity: Fidelity) -> (String, u64) {
    let of = format!("minimum phase, {factor:?}, {fidelity:?}");
    check(
        &format!("raised and lowered, {of}"),
        &Both(
            Raiser::new(factor, fidelity, PhaseResponse::Minimum),
            Lowerer::new(factor, fidelity, PhaseResponse::Minimum),
        ),
        |Both(raiser, lowerer), _, sound: &[S], result| {
            let mut higher = vec![S::ZERO; sound.len() * factor.get()];
            raiser.process(sound, &mut higher);
            let mut sound = sound.to_vec();
            lowerer.process(&higher, &mut sound);
            result.extend(sound);
        },
    )
}

fn check_filter<S: Sample>(kind: FilterKind) -> (String, u64) {
    let response = |step: usize| {
        let band = Band {
            kind,
            hertz: 100.0 * (1.0 + number(step * step % 97)),
            q: 0.7,
            gain: 9.0 - number(step % 7),
        };
        band.response(rate(44_100))
    };
    check(
        &format!("{kind:?}"),
        &Filter::new(3),
        |filter, place, sound: &[S], result| {
            // It moves in every other step.
            let index = place / STEP;
            let line = ResponseLine::new(response(index / 2), response(index.div_ceil(2)), step());
            let mut channels = [sound.to_vec(), sound.to_vec(), sound.to_vec()];
            let channels_mut = channels.iter_mut().map(Vec::as_mut_slice);
            filter.process(&line, place % STEP, channels_mut);
            result.extend(&channels[1]);
        },
    )
}

/// The filters of two voices, with the responses at which they arrived.
#[derive(Debug, Clone, PartialEq)]
struct VoiceFilters {
    filters: [VoiceFilter; 2],
    lines: Option<[VoiceResponseLine; 2]>,
}

impl Memory for VoiceFilters {
    fn reset(&mut self) {
        self.filters.iter_mut().for_each(VoiceFilter::reset);
        self.lines = None;
    }

    fn end_step(&mut self) -> bool {
        self.filters
            .iter_mut()
            .fold(true, |is_silent, filter| filter.end_step() & is_silent)
    }
}

fn check_voice_filters<S: Sample>() -> (String, u64) {
    let hz = rate(96_000);
    // One is steep, and the other one is not.
    let band = |voice: usize, step: usize| VoiceBand {
        pass: [Pass::Low, Pass::Band][voice],
        slope: [Slope::Db24, Slope::Db12][voice],
        hertz: 300.0 * (1.0 + number(step * step % 97)),
        resonance: 0.9,
    };
    let new = VoiceFilters {
        filters: [VoiceFilter::default(); 2],
        lines: None,
    };
    check("voice filters", &new, |tool, place, sound: &[S], result| {
        let (index, first) = (place / STEP, place % STEP);
        if first == 0 {
            tool.lines = Some(std::array::from_fn(|voice| {
                let from = tool.lines.map(|lines| lines[voice].at(STEP));
                let to = band(voice, index).response(hz);
                VoiceResponseLine::new(from.unwrap_or(to), to, 0, step())
            }));
        }
        let lines = tool.lines.expect("set at the start of the step");
        let mut sounds = [sound.to_vec(), sound.to_vec()];
        let parts = tool.filters.iter_mut().zip(&lines).zip(&mut sounds);
        let parts = parts.map(|((filter, line), sound)| VoiceFilterPart {
            filter,
            line,
            sound,
        });
        VoiceFilter::process_all(parts, first);
        result.extend(
            sounds[0]
                .iter()
                .zip(&sounds[1])
                .map(|(one, two)| *one + *two),
        );
    })
}

fn check_mean_level<S: Sample>() -> (String, u64) {
    let level = MeanLevel::new(2, rate(44_100), 0.005, 30.0);
    check("mean level", &level, |level, _, sound: &[S], result| {
        let quiet: Vec<_> = sound
            .iter()
            .map(|sample| *sample * S::from_f64(0.5))
            .collect();
        let mut levels = vec![S::ZERO; sound.len()];
        level.process([&quiet[..], sound], &mut levels);
        result.extend(levels);
    })
}

fn check_levels<S: Sample>(fidelity: Fidelity) -> [(String, u64); 2] {
    let peak = check(
        &format!("peak level, {fidelity:?}"),
        &PeakLevel::new(1, rate(44_100), fidelity),
        |level, _, sound: &[S], result| {
            let mut levels = vec![S::ZERO; 2 * sound.len()];
            level.process([sound], &mut levels);
            result.extend(levels);
        },
    );
    let true_peak = check(
        &format!("true peak, {fidelity:?}"),
        &TruePeak::new(2, fidelity),
        |level, _, sound: &[S], result| {
            let mut peaks = vec![S::ZERO; sound.len()];
            level.process([sound, sound], &mut peaks);
            result.extend(peaks);
        },
    );
    [peak, true_peak]
}

/// `change` is how many samples the delay moves in each control step.
fn check_line<S: Sample>(name: &str, change: f64) -> (String, u64) {
    let interpolator = Interpolator::new();
    check(
        &format!("line, {name}"),
        &DelayLine::new(3_000, STEP),
        |line, place, sound: &[S], result| {
            let delay = |step: usize| 1_500.0 + change * number(step);
            let index = place / STEP;
            let delays = Line::new(delay(index), delay(index + 1), step());
            line.write(sound);
            let mut read = sound.to_vec();
            line.read_between(&interpolator, delays, place % STEP, &mut read);
            result.extend(read);
            line.advance(sound.len());
        },
    )
}

/// An oscillator with its envelope, whose pitch the noise modulates.
#[derive(Debug, Clone, PartialEq)]
struct Oscillator<S> {
    phase: Phase,
    choice: TableChoice,
    lowerer: Lowerer<S>,
    envelope: Envelope,
    /// The pitch in each sample of the control step, and its tables.
    modulated: Vec<S>,
    tables: Option<TableLine>,
}

fn check_oscillator<S: Sample>(wave: &Wave<S>, is_modulated: bool) -> (String, u64) {
    const RAISED: usize = 2 * STEP;

    let hz = rate(44_100);
    let raised_step = ControlStep::new(RAISED).expect("a power of two");
    let mut envelope = Envelope::default();
    envelope.start();
    let times = EnvelopeTimes {
        attack: 0.005,
        decay: 0.01,
        release: 0.02,
    };
    let rates = times.rates(hz);
    let modulation = noise::<f64>(STEPS * RAISED);
    let new = Oscillator {
        phase: Phase::new(99),
        choice: TableChoice::new(Factor::X2, hz, step()),
        lowerer: Lowerer::new(Factor::X2, Fidelity::Full, PhaseResponse::Linear),
        envelope,
        modulated: vec![S::ZERO; RAISED],
        tables: None,
    };
    let name = if is_modulated { "modulated" } else { "bent" };
    let (_, digest) = check_cuts(
        &format!("oscillator, {name}"),
        &new,
        |tool, place, sound, result| {
            let (index, first) = (place / STEP, place % STEP);
            let pitch = |step: usize| 0.001 * number(1 + step * step % 97);
            let line = |from: f64, to: f64| Line::new(from, to, raised_step);
            let pitches = line(pitch(index), pitch(index + 1));
            if first == 0 {
                for (pitch, noise) in tool.modulated.iter_mut().zip(&modulation[index * RAISED..]) {
                    *pitch = S::from_f64(0.03 * noise);
                }
                tool.tables = Some(if is_modulated {
                    tool.choice.hold(&tool.modulated)
                } else {
                    tool.choice.follow(pitches)
                });
                if index == 40 {
                    tool.envelope.release();
                }
            }
            let tables = tool
                .tables
                .expect("they were found at the start of the step");
            let samples = 2 * sound.len();
            let (mut phases, mut raised) = (vec![0; samples], vec![S::ZERO; samples]);
            if is_modulated {
                let modulated = &tool.modulated[2 * first..][..samples];
                tool.phase.advance_by(modulated, &mut phases);
                let width = line(0.1 + pitch(index), 0.1 + pitch(index + 1));
                wave.read_pulse(tables, width, 2 * first, &phases, &mut raised);
            } else {
                tool.phase.advance(pitches, 2 * first, &mut phases);
                wave.read(tables, 2 * first, &phases, &mut raised);
            }
            let (mut lowered, mut levels) = (sound.to_vec(), sound.to_vec());
            tool.lowerer.process(&raised, &mut lowered);
            let sustain = Line::new(pitch(index), pitch(index + 1), step());
            tool.envelope.process(&rates, sustain, first, &mut levels);
            if first + sound.len() == STEP {
                tool.envelope.end_step();
                tool.choice.end_step();
            }
            result.extend(
                lowered
                    .iter()
                    .zip(&levels)
                    .map(|(sample, level)| *sample * *level),
            );
        },
    );
    digest
}

fn check_noise<S: Sample>(colour: NoiseColour) -> (String, u64) {
    let noise = Noise::new(Chance::new(3), colour, rate(44_100));
    let run = |noise: &mut Noise, _, sound: &[S], result: &mut Vec<S>| {
        let mut sound = sound.to_vec();
        noise.process(&mut sound);
        result.extend(sound);
    };
    check_cuts(&format!("{colour:?} noise"), &noise, run).1
}

fn check_burst<S: Sample>() -> (String, u64) {
    let blow = Blow {
        band: [900.0, 7_000.0],
        rise: 0.001,
        fall: 0.2,
        level: 0.3,
        strokes: Strokes {
            count: 2,
            apart: 0.007,
            fall: 0.01,
            together: 0.5,
        },
    };
    let mut burst = Burst::new(rate(44_100), step());
    burst.strike(Chance::new(3), &blow, blow.band);
    let run = |burst: &mut Burst, place, sound: &[S], result: &mut Vec<S>| {
        // It moves in every other step.
        if place % (2 * STEP) == 0 {
            let moved = 1.0 + 0.1 * number(place / STEP % 7);
            burst.go_to(blow.band.map(|hertz| hertz * moved), moved, 1.0);
        }
        let mut sound = sound.to_vec();
        burst.add_to(&mut sound);
        if (place + sound.len()) % STEP == 0 {
            burst.end_step();
        }
        result.extend(sound);
    };
    check_cuts("burst", &burst, run).1
}

fn check_tail<S: Sample>() -> (String, u64) {
    let tail = Tail::<S>::new(rate(44_100));
    check("tail", &tail, |tail, _, sound, result| {
        tail.add(9, sound);
        let mut fades = vec![S::ZERO; sound.len()];
        tail.add_to(&mut fades);
        result.extend(fades);
    })
}

fn check_partials<S: Sample>() -> (String, u64) {
    let tone = |index: usize, step: usize| {
        let hertz = 523.7 * number(index + 1) * (1.0 + 0.01 * number(step / 2 % 7));
        Tone::new(hertz, 0.5 / number(index + 1)).with_gain(1.0 - 0.1 * number(step / 3 % 5))
    };
    let mut partials = Partials::<S>::new(50, rate(44_100), step());
    partials.strike((0..45).map(|index| Partial {
        tone: tone(index, 0),
        level: 0.1,
        phase: 0.1 * number(index),
    }));
    let run = |partials: &mut Partials<S>, place, sound: &[S], result: &mut Vec<S>| {
        if place % STEP == 0 {
            partials.go_to((0..45).map(|index| tone(index, place / STEP)));
        }
        let mut sound = sound.to_vec();
        partials.add_to(&mut sound);
        if (place + sound.len()) % STEP == 0 {
            partials.end_step();
        }
        result.extend(sound);
    };
    check_cuts("partials", &partials, run).1
}

fn check_all<S: Sample>() -> Vec<(String, u64)> {
    let mut digests = Vec::new();
    digests.extend(check_oversampler::<S>(Factor::X2, Fidelity::Full));
    digests.extend(check_oversampler::<S>(Factor::X32, Fidelity::Full));
    digests.extend(check_oversampler::<S>(Factor::X4, Fidelity::Reduced));
    digests.push(check_minimum_phase::<S>(Factor::X2, Fidelity::Full));
    digests.push(check_minimum_phase::<S>(Factor::X32, Fidelity::Full));
    digests.push(check_minimum_phase::<S>(Factor::X4, Fidelity::Reduced));
    digests.push(check_bend::<S>());
    for kind in [
        FilterKind::LowCut,
        FilterKind::HighCut,
        FilterKind::Bell,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
    ] {
        digests.push(check_filter::<S>(kind));
    }
    digests.push(check_voice_filters::<S>());
    digests.push(check_mean_level::<S>());
    for fidelity in [Fidelity::Full, Fidelity::Reduced] {
        digests.extend(check_levels::<S>(fidelity));
    }
    digests.push(check_line::<S>("slowly", 0.37));
    digests.push(check_line::<S>("a little up", -2.3));
    digests.push(check_line::<S>("up", -20.0));
    digests.push(check_oscillator(&Wave::<S>::triangle(rate(44_100)), false));
    digests.push(check_oscillator(&Wave::<S>::saw(rate(44_100)), true));
    digests.push(check_noise::<S>(NoiseColour::White));
    digests.push(check_noise::<S>(NoiseColour::Pink));
    digests.push(check_noise::<S>(NoiseColour::Brown));
    digests.push(check_partials::<S>());
    digests.push(check_burst::<S>());
    digests.push(check_tail::<S>());
    digests
}

/// The digests of each tool in `f32` and `f64`. CI computes them on every platform. A change that is
/// meant to change the sound changes them too.
const DIGESTS: [&str; 35] = [
    "saturation, X2, Full: 7E8BBE6E677079A0 08A0DB8ACFAAF34D",
    "raised and lowered, X2, Full: 1F2DAD134FDEC08F 04B2DFE280182177",
    "side, X2, Full: C4E0FF5C1DCDE655 2DBC2BF6CB983C2E",
    "saturation, X32, Full: 9EAB9BB96AED1147 4D6ECF0CBC7E9475",
    "raised and lowered, X32, Full: 245FEDD9291FFB51 8210F3514B92E29C",
    "side, X32, Full: 8D6906D95B8ED1D9 E03D38F34238789B",
    "saturation, X4, Reduced: F2EF1AA1FE3FAFF8 E311D56AE521FA3B",
    "raised and lowered, X4, Reduced: 2F2CB1289285C00B 50EB385860ED08C9",
    "side, X4, Reduced: EB8177AA45808398 DE1C141CFDD17F65",
    "raised and lowered, minimum phase, X2, Full: EE2135515266DE1E 6BD95C589E6694EF",
    "raised and lowered, minimum phase, X32, Full: BD6AEE9DFE7D5E96 9E3C7306A33FCBEE",
    "raised and lowered, minimum phase, X4, Reduced: 5A72937441292BE6 57A45345EDD9C95B",
    "bent sound: EFDA4BA9AAD6BA91 5F5618619AB57D7C",
    "LowCut: 363961619619EBDF 455557C488609F84",
    "HighCut: 986024B27D250A6A BF7C6B5878869DF5",
    "Bell: 304A26AE503B8B3E 073B7F97F814FD88",
    "LowShelf: EDC380989ECD4FA7 1E456832017DAC3C",
    "HighShelf: 0C2245B56DEA8FB3 21964E6CB846A1AF",
    "voice filters: 43A57A72316D9DF9 D6D0A5F382115DAF",
    "mean level: C186811B944D47AC D0405A0A90A4CD92",
    "peak level, Full: F0EEBD55AF9219D3 0DBC68C0D8882B23",
    "true peak, Full: D3ACA716C407F9B4 6E0E9E3E6E8487A4",
    "peak level, Reduced: 7F0120DAAAF4E8FF D5DFE2E7131D3A82",
    "true peak, Reduced: 4F1F0C627BB2C3C9 48492B39922DD1CA",
    "line, slowly: 3857B070538E54BE 4F7758A1E2CAB31B",
    "line, a little up: 7C0FD6282F57DC31 619FD187A2DF795B",
    "line, up: 3FDA3BFBB27DE7E4 CA34D8C114BFE4F9",
    "oscillator, bent: F6E003D29DEC3FD1 F37C2FA09AE83E76",
    "oscillator, modulated: A5FEE5E519CDD1E9 8FA2DB1F4CB0C00C",
    "White noise: 755DCC813D35D4E1 5FE015264C1A00AF",
    "Pink noise: AD1E2A6A70CCBED0 F3944545723D5B83",
    "Brown noise: 90B422A157159808 ECFEE73A13C78F38",
    "partials: C6EC971DC0B955AE A4077EED4C9E9048",
    "burst: FBAB57E4A3C44D66 694DDE0B9EC0E11F",
    "tail: 1BB001A8BD983D4E 42831AE52B0944B4",
];

/// Both tests need them, and they take a while.
static COMPUTED: LazyLock<Vec<String>> = LazyLock::new(|| {
    std::iter::zip(check_all::<f32>(), check_all::<f64>())
        .map(|((name, single), (_, double))| format!("{name}: {single:016X} {double:016X}"))
        .collect()
});

#[test]
fn cutting_and_cloning_make_no_difference_and_everything_is_forgotten() {
    assert_eq!(COMPUTED.len(), DIGESTS.len());
}

#[test]
fn the_platform_makes_no_difference() {
    assert_eq!(*COMPUTED, DIGESTS);
}

#[test]
fn a_long_stretch_gives_the_same_as_short_ones() {
    let sound = noise::<f32>(1_000);
    let mut oversampler = Oversampler::new(Factor::X8, Fidelity::Full, PhaseResponse::Linear);
    let mut peaks = PeakLevel::new(1, rate(48_000), Fidelity::Full);
    let mut true_peaks = TruePeak::new(1, Fidelity::Full);
    let mut others = (oversampler.clone(), peaks.clone(), true_peaks.clone());

    let square = |_, raised: &mut [f32]| raised.iter_mut().for_each(|sample| *sample *= *sample);
    let (mut long, mut short) = (sound.clone(), sound.clone());
    oversampler.process(&mut long, square);
    short
        .chunks_mut(7)
        .for_each(|sound| others.0.process(sound, square));
    assert_eq!(long, short);

    let (mut long, mut short) = (vec![0.0; 2_000], vec![0.0; 2_000]);
    peaks.process([&sound[..]], &mut long);
    for (sound, levels) in sound.chunks(7).zip(short.chunks_mut(14)) {
        others.1.process([sound], levels);
    }
    assert_eq!(long, short);

    let (mut long, mut short) = (vec![0.0; 1_000], vec![0.0; 1_000]);
    true_peaks.process([&sound[..]], &mut long);
    for (sound, peaks) in sound.chunks(7).zip(short.chunks_mut(7)) {
        others.2.process([sound], peaks);
    }
    assert_eq!(long, short);

    // One control step at a high sample rate.
    let mut line = DelayLine::new(1_000, 1_000);
    line.write(&sound);
    line.advance(1_000);
    let interpolator = Interpolator::new();
    let delays = Line::new(500.0, 490.0, ControlStep::new(128).expect("a power of two"));
    let (mut long, mut short) = ([0.0; 128], [0.0; 128]);
    line.read_between(&interpolator, delays, 0, &mut long);
    for (first, sound) in (0..).step_by(7).zip(short.chunks_mut(7)) {
        line.read_between(&interpolator, delays, first, sound);
        line.advance(sound.len());
    }
    assert_eq!(long, short);

    let saw = Wave::<f32>::saw(rate(48_000));
    let step = ControlStep::new(128).expect("a power of two");
    let raised_step = ControlStep::new(256).expect("a power of two");
    let (pitch, width) = (
        Line::new(0.001, 0.02, raised_step),
        Line::new(0.2, 0.7, raised_step),
    );
    let tables = TableChoice::new(Factor::X2, rate(48_000), step).follow(pitch);
    let times = EnvelopeTimes {
        attack: 0.001,
        decay: 0.001,
        release: 0.0,
    };
    let (rates, sustain) = (times.rates(rate(48_000)), Line::new(0.9, 0.1, raised_step));
    let compute = |cut: usize| {
        let (mut phase, mut envelope) = (Phase::default(), Envelope::default());
        envelope.start();
        let mut sounds = [[0.0; 256]; 3];
        for first in (0..256).step_by(cut) {
            let range = first..(first + cut).min(256);
            let mut phases = vec![0; range.len()];
            phase.advance(pitch, first, &mut phases);
            let [wave, pulse, levels] = &mut sounds;
            saw.read(tables, first, &phases, &mut wave[range.clone()]);
            saw.read_pulse(tables, width, first, &phases, &mut pulse[range.clone()]);
            envelope.process(&rates, sustain, first, &mut levels[range]);
        }
        sounds
    };
    assert_eq!(compute(256), compute(7));
}

#[test]
fn tools_take_no_memory_while_they_run() {
    let step = ControlStep::new(STEP).expect("a power of two");
    let raised_step = ControlStep::new(4 * STEP).expect("a power of two");
    let bell = Band {
        kind: FilterKind::Bell,
        hertz: 1_000.0,
        q: 1.0,
        gain: 6.0,
    };
    let interpolator = Interpolator::new();
    let mut sound = [0.5_f32; STEP];
    let (mut higher, mut levels) = ([0.0; 4 * STEP], [0.0; 2 * STEP]);

    let (factor, fidelity) = (Factor::X4, Fidelity::Full);
    let mut raiser = Raiser::new(factor, fidelity, PhaseResponse::Linear);
    let mut lowerer = Lowerer::new(factor, fidelity, PhaseResponse::Linear);
    let mut side = Side::new(factor, fidelity, PhaseResponse::Linear);
    let mut whole = Oversampler::new(factor, fidelity, PhaseResponse::Linear);
    let mut change = ChangeOversampler::new(factor, fidelity, 1);
    let mut early = Oversampler::new(factor, fidelity, PhaseResponse::Minimum);
    let mut saturation = SoftSaturation::default();
    let mut filter = Filter::new(1);
    let mut line = DelayLine::new(100, STEP);
    let mut mean = MeanLevel::new(1, rate(48_000), 0.005, 30.0);
    let mut peak = PeakLevel::new(1, rate(48_000), fidelity);
    let mut true_peak = TruePeak::new(1, fidelity);

    let info = allocation_counter::measure(|| {
        for gain in [0.0, 6.0] {
            raiser.process(&sound, &mut higher);
            lowerer.process(&higher, &mut sound);
            side.process(&sound, &mut higher);
            whole.process(&mut sound, |_, _| {});
            early.process(&mut sound, |_, _| {});
            let still = Line::new(2.0, 1.0, raised_step);
            change.process(&mut sound, |place, raised| {
                saturation.change(raised, still, still, place);
            });
            let bending = Bending {
                drive: still,
                level: still,
                share: still,
            };
            saturation.bend(&mut higher, bending, 0);
            let response = |gain| Band { gain, ..bell }.response(rate(48_000));
            let way = ResponseLine::new(response(gain), response(6.0), step);
            filter.process(&way, 0, [&mut sound[..]]);
            line.write(&sound);
            line.read(20, &mut sound);
            line.read_between(&interpolator, Line::new(20.0, 90.0, step), 0, &mut sound);
            line.advance(STEP);
            mean.process([&sound[..]], &mut levels[..STEP]);
            peak.process([&sound[..]], &mut levels);
            true_peak.process([&sound[..]], &mut levels[..STEP]);
        }
        let tools: [&mut dyn Memory; 12] = [
            &mut raiser,
            &mut lowerer,
            &mut side,
            &mut whole,
            &mut change,
            &mut early,
            &mut saturation,
            &mut filter,
            &mut line,
            &mut mean,
            &mut peak,
            &mut true_peak,
        ];
        for tool in tools {
            tool.end_step();
            tool.reset();
        }
    });
    assert_eq!((info.count_total, info.count_current), (0, 0));
}

#[test]
fn tools_of_instruments_take_no_memory_while_they_run() {
    let step = ControlStep::new(STEP).expect("a power of two");
    let raised_step = ControlStep::new(4 * STEP).expect("a power of two");
    let (mut sound, mut higher) = ([0.5_f32; STEP], [0.0; 4 * STEP]);
    let saw = Wave::<f32>::saw(rate(48_000));
    let mut choice = TableChoice::new(Factor::X4, rate(48_000), step);
    let (mut phase, mut phases) = (Phase::default(), [0; 4 * STEP]);
    let mut envelope = Envelope::default();
    let mut noise = Noise::new(Chance::new(1), NoiseColour::Pink, rate(48_000));
    let mut partials = Partials::new(20, rate(48_000), step);
    let tone = |hertz| Tone::new(hertz, 1.0);
    let mut voices = Voices::new(4, rate(48_000), step);
    let mut tail = Tail::new(rate(48_000));
    let mut filter = VoiceFilter::default();
    let band = VoiceBand {
        pass: Pass::Low,
        slope: Slope::Db24,
        hertz: 900.0,
        resonance: 1.0,
    };

    let info = allocation_counter::measure(|| {
        for gain in [0.0, 6.0] {
            let pitch = Line::new(0.01, 0.001 * gain, raised_step);
            phase.advance(pitch, 0, &mut phases);
            saw.read(choice.follow(pitch), 0, &phases, &mut higher);
            phase.advance_by(&higher, &mut phases);
            saw.read_pulse(choice.hold(&higher), pitch, 0, &phases, &mut higher);
            choice.end_step();
            envelope.start();
            let rates = EnvelopeTimes::default().rates(rate(48_000));
            envelope.process(&rates, Line::new(1.0, 0.5, step), 0, &mut sound);
            noise.process(&mut sound);
            partials.strike((0..20).map(|index| Partial {
                tone: tone(100.0 * number(index)),
                level: 1.0,
                phase: 0.0,
            }));
            partials.go_to((0..20).map(|index| tone(110.0 * number(index))));
            partials.add_to(&mut sound);
            tail.add(3, &sound);
            tail.add_to(&mut sound);
            filter.start(&band);
            let response = band.response(rate(48_000));
            let line = VoiceResponseLine::new(response, response, 0, step);
            let (filter, sound) = (&mut filter, &mut sound[..]);
            VoiceFilter::process_all(
                [VoiceFilterPart {
                    filter,
                    line: &line,
                    sound,
                }],
                0,
            );
            for id in 0..20 {
                let start = NoteAction::Start {
                    id: NoteId(id),
                    pitch: Pitch::new(60.0).expect("in range"),
                    velocity: Amount::ONE,
                };
                voices.hear(
                    id,
                    [NoteEvent::new(id, start)],
                    Playing::default(),
                    &mut (),
                    |(), _| 0.0,
                    |(), _| {},
                );
            }
        }
        let tools: [&mut dyn Memory; 4] = [&mut envelope, &mut partials, &mut voices, &mut filter];
        for tool in tools {
            tool.end_step();
            tool.reset();
        }
    });
    assert_eq!((info.count_total, info.count_current), (0, 0));
}

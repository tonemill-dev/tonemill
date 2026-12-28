//! What every report measures: test sounds, curves, false tones, noise, cost, and what a node leaves
//! unchanged.
//!
//! All of it takes a [`Rig`] or a function that makes one, so nothing here knows a node. Everything
//! that comes out of a rig has no latency any more.

use std::f64::consts::{PI, TAU};
use std::ops::Range;

use tonemill_core::math;

use crate::report::{Control, Curve, Ink, Place, Settings};
use crate::rig::{Hand, Layout, Rig, Sample, Sound};
use crate::signal::{
    Complex, db_of_power, logarithmic, ms, noise, number, samples, scaled, sine, spectrum,
    transform_at, whole,
};

/// The rates that sound usually has.
pub(crate) const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// The control for one of the [`RATES`].
pub(crate) const RATE: Control = rate_from("48 kHz");

/// The same with another rate at first.
pub(crate) const fn rate_from(default: &'static str) -> Control {
    const NAMES: &[&str] = &[
        "44.1 kHz",
        "48 kHz",
        "88.2 kHz",
        "96 kHz",
        "176.4 kHz",
        "192 kHz",
    ];
    Control::choice("rate", "Sample rate", NAMES, default)
}

/// What [`RATE`] says.
pub(crate) fn rate(settings: &Settings<'_>) -> u32 {
    let name = settings.choice("rate");
    let rate = RATES.into_iter().find(|rate| in_khz(*rate) == name);
    rate.expect("a rate of the control")
}

fn in_khz(rate: u32) -> String {
    format!("{} kHz", f64::from(rate) / 1_000.0)
}

/// One line for each sample rate, which always has the same color.
pub(crate) fn at_each_rate(
    measure: impl Fn(u32) -> Vec<(f64, f64)>,
) -> impl Iterator<Item = Curve> {
    let rates = RATES.into_iter().enumerate();
    rates.map(move |(place, rate)| Curve::new(in_khz(rate), Ink::Kind(place), measure(rate)))
}

// Curves

/// How long the answer of a filter may be silent, in samples. One that repeats or reverberates needs
/// more.
pub(crate) const SHORT: usize = 512;

/// Where a graph reads a curve: evenly on a logarithmic axis from 20 Hz to Nyquist, and at one
/// frequency that matters.
pub(crate) fn places(rate: u32, important: f64) -> Vec<f64> {
    let nyquist = 0.5 * f64::from(rate);
    let mut places = logarithmic(20.0, nyquist, 500);
    if important > 20.0 && important < nyquist {
        let after = places.partition_point(|place| *place < important);
        places.insert(after, important);
    }
    places
}

/// Gain and phase of a node that stands still, at some frequencies.
pub(crate) fn response(rig: &Rig<f64>, quiet_for: usize, hertz: &[f64]) -> Vec<Complex> {
    let turns = turns(rig, hertz);
    let parts = transform_at(&rig.impulse_response(quiet_for), &turns);
    parts.into_iter().map(|[whole, _]| whole).collect()
}

/// How late a node gives the envelope of a tone, in milliseconds. Its latency does not count.
pub(crate) fn delays(rig: &Rig<f64>, quiet_for: usize, hertz: &[f64]) -> Vec<(f64, f64)> {
    let parts = transform_at(&rig.impulse_response(quiet_for), &turns(rig, hertz));
    let delays = parts.into_iter().map(|[whole, delayed]| {
        let samples = (delayed / whole).real;
        1_000.0 * samples / f64::from(rig.rate())
    });
    hertz.iter().copied().zip(delays).collect()
}

fn turns(rig: &Rig<f64>, hertz: &[f64]) -> Vec<f64> {
    let rate = f64::from(rig.rate());
    hertz.iter().map(|hertz| hertz / rate).collect()
}

pub(crate) fn levels(places: &[f64], waves: &[Complex]) -> Vec<(f64, f64)> {
    let levels = waves.iter().map(|wave| wave.level());
    places.iter().copied().zip(levels).collect()
}

/// Angles in degrees that go on where a full turn ends.
pub(crate) fn unwrapped(angles: impl IntoIterator<Item = f64>, begin: f64) -> Vec<f64> {
    let mut last = begin;
    let angles = angles.into_iter().map(|cycles| {
        let degrees = 360.0 * cycles;
        let turns = (last - degrees) / 360.0;
        last = degrees + 360.0 * (turns + 0.5).floor();
        last
    });
    angles.collect()
}

/// What a line of a Bode plot shows: its name, its ink, and the gain and phase at each of its places.
pub(crate) struct Filtered {
    pub(crate) name: String,
    pub(crate) ink: Ink,
    pub(crate) places: Vec<f64>,
    pub(crate) waves: Vec<Complex>,
}

/// The lines of a Bode plot. The phases of all begin close to that of the first one, so a model
/// comes first. Whole turns are left out, so that the phase lies near 0° where the filter lets more
/// through: of the lowest and the highest frequency, it is within half a turn at the louder one.
pub(crate) fn bode(lines: &[Filtered]) -> Vec<Curve> {
    let waves = &lines[0].waves;
    // The last one can lie at Nyquist, where the phase of a digital filter says nothing.
    let last = waves.len() - 2;
    let angles = unwrapped(waves.iter().map(|wave| wave.cycles()), 0.0);
    let louder = if waves[last].level() > waves[0].level() {
        last
    } else {
        0
    };
    let begin = angles[0] - 360.0 * (angles[louder] / 360.0).round();
    let curves = lines.iter().flat_map(|line| {
        let gain = Curve::new(
            line.name.clone(),
            line.ink,
            levels(&line.places, &line.waves),
        );
        let angles = unwrapped(line.waves.iter().map(|wave| wave.cycles()), begin);
        // A wave at Nyquist has only one phase, and it says nothing.
        let points = line.places.iter().copied().zip(angles);
        let points = points.take(line.places.len() - 1);
        [
            gain,
            Curve::new(line.name.clone(), line.ink, points).at(Place::Below),
        ]
    });
    curves.collect()
}

/// How long a step is listened to, in milliseconds. After it, a narrow band at 20 Hz is silent.
pub(crate) const LONGEST_TAIL: f64 = 2_000.0;

/// What is seen at least of the height of a step, which goes from 0 to 1.
pub(crate) const HEIGHT_OF_STEP: f64 = 1.2;

/// What a node makes of a step from 0 to 1, by milliseconds, for as long as its tail can be seen and
/// at least for a time that makes sense for the node.
///
/// The first sample is already up, so the step itself lies half a sample before it, at 0.
pub(crate) fn step(rig: &Rig<f64>, at_least: f64) -> Vec<(f64, f64)> {
    /// All of so many samples are kept, and of a longer tail about as many again.
    const KEPT: usize = 1_000;
    let sound = vec![1.0; samples(LONGEST_TAIL, rig.rate())];
    let heard = rig.play(&[sound]).remove(0).into_iter().enumerate();
    let late = 0.5 * ms(1, rig.rate());
    let mut points: Vec<_> = heard
        .map(|(place, level)| (ms(place, rig.rate()) + late, level))
        .collect();
    let end = end_of_tail(&points, at_least);
    let after = points.partition_point(|(time, _)| *time < end);
    // The line goes on to the end, which lies between two samples.
    let last = if let Some((time, level)) = points.get(after) {
        let (from, before) = points[after - 1];
        before + (level - before) * (end - from) / (time - from)
    } else {
        points[after - 1].1
    };
    points.truncate(after);
    let every = after.div_ceil(KEPT);
    let mut place = 0..;
    points.retain(|_| {
        place
            .next()
            .is_some_and(|place| place < KEPT || place % every == 0)
    });
    points.push((end, last));
    points
}

/// When a line comes to rest, rounded up: the last time at which it is further from where it ends than
/// a two-hundredth of the height that is seen, which is about a pixel. A tail that swings passes its
/// end many times before.
pub(crate) fn end_of_tail(points: &[(f64, f64)], at_least: f64) -> f64 {
    /// Close enough to each other that little stays empty, and far enough that the axis stands still
    /// while a control moves a little.
    const STEPS: [f64; 10] = [1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0];
    let levels = || points.iter().map(|(_, level)| *level);
    let height = levels().fold(HEIGHT_OF_STEP, math::max) - levels().fold(0.0, math::min);
    let (_, rest) = points[points.len() - 1];
    let moving = |(_, level): &&(f64, f64)| (level - rest).abs() > 0.005 * height;
    let last = points.iter().rev().find(moving);
    let time = math::max(last.map_or(0.0, |(time, _)| *time), at_least);
    let decades = [0.01, 0.1, 1.0, 10.0, 100.0, 1_000.0].into_iter();
    let mut ends = decades.flat_map(|decade| STEPS.map(|step| decade * step));
    math::min(
        ends.find(|end| *end >= time).unwrap_or(LONGEST_TAIL),
        LONGEST_TAIL,
    )
}

/// Times from 0 to an end at which to compute a model. They lie closer together at the beginning,
/// where most happens.
pub(crate) fn times(end: f64) -> impl Iterator<Item = f64> {
    const COUNT: u32 = 1_500;
    (0..=COUNT).map(move |place| {
        let part = f64::from(place) / f64::from(COUNT);
        end * part * part
    })
}

// Test sounds

/// A tone at half of full scale that begins and ends at some time, in milliseconds.
pub(crate) fn burst(hertz: f64, rate: u32, [begin, end, all]: [f64; 3]) -> Vec<f64> {
    let mut sound = vec![0.0; samples(begin, rate)];
    let tone = sine(hertz, rate, samples(end - begin, rate));
    sound.extend(scaled(&tone, 0.5));
    sound.resize(samples(all, rate), 0.0);
    sound
}

/// A soft low sound with nothing above 331 Hz, and a peak of -4.5 dB.
pub(crate) fn pad(rate: u32, samples: usize) -> Vec<f64> {
    let low = sine(110.0, rate, samples);
    let high = sine(331.0, rate, samples);
    low.iter()
        .zip(high)
        .map(|(low, high)| 0.4 * low + 0.2 * high)
        .collect()
}

/// What of a sound lies above 4 kHz. The filter has an even delay, which is taken away again, and
/// lets less than -140 dB of the rest through.
pub(crate) fn highs(sound: &[f64], rate: u32) -> Vec<f64> {
    /// The window of Kaiser and Bessel, and the length that it needs for a slope of 2.5 kHz.
    const BETA: f64 = 15.0;
    let half = whole(4.7 * f64::from(rate) / 2_500.0);
    let bessel = |x: f64| {
        let square = 0.25 * x * x;
        let terms = (1..60).scan(1.0, |term, place| {
            *term *= square / f64::from(place * place);
            Some(*term)
        });
        1.0 + terms.sum::<f64>()
    };
    let turn = 4_000.0 / f64::from(rate);
    let mut points: Vec<_> = (0..=2 * half)
        .map(|place| {
            let from_middle = number(place) - number(half);
            let part = from_middle / number(half);
            let window = bessel(BETA * (1.0 - part * part).sqrt()) / bessel(BETA);
            let angle = PI * from_middle;
            let low = if place == half {
                2.0 * turn
            } else {
                math::sin(2.0 * turn * angle) / angle
            };
            -low * window
        })
        .collect();
    // Nothing at all of what does not move.
    points[half] -= points.iter().sum::<f64>();
    let at = |place: usize| {
        let points = points.iter().enumerate();
        points
            .filter_map(|(point, factor)| {
                let from = (place + half).checked_sub(point)?;
                sound.get(from).map(|sample| factor * sample)
            })
            .sum()
    };
    (0..sound.len()).map(at).collect()
}

/// White noise with a peak of -12 dB, in numbers that `f32` has.
#[expect(clippy::cast_possible_truncation, reason = "it is what this is for")]
fn quiet_noise(samples: usize) -> Vec<f32> {
    noise(7, samples)
        .into_iter()
        .map(|sample| (0.25 * sample) as f32)
        .collect()
}

// Movement

/// Two sines at full scale, a quarter of a cycle apart.
fn pair(hertz: f64, rate: u32, samples: usize) -> [Vec<f64>; 2] {
    let turn = hertz / f64::from(rate);
    let waves = (0..samples).map(|place| {
        let cycles = turn * number(place);
        let wave = Complex::turn(TAU * (cycles - cycles.floor()));
        (wave.real, wave.imaginary)
    });
    let (cosine, sine) = waves.unzip();
    [cosine, sine]
}

/// The gain of a node at every sample, in decibels, for a tone at one frequency, while its second
/// input hears something else that steers it.
///
/// The sound itself steers nothing, so for it the node is a filter that moves and stays linear.
/// Two tones a quarter of a cycle apart, in two channels, are then one complex tone, and the
/// quotient of what comes out and what went in is the gain at that moment. No window blurs it.
pub(crate) fn gain_over_time(rig: &Rig<f64>, tone: f64, side: &[f64]) -> Vec<f64> {
    let waves = pair(tone, rig.rate(), side.len());
    let side = [side.to_vec(), vec![0.0; side.len()]];
    let heard = rig.play_moving(&[&waves, &side], |_, _| {});
    let levels = heard[0].iter().zip(&heard[1]);
    let levels = levels.map(|(left, right)| Complex::new(*left, *right).level());
    levels.collect()
}

/// What is heard above 4 kHz of the [`pad`] while something about a node changes, for so many control
/// steps. The pad has nothing there, so it all comes from the change.
pub(crate) fn ticks(
    rig: &Rig<f64>,
    steps: usize,
    turn: impl FnMut(usize, &mut Hand<'_, f64>),
) -> Vec<f64> {
    // Where the sound breaks off, it has highs of its own.
    let end = steps * rig.step();
    let sound = pad(rig.rate(), end + samples(20.0, rig.rate()));
    let heard = rig.play_moving(&[&[sound]], turn);
    let mut highs = highs(&heard[0], rig.rate());
    highs.truncate(end);
    highs
}

// False tones

/// A second of what comes out for some steady tones. All of them have whole cycles in it, so no window
/// is needed, which would hide what lies beside a tone.
pub(crate) struct Tones {
    heard: Vec<f64>,
    /// In hertz.
    played: Vec<usize>,
}

/// Plays tones, each with its frequency and its level in dBFS, and listens once so many milliseconds
/// are over. The frequencies are rounded to whole hertz.
pub(crate) fn play_tones<S: Sample>(rig: &Rig<S>, tones: &[(f64, f64)], settled: f64) -> Tones {
    let rate = rig.rate();
    let second = samples(1_000.0, rate);
    let lead = samples(settled, rate);
    let played: Vec<_> = tones.iter().map(|(hertz, _)| whole(*hertz)).collect();
    let mut sound = vec![0.0; lead + second];
    for (hertz, (_, level)) in played.iter().zip(tones) {
        let gain = math::db_to_gain(*level);
        let turns: Vec<_> = second_of(*hertz, second).collect();
        for (sum, turn) in sound.iter_mut().zip(turns.iter().cycle()) {
            *sum += gain * turn.imaginary;
        }
    }
    let sound: Vec<_> = sound.into_iter().map(S::from_f64).collect();
    let heard = rig.play(&vec![sound; rig.channels()]).remove(0);
    let heard = heard[lead..].iter().map(|sample| (*sample).into());
    Tones {
        heard: heard.collect(),
        played,
    }
}

/// A complex tone in as many samples as a second has. Its angles are found in whole numbers, so that
/// it repeats exactly.
fn second_of(hertz: usize, second: usize) -> impl Iterator<Item = Complex> {
    let angle = TAU / number(second);
    (0..second).map(move |place| Complex::turn(angle * number(hertz * place % second)))
}

impl Tones {
    /// The frequency that the first tone really had.
    pub(crate) fn hertz(&self) -> f64 {
        number(self.played[0])
    }

    /// The levels at all whole frequencies of a range, in dBFS.
    pub(crate) fn levels(&self, hertz: Range<u32>) -> Vec<(f64, f64)> {
        let hertz: Vec<_> = hertz.map(f64::from).collect();
        let rate = number(self.heard.len());
        let turns: Vec<_> = hertz.iter().map(|hertz| hertz / rate).collect();
        let waves = transform_at(&self.heard, &turns).into_iter();
        let levels = waves.map(|[wave, _]| wave.times(2.0 / rate).level());
        hertz.into_iter().zip(levels).collect()
    }

    /// The level of what does not move, at 0 Hz, against the tones that were played, in decibels.
    pub(crate) fn still(&self) -> f64 {
        let second = number(self.heard.len());
        let still = self.heard.iter().sum::<f64>() / second;
        let turns: Vec<_> = self
            .played
            .iter()
            .map(|hertz| number(*hertz) / second)
            .collect();
        let waves = transform_at(&self.heard, &turns).into_iter();
        let own = waves.map(|[wave, _]| 0.5 * wave.times(2.0 / second).power());
        db_of_power(still * still / own.sum::<f64>())
    }

    /// The power of all that was not played, against that of all that was, in decibels. It is found
    /// by taking the tones away from what came out. What does not move at all does not count.
    pub(crate) fn added(&self) -> f64 {
        let second = self.heard.len();
        let mut rest = self.heard.clone();
        let mut own = 0.0;
        // The second time takes away what the sums of the first one have rounded.
        let all = self.played.iter().copied().chain([0]);
        for hertz in all.clone().chain(all) {
            let turns: Vec<_> = second_of(hertz, second).collect();
            let scale = if hertz == 0 { 1.0 } else { 2.0 } / number(second);
            let parts = rest.iter().zip(&turns);
            let wave = parts.fold(Complex::default(), |sum, (sample, turn)| {
                sum + turn.times(scale * sample)
            });
            for (sample, turn) in rest.iter_mut().zip(&turns) {
                *sample -= wave.real * turn.real + wave.imaginary * turn.imaginary;
            }
            if hertz > 0 {
                own += 0.5 * wave.power();
            }
        }
        db_of_power(power(&rest) / own)
    }
}

// Noise

/// What the numbers of a computer add to a sound: for `f32`, for a single rounding to it, and for
/// `f64`. Both rigs are the same but for the sample type.
///
/// The noise of `f64` is the difference between two runs at different levels, so it is right only for
/// a node that does the same at every level.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the rounding that is compared"
)]
pub(crate) fn roundings(single: &Rig<f32>, double: &Rig<f64>) -> [Vec<f64>; 3] {
    const LENGTH: usize = 1 << 16;
    let lead = samples(1_000.0, single.rate()).min(LENGTH);
    let sound = vec![quiet_noise(lead + LENGTH); single.channels()];
    let run = |factor: f64| -> Vec<f64> {
        let channel = |channel: &Vec<f32>| {
            let samples = channel.iter();
            samples.map(|sample| factor * f64::from(*sample)).collect()
        };
        let sound: Sound<f64> = sound.iter().map(channel).collect();
        scaled(&double.play(&sound)[0][lead..], 1.0 / factor)
    };
    let exact = run(1.0);
    let single = single.play(&sound).remove(0);
    let single = single[lead..].iter().zip(&exact);
    let single = single.map(|(one, exact)| f64::from(*one) - exact);
    let once = exact.iter().map(|exact| f64::from(*exact as f32) - exact);
    // The same sound at three quarters of its level is exact too, and is rounded elsewhere.
    let other = run(0.75);
    let twice = other.iter().zip(&exact).map(|(other, exact)| other - exact);
    [single.collect(), once.collect(), twice.collect()]
}

/// The mean power of a sound.
pub(crate) fn power(sound: &[f64]) -> f64 {
    sound.iter().map(|sample| sample * sample).sum::<f64>() / number(sound.len())
}

/// The levels of a noise in thirds of an octave, against a sine at full scale.
pub(crate) fn thirds(sound: &[f64], rate: u32) -> Vec<(f64, f64)> {
    let samples = number(sound.len());
    let windowed: Vec<_> = sound
        .iter()
        .enumerate()
        .map(|(place, sample)| {
            let turn = TAU * number(place) / samples;
            // The window of Hann, with the power of none.
            sample * (1.0 - math::cos(turn)) * (2.0_f64 / 3.0).sqrt()
        })
        .collect();
    let spectrum = spectrum(&windowed);
    let width = f64::from(rate) / samples;
    let third = math::exp2(1.0 / 6.0);
    let middles = (0..).map(|place| 25.0 * math::exp2(f64::from(place) / 3.0));
    middles
        .take_while(|middle| middle * third <= 0.5 * f64::from(rate))
        .map(|middle| {
            let bins = whole(middle / third / width)..whole(middle * third / width);
            let power: f64 = spectrum[bins].iter().map(|level| level * level).sum();
            (middle, db_of_power(power))
        })
        .collect()
}

// What stays

/// Noise for each channel, with numbers in between that are easily lost: a negative zero, one that
/// is close to the smallest, and one above full scale.
pub(crate) fn hard_noise<S: Sample>(channels: usize, samples: usize) -> Sound<S> {
    let channel = |channel: u32| {
        let sound = noise(channel + 1, samples).into_iter().enumerate();
        let sound = sound.map(|(place, sample)| match place % 101 {
            10 => -0.0,
            20 => 1e-42,
            30 => 7.3 * sample,
            _ => sample,
        });
        sound.map(S::from_f64).collect()
    };
    (0..).map(channel).take(channels).collect()
}

/// How many samples there are, and how many of them differ in any bit.
pub(crate) fn compared<S: Sample>(one: &[Vec<S>], other: &[Vec<S>]) -> [usize; 2] {
    let bits = |sample: &S| -> u64 { (*sample).into().to_bits() };
    let pairs = one.iter().flatten().zip(other.iter().flatten());
    pairs.fold([0, 0], |[all, differing], (one, other)| {
        [all + 1, differing + usize::from(bits(one) != bits(other))]
    })
}

/// The same for what goes into a node and what comes out, at all rates and in four layouts.
pub(crate) fn unchanged<S: Sample>(make: impl Fn(u32, Layout) -> Rig<S>) -> [usize; 2] {
    let mut sum = [0, 0];
    for rate in RATES {
        for layout in [
            Layout::mono(),
            Layout::stereo(),
            Layout::surround_5_1(),
            Layout::surround_7_1_4(),
        ] {
            let sound = hard_noise::<S>(layout.channels().len(), 9_600);
            let [all, differing] = compared(&make(rate, layout).play(&sound), &sound);
            sum = [sum[0] + all, sum[1] + differing];
        }
    }
    sum
}

/// What comes out of each channel against what went in, at the end of a sound, in decibels.
pub(crate) fn gains(rig: &Rig<f64>, sound: &[Vec<f64>]) -> Vec<f64> {
    const END: usize = 4_800;
    let heard = rig.play(sound);
    let end = |sound: &[f64]| power(&sound[sound.len() - END..]);
    let pairs = heard.iter().zip(sound);
    pairs
        .map(|(heard, sound)| db_of_power(end(heard) / end(sound)))
        .collect()
}

// Cost

/// The time that a graph around a node takes for noise, in percent of the time that the noise lasts.
/// `send` is called at the beginning of each control step, for a node that something moves or plays.
#[expect(clippy::disallowed_types, reason = "time is what is measured")]
pub(crate) fn share(rig: &Rig<f32>, mut send: impl FnMut(usize, &mut Hand<'_, f32>)) -> f64 {
    const TIMES: usize = 15;
    let samples = samples(200.0, rig.rate());
    let sound = quiet_noise(rig.channels() * samples);
    let sound: Vec<_> = sound.chunks(samples).map(<[f32]>::to_vec).collect();
    let mut one = || {
        let mut begin = None;
        rig.play_moving(&[&sound], |step, hand| {
            begin.get_or_insert_with(std::time::Instant::now);
            send(step, hand);
        });
        begin.expect("it ran").elapsed().as_secs_f64()
    };
    // Whatever else a computer does only ever adds to the time.
    let seconds = (0..TIMES).map(|_| one()).fold(f64::INFINITY, math::min);
    100.0 * seconds * f64::from(rig.rate()) / number(samples)
}

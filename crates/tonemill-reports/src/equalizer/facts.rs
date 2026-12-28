//! The numbers in the text of the report.

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Kind};

use super::SWINGS;
use super::measure::{
    ATTACKS, Band, COUNTS, FAMILIES, LEAPS, Miss, RATES, REACTING, Reaction, beating, burst, cost,
    delays, easing, empty, gain_over_time, is_promised, leaping, plain_bell, roundings, searched,
    static_levels, strongest_other, swinging, wanted_reaction,
};
use crate::report::{Fact, Settings};
use crate::rig::{Choice, Decibels, Layout, Profile, Rig, Sample};
use crate::signal::{Complex, db, db_of_power, highest, logarithmic, noise, number, scaled, sine};

const RATE: u32 = 48_000;

/// Half of full scale.
const LOUD: f64 = 0.5;

pub(super) fn all() -> Vec<Fact> {
    let mut facts = neutral();
    facts.extend(curves());
    facts.extend(sum_with_original());
    facts.extend(phase());
    facts.extend(reaction());
    facts.extend(movement());
    facts.extend(other_tones());
    facts.extend(noises());
    facts.extend(layouts());
    facts
}

/// With a true minus sign.
fn signed(value: f64, digits: usize) -> String {
    let text = format!("{:.digits$}", value.abs());
    let is_zero = text.bytes().all(|digit| matches!(digit, b'0' | b'.'));
    if value < 0.0 && !is_zero {
        format!("−{text}")
    } else {
        text
    }
}

fn level(value: f64) -> String {
    format!("{} dB", signed(value, 0))
}

/// Up to the next hundredth, as a limit has to be.
fn at_most(value: f64) -> String {
    format!("{} dB", signed((value * 100.0).ceil() / 100.0, 2))
}

fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Noise for each channel, with numbers in between that are easily lost: a negative zero, one that
/// is close to the smallest, and one above full scale.
fn hard_noise<S: Sample>(channels: usize, samples: usize) -> Vec<Vec<S>> {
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
fn compared<S: Sample>(one: &[Vec<S>], other: &[Vec<S>]) -> [usize; 2] {
    let bits = |sample: &S| -> u64 { (*sample).into().to_bits() };
    let pairs = one.iter().flatten().zip(other.iter().flatten());
    pairs.fold([0, 0], |[all, differing], (one, other)| {
        [all + 1, differing + usize::from(bits(one) != bits(other))]
    })
}

fn unchanged<S: Sample>() -> [usize; 2] {
    let mut sum = [0, 0];
    for rate in RATES {
        for layout in [
            Layout::mono(),
            Layout::stereo(),
            Layout::surround_5_1(),
            Layout::surround_7_1_4(),
        ] {
            let sound = hard_noise::<S>(layout.channels().len(), 9_600);
            let [all, differing] = compared(&empty(rate, layout, 4).play(&sound), &sound);
            sum = [sum[0] + all, sum[1] + differing];
        }
    }
    sum
}

fn neutral() -> Vec<Fact> {
    let [single, double] = [unchanged::<f32>(), unchanged::<f64>()];

    // One band goes up by 12 dB and comes back.
    let rig = Band::new(Kind::Bell, 1_000.0, 12.0, 1.0).alone::<f32>(RATE, Layout::mono());
    let sound = hard_noise::<f32>(1, 9_600);
    let begin = 100;
    let heard = rig.play_moving(&[&sound], |step, hand| {
        if step == begin {
            hand.turn(equalizer::GAIN.at(0), Decibels(0.0));
        }
    });
    let mut pairs = heard[0].iter().zip(&sound[0]);
    let last = pairs.rposition(|(one, other)| one.to_bits() != other.to_bits());
    let last = last.expect("it did something");
    let back = 1_000.0 * number(last + 1 - begin * rig.step()) / f64::from(RATE);

    // Everything at work, in both profiles.
    let busy = |profile| {
        let reaction = Reaction {
            threshold: -40.0,
            ratio: 4.0,
            attack: 1.0,
            release: 50.0,
        };
        let rig = reaction.put(plain_bell(1_000.0).alone::<f32>(RATE, Layout::stereo()));
        rig.profile(profile).play(&hard_noise(2, 48_000))
    };
    let [all, differing] = compared(&busy(Profile::draft()), &busy(Profile::render()));

    let first = |rate| {
        let heard = plain_bell(1_000.0).alone::<f64>(rate, Layout::mono());
        let heard = heard.impulse_response();
        heard.iter().position(|sample| *sample != 0.0)
    };
    let latency = empty::<f32>(RATE, Layout::stereo(), 4).latency();
    let first = RATES.map(first).into_iter().flatten().max();
    let step = empty::<f32>(RATE, Layout::stereo(), 4).step();
    let control_step = 1_000.0 * number(step) / f64::from(RATE);
    vec![
        ("neutral-samples", thousands(single[0] + double[0])),
        ("neutral-changed", thousands(single[1] + double[1])),
        ("neutral-again", format!("{back:.1} ms")),
        ("draft-samples", thousands(all)),
        ("draft-changed", thousands(differing)),
        ("latency", format!("{latency} samples")),
        ("control-step", format!("{control_step:.2} ms")),
        (
            "latency-measured",
            format!("{} samples", first.expect("a sound")),
        ),
    ]
}

fn worst<'a>(misses: impl IntoIterator<Item = &'a Miss>, value: impl Fn(&Miss) -> f64) -> &'a Miss {
    let misses = misses.into_iter();
    let worst = misses.max_by(|one, other| value(one).total_cmp(&value(other)));
    worst.expect("something was searched")
}

fn curves() -> Vec<Fact> {
    const NAMES: [[&str; RATES.len()]; FAMILIES.len()] = [
        [
            "bell-44", "bell-48", "bell-88", "bell-96", "bell-176", "bell-192",
        ],
        [
            "shelf-44",
            "shelf-48",
            "shelf-88",
            "shelf-96",
            "shelf-176",
            "shelf-192",
        ],
        [
            "low-cut-44",
            "low-cut-48",
            "low-cut-88",
            "low-cut-96",
            "low-cut-176",
            "low-cut-192",
        ],
        [
            "high-cut-44",
            "high-cut-48",
            "high-cut-88",
            "high-cut-96",
            "high-cut-176",
            "high-cut-192",
        ],
    ];
    let mut facts = Vec::new();
    for (names, (_, kinds)) in NAMES.iter().zip(FAMILIES) {
        for (name, misses) in names.iter().zip(searched()) {
            let misses = misses
                .iter()
                .filter(|miss| kinds.contains(&miss.band.kind) && is_promised(&miss.band));
            let worst = worst(misses, |miss| miss.difference);
            facts.push((*name, at_most(worst.difference)));
        }
    }

    let all = || searched().iter().flatten();
    let promised = || all().filter(|miss| is_promised(&miss.band));
    let most = worst(promised(), |miss| miss.difference);
    let narrow = |kinds: &'static [Kind]| {
        let misses = all().filter(move |miss| kinds.contains(&miss.band.kind) && miss.band.q > 2.0);
        at_most(worst(misses, |miss| miss.difference).difference)
    };
    let of_kind = |kind| {
        let misses = promised().filter(move |miss| miss.band.kind == kind);
        at_most(worst(misses, |miss| miss.difference).difference)
    };
    facts.extend([
        ("searched", thousands(all().count())),
        ("worst", at_most(most.difference)),
        ("worst-kind", most.band.kind.name().to_owned()),
        (
            "worst-band",
            format!("{:.1} kHz", most.band.hertz / 1_000.0),
        ),
        (
            "worst-rate",
            format!("{} kHz", f64::from(most.rate) / 1_000.0),
        ),
        ("worst-q", format!("{:.1}", most.band.q)),
        ("worst-at", format!("{:.1} kHz", most.at / 1_000.0)),
        ("gentle-low-cut", of_kind(Kind::LowCut12)),
        ("steep-low-cut", of_kind(Kind::LowCut24)),
        ("gentle-high-cut", of_kind(Kind::HighCut12)),
        (
            "beyond",
            at_most(worst(promised(), |miss| miss.beyond).beyond),
        ),
        ("narrow-bell", narrow(&[Kind::Bell])),
        ("narrow-low-cut", narrow(&[Kind::LowCut12, Kind::LowCut24])),
        (
            "narrow-high-cut",
            narrow(&[Kind::HighCut12, Kind::HighCut24]),
        ),
    ]);
    facts
}

/// By how much more the sum of a sound and its equalized copy cancels than with an analog band.
fn sum_with_original() -> Vec<Fact> {
    let places = logarithmic(250.0, 20_000.0, 152);
    let mut most: f64 = 0.0;
    for hertz in logarithmic(1_000.0, 20_000.0, 14) {
        for gain in [-18.0, -12.0, -6.0, 6.0, 12.0, 18.0] {
            for kind in [Kind::Bell, Kind::LowShelf, Kind::HighShelf] {
                for q in [0.3, 0.707, 2.0] {
                    let band = Band::new(kind, hertz, gain, q);
                    let model = band.model();
                    let found = band.response(RATES[0], &places);
                    let less = places.iter().zip(found).map(|(hertz, wave)| {
                        let analog = Complex::ONE + model.response(*hertz);
                        analog.level() - (Complex::ONE + wave).level()
                    });
                    most = math::max(most, highest(less));
                }
            }
        }
    }
    vec![("sum-with-original", at_most(most))]
}

fn phase() -> Vec<Fact> {
    // The band that the graph shows at first.
    let band = Band::new(Kind::Bell, 12_000.0, 12.0, 1.0);
    let at = |rate| {
        let degrees = 360.0 * band.response(rate, &[band.hertz])[0].cycles();
        format!("{}°", signed(degrees, 0))
    };
    let low = Band::new(Kind::Bell, 100.0, 12.0, 1.0);
    let late = RATES.map(|rate| delays(&low.alone(rate, Layout::mono()), rate, &[100.0])[0].1);
    let analog = 1_000.0 * low.model().group_delay(100.0);
    let differences = late.map(|ms| (ms - analog).abs());
    vec![
        ("phase-44", at(44_100)),
        ("phase-96", at(96_000)),
        ("phase-192", at(192_000)),
        ("delay", format!("{analog:.1} ms")),
        ("delay-difference", {
            let most = 1_000.0 * highest(differences);
            format!("{most:.1} µs")
        }),
    ]
}

/// When a band has done 63% of what it does in the end.
fn reached(hertz: f64, attack: f64) -> f64 {
    let reaction = Reaction {
        threshold: -24.0,
        ratio: 4.0,
        attack,
        release: 150.0,
    };
    let begin = 200.0;
    let side = burst(hertz, RATE, [begin, begin + 600.0, begin + 600.0]);
    let band = Band::new(Kind::Bell, hertz, 0.0, 1.0);
    let levels = gain_over_time(band, reaction, RATE, hertz, &side);
    let end = levels[levels.len() - 1];
    let place = levels.iter().position(|level| *level <= 0.632 * end);
    1_000.0 * number(place.expect("it gets there")) / f64::from(RATE) - begin
}

fn reaction() -> Vec<Fact> {
    let inputs: Vec<_> = (0..=30).map(|step| 2.0 * f64::from(step) - 60.0).collect();
    let mut miss: f64 = 0.0;
    for rate in [44_100, 48_000, 192_000] {
        for ratio in [0.5, 1.5, 4.0, 20.0] {
            let found = static_levels(rate, &inputs, -30.0, ratio, 36.0);
            let differences = inputs.iter().zip(found).map(|(level, found)| {
                (found - level - wanted_reaction(*level, -30.0, ratio, 36.0)).abs()
            });
            miss = math::max(miss, highest(differences));
        }
    }
    let ms = |value: f64| format!("{value:.0} ms");
    let [low, bass, middle, high] = REACTING.map(|hertz| ms(reached(hertz, 10.0)));
    let [low_fast, _, middle_fast, _] = REACTING.map(|hertz| ms(reached(hertz, 1.0)));
    vec![
        ("static-difference", format!("{miss:.3} dB")),
        ("attack-50", low),
        ("attack-200", bass),
        ("attack-1000", middle),
        ("attack-8000", high),
        ("fast-attack-50", low_fast),
        ("fast-attack-1000", middle_fast),
    ]
}

/// The strongest tone more than 1 kHz away from the one that was played.
fn far(spectrum: &[f64], rate: u32, tone: f64) -> f64 {
    let width = 0.5 * f64::from(rate) / number(spectrum.len());
    let others = spectrum.iter().enumerate();
    let others = others.filter(|(bin, _)| (number(*bin) * width - tone).abs() > 1_000.0);
    db(highest(others.map(|(_, level)| *level)))
}

fn movement() -> Vec<Fact> {
    let swing = |tone: f64, times| {
        let band = Band::new(Kind::Bell, 1.2 * tone, 12.0, 2.0);
        level(far(&swinging(band, RATE, tone, 1.0, times), RATE, tone))
    };
    // At sixteen moments, which lie somewhere else in the waves of the sound each time.
    let loudest = |heard: &dyn Fn(usize) -> Vec<f64>| {
        let peaks = (0..16).map(|moment| {
            let heard = heard(150 + 3 * moment);
            highest(heard[4_000..].iter().map(|sample| sample.abs()))
        });
        format!("{} dBFS", signed(db(highest(peaks)), 0))
    };
    let leaps = LEAPS.map(|leap| loudest(&|before| leaping(leap, RATE, before, 100)));
    let eased = loudest(&|before| easing(RATE, before, 50.0));
    let [frequency, q, kind, off, shelf] = leaps;
    vec![
        ("swing-slow", swing(1_000.0, SWINGS[0])),
        ("swing-fast", swing(1_000.0, SWINGS[1])),
        ("swing-fast-5k", swing(5_000.0, SWINGS[1])),
        ("leap-frequency", frequency),
        ("leap-q", q),
        ("leap-kind", kind),
        ("leap-off", off),
        ("leap-shelf", shelf),
        ("eased-shelf", eased),
    ]
}

fn other_tones() -> Vec<Fact> {
    let reaction = |attack| Reaction {
        threshold: -24.0,
        ratio: 4.0,
        attack,
        release: 150.0,
    };
    let tones = logarithmic(20.0, 20_000.0, 31);
    let still_single = highest([44_100, 192_000].iter().flat_map(|rate| {
        tones.iter().map(|tone| {
            let rig: Rig<f32> = plain_bell(*tone).alone(*rate, Layout::mono());
            strongest_other(&rig, *rate, *tone, 700.0)
        })
    }));
    let still_double = highest([44_100, 192_000].iter().flat_map(|rate| {
        tones.iter().map(|tone| {
            let rig: Rig<f64> = plain_bell(*tone).alone(*rate, Layout::mono());
            strongest_other(&rig, *rate, *tone, 700.0)
        })
    }));
    let reacting = |attack: f64, tone: f64| {
        let reaction = reaction(attack);
        let rig: Rig<f64> = reaction.put(plain_bell(tone).alone(RATE, Layout::mono()));
        strongest_other(&rig, RATE, tone, reaction.settled())
    };
    let from_30 = logarithmic(30.0, 20_000.0, 29);
    let beats = ATTACKS.map(|attack| {
        let reaction = reaction(attack);
        let rig = reaction.put(plain_bell(1_000.0).alone(RATE, Layout::mono()));
        let mut spectrum = beating(&rig, RATE, 50.0, reaction.settled());
        // The two tones are the strongest, and all others lie beside them.
        spectrum.sort_by(f64::total_cmp);
        let [.., other, tone, _] = spectrum[..] else {
            unreachable!("a spectrum has many values")
        };
        level(db(other / tone))
    });
    let [beat_fast, beat, beat_slow] = beats;
    vec![
        ("rest-f32", level(still_single)),
        ("rest-f64", level(still_double)),
        ("harmonics-20", level(reacting(1.0, 20.0))),
        ("harmonics-20-slow", level(reacting(10.0, 20.0))),
        (
            "harmonics",
            level(highest(from_30.iter().map(|tone| reacting(1.0, *tone)))),
        ),
        (
            "harmonics-slow",
            level(highest(from_30.iter().map(|tone| reacting(10.0, *tone)))),
        ),
        ("beat-fast", beat_fast),
        ("beat", beat),
        ("beat-slow", beat_slow),
    ]
}

/// The level of a sound as a whole, against a sine at full scale.
fn whole_level(sound: &[f64]) -> String {
    let power = sound.iter().map(|sample| sample * sample).sum::<f64>() / number(sound.len());
    format!("{} dBFS", signed(db_of_power(2.0 * power), 0))
}

fn noises() -> Vec<Fact> {
    let band = |hertz| Band::new(Kind::Bell, hertz, 12.0, 1.0);
    let [single, once, double] = roundings(band(50.0), 1, RATE);
    let [eight, ..] = roundings(band(50.0), 8, RATE);
    let [.., hard] = roundings(Band::new(Kind::Bell, 20.0, 12.0, 1.0), 1, 192_000);
    assert_eq!(single, once, "one band rounds once");
    vec![
        ("noise-f32", whole_level(&single)),
        ("noise-f32-eight", whole_level(&eight)),
        ("noise-f64", whole_level(&double)),
        ("noise-f64-hard", whole_level(&hard)),
    ]
}

/// What comes out of each channel against what went in, at the end of a sound.
fn gains(rig: &Rig<f64>, sound: &[Vec<f64>]) -> Vec<f64> {
    let heard = rig.play(sound);
    let power = |sound: &[f64]| -> f64 {
        let end = &sound[sound.len() - 4_800..];
        end.iter().map(|sample| sample * sample).sum()
    };
    let pairs = heard.iter().zip(sound);
    pairs
        .map(|(heard, sound)| db_of_power(power(heard) / power(sound)))
        .collect()
}

fn layouts() -> Vec<Fact> {
    let reaction = Reaction {
        threshold: -24.0,
        ratio: 4.0,
        attack: 10.0,
        release: 150.0,
    };
    let tone = sine(1_000.0, RATE, 48_000);
    let bell = Band::new(Kind::Bell, 1_000.0, 0.0, 1.0);
    let stereo = reaction.put(bell.alone(RATE, Layout::stereo()));
    let sound = [scaled(&tone, LOUD), scaled(&tone, 0.01)];
    let linked = gains(&stereo, &sound);
    let alone = gains(&stereo, &[vec![1e-9; 48_000], scaled(&tone, 0.01)]);

    // A quiet bass in front, and a loud one in the channel for low effects.
    let layout = Layout::surround_5_1();
    let bass = sine(40.0, RATE, 48_000);
    let shelf = Band::new(Kind::LowShelf, 120.0, 0.0, 0.707);
    let large = reaction.put(shelf.alone(RATE, layout.clone()));
    let mut sound = vec![scaled(&bass, 0.01); layout.channels().len()];
    sound[3] = scaled(&bass, LOUD);
    let low_effects = gains(&large, &sound);

    // Only the first channel sounds.
    let mut sound = vec![vec![0.0; 48_000]; layout.channels().len()];
    sound[0] = scaled(&tone, LOUD);
    let heard = reaction.put(bell.alone::<f64>(RATE, layout)).play(&sound);
    let others = heard[1..].iter().flatten();
    let leaked = others.filter(|sample| **sample != 0.0).count();
    vec![
        ("linked-left", format!("{} dB", signed(linked[0], 1))),
        ("linked-right", format!("{} dB", signed(linked[1], 1))),
        ("unlinked-right", format!("{} dB", signed(alone[1], 1))),
        ("low-effects", format!("{} dB", signed(low_effects[0], 1))),
        ("leaked", thousands(leaked)),
    ]
}

pub(super) fn of_cost() -> Vec<Fact> {
    let lines = cost(&Settings::defaults(&[]));
    let share = |line: usize, count: usize| lines[line].points[count].1;
    let last = COUNTS.len() - 1;
    let percent = |value: f64| {
        let digits = if value < 0.1 { 3 } else { 2 };
        format!("{value:.digits$}%")
    };
    let each = |line| (share(line, last) - share(line, 0)) / f64::from(COUNTS[last] - COUNTS[0]);
    vec![
        ("cost-four", percent(share(0, 2))),
        ("cost-most", percent(share(0, last))),
        ("cost-reacting", format!("{:.1}", each(1) / each(0))),
        ("cost-moving", format!("{:.1}", each(2) / each(0))),
        ("cost-large", percent(share(4, last))),
        ("cost-192", percent(share(3, last))),
    ]
}

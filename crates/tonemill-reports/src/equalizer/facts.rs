//! The numbers in the text of the report.

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Kind};

use super::SWINGS;
use super::measure::{
    Band, COUNTS, FAMILIES, LEAPS, Miss, PACES, REACTING, REST, Reaction, added, between_the_rates,
    easing, empty, far_raised, gain_over_time, is_promised, leaping, plain_bell, repeated,
    searched, static_levels, swinging, wanted_reaction,
};
use crate::measure::{
    RATES, SHORT, burst, compared, delays, gains, hard_noise, pad, play_tones, power, roundings,
    unchanged,
};
use crate::report::{Curve, Fact};
use crate::rig::{Choice, Decibels, Layout, Profile, Rig, Sample};
use crate::signal::{Complex, db, highest, logarithmic, ms, number, scaled, sine};
use crate::text::{
    at_most, kilohertz, level, milliseconds, percent, signed, thousands, whole_level,
};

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

fn neutral() -> Vec<Fact> {
    let single = unchanged(|rate, layout| empty::<f32>(rate, layout, 4));
    let double = unchanged(|rate, layout| empty::<f64>(rate, layout, 4));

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
    let back = ms(last + 1 - begin * rig.step(), RATE);

    // Everything at work, in both profiles.
    let busy = |profile| {
        let reaction = Reaction::new(4.0, 1.0, 50.0);
        let rig = reaction.put(plain_bell(1_000.0).alone::<f32>(RATE, Layout::stereo()));
        rig.profile(profile).play(&hard_noise(2, 48_000))
    };
    let [all, differing] = compared(&busy(Profile::draft()), &busy(Profile::render()));

    let found = RATES.map(|rate| {
        plain_bell(1_000.0)
            .alone::<f64>(rate, Layout::mono())
            .latency_found()
    });
    let found = found.into_iter().max().expect("some rates");
    let rig = empty::<f32>(RATE, Layout::stereo(), 4);
    vec![
        ("neutral-samples", thousands(single[0] + double[0])),
        ("neutral-changed", thousands(single[1] + double[1])),
        ("neutral-again", format!("{back:.1} ms")),
        ("draft-samples", thousands(all)),
        ("draft-changed", thousands(differing)),
        ("latency", format!("{} samples", rig.latency())),
        ("control-step", format!("{:.2} ms", ms(rig.step(), RATE))),
        ("latency-measured", format!("{found} samples")),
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
    let raised = far_raised();
    let raised = |up_to: f64| {
        let misses = raised.iter().filter(|miss| miss.band.gain.abs() <= up_to);
        at_most(worst(misses, |miss| miss.difference).difference)
    };
    facts.extend([
        ("between", at_most(between_the_rates())),
        ("raised-24", raised(24.0)),
        ("raised-36", raised(36.0)),
        ("searched", thousands(all().count())),
        ("worst", at_most(most.difference)),
        ("worst-kind", most.band.kind.name().to_owned()),
        ("worst-band", kilohertz(most.band.hertz, 1)),
        ("worst-rate", kilohertz(f64::from(most.rate), 0)),
        ("worst-q", format!("{:.1}", most.band.q)),
        ("worst-at", kilohertz(most.at, 1)),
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
    // Where a cut begins, at the rate that has the least room above it.
    let of_cut = |kind| {
        let cut = Band::new(kind, 10_000.0, 0.0, 0.707);
        let [found] = cut.response(RATES[0], &[cut.hertz])[..] else {
            unreachable!("one frequency gives one wave")
        };
        let off = (found / cut.model().response(cut.hertz)).cycles();
        format!("{}°", signed(360.0 * off.abs(), 0))
    };
    let low = Band::new(Kind::Bell, 100.0, 12.0, 1.0);
    let late = RATES.map(|rate| delays(&low.alone(rate, Layout::mono()), SHORT, &[100.0])[0].1);
    let analog = 1_000.0 * low.model().group_delay(100.0);
    let differences = late.map(|ms| (ms - analog).abs());
    vec![
        ("phase-44", at(44_100)),
        ("phase-96", at(96_000)),
        ("phase-192", at(192_000)),
        ("phase-high-cut-12", of_cut(Kind::HighCut12)),
        ("phase-high-cut-24", of_cut(Kind::HighCut24)),
        ("delay", format!("{analog:.1} ms")),
        ("delay-difference", {
            let most = 1_000.0 * highest(differences);
            format!("{most:.1} µs")
        }),
    ]
}

/// When a band has done 63% of what it does in the end, after a loud tone begins and after it ends.
fn reached(hertz: f64, [attack, release]: [f64; 2]) -> [f64; 2] {
    const BEGIN: f64 = 200.0;
    const END: f64 = 800.0;
    let side = burst(hertz, RATE, [BEGIN, END, 2.0 * END]);
    let band = Band::new(Kind::Bell, hertz, 0.0, 1.0);
    let levels = gain_over_time(
        band,
        Reaction::new(4.0, attack, release),
        RATE,
        hertz,
        &side,
    );
    let turn = crate::signal::samples(END, RATE);
    let end = levels[turn - 1];
    let down = levels.iter().position(|level| *level <= 0.632 * end);
    let up = levels[turn..]
        .iter()
        .position(|level| *level >= 0.368 * end);
    let [down, up] = [down, up].map(|place| ms(place.expect("it gets there"), RATE));
    [down - BEGIN, up]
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
    let usual = REACTING.map(|hertz| reached(hertz, [10.0, 150.0]).map(milliseconds));
    let [low, bass, middle, high] = usual;
    let short = [50.0, 1_000.0].map(|hertz| reached(hertz, [1.0, 10.0]).map(milliseconds));
    let [low_short, middle_short] = short;
    let mut facts = vec![("static-difference", format!("{miss:.3} dB"))];
    let mut add = |names: [&'static str; 2], times| facts.extend(names.into_iter().zip(times));
    add(["attack-50", "release-50"], low);
    add(["attack-200", "release-200"], bass);
    add(["attack-1000", "release-1000"], middle);
    add(["attack-8000", "release-8000"], high);
    add(["fast-attack-50", "fast-release-50"], low_short);
    add(["fast-attack-1000", "fast-release-1000"], middle_short);
    facts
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
    let hard_swing = |octaves| {
        let band = Band::new(Kind::Bell, 1_200.0, 18.0, 10.0);
        level(far(
            &swinging(band, RATE, 1_000.0, octaves, SWINGS[1]),
            RATE,
            1_000.0,
        ))
    };
    // At sixteen moments, which lie somewhere else in the waves of the sound each time.
    let loudest = |heard: &dyn Fn(usize) -> Vec<f64>| {
        let peaks = (0..16).map(|moment| {
            let heard = heard(150 + 3 * moment);
            highest(heard[4_000..].iter().map(|sample| sample.abs()))
        });
        db(highest(peaks))
    };
    let written = |level: f64| format!("{} dBFS", signed(level, 0));
    let leaps = LEAPS.map(|leap| loudest(&|before| leaping(leap, RATE, before, 100)));
    let eased = loudest(&|before| easing(RATE, before, 50.0));
    let [frequency, q, kind, off, shelf] = leaps.map(written);
    // The shelf is neutral until it leaps, so the sound is as loud as it came in.
    let before = db(highest(pad(RATE, 48_000).iter().map(|sample| sample.abs())));
    vec![
        ("swing-slow", swing(1_000.0, SWINGS[0])),
        ("swing-fast", swing(1_000.0, SWINGS[1])),
        ("swing-fast-5k", swing(5_000.0, SWINGS[1])),
        ("swing-hard", hard_swing(1.0)),
        ("swing-hardest", hard_swing(4.0)),
        ("leap-frequency", frequency),
        ("leap-q", q),
        ("leap-kind", kind),
        ("leap-off", off),
        ("leap-shelf", shelf),
        ("leap-shelf-below", level(before - leaps[4])),
        ("leap-sound", written(before)),
        ("eased-shelf", written(eased)),
    ]
}

/// The most that is added to one of some tones between 20 Hz and 20 kHz, at the hardest rates.
fn at_rest<S: Sample>() -> f64 {
    let tones = logarithmic(20.0, 20_000.0, 11);
    highest([44_100, 192_000].iter().flat_map(|rate| {
        tones.iter().map(|tone| {
            let rig: Rig<S> = plain_bell(*tone).alone(*rate, Layout::mono());
            added(&rig, *tone, false, REST)[1]
        })
    }))
}

/// What a band that reacts adds to one tone, to a bass note with an overtone, and to two tones that
/// beat, for each of the [`PACES`].
fn reacting(pace: [f64; 2]) -> [f64; 3] {
    let reaction = Reaction::new(4.0, pace[0], pace[1]);
    let rig = |band: Band| -> Rig<f64> { reaction.put(band.alone(RATE, Layout::mono())) };
    let one = logarithmic(20.0, 20_000.0, 31).into_iter();
    let one = one.map(|tone| {
        let bell = plain_bell(tone);
        added(&rig(bell), tone, false, reaction.settled(bell))[1]
    });
    let shelf = Band::new(Kind::LowShelf, 150.0, 0.0, 0.707);
    let bass = added(&rig(shelf), 50.0, true, reaction.settled(shelf))[1];
    let two = [(1_000.0, -12.0), (1_050.0, -12.0)];
    let bell = plain_bell(1_000.0);
    let two = play_tones(&rig(bell), &two, reaction.settled(bell));
    [highest(one), bass, two.added()]
}

fn other_tones() -> Vec<Fact> {
    const NAMES: [[&str; 3]; PACES.len()] = [
        ["tone-1-10", "bass-1-10", "beat-1-10"],
        ["tone-1-150", "bass-1-150", "beat-1-150"],
        ["tone-10-150", "bass-10-150", "beat-10-150"],
        ["tone-50-500", "bass-50-500", "beat-50-500"],
    ];
    let mut facts = vec![
        ("rest-f32", level(at_rest::<f32>())),
        ("rest-f64", level(at_rest::<f64>())),
    ];
    for (names, pace) in NAMES.iter().zip(PACES) {
        facts.extend(names.iter().copied().zip(reacting(pace).map(level)));
    }
    let shelf = Band::new(Kind::LowShelf, 150.0, 0.0, 0.707);
    let fastest = Reaction::new(4.0, PACES[0][0], PACES[0][1]);
    let rig: Rig<f64> = fastest.put(shelf.alone(RATE, Layout::mono()));
    let bass = play_tones(
        &rig,
        &[(50.0, -6.0), (100.0, -12.0)],
        fastest.settled(shelf),
    );
    facts.push(("bass-still", level(bass.still())));
    // The further a tone lies above the threshold, the more is added, until the range holds the gain.
    let hardest = |[attack, release]: [f64; 2]| {
        let band = Band::new(Kind::Bell, 20.0, 0.0, 10.0);
        let all = [-43.0, -42.0, -24.0, -6.0].map(|threshold| {
            let reaction = Reaction {
                threshold,
                ..Reaction::new(20.0, attack, release)
            };
            let rig: Rig<f64> = reaction.put(band.alone(192_000, Layout::mono()));
            added(&rig, 20.0, false, reaction.settled(band))[1]
        });
        level(highest(all))
    };
    facts.push(("hardest-short", hardest(PACES[0])));
    facts.push(("hardest", hardest(PACES[2])));
    facts
}

fn noises() -> Vec<Fact> {
    let of = |hertz, bands, rate| {
        let band = Band::new(Kind::Bell, hertz, 12.0, 1.0);
        roundings(&repeated(band, bands, rate), &repeated(band, bands, rate))
    };
    let [single, once, double] = of(50.0, 1, RATE);
    let [eight, ..] = of(50.0, 8, RATE);
    let [.., hard] = of(20.0, 1, 192_000);
    assert_eq!(single, once, "one band rounds once");
    vec![
        ("noise-f32", whole_level(power(&single))),
        ("noise-f32-eight", whole_level(power(&eight))),
        ("noise-f64", whole_level(power(&double))),
        ("noise-f64-hard", whole_level(power(&hard))),
    ]
}

fn layouts() -> Vec<Fact> {
    let reaction = Reaction::new(4.0, 10.0, 150.0);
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

pub(super) fn of_cost(lines: &[Curve]) -> Vec<Fact> {
    let share = |line: usize, count: usize| lines[line].points[count].1;
    let last = COUNTS.len() - 1;
    let each = |line| (share(line, last) - share(line, 0)) / f64::from(COUNTS[last] - COUNTS[0]);
    vec![
        ("cost-four", percent(share(0, 2))),
        ("cost-four-reacting", percent(share(1, 2))),
        ("cost-most", percent(share(0, last))),
        ("cost-reacting", format!("{:.1}", each(1) / each(0))),
        ("cost-moving", format!("{:.1}", each(2) / each(0))),
        ("cost-large", percent(share(4, last))),
        ("cost-192", percent(share(3, last))),
    ]
}

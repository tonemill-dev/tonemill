//! One function for each graph, and what they share.

use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;
use std::time::Instant;

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Equalizer, IN, Kind, OUT, SIDECHAIN};

use crate::analog::Analog;
use crate::report::{Curve, Ink, Settings};
use crate::rig::{Choice, Decibels, Hand, Hertz, Layout, Plain, Rig, Sample, Seconds};
use crate::signal::{
    Complex, db, db_of_power, highest, logarithmic, noise, number, outline, samples, scaled, sine,
    spectrum, transform_at, whole, whole_cycles,
};

pub(crate) const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// No shelf goes beyond this `q`.
const HIGHEST_Q_OF_SHELF: f64 = 2.0;
/// The bend around a threshold, in decibels.
const KNEE: f64 = 6.0;

/// One band of an equalizer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Band {
    pub(crate) kind: Kind,
    pub(crate) hertz: f64,
    pub(crate) gain: f64,
    pub(crate) q: f64,
}

pub(crate) fn kind(name: &str) -> Kind {
    let mut kinds = Kind::ALL.iter();
    let kind = kinds.find(|kind| kind.name() == name);
    *kind.expect("a kind of the equalizer")
}

pub(crate) const fn has_gain(kind: Kind) -> bool {
    matches!(kind, Kind::Bell | Kind::LowShelf | Kind::HighShelf)
}

impl Band {
    pub(crate) const fn new(kind: Kind, hertz: f64, gain: f64, q: f64) -> Self {
        Self {
            kind,
            hertz,
            gain,
            q,
        }
    }

    pub(crate) fn of(settings: &Settings<'_>) -> Self {
        Self::new(
            kind(settings.choice("kind")),
            settings.number("frequency"),
            settings.number("gain"),
            settings.number("q"),
        )
    }

    pub(crate) fn model(self) -> Analog {
        let Self {
            kind,
            hertz,
            gain,
            q,
        } = self;
        let of_shelf = math::min(q, HIGHEST_Q_OF_SHELF);
        match kind {
            Kind::Bell => Analog::bell(hertz, q, gain),
            Kind::LowShelf => Analog::low_shelf(hertz, of_shelf, gain),
            Kind::HighShelf => Analog::high_shelf(hertz, of_shelf, gain),
            Kind::LowCut12 => Analog::low_cut(hertz, q),
            Kind::LowCut24 => Analog::steep(Analog::low_cut, hertz, q),
            Kind::HighCut12 => Analog::high_cut(hertz, q),
            Kind::HighCut24 => Analog::steep(Analog::high_cut, hertz, q),
            _ => unreachable!("a kind without a formula"),
        }
    }

    fn put<S: Sample>(self, rig: Rig<S>, place: u32) -> Rig<S> {
        rig.with(equalizer::KIND.at(place), self.kind)
            .with(equalizer::FREQUENCY.at(place), Hertz(self.hertz))
            .with(equalizer::GAIN.at(place), Decibels(self.gain))
            .with(equalizer::Q.at(place), Plain(self.q))
    }

    /// An equalizer with nothing else.
    pub(crate) fn alone<S: Sample>(self, rate: u32, layout: Layout) -> Rig<S> {
        self.put(empty(rate, layout, 1), 0)
    }

    pub(crate) fn response(self, rate: u32, hertz: &[f64]) -> Vec<Complex> {
        response(&self.alone(rate, Layout::mono()), rate, hertz)
    }
}

pub(crate) fn empty<S: Sample>(rate: u32, layout: Layout, bands: u32) -> Rig<S> {
    Rig::new::<Equalizer>(rate, layout, &[IN, SIDECHAIN], OUT).set(equalizer::BANDS, bands)
}

/// How a band reacts to level, with times in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reaction {
    pub(crate) threshold: f64,
    pub(crate) ratio: f64,
    pub(crate) attack: f64,
    pub(crate) release: f64,
}

impl Reaction {
    /// The time after which nothing moves any more under a steady sound, in milliseconds. Less than
    /// -138 dB of the way is left then.
    pub(crate) fn settled(self) -> f64 {
        300.0 + 16.0 * (self.attack + self.release)
    }

    pub(crate) fn put<S: Sample>(self, rig: Rig<S>) -> Rig<S> {
        rig.with(equalizer::THRESHOLD.at(0), Decibels(self.threshold))
            .with(equalizer::RATIO.at(0), Plain(self.ratio))
            .with(equalizer::ATTACK.at(0), Seconds(0.001 * self.attack))
            .with(equalizer::RELEASE.at(0), Seconds(0.001 * self.release))
    }
}

/// Gain and phase of a graph that stands still, at some frequencies.
pub(crate) fn response(rig: &Rig<f64>, rate: u32, hertz: &[f64]) -> Vec<Complex> {
    let turns: Vec<_> = hertz.iter().map(|hertz| hertz / f64::from(rate)).collect();
    let parts = transform_at(&rig.impulse_response(), &turns);
    parts.into_iter().map(|[whole, _]| whole).collect()
}

fn rate(settings: &Settings<'_>) -> u32 {
    let name = settings.choice("rate");
    let rate = RATES.into_iter().find(|rate| in_khz(*rate) == name);
    rate.expect("a rate of the report")
}

/// Where a graph reads a curve: evenly on a logarithmic axis up to Nyquist, and at one frequency
/// that matters.
fn places(rate: u32, important: f64) -> Vec<f64> {
    let nyquist = 0.5 * f64::from(rate);
    let mut places = logarithmic(20.0, nyquist, 500);
    if important > 20.0 && important < nyquist {
        let after = places.partition_point(|place| *place < important);
        places.insert(after, important);
    }
    places
}

fn levels(places: &[f64], waves: &[Complex]) -> Vec<(f64, f64)> {
    let levels = waves.iter().map(|wave| wave.level());
    places.iter().copied().zip(levels).collect()
}

fn in_khz(rate: u32) -> String {
    format!("{} kHz", f64::from(rate) / 1_000.0)
}

/// One line for each sample rate.
fn at_each_rate(measure: impl Fn(u32) -> Vec<(f64, f64)>) -> impl Iterator<Item = Curve> {
    let rates = RATES.into_iter().enumerate();
    rates.map(move |(place, rate)| Curve::new(in_khz(rate), Ink::Kind(place), measure(rate)))
}

/// A line of the analog model over all that any rate can show.
fn model(band: Band, value: impl Fn(&Analog, f64) -> f64) -> Curve {
    let model = band.model();
    let places = places(192_000, band.hertz);
    Curve::model(
        places
            .into_iter()
            .map(|hertz| (hertz, value(&model, hertz))),
    )
}

/// Bands as one might set them for a whole mix.
pub(crate) fn five_bands(settings: &Settings<'_>) -> [(&'static str, Band); 5] {
    [
        ("Low cut", Band::new(Kind::LowCut12, 30.0, 0.0, 0.707)),
        (
            "Low shelf",
            Band::new(Kind::LowShelf, 120.0, settings.number("shelf"), 0.707),
        ),
        (
            "Bell at 400 Hz",
            Band::new(Kind::Bell, 400.0, settings.number("low"), 1.4),
        ),
        (
            "Bell at 3 kHz",
            Band::new(Kind::Bell, 3_000.0, settings.number("high"), 1.0),
        ),
        (
            "High shelf",
            Band::new(Kind::HighShelf, 9_000.0, settings.number("air"), 0.707),
        ),
    ]
}

pub(crate) fn in_a_row<S: Sample>(bands: &[Band], rate: u32, layout: Layout) -> Rig<S> {
    let count = u32::try_from(bands.len()).expect("a few bands");
    let all = (0..).zip(bands);
    all.fold(empty(rate, layout, count), |rig, (place, band)| {
        band.put(rig, place)
    })
}

pub(crate) fn bands(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let bands = five_bands(settings);
    let places = places(rate, 3_000.0);
    let rig = in_a_row(&bands.map(|(_, band)| band), rate, Layout::mono());
    let models: Vec<_> = bands.iter().map(|(_, band)| band.model()).collect();
    let sum = |hertz: f64| models.iter().map(|model| model.level(hertz)).sum();
    let mut curves: Vec<_> = bands
        .iter()
        .map(|(name, band)| {
            Curve::new(
                *name,
                Ink::Part,
                levels(&places, &band.response(rate, &places)),
            )
        })
        .collect();
    let together = levels(&places, &response(&rig, rate, &places));
    curves.push(Curve::new("All bands", Ink::Kind(0), together));
    curves.push(Curve::new(
        "Sum of the analog models",
        Ink::Model,
        places.iter().map(|hertz| (*hertz, sum(*hertz))),
    ));
    curves
}

pub(crate) fn magnitude(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    let measured = at_each_rate(|rate| {
        let places = places(rate, band.hertz);
        levels(&places, &band.response(rate, &places))
    });
    std::iter::once(model(band, Analog::level))
        .chain(measured)
        .collect()
}

pub(crate) fn deviation(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    let model = band.model();
    at_each_rate(|rate| {
        let places = places(rate, band.hertz);
        let levels = levels(&places, &band.response(rate, &places));
        let differences = levels
            .into_iter()
            .map(|(hertz, level)| (hertz, level - model.level(hertz)));
        differences.collect()
    })
    .collect()
}

/// The kinds that are searched together, with the name of their line.
pub(crate) const FAMILIES: [(&str, &[Kind]); 4] = [
    ("Bells", &[Kind::Bell]),
    ("Shelves", &[Kind::LowShelf, Kind::HighShelf]),
    ("Low cuts", &[Kind::LowCut12, Kind::LowCut24]),
    ("High cuts", &[Kind::HighCut12, Kind::HighCut24]),
];

/// How far a band is from its model where it is furthest away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Miss {
    pub(crate) rate: u32,
    pub(crate) band: Band,
    /// Up to 20 kHz, where the model lets more than -24 dB through.
    pub(crate) difference: f64,
    pub(crate) at: f64,
    /// By how much it goes beyond the highest point of the model, up to Nyquist.
    pub(crate) beyond: f64,
}

const SEARCHED_QS: [f64; 11] = [0.1, 0.2, 0.3, 0.5, 0.707, 1.0, 1.4, 2.0, 3.0, 5.0, 10.0];

/// Compares all kinds of bands with their models, at one rate.
///
/// It takes frequencies from 1 kHz on in steps of a sixth of an octave, as there is nothing to see
/// further down, all gains in steps of 6 dB, and looks at 24 places in each octave. Bands narrower
/// than promised take long, and count only at the hardest rate.
fn search(rate: u32) -> Vec<Miss> {
    let bands = logarithmic(1_000.0, 40_000.0, 33);
    let nyquist = 0.5 * f64::from(rate);
    let mut places = logarithmic(250.0, 20_000.0, 152);
    let heard = places.len();
    places.extend([20_500.0, 21_000.0, 21_500.0]);
    places.extend(logarithmic(22_000.0, nyquist, 33));
    let mut misses = Vec::new();
    for &kind in FAMILIES.iter().flat_map(|(_, kinds)| *kinds) {
        let gains: &[f64] = if has_gain(kind) {
            &[-18.0, -12.0, -6.0, 6.0, 12.0, 18.0]
        } else {
            &[0.0]
        };
        for &hertz in &bands {
            for &gain in gains {
                for q in SEARCHED_QS {
                    let band = Band::new(kind, hertz, gain, q);
                    if rate == RATES[0] || is_promised(&band) {
                        misses.push(miss(band, rate, &places, heard));
                    }
                }
            }
        }
    }
    misses
}

/// Compares one band with its model at some places, of which so many count for the difference.
fn miss(band: Band, rate: u32, places: &[f64], heard: usize) -> Miss {
    let model = band.model();
    let found = levels(places, &band.response(rate, places));
    let models: Vec<_> = places.iter().map(|hertz| model.level(*hertz)).collect();
    let (at, difference) = found[..heard]
        .iter()
        .zip(&models)
        .filter(|(_, model)| **model > -24.0)
        .map(|((hertz, level), model)| (*hertz, (level - model).abs()))
        .fold(
            (0.0, 0.0),
            |most, one| if one.1 > most.1 { one } else { most },
        );
    // The model may have its highest point between two places.
    let near = logarithmic(0.5 * band.hertz, 2.0 * band.hertz, 201);
    let model = highest(
        near.into_iter()
            .map(|hertz| model.level(hertz))
            .chain(models),
    );
    let beyond = highest(found.into_iter().map(|(_, level)| level)) - model;
    Miss {
        rate,
        band,
        difference,
        at,
        beyond,
    }
}

/// What the search finds at each of the [`RATES`].
pub(crate) fn searched() -> &'static [Vec<Miss>; RATES.len()] {
    static FOUND: OnceLock<[Vec<Miss>; RATES.len()]> = OnceLock::new();
    FOUND.get_or_init(|| RATES.map(search))
}

/// The worst of each family, by something that a band has.
fn worst_by(value: impl Fn(&Band) -> f64, is_searched: impl Fn(&Band) -> bool) -> Vec<Curve> {
    let families = FAMILIES.iter().enumerate();
    families
        .map(|(place, (name, kinds))| {
            let mut points: Vec<(f64, f64)> = Vec::new();
            // Where Nyquist lies closest to what is heard.
            let misses = searched()[0]
                .iter()
                .filter(|miss| kinds.contains(&miss.band.kind) && is_searched(&miss.band));
            for miss in misses {
                let x = value(&miss.band);
                match points
                    .iter_mut()
                    .find(|point| point.0.to_bits() == x.to_bits())
                {
                    Some(point) => point.1 = math::max(point.1, miss.difference),
                    None => points.push((x, miss.difference)),
                }
            }
            Curve::new(*name, Ink::Kind(place), points)
        })
        .collect()
}

/// The widths for which the equalizer promises its curves.
pub(crate) fn is_promised(band: &Band) -> bool {
    (0.3..=2.0).contains(&band.q)
}

pub(crate) fn worst_by_frequency(_: &Settings<'_>) -> Vec<Curve> {
    worst_by(|band| band.hertz, is_promised)
}

pub(crate) fn worst_by_q(_: &Settings<'_>) -> Vec<Curve> {
    worst_by(|band| band.q, |_| true)
}

pub(crate) fn gains(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let hertz = settings.number("frequency");
    let places = places(rate, hertz);
    let kind = kind(settings.choice("kind"));
    let band = |gain| Band::new(kind, hertz, gain, settings.number("q"));
    let sides = [3_i8, 2, 1, 0, -1, -2, -3];
    let gain = |side: i8| 6.0 * f64::from(side);
    let models = sides
        .iter()
        .map(|side| band(gain(*side)).model())
        .map(|model| Curve::model(places.iter().map(|hertz| (*hertz, model.level(*hertz)))));
    let measured = sides.iter().map(|side| {
        let gain = gain(*side);
        let levels = levels(&places, &band(gain).response(rate, &places));
        let name = if gain > 0.0 {
            format!("+{gain} dB")
        } else {
            format!("{gain} dB").replace('-', "−")
        };
        Curve::new(name, Ink::Side(*side), levels)
    });
    measured.chain(models).collect()
}

const WIDTHS: [f64; 5] = [0.3, 0.707, 1.4, 3.0, 10.0];

fn width(q: f64) -> String {
    // Without digits that say nothing: 0.7, but 3.
    format!("Q {}", (10.0 * q).round() / 10.0)
}

pub(crate) fn widths(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let hertz = settings.number("frequency");
    let places = places(rate, hertz);
    let kind = kind(settings.choice("kind"));
    let bands = WIDTHS.map(|q| Band::new(kind, hertz, settings.number("gain"), q));
    let models = bands.iter().map(|band| {
        let model = band.model();
        Curve::model(places.iter().map(|hertz| (*hertz, model.level(*hertz))))
    });
    let measured = bands.iter().enumerate().map(|(rank, band)| {
        let levels = levels(&places, &band.response(rate, &places));
        Curve::new(width(band.q), Ink::Rank(rank, WIDTHS.len()), levels)
    });
    measured.chain(models).collect()
}

pub(crate) fn cuts(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let kinds = if settings.choice("side") == "low cut" {
        [Kind::LowCut12, Kind::LowCut24]
    } else {
        [Kind::HighCut12, Kind::HighCut24]
    };
    let hertz = settings.number("frequency");
    let places = places(rate, hertz);
    let bands = kinds.map(|kind| Band::new(kind, hertz, 0.0, settings.number("q")));
    let names = ["12 dB for each octave", "24 dB for each octave"];
    let measured = bands
        .iter()
        .zip(names)
        .enumerate()
        .map(|(place, (band, name))| {
            let levels = levels(&places, &band.response(rate, &places));
            Curve::new(name, Ink::Kind(place), levels)
        });
    let models = bands.iter().map(|band| {
        let model = band.model();
        Curve::model(places.iter().map(|hertz| (*hertz, model.level(*hertz))))
    });
    measured.chain(models).collect()
}

/// Angles in degrees that go on where a full turn ends.
fn unwrapped(angles: impl IntoIterator<Item = f64>, begin: f64) -> Vec<f64> {
    let mut last = begin;
    let angles = angles.into_iter().map(|cycles| {
        let degrees = 360.0 * cycles;
        let turns = (last - degrees) / 360.0;
        last = degrees + 360.0 * (turns + 0.5).floor();
        last
    });
    angles.collect()
}

pub(crate) fn phase(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    let analog = band.model();
    let angles = |waves: &[Complex]| {
        let begin = 360.0 * analog.response(20.0).cycles();
        unwrapped(waves.iter().map(|wave| wave.cycles()), begin)
    };
    let all = places(192_000, band.hertz);
    let waves: Vec<_> = all.iter().map(|hertz| analog.response(*hertz)).collect();
    let model = Curve::model(all.iter().copied().zip(angles(&waves)));
    let measured = at_each_rate(|rate| {
        let places = places(rate, band.hertz);
        let angles = angles(&band.response(rate, &places));
        // At Nyquist itself a wave has no phase.
        let below = places.len() - 1;
        places.into_iter().zip(angles).take(below).collect()
    });
    std::iter::once(model).chain(measured).collect()
}

/// How late a graph gives the envelope of a tone, in milliseconds.
pub(crate) fn delays(rig: &Rig<f64>, rate: u32, places: &[f64]) -> Vec<(f64, f64)> {
    let turns: Vec<_> = places.iter().map(|hertz| hertz / f64::from(rate)).collect();
    let parts = transform_at(&rig.impulse_response(), &turns);
    let delays = parts.into_iter().map(|[whole, delayed]| {
        let samples = (delayed / whole).real;
        1_000.0 * samples / f64::from(rate)
    });
    places.iter().copied().zip(delays).collect()
}

pub(crate) fn group_delay(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    let model = model(band, |model, hertz| 1_000.0 * model.group_delay(hertz));
    let measured = at_each_rate(|rate| {
        let mut places = places(rate, band.hertz);
        // Where nothing comes through, nothing is late.
        places.pop();
        delays(&band.alone(rate, Layout::mono()), rate, &places)
    });
    std::iter::once(model).chain(measured).collect()
}

/// The time of a sample in milliseconds.
fn ms(sample: usize, rate: u32) -> f64 {
    1_000.0 * number(sample) / f64::from(rate)
}

pub(crate) fn impulse(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let band = |q| {
        Band::new(
            kind(settings.choice("kind")),
            settings.number("frequency"),
            settings.number("gain"),
            q,
        )
    };
    let widths = [0.707, 3.0, 10.0];
    let curves = widths.into_iter().enumerate().map(|(rank, q)| {
        let mut sound = vec![0.0; samples(10.0, rate)];
        sound[0] = 1.0;
        let heard = band(q).alone(rate, Layout::mono()).play(&[sound]).remove(0);
        let before = [(-0.5, 0.0), (-ms(1, rate), 0.0)];
        let points = heard.into_iter().enumerate();
        let points = points.map(|(place, value)| (ms(place, rate), value));
        Curve::new(
            width(q),
            Ink::Rank(rank, widths.len()),
            before.into_iter().chain(points),
        )
    });
    curves.collect()
}

pub(crate) fn step(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    // Some cycles of the band, whatever its frequency is.
    let length = math::min(6_000.0 / band.hertz, 100.0);
    let analog = band.model();
    let places = (0..=600).map(|place| length * number(place) / 600.0);
    let model = Curve::model(places.map(|ms| (ms, analog.step_response(0.001 * ms))));
    let measured = at_each_rate(|rate| {
        let sound = vec![1.0; samples(length, rate).max(2)];
        let heard = band.alone(rate, Layout::mono()).play(&[sound]).remove(0);
        // The first sample is already up, so the step itself lies half a sample before it.
        let points = heard.into_iter().enumerate();
        points
            .map(|(place, value)| (ms(place, rate) + 0.5 * ms(1, rate), value))
            .collect()
    });
    std::iter::once(model).chain(measured).collect()
}

/// By how much a band reacts to a level, by the formula in its documentation.
pub(crate) fn wanted_reaction(level: f64, threshold: f64, ratio: f64, range: f64) -> f64 {
    let over = level - threshold;
    let half = 0.5 * KNEE;
    let excess = if over <= -half {
        0.0
    } else if over < half {
        (over + half) * (over + half) / (2.0 * KNEE)
    } else {
        over
    };
    math::clamp((1.0 / ratio - 1.0) * excess, -range, range)
}

pub(crate) fn static_curve(settings: &Settings<'_>) -> Vec<Curve> {
    let (threshold, range) = (settings.number("threshold"), settings.number("range"));
    let ratios = [0.5, 1.5, 2.0, 4.0, 20.0];
    let inputs: Vec<_> = (0..=30).map(|step| 2.0 * f64::from(step) - 60.0).collect();
    let models = ratios.iter().map(|ratio| {
        let points = inputs.iter().map(|level| {
            let reaction = wanted_reaction(*level, threshold, *ratio, range);
            (*level, level + reaction)
        });
        let points: Vec<_> = points.collect();
        Curve::new("Formula", Ink::Model, points)
    });
    let measured = ratios.iter().enumerate().map(|(rank, ratio)| {
        let points = static_levels(48_000, &inputs, threshold, *ratio, range);
        let points = inputs.iter().copied().zip(points);
        Curve::new(
            format!("Ratio {ratio}"),
            Ink::Rank(rank, ratios.len()),
            points,
        )
    });
    measured.chain(models).collect()
}

/// The level of a tone of 1 kHz in a bell at the same frequency, once its reaction has settled.
pub(crate) fn static_levels(
    rate: u32,
    inputs: &[f64],
    threshold: f64,
    ratio: f64,
    range: f64,
) -> Vec<f64> {
    let (length, last) = (samples(200.0, rate), samples(20.0, rate));
    let tone = sine(1_000.0, rate, length * inputs.len());
    let sound: Vec<_> = tone
        .chunks(length)
        .zip(inputs)
        .flat_map(|(tone, level)| scaled(tone, math::db_to_gain(*level)))
        .collect();
    let reaction = Reaction {
        threshold,
        ratio,
        attack: 1.0,
        release: 10.0,
    };
    let rig = Band::new(Kind::Bell, 1_000.0, 0.0, 1.0).alone(rate, Layout::mono());
    let rig = reaction
        .put(rig)
        .with(equalizer::RANGE.at(0), Decibels(range));
    let heard = rig.play(&[sound]).remove(0);
    let levels = heard.chunks(length).map(|part| {
        let end = &part[length - last..];
        let power = end.iter().map(|sample| sample * sample).sum::<f64>() / number(last);
        db_of_power(2.0 * power)
    });
    levels.collect()
}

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

/// The gain of a band at every sample, for a tone at one frequency, while another tone at the side
/// is loud from one sample to another.
///
/// The band hears only the side, so for the sound itself it is a filter that moves and stays linear.
/// Two tones a quarter of a cycle apart, in two channels, are then one complex tone, and the
/// quotient of what comes out and what went in is the gain at that moment. No window blurs it.
pub(crate) fn gain_over_time(
    band: Band,
    reaction: Reaction,
    rate: u32,
    tone: f64,
    side: &[f64],
) -> Vec<f64> {
    let rig = reaction.put(band.alone(rate, Layout::stereo()));
    let rig = rig.with(equalizer::EXTERNAL.at(0), true);
    let waves = pair(tone, rate, side.len());
    let side = [side.to_vec(), vec![0.0; side.len()]];
    let heard = rig.play_moving(&[&waves, &side], |_, _| {});
    let (heard_left, heard_right) = (&heard[0], &heard[1]);
    let levels = heard_left.iter().zip(heard_right);
    let levels = levels.map(|(left, right)| Complex::new(*left, *right).level());
    levels.collect()
}

/// A tone at half of full scale that begins and ends at some time, in milliseconds.
pub(crate) fn burst(hertz: f64, rate: u32, [begin, end, all]: [f64; 3]) -> Vec<f64> {
    let mut sound = vec![0.0; samples(begin, rate)];
    let tone = sine(hertz, rate, samples(end - begin, rate));
    sound.extend(scaled(&tone, 0.5));
    sound.resize(samples(all, rate), 0.0);
    sound
}

/// The place of a line for each step of the control signal.
fn thinned(levels: Vec<f64>, rate: u32, every: usize, begin: f64) -> Vec<(f64, f64)> {
    let levels = levels.into_iter().enumerate().step_by(every);
    levels
        .map(|(place, level)| (ms(place, rate) - begin, level))
        .collect()
}

pub(crate) const REACTING: [f64; 4] = [50.0, 200.0, 1_000.0, 8_000.0];

pub(crate) fn reaction(settings: &Settings<'_>) -> Vec<Curve> {
    const RATE: u32 = 48_000;
    const BEGIN: f64 = 200.0;
    const END: f64 = 300.0;
    let reaction = Reaction {
        threshold: -24.0,
        ratio: settings.number("ratio"),
        attack: settings.number("attack"),
        release: settings.number("release"),
    };
    let measured = REACTING.iter().enumerate().map(|(rank, hertz)| {
        let band = Band::new(Kind::Bell, *hertz, 0.0, 1.0);
        let side = burst(*hertz, RATE, [BEGIN, BEGIN + END, BEGIN + 800.0]);
        let levels = gain_over_time(band, reaction, RATE, *hertz, &side);
        let mut points = thinned(levels, RATE, 16, BEGIN);
        points.retain(|(ms, _)| *ms >= -20.0);
        let name = if *hertz < 1_000.0 {
            format!("Band at {hertz} Hz")
        } else {
            format!("Band at {} kHz", hertz / 1_000.0)
        };
        Curve::new(name, Ink::Rank(rank, REACTING.len()), points)
    });
    let end = wanted_reaction(db(0.5), reaction.threshold, reaction.ratio, 36.0);
    let model = (-20..=800).map(|ms| {
        let ms = f64::from(ms);
        let risen = |ms: f64| 1.0 - math::exp(-math::max(ms, 0.0) / reaction.attack);
        let left = math::exp(-math::max(ms - END, 0.0) / reaction.release);
        (ms, end * risen(ms) * left)
    });
    let model = Curve::new("Attack and release alone", Ink::Model, model);
    measured.chain([model]).collect()
}

pub(crate) fn reaction_by_frequency(settings: &Settings<'_>) -> Vec<Curve> {
    const RATE: u32 = 48_000;
    const BEGIN: f64 = 60.0;
    const TIMES: [f64; 6] = [0.0, 5.0, 10.0, 20.0, 50.0, 200.0];
    let kind = kind(settings.choice("kind"));
    let band = Band::new(kind, 1_000.0, settings.number("gain"), settings.number("q"));
    let reaction = Reaction {
        threshold: -24.0,
        ratio: settings.number("ratio"),
        attack: settings.number("attack"),
        release: 150.0,
    };
    // Where the band listens.
    let loud = match kind {
        Kind::LowShelf => 250.0,
        Kind::HighShelf => 4_000.0,
        _ => 1_000.0,
    };
    let side = burst(loud, RATE, [BEGIN, BEGIN + 210.0, BEGIN + 210.0]);
    let places = logarithmic(50.0, 20_000.0, 73);
    let levels: Vec<_> = places
        .iter()
        .map(|hertz| gain_over_time(band, reaction, RATE, *hertz, &side))
        .collect();
    let curves = TIMES.iter().enumerate().map(|(rank, time)| {
        let place = samples(BEGIN + time, RATE);
        let points = places.iter().zip(&levels);
        let points = points.map(|(hertz, levels)| (*hertz, levels[place]));
        let name = if *time == 0.0 {
            "Before".to_owned()
        } else {
            format!("After {time} ms")
        };
        Curve::new(name, Ink::Rank(rank, TIMES.len()), points)
    });
    curves.collect()
}

/// Samples of a transform that shows the finest things.
const LONG: usize = 1 << 16;
pub(crate) const SLOW: usize = 1;
pub(crate) const FAST: usize = 7;

/// How often a band swings in a second, if it does so many times within the transform.
pub(crate) fn swings(times: usize, rate: u32) -> f64 {
    number(times) * f64::from(rate) / number(LONG)
}

/// The spectrum of a tone at full scale while the frequency of a bell swings around it, against the
/// tone itself.
///
/// The tone and the swing both have whole cycles in the transform. So all that comes out repeats,
/// and no window is needed that would hide something beside the tone.
pub(crate) fn swinging(band: Band, rate: u32, tone: f64, octaves: f64, times: usize) -> Vec<f64> {
    let tone = whole_cycles(tone, rate, LONG);
    let sound = sine(tone, rate, 2 * LONG);
    let rig: Rig<f64> = band.alone(rate, Layout::mono());
    let step = rig.step();
    let heard = rig.play_moving(&[&[sound]], |number_of_step, hand| {
        // The value of a step holds at its end.
        let place = (number_of_step + 1) * step * times % LONG;
        let turn = TAU * number(place) / number(LONG);
        let moved = 0.5 * octaves * math::sin(turn);
        let hertz = Hertz(band.hertz * math::exp2(moved));
        hand.turn(equalizer::FREQUENCY.at(0), hertz);
    });
    let spectrum = spectrum(&heard[0][LONG..]);
    let highest = highest(spectrum.iter().copied());
    spectrum.into_iter().map(|level| level / highest).collect()
}

pub(crate) fn swing(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let tone = settings.number("tone");
    let band = Band::new(
        Kind::Bell,
        1.2 * tone,
        settings.number("gain"),
        settings.number("q"),
    );
    let speeds = [0].into_iter().chain(super::SWINGS);
    let curves = speeds.enumerate().map(|(rank, times)| {
        let octaves = settings.number("octaves");
        let spectrum = swinging(band, rate, tone, octaves, times);
        let name = if times == 0 {
            "Bell at rest".to_owned()
        } else {
            format!("{:.1} swings in a second", swings(times, rate))
        };
        // The slowest is drawn last, over the others.
        Curve::new(
            name,
            Ink::Rank(rank, 3),
            outline(&spectrum, rate, 20.0, 700),
        )
    });
    let mut curves: Vec<_> = curves.collect();
    curves.reverse();
    curves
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

/// A change of one value during playback.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Leap {
    pub(crate) name: &'static str,
    pub(crate) band: Band,
    to: To,
}

#[derive(Debug, Clone, Copy)]
enum To {
    Band(Band),
    Off,
}

pub(crate) const LEAPS: [Leap; 5] = [
    Leap {
        name: "Frequency, 100 Hz to 1 kHz",
        band: Band::new(Kind::Bell, 100.0, 18.0, 0.7),
        to: To::Band(Band::new(Kind::Bell, 1_000.0, 18.0, 0.7)),
    },
    Leap {
        name: "Q, 0.1 to 10",
        band: Band::new(Kind::Bell, 331.0, 18.0, 0.1),
        to: To::Band(Band::new(Kind::Bell, 331.0, 18.0, 10.0)),
    },
    Leap {
        name: "Kind, bell to high cut",
        band: Band::new(Kind::Bell, 331.0, 18.0, 0.7),
        to: To::Band(Band::new(Kind::HighCut24, 331.0, 18.0, 0.7)),
    },
    Leap {
        name: "Switched off",
        band: Band::new(Kind::Bell, 331.0, 18.0, 0.7),
        to: To::Off,
    },
    Leap {
        name: "Gain of a low shelf, 0 to 18 dB",
        band: Band::new(Kind::LowShelf, 1_000.0, 0.0, 0.7),
        to: To::Band(Band::new(Kind::LowShelf, 1_000.0, 18.0, 0.7)),
    },
];

/// The pad above 4 kHz, with a leap at a control step and so many of them after it.
pub(crate) fn leaping(leap: Leap, rate: u32, before: usize, after: usize) -> Vec<f64> {
    highs_while_moving(leap.band, rate, before + after, |step, hand| {
        if step == before {
            match leap.to {
                To::Off => hand.turn(equalizer::ON.at(0), false),
                To::Band(band) => {
                    hand.turn(equalizer::KIND.at(0), band.kind);
                    hand.turn(equalizer::FREQUENCY.at(0), Hertz(band.hertz));
                    hand.turn(equalizer::GAIN.at(0), Decibels(band.gain));
                    hand.turn(equalizer::Q.at(0), Plain(band.q));
                }
            }
        }
    })
}

/// What is left when the gain of the shelf goes the same way in a straight line, in milliseconds.
pub(crate) fn easing(rate: u32, before: usize, length: f64) -> Vec<f64> {
    let [.., shelf] = LEAPS;
    let To::Band(end) = shelf.to else {
        unreachable!("the shelf changes its gain")
    };
    let steps = length / ms(shelf.band.alone::<f64>(rate, Layout::mono()).step(), rate);
    let after = whole(steps) + 100;
    highs_while_moving(shelf.band, rate, before + after, |step, hand| {
        if step >= before {
            let way = (number(step - before + 1) / steps).min(1.0);
            let gain = shelf.band.gain + way * (end.gain - shelf.band.gain);
            hand.turn(equalizer::GAIN.at(0), Decibels(gain));
        }
    })
}

fn highs_while_moving(
    band: Band,
    rate: u32,
    steps: usize,
    turn: impl FnMut(usize, &mut Hand<'_, f64>),
) -> Vec<f64> {
    let rig: Rig<f64> = band.alone(rate, Layout::mono());
    // Where the sound breaks off, it has highs of its own.
    let end = steps * rig.step();
    let sound = pad(rate, end + samples(20.0, rate));
    let heard = rig.play_moving(&[&[sound]], turn);
    let mut highs = highs(&heard[0], rate);
    highs.truncate(end);
    highs
}

pub(crate) fn leap(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let curves = LEAPS.into_iter().enumerate().map(|(place, leap)| {
        let step = leap.band.alone::<f64>(rate, Layout::mono()).step();
        let (before, after) = (samples(100.0, rate) / step, samples(80.0, rate) / step);
        let heard = leaping(leap, rate, before, after);
        // The highest peak in each half of a millisecond.
        let part = samples(0.5, rate);
        let begin = ms(before * step, rate);
        let points = heard.chunks(part).enumerate().map(|(index, part_of)| {
            let peak = highest(part_of.iter().map(|sample| sample.abs()));
            (ms(index * part, rate) - begin, db(peak))
        });
        let points = points.filter(|(ms, _)| *ms >= -10.0);
        Curve::new(leap.name, Ink::Kind(place), points)
    });
    curves.collect()
}

/// The strongest tone beside one at half of full scale, against that one, in decibels. It is heard
/// once so many milliseconds are over.
pub(crate) fn strongest_other<S: Sample>(rig: &Rig<S>, rate: u32, tone: f64, settled: f64) -> f64 {
    const LENGTH: usize = 1 << 14;
    let tone = whole_cycles(tone, rate, LENGTH);
    let lead = samples(settled, rate);
    let sound = sine(tone, rate, lead + LENGTH).into_iter();
    let sound: Vec<_> = sound.map(|sample| S::from_f64(0.5 * sample)).collect();
    let heard = rig.play(&[sound]).remove(0).split_off(lead);
    let spectrum = spectrum(&heard.into_iter().map(Into::into).collect::<Vec<_>>());
    let played = whole(tone / f64::from(rate) * number(LENGTH));
    let others = spectrum.iter().enumerate();
    let others = others.filter(|(bin, _)| *bin > 0 && *bin != played);
    let other = highest(others.map(|(_, level)| *level));
    db(other / spectrum[played])
}

pub(crate) const ATTACKS: [f64; 3] = [1.0, 10.0, 50.0];

/// A bell of 6 dB at some frequency.
pub(crate) const fn plain_bell(hertz: f64) -> Band {
    Band::new(Kind::Bell, hertz, 6.0, 1.0)
}

pub(crate) fn distortion(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let tones = logarithmic(20.0, 20_000.0, 31);
    let line = |measure: &dyn Fn(f64) -> f64| -> Vec<(f64, f64)> {
        tones.iter().map(|tone| (*tone, measure(*tone))).collect()
    };
    let reacting = ATTACKS.iter().enumerate().map(|(rank, attack)| {
        let reaction = Reaction {
            threshold: -24.0,
            ratio: settings.number("ratio"),
            attack: *attack,
            release: settings.number("release"),
        };
        let points = line(&|tone| {
            let rig: Rig<f64> = reaction.put(plain_bell(tone).alone(rate, Layout::mono()));
            strongest_other(&rig, rate, tone, reaction.settled())
        });
        let name = format!("Reacting, attack {attack} ms");
        Curve::new(name, Ink::Rank(rank, ATTACKS.len()), points)
    });
    let reacting: Vec<_> = reacting.collect();
    let single = line(&|tone| {
        let rig: Rig<f32> = plain_bell(tone).alone(rate, Layout::mono());
        strongest_other(&rig, rate, tone, 700.0)
    });
    let double = line(&|tone| {
        let rig: Rig<f64> = plain_bell(tone).alone(rate, Layout::mono());
        strongest_other(&rig, rate, tone, 700.0)
    });
    let still = [
        Curve::new("At rest, f32", Ink::Kind(1), single),
        Curve::new("At rest, f64", Ink::Kind(2), double),
    ];
    reacting.into_iter().chain(still).collect()
}

/// The levels of two tones and what comes beside them, for each whole number of cycles.
pub(crate) fn beating(rig: &Rig<f64>, rate: u32, distance: f64, settled: f64) -> Vec<f64> {
    let first = whole_cycles(1_000.0, rate, LONG);
    // With an even distance both have an odd number of cycles.
    let bin = f64::from(rate) / number(LONG);
    let second = first + 2.0 * bin * number(whole(0.5 * distance / bin).max(1));
    let lead = samples(settled, rate);
    let tones = [first, second].map(|tone| sine(tone, rate, lead + LONG));
    let [first, second] = &tones;
    let sound = first.iter().zip(second);
    let sound = sound
        .map(|(first, second)| 0.25 * (first + second))
        .collect();
    spectrum(&rig.play(&[sound])[0][lead..])
}

pub(crate) fn two_tones(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let width = f64::from(rate) / number(LONG);
    let line = |rig: &Rig<f64>, settled: f64| -> Vec<(f64, f64)> {
        let spectrum = beating(rig, rate, settings.number("distance"), settled);
        let levels = spectrum.into_iter().enumerate();
        let levels = levels.map(|(bin, level)| (width * number(bin), db(level)));
        levels
            .filter(|(hertz, _)| (500.0..1_600.0).contains(hertz))
            .collect()
    };
    let band = plain_bell(1_000.0);
    let reacting = ATTACKS.iter().enumerate().map(|(rank, attack)| {
        let reaction = Reaction {
            threshold: -24.0,
            ratio: settings.number("ratio"),
            attack: *attack,
            release: settings.number("release"),
        };
        let rig = reaction.put(band.alone(rate, Layout::mono()));
        let name = format!("Reacting, attack {attack} ms");
        Curve::new(
            name,
            Ink::Rank(rank, ATTACKS.len()),
            line(&rig, reaction.settled()),
        )
    });
    let still = Curve::new(
        "At rest",
        Ink::Kind(2),
        line(&band.alone(rate, Layout::mono()), 700.0),
    );
    reacting.chain([still]).collect()
}

/// White noise with a peak of -12 dB, in numbers that `f32` has.
#[expect(clippy::cast_possible_truncation, reason = "it is what this is for")]
fn quiet_noise(samples: usize) -> Vec<f32> {
    noise(7, samples)
        .into_iter()
        .map(|sample| (0.25 * sample) as f32)
        .collect()
}

/// So many bands. Every second one lies half an octave higher and lowers what the one before
/// raised, so that the sound stays about as loud as with one of them.
fn repeated<S: Sample>(band: Band, bands: u32, rate: u32) -> Rig<S> {
    let lower = Band {
        hertz: band.hertz * std::f64::consts::SQRT_2,
        gain: -band.gain,
        ..band
    };
    (0..bands).fold(empty(rate, Layout::mono(), bands), |rig, place| {
        [band, lower][usize::from(place % 2 == 1)].put(rig, place)
    })
}

/// What the numbers of a computer add to a sound in so many bands, for `f32`, for a single rounding
/// to it, and for `f64`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the rounding that is compared"
)]
pub(crate) fn roundings(band: Band, bands: u32, rate: u32) -> [Vec<f64>; 3] {
    let lead = samples(1_000.0, rate).min(LONG);
    let sound = quiet_noise(lead + LONG);
    let double = |factor: f64| -> Vec<f64> {
        let sound = sound.iter().map(|sample| factor * f64::from(*sample));
        let rig = repeated(band, bands, rate);
        let heard = rig.play(&[sound.collect()]).remove(0).split_off(lead);
        scaled(&heard, 1.0 / factor)
    };
    let exact = double(1.0);
    let single = repeated::<f32>(band, bands, rate);
    let single = single.play(std::slice::from_ref(&sound)).remove(0);
    let single = single[lead..].iter().zip(&exact);
    let single = single.map(|(one, exact)| f64::from(*one) - exact);
    let once = exact.iter().map(|exact| f64::from(*exact as f32) - exact);
    // The same sound at three quarters of its level is exact too, and is rounded elsewhere.
    let other = double(0.75);
    let twice = other.iter().zip(&exact).map(|(other, exact)| other - exact);
    [single.collect(), once.collect(), twice.collect()]
}

/// The levels of a noise in thirds of an octave, against a sine at full scale.
fn thirds(sound: &[f64], rate: u32) -> Vec<(f64, f64)> {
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

pub(crate) fn noise_floor(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let names = [
        ("Equalizer in f32", Ink::Kind(0)),
        ("Rounded to f32 once", Ink::Model),
        ("Equalizer in f64", Ink::Kind(1)),
    ];
    let band = Band::new(
        Kind::Bell,
        settings.number("frequency"),
        settings.number("gain"),
        settings.number("q"),
    );
    let bands = settings.choice("bands").parse().expect("a number");
    let sounds = roundings(band, bands, rate);
    let lines = names.into_iter().zip(sounds);
    lines
        .map(|((name, ink), sound)| Curve::new(name, ink, thirds(&sound, rate)))
        .collect()
}

pub(crate) const COUNTS: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// What a number of bands does while its time is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Rests,
    Reacts,
    Moves,
}

/// The time that a graph takes for a second of noise, in percent of that second.
fn share(rate: u32, layout: &Layout, bands: u32, work: Work) -> f64 {
    const TIMES: usize = 15;
    let channels = layout.channels().len();
    let samples = samples(200.0, rate);
    let sound = quiet_noise(channels * samples);
    let sound: Vec<_> = sound.chunks(samples).map(<[f32]>::to_vec).collect();
    let rig = Rig::new::<Equalizer>(rate, layout.clone(), &[IN], OUT);
    let rig = (0..bands).fold(rig.set(equalizer::BANDS, bands), |rig, place| {
        let rig = plain_bell(200.0 * f64::from(place + 1)).put(rig, place);
        let ratio = if work == Work::Reacts { 4.0 } else { 1.0 };
        rig.with(equalizer::RATIO.at(place), Plain(ratio))
            .with(equalizer::THRESHOLD.at(place), Decibels(-60.0))
    });
    let one = || {
        let mut begin = None;
        rig.play_moving(&[&sound], |step, hand| {
            begin.get_or_insert_with(Instant::now);
            if work == Work::Moves {
                for place in 0..bands {
                    let hertz = 200.0 * f64::from(place + 1) * (1.0 + 0.1 * number(step % 2));
                    hand.turn(equalizer::FREQUENCY.at(place), Hertz(hertz));
                }
            }
        });
        begin.expect("it ran").elapsed().as_secs_f64()
    };
    // Whatever else a computer does only ever adds to the time.
    let seconds = (0..TIMES).map(|_| one()).fold(f64::INFINITY, math::min);
    100.0 * seconds * f64::from(rate) / number(samples)
}

pub(crate) fn cost(_: &Settings<'_>) -> Vec<Curve> {
    static FOUND: OnceLock<Vec<Curve>> = OnceLock::new();
    let measure = || {
        let (stereo, large) = (Layout::stereo(), Layout::surround_7_1_4());
        let lines = [
            ("Stereo, at rest", 48_000, &stereo, Work::Rests),
            ("Stereo, reacting", 48_000, &stereo, Work::Reacts),
            ("Stereo, moving", 48_000, &stereo, Work::Moves),
            ("Stereo, at rest, 192 kHz", 192_000, &stereo, Work::Rests),
            ("7.1.4, at rest", 48_000, &large, Work::Rests),
        ];
        let lines = lines.into_iter().enumerate();
        let lines = lines.map(|(place, (name, rate, layout, work))| {
            let points = COUNTS.map(|bands| (f64::from(bands), share(rate, layout, bands, work)));
            Curve::new(name, Ink::Kind(place), points)
        });
        lines.collect()
    };
    FOUND.get_or_init(measure).clone()
}

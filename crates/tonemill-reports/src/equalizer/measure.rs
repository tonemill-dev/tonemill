//! One function for each graph, and what they share.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::OnceLock;

use tonemill_core::math;
use tonemill_nodes::equalizer::{self, Equalizer, IN, Kind, OUT, SIDECHAIN};

use crate::analog::Analog;
use crate::measure::{
    self, Filtered, RATES, SHORT, at_each_rate, burst, delays, levels, places, play_tones, rate,
    roundings, share, thirds, ticks,
};
use crate::poles::Section;
use crate::report::{Curve, Ink, Place, Settings};
use crate::rig::{Choice, Decibels, Hertz, Layout, Plain, Rig, Sample, Seconds};
use crate::signal::{
    Complex, db, db_of_power, highest, logarithmic, ms, number, outline, samples, scaled, sine,
    spectrum, transform_at, whole, whole_cycles,
};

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
        measure::response(&self.alone(rate, Layout::mono()), SHORT, hertz)
    }

    /// What becomes of a step, beside the model.
    pub(crate) fn step(self, rate: u32) -> [Curve; 2] {
        // One cycle, and at 20 kHz some samples of the lowest rate.
        let at_least = math::max(1_000.0 / self.hertz, 0.2);
        let heard = measure::step(&self.alone(rate, Layout::mono()), at_least);
        let (end, _) = heard[heard.len() - 1];
        let model = self.model();
        let model = measure::times(end).map(|time| (time, model.step_response(0.001 * time)));
        [
            Curve::new(MODEL, Ink::Model, model).at(Place::Step),
            Curve::new("Equalizer", Ink::Kind(0), heard).at(Place::Step),
        ]
    }

    /// The bands with a single filter each that follow each other in this one. A steep cut has two of
    /// them, which are those of a Butterworth filter where its `q` is the square root of a half.
    fn stages(self) -> Vec<Self> {
        let kind = match self.kind {
            Kind::LowCut24 => Kind::LowCut12,
            Kind::HighCut24 => Kind::HighCut12,
            _ => return vec![self],
        };
        let more = (self.q / FRAC_1_SQRT_2).sqrt();
        let stages = [TAU / 16.0, 3.0 * TAU / 16.0].map(|angle| Self {
            kind,
            q: more / (2.0 * math::cos(angle)),
            ..self
        });
        stages.to_vec()
    }

    /// The poles and zeros of its filters.
    pub(crate) fn sections(self, rate: u32) -> Vec<Section> {
        let stages = self.stages().into_iter();
        let answers = stages.map(|band| {
            band.alone::<f64>(rate, Layout::mono())
                .impulse_response(SHORT)
        });
        answers.map(|answer| Section::of(&answer)).collect()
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
    /// With a threshold that a tone at half of full scale is far above.
    pub(crate) const fn new(ratio: f64, attack: f64, release: f64) -> Self {
        Self {
            threshold: -24.0,
            ratio,
            attack,
            release,
        }
    }

    /// The time after which nothing moves any more under a steady sound, in milliseconds. Less than
    /// -138 dB of the way is left then, also in the filters with which a band listens.
    pub(crate) fn settled(self, band: Band) -> f64 {
        let ringing = 1_000.0 * band.q / (PI * band.hertz);
        100.0 + 16.0 * (self.attack + self.release + ringing)
    }

    pub(crate) fn put<S: Sample>(self, rig: Rig<S>) -> Rig<S> {
        rig.with(equalizer::THRESHOLD.at(0), Decibels(self.threshold))
            .with(equalizer::RATIO.at(0), Plain(self.ratio))
            .with(equalizer::ATTACK.at(0), Seconds(0.001 * self.attack))
            .with(equalizer::RELEASE.at(0), Seconds(0.001 * self.release))
    }
}

const MODEL: &str = "Analog model";

/// A line of the analog model over all that any rate can show.
fn model(band: Band, value: impl Fn(&Analog, f64) -> f64) -> Curve {
    let model = band.model();
    let places = places(192_000, band.hertz);
    let points = places
        .into_iter()
        .map(|hertz| (hertz, value(&model, hertz)));
    Curve::new(MODEL, Ink::Model, points)
}

/// The same for its levels, at some places.
fn model_at(places: &[f64], model: &Analog) -> Curve {
    let points = places.iter().map(|hertz| (*hertz, model.level(*hertz)));
    Curve::new(MODEL, Ink::Model, points)
}

/// Gain and phase of a band beside its model, with its poles and zeros and what becomes of a step.
pub(crate) fn bode(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let band = Band::of(settings);
    let model = band.model();
    let places = places(rate, band.hertz);
    let lines = [
        Filtered {
            name: MODEL.to_owned(),
            ink: Ink::Model,
            waves: places.iter().map(|hertz| model.response(*hertz)).collect(),
            places: places.clone(),
        },
        Filtered {
            name: "Equalizer".to_owned(),
            ink: Ink::Kind(0),
            waves: band.response(rate, &places),
            places,
        },
    ];
    let mut curves = measure::bode(&lines);
    curves.extend(band.step(rate));
    curves.extend(Section::curves(&band.sections(rate)));
    curves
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
    let together = levels(&places, &measure::response(&rig, SHORT, &places));
    curves.push(Curve::new("All bands", Ink::Kind(0), together));
    curves.push(Curve::new(
        "Sum of the analog models",
        Ink::Model,
        places.iter().map(|hertz| (*hertz, sum(*hertz))),
    ));
    curves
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

const SEARCHED_QS: [f64; 12] = [
    0.1, 0.2, 0.3, 0.5, 0.707, 1.0, 1.4, 2.0, 3.0, 4.0, 5.5, 10.0,
];
/// The widths for which the equalizer promises its curves.
const PROMISED_QS: [f64; 6] = [0.3, 0.5, 0.707, 1.0, 1.4, 2.0];

/// Compares all kinds of bands with their models, at one rate.
///
/// It takes frequencies from 1 kHz on in steps of a sixth of an octave, all gains in steps of 6 dB,
/// and looks at 24 places in each octave. Further down there is little to see, so an octave between
/// the bands is enough. Those and bands narrower than promised count only at the hardest rate.
fn search(rate: u32) -> Vec<Miss> {
    let bands = logarithmic(1_000.0, 40_000.0, 33);
    if rate != RATES[0] {
        return compare(rate, &bands, &GAINS, &PROMISED_QS);
    }
    let low = [20.0, 40.0, 80.0, 160.0, 320.0, 640.0];
    let mut misses = compare(rate, &low, &GAINS, &PROMISED_QS);
    misses.extend(compare(rate, &bands, &GAINS, &SEARCHED_QS));
    misses.extend(narrow(rate));
    misses
}

/// The same for narrow bands close to 20 kHz, in steps of 50 Hz. Their largest differences lie in
/// places that are narrow as well. Shelves are never that narrow.
fn narrow(rate: u32) -> Vec<Miss> {
    let places = up_to_20_khz();
    let bands = (0..=30).map(|step| 19_000.0 + 50.0 * f64::from(step));
    let bands = bands.flat_map(|hertz| {
        let qs = SEARCHED_QS.into_iter().filter(|q| *q > 2.0);
        qs.flat_map(move |q| {
            let bells = GAINS.map(|gain| Band::new(Kind::Bell, hertz, gain, q));
            let cuts = [
                Kind::LowCut12,
                Kind::LowCut24,
                Kind::HighCut12,
                Kind::HighCut24,
            ];
            let cuts = cuts.map(|kind| Band::new(kind, hertz, 0.0, q));
            bells.into_iter().chain(cuts)
        })
    });
    bands
        .map(|band| miss(band, rate, &places, places.len()))
        .collect()
}

/// Places that lie closer together near 20 kHz, where most of the largest differences are.
fn up_to_20_khz() -> Vec<f64> {
    let mut places = logarithmic(250.0, 16_000.0, 100);
    places.extend(logarithmic(16_100.0, 20_000.0, 120));
    places
}

/// The largest difference of the steepest high cut at 52 kHz. It is where the search in the tests of
/// the engine finds the largest ones of all rates.
pub(crate) fn between_the_rates() -> f64 {
    let places = up_to_20_khz();
    let bands = logarithmic(8_500.0, 11_000.0, 14);
    let bands = bands.into_iter().flat_map(|hertz| {
        [1.0, 1.1, 1.2, 1.3, 1.4, 2.0].map(|q| Band::new(Kind::HighCut24, hertz, 0.0, q))
    });
    highest(bands.map(|band| miss(band, 52_000, &places, places.len()).difference))
}

const GAINS: [f64; 6] = [-18.0, -12.0, -6.0, 6.0, 12.0, 18.0];

/// The same for gains beyond 18 dB. A parameter ends there, and only a reaction leads further, up to
/// 36 dB.
pub(crate) fn far_raised() -> Vec<Miss> {
    // The largest differences lie in a narrow place around 20 kHz.
    let mut bands = logarithmic(1_000.0, 18_000.0, 20);
    bands.extend((0..=16).map(|step| 19_000.0 + 125.0 * f64::from(step)));
    bands.extend([25_000.0, 32_000.0, 40_000.0]);
    let places = up_to_20_khz();
    let mut misses = Vec::new();
    for kind in [Kind::Bell, Kind::LowShelf, Kind::HighShelf] {
        for &hertz in &bands {
            for gain in [-36.0, -24.0, 24.0, 36.0] {
                let band = |q| Band::new(kind, hertz, gain, q);
                let found = PROMISED_QS.map(|q| miss(band(q), RATES[0], &places, places.len()));
                misses.extend(found);
            }
        }
    }
    misses
}

/// What a band does with some frequencies while a loud sound at its sidechain moves its gain on to
/// something that the parameter does not reach.
fn response_when_moved(band: Band, rate: u32, hertz: &[f64]) -> Vec<Complex> {
    const LEAD: f64 = 100.0;
    let set = math::clamp(band.gain, GAINS[0], GAINS[GAINS.len() - 1]);
    let ratio = if band.gain > 0.0 { 0.5 } else { 20.0 };
    let reaction = Reaction {
        threshold: -60.0,
        ..Reaction::new(ratio, 1.0, 10.0)
    };
    let still = Band { gain: set, ..band };
    let rig = reaction
        .put(still.alone::<f64>(rate, Layout::mono()))
        .with(equalizer::EXTERNAL.at(0), true)
        .with(equalizer::RANGE.at(0), Decibels((band.gain - set).abs()));
    // By then the reaction stands still, and the answer to a sample is that of a filter.
    let begin = samples(LEAD, rate);
    let side = sine(math::min(band.hertz, 15_000.0), rate, 2 * begin);
    let mut sound = vec![0.0; 2 * begin];
    sound[begin] = 1.0;
    let heard = rig.play_moving(&[&[sound], &[side]], |_, _| {}).remove(0);
    let turns: Vec<_> = hertz.iter().map(|hertz| hertz / f64::from(rate)).collect();
    let parts = transform_at(&heard[begin..], &turns);
    parts.into_iter().map(|[whole, _]| whole).collect()
}

fn compare(rate: u32, bands: &[f64], raised: &[f64], qs: &[f64]) -> Vec<Miss> {
    let nyquist = 0.5 * f64::from(rate);
    let mut places = Vec::new();
    if bands[0] < 1_000.0 {
        places.extend(logarithmic(20.0, 240.0, 87));
    }
    places.extend(logarithmic(250.0, 20_000.0, 152));
    let heard = places.len();
    places.extend([20_500.0, 21_000.0, 21_500.0]);
    places.extend(logarithmic(22_000.0, nyquist, 33));
    let mut misses = Vec::new();
    for &kind in FAMILIES.iter().flat_map(|(_, kinds)| *kinds) {
        let gains = if has_gain(kind) { raised } else { &[0.0] };
        for &hertz in bands {
            for &gain in gains {
                for &q in qs {
                    let band = Band::new(kind, hertz, gain, q);
                    misses.push(miss(band, rate, &places, heard));
                }
            }
        }
    }
    misses
}

/// Compares one band with its model at some places, of which so many count for the difference.
fn miss(band: Band, rate: u32, places: &[f64], heard: usize) -> Miss {
    let model = band.model();
    let found = if band.gain.abs() > GAINS[GAINS.len() - 1] {
        response_when_moved(band, rate, places)
    } else {
        band.response(rate, places)
    };
    let found = levels(places, &found);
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

pub(crate) fn is_promised(band: &Band) -> bool {
    PROMISED_QS.contains(&band.q)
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
        .map(|model| model_at(&places, &model));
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
    let models = bands.iter().map(|band| model_at(&places, &band.model()));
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
    let models = bands.iter().map(|band| model_at(&places, &band.model()));
    measured.chain(models).collect()
}

pub(crate) fn group_delay(settings: &Settings<'_>) -> Vec<Curve> {
    let band = Band::of(settings);
    let model = model(band, |model, hertz| 1_000.0 * model.group_delay(hertz));
    let measured = at_each_rate(|rate| {
        let mut places = places(rate, band.hertz);
        // Where nothing comes through, nothing is late.
        places.pop();
        delays(&band.alone(rate, Layout::mono()), SHORT, &places)
    });
    std::iter::once(model).chain(measured).collect()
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

/// The gain of a band at every sample for a tone, while its sidechain hears something else.
pub(crate) fn gain_over_time(
    band: Band,
    reaction: Reaction,
    rate: u32,
    tone: f64,
    side: &[f64],
) -> Vec<f64> {
    let rig = reaction.put(band.alone(rate, Layout::stereo()));
    measure::gain_over_time(&rig.with(equalizer::EXTERNAL.at(0), true), tone, side)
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
    let number = |name| settings.number(name);
    let reaction = Reaction::new(number("ratio"), number("attack"), number("release"));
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
    let reaction = Reaction::new(settings.number("ratio"), settings.number("attack"), 150.0);
    // Where the band listens.
    let loud = match kind {
        Kind::LowShelf => 250.0,
        Kind::HighShelf => 4_000.0,
        _ => 1_000.0,
    };
    let side = burst(loud, RATE, [BEGIN, BEGIN + 210.0, BEGIN + 210.0]);
    let places = logarithmic(20.0, 20_000.0, 83);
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
    let rig = leap.band.alone(rate, Layout::mono());
    ticks(&rig, before + after, |step, hand| {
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
    let rig = shelf.band.alone(rate, Layout::mono());
    ticks(&rig, before + after, |step, hand| {
        if step >= before {
            let way = math::min(number(step - before + 1) / steps, 1.0);
            let gain = shelf.band.gain + way * (end.gain - shelf.band.gain);
            hand.turn(equalizer::GAIN.at(0), Decibels(gain));
        }
    })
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

/// Pairs of attack and release in milliseconds, from the shortest to slow ones. The third one has the
/// defaults.
pub(crate) const PACES: [[f64; 2]; 4] = [[1.0, 10.0], [1.0, 150.0], [10.0, 150.0], [50.0, 500.0]];

/// A bell of 6 dB at some frequency.
pub(crate) const fn plain_bell(hertz: f64) -> Band {
    Band::new(Kind::Bell, hertz, 6.0, 1.0)
}

/// What a band adds to one tone at -6 dBFS or, with an overtone, to a note whose overtone is half as
/// loud. First comes the frequency that was played, and then the level against what was played.
pub(crate) fn added<S: Sample>(
    rig: &Rig<S>,
    tone: f64,
    has_overtone: bool,
    settled: f64,
) -> [f64; 2] {
    let tones = [(tone, -6.0), (2.0 * tone, -12.0)];
    let heard = play_tones(rig, &tones[..=usize::from(has_overtone)], settled);
    [heard.hertz(), heard.added()]
}

/// The time in which a band at rest has got used to a tone, in milliseconds.
pub(crate) const REST: f64 = 700.0;

pub(crate) fn distortion(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let has_overtone = settings.choice("sound") != "one tone";
    let mut tones = logarithmic(20.0, 20_000.0, 13);
    // The overtone has to lie below Nyquist too.
    tones.retain(|tone| !has_overtone || *tone < 0.24 * f64::from(rate));
    let line = |measure: &dyn Fn(f64) -> [f64; 2]| -> Vec<(f64, f64)> {
        let points = tones.iter().map(|tone| measure(*tone));
        points.map(|[hertz, level]| (hertz, level)).collect()
    };
    let reacting = PACES.iter().enumerate().map(|(rank, [attack, release])| {
        let reaction = Reaction::new(settings.number("ratio"), *attack, *release);
        let points = line(&|tone| {
            let rig: Rig<f64> = reaction.put(plain_bell(tone).alone(rate, Layout::mono()));
            added(&rig, tone, has_overtone, reaction.settled(plain_bell(tone)))
        });
        Curve::new(
            pace(*attack, *release),
            Ink::Rank(rank, PACES.len()),
            points,
        )
    });
    let reacting: Vec<_> = reacting.collect();
    let single = line(&|tone| {
        let rig: Rig<f32> = plain_bell(tone).alone(rate, Layout::mono());
        added(&rig, tone, has_overtone, REST)
    });
    let double = line(&|tone| {
        let rig: Rig<f64> = plain_bell(tone).alone(rate, Layout::mono());
        added(&rig, tone, has_overtone, REST)
    });
    let still = [
        Curve::new("At rest, f32", Ink::Kind(1), single),
        Curve::new("At rest, f64", Ink::Kind(2), double),
    ];
    reacting.into_iter().chain(still).collect()
}

fn pace(attack: f64, release: f64) -> String {
    format!("Attack {attack} ms, release {release} ms")
}

pub(crate) fn two_tones(settings: &Settings<'_>) -> Vec<Curve> {
    let rate = rate(settings);
    let tones = [
        (1_000.0, -12.0),
        (1_000.0 + settings.number("distance"), -12.0),
    ];
    let line = |rig: &Rig<f64>, settled: f64| -> Vec<(f64, f64)> {
        play_tones(rig, &tones, settled).levels(500..1_600)
    };
    let band = plain_bell(1_000.0);
    let reacting = PACES.iter().enumerate().map(|(rank, [attack, release])| {
        let reaction = Reaction::new(settings.number("ratio"), *attack, *release);
        let rig = reaction.put(band.alone(rate, Layout::mono()));
        Curve::new(
            pace(*attack, *release),
            Ink::Rank(rank, PACES.len()),
            line(&rig, reaction.settled(band)),
        )
    });
    let still = Curve::new(
        "At rest",
        Ink::Kind(2),
        line(&band.alone(rate, Layout::mono()), REST),
    );
    reacting.chain([still]).collect()
}

/// So many bands. Every second one lies half an octave higher and lowers what the one before
/// raised, so that the sound stays about as loud as with one of them.
pub(crate) fn repeated<S: Sample>(band: Band, bands: u32, rate: u32) -> Rig<S> {
    let lower = Band {
        hertz: band.hertz * std::f64::consts::SQRT_2,
        gain: -band.gain,
        ..band
    };
    (0..bands).fold(empty(rate, Layout::mono(), bands), |rig, place| {
        [band, lower][usize::from(place % 2 == 1)].put(rig, place)
    })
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
    let sounds = roundings(&repeated(band, bands, rate), &repeated(band, bands, rate));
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

fn share_of(rate: u32, layout: &Layout, bands: u32, work: Work) -> f64 {
    let rig = Rig::new::<Equalizer>(rate, layout.clone(), &[IN], OUT);
    let rig = (0..bands).fold(rig.set(equalizer::BANDS, bands), |rig, place| {
        let rig = plain_bell(200.0 * f64::from(place + 1)).put(rig, place);
        let ratio = if work == Work::Reacts { 4.0 } else { 1.0 };
        rig.with(equalizer::RATIO.at(place), Plain(ratio))
            .with(equalizer::THRESHOLD.at(place), Decibels(-60.0))
    });
    share(&rig, |step, hand| {
        if work == Work::Moves {
            for place in 0..bands {
                let hertz = 200.0 * f64::from(place + 1) * (1.0 + 0.1 * number(step % 2));
                hand.turn(equalizer::FREQUENCY.at(place), Hertz(hertz));
            }
        }
    })
}

pub(crate) fn cost(_: &Settings<'_>) -> Vec<Curve> {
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
        let points = COUNTS.map(|bands| (f64::from(bands), share_of(rate, layout, bands, work)));
        Curve::new(name, Ink::Kind(place), points)
    });
    lines.collect()
}

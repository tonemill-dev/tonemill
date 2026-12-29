//! Filters whose curves are those of analog ones, and which can move while they sound.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use tonemill_core::{AudioMut, ControlStep, Sample, SampleRate, math};

use super::channels::Channels;
use super::memory::{Memory, QUIETEST, settle};
use super::number;

/// What a filter does with the frequencies around its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FilterKind {
    /// Takes away what lies below, by 12 dB for each octave.
    LowCut,
    /// Takes away what lies above, by 12 dB for each octave.
    HighCut,
    /// Raises or lowers what lies around it.
    Bell,
    /// Raises or lowers what lies below. Half of the decibels are reached at its frequency.
    LowShelf,
    /// Raises or lowers what lies above. Half of the decibels are reached at its frequency.
    HighShelf,
}

/// The description of a filter, as on an analog device. It is the same at every sample rate.
///
/// For a value beyond its range a filter takes the nearest one within, and for one that is not a
/// number the lowest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    /// What it does.
    pub kind: FilterKind,
    /// Its frequency in hertz, from 1 to a million. It may lie above Nyquist, where only its slope
    /// is left.
    pub hertz: f64,
    /// How narrow it is, from 0.01 to 1,000. A cut or a shelf without a bump has the square root of
    /// a half.
    pub q: f64,
    /// Its gain in decibels, from -120 to 120. Cuts have none.
    pub gain: f64,
}

impl Band {
    /// A low or a high cut without a bump.
    pub(crate) const fn cut(kind: FilterKind, hertz: f64) -> Self {
        Self {
            kind,
            hertz,
            q: FRAC_1_SQRT_2,
            gain: 0.0,
        }
    }

    /// The level of the analog filter at a frequency, in decibels.
    #[must_use]
    pub fn level(&self, hertz: f64) -> f64 {
        let boost = Boost::new(self);
        let x = (hertz / boost.hertz) * (hertz / boost.hertz);
        let level = 10.0 * math::log10(boost.above.at(x) / boost.below.at(x));
        boost.raised + if boost.is_turned { -level } else { level }
    }

    /// The filter that comes close to this at a sample rate.
    ///
    /// From 44.1 kHz on, and with up to 18 dB, it stays within 0.5 dB of the analog curve up to
    /// 20 kHz for a `q` from 0.3 to 2, wherever the band lies. For cuts this holds where they let
    /// more than -24 dB through. Up to a `q` of 10, near 20 kHz at 44.1 kHz, bells miss by up to
    /// 1.6 dB, high cuts by 0.6 dB and low cuts by 3.2 dB. Shelves above a `q` of 2 miss by up to
    /// 5 dB.
    ///
    /// Up to Nyquist, no level goes further beyond the highest and the lowest of the analog filter
    /// than 0.5 dB for a `q` up to 2. For cuts and bells it is 1 dB up to a `q` of 4, and 3.5 dB up
    /// to 10.
    ///
    /// It takes less than a microsecond. A small change of the band is a small change of the
    /// response.
    #[must_use]
    pub fn response(&self, rate: SampleRate) -> Response {
        let boost = Boost::new(self);
        boost.response(&Places::new(boost.hertz, rate))
    }
}

/// The square of a gain at every frequency, as `p[0] + p[1] * x + p[2] * x²`: for an analog filter
/// in the square of the frequency, and for a digital one in the square of the tangent of half the
/// angle that a sample takes.
///
/// A quotient of two of them is the power of a filter with two poles and two zeros. If both move in
/// straight lines, the quotient at each frequency stays between those at the two ends. So on the
/// way from one filter to another, no frequency gets louder or quieter than at both of them. Such a
/// mixture of two stable filters is stable, too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Power(pub(super) [f64; 3]);

/// Two ways in which a [`Power`] can move.
#[derive(Debug, Clone, Copy)]
struct Ways {
    /// For its last two parts, together.
    frequency: [f64; 2],
    /// For the part in the middle alone.
    damping: f64,
}

impl Power {
    /// That of `low + band * s + high * s²` for an imaginary `s`.
    pub(super) fn new(low: f64, band: f64, high: f64) -> Self {
        Self([low * low, band * band - 2.0 * low * high, high * high])
    }

    /// That of the poles, or zeros, of an analog filter, brought to where the samples of its answer
    /// to a pulse would have them. At 0 Hz it is 1. `angle` is how far a sample goes at the
    /// frequency of the filter, and `damping` is one over its `q`.
    pub(super) fn sampled(angle: f64, damping: f64) -> Self {
        /// Close below Nyquist. What lies further up would fold back.
        const HIGHEST: f64 = 2.9;

        // Poles from further up stay at this edge, and are damped until they do there what the
        // analog ones do.
        let near = math::min(HIGHEST / angle, 1.0);
        let near = near * near;
        let angle = math::min(angle, HIGHEST);
        let half = 0.5 * ((1.0 - near) * (1.0 - near) + damping * damping * near).sqrt();

        // The products of the distances of both poles to 0 Hz and to Nyquist on the unit circle.
        let turning = 1.0 - half * half;
        let (zero, nyquist) = if turning > 0.0 {
            let radius = math::exp(-half * angle);
            let sine = math::sin(0.5 * angle * turning.sqrt());
            let turned = 4.0 * radius * sine * sine;
            (
                (1.0 - radius) * (1.0 - radius) + turned,
                (1.0 + radius) * (1.0 + radius) - turned,
            )
        } else {
            let fast = half + (-turning).sqrt();
            let (fast, slow) = (math::exp(-fast * angle), math::exp(-angle / fast));
            ((1.0 - fast) * (1.0 - slow), (1.0 + fast) * (1.0 + slow))
        };
        let band = 2.0 * (1.0 - math::exp(-2.0 * half * angle));
        Self::new(1.0, band / zero, nyquist / zero)
    }

    pub(super) fn at(self, x: f64) -> f64 {
        let Self([one, first, second]) = self;
        one + (first + second * x) * x
    }

    fn raised(self, power: f64) -> Self {
        Self(self.0.map(|part| part * power))
    }

    /// The square of the damping of the poles, if at 0 Hz it is 1.
    fn damping(self) -> f64 {
        self.0[1] / self.0[2].sqrt() + 2.0
    }

    /// Moves the frequency of the poles, or their damping, each by as much as there is.
    fn ways(self) -> Ways {
        Ways {
            frequency: [self.0[1], 2.0 * self.0[2]],
            damping: self.0[2].sqrt() * self.damping(),
        }
    }

    fn moved(self, ways: Ways, by: [f64; 2]) -> Self {
        let Self([one, first, second]) = self;
        Self([
            one,
            first + ways.frequency[0] * by[0] + ways.damping * by[1],
            second + ways.frequency[1] * by[0],
        ])
    }

    /// Itself, unless a fit has led it so far away from its start that it would resonate much more
    /// or not belong to a stable filter at all.
    fn held_near(self, start: Self) -> Self {
        let Self([one, first, second]) = self;
        let second = math::max(second, 0.01 * start.0[2]);
        let least_damping = 0.8 * math::min(start.damping(), 0.2);
        let first = math::max(first, (least_damping - 2.0) * (one * second).sqrt());
        Self([one, first, second])
    }

    fn toward(self, other: Self, share: f64) -> Self {
        let way = |part: usize| self.0[part] + (other.0[part] - self.0[part]) * share;
        Self([way(0), way(1), way(2)])
    }
}

/// A filter as the fit takes it: a cut, or a bell or a high shelf that raises.
///
/// A bell that lowers is one that raises turned over. A low shelf that raises is the high shelf
/// turned over, with all of the sound raised.
#[derive(Debug, Clone, Copy)]
struct Boost {
    kind: FilterKind,
    hertz: f64,
    damping: f64,
    /// The gain of half the decibels, and its square root.
    half_gain: f64,
    root: f64,
    is_turned: bool,
    /// Decibels by which all frequencies are raised at the end.
    raised: f64,
    /// The power of the analog filter, for frequencies in parts of its own.
    above: Power,
    below: Power,
}

impl Boost {
    fn new(band: &Band) -> Self {
        // `max` first, as it gives the limit for what is not a number.
        let within = |value, low, high| math::min(math::max(value, low), high);
        let gain = within(band.gain, -120.0, 120.0);
        let damping = 1.0 / within(band.q, 0.01, 1_000.0);
        let half_gain = math::db_to_gain(0.5 * gain.abs());
        let root = half_gain.sqrt();

        let (kind, is_turned, raised) = match band.kind {
            FilterKind::LowShelf => (FilterKind::HighShelf, gain > 0.0, gain),
            FilterKind::Bell | FilterKind::HighShelf => (band.kind, gain < 0.0, 0.0),
            FilterKind::LowCut | FilterKind::HighCut => (band.kind, false, 0.0),
        };
        let (above, below) = match kind {
            FilterKind::LowCut => (Power::new(0.0, 0.0, 1.0), Power::new(1.0, damping, 1.0)),
            FilterKind::HighCut => (Power::new(1.0, 0.0, 0.0), Power::new(1.0, damping, 1.0)),
            FilterKind::Bell => (
                Power::new(1.0, damping * half_gain, 1.0),
                Power::new(1.0, damping / half_gain, 1.0),
            ),
            FilterKind::LowShelf | FilterKind::HighShelf => (
                Power::new(1.0, damping * root, half_gain),
                Power::new(1.0, damping / root, 1.0 / half_gain),
            ),
        };
        Self {
            kind,
            hertz: within(band.hertz, 1.0, 1e6),
            damping,
            half_gain,
            root,
            is_turned,
            raised,
            above,
            below,
        }
    }

    /// The digital filter whose curve comes closest, at places for the frequency of this one.
    fn response(&self, places: &Places) -> Response {
        let (above, below) = self.fit(places);
        let (above, below) = if self.is_turned {
            (below, above)
        } else {
            (above, below)
        };
        // Only the quotient counts. With this scale, the frequency moves evenly on the way from one
        // response to another: the first part goes with its square, and the last one with one over
        // it.
        let scale = 1.0 / (below.0[0] * below.0[2]).sqrt();
        Response::new(
            above.raised(scale * math::db_to_gain(2.0 * self.raised)),
            below.raised(scale),
        )
    }

    /// The powers of that filter above and below the line.
    ///
    /// It begins with the poles and zeros of the analog filter, brought to the sample rate, which
    /// is exact far below Nyquist. From there one step of a fit corrects it. `above / below` shall
    /// be what is `wanted` at some places, and `above - wanted * below = 0` is a linear equation in
    /// how far the two move. Dividing it by `wanted * below` makes its error that of the level.
    /// Every move costs a little, so poles and zeros that hide each other stay where they are. As
    /// nothing is chosen or tried, the result follows the band smoothly.
    fn fit(&self, places: &Places) -> (Power, Power) {
        /// What it costs to move, against an error of the same size at every place.
        const COST: f64 = 0.001;

        let angle = TAU * self.hertz / places.rate;
        let below = match self.kind {
            FilterKind::Bell => Power::sampled(angle, self.damping / self.half_gain),
            FilterKind::LowShelf | FilterKind::HighShelf => {
                Power::sampled(angle * self.root, self.damping)
            }
            FilterKind::LowCut | FilterKind::HighCut => Power::sampled(angle, self.damping),
        };

        let places = places.all.map(|Place { x, square, weight }| {
            let level = self.above.at(square) / self.below.at(square);
            Compared {
                x,
                wanted: level * below.at(x),
                weight,
                level,
            }
        });

        let last = places[PLACES - 1];
        let highest = last.wanted / (last.x * last.x);
        let (above, ways) = match self.kind {
            FilterKind::Bell => {
                let above = Power::sampled(angle, self.damping * self.half_gain);
                (above, above.ways())
            }
            FilterKind::LowShelf | FilterKind::HighShelf => {
                let above = Power::sampled(angle / self.root, self.damping);
                (above, above.ways())
            }
            // Both zeros stay at 0 Hz, so that the slope is 12 dB for each octave all the way.
            FilterKind::LowCut => (
                Power([0.0, 0.0, highest]),
                Ways {
                    frequency: [0.0, 2.0 * highest],
                    damping: 0.0,
                },
            ),
            // It has no zeros to begin with, only the level at the top. So it moves more freely.
            FilterKind::HighCut => (
                Power([1.0, 0.0, highest]),
                Ways {
                    frequency: [0.0, highest],
                    damping: 4.0 * highest.sqrt(),
                },
            ),
        };

        let below_ways = below.ways();
        let mut products = [[0.0; 4]; 4];
        let mut target = [0.0; 4];
        for place in &places {
            let scale = place.weight / place.wanted;
            let above_scale = scale * place.x;
            let below_scale = -above_scale * place.level;
            let along = |[first, second]: [f64; 2]| first + second * place.x;
            let row = [
                along(ways.frequency) * above_scale,
                ways.damping * above_scale,
                along(below_ways.frequency) * below_scale,
                below_ways.damping * below_scale,
            ];
            let missing = scale * (place.wanted - above.at(place.x));
            for (index, value) in row.iter().enumerate() {
                for (sum, other) in products[index].iter_mut().zip(&row) {
                    *sum += value * other;
                }
                target[index] += value * missing;
            }
        }
        for (index, row) in products.iter_mut().enumerate() {
            row[index] += COST * number(PLACES);
        }
        let [a, b, c, d] = solve(products, target);
        let above = above.moved(ways, [a, b]).held_near(above);
        let mut below = below.moved(below_ways, [c, d]).held_near(below);
        // Its model rises nowhere above 1 if this part is not negative. Then the filter may not
        // either, not even by the little that the fit leaves: in a loop that would grow.
        let has_no_bump = self.below.0[1] > -1e-9;
        if self.kind == FilterKind::HighCut && has_no_bump {
            for (below, above) in below.0.iter_mut().zip(above.0) {
                *below = math::max(*below, above);
            }
        }
        (above, below)
    }
}

/// The frequencies at which the fit compares. They depend on that of the filter, and on nothing else
/// that can move.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Places {
    hertz: f64,
    rate: f64,
    all: [Place; PLACES],
}

const PLACES: usize = 16;

/// One of them, whichever filter is compared there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    /// The square of the tangent of half the angle that a sample takes.
    x: f64,
    /// The square of the frequency in parts of that of the filter.
    square: f64,
    weight: f64,
}

impl Places {
    fn new(hertz: f64, rate: SampleRate) -> Self {
        let rate = rate.hz().into();
        // The last bit below Nyquist cannot be had.
        let top = 0.49 * rate;
        let octaves = math::log2(math::max(top / hertz, 1.0) * 7.0);
        let all = std::array::from_fn(|place| {
            // Most of them are far up, where there is most to correct.
            let below_top = 1.0 - (number(place) / number(PLACES - 1)).sqrt();
            let compared = top * math::exp2(-octaves * below_top);
            let relative = compared / hertz;
            let tangent = math::tan(0.5 * TAU * compared / rate);
            Place {
                x: tangent * tangent,
                square: relative * relative,
                weight: 0.4 + 0.6 * math::clamp((21_000.0 - compared) / 1_000.0, 0.0, 1.0),
            }
        });
        Self { hertz, rate, all }
    }
}

/// What the fit compares at one place.
#[derive(Debug, Clone, Copy)]
struct Compared {
    x: f64,
    /// The power of the analog filter, and that times the power below the line.
    level: f64,
    wanted: f64,
    weight: f64,
}

/// Solves four linear equations that are the same across their diagonal, and which the cost of
/// moving keeps far from having no solution.
fn solve(mut rows: [[f64; 4]; 4], mut target: [f64; 4]) -> [f64; 4] {
    for index in 0..4 {
        for later in index + 1..4 {
            let factor = rows[later][index] / rows[index][index];
            for column in index..4 {
                rows[later][column] -= factor * rows[index][column];
            }
            target[later] -= factor * target[index];
        }
    }
    for index in (0..4).rev() {
        for later in index + 1..4 {
            target[index] -= rows[index][later] * target[later];
        }
        target[index] /= rows[index][index];
    }
    target
}

/// A [`Filter`] at one moment, for one sample rate.
///
/// It can lie anywhere on the way from one filter to another. What such a mixture does with a
/// frequency always lies between what the two do. So the peak of a bell that moves is a little lower
/// on the way than at both ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Response {
    above: Power,
    /// Never 0 at 0 Hz.
    below: Power,
    /// What follows from both. A filter that stands still would compute it again for each stretch.
    next: Next,
}

impl Response {
    fn new(above: Power, below: Power) -> Self {
        Self {
            above,
            below,
            next: Next(Next::numbers(above, below)),
        }
    }

    /// Whether it leaves the sound as it is.
    fn is_neutral(&self) -> bool {
        self.above == self.below
    }
}

/// The way of a [`Response`] through one control step. As with a [`Line`](tonemill_core::Line),
/// the value of a step holds at its last sample, and the first sample is already on the way there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponseLine {
    from: Response,
    to: Response,
    step: ControlStep,
}

impl ResponseLine {
    /// The way from the response of the step before to that of this step.
    #[must_use]
    pub const fn new(from: Response, to: Response, step: ControlStep) -> Self {
        Self { from, to, step }
    }
}

/// A [`Band`] that moves from control step to control step, as the parameters of a node do. It
/// computes a response only when the band is another one than before.
///
/// ```
/// # use tonemill_core::{ControlStep, SampleRate};
/// # use tonemill_nodes::tools::{Band, Filter, FilterKind, MovingBand};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let bell = |gain| Band { kind: FilterKind::Bell, hertz: 1_000.0, q: 1.0, gain };
/// let mut band = MovingBand::new(bell(0.0), rate, ControlStep::for_rate(rate));
/// let mut filter = Filter::new(1);
///
/// for step in 0..6_u8 {
///     let gain = f64::from(step);
///     band.begin(bell(gain), bell(gain + 1.0));
///     filter.process(band.line(), 0, [&mut [0.5_f32; 32][..]]);
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct MovingBand {
    rate: SampleRate,
    /// The latest band with what was computed from it, and where its fit compares. Both are no
    /// state: without them, the result would be the same.
    latest: (Band, Response),
    places: Places,
    line: ResponseLine,
}

impl MovingBand {
    /// A band that stands still until it begins a control step.
    #[must_use]
    pub fn new(band: Band, rate: SampleRate, step: ControlStep) -> Self {
        let boost = Boost::new(&band);
        let places = Places::new(boost.hertz, rate);
        let response = boost.response(&places);
        Self {
            rate,
            latest: (band, response),
            places,
            line: ResponseLine::new(response, response, step),
        }
    }

    /// Begins a control step in which the band goes from one value to another.
    pub fn begin(&mut self, before: Band, now: Band) {
        let [from, to] = [before, now].map(|band| {
            if band != self.latest.0 {
                let boost = Boost::new(&band);
                // Where only the gain or the `q` moves, they stay.
                if boost.hertz.to_bits() != self.places.hertz.to_bits() {
                    self.places = Places::new(boost.hertz, self.rate);
                }
                self.latest = (band, boost.response(&self.places));
            }
            self.latest.1
        });
        self.line = ResponseLine::new(from, to, self.line.step);
    }

    /// The way through the control step that began last.
    #[must_use]
    pub const fn line(&self) -> &ResponseLine {
        &self.line
    }
}

/// A filter with two states for each channel.
///
/// The states are those of its analog model, by the trapezoidal rule. So they stay meaningful, and
/// bounded, however fast the response moves. They are kept in `f64` for both sample types: a bell
/// at 20 Hz needs more digits than `f32` has.
///
/// ```
/// # use tonemill_core::{ControlStep, SampleRate};
/// # use tonemill_nodes::tools::{Band, Filter, FilterKind, ResponseLine};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let bell = Band { kind: FilterKind::Bell, hertz: 1_000.0, q: 1.0, gain: 6.0 };
/// let response = bell.response(rate);
///
/// let (mut left, mut right) = ([0.5_f32; 32], [0.5_f32; 32]);
/// let still = ResponseLine::new(response, response, ControlStep::for_rate(rate));
/// Filter::new(2).process(&still, 0, [&mut left[..], &mut right[..]]);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    channels: Box<[[f64; 2]]>,
}

impl Filter {
    /// A filter that has heard only silence, for so many channels.
    #[must_use]
    pub fn new(channels: usize) -> Self {
        Self {
            channels: vec![[0.0; 2]; channels].into(),
        }
    }

    /// Filters a stretch of all channels, which begins at sample `first` of the control step.
    ///
    /// While the response stands still at one that changes nothing, such as a bell of 0 dB, the
    /// sound stays as it is, bit for bit.
    ///
    /// # Panics
    ///
    /// If there are not as many channels as this filter was made for, or if they are not equally
    /// long.
    pub fn process<'a, S: Sample>(
        &mut self,
        response: &ResponseLine,
        first: usize,
        channels: impl IntoIterator<Item = &'a mut [S]>,
    ) {
        process_all([(self, response)], first, channels);
    }
}

impl Memory for Filter {
    fn reset(&mut self) {
        self.channels.fill([0.0; 2]);
    }

    fn end_step(&mut self) -> bool {
        settle(self.channels.as_flattened_mut(), QUIETEST)
    }
}

/// Lets a stretch of sound, which begins at sample `first` of the control step, go through any number
/// of filters, one after the other.
///
/// Each sample of a filter has to wait for the one before. In the meantime a processor computes what
/// the other filters do, so that several take little more time than one.
pub(crate) fn process_in_turn<'f, S: Sample>(
    filters: impl IntoIterator<Item = (&'f mut Filter, &'f ResponseLine)>,
    first: usize,
    sound: &mut AudioMut<'_, S>,
) {
    let mut filters = filters.into_iter();
    loop {
        // With more at once, a processor would run out of places for their numbers.
        match [(); 4].map(|()| filters.next()) {
            [None, ..] => return,
            [Some(a), None, ..] => process_all([a], first, sound.channels_mut()),
            [Some(a), Some(b), None, _] => process_all([a, b], first, sound.channels_mut()),
            [Some(a), Some(b), Some(c), None] => {
                process_all([a, b, c], first, sound.channels_mut());
            }
            [Some(a), Some(b), Some(c), Some(d)] => {
                process_all([a, b, c, d], first, sound.channels_mut());
            }
        }
    }
}

/// The same for a few filters.
pub(crate) fn process_all<'a, S: Sample, const FILTERS: usize>(
    mut filters: [(&mut Filter, &ResponseLine); FILTERS],
    first: usize,
    channels: impl IntoIterator<Item = &'a mut [S]>,
) {
    let mut channels = Channels::new(channels);
    let count = filters
        .first()
        .map_or(0, |(filter, _)| filter.channels.len());
    // Two channels fit into one vector.
    for place in (0..count).step_by(2) {
        let filters = filters.each_mut();
        let filters = filters.map(|(filter, line)| (&mut filter.channels[place..], &**line));
        if place + 1 < count {
            run(filters, first, [channels.next(), channels.next()]);
        } else {
            run(filters, first, [channels.next()]);
        }
    }
    channels.end();
}

/// Frames that go through one filter before the next one gets them, while one of them moves. So the
/// numbers of several places can be worked out at once. The compiler unrolls a loop over 8 or fewer
/// completely, and then computes one channel after the other.
const AT_ONCE: usize = 12;

/// Lets some channels, side by side, go through filters. Each of these has its states for them.
fn run<S: Sample, const FILTERS: usize, const LANES: usize>(
    filters: [(&mut [[f64; 2]], &ResponseLine); FILTERS],
    first: usize,
    mut sound: [&mut [S]; LANES],
) {
    let ways = filters.each_ref().map(|(_, line)| Way::new(line, first));
    let mut states = filters.each_ref().map(|(states, _)| Lanes::<LANES> {
        first: std::array::from_fn(|lane| states[lane][0]),
        second: std::array::from_fn(|lane| states[lane][1]),
    });

    if ways.iter().all(|way| way.before_end == 0) {
        stay_together(&mut states, &ways.each_ref().map(Still::new), sound);
    } else {
        let samples = sound.first().map_or(0, |sound| sound.len());
        for start in (0..samples).step_by(AT_ONCE) {
            let count = AT_ONCE.min(samples - start);
            let mut sound = sound.each_mut().map(|sound| &mut sound[start..][..count]);
            // Side by side in memory, both channels fit into one vector.
            let mut frames = [[0.0; LANES]; AT_ONCE];
            let frames = &mut frames[..count];
            for (place, frame) in frames.iter_mut().enumerate() {
                *frame = sound.each_ref().map(|sound| sound[place].into());
            }
            for (states, way) in states.iter_mut().zip(&ways) {
                way.follow(states, start, frames);
            }
            for (place, frame) in frames.iter().enumerate() {
                for (sound, sample) in sound.iter_mut().zip(frame) {
                    sound[place] = S::from_f64(*sample);
                }
            }
        }
    }

    for ((all, _), lanes) in filters.into_iter().zip(states) {
        for (state, values) in all
            .iter_mut()
            .zip(lanes.first.into_iter().zip(lanes.second))
        {
            *state = values.into();
        }
    }
}

/// Lets sound go through filters that all stand still, one frame through all of them after the other.
// The compiler computes both channels at once only if this is a function of its own, with references
// to numbers that are there for each channel.
#[inline(never)]
fn stay_together<S: Sample, const FILTERS: usize, const LANES: usize>(
    states: &mut [Lanes<LANES>; FILTERS],
    filters: &[Still<LANES>; FILTERS],
    sound: [&mut [S]; LANES],
) {
    let samples = sound.first().map_or(0, |sound| sound.len());
    let sound = sound.map(|sound| &mut sound[..samples]);
    let mut now = *states;
    for place in 0..samples {
        let mut frame: [f64; LANES] = std::array::from_fn(|lane| sound[lane][place].into());
        for (states, filter) in now.iter_mut().zip(filters) {
            let result = states.next(|lane| filter.numbers.map(|number| number[lane]), frame);
            // The states of a neutral one go on listening, so that nothing clicks once the band
            // changes something.
            if !filter.is_neutral {
                frame = result;
            }
        }
        for lane in 0..LANES {
            sound[lane][place] = S::from_f64(frame[lane]);
        }
    }
    *states = now;
}

/// A filter that stands still, with its [`Next`] numbers for each channel.
struct Still<const LANES: usize> {
    numbers: [[f64; LANES]; 6],
    is_neutral: bool,
}

impl<const LANES: usize> Still<LANES> {
    fn new(way: &Way<'_>) -> Self {
        Self {
            numbers: way.line.to.next.0.map(|number| [number; LANES]),
            is_neutral: way.is_neutral,
        }
    }
}

/// What a filter does in a stretch of a control step.
struct Way<'l> {
    line: &'l ResponseLine,
    first: usize,
    /// How many samples come before its end.
    before_end: usize,
    is_neutral: bool,
}

impl<'l> Way<'l> {
    fn new(line: &'l ResponseLine, first: usize) -> Self {
        let before_end = if line.from == line.to {
            0
        } else {
            (line.step.samples() - 1).saturating_sub(first)
        };
        Self {
            line,
            first,
            before_end,
            is_neutral: line.from.is_neutral() && line.to.is_neutral(),
        }
    }

    /// Lets at most `AT_ONCE` frames go through the filter, beginning with the one at this place of
    /// the stretch.
    #[inline]
    fn follow<const LANES: usize>(
        &self,
        states: &mut Lanes<LANES>,
        start: usize,
        frames: &mut [[f64; LANES]],
    ) {
        if start < self.before_end {
            let mut rows = [[0.0; AT_ONCE]; 6];
            self.numbers(start, &mut rows);
            states.go_on(frames, &rows, self.is_neutral);
        } else {
            states.stay(frames, &self.line.to.next, self.is_neutral);
        }
    }

    /// What the filter does at some places of the stretch, beginning with this one.
    #[inline(never)]
    fn numbers(&self, start: usize, rows: &mut Rows) {
        let ResponseLine { from, to, step } = self.line;
        // Exact, as a control step has a power of two of samples.
        let sample = 1.0 / number(step.samples());
        for index in 0..AT_ONCE {
            let share = number(self.first + start + index + 1) * sample;
            let numbers = Next::numbers(
                from.above.toward(to.above, share),
                from.below.toward(to.below, share),
            );
            for (row, number) in rows.iter_mut().zip(numbers) {
                row[index] = number;
            }
        }
        for (row, last) in rows.iter_mut().zip(to.next.0) {
            for number in row.iter_mut().skip(self.before_end - start) {
                *number = last;
            }
        }
    }
}

/// The [`Next`] numbers of some places, one kind after the other. So the compiler can work out
/// several places at once.
type Rows = [[f64; AT_ONCE]; 6];

/// What a [`Response`] is made of: its poles, and how much of each part of the sound it passes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Parts {
    /// The tangent of half the angle that a sample takes at the frequency of the filter.
    pub(super) tuning: f64,
    /// One over its `q`.
    pub(super) damping: f64,
    /// The gains far below, at and far above the frequency.
    pub(super) low: f64,
    pub(super) band: f64,
    pub(super) high: f64,
}

/// What a filter multiplies its two states and the sound with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Gains {
    pub(super) own: f64,
    pub(super) cross: f64,
    pub(super) through: f64,
    /// How much of the sound, of the first and of the second state is in the result.
    pub(super) mix: [f64; 3],
}

impl Parts {
    #[inline]
    pub(super) fn of(above: Power, below: Power) -> Self {
        let Power([one, first, second]) = below;
        let square = (one / second).sqrt();
        let to_middle = square / one;

        let Power([low, band, high]) = above;
        let low = (low / one).sqrt();
        let high = (high / second).sqrt();
        Self {
            tuning: square.sqrt(),
            damping: (first * to_middle + 2.0).sqrt(),
            low,
            band: math::max(band * to_middle + 2.0 * low * high, 0.0).sqrt(),
            high,
        }
    }

    #[inline]
    pub(super) fn gains(&self) -> Gains {
        let Self {
            tuning,
            damping,
            low,
            band,
            high,
        } = *self;
        let own = 1.0 / (1.0 + tuning * (tuning + damping));
        let cross = tuning * own;
        Gains {
            own,
            cross,
            through: tuning * cross,
            mix: [high, band - high * damping, low - high],
        }
    }
}

/// The same worked out for a whole sample, with less to compute for each: what of the first state,
/// and of the distance between the sound and the second one, is in both of them next.
///
/// These are: what the first state keeps of itself, what goes from the first state into the second
/// and from that distance into the first, what goes from the distance into the second, and how much
/// of the sound and of both states is in the result.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Next([f64; 6]);

impl Next {
    #[inline]
    fn numbers(above: Power, below: Power) -> [f64; 6] {
        let Gains {
            own,
            cross,
            through,
            mix: [direct, first, second],
        } = Parts::of(above, below).gains();
        let from_distance = first * cross + second * through;
        [
            2.0 * own - 1.0,
            2.0 * cross,
            2.0 * through,
            direct + from_distance,
            first * own + second * cross,
            second - from_distance,
        ]
    }
}

/// The states of a filter for one or two channels.
#[derive(Clone, Copy)]
struct Lanes<const LANES: usize> {
    first: [f64; LANES],
    second: [f64; LANES],
}

impl<const LANES: usize> Lanes<LANES> {
    // The compiler computes both channels at once only if these two are functions of their own, with
    // references to all that they read and write, and if their loop has at least one frame.

    /// Lets frames go through a filter that stands still, or has arrived, where one of a group moves.
    #[inline(never)]
    fn stay(&mut self, frames: &mut [[f64; LANES]], next: &Next, is_neutral: bool) {
        self.follow(frames, std::iter::repeat(*next), is_neutral);
    }

    /// Lets frames go through a filter that moves, each with its numbers.
    #[inline(never)]
    fn go_on(&mut self, frames: &mut [[f64; LANES]], rows: &Rows, is_neutral: bool) {
        let numbers = (0..AT_ONCE).map(|place| Next(rows.each_ref().map(|row| row[place])));
        self.follow(frames, numbers, is_neutral);
    }

    #[inline]
    fn follow(
        &mut self,
        frames: &mut [[f64; LANES]],
        numbers: impl Iterator<Item = Next>,
        is_neutral: bool,
    ) {
        if frames.is_empty() {
            return;
        }
        let mut states = *self;
        if is_neutral {
            // As in `stay_together`.
            for (frame, next) in frames.iter().zip(numbers) {
                states.next(|_| next.0, *frame);
            }
        } else {
            for (frame, next) in frames.iter_mut().zip(numbers) {
                *frame = states.next(|_| next.0, *frame);
            }
        }
        *self = states;
    }

    #[inline]
    fn next(&mut self, numbers: impl Fn(usize) -> [f64; 6], input: [f64; LANES]) -> [f64; LANES] {
        std::array::from_fn(|lane| {
            let [own, cross, through, direct, from_first, from_second] = numbers(lane);
            let (input, first, second) = (input[lane], self.first[lane], self.second[lane]);
            let distance = input - second;
            self.first[lane] = own * first + cross * distance;
            self.second[lane] = second + cross * first + through * distance;
            direct * input + from_first * first + from_second * second
        })
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_1_SQRT_2;

    use super::*;

    /// The level of a response at a frequency, by its formula and not by filtering a sound, so that
    /// there is time for many of them.
    fn level(response: &Response, hertz: f64, rate: SampleRate) -> f64 {
        let tangent = math::tan(0.5 * TAU * hertz / f64::from(rate.hz()));
        let x = tangent * tangent;
        10.0 * math::log10(response.above.at(x) / response.below.at(x))
    }

    /// Two filters make a cut by 24 dB for each octave, as in the equalizer, and their errors add up.
    #[test]
    fn a_pair_of_cuts_stays_within_0_65_db_of_its_analog_model_up_to_20_khz() {
        /// So many steps from the lowest to the highest value, each by the same ratio.
        fn from_to(low: f64, high: f64, steps: usize) -> impl Iterator<Item = f64> {
            let ratio = math::log2(high / low);
            (0..=steps).map(move |step| low * math::exp2(ratio * number(step) / number(steps)))
        }

        let mut worst = (0.0, String::new());
        for hz in [44_100, 48_000, 50_000, 52_000, 54_000, 96_000, 192_000] {
            let rate = SampleRate::new(hz).expect("a valid rate");
            for kind in [FilterKind::LowCut, FilterKind::HighCut] {
                for (hertz, q) in from_to(1_000.0, 40_000.0, 120)
                    .flat_map(|hertz| from_to(0.3, 2.0, 8).map(move |q| (hertz, q)))
                {
                    let more = (q / FRAC_1_SQRT_2).sqrt();
                    let bands = [0.541_196_1, 1.306_562_96].map(|q| Band {
                        kind,
                        hertz,
                        q: q * more,
                        gain: 0.0,
                    });
                    let responses = bands.map(|band| band.response(rate));
                    for at in from_to(2_000.0, 20_000.0, 48) {
                        let analog: f64 = bands.iter().map(|band| band.level(at)).sum();
                        if analog <= -24.0 {
                            continue;
                        }
                        let levels = responses.iter().map(|one| level(one, at, rate));
                        let error = (levels.sum::<f64>() - analog).abs();
                        if error > worst.0 {
                            let place = format!("{kind:?} {hertz} Hz, q {q}, {hz} Hz, at {at} Hz");
                            worst = (error, place);
                        }
                    }
                }
            }
        }
        let (error, place) = worst;
        assert!(error < 0.65, "{place}: {error} dB");
        // So the grid still finds the places where the errors are.
        assert!(error > 0.6, "{place}: {error} dB");
    }
}

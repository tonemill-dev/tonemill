//! Curves: how a number moves over time.

use std::error::Error;
use std::fmt;

use crate::unit::{Movement, Quantity, Unit};
use crate::{Flicks, math};

/// The way of a number through several points.
///
/// It begins at a time, wherever the number stands by then, and stays on its last value. Every
/// value is computed from the clock and from the two points around it, so it does not matter which
/// others were asked for before.
///
/// In decibels, minus infinity is silence. No number of decibels leads there, so a way to or from
/// silence follows the ratio instead.
///
/// ```
/// use tonemill_core::Flicks;
/// use tonemill_core::curve::{Curve, Point, Shape, TimedValue};
/// use tonemill_core::unit::Hertz;
///
/// let second = Flicks::new(Flicks::PER_SECOND);
/// let up = [Point::new(second, Hertz(4000.0), Shape::Exponential)];
/// let curve = Curve::new(Flicks::new(0), up)?;
///
/// let begin = TimedValue::new(Flicks::new(0), 1000.0);
/// // Halfway in time is halfway for the ear.
/// assert_eq!(curve.value_at(begin, Flicks::new(second.get() / 2)), 2000.0);
/// assert_eq!(curve.value_at(begin, second), 4000.0);
/// # Ok::<(), tonemill_core::curve::CurveError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    unit: Unit,
    start: Flicks,
    points: Box<[Point]>,
    /// Where it stops on its way, if what is left of it was withdrawn.
    end: Option<Flicks>,
}

/// A point of a [`Curve`], and the way to it from the point before.
///
/// Its values are quantities, such as [`Hertz`](crate::unit::Hertz), or plain `f64` in a curve
/// whose unit is found out while the program runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point<T = f64> {
    /// When the curve is here.
    pub time: Flicks,
    /// The value here.
    pub value: T,
    /// The way to this point.
    pub shape: Shape<T>,
}

impl<T> Point<T> {
    /// A point with the way to it.
    #[must_use]
    pub const fn new(time: Flicks, value: T, shape: Shape<T>) -> Self {
        Self { time, value, shape }
    }
}

/// A value at a time, such as a control point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedValue<T = f64> {
    /// The time.
    pub time: Flicks,
    /// The value.
    pub value: T,
}

impl<T> TimedValue<T> {
    /// A value at a time.
    #[must_use]
    pub const fn new(time: Flicks, value: T) -> Self {
        Self { time, value }
    }
}

/// How a curve comes from one point to the next.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Shape<T = f64> {
    /// It stays, and jumps at the end.
    Hold,
    /// A straight line.
    #[default]
    Linear,
    /// Equal ratios in equal times. Both ends are above zero or both below. If the curve begins
    /// elsewhere, the first way is linear. Decibels have a linear way for this, which changes the
    /// gain by equal ratios.
    Exponential,
    /// It leaves and arrives without a corner.
    SShaped,
    /// It leaves towards the first control point and arrives from the second. Both lie between the
    /// two ends in time.
    Bezier(TimedValue<T>, TimedValue<T>),
}

impl Curve {
    /// A curve that begins at this time.
    ///
    /// Several points can share a time: the curve jumps there to the last one.
    ///
    /// # Errors
    ///
    /// If there is no point, if a point lies before the one before it, or if a value is not a
    /// finite number. Only a level may be minus infinity, which is silence. Also if an exponential
    /// way has an end at zero or leads through it, or is one in decibels.
    pub fn new<Q: Quantity>(
        start: Flicks,
        points: impl IntoIterator<Item = Point<Q>>,
    ) -> Result<Self, CurveError> {
        let control = |control: TimedValue<Q>| TimedValue::new(control.time, control.value.into());
        let points: Box<[_]> = points
            .into_iter()
            .map(|point| {
                let shape = match point.shape {
                    Shape::Hold => Shape::Hold,
                    Shape::Linear => Shape::Linear,
                    Shape::Exponential => Shape::Exponential,
                    Shape::SShaped => Shape::SShaped,
                    Shape::Bezier(first, second) => Shape::Bezier(control(first), control(second)),
                };
                Point::new(point.time, point.value.into(), shape)
            })
            .collect();
        Self::new_in(Q::UNIT, start, points)
    }

    /// A curve whose unit is found out while the program runs.
    ///
    /// # Errors
    ///
    /// As for [`new`](Self::new).
    pub fn new_in(
        unit: Unit,
        start: Flicks,
        points: impl Into<Box<[Point]>>,
    ) -> Result<Self, CurveError> {
        let points = points.into();
        if points.is_empty() {
            return Err(CurveError::Empty);
        }
        let mut before: Option<&Point> = None;
        for (index, point) in points.iter().enumerate() {
            let begin = before.map_or(start, |before| before.time);
            if point.time < begin {
                return Err(CurveError::Backwards { point: index });
            }
            if point.values().any(|value| !unit.takes(value)) {
                return Err(CurveError::Value { point: index });
            }
            match point.shape {
                Shape::Exponential => {
                    if unit == Unit::Decibels {
                        return Err(CurveError::Decibels { point: index });
                    }
                    let from = before.map_or(point.value, |before| before.value);
                    if !have_ratio(from, point.value) {
                        return Err(CurveError::Ratio { point: index });
                    }
                }
                Shape::Bezier(first, second) => {
                    let way = begin..=point.time;
                    if !(way.contains(&first.time) && way.contains(&second.time)) {
                        return Err(CurveError::Bezier { point: index });
                    }
                }
                Shape::Hold | Shape::Linear | Shape::SShaped => {}
            }
            before = Some(point);
        }
        Ok(Self {
            unit,
            start,
            points,
            end: None,
        })
    }

    /// The unit of its values.
    #[must_use]
    pub const fn unit(&self) -> Unit {
        self.unit
    }

    /// When it begins.
    #[must_use]
    pub const fn start(&self) -> Flicks {
        self.start
    }

    /// Its points, of which there is at least one.
    #[must_use]
    pub const fn points(&self) -> &[Point] {
        &self.points
    }

    /// The value at a time. The curve begins where the number stands at its start, or at a later
    /// time: then it leaves out the points that have passed, and arrives at the next one in time.
    #[must_use]
    pub fn value_at(&self, begin: TimedValue, time: Flicks) -> f64 {
        let time = self.end.map_or(time, |end| time.min(end));
        match self.way_at(begin, time) {
            Some((from, to)) => to.arrive(from, time),
            None => self.points.last().map_or(begin.value, |last| last.value),
        }
    }

    /// The way at a time: from where, and to which point. `None` after the last point.
    fn way_at(&self, begin: TimedValue, time: Flicks) -> Option<(TimedValue, &Point)> {
        let begin = TimedValue::new(begin.time.max(self.start), begin.value);
        let next = self.points.partition_point(|point| point.time <= time);
        let from = self.points[..next]
            .last()
            .filter(|point| point.time >= begin.time)
            .map_or(begin, |point| TimedValue::new(point.time, point.value));
        Some((from, self.points.get(next)?))
    }

    /// Lets it stop at a time, unless it does so before.
    pub(crate) fn end_at(&mut self, time: Flicks) {
        self.end = Some(self.end.map_or(time, |end| end.min(time)));
    }

    /// Whether it has reached the last point, or stopped.
    pub(crate) fn is_over(&self, time: Flicks) -> bool {
        self.end.is_some_and(|end| end <= time)
            || self.points.last().is_none_or(|last| last.time <= time)
    }

    /// Whether the way on which it begins is linear instead of exponential, because there is no
    /// ratio between the two ends.
    pub(crate) fn begins_without_ratio(&self, begin: TimedValue) -> bool {
        self.way_at(begin, begin.time).is_some_and(|(from, to)| {
            to.shape == Shape::Exponential && !have_ratio(from.value, to.value)
        })
    }
}

impl Point {
    /// All values that belong to it.
    pub(crate) fn values(&self) -> impl Iterator<Item = f64> + use<> {
        let of_shape = match self.shape {
            Shape::Bezier(first, second) => Some([first.value, second.value]),
            _ => None,
        };
        std::iter::once(self.value).chain(of_shape.into_iter().flatten())
    }

    /// The value on the way to this point, at a time between both ends.
    fn arrive(&self, from: TimedValue, time: Flicks) -> f64 {
        // Nothing is computed for the beginning, so that it is exact. The end is no part of the
        // way.
        if time <= from.time {
            return from.value;
        }
        let whole = self.time.get() - from.time.get();
        let share = |from: Flicks, to: Flicks| quotient(to.get().saturating_sub(from.get()), whole);
        // Counted from both ends, so that each is approached exactly.
        let (done, left) = (share(from.time, time), share(time, self.time));
        let ends = [from.value, self.value];
        let value = match self.shape {
            Shape::Hold => return from.value,
            Shape::Bezier(first, second) => {
                // A curve that began late can have left the first control points behind.
                let [x1, x2] = [first, second].map(|control| share(from.time, control.time));
                let along = bezier_along(x1, x2, done);
                let values = [from.value, first.value, second.value, self.value];
                return or_as_ratios(values, |values| bezier(values, along));
            }
            Shape::Exponential if have_ratio(from.value, self.value) => by_ratio(ends, done),
            Shape::Linear | Shape::Exponential => {
                or_as_ratios(ends, |[from, to]| from * left + to * done)
            }
            Shape::SShaped => {
                or_as_ratios(ends, |[from, to]| from * s_shape(left) + to * s_shape(done))
            }
        };
        // Rounding must not lead past an end, nor move what stays level.
        math::clamp(
            value,
            math::min(from.value, self.value),
            math::max(from.value, self.value),
        )
    }
}

/// Whether equal ratios lead from one number to the other.
fn have_ratio(from: f64, to: f64) -> bool {
    (from > 0.0 && to > 0.0) || (from < 0.0 && to < 0.0)
}

/// Goes so far from one number to another that equal ways are equal ratios.
fn by_ratio([from, to]: [f64; 2], done: f64) -> f64 {
    let octaves = done * (math::log2(to.abs()) - math::log2(from.abs()));
    let ratio = math::exp2(octaves);
    if ratio.is_normal() {
        from * ratio
    } else {
        // From the smallest numbers to large ones, or back, it is too large or small for a number.
        let half = math::exp2(octaves / 2.0);
        from * half * half
    }
}

/// A share of 1 of one number and the rest of another, by equal steps in the unit in which this
/// movement counts. Between two equal numbers there is nothing else, to the last digit.
pub(crate) fn blend(movement: Movement, ends: [f64; 2], share: f64) -> f64 {
    match movement {
        Movement::Semitones | Movement::Octaves if have_ratio(ends[0], ends[1]) => {
            by_ratio(ends, share)
        }
        _ => or_as_ratios(ends, |[from, to]| from + (to - from) * share),
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "exact below 147 days, and close beyond"
)]
fn quotient(part: u64, whole: u64) -> f64 {
    part as f64 / whole as f64
}

/// Computes with levels as they are, or with their ratios if one of them is silence.
pub(crate) fn or_as_ratios<const N: usize>(
    values: [f64; N],
    compute: impl Fn([f64; N]) -> f64,
) -> f64 {
    if values.iter().any(|value| value.is_infinite()) {
        math::gain_to_db(compute(values.map(math::db_to_gain)))
    } else {
        compute(values)
    }
}

/// From 0 to 1 with level ends. The results for a number and for one minus it add up to 1.
pub(crate) fn s_shape(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

/// A Bézier curve, so far `along` from 0 to 1.
fn bezier([a, b, c, d]: [f64; 4], along: f64) -> f64 {
    let line = |from: f64, to: f64| from + (to - from) * along;
    let (ab, bc, cd) = (line(a, b), line(b, c), line(c, d));
    line(line(ab, bc), line(bc, cd))
}

/// How far along a Bézier curve from 0 to 1 with these two control points has this value. The
/// curve never turns back, because both lie between its ends.
fn bezier_along(first: f64, second: f64, value: f64) -> f64 {
    // The factors of the powers.
    let one = 3.0 * first;
    let two = 3.0 * (second - first) - one;
    let three = 1.0 - one - two;

    // Newton's method, and halving wherever that leads out of what is left.
    let (mut low, mut high) = (0.0, 1.0);
    let mut along = value;
    for _ in 0..f64::MANTISSA_DIGITS {
        let error = ((three * along + two) * along + one) * along - value;
        if error > 0.0 {
            high = along;
        } else {
            low = along;
        }
        let slope = (3.0 * three * along + 2.0 * two) * along + one;
        let mut next = along - error / slope;
        if !(low..=high).contains(&next) {
            next = f64::midpoint(low, high);
        }
        if (next - along).abs() < f64::EPSILON {
            return next;
        }
        along = next;
    }
    along
}

/// Why points do not make a curve. Points are counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CurveError {
    /// There is no point.
    Empty,
    /// A point lies before the one before it, or before the start.
    Backwards {
        /// The point.
        point: usize,
    },
    /// A value is infinite or not a number.
    Value {
        /// The point to which it belongs.
        point: usize,
    },
    /// An exponential way has an end at zero, or its ends lie on both sides of zero.
    Ratio {
        /// The point to which the way leads.
        point: usize,
    },
    /// An exponential way in decibels. A linear one changes the gain by equal ratios.
    Decibels {
        /// The point to which the way leads.
        point: usize,
    },
    /// A control point of a Bézier way does not lie between its ends in time.
    Bezier {
        /// The point to which the way leads.
        point: usize,
    },
}

impl fmt::Display for CurveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a curve needs a point"),
            Self::Backwards { point } => write!(f, "point {point} goes back in time"),
            Self::Value { point } => write!(f, "a value of point {point} is not a finite number"),
            Self::Ratio { point } => {
                write!(f, "no equal ratios lead to point {point} through zero")
            }
            Self::Decibels { point } => {
                write!(f, "the way to point {point} in decibels has to be linear")
            }
            Self::Bezier { point } => {
                write!(
                    f,
                    "a control point of point {point} is not between its ends"
                )
            }
        }
    }
}

impl Error for CurveError {}

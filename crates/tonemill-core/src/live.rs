//! Values while they play: base, CV and range make one for each control step.
//!
//! This is the work of the audio side. Nothing here allocates or frees: a curve comes with its
//! memory, and whoever ends it gets it back.

use crate::curve::{Curve, TimedValue, blend};
use crate::parameter::{CheckedCurve, CheckedValue, Description, Kind, Reading};
use crate::unit::Movement;
use crate::{Flicks, math};

/// What CV does to a parameter in one control step. What is not a number does nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cv {
    /// It is the value, in the unit of the parameter.
    Replaces(f64),
    /// It moves the value by this amount, in the unit by which the parameter is moved. The gain of
    /// the edge is already in it.
    Moves(f64),
}

/// The value of one parameter while its node plays.
///
/// Its *base* is what was sent: a value, or a curve in progress. CV replaces the base or moves the
/// value around it, and the result is always a number in the range of the parameter.
///
/// Times have to come in their order: no change and no step is before the last one.
///
/// ```
/// use tonemill_core::Flicks;
/// use tonemill_core::live::{Cv, LiveValue};
/// use tonemill_core::parameter::{Description, Descriptions, Key, Values};
/// use tonemill_core::unit::Hertz;
///
/// const CUTOFF: Key<Hertz> = Key::new("cutoff");
///
/// let range = Hertz(20.0)..=Hertz(20_000.0);
/// let cutoff = Description::number(CUTOFF, "Cutoff", range, Hertz(1000.0))?;
/// let parameters = Descriptions::parameters([cutoff])?;
///
/// // The control side checks a value, and the audio side plays it.
/// let first = parameters.check(CUTOFF.name(), 0, &Hertz(500.0).into())?;
/// # let cutoff = parameters.get("cutoff").expect("it is there");
/// let mut live = LiveValue::new(cutoff, first);
/// let over = live.step(Flicks::new(470_400), Some(Cv::Moves(12.0)));
/// assert!(over.is_none());
/// assert_eq!(CUTOFF.read(live.reading()).now, Hertz(1000.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct LiveValue {
    /// Where the curve began, or where the base stands.
    begin: TimedValue,
    curve: Option<Curve>,
    low: f64,
    high: f64,
    /// How CV moves it. `None` for what is not a number, which takes no CV.
    movement: Option<Movement>,
    reading: Reading<f64>,
    /// Nothing moves, and nothing will before the base changes or CV arrives.
    still: bool,
}

impl LiveValue {
    /// The parameter that is described, with its first value.
    #[must_use]
    pub fn new(description: &Description, first: CheckedValue) -> Self {
        let (low, high) = description.kind().range();
        let movement = match description.kind() {
            Kind::Number(number) => number.unit.movement(number.moved_by),
            _ => None,
        };
        let mut live = Self {
            begin: TimedValue::new(Flicks::new(0), first.get()),
            curve: None,
            low,
            high,
            movement,
            reading: Reading {
                before: low,
                now: low,
            },
            still: true,
        };
        live.start(Flicks::new(0), None);
        live
    }

    /// What is in a place where there is no value.
    pub(crate) const fn vacant() -> Self {
        let zero = 0.0;
        Self {
            begin: TimedValue::new(Flicks::new(0), zero),
            curve: None,
            low: zero,
            high: zero,
            movement: None,
            reading: Reading {
                before: zero,
                now: zero,
            },
            still: true,
        }
    }

    /// Goes on as another one would from this time on. That one gives its curve away, and stands
    /// still where it is.
    pub(crate) fn take_over(&mut self, other: &mut Self, time: Flicks) {
        let begin = other.begin;
        self.curve = other.stop(time);
        self.begin = begin;
        self.start(time, None);
    }

    /// Lets this CV be there from the beginning, before the first step is computed.
    pub(crate) fn join(&mut self, cv: Option<Cv>) {
        self.reading.now = self.under(self.reading.now, cv);
        self.still = false;
    }

    /// Lets the curve in progress stop at a time.
    pub(crate) fn end_at(&mut self, time: Flicks) {
        if let Some(curve) = &mut self.curve {
            curve.end_at(time);
        }
    }

    pub(crate) const fn has_curve(&self) -> bool {
        self.curve.is_some()
    }

    /// Jumps to the value that base and CV give at a time, as if it had always been there. For a
    /// node that joins the graph at this time.
    pub fn start(&mut self, time: Flicks, cv: Option<Cv>) {
        let now = self.value_at(time, cv);
        self.reading = Reading { before: now, now };
        self.still = false;
    }

    /// Moves the base to a value, which shows at the end of the next step. Gives back the curve
    /// that this ends.
    #[must_use = "a curve must not be freed on the audio side"]
    pub fn set(&mut self, value: CheckedValue) -> Option<Curve> {
        self.stand_at(value.get())
    }

    /// Leaves the base where it is at a time. Gives back the curve that this ends.
    #[must_use = "a curve must not be freed on the audio side"]
    pub fn stop(&mut self, time: Flicks) -> Option<Curve> {
        self.stand_at(self.base_at(time))
    }

    /// Moves the base along a curve, from its start on, or from `earliest` if that is later. Gives
    /// back the curve that this ends.
    ///
    /// A curve that begins late keeps the times of its points: it leaves out those that have
    /// passed, and arrives at the next one in time.
    #[must_use = "a curve must not be freed on the audio side"]
    pub fn follow(&mut self, curve: CheckedCurve, earliest: Flicks) -> Option<Curve> {
        let curve = curve.into_curve();
        let time = curve.start().max(earliest);
        self.begin = TimedValue::new(time, self.base_at(time));
        self.still = false;
        self.curve.replace(curve)
    }

    /// Whether the curve in progress began on an exponential way that has to be linear, because
    /// the base stood at zero or on the other side of it.
    #[must_use]
    pub fn began_without_ratio(&self) -> bool {
        self.curve
            .as_ref()
            .is_some_and(|curve| curve.begins_without_ratio(self.begin))
    }

    /// Computes the control step that ends at this time. Gives back a curve that is over by then.
    ///
    /// Without CV and without a curve in progress, a value that [stands still](Reading::is_still)
    /// needs no further step until something is sent.
    #[must_use = "a curve must not be freed on the audio side"]
    #[inline]
    pub fn step(&mut self, end: Flicks, cv: Option<Cv>) -> Option<Curve> {
        if self.still && cv.is_none() {
            return None;
        }
        self.move_on(end, cv)
    }

    fn move_on(&mut self, end: Flicks, cv: Option<Cv>) -> Option<Curve> {
        let over = self.move_to(self.value_at(end, cv), end);
        self.still = cv.is_none() && self.curve.is_none() && self.reading.is_still();
        over
    }

    /// Computes the control step that ends at this time, while one CV after the other takes the
    /// place of what was there before, each by its share if it is not all there. The first of all is
    /// the base. The value goes in the unit in which CV moves it, so that a frequency falls as evenly
    /// as it rises.
    pub(crate) fn step_through(
        &mut self,
        end: Flicks,
        ways: impl Iterator<Item = (Option<Cv>, Option<f64>)>,
    ) -> Option<Curve> {
        let value = ways.fold(self.value_at(end, None), |value, (cv, share)| {
            let next = self.value_at(end, cv);
            let Some(share) = share else {
                return next;
            };
            // What takes no CV has only its base.
            let movement = self.movement.unwrap_or(Movement::Sum);
            blend(movement, [value, next], share)
        });
        self.still = false;
        self.move_to(value, end)
    }

    fn move_to(&mut self, now: f64, end: Flicks) -> Option<Curve> {
        self.reading = Reading {
            before: self.reading.now,
            now,
        };
        match &self.curve {
            Some(curve) if curve.is_over(end) => self.stop(end),
            _ => None,
        }
    }

    /// Whether it needs no further step until something is sent. It never does under CV.
    pub(crate) const fn is_settled(&self) -> bool {
        self.still
    }

    /// The value for the step that was computed last. [`Key::read`](crate::parameter::Key::read)
    /// gives it its type.
    #[must_use]
    #[inline]
    pub const fn reading(&self) -> Reading<f64> {
        self.reading
    }

    fn stand_at(&mut self, base: f64) -> Option<Curve> {
        self.begin.value = base;
        self.still = false;
        self.curve.take()
    }

    fn base_at(&self, time: Flicks) -> f64 {
        match &self.curve {
            Some(curve) => curve.value_at(self.begin, time),
            None => self.begin.value,
        }
    }

    fn value_at(&self, time: Flicks, cv: Option<Cv>) -> f64 {
        // The base can come from another node, where the range was wider.
        self.under(self.within(self.base_at(time)), cv)
    }

    /// What CV makes of a base.
    fn under(&self, base: f64, cv: Option<Cv>) -> f64 {
        let value = match (cv, self.movement) {
            (Some(Cv::Replaces(value)), Some(_)) if !value.is_nan() => value,
            (Some(Cv::Moves(amount)), Some(movement)) => movement.apply(base, amount),
            _ => base,
        };
        self.within(value)
    }

    fn within(&self, value: f64) -> f64 {
        // In this order, what is not a number ends at the lowest value. That takes a curve that was
        // checked for another parameter.
        math::min(math::max(value, self.low), self.high)
    }
}

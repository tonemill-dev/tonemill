//! Values while they play: base, CV and range make one for each control step.
//!
//! This is the work of the audio side. Nothing here allocates or frees: a curve comes with its
//! memory, and whoever ends it gets it back.

use crate::curve::{Curve, TimedValue, blend};
use crate::parameter::{CheckedCurve, CheckedValue, Description, Kind, Reading};
use crate::unit::{Movement, QuarterNotes, Unit};
use crate::{Flicks, Transport, math};

/// What CV does to a parameter in one control step. What is not a number does nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cv {
    /// It is the value, in this unit, which is that of the parameter. Only a time and a rate have two.
    Replaces(f64, Unit),
    /// It moves the value by this amount, in the unit by which the parameter is moved. The gain of
    /// the edge is already in it.
    Moves(f64),
}

/// The value of one parameter while its node plays.
///
/// Its *base* is what was sent: a value, or a curve in progress. CV replaces the base or moves the
/// value around it, and the result is always a number in the range of the parameter.
///
/// A time is always a number of seconds here, and a rate one of hertz. If its base stands in quarter
/// notes, it follows the tempo of the transport.
///
/// Times have to come in their order: no change and no step is before the last one.
///
/// ```
/// use tonemill_core::live::{Cv, LiveValue};
/// use tonemill_core::parameter::{Description, Descriptions, Key, Values};
/// use tonemill_core::unit::Hertz;
/// use tonemill_core::{Flicks, Meter, SampleRate, Tempo, Transport};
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
/// # let rate = SampleRate::new(48_000).expect("a valid rate");
/// # let tempo = Tempo::from_bpm(120).expect("not 0");
/// # let transport = Transport::new(rate, tempo, Meter::new(4, 4)?);
/// let over = live.step(Flicks::new(470_400), &transport, Some(Cv::Moves(12.0)));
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
    /// Nothing moves, and nothing will before the base or the tempo changes or CV arrives.
    still: bool,
    /// `None` for what is neither a time nor a rate.
    musical: Option<Musical>,
}

/// What a time and a rate have besides a number of seconds or hertz.
#[derive(Debug, Clone, PartialEq)]
struct Musical {
    /// Whether quarter notes are the length of a cycle.
    is_rate: bool,
    /// The range in quarter notes.
    low: f64,
    high: f64,
    /// Whether the base stands in quarter notes.
    has_base: bool,
    /// The base in seconds or hertz when its node joined, before CV and the range, and how many
    /// seconds a quarter note lasted then.
    joined: [f64; 2],
    /// The length of a cycle at the end of the step, if the value comes from one.
    cycle: Option<f64>,
    is_held: bool,
}

/// What base, CV and range give at one time.
#[derive(Debug, Clone, Copy)]
struct Moment {
    /// In seconds for a time, and in hertz for a rate.
    value: f64,
    /// In quarter notes.
    cycle: Option<f64>,
    /// Whether the tempo has brought it beyond the range.
    is_held: bool,
}

impl From<f64> for Moment {
    fn from(value: f64) -> Self {
        Self {
            value,
            cycle: None,
            is_held: false,
        }
    }
}

impl Musical {
    /// A length in quarter notes as seconds or hertz, while a quarter note lasts so many seconds.
    fn in_own_unit(&self, quarter_notes: f64, quarter_note: f64) -> f64 {
        let seconds = quarter_notes * quarter_note;
        if self.is_rate { 1.0 / seconds } else { seconds }
    }

    /// The other way. What has no length in quarter notes, such as 0 Hz, goes to the longest.
    fn in_quarter_notes(&self, own: f64, quarter_note: f64) -> f64 {
        let seconds = if self.is_rate { 1.0 / own } else { own };
        self.within(seconds / quarter_note)
    }

    fn within(&self, quarter_notes: f64) -> f64 {
        within(quarter_notes, self.low, self.high)
    }
}

impl LiveValue {
    /// The parameter that is described, with its first value.
    ///
    /// Before its node joins the graph, it has to [start](Self::start). Until then, nobody knows how
    /// long a quarter note lasts.
    #[must_use]
    pub fn new(description: &Description, first: CheckedValue) -> Self {
        let kind = description.kind();
        let (low, high) = kind.range();
        let movement = kind
            .numbers()
            .next()
            .and_then(|number| number.unit.movement(number.moved_by));
        let musical = match kind {
            Kind::Time { quarter_notes, .. } | Kind::Rate { quarter_notes, .. } => Some(Musical {
                is_rate: matches!(kind, Kind::Rate { .. }),
                low: quarter_notes.low,
                high: quarter_notes.high,
                has_base: first.unit() == Unit::QuarterNotes,
                joined: [low, 0.0],
                cycle: None,
                is_held: false,
            }),
            _ => None,
        };
        let now = if musical.as_ref().is_some_and(|musical| musical.has_base) {
            low
        } else {
            within(first.get(), low, high)
        };
        Self {
            begin: TimedValue::new(Flicks::new(0), first.get()),
            curve: None,
            low,
            high,
            movement,
            reading: Reading { before: now, now },
            still: false,
            musical,
        }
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
            musical: None,
        }
    }

    /// Goes on as another one would from this time on. That one gives its curve away, and stands
    /// still where it is.
    pub(crate) fn take_over(&mut self, other: &mut Self, time: Flicks, transport: &Transport) {
        let begin = other.begin;
        self.curve = other.stop(time);
        self.begin = begin;
        if let (Some(musical), Some(other)) = (&mut self.musical, &other.musical) {
            musical.has_base = other.has_base;
        }
        self.start(time, transport, None);
    }

    /// Lets this CV be there from the beginning, before the first step is computed.
    pub(crate) fn join(&mut self, cv: Option<Cv>) {
        self.reading.now = match &self.musical {
            Some(musical) => {
                let [base, quarter_note] = musical.joined;
                let base = Moment::from(base);
                self.in_tempo(musical, base, quarter_note, cv).value
            }
            None => self.under(self.reading.now, cv),
        };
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
    pub fn start(&mut self, time: Flicks, transport: &Transport, cv: Option<Cv>) {
        let base = self.base_at(time);
        if let Some(musical) = &mut self.musical {
            let quarter_note = transport.quarter_note(time);
            let base = if musical.has_base {
                musical.in_own_unit(musical.within(base), quarter_note)
            } else {
                within(base, self.low, self.high)
            };
            musical.joined = [base, quarter_note];
        }
        let Moment { value: now, .. } = self.moment_at(time, transport, cv);
        self.reading = Reading { before: now, now };
        self.still = false;
    }

    /// Moves the base to a value, which shows at the end of the next step. Gives back the curve
    /// that this ends.
    #[must_use = "a curve must not be freed on the audio side"]
    pub fn set(&mut self, value: CheckedValue) -> Option<Curve> {
        if let Some(musical) = &mut self.musical {
            musical.has_base = value.unit() == Unit::QuarterNotes;
        }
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
    ///
    /// If the base of a time or a rate stands in the other unit, it is converted at the tempo of the
    /// beginning. What lies beyond the range in the unit of the curve begins at its end.
    #[must_use = "a curve must not be freed on the audio side"]
    pub fn follow(
        &mut self,
        curve: CheckedCurve,
        earliest: Flicks,
        transport: &Transport,
    ) -> Option<Curve> {
        let curve = curve.into_curve();
        let time = curve.start().max(earliest);
        let mut base = self.base_at(time);
        let is_musical = curve.unit() == Unit::QuarterNotes;
        if let Some(musical) = &mut self.musical {
            if musical.has_base != is_musical {
                let quarter_note = transport.quarter_note(time);
                base = if is_musical {
                    musical.in_quarter_notes(within(base, self.low, self.high), quarter_note)
                } else {
                    let own = musical.in_own_unit(musical.within(base), quarter_note);
                    within(own, self.low, self.high)
                };
                musical.has_base = is_musical;
            }
        }
        self.begin = TimedValue::new(time, base);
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
    /// The transport is the one that holds by then. Without CV and without a curve in progress, a value
    /// that [stands still](Reading::is_still) needs no further step until something is sent. In quarter
    /// notes it also needs one when the transport changes, and for as long as the tempo moves.
    #[must_use = "a curve must not be freed on the audio side"]
    #[inline]
    pub fn step(&mut self, end: Flicks, transport: &Transport, cv: Option<Cv>) -> Option<Curve> {
        if self.still && cv.is_none() && !self.has_quarter_notes() {
            return None;
        }
        self.move_on(end, transport, cv)
    }

    fn move_on(&mut self, end: Flicks, transport: &Transport, cv: Option<Cv>) -> Option<Curve> {
        let over = self.move_to(self.moment_at(end, transport, cv), end);
        self.still = cv.is_none()
            && self.curve.is_none()
            && self.reading.is_still()
            && (!self.has_quarter_notes() || transport.has_steady_tempo(end));
        over
    }

    /// Computes the control step that ends at this time, while one CV after the other takes the
    /// place of what was there before, each by its share if it is not all there. The first of all is
    /// the base. The value goes in the unit in which CV moves it, so that a frequency falls as evenly
    /// as it rises.
    pub(crate) fn step_through(
        &mut self,
        end: Flicks,
        transport: &Transport,
        ways: impl Iterator<Item = (Option<Cv>, Option<f64>)>,
    ) -> Option<Curve> {
        // What takes no CV has only its base.
        let movement = self.movement.unwrap_or(Movement::Sum);
        let base = self.moment_at(end, transport, None);
        let moment = ways.fold(base, |moment, (cv, share)| {
            let next = self.moment_at(end, transport, cv);
            let Some(share) = share else {
                return next;
            };
            let cycles = moment.cycle.zip(next.cycle);
            Moment {
                value: blend(movement, [moment.value, next.value], share),
                cycle: cycles.map(|(from, to)| blend(movement, [from, to], share)),
                is_held: moment.is_held || next.is_held,
            }
        });
        self.still = false;
        self.move_to(moment, end)
    }

    fn move_to(&mut self, moment: Moment, end: Flicks) -> Option<Curve> {
        self.reading = Reading {
            before: self.reading.now,
            now: moment.value,
        };
        if let Some(musical) = &mut self.musical {
            musical.cycle = moment.cycle;
            musical.is_held = moment.is_held;
        }
        match &self.curve {
            Some(curve) if curve.is_over(end) => self.stop(end),
            _ => None,
        }
    }

    /// Whether it needs no further step until something is sent, or until the transport changes if it
    /// [has quarter notes](Self::has_quarter_notes). It never settles under CV.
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

    /// The length of one cycle at the end of the step that was computed last, for a rate that comes
    /// from one. It is in the range that the rate has in quarter notes.
    #[must_use]
    pub fn cycle(&self) -> Option<QuarterNotes> {
        self.musical.as_ref()?.cycle.map(QuarterNotes)
    }

    /// Whether the base stands in quarter notes, and the tempo has brought it beyond the range that it
    /// has in seconds or hertz. What CV does alone does not count.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.musical.as_ref().is_some_and(|musical| musical.is_held)
    }

    /// Whether its base stands in quarter notes and so follows the tempo.
    pub(crate) fn has_quarter_notes(&self) -> bool {
        let musical = self.musical.as_ref();
        musical.is_some_and(|musical| musical.has_base)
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

    fn moment_at(&self, time: Flicks, transport: &Transport, cv: Option<Cv>) -> Moment {
        let base = self.base_at(time);
        let Some(musical) = &self.musical else {
            // The base can come from another node, where the range was wider.
            return self.under(self.within(base), cv).into();
        };
        let needs_tempo = musical.has_base || matches!(cv, Some(Cv::Replaces(..)));
        let quarter_note = if needs_tempo {
            transport.quarter_note(time)
        } else {
            0.0
        };
        let base = if musical.has_base {
            let length = musical.within(base);
            Moment {
                value: musical.in_own_unit(length, quarter_note),
                cycle: musical.is_rate.then_some(length),
                is_held: false,
            }
        } else {
            self.within(base).into()
        };
        self.in_tempo(musical, base, quarter_note, cv)
    }

    /// What CV and the range make of the base of a time or a rate, while a quarter note lasts so many
    /// seconds.
    fn in_tempo(
        &self,
        musical: &Musical,
        base: Moment,
        quarter_note: f64,
        cv: Option<Cv>,
    ) -> Moment {
        let is_cycle = |unit| musical.is_rate && unit == Unit::QuarterNotes;
        match cv {
            Some(Cv::Replaces(number, unit)) if !number.is_nan() => {
                // Below no time at all there is nothing, and not another direction.
                let length = musical.within(number);
                let value = if unit == Unit::QuarterNotes {
                    musical.in_own_unit(length, quarter_note)
                } else {
                    number
                };
                Moment {
                    value: self.within(value),
                    cycle: is_cycle(unit).then_some(length),
                    is_held: false,
                }
            }
            Some(Cv::Moves(amount)) => {
                let value = Movement::Octaves.apply(base.value, amount);
                let shorter = |cycle| musical.within(Movement::Octaves.apply(cycle, -amount));
                self.held(base, value, base.cycle.map(shorter))
            }
            _ => self.held(base, base.value, base.cycle),
        }
    }

    /// Keeps a value within the range, to which CV may have moved it from this base.
    fn held(&self, base: Moment, value: f64, cycle: Option<f64>) -> Moment {
        let is_beyond = |value: f64| value < self.low || value > self.high;
        Moment {
            value: self.within(value),
            cycle,
            // A base in seconds or hertz is always in the range.
            is_held: is_beyond(base.value) && is_beyond(value),
        }
    }

    /// What CV makes of a base.
    fn under(&self, base: f64, cv: Option<Cv>) -> f64 {
        let value = match (cv, self.movement) {
            (Some(Cv::Replaces(value, _)), Some(_)) if !value.is_nan() => value,
            (Some(Cv::Moves(amount)), Some(movement)) => movement.apply(base, amount),
            _ => base,
        };
        self.within(value)
    }

    fn within(&self, value: f64) -> f64 {
        within(value, self.low, self.high)
    }
}

fn within(value: f64, low: f64, high: f64) -> f64 {
    // In this order, what is not a number ends at the lowest value. That takes a curve that was
    // checked for another parameter.
    math::min(math::max(value, low), high)
}

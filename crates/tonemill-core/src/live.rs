//! Values while they play: base, CV and range make one for each control step.
//!
//! This is the work of the audio side. Nothing here allocates or frees: a curve comes with its
//! memory, and whoever ends it gets it back.

use crate::curve::{Curve, TimedValue, blend};
use crate::parameter::{CheckedCurve, CheckedValue, Description, Kind, Reading};
use crate::past::{self, Past};
use crate::unit::{Movement, QuarterNotes, Unit};
use crate::{ControlStep, Flicks, Line, Transport, math};

/// What CV does to a parameter in one control step. What is not a number does nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cv {
    /// It is the value, in this unit. One in a unit that the parameter does not have does nothing. A
    /// time and a rate have two.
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
/// # let rate = SampleRate::new(48_000).expect("a valid rate");
/// # let tempo = Tempo::from_bpm(120).expect("not 0");
/// # let transport = Transport::new(rate, tempo, Meter::new(4, 4)?);
///
/// const CUTOFF: Key<Hertz> = Key::new("cutoff");
///
/// let range = Hertz(20.0)..=Hertz(20_000.0);
/// let text = "Sound above this gets quieter, so less is darker.";
/// let cutoff = Description::number(CUTOFF, text, range, Hertz(1000.0))?;
/// let parameters = Descriptions::parameters([cutoff])?;
///
/// // The control side checks a value, and the audio side plays it.
/// let first = parameters.check(CUTOFF.name(), 0, &Hertz(500.0).into())?;
/// # let cutoff = parameters.get("cutoff").expect("it is there");
/// let mut live = LiveValue::new(cutoff, first, Flicks::new(0), &transport);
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
    /// The unit in which it is read, and how CV moves it. `None` for what is not a number, which takes
    /// no CV.
    number: Option<(Unit, Movement)>,
    reading: Reading<f64>,
    /// Nothing moves, and nothing will before the base or the tempo changes or CV arrives.
    still: bool,
    /// `None` for what is neither a time nor a rate.
    musical: Option<Musical>,
    /// Whether it goes on from where another one was, and so has nothing to join.
    goes_on: bool,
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
#[derive(Debug, Clone, Copy, PartialEq)]
struct Moment {
    /// In seconds for a time, and in hertz for a rate.
    value: f64,
    /// In quarter notes.
    cycle: Option<f64>,
    /// Whether the tempo has brought it beyond the range.
    is_held: bool,
}

/// Where the base of a value stood at the end of a control step, for a node that hears the music
/// later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stand {
    base: Moment,
    /// How many seconds a quarter note lasted then, for a time and a rate.
    quarter_note: f64,
}

impl Stand {
    pub(crate) const VACANT: Self = Self {
        base: Moment {
            value: 0.0,
            cycle: None,
            is_held: false,
        },
        quarter_note: 0.0,
    };
}

impl Past<Stand> {
    /// What a gain is for somebody who hears the music later. What was before the step `since` counts
    /// as if it had stood where it was then.
    pub(crate) fn reading(
        &self,
        (number, step): (u64, ControlStep),
        lag: u64,
        since: u64,
    ) -> Reading<f64> {
        let stand = |number: u64| self.at(number.max(since)).unwrap_or(Stand::VACANT);
        let at = |number| match past::Moment::behind(number, lag, step.samples()) {
            past::Moment::AtEnd(of) => stand(of).base.value,
            past::Moment::Within(of, sample) => {
                let ends = [of - 1, of].map(|of| stand(of).base.value);
                Line::new(ends[0], ends[1], step).at(sample)
            }
        };
        Reading {
            before: at(number - 1),
            now: at(number),
        }
    }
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
    /// The parameter that is described, with its first value, as if it had stood there until this time.
    #[must_use]
    pub fn new(
        description: &Description,
        first: CheckedValue,
        time: Flicks,
        transport: &Transport,
    ) -> Self {
        let mut value = Self::waiting(description, first);
        value.start(time, transport, None);
        value
    }

    /// The same for a node that has not joined the graph yet. When it does, the value has to
    /// [start](Self::start): until then nobody knows how long a quarter note lasts.
    pub(crate) fn waiting(description: &Description, first: CheckedValue) -> Self {
        let kind = description.kind();
        let (low, high) = kind.range();
        let number = kind
            .numbers()
            .next()
            .and_then(|number| Some((number.unit, number.unit.movement(number.moved_by)?)));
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
            number,
            reading: Reading { before: now, now },
            still: false,
            musical,
            goes_on: false,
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
            number: None,
            reading: Reading {
                before: zero,
                now: zero,
            },
            still: true,
            musical: None,
            goes_on: false,
        }
    }

    /// Goes on from the last step that another one has computed.
    pub(crate) fn go_on_from(&mut self, other: &Self) {
        // Another range can be narrower.
        let now = self.within(other.reading.now);
        self.reading = Reading { before: now, now };
        self.still = false;
        self.goes_on = true;
    }

    /// Takes over the base of another one, with its curve. That one stands from this time on.
    pub(crate) fn take_base(&mut self, other: &mut Self, time: Flicks) {
        let begin = other.begin;
        self.curve = other.stop(time);
        self.begin = begin;
        self.still = false;
        if let (Some(musical), Some(other)) = (&mut self.musical, &other.musical) {
            musical.has_base = other.has_base;
        }
    }

    /// Stands where the base of another one is at a time. `false` if it does so already.
    pub(crate) fn stand_beside(&mut self, other: &Self, time: Flicks) -> bool {
        let base = other.base_at(time);
        let has_moved = self.begin.value.to_bits() != base.to_bits()
            || self.has_quarter_notes() != other.has_quarter_notes();
        if has_moved {
            self.begin.value = base;
            self.still = false;
            if let Some(musical) = &mut self.musical {
                musical.has_base = other.has_quarter_notes();
            }
        }
        has_moved
    }

    /// Lets this CV be there from the beginning, before the first step is computed.
    pub(crate) fn join(&mut self, cv: Option<Cv>) {
        if self.goes_on {
            return;
        }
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
        let base = self.moment_at(end, transport, None);
        let next = ways.map(|(cv, share)| (self.moment_at(end, transport, cv), share));
        let moment = self.go_through(base, next);
        self.still = false;
        self.move_to(moment, end)
    }

    /// Lets one after the other take the place of what was there before, each by its share if it is not
    /// all there.
    fn go_through(
        &self,
        first: Moment,
        next: impl Iterator<Item = (Moment, Option<f64>)>,
    ) -> Moment {
        // What takes no CV has only its base.
        let movement = self.number.map_or(Movement::Sum, |(_, movement)| movement);
        next.fold(first, |moment, (next, share)| {
            let Some(share) = share else {
                return next;
            };
            if self.number.is_none() {
                // There is nothing between two choices.
                return next;
            }
            let cycles = moment.cycle.zip(next.cycle);
            Moment {
                value: blend(movement, [moment.value, next.value], share),
                cycle: cycles.map(|(from, to)| blend(movement, [from, to], share)),
                is_held: moment.is_held || next.is_held,
            }
        })
    }

    /// Where the base stands at a time.
    pub(crate) fn stand(&self, time: Flicks, transport: &Transport) -> Stand {
        let quarter_note = match &self.musical {
            Some(_) => transport.quarter_note(time),
            None => 0.0,
        };
        Stand {
            base: self.based(time, quarter_note),
            quarter_note,
        }
    }

    /// The same as [`step_through`](Self::step_through) for a node that hears the music later. It
    /// follows from where the base stood by then.
    ///
    /// While an edit changes by how much later that is, there are several of these ways, each with its
    /// lag in samples and its share. Each has its own CV.
    pub(crate) fn step_behind<W>(
        &mut self,
        end: Flicks,
        past: &Past<Stand>,
        (number, step): (u64, ControlStep),
        lags: impl Iterator<Item = (u64, Option<f64>, W)>,
    ) -> Option<Curve>
    where
        W: Iterator<Item = (Option<Cv>, Option<f64>)>,
    {
        let ways = lags.map(|(lag, share, ways)| {
            let at = |cv| self.behind(past, (number, step), lag, cv);
            let next = ways.map(|(cv, share)| (at(cv), share));
            (self.go_through(at(None), next), share)
        });
        let moment = self.go_through(self.reading.now.into(), ways);
        self.still = false;
        self.move_to(moment, end)
    }

    /// What there is at the end of a control step for somebody who hears the music later. Between the
    /// ends of two steps the value goes in a straight line, as it does for all others.
    fn behind(
        &self,
        past: &Past<Stand>,
        (number, step): (u64, ControlStep),
        lag: u64,
        cv: Option<Cv>,
    ) -> Moment {
        let at = |number| {
            let stand = past.at(number).unwrap_or(Stand::VACANT);
            self.with(stand.base, stand.quarter_note, cv)
        };
        match past::Moment::behind(number, lag, step.samples()) {
            past::Moment::AtEnd(of) => at(of),
            past::Moment::Within(of, sample) => {
                let (before, next) = (at(of - 1), at(of));
                if self.number.is_none() || before == next {
                    return next;
                }
                let on_line = |from, to| Line::new(from, to, step).at(sample);
                let cycles = before.cycle.zip(next.cycle);
                Moment {
                    value: on_line(before.value, next.value),
                    cycle: cycles.map_or(next.cycle, |(from, to)| Some(on_line(from, to))),
                    is_held: before.is_held || next.is_held,
                }
            }
        }
    }

    /// Settles where it is, as neither its base nor anything else moves.
    pub(crate) fn settle(&mut self) {
        self.still = self.reading.is_still() && self.curve.is_none();
    }

    /// Whether it is a time or a rate, on which the tempo can act.
    pub(crate) const fn is_musical(&self) -> bool {
        self.musical.is_some()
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
    /// has in seconds or hertz. What CV does alone does not count, and neither does what is only
    /// rounded beyond it.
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
        let needs_tempo = self
            .musical
            .as_ref()
            .is_some_and(|musical| musical.has_base || matches!(cv, Some(Cv::Replaces(..))));
        let quarter_note = if needs_tempo {
            transport.quarter_note(time)
        } else {
            0.0
        };
        self.with(self.based(time, quarter_note), quarter_note, cv)
    }

    /// The base at a time, while a quarter note lasts so many seconds.
    fn based(&self, time: Flicks, quarter_note: f64) -> Moment {
        let base = self.base_at(time);
        match &self.musical {
            Some(musical) if musical.has_base => {
                let length = musical.within(base);
                Moment {
                    value: musical.in_own_unit(length, quarter_note),
                    cycle: musical.is_rate.then_some(length),
                    is_held: false,
                }
            }
            // The base can come from another node, where the range was wider.
            _ => self.within(base).into(),
        }
    }

    /// What CV and the range make of a base.
    fn with(&self, base: Moment, quarter_note: f64, cv: Option<Cv>) -> Moment {
        match &self.musical {
            Some(musical) => self.in_tempo(musical, base, quarter_note, cv),
            None => self.under(base.value, cv).into(),
        }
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
        let (value, cycle) = match cv {
            Some(Cv::Replaces(number, Unit::QuarterNotes)) if !number.is_nan() => {
                // Below no time at all there is nothing, and not another direction.
                let length = musical.within(number);
                let value = musical.in_own_unit(length, quarter_note);
                let cycle = musical.is_rate.then_some(length);
                return self.in_range(value, cycle, quarter_note);
            }
            Some(Cv::Replaces(number, unit)) if self.takes(number, unit) => {
                return self.within(number).into();
            }
            Some(Cv::Moves(amount)) => {
                // Twice as fast is half as long.
                let shorter = |cycle| Movement::Octaves.apply(cycle, -amount);
                (
                    Movement::Octaves.apply(base.value, amount),
                    base.cycle.map(shorter),
                )
            }
            _ => (base.value, base.cycle),
        };
        Moment {
            // A base in seconds or hertz is always in the range.
            is_held: self.is_beyond(base.value) && self.is_beyond(value),
            ..self.in_range(value, cycle, quarter_note)
        }
    }

    /// Keeps a value within the range, and lets a cycle last as long as the value says.
    fn in_range(&self, value: f64, cycle: Option<f64>, quarter_note: f64) -> Moment {
        let within = self.within(value);
        let cycle = cycle.map(|cycle| {
            let length = if self.is_beyond(value) {
                1.0 / (within * quarter_note)
            } else {
                cycle
            };
            // At 0 Hz it never ends, which is not a number.
            math::min(length, f64::MAX)
        });
        Moment {
            value: within,
            cycle,
            is_held: false,
        }
    }

    /// Whether a time or a rate is outside the range by more than it can be rounded.
    ///
    /// The end of the range, the length of a quarter note, the number of them, and what comes of these
    /// are each up to half a step of the last digit away from what they stand for. A value that lies
    /// on a limit can miss it by a few steps.
    fn is_beyond(&self, value: f64) -> bool {
        const ROUNDING: f64 = 4.0 * f64::EPSILON;
        value < self.low * (1.0 - ROUNDING) || value > self.high * (1.0 + ROUNDING)
    }

    /// Whether CV with this number and this unit can take the place of the base.
    fn takes(&self, number: f64, unit: Unit) -> bool {
        !number.is_nan() && self.number.is_some_and(|(own, _)| own == unit)
    }

    /// What CV makes of a base.
    fn under(&self, base: f64, cv: Option<Cv>) -> f64 {
        let value = match (cv, self.number) {
            (Some(Cv::Replaces(value, unit)), _) if self.takes(value, unit) => value,
            (Some(Cv::Moves(amount)), Some((_, movement))) => movement.apply(base, amount),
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

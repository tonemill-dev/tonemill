//! Tempo, also one that moves, and positions in quarter notes.

use std::num::NonZeroU32;
use std::ops::{Add, Sub};

use crate::Flicks;

/// The speed of the music, in thousandths of a quarter note per minute.
///
/// It counts quarter notes in every meter, as MIDI files do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tempo(NonZeroU32);

impl Tempo {
    /// A tempo in whole quarter notes per minute. `None` if it is 0 or above 4,294,967.
    #[must_use]
    pub const fn from_bpm(bpm: u32) -> Option<Self> {
        match bpm.checked_mul(1000) {
            Some(milli_bpm) => Self::from_milli_bpm(milli_bpm),
            None => None,
        }
    }

    /// A tempo in thousandths of a quarter note per minute. `None` if it is 0.
    #[must_use]
    pub const fn from_milli_bpm(milli_bpm: u32) -> Option<Self> {
        match NonZeroU32::new(milli_bpm) {
            Some(milli_bpm) => Some(Self(milli_bpm)),
            None => None,
        }
    }

    /// The tempo in thousandths of a quarter note per minute.
    #[must_use]
    pub const fn milli_bpm(self) -> u32 {
        self.0.get()
    }

    fn wide(self) -> i128 {
        self.0.get().into()
    }
}

/// A tempo that moves to another one in a straight line, and then stays there.
///
/// A tempo that stands still is one that has arrived: `TempoLine::from(tempo)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TempoLine {
    /// The tempo at the beginning.
    pub from: Tempo,
    /// The tempo at the end, and ever after.
    pub to: Tempo,
    /// How long the way takes. With 0, the tempo is `to` from the beginning.
    pub over: Flicks,
}

impl From<Tempo> for TempoLine {
    fn from(tempo: Tempo) -> Self {
        Self {
            from: tempo,
            to: tempo,
            over: Flicks::new(0),
        }
    }
}

impl TempoLine {
    /// The line that goes from one tempo to another while the music moves by a distance, such as some
    /// bars of a score. `None` if the distance is negative, or takes longer than a clock can count.
    ///
    /// The tempo still moves evenly over time, and so not evenly over the beats. The line is the
    /// shortest one in whole flicks under which the music moves this far.
    ///
    /// ```
    /// use tonemill_core::{Flicks, Position, Tempo, TempoLine};
    ///
    /// let [slow, fast] = [60, 120].map(|bpm| Tempo::from_bpm(bpm).expect("a tempo"));
    /// // The mean tempo is 90, so 90 quarter notes take a minute.
    /// let line = TempoLine::over_distance(slow, fast, Position::from_quarter_notes(90));
    /// assert_eq!(line.expect("a short way").over, Flicks::from_seconds(60));
    /// ```
    #[must_use]
    pub fn over_distance(from: Tempo, to: Tempo, distance: Position) -> Option<Self> {
        // Less than a flick would be rounded up to nothing.
        if distance < Position::ZERO {
            return None;
        }
        // The whole area under the line: see `steps`.
        let over = div_ceil(distance.0, from.wide() + to.wide());
        let over = Flicks::new(u64::try_from(over).ok()?);
        Some(Self { from, to, over })
    }

    /// The tempo after some time, to the nearest thousandth.
    #[expect(clippy::missing_panics_doc, reason = "it lies between two tempos")]
    #[must_use]
    pub fn tempo(self, elapsed: Flicks) -> Tempo {
        if self.has_arrived(elapsed) {
            return self.to;
        }
        let over = i128::from(self.over.get());
        let change = (self.to.wide() - self.from.wide()) * i128::from(elapsed.get());
        u32::try_from(self.from.wide() + (change + over / 2).div_euclid(over))
            .ok()
            .and_then(Tempo::from_milli_bpm)
            .expect("a value between two tempos is a tempo")
    }

    /// How many seconds a quarter note lasts after some time, at the tempo of that moment. It follows
    /// a tempo that moves without the steps of [`tempo`](Self::tempo).
    #[expect(
        clippy::cast_precision_loss,
        reason = "exact below 147 days, and close beyond"
    )]
    pub(crate) fn quarter_note(self, elapsed: Flicks) -> f64 {
        let [from, to] = [self.from, self.to].map(|tempo| f64::from(tempo.milli_bpm()));
        let milli_bpm = if self.has_arrived(elapsed) {
            to
        } else {
            from + (to - from) * (elapsed.get() as f64 / self.over.get() as f64)
        };
        60_000.0 / milli_bpm
    }

    /// Whether the tempo stands still after some time.
    pub(crate) fn has_arrived(self, elapsed: Flicks) -> bool {
        elapsed >= self.over
    }

    /// How many steps of a [`Position`] the music moves in this time: the area under the line,
    /// rounded down.
    ///
    /// Let the tempo go from `a` to `b` in the time `d`. A step is half a flick at a thousandth of a
    /// quarter note per minute, so the area up to `u <= d` is `2*a*u + (b - a)*u*u/d` steps. That is
    /// the same as
    ///
    /// ```text
    /// (a + b)*u + (a - b)*u*(d - u)/d
    /// ```
    ///
    /// where the second part is what a line has gained or lost against its mean tempo so far. At the
    /// end it is 0. So a whole line gives a whole number, and nothing adds up when many lines follow
    /// each other.
    ///
    /// Nothing overflows, whatever the tempos and times: `u*(d - u)` is at most `d*d/4 < 2^126`. If
    /// it is `q*d + r`, the second part is `(a - b)*q`, which is whole, and `(a - b)*r/d`, which is
    /// rounded. As `q <= u` and `r < d`, both products stay below 2^96, and the result below 2^98.
    ///
    /// Each flick adds at least two steps to the area, as no tempo is below 1. So the result still
    /// grows with each flick after rounding, and every distance has one first moment.
    pub(crate) fn steps(self, elapsed: Flicks) -> i128 {
        let (from, to) = (self.from.wide(), self.to.wide());
        let over = i128::from(self.over.get());
        let on_line = i128::from(elapsed.get()).min(over);
        let after = i128::from(elapsed.get()) - on_line;

        let product = on_line * (over - on_line);
        // Without a line the product is 0, and any divisor will do.
        let divisor = over.max(1);
        let (whole, rest) = (product / divisor, product % divisor);
        let gained = (from - to) * whole + ((from - to) * rest).div_euclid(divisor);
        (from + to) * on_line + gained + 2 * to * after
    }

    /// The first moment at which the music has moved this far. `None` if it is too far away.
    ///
    /// It asks [`steps`](Self::steps) and has no formula of its own, so both always agree.
    pub(crate) fn time(self, steps: i128) -> Option<Flicks> {
        let line = self.steps(self.over);
        if steps > line {
            let after = div_ceil(steps - line, 2 * self.to.wide());
            let time = i128::from(self.over.get()) + after;
            return u64::try_from(time).ok().map(Flicks::new);
        }
        let (mut low, mut high) = (0, self.over.get());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.steps(Flicks::new(middle)) < steps {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(Flicks::new(low))
    }
}

/// A place in the music, or a distance in it, measured in quarter notes, whatever the tempo.
///
/// It may be negative, as in a count-in. It is kept in steps so small that every tempo moves by a
/// whole number of them in each flick, so no rounding builds up, however long the music plays.
///
/// The range is more than 10^15 quarter notes in both directions. Sums that leave it stop at its
/// ends.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position(i128);

impl Position {
    /// The start of the music.
    pub const ZERO: Self = Self(0);

    /// The last position. The first one is as far away on the other side.
    pub const MAX: Self = Self(1 << 100);

    /// Steps in a quarter note: flicks in a minute, times the thousandths in which tempo is given,
    /// times two for the sake of [`TempoLine::steps`].
    pub(crate) const QUARTER: i128 = 2 * 60 * 1000 * Flicks::PER_SECOND as i128;

    /// Whole quarter notes.
    #[must_use]
    pub const fn from_quarter_notes(quarters: i32) -> Self {
        Self(quarters as i128 * Self::QUARTER)
    }

    /// Parts of a quarter note, such as the ticks of a MIDI file. `None` if they reach too far.
    ///
    /// What falls between two steps is rounded up, by far less than a flick.
    #[must_use]
    pub fn from_ticks(ticks: i64, in_a_quarter_note: NonZeroU32) -> Option<Self> {
        Self::from_steps(div_ceil(
            i128::from(ticks) * Self::QUARTER,
            in_a_quarter_note.get().into(),
        ))
    }

    /// The nearest number of quarter notes, for what need not be exact.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "the caller asks for it")]
    pub fn as_quarter_notes_f64(self) -> f64 {
        self.0 as f64 / Self::QUARTER as f64
    }

    pub(crate) fn from_steps(steps: i128) -> Option<Self> {
        let position = Self(steps);
        (position == Self::saturating(steps)).then_some(position)
    }

    pub(crate) fn saturating(steps: i128) -> Self {
        Self(steps.clamp(-Self::MAX.0, Self::MAX.0))
    }

    pub(crate) const fn steps(self) -> i128 {
        self.0
    }
}

impl Add for Position {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::saturating(self.0 + other.0)
    }
}

impl Sub for Position {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::saturating(self.0 - other.0)
    }
}

/// Rounds up, also below zero. The divisor has to be positive.
pub(crate) fn div_ceil(dividend: i128, divisor: i128) -> i128 {
    -(-dividend).div_euclid(divisor)
}

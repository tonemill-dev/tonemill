//! Where the music is at a time, and when it reaches a position.

use std::collections::VecDeque;
use std::ops::Range;

use crate::{Bars, Beat, ControlStep, Flicks, Position, SampleRate, Tempo, TempoLine};

/// The transport from one change to the next: from when the music is at which position, whether it
/// runs, its tempo and where the bars are.
///
/// It is a plain value, and the application, the core and every node ask the same one. An
/// application that plans ahead makes each value from the one before and keeps them in order:
///
/// ```
/// use tonemill_core::{Bars, Beat, Flicks, Meter, SampleRate, Tempo, TempoLine, Transport};
///
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let bars = Bars::from(Meter::new(4, 4)?);
/// let slow = Tempo::from_bpm(60).expect("not 0");
/// let fast = Tempo::from_bpm(120).expect("not 0");
///
/// let start = Transport::new(rate, slow, bars).started(Flicks::from_seconds(1));
/// let second_bar = bars.position(Beat { bar: 1, beat: 0 }).expect("in range");
/// let time = start.time(second_bar).expect("it runs");
/// assert_eq!(time, Flicks::from_seconds(5));
///
/// // From there, the music gets faster for four seconds, and then it stops.
/// let over = Flicks::from_seconds(4);
/// let faster = start.with_tempo(time, TempoLine { from: slow, to: fast, over });
/// let stop = faster.stopped(time + over);
///
/// // Each value has its beats up to the sample at which the next one begins to hold.
/// let mut clicks = Vec::new();
/// for pair in [start, faster, stop].windows(2) {
///     let next = pair[1].since().sample(rate);
///     clicks.extend(pair[0].beats(0..next).map(|(beat, _)| (beat.bar, beat.beat)));
/// }
/// let first_bar = [(0, 0), (0, 1), (0, 2), (0, 3)];
/// assert_eq!(clicks[..4], first_bar);
/// // The beat on which the music stops is not among them.
/// assert_eq!(clicks[4..], [(1, 0), (1, 1), (1, 2), (1, 3), (2, 0), (2, 1)]);
/// # Ok::<_, tonemill_core::MeterError>(())
/// ```
///
/// A change with a time before that of the last one counts as one at the same time.
///
/// # Which beats are heard
///
/// A value holds from the first sample that does not begin before its change, up to that of the next
/// change. What the music reaches after the last sample before a change belongs to the new value if
/// the music goes on, as the first sample to hear it is one of the new value. So each beat has one
/// value and one sample.
///
/// If the music jumps or stops there, no sample is left for such a beat, and neither value has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Transport {
    /// The value needs it to know which positions no sample has heard yet when it begins.
    rate: SampleRate,
    since: Flicks,
    /// The first position that belongs to this value. At `since` the music can already be further.
    first: Position,
    running: bool,
    /// When the tempo line begins. That is before `since` if the last change left it alone.
    line_start: Flicks,
    line: TempoLine,
    /// The steps to add to those of the line. If the music stands still, its position.
    offset: i128,
    bars: Bars,
}

impl Transport {
    /// Music that stands still at position 0, from the start of the clock, in a session with this
    /// rate.
    #[must_use]
    pub fn new(rate: SampleRate, tempo: impl Into<TempoLine>, bars: impl Into<Bars>) -> Self {
        Self {
            rate,
            since: Flicks::ZERO,
            first: Position::ZERO,
            running: false,
            line_start: Flicks::ZERO,
            line: tempo.into(),
            offset: 0,
            bars: bars.into(),
        }
    }

    /// The music runs from this time on.
    #[must_use]
    pub fn started(self, time: Flicks) -> Self {
        let next = self.changed(time);
        Self {
            running: true,
            ..next
        }
        .at(next.position(time))
    }

    /// The music stands still from this time on. Its tempo stays known, and keeps moving if it was
    /// on its way.
    #[must_use]
    pub fn stopped(self, time: Flicks) -> Self {
        let next = self.changed(time);
        let just_before = next.since.get().checked_sub(1).map(Flicks::new);
        Self {
            running: false,
            // What it has reached is gone, heard or not. Only what comes at the time of the stop
            // itself is still ahead, and sounds when the music goes on.
            first: self.first_after(just_before),
            ..next
        }
        .at(next.position(time))
    }

    /// The music jumps to a position at this time, and runs on or stands still as before.
    #[must_use]
    pub fn moved_to(self, time: Flicks, position: Position) -> Self {
        Self {
            first: position,
            ..self.changed(time)
        }
        .at(position)
    }

    /// The music has another tempo from this time on.
    #[must_use]
    pub fn with_tempo(self, time: Flicks, tempo: impl Into<TempoLine>) -> Self {
        let next = self.changed(time);
        Self {
            line_start: next.since,
            line: tempo.into(),
            ..next
        }
        .at(next.position(time))
    }

    /// The music has other bars from this time on. A tempo on its way moves on as before.
    #[must_use]
    pub fn with_bars(self, time: Flicks, bars: impl Into<Bars>) -> Self {
        Self {
            bars: bars.into(),
            ..self.changed(time)
        }
    }

    /// The time of the last change. The value holds from here on, and answers for any earlier time
    /// as for this one.
    #[must_use]
    pub const fn since(self) -> Flicks {
        self.since
    }

    /// The rate of the session.
    #[must_use]
    pub const fn rate(self) -> SampleRate {
        self.rate
    }

    /// The first position that belongs to this value. While the music runs, it reaches this one and
    /// all later ones, and all earlier ones are past.
    #[must_use]
    pub const fn first_position(self) -> Position {
        self.first
    }

    /// Whether the music runs.
    #[must_use]
    pub const fn is_running(self) -> bool {
        self.running
    }

    /// Where the bars are.
    #[must_use]
    pub const fn bars(self) -> Bars {
        self.bars
    }

    /// The tempo at a time, also while the music stands still.
    #[must_use]
    pub fn tempo(self, time: Flicks) -> Tempo {
        self.line.tempo(self.on_line(time))
    }

    /// How many seconds a quarter note lasts at a time, also while the music stands still.
    pub(crate) fn quarter_note(&self, time: Flicks) -> f64 {
        self.line.quarter_note(self.on_line(time))
    }

    /// Whether the tempo stays as it is from a time on.
    pub(crate) fn has_steady_tempo(&self, time: Flicks) -> bool {
        self.line.has_arrived(self.on_line(time))
    }

    /// The same for somebody who hears the music later by so much time.
    fn later(self, by: Flicks) -> Self {
        Self {
            since: self.since + by,
            line_start: self.line_start + by,
            ..self
        }
    }

    /// The position of the music at a time.
    #[must_use]
    pub fn position(self, time: Flicks) -> Position {
        Position::saturating(self.offset + self.moved(time))
    }

    /// The beat in progress at a time.
    #[must_use]
    pub fn beat(self, time: Flicks) -> Beat {
        self.bars.beat(self.position(time))
    }

    /// The first time at which the music has reached a position.
    ///
    /// `None` if it never does under this value: the music stands still, the position is before the
    /// [first one](Self::first_position), or the clock cannot count so far. From the first position
    /// on, `None` for one position means `None` for all later ones.
    ///
    /// While the tempo moves, this takes some 60 times as long as [`position`](Self::position). A
    /// node that waits for something compares positions first, as [`beats`](Self::beats) does.
    #[must_use]
    pub fn time(self, position: Position) -> Option<Flicks> {
        if !self.running || position < self.first {
            return None;
        }
        let on_line = self.line.time(position.steps() - self.offset)?;
        let time = self.line_start.get().checked_add(on_line.get())?;
        Some(self.since.max(Flicks::new(time)))
    }

    /// The beats that are heard at these samples of the clock under this value, each with its
    /// sample.
    ///
    /// An application asks for all samples before the next change, and a node for those of the
    /// piece that it computes. Both get the same beats.
    pub fn beats(self, samples: Range<u64>) -> impl Iterator<Item = (Beat, u64)> {
        let last = samples.end.checked_sub(1);
        let reached = last.map(|last| self.position(Flicks::from_sample(last, self.rate)));
        self.bars
            .beats_from(self.first_after(self.before_sample(samples.start)))
            // Cheap, and it leaves out the search for a beat that is still to come.
            .take_while(move |(_, position)| Some(*position) <= reached)
            .map_while(move |(beat, position)| Some((beat, self.time(position)?.sample(self.rate))))
            .take_while(move |(_, sample)| *sample < samples.end)
    }

    /// The same value for a later time, from which a change begins. Changes come in order, so an
    /// earlier time counts as that of the last change.
    fn changed(self, time: Flicks) -> Self {
        let since = self.since.max(time);
        Self {
            since,
            first: self.first_after(self.before_sample(since.sample(self.rate))),
            ..self
        }
    }

    /// The time of the sample before this one, if there is one.
    fn before_sample(self, sample: u64) -> Option<Flicks> {
        let before = sample.checked_sub(1)?;
        Some(Flicks::from_sample(before, self.rate))
    }

    /// The first position that the music has not reached at a time. Without a time, nothing has
    /// happened yet.
    fn first_after(self, time: Option<Flicks>) -> Position {
        match time {
            Some(time) if self.running && time >= self.since => {
                Position::saturating(self.position(time).steps() + 1)
            }
            _ => self.first,
        }
    }

    /// The same value with the music at this position at the time of the change.
    fn at(self, position: Position) -> Self {
        Self {
            offset: position.steps() - self.moved(self.since),
            ..self
        }
    }

    /// Steps since the beginning of the tempo line, or 0 while the music stands still.
    fn moved(self, time: Flicks) -> i128 {
        if self.running {
            self.line.steps(self.on_line(time))
        } else {
            0
        }
    }

    fn on_line(self, time: Flicks) -> Flicks {
        Flicks::new(self.since.max(time).get() - self.line_start.get())
    }
}

/// A transport that holds from a sample on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TransportChange {
    /// The sample on the clock.
    pub sample: u64,
    /// What holds from there on.
    pub transport: Transport,
    /// Whether the music jumps there: its position is not the one that it would have had without
    /// the change. A start, a stop and another tempo or meter are no jumps, unless they come late.
    pub is_jump: bool,
}

/// The transport during one stretch, as a node sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Transports<'a> {
    /// What holds at the first sample.
    pub at_start: Transport,
    /// The changes within the stretch, in the order of time and at most one for each sample. One at
    /// the first sample is among them, so that a node learns whether it is a jump.
    pub changes: &'a [TransportChange],
}

impl Transports<'_> {
    /// What holds at the last sample.
    #[must_use]
    pub fn at_end(&self) -> &Transport {
        self.changes
            .last()
            .map_or(&self.at_start, |last| &last.transport)
    }
}

/// The transport during one control step, as the audio side keeps it.
///
/// It decides at which sample a change applies, and whether that is a jump. Nothing here allocates
/// once it is made.
#[derive(Debug, PartialEq)]
pub struct TransportBuffer {
    step: ControlStep,
    /// The first sample of the control step.
    first: u64,
    /// What holds before the changes.
    before: Transport,
    /// At most one for each sample, for which there is room.
    changes: Vec<TransportChange>,
}

impl TransportBuffer {
    /// The control step at the start of the clock, with a transport that holds before it.
    #[must_use]
    pub fn new(step: ControlStep, transport: Transport) -> Self {
        Self {
            step,
            first: 0,
            before: transport,
            changes: Vec::with_capacity(step.samples()),
        }
    }

    /// Goes on to the control step that begins at this sample.
    pub fn next_step(&mut self, first: u64) {
        self.before = self.present();
        self.changes.clear();
        self.first = first;
    }

    /// Goes on to the control step that begins at this sample, in which this transport holds.
    pub(crate) fn stand(&mut self, first: u64, transport: Transport) {
        self.next_step(first);
        self.before = transport;
    }

    /// The changes of the control step.
    pub(crate) fn changes(&self) -> &[TransportChange] {
        &self.changes
    }

    /// What holds after all changes so far.
    #[must_use]
    pub fn present(&self) -> Transport {
        self.changes
            .last()
            .map_or(self.before, |last| last.transport)
    }

    /// Applies a change whose time lies in this control step, after all that were applied before.
    ///
    /// One that comes too late applies at once and counts as if it had been on time: the music is
    /// already further on. One for a later step applies at the last sample of this one.
    pub fn change(&mut self, transport: Transport) {
        let before = self.present();
        let earliest = self.changes.last().map_or(self.first, |last| last.sample);
        let end = self.first.saturating_add(self.step.samples() as u64 - 1);
        let on_time = transport.since.sample(transport.rate);
        // So there is never more than one change for each sample of the step.
        let sample = on_time.max(earliest).min(end);

        // Where the old and the new music meet: at the change, or at the sample if it comes late.
        let meeting = if on_time < sample {
            Flicks::from_sample(sample, transport.rate)
        } else {
            transport.since
        };
        let mut change = TransportChange {
            sample,
            transport,
            is_jump: before.position(meeting) != transport.position(meeting),
        };
        if let Some(last) = self.changes.last_mut().filter(|last| last.sample == sample) {
            change.is_jump |= last.is_jump;
            *last = change;
        } else {
            self.changes.push(change);
        }
    }

    /// The transport during a stretch: these samples of the control step, counted from its start.
    #[must_use]
    pub fn read(&self, frames: Range<usize>) -> Transports<'_> {
        let before = |frame: usize| {
            let sample = self.first.saturating_add(frame as u64);
            self.changes
                .partition_point(|change| change.sample < sample)
        };
        let (from, to) = (before(frames.start), before(frames.end));
        let held = before(frames.start.saturating_add(1)).checked_sub(1);
        Transports {
            at_start: held.map_or(self.before, |last| self.changes[last].transport),
            changes: &self.changes[from..to],
        }
    }
}

/// The last changes of the transport, for nodes that hear the music later.
#[derive(Debug)]
pub(crate) struct TransportPast {
    /// What held before the oldest one.
    before: Transport,
    /// In the order of time.
    changes: VecDeque<TransportChange>,
    /// The last sample at which a node may hear early what holds after a change that was skipped.
    pub(crate) early_until: u64,
}

/// From when a node hears the music by how much later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LagSpan {
    /// In samples.
    pub(crate) samples: u64,
    /// Its first sample.
    pub(crate) begin: u64,
    /// If the node comes only there, the sample from which on it runs. Until it begins, the music
    /// stands still for it where it was then.
    pub(crate) stands_from: Option<u64>,
}

impl TransportPast {
    /// So many changes are kept. If there are more of them on the way through the latency of a graph,
    /// the oldest ones are skipped: nodes hear early what holds after them.
    const MOST: usize = 256;

    pub(crate) fn new(transport: Transport) -> Self {
        Self {
            before: transport,
            changes: VecDeque::with_capacity(Self::MOST),
            early_until: 0,
        }
    }

    /// Keeps the changes of the control step that begins at this sample, and says how many others found
    /// no room any more before everybody has heard them. Nobody hears the music later than by this lag.
    pub(crate) fn keep(&mut self, changes: &[TransportChange], start: u64, lag: u64) -> u64 {
        let mut skipped = 0;
        for change in changes {
            if self.changes.len() == Self::MOST {
                if let Some(oldest) = self.changes.pop_front() {
                    let heard = oldest.sample + lag;
                    if lag > 0 && heard >= start {
                        skipped += 1;
                        self.early_until = heard;
                    }
                    self.before = oldest.transport;
                }
            }
            self.changes.push_back(*change);
        }
        skipped
    }

    /// The changes after a sample, or all. The first of them is the one with this place.
    fn first_after(&self, sample: Option<u64>) -> usize {
        sample.map_or(0, |sample| {
            self.changes
                .partition_point(|change| change.sample <= sample)
        })
    }

    /// What holds at a sample. Without one, what did before the start of the clock.
    fn at(&self, sample: Option<u64>) -> Transport {
        let last = self.first_after(sample).checked_sub(1);
        last.map_or(self.before, |last| self.changes[last].transport)
    }

    /// Finds out what the transport is, in the control step that begins at this sample, for a node
    /// that hears the music later. Each lag takes the place of the one before it. If the node has
    /// gone at a sample, the music stands still for it from there on.
    pub(crate) fn shift(
        &self,
        lags: &(impl Iterator<Item = LagSpan> + Clone),
        gone: Option<u64>,
        start: u64,
        shifted: &mut TransportBuffer,
    ) {
        let end = start.saturating_add(shifted.step.samples() as u64);
        let time = |sample| Flicks::from_sample(sample, self.before.rate);
        // The last one that has begun, or the first one of all.
        let active = |sample: u64| {
            lags.clone()
                .reduce(|found, lag| if lag.begin <= sample { lag } else { found })
        };
        let of = |lag: LagSpan, sample: Option<u64>| {
            let sample = sample.and_then(|sample| sample.checked_sub(lag.samples));
            self.at(sample).later(time(lag.samples))
        };
        let at = |sample: Option<u64>| {
            let lag = active(sample.unwrap_or(0));
            let Some(lag) = lag else {
                return self.at(sample);
            };
            match lag.stands_from {
                Some(from) if sample.is_none_or(|sample| sample < lag.begin) => {
                    of(lag, Some(from)).stopped(time(from))
                }
                _ => of(lag, sample),
            }
        };
        let gone = gone.unwrap_or(u64::MAX);
        let last_before = start.checked_sub(1);
        shifted.first = start;
        shifted.changes.clear();
        debug_assert!(gone >= start, "from then on it stands");
        shifted.before = at(last_before);
        // The samples at which anything changes.
        let mut next = start;
        while next < end.min(gone) {
            let sample = next;
            let stands = |lag: &LagSpan| lag.stands_from.is_some() && sample < lag.begin;
            let hears = active(sample).filter(|lag| !stands(lag));
            let change = hears.and_then(|lag| {
                let own = sample.checked_sub(lag.samples)?;
                let found = self.first_after(own.checked_sub(1));
                self.changes.get(found).filter(|found| found.sample == own)
            });
            let begins = lags.clone().any(|lag| lag.begin == sample);
            if begins && sample > 0 || change.is_some() {
                let (transport, before) = (at(Some(sample)), shifted.present());
                let jumps = before.position(time(sample)) != transport.position(time(sample));
                let is_jump = change.is_some_and(|change| change.is_jump) || begins && jumps;
                shifted.changes.push(TransportChange {
                    sample,
                    transport,
                    is_jump,
                });
            }
            next = self.next_change(lags.clone(), sample).unwrap_or(end);
        }
        let present = shifted.present();
        if gone < end && present.is_running() {
            shifted.changes.push(TransportChange {
                sample: gone,
                transport: present.stopped(time(gone)),
                is_jump: false,
            });
        }
    }

    /// The next sample after this one at which something can change under one of the lags.
    fn next_change(&self, lags: impl Iterator<Item = LagSpan>, sample: u64) -> Option<u64> {
        let next = lags.flat_map(|lag| {
            let begin = (lag.begin > sample).then_some(lag.begin);
            let own = sample.checked_sub(lag.samples);
            let change = self.changes.get(self.first_after(own));
            let change = change.map(|change| change.sample + lag.samples);
            [begin, change]
        });
        next.flatten().min()
    }
}

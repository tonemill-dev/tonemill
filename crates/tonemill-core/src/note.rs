//! Notes, their changes, and chords.

use std::fmt;

use crate::{ControlStep, Flicks, SampleRate, math};

/// Names a note from its start to its end. Whoever sends notes chooses the numbers. The same number
/// from another [origin](NoteOrigin) names another note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(pub u64);

/// The pitch of a note in semitones, of which 69 is 440 Hz, as in MIDI. A fraction lies between
/// two keys, so any tuning can be played.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Pitch(f64);

impl Pitch {
    /// A pitch from -1000 to 1000. `None` if it lies outside, far from all that can be heard, or is
    /// not a number.
    #[must_use]
    pub const fn new(semitones: f64) -> Option<Self> {
        if -1000.0 <= semitones && semitones <= 1000.0 {
            Some(Self(semitones))
        } else {
            None
        }
    }

    /// The pitch in semitones.
    #[must_use]
    pub const fn semitones(self) -> f64 {
        self.0
    }

    /// The frequency in hertz.
    #[must_use]
    pub fn hertz(self) -> f64 {
        440.0 * math::semitones_to_ratio(self.0 - 69.0)
    }
}

/// How hard a note is struck or pressed, or how far something else about it goes, from 0 to 1.
#[derive(Debug, Default, Clone, Copy, PartialEq, PartialOrd)]
pub struct Amount(f64);

impl Amount {
    /// Nothing.
    pub const ZERO: Self = Self(0.0);
    /// The middle.
    pub const HALF: Self = Self(0.5);
    /// As much as there can be.
    pub const ONE: Self = Self(1.0);

    /// `None` if the amount lies outside 0 to 1 or is not a number.
    #[must_use]
    pub const fn new(amount: f64) -> Option<Self> {
        if 0.0 <= amount && amount <= 1.0 {
            Some(Self(amount))
        } else {
            None
        }
    }

    /// The nearest amount. It is 0 for what is not a number.
    #[must_use]
    pub fn clamped(amount: f64) -> Self {
        if amount > 1.0 {
            Self::ONE
        } else if amount > 0.0 {
            Self(amount)
        } else {
            Self::ZERO
        }
    }

    /// The amount behind a gain, which again goes from 0 to 1.
    #[must_use]
    pub fn scaled(self, gain: f64) -> Self {
        Self::clamped(self.0 * gain)
    }

    /// The amount as a number.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

/// A pitch without its octave: from 0 up to, but not including, 12 semitones above C.
#[derive(Debug, Default, Clone, Copy, PartialEq, PartialOrd)]
pub struct PitchClass(f64);

impl From<Pitch> for PitchClass {
    fn from(pitch: Pitch) -> Self {
        let semitones = pitch.0.rem_euclid(12.0);
        // Just below an octave, the result can be rounded up to 12.
        Self(if semitones < 12.0 { semitones } else { 0.0 })
    }
}

impl PitchClass {
    /// Semitones above C.
    #[must_use]
    pub const fn semitones(self) -> f64 {
        self.0
    }
}

/// A root and a set of pitches without octaves. A scale is one as well.
///
/// The root need not be among the pitches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chord {
    root: PitchClass,
    /// In rising order. The places after `count` hold 0.
    pitches: [PitchClass; Self::MOST],
    count: usize,
}

impl Chord {
    /// The most pitches that a chord can have.
    pub const MOST: usize = 12;

    /// A chord of these pitches. Their order does not matter, and neither do repeated ones.
    ///
    /// # Errors
    ///
    /// If there are more than [`MOST`](Self::MOST) different pitches.
    pub fn new(
        root: PitchClass,
        pitches: impl IntoIterator<Item = PitchClass>,
    ) -> Result<Self, ChordError> {
        let mut chord = Self {
            root,
            pitches: [PitchClass::default(); Self::MOST],
            count: 0,
        };
        for pitch in pitches {
            if chord.pitches().contains(&pitch) {
                continue;
            }
            if chord.count == Self::MOST {
                return Err(ChordError::TooManyPitches);
            }
            let place = chord.pitches().partition_point(|other| *other < pitch);
            chord.pitches[place..=chord.count].rotate_right(1);
            chord.pitches[place] = pitch;
            chord.count += 1;
        }
        Ok(chord)
    }

    /// The root.
    #[must_use]
    pub const fn root(&self) -> PitchClass {
        self.root
    }

    /// The pitches, each once and in rising order.
    #[must_use]
    pub fn pitches(&self) -> &[PitchClass] {
        &self.pitches[..self.count]
    }
}

/// Why a list of pitches is no [`Chord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChordError {
    /// There are more different pitches than [`Chord::MOST`].
    TooManyPitches,
}

impl fmt::Display for ChordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyPitches => {
                write!(
                    f,
                    "a chord with more than {} different pitches",
                    Chord::MOST
                )
            }
        }
    }
}

impl std::error::Error for ChordError {}

/// Something that a note signal says, and the sample at which it happens. Two are equal if all that is
/// to be seen of them is.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct NoteEvent {
    /// The sample on the clock.
    pub sample: u64,
    /// What happens.
    pub action: NoteAction,
    /// How it came to the node that reads it. The graph fills this in, and who sends an event
    /// leaves it alone.
    pub origin: NoteOrigin,
    /// How many samples later than in the music it comes, as all latency before it adds up.
    pub(crate) late: u64,
}

impl PartialEq for NoteEvent {
    fn eq(&self, other: &Self) -> bool {
        let seen = |event: &Self| (event.sample, event.action, event.origin);
        seen(self) == seen(other)
    }
}

impl NoteEvent {
    /// An event to send.
    #[must_use]
    pub const fn new(sample: u64, action: NoteAction) -> Self {
        Self {
            sample,
            action,
            origin: NoteOrigin::Application,
            late: 0,
        }
    }

    /// The same so many samples later, for somebody who hears the music later. With a chord, the time
    /// at which the next one begins moves along.
    ///
    /// A node with [latency](crate::node::NodeDescription::with_latency) gives each event like this.
    #[must_use]
    pub fn later(self, samples: u64, rate: SampleRate) -> Self {
        if samples == 0 {
            return self;
        }
        let mut event = Self {
            sample: self.sample.saturating_add(samples),
            late: self.late.saturating_add(samples),
            ..self
        };
        if let NoteAction::Chord {
            next: Some((_, time)),
            ..
        } = &mut event.action
        {
            *time = *time + Flicks::from_sample(samples, rate);
        }
        event
    }

    /// The event behind an edge, whose gain scales how hard notes are struck.
    pub(crate) fn through(self, origin: NoteOrigin, gain: f64) -> Self {
        let mut event = Self { origin, ..self };
        if let NoteAction::Start { velocity, .. } = &mut event.action {
            *velocity = velocity.scaled(gain);
        }
        event
    }
}

/// How an event came to the node that reads it.
///
/// Notes from different origins have nothing to do with each other, even if their ids are the same.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoteOrigin {
    /// The application sent it to the node.
    #[default]
    Application,
    /// It came through a note input. [`Place::origin`](crate::node::Place::origin) says which.
    Input {
        /// The place of the input among those for notes, counted from 0.
        input: u16,
        /// The number that the application chose, if the input repeats, and 0 otherwise.
        number: u32,
    },
}

/// What a note signal says. A change or an end for a note that does not sound has no effect.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "a chord in a box could not be copied on the audio side"
)]
pub enum NoteAction {
    /// A note starts, with pressure 0 and timbre 0.5. If one with this id sounds, that one ends.
    Start {
        /// The name of the note.
        id: NoteId,
        /// Its pitch.
        pitch: Pitch,
        /// How hard it is struck.
        velocity: Amount,
    },
    /// Something about a note changes in a straight line.
    Change {
        /// The name of the note.
        id: NoteId,
        /// What changes, and to what.
        to: NoteChange,
        /// How long the way takes. It is never shorter than a control step, but for a change of
        /// length 0 at the start of the note, which holds from the first sample.
        over: Flicks,
    },
    /// A note is released.
    End {
        /// The name of the note.
        id: NoteId,
        /// How fast it is released.
        velocity: Amount,
    },
    /// The harmony from here on.
    Chord {
        /// The chord that begins here.
        present: Chord,
        /// The one after it and the time at which that begins, if they are known.
        next: Option<(Chord, Flicks)>,
    },
    /// Every note from the same origin ends, as if released.
    AllEnd,
}

/// A value of a note that can change while it sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum NoteChange {
    /// To another pitch.
    Pitch(Pitch),
    /// How hard the key is pressed.
    Pressure(Amount),
    /// What an instrument makes of it. 0.5 is neutral.
    Timbre(Amount),
}

/// Memory for the events of one note output during one control step, in the order of time.
///
/// It takes a fixed number of events. When it is full, a further one is dropped and counted. But
/// no note may hang because its end was lost: from then on there is one [`NoteAction::AllEnd`], at
/// the latest of the ends that found no room.
///
/// The [origin](NoteEvent::origin) of an event is forgotten here, so a node can hand on what it has
/// heard. For those who read this output, it comes through their own input.
#[derive(Debug, PartialEq)]
pub struct NoteBuffer {
    /// With room for one more than `most`, so that it never grows.
    events: Vec<NoteEvent>,
    most: usize,
    /// The place of the event that ends all, instead of ends that found no room.
    end_of_all: Option<usize>,
    dropped: usize,
    /// Events that were given for samples of other stretches.
    misplaced: usize,
}

impl NoteBuffer {
    /// Room for so many events.
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            events: Vec::with_capacity(most + 1),
            most,
            end_of_all: None,
            dropped: 0,
            misplaced: 0,
        }
    }

    /// Adds an event. Of several at the same sample, the one that was added first comes first.
    pub fn push(&mut self, event: NoteEvent) {
        let event = NoteEvent::new(event.sample, event.action);
        if self.events.len() < self.most {
            self.insert(&event);
            return;
        }
        self.dropped += 1;
        if let NoteAction::End { .. } | NoteAction::AllEnd = event.action {
            // While the buffer is full nothing else is inserted, so the place is still right.
            let sample = match self.end_of_all {
                Some(place) => self.events.remove(place).sample.max(event.sample),
                None => event.sample,
            };
            self.end_of_all = Some(self.insert(&NoteEvent::new(sample, NoteAction::AllEnd)));
        }
    }

    /// Adds an event that a node gives in these samples. One for another sample comes at the nearest
    /// one, so that no end of a note is lost.
    pub(crate) fn push_within(&mut self, [first, last]: [u64; 2], event: &NoteEvent) {
        let sample = event.sample.clamp(first, last);
        self.misplaced += usize::from(sample != event.sample);
        self.push(NoteEvent::new(sample, event.action));
    }

    /// Events since the last [`clear`](Self::clear) that did not come at their own samples.
    pub(crate) const fn misplaced(&self) -> usize {
        self.misplaced
    }

    fn insert(&mut self, event: &NoteEvent) -> usize {
        let place = self
            .events
            .partition_point(|other| other.sample <= event.sample);
        self.events.insert(place, *event);
        place
    }

    /// Says of each event how many samples later than in the music it comes.
    pub(crate) fn set_late(&mut self, late: impl Fn(u64) -> u64) {
        for event in &mut self.events {
            event.late = late(event.sample);
        }
    }

    /// All events, in the order of time.
    #[must_use]
    pub fn events(&self) -> &[NoteEvent] {
        &self.events
    }

    /// Events since the last [`clear`](Self::clear) that found no room.
    #[must_use]
    pub const fn dropped(&self) -> usize {
        self.dropped
    }

    /// Makes room for the next control step.
    pub fn clear(&mut self) {
        self.events.clear();
        self.end_of_all = None;
        self.dropped = 0;
        self.misplaced = 0;
    }
}

/// A note that sounds, and what becomes of it with each event.
///
/// The voices of an instrument hold one each, so that all instruments follow the same rules:
///
/// 1. Every note that sounds [hears](Self::hear) each event, in their order.
/// 2. If the event is a start, a [new note](Self::start) begins after that.
///
/// A note reacts only to events from its own [origin](NoteOrigin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    id: NoteId,
    origin: NoteOrigin,
    velocity: Amount,
    start: u64,
    /// How many samples later than in the music it starts.
    late: u64,
    pitch: Way,
    pressure: Way,
    timbre: Way,
}

impl Note {
    /// The note that starts with an event, if one does.
    #[must_use]
    pub fn start(event: &NoteEvent) -> Option<Self> {
        let NoteAction::Start {
            id,
            pitch,
            velocity,
        } = event.action
        else {
            return None;
        };
        Some(Self {
            id,
            origin: event.origin,
            velocity,
            start: event.sample,
            late: event.late,
            pitch: Way::still(pitch.0),
            pressure: Way::still(Amount::ZERO.0),
            timbre: Way::still(Amount::HALF.0),
        })
    }

    /// Applies an event to the note. If the note ends with it, the answer is how fast it is
    /// released: 0.5 unless the event says so.
    #[must_use = "the note has ended if this is `Some`"]
    pub fn hear(
        &mut self,
        event: &NoteEvent,
        rate: SampleRate,
        step: ControlStep,
    ) -> Option<Amount> {
        if event.origin != self.origin {
            return None;
        }
        match event.action {
            NoteAction::End { id, velocity } if id == self.id => Some(velocity),
            NoteAction::Start { id, .. } if id == self.id => Some(Amount::HALF),
            NoteAction::AllEnd => Some(Amount::HALF),
            NoteAction::Change { id, to, over } if id == self.id => {
                let at_once = over == Flicks::ZERO && event.sample == self.start;
                let samples = if at_once {
                    0
                } else {
                    over.sample(rate).max(step.samples() as u64)
                };
                let (way, to) = match to {
                    NoteChange::Pitch(pitch) => (&mut self.pitch, pitch.0),
                    NoteChange::Pressure(amount) => (&mut self.pressure, amount.0),
                    NoteChange::Timbre(amount) => (&mut self.timbre, amount.0),
                };
                way.go(to, event.sample, samples);
                None
            }
            _ => None,
        }
    }

    /// What tells it from every other note that a node hears, for its [chance](crate::chance::Chance):
    /// where it came from, its id and its first sample in the music. That is before all latency, so
    /// that a node with latency before an instrument changes nothing in its notes.
    pub(crate) fn names(&self) -> [u64; 3] {
        // Each origin has a number of its own, far above those by which a node calls its own things.
        let origin = match self.origin {
            NoteOrigin::Application => 1 << 48,
            NoteOrigin::Input { input, number } => {
                1 << 49 | u64::from(input) << 32 | u64::from(number)
            }
        };
        [origin, self.id.0, self.start.saturating_sub(self.late)]
    }

    /// The name of the note.
    #[must_use]
    pub const fn id(&self) -> NoteId {
        self.id
    }

    /// How hard the note was struck.
    #[must_use]
    pub const fn velocity(&self) -> Amount {
        self.velocity
    }

    /// The pitch at a sample.
    #[must_use]
    pub fn pitch(&self, sample: u64) -> Pitch {
        Pitch(self.pitch.at(sample))
    }

    /// The pressure at a sample.
    #[must_use]
    pub fn pressure(&self, sample: u64) -> Amount {
        Amount::clamped(self.pressure.at(sample))
    }

    /// The timbre at a sample.
    #[must_use]
    pub fn timbre(&self, sample: u64) -> Amount {
        Amount::clamped(self.timbre.at(sample))
    }
}

/// A straight line from one value to another. Each value follows from its sample alone.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Way {
    from: f64,
    to: f64,
    start: u64,
    samples: u64,
}

impl Way {
    const fn still(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: 0,
            samples: 0,
        }
    }

    /// Leaves for another value from where it stands.
    fn go(&mut self, to: f64, start: u64, samples: u64) {
        *self = Self {
            from: self.at(start),
            to,
            start,
            samples,
        };
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "exact for longer than any session"
    )]
    fn at(self, sample: u64) -> f64 {
        let passed = sample.saturating_sub(self.start);
        if passed >= self.samples {
            self.to
        } else {
            self.from + (self.to - self.from) * (passed as f64 / self.samples as f64)
        }
    }
}

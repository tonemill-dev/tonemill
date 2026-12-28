//! From bars to the clock: everything that has to be sent for the piece, in the order of time.

use std::num::NonZeroU32;
use std::ops::Range;

use tonemill::curve::{Curve, Point};
use tonemill::graph::{EdgeId, NodeId};
use tonemill::{
    Amount, Bars, Flicks, Meter, NoteAction, NoteId, Pitch, Position, SampleRate, Tempo, TempoLine,
    Transport,
};

use crate::music;
use crate::score::{Part, Place, Score};

/// The piece on the clock of a core.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    messages: Vec<Message>,
    end: Flicks,
}

/// Something to send at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// When it applies.
    pub time: Flicks,
    /// What it is.
    pub content: Content,
}

/// What a [`Message`] says.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// Where the music is, its tempo and its bars.
    Transport(Transport),
    /// How a value moves.
    Curve(Moved, Curve),
    /// A note of an instrument starts or ends.
    Note(NodeId, NoteAction),
}

/// What can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// A parameter of a node, by its name and its place, which is 0 unless it repeats.
    Parameter(NodeId, &'static str, u32),
    /// The gain of an edge, such as a send.
    Gain(EdgeId),
}

impl Plan {
    /// The piece in a session with this rate, with its first bar at this time. If the core runs
    /// already, that is some time after its present one, so that the first notes are not late.
    #[must_use]
    pub fn new(rate: SampleRate, start: Flicks) -> Self {
        Self::of(&music::score(), rate, start)
    }

    /// The same for any score.
    pub(crate) fn of(score: &Score, rate: SampleRate, start: Flicks) -> Self {
        let transports = transports(&score.parts, score.tempo, rate, start);
        let time = |place: Place| {
            let position = position(&score.parts, place);
            // Each transport holds up to the next one, and has no time for what comes before it.
            let mut latest_first = transports.iter().rev();
            latest_first
                .find_map(|transport| transport.time(position))
                .expect("a place in the piece")
        };

        let mut messages: Vec<_> = transports
            .iter()
            .map(|transport| Message {
                time: transport.since(),
                content: Content::Transport(*transport),
            })
            .collect();
        for movement in &score.movements {
            let points = movement.points.iter();
            let points =
                points.map(|(place, value, shape)| Point::new(time(*place), *value, *shape));
            let start = time(movement.start);
            let curve = Curve::new_in(movement.unit, start, points.collect::<Vec<_>>());
            let curve = curve.expect("points in the order of time");
            messages.push(Message {
                time: start,
                content: Content::Curve(movement.what, curve),
            });
        }
        for (id, note) in (0..).map(NoteId).zip(&score.notes) {
            let start = NoteAction::Start {
                id,
                pitch: Pitch::new(note.pitch.into()).expect("a key of a piano"),
                velocity: Amount::clamped(note.velocity),
            };
            let end = NoteAction::End {
                id,
                velocity: Amount::HALF,
            };
            for (place, action) in [(note.start, start), (note.end(), end)] {
                messages.push(Message {
                    time: time(place),
                    content: Content::Note(note.node, action),
                });
            }
        }
        let end = time(score.end());
        let stop = transports.last().expect("one at the start").stopped(end);
        messages.push(Message {
            time: end,
            content: Content::Transport(stop),
        });

        // What has the same time stays in this order: transports, curves, notes. An instrument hears all
        // notes of one moment together, so their order makes no difference.
        messages.sort_by_key(|message| message.time);
        Self { messages, end }
    }

    /// All that has to be sent for a stretch of time, in this order.
    #[must_use]
    pub fn during(&self, time: Range<Flicks>) -> &[Message] {
        let first = self
            .messages
            .partition_point(|message| message.time < time.start);
        let later = &self.messages[first..];
        &later[..later.partition_point(|message| message.time < time.end)]
    }

    /// When the music stops. What still rings then goes on.
    #[must_use]
    pub const fn end(&self) -> Flicks {
        self.end
    }
}

/// The transports of the whole piece, each made from the one before.
fn transports(parts: &[Part], tempo: u32, rate: SampleRate, start: Flicks) -> Vec<Transport> {
    let in_a_minute = |quarters| Tempo::from_bpm(quarters).expect("a tempo above 0");
    let mut tempo = in_a_minute(tempo);
    let mut transports: Vec<Transport> = Vec::new();
    for part in parts {
        let begin = Place::bar(part.first_bar);
        let [beats, whole] = part.meter;
        let bars = Bars {
            meter: Meter::new(beats, whole).expect("a meter with beats"),
            line: position(parts, begin),
            number: part.first_bar.into(),
        };
        let begins = |transport: &Transport, place| {
            let time = transport.time(position(parts, place));
            time.expect("the music runs")
        };
        transports.push(match transports.last() {
            None => Transport::new(rate, tempo, bars).started(start),
            Some(last) => last.with_bars(begins(last, begin), bars),
        });
        if let Some(change) = part.change {
            let [from, to] = [tempo, in_a_minute(change.to)];
            let [first, last] = [0, change.bars]
                .map(|bars| position(parts, Place::bar(part.first_bar + change.from_bar + bars)));
            let line = TempoLine::over_distance(from, to, last - first).expect("a short way");
            let place = Place::bar(part.first_bar + change.from_bar);
            let last = transports.last().expect("that of this part");
            transports.push(last.with_tempo(begins(last, place), line));
            tempo = to;
        }
    }
    transports
}

/// Sixteenths in a quarter note.
const IN_A_QUARTER: NonZeroU32 = NonZeroU32::new(4).expect("not 0");

/// Quarter notes from the start of the piece to a place.
fn position(parts: &[Part], place: Place) -> Position {
    let sixteenths: u32 = parts
        .iter()
        .map(|part| place.bar.saturating_sub(part.first_bar).min(part.bars) * part.bar_length())
        .sum();
    let position = Position::from_ticks((sixteenths + place.sixteenth).into(), IN_A_QUARTER);
    position.expect("less than millions of bars")
}

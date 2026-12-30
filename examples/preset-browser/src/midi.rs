//! Reads MIDI files, which come from strangers. Whatever is in one, this gives music within the bounds
//! below, or says in a sentence why not.

use std::num::NonZeroU32;
use std::ops::Range;

use midly::{Format, Fps, MetaMessage, MidiMessage, Timing, TrackEventKind};
use tonemill::{Amount, Tempo};

use crate::engine::CATCHES;
use crate::melodies::To;
use crate::score::{Paces, Score, Step, Strike, What, Who, sorted};

/// The longest file that is read, in bytes.
pub(crate) const MOST_BYTES: usize = 2_000_000;
const MOST_NOTES: usize = 100_000;
const MOST_PARTS: usize = 128;
/// Of bends, pressures, timbres and the pedal, for all parts that hear them.
const MOST_CHANGES: usize = 500_000;
const MOST_HOURS: f64 = 24.0;
/// The most characters of a name that are kept.
const LONGEST_NAME: usize = 60;
/// The shortest loop, in seconds. A shorter one would be a tone of its own, and much to do.
const SHORTEST_LOOP: f64 = 0.5;
/// Of values that follow each other faster than this, in seconds, only the last one counts.
const SHORTEST_STEP: f64 = 0.005;
/// A pedal that jumps up and down again within fewer seconds was changed by a program, and not by a foot.
const NO_FOOT: f64 = 0.05;
/// For so many seconds it is up instead. The dampers of the piano take 11 dB from its low strings in that
/// time, and more than 20 from the middle on, so the old harmony is behind the new one.
const CHANGE_OF_PEDAL: f64 = 0.2;
/// The channel of the drums, counted from 0.
const DRUMS: u8 = 9;
/// The bend range of a channel that says nothing, and of one that has a single note, in semitones.
const USUAL_RANGE: f64 = 2.0;
const RANGE_OF_ONE_NOTE: f64 = 48.0;
/// The widest range that a file can ask for.
const WIDEST_RANGE: f64 = 96.0;

/// A file that was read.
#[derive(Debug)]
pub(crate) struct File {
    /// All that has notes, in the order of the file.
    pub(crate) parts: Vec<Part>,
    /// Whether some of it is missing or cannot be read.
    pub(crate) is_damaged: bool,
    length: i64,
    paces: Paces,
    notes: Vec<Note>,
    moves: Vec<Moved>,
    pedals: Vec<Pressed>,
}

/// The notes of one channel in one track.
#[derive(Debug, PartialEq)]
pub(crate) struct Part {
    /// The name of its track. It can be empty.
    pub(crate) name: String,
    /// Both count from 1.
    pub(crate) track: usize,
    pub(crate) channel: u8,
    pub(crate) is_drums: bool,
    pub(crate) notes: usize,
}

#[derive(Debug)]
struct Note {
    start: i64,
    /// Always after the start.
    end: i64,
    strike: Strike,
}

#[derive(Debug)]
struct Moved {
    at: i64,
    who: Who,
    to: To,
}

/// The pedal of a part, from 0 to 1.
#[derive(Debug)]
struct Pressed {
    at: i64,
    part: u16,
    to: f64,
}

/// An event of the file that plays a role here.
#[derive(Debug, Clone, Copy)]
struct Told {
    at: i64,
    track: usize,
    channel: u8,
    message: MidiMessage,
}

impl File {
    /// Reads a file.
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, String> {
        const DAMAGED: &str = "The beginning of this file is damaged, so nothing can be read.";
        if bytes.len() > MOST_BYTES {
            return Err("This file has more than 2 MB, which is too large.".to_owned());
        }
        if !bytes.starts_with(b"MThd") {
            return Err("This is no MIDI file.".to_owned());
        }
        // Frames of time that no file has. The library counts on that.
        if bytes.get(12) == Some(&0x80) {
            return Err(DAMAGED.to_owned());
        }
        let (header, tracks) = midly::parse(bytes).map_err(|_| DAMAGED.to_owned())?;
        if header.format == Format::Sequential {
            return Err(
                "This file has several pieces of music in it (format 2). Only files with one can be played."
                    .to_owned(),
            );
        }
        let (quarter, own) = clock(header.timing).ok_or_else(|| DAMAGED.to_owned())?;
        let read = Tracks::read(tracks);
        let mut paces = Paces::new(quarter, own);
        // Frames have their own time, and a tempo in such a file is only for the eye.
        if matches!(header.timing, Timing::Metrical(_)) {
            for (at, micros) in read.tempos {
                let milli_bpm = 60_000_000_000_u64.checked_div(micros.into());
                let milli_bpm = milli_bpm.map(|one| u32::try_from(one).unwrap_or(u32::MAX));
                if let Some(tempo) = milli_bpm.and_then(Tempo::from_milli_bpm) {
                    paces.add(at, tempo);
                }
            }
        }
        let bar = bar(quarter, read.meter);
        Music::new(&read.told, &read.names, &paces)?.file(&paces, bar, read.is_damaged)
    }

    /// Whether each part is played if nobody chooses: a kit plays the drums, and everything else the
    /// rest.
    pub(crate) fn usual(&self, is_kit: bool) -> Vec<bool> {
        let parts = self.parts.iter();
        parts.map(|part| part.is_drums == is_kit).collect()
    }

    /// The music of some of the parts.
    pub(crate) fn score(&self, chosen: &[bool]) -> Score {
        let is_chosen = |part: u16| chosen.get(usize::from(part)) == Some(&true);
        let notes = self.notes.iter().enumerate();
        let notes = notes.filter(|(_, note)| is_chosen(note.strike.part));
        let moves = self.moves.iter().filter(|one| match one.who {
            Who::Note(id) => is_chosen(self.notes[id].strike.part),
            Who::Part(part) => is_chosen(part),
        });
        let moves = moves.map(|&Moved { at, who, to }| (at, What::Move { who, to, length: 0 }));
        // There is one pedal for all. The part that has it down furthest counts.
        let mut feet = vec![0.0; self.parts.len()];
        let mut last = 0.0;
        let pedals = self.pedals.iter().filter_map(|pressed| {
            let part = usize::from(pressed.part);
            feet[part] = if chosen[part] { pressed.to } else { 0.0 };
            let to = feet.iter().copied().fold(0.0, f64::max);
            let is_other = (to - last).abs() > 0.0;
            last = to;
            is_other.then_some((pressed.at, to))
        });
        let mut pedals: Vec<_> = pedals.collect();
        // Each round begins without what is left of the one before.
        if last > 0.0 {
            pedals.push((self.length, 0.0));
        }
        let changes = self.change_well(&mut pedals);
        let pedals = pedals.into_iter();
        let pedals = pedals.map(|(at, to)| (at, What::Pedal { to, length: 0 }));
        let ends = self.ends(&changes);
        let notes = notes.flat_map(|(id, note)| {
            [
                (note.start, What::Start(id, note.strike)),
                (ends[id], What::End(id)),
            ]
        });
        // Without a change, the tempo of the beginning holds for all.
        let tempos = self.paces.iter().filter(|_| self.paces.iter().len() > 1);
        let tempos = tempos.map(|(at, tempo)| (at, What::Tempo(tempo)));
        let steps = notes.chain(moves).chain(pedals).chain(tempos);
        let steps: Vec<_> = steps.map(|(at, what)| Step { at, what }).collect();
        Score::new(self.length, &steps, self.paces.clone())
    }

    /// Notation programs write a change of pedal as up and down again within some milliseconds. No damper
    /// does anything in that time, so the pedal goes down later, but at the latest halfway to the next
    /// lift. Says when it goes up, when the file has it down again, and when it goes down.
    fn change_well(&self, pedals: &mut [(i64, f64)]) -> Vec<[i64; 3]> {
        let mut changes = Vec::new();
        #[expect(
            clippy::cast_precision_loss,
            reason = "exact for each file that is read"
        )]
        let seconds = |at: i64| self.paces.seconds(at as f64);
        // Someone who has the pedal half down has a foot.
        let jumps_up = |last: f64, to: f64| last >= CATCHES && to <= 0.0;
        // The first press can follow the last lift of the round before.
        let mut lift = match pedals {
            [.., (_, last), (at, to)] if jumps_up(*last, *to) => Some(*at - self.length),
            _ => None,
        };
        let mut last = 0.0;
        for press in 0..pedals.len() {
            let (at, to) = pedals[press];
            let before = lift.take();
            if to < CATCHES {
                lift = jumps_up(last, to).then_some(at);
            }
            last = to;
            if to < CATCHES {
                continue;
            }
            let Some(lift) = before.filter(|lift| seconds(at) - seconds(*lift) < NO_FOOT) else {
                continue;
            };
            let next = pedals[press..].iter().find(|(_, to)| *to < CATCHES);
            let next = next.map_or(self.length, |(at, _)| *at);
            #[expect(clippy::cast_possible_truncation, reason = "a tick of the file")]
            let down = self.paces.at(seconds(lift) + CHANGE_OF_PEDAL).round() as i64;
            let down = down.min(lift + (next - lift) / 2).max(at);
            let late = pedals[press..].iter_mut();
            for (at, _) in late.take_while(|(at, _)| *at < down) {
                *at = down;
            }
            changes.push([lift, at, down]);
        }
        changes
    }

    /// When the notes end. Those whose keys go up when the file has the pedal down again wait for it.
    /// Otherwise it would not catch them, as it does in the file.
    fn ends(&self, changes: &[[i64; 3]]) -> Vec<i64> {
        // When each key of each part goes down again. The pedal does not hold a note for longer.
        let mut again = vec![[i64::MAX; 128]; self.parts.len()];
        let ends = self.notes.iter().rev().map(|note| {
            let Strike { part, key, .. } = note.strike;
            let again = &mut again[usize::from(part)][usize::from(key)];
            let again = std::mem::replace(again, note.start);
            let before = changes.partition_point(|[_, file_down, _]| *file_down <= note.end);
            let down = changes[..before].last().map_or(0, |[.., down]| *down);
            note.end.max(down.min(again))
        });
        let mut ends: Vec<_> = ends.collect();
        ends.reverse();
        ends
    }
}

/// Ticks in a quarter note, and the tempo at the beginning.
fn clock(timing: Timing) -> Option<(NonZeroU32, Tempo)> {
    let (quarter, milli_bpm) = match timing {
        Timing::Metrical(ticks) => (ticks.as_int().into(), 120_000),
        // Without quarter notes, a second takes their place.
        Timing::Timecode(frames, ticks) => {
            let (frames, milli_bpm) = match frames {
                Fps::Fps24 => (24, 60_000),
                Fps::Fps25 => (25, 60_000),
                // 30 frames in 1.001 seconds.
                Fps::Fps29 => (30, 59_940),
                Fps::Fps30 => (30, 60_000),
            };
            (frames * u32::from(ticks), milli_bpm)
        }
    };
    Some((NonZeroU32::new(quarter)?, Tempo::from_milli_bpm(milli_bpm)?))
}

/// The length of a bar in ticks. What is no usual meter counts as 4/4.
fn bar(quarter: NonZeroU32, meter: Option<(u8, u8)>) -> i64 {
    let (count, power) = meter.unwrap_or((4, 2));
    let quarter = i64::from(quarter.get());
    let bar = (4 * quarter * i64::from(count)) >> power.min(6);
    if (1..=8 * quarter).contains(&bar) {
        bar
    } else {
        4 * quarter
    }
}

/// What the tracks say, in the order of time.
#[derive(Debug, Default)]
struct Tracks {
    names: Vec<String>,
    told: Vec<Told>,
    /// Microseconds in a quarter note.
    tempos: Vec<(i64, u32)>,
    /// The first meter: how many notes, and which power of 2 divides a whole note into them.
    meter: Option<(u8, u8)>,
    is_damaged: bool,
}

impl Tracks {
    fn read(tracks: midly::TrackIter<'_>) -> Self {
        let mut read = Self::default();
        // As the head of the file says.
        let (count, _) = tracks.size_hint();
        for events in tracks {
            let track = read.names.len();
            let (mut at, mut name, mut is_whole) = (0, String::new(), false);
            for event in events.into_iter().flatten().flatten() {
                at += i64::from(event.delta.as_int());
                match event.kind {
                    TrackEventKind::Midi { channel, message } => read.told.push(Told {
                        at,
                        track,
                        channel: channel.as_int(),
                        message,
                    }),
                    TrackEventKind::Meta(MetaMessage::Tempo(length)) => {
                        read.tempos.push((at, length.as_int()));
                    }
                    TrackEventKind::Meta(MetaMessage::TimeSignature(count, power, ..)) => {
                        read.meter.get_or_insert((count, power));
                    }
                    TrackEventKind::Meta(MetaMessage::TrackName(bytes)) if name.is_empty() => {
                        name = readable(bytes);
                    }
                    TrackEventKind::Meta(MetaMessage::EndOfTrack) => {
                        is_whole = true;
                        break;
                    }
                    _ => {}
                }
            }
            read.names.push(name);
            read.is_damaged |= !is_whole;
        }
        read.is_damaged |= read.names.len() < count;
        // What comes at the same time stays in the order of the tracks.
        read.told = sorted(&read.told, |told| (told.at, 0));
        read.tempos = sorted(&read.tempos, |(at, _)| (*at, 0));
        read
    }
}

/// A name for people. Many files are older than Unicode.
fn readable(bytes: &[u8]) -> String {
    let text = std::str::from_utf8(bytes).map_or_else(
        |_| bytes.iter().copied().map(char::from).collect(),
        str::to_owned,
    );
    let seen = text.chars().filter(|one| !one.is_control());
    let seen: String = seen.take(LONGEST_NAME).collect();
    seen.trim().to_owned()
}

/// A part while its events go by.
#[derive(Debug)]
struct Line {
    /// The note of each key that is down.
    down: [Option<usize>; 128],
    /// From -1 to 1, and how far that goes, in semitones and cents.
    bend: f64,
    range: [f64; 2],
    pressure: f64,
    timbre: f64,
    pedal: f64,
    /// Where its last bend, pressure and timbre are in the list of moves. A note that has begun since
    /// did not hear them.
    moved: [Option<usize>; 3],
}

/// The parts, their notes and what moves them. All times are still those of the file.
#[derive(Debug, Default)]
struct Music {
    parts: Vec<Part>,
    lines: Vec<Line>,
    notes: Vec<Note>,
    moves: Vec<Moved>,
    pedals: Vec<Pressed>,
}

/// The controllers that count here.
mod controller {
    pub(super) const VALUE: u8 = 6;
    pub(super) const VALUE_REST: u8 = 38;
    pub(super) const PEDAL: u8 = 64;
    pub(super) const TIMBRE: u8 = 74;
    /// The two halves of the number that says what the value is for. The other two begin numbers that
    /// each maker has for itself.
    pub(super) const NUMBER: u8 = 101;
    pub(super) const NUMBER_REST: u8 = 100;
    pub(super) const OWN_NUMBERS: [u8; 2] = [98, 99];
    pub(super) const RESET: u8 = 121;
    pub(super) const SILENCE: u8 = 120;
    /// From here on, all end the notes of the channel.
    pub(super) const ALL_END: u8 = 123;
}
/// Values with a number: how far a channel bends, and how many channels have a single note each, so
/// that each note has its own bend, pressure and timbre.
const BEND_RANGE: [u8; 2] = [0, 0];
const SINGLE_NOTES: [u8; 2] = [0, 6];
const NO_NUMBER: [u8; 2] = [127, 127];

impl Music {
    /// The parts without their notes yet, and the place of each track and channel among them.
    #[expect(clippy::type_complexity, reason = "used once")]
    fn parts(told: &[Told], names: &[String]) -> Result<(Self, Vec<[Option<usize>; 16]>), String> {
        // For each track and channel.
        let mut counts = vec![[0; 16]; names.len()];
        for one in told {
            if matches!(one.message, MidiMessage::NoteOn { vel, .. } if vel.as_int() > 0) {
                counts[one.track][usize::from(one.channel)] += 1;
            }
        }
        let count = counts.iter().flatten().sum();
        if count == 0 {
            return Err("There are no notes in this file.".to_owned());
        }
        if count > MOST_NOTES {
            return Err(too_many(count, "notes", MOST_NOTES));
        }
        let parts = counts.iter().flatten().filter(|count| **count > 0).count();
        if parts > MOST_PARTS {
            return Err(too_many(parts, "parts", MOST_PARTS));
        }
        let mut music = Self::default();
        let mut known = vec![[None; 16]; names.len()];
        let counts = counts.iter().enumerate();
        let counts = counts.flat_map(|(track, counts)| {
            let counts = (0..16).zip(counts);
            counts.map(move |(channel, notes)| (track, channel, *notes))
        });
        for (track, channel, notes) in counts.filter(|(.., notes)| *notes > 0) {
            known[track][usize::from(channel)] = Some(music.parts.len());
            music.parts.push(Part {
                name: names[track].clone(),
                track: track + 1,
                channel: channel + 1,
                is_drums: channel == DRUMS,
                notes,
            });
            music.lines.push(Line {
                down: [None; 128],
                bend: 0.0,
                range: [USUAL_RANGE, 0.0],
                pressure: 0.0,
                timbre: 0.5,
                pedal: 0.0,
                moved: [None; 3],
            });
        }
        Ok((music, known))
    }

    fn new(told: &[Told], names: &[String], paces: &Paces) -> Result<Self, String> {
        let (mut music, known) = Self::parts(told, names)?;
        let on = |parts: &[Part], channels: Range<u8>| {
            let parts = parts.iter().enumerate();
            let parts = parts.filter(|(_, part)| channels.contains(&(part.channel - 1)));
            parts.map(|(place, _)| place).collect::<Vec<_>>()
        };
        let mut numbers = vec![[NO_NUMBER; 16]; names.len()];
        // The channels with a single note each for which the first channel speaks, and the last one.
        let mut single = [0..0, 0..0];
        for one in told {
            // One message can mean many parts, so a small file could fill the memory.
            let changes = music.moves.len() + music.pedals.len();
            if changes > MOST_CHANGES {
                return Err(too_many(changes, "bends and the like", MOST_CHANGES));
            }
            let (at, channel) = (one.at, one.channel);
            // A track with notes means its own. One without any speaks for all on its channel.
            let own: Option<usize> = known[one.track][usize::from(channel)];
            let mut whom = own.map_or_else(
                || on(&music.parts, channel..channel + 1),
                |place| vec![place],
            );
            if let MidiMessage::Controller { controller, value } = one.message {
                let (controller, value) = (controller.as_int(), value.as_int());
                let number = &mut numbers[one.track][usize::from(channel)];
                let zone = match channel {
                    0 => Some(0),
                    15 => Some(1),
                    _ => None,
                };
                match (controller, zone) {
                    (controller::NUMBER, _) => number[0] = value,
                    (controller::NUMBER_REST, _) => number[1] = value,
                    (controller::VALUE, Some(zone)) if *number == SINGLE_NOTES => {
                        let count = value.min(15);
                        single[zone] = [1..1 + count, 15 - count..15][zone].clone();
                        for place in on(&music.parts, single[zone].clone()) {
                            music.parts[place].is_drums = false;
                            music.lines[place].range = [RANGE_OF_ONE_NOTE, 0.0];
                        }
                    }
                    (controller::PEDAL, Some(zone)) => {
                        whom.extend(on(&music.parts, single[zone].clone()));
                    }
                    (controller, _) if controller::OWN_NUMBERS.contains(&controller) => {
                        *number = NO_NUMBER;
                    }
                    _ => {}
                }
                let number = *number;
                for place in whom {
                    music.control(place, at, [controller, value], number, paces);
                }
                continue;
            }
            for place in whom {
                music.take(place, at, one.message, paces);
            }
        }
        // Keys that never go up do so when nothing comes any more.
        let end = told.last().map_or(0, |last| last.at);
        let quarter = i64::from(paces.quarter.get());
        for line in &music.lines {
            for note in line.down.iter().flatten() {
                let note = &mut music.notes[*note];
                note.end = end.max(note.start + quarter);
            }
        }
        Ok(music)
    }

    /// Takes a message for a part.
    fn take(&mut self, place: usize, at: i64, message: MidiMessage, paces: &Paces) {
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                self.end(place, at, key.as_int());
                self.start(place, at, key.as_int(), vel.as_int());
            }
            MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                self.end(place, at, key.as_int());
            }
            MidiMessage::Aftertouch { key, vel } => {
                if let Some(note) = self.lines[place].down[usize::from(key.as_int())] {
                    self.moves.push(Moved {
                        at,
                        who: Who::Note(note),
                        to: To::Pressure(share(vel.as_int())),
                    });
                }
            }
            MidiMessage::ChannelAftertouch { vel } => {
                self.lines[place].pressure = share(vel.as_int());
                self.go(place, at, To::Pressure(self.lines[place].pressure), paces);
            }
            MidiMessage::PitchBend { bend } => {
                self.lines[place].bend = bend.as_f64();
                self.go(place, at, self.lines[place].bent(), paces);
            }
            MidiMessage::Controller { .. } | MidiMessage::ProgramChange { .. } => {}
        }
    }

    /// Takes a controller and its value for a part.
    fn control(
        &mut self,
        place: usize,
        at: i64,
        [controller, value]: [u8; 2],
        number: [u8; 2],
        paces: &Paces,
    ) {
        let line = &mut self.lines[place];
        match controller {
            controller::VALUE | controller::VALUE_REST if number == BEND_RANGE => {
                let half = usize::from(controller == controller::VALUE_REST);
                line.range[half] = value.into();
                self.go(place, at, self.lines[place].bent(), paces);
            }
            controller::PEDAL => self.press(place, at, share(value), paces),
            controller::TIMBRE => {
                // 64 is the middle, but not half of 127.
                let value = f64::from(value);
                line.timbre = (value / 128.0).max((value - 1.0) / 126.0);
                self.go(place, at, To::Timbre(self.lines[place].timbre), paces);
            }
            controller::RESET => {
                (line.bend, line.pressure) = (0.0, 0.0);
                self.go(place, at, To::Bend(0.0), paces);
                self.go(place, at, To::Pressure(0.0), paces);
                self.press(place, at, 0.0, paces);
            }
            controller::SILENCE | controller::ALL_END..=127 => {
                for key in 0..128 {
                    self.end(place, at, key);
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, place: usize, at: i64, key: u8, velocity: u8) {
        let line = &mut self.lines[place];
        line.moved = [None; 3];
        line.down[usize::from(key)] = Some(self.notes.len());
        let To::Bend(bend) = line.bent() else { return };
        let strike = Strike {
            part: number(place),
            key,
            velocity: Amount::clamped(share(velocity)),
            bend,
            pressure: line.pressure,
            timbre: line.timbre,
        };
        self.notes.push(Note {
            start: at,
            end: at + 1,
            strike,
        });
    }

    fn end(&mut self, place: usize, at: i64, key: u8) {
        if let Some(note) = self.lines[place].down[usize::from(key)].take() {
            let note = &mut self.notes[note];
            note.end = at.max(note.start + 1);
        }
    }

    /// Lets all notes of a part go somewhere. The next ones begin there by themselves.
    fn go(&mut self, place: usize, at: i64, to: To, paces: &Paces) {
        let line = &mut self.lines[place];
        if line.down.iter().all(Option::is_none) && line.pedal == 0.0 {
            return;
        }
        let last = &mut line.moved[match to {
            To::Bend(_) => 0,
            To::Pressure(_) => 1,
            To::Timbre(_) => 2,
        }];
        let before = last.map(|place| &mut self.moves[place]);
        if let Some(before) = before.filter(|before| is_near(before.at, at, paces)) {
            before.to = to;
        } else {
            *last = Some(self.moves.len());
            let who = Who::Part(number(place));
            self.moves.push(Moved { at, who, to });
        }
    }

    fn press(&mut self, place: usize, at: i64, to: f64, paces: &Paces) {
        self.lines[place].pedal = to;
        let part = number(place);
        // However briefly the pedal goes up, notes end with it.
        let is_same = |before: &&mut Pressed| {
            before.part == part
                && is_near(before.at, at, paces)
                && (before.to >= CATCHES) == (to >= CATCHES)
        };
        match self.pedals.last_mut().filter(is_same) {
            Some(before) => before.to = to,
            None => self.pedals.push(Pressed { at, part, to }),
        }
    }

    /// The file in its own time, from the bar with the first note to the end of the one with the last.
    fn file(self, paces: &Paces, bar: i64, is_damaged: bool) -> Result<File, String> {
        let Self {
            parts,
            mut notes,
            mut moves,
            mut pedals,
            ..
        } = self;
        let first = notes.iter().map(|note| note.start).min().unwrap_or(0);
        let last = notes.iter().map(|note| note.end).max().unwrap_or(0);
        let first = first - first % bar;
        let end = (last + bar - 1) / bar * bar;
        let mut own = Paces::new(paces.quarter, paces.tempo(first));
        let tempos = paces.iter();
        for (at, tempo) in tempos.filter(|(at, _)| (first + 1..end).contains(at)) {
            own.add(at - first, tempo);
        }
        let mut length = end - first;
        #[expect(clippy::cast_possible_truncation, reason = "a small part of what fits")]
        let shortest = own.at(SHORTEST_LOOP).ceil() as i64;
        length = length.max(shortest);
        #[expect(clippy::cast_precision_loss, reason = "for a comparison with a day")]
        let hours = own.seconds(length as f64) / 3600.0;
        if hours > MOST_HOURS {
            return Err(format!(
                "This file lasts {hours:.0} hours. More than {MOST_HOURS} are too many."
            ));
        }
        for note in &mut notes {
            note.start -= first;
            note.end -= first;
        }
        // Nothing has to move before the first note or after the last one, but the pedal is where it is.
        for one in &mut moves {
            one.at -= first;
        }
        moves.retain(|one| (0..=length).contains(&one.at));
        for one in &mut pedals {
            one.at = (one.at - first).clamp(0, length);
        }
        Ok(File {
            parts,
            is_damaged,
            length,
            paces: own,
            notes,
            moves,
            pedals,
        })
    }
}

impl Line {
    /// Where its notes are bent to.
    fn bent(&self) -> To {
        let [semitones, cents] = self.range;
        To::Bend(self.bend * (semitones + cents / 100.0).min(WIDEST_RANGE))
    }
}

/// Whether two times are so close that only the later value counts.
#[expect(
    clippy::cast_precision_loss,
    reason = "for a comparison of short times"
)]
fn is_near(before: i64, at: i64, paces: &Paces) -> bool {
    let [before, at] = [before, at].map(|at| paces.seconds(at as f64));
    at - before < SHORTEST_STEP
}

fn too_many(count: usize, what: &str, most: usize) -> String {
    format!("This file has {count} {what}. More than {most} are too many.")
}

/// A value of MIDI from 0 to 1.
fn share(value: u8) -> f64 {
    f64::from(value) / 127.0
}

/// The number of a part.
fn number(place: usize) -> u16 {
    u16::try_from(place).expect("there are few parts")
}

/// MIDI files for tests, written byte by byte, as most of them are ones that no program writes.
#[cfg(test)]
pub(crate) mod written {
    /// A message after so many ticks.
    pub(crate) type After = (u32, Vec<u8>);

    pub(crate) fn file(format: u16, division: u16, tracks: &[Vec<After>]) -> Vec<u8> {
        let mut bytes = b"MThd\0\0\0\x06".to_vec();
        let count = u16::try_from(tracks.len()).expect("few tracks");
        for number in [format, count, division] {
            bytes.extend(number.to_be_bytes());
        }
        for track in tracks {
            let mut events = Vec::new();
            for (after, message) in track {
                let groups = (0..4)
                    .rev()
                    .filter(|group| after >> (7 * group) > 0 || *group == 0);
                events.extend(groups.map(|group| {
                    let bits = u8::try_from(after >> (7 * group) & 0x7f).expect("7 bits");
                    bits | if group > 0 { 0x80 } else { 0 }
                }));
                events.extend(message);
            }
            events.extend(b"\0\xff\x2f\0");
            bytes.extend(b"MTrk");
            bytes.extend(
                u32::try_from(events.len())
                    .expect("a short track")
                    .to_be_bytes(),
            );
            bytes.extend(events);
        }
        bytes
    }

    /// A key goes down, or up with a velocity of 0. Channels count from 1.
    pub(crate) fn key(channel: u8, key: u8, velocity: u8) -> Vec<u8> {
        vec![0x90 | (channel - 1), key, velocity]
    }

    pub(crate) fn control(channel: u8, controller: u8, value: u8) -> Vec<u8> {
        vec![0xb0 | (channel - 1), controller, value]
    }

    /// From -8192 to 8191.
    pub(crate) fn bend(channel: u8, bend: i16) -> Vec<u8> {
        let bend = u16::try_from(bend + 8192).expect("a valid bend");
        let [high, low] = [bend >> 7, bend & 0x7f].map(|half| u8::try_from(half).expect("7 bits"));
        vec![0xe0 | (channel - 1), low, high]
    }

    pub(crate) fn tempo(bpm: u32) -> Vec<u8> {
        let [_, bytes @ ..] = (60_000_000 / bpm).to_be_bytes();
        [&[0xff, 0x51, 3][..], &bytes].concat()
    }

    pub(crate) fn name(name: &[u8]) -> Vec<u8> {
        let length = u8::try_from(name.len()).expect("a short name");
        [&[0xff, 3, length][..], name].concat()
    }

    /// Whole numbers that seem to have no order, the same ones each time.
    pub(crate) fn numbers(seed: u64) -> impl FnMut(usize) -> usize {
        let mut state = seed;
        move |end| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from(state >> 33).expect("31 bits") % end
        }
    }
}

#[cfg(test)]
mod tests {
    use super::written::{After, bend, control, file, key, name, numbers, tempo};
    use super::*;

    fn read(tracks: &[Vec<After>]) -> File {
        File::read(&file(1, 480, tracks)).expect("a valid file")
    }

    /// All notes as start, end, key and bend, in the order in which they begin.
    fn notes(file: &File) -> Vec<(i64, i64, u8, f64)> {
        let notes = file.notes.iter();
        let told = |note: &Note| (note.start, note.end, note.strike.key, note.strike.bend);
        notes.map(told).collect()
    }

    fn pedals(score: &Score) -> Vec<(i64, f64)> {
        let steps = score.steps.iter().filter_map(|step| match step.what {
            What::Pedal { to, .. } => Some((step.at, to)),
            _ => None,
        });
        steps.collect()
    }

    fn moves(score: &Score) -> Vec<(i64, Who, To)> {
        let steps = score.steps.iter().filter_map(|step| match step.what {
            What::Move { who, to, .. } => Some((step.at, who, to)),
            _ => None,
        });
        steps.collect()
    }

    #[test]
    fn a_file_has_parts_with_notes() {
        let file = read(&[
            vec![(0, name(b"The song")), (0, tempo(60)), (960, tempo(120))],
            vec![
                (0, name("Flöte".as_bytes())),
                (0, key(1, 60, 127)),
                (480, key(1, 60, 0)),
                (0, key(10, 36, 64)),
                (480, vec![0x89, 36, 64]),
            ],
            vec![
                (0, name(b"\xe4\x07lter")),
                (1920, key(2, 72, 1)),
                (1, key(2, 72, 0)),
            ],
        ]);
        let parts: Vec<_> = file.parts.iter().collect();
        let part = |name: &str, track, channel, is_drums| Part {
            name: name.to_owned(),
            track,
            channel,
            is_drums,
            notes: 1,
        };
        let [flute, drums] =
            [(1, false), (10, true)].map(|(channel, is)| part("Flöte", 2, channel, is));
        // A name from before Unicode is a name as well, and signs that move a cursor are none of it.
        assert_eq!(parts, [&flute, &drums, &part("älter", 3, 2, false)]);
        assert_eq!(
            notes(&file),
            [
                (0, 480, 60, 0.0),
                (480, 960, 36, 0.0),
                (1920, 1921, 72, 0.0)
            ]
        );
        assert!(!file.is_damaged);
        let velocities: Vec<_> = file.notes.iter().map(|note| note.strike.velocity).collect();
        assert_eq!(velocities[0], Amount::clamped(1.0));
        assert_eq!(velocities[2], Amount::clamped(1.0 / 127.0));

        assert_eq!(file.usual(false), [true, false, true]);
        assert_eq!(file.usual(true), [false, true, false]);
        let score = file.score(&file.usual(true));
        assert_eq!(score.keys().collect::<Vec<_>>(), [36]);
        // Two bars of 4/4, the first quarter notes at half the tempo. The loop is the same for all parts.
        assert_eq!(score.length, 3840);
        assert!((score.seconds() - 5.0).abs() < 1e-9);
        assert!((score.paces.seconds(1440.0) - 2.5).abs() < 1e-9);
        assert!((score.paces.at(2.5) - 1440.0).abs() < 1e-9);
        assert_eq!(score.paces.tempo(959).milli_bpm(), 60_000);
        assert_eq!(score.paces.tempo(960).milli_bpm(), 120_000);
    }

    /// A track that has no notes of its own speaks for all on its channel, and one with notes for those.
    #[test]
    fn what_moves_reaches_the_notes_that_it_means() {
        let file = read(&[
            vec![(0, control(1, 64, 127)), (960, control(1, 64, 0))],
            vec![
                (0, bend(1, 4096)),
                (0, key(1, 60, 100)),
                (100, bend(1, -8192)),
                (100, vec![0xd0, 127]),
                (100, vec![0xa0, 60, 0]),
                (100, control(1, 74, 64)),
                (80, key(1, 60, 0)),
            ],
            vec![(0, key(1, 40, 100)), (480, key(1, 40, 0))],
        ]);
        let [first, second] = [0, 1].map(|part| {
            let mut chosen = [false; 2];
            chosen[part] = true;
            file.score(&chosen)
        });
        assert_eq!(notes(&file)[..2], [(0, 480, 60, 1.0), (0, 480, 40, 0.0)]);
        let part = Who::Part(0);
        // The pedal could hold notes from before.
        let expected = [
            (0, part, To::Bend(1.0)),
            (100, part, To::Bend(-2.0)),
            (200, part, To::Pressure(1.0)),
            (300, Who::Note(0), To::Pressure(0.0)),
        ];
        // The timbre was in the middle, but the page moves it there all the same.
        assert_eq!(moves(&first)[..4], expected);
        assert_eq!(moves(&first)[4], (400, part, To::Timbre(0.5)));
        assert_eq!(moves(&second), []);
        for score in [first, second] {
            assert_eq!(pedals(&score), [(0, 1.0), (960, 0.0)]);
        }
    }

    #[test]
    fn a_file_says_how_far_it_bends() {
        let range = |channel, semitones, cents| {
            let values = [(101, 0), (100, 0), (6, semitones), (38, cents), (100, 127)];
            values.map(|(controller, value)| (0, control(channel, controller, value)))
        };
        let mut track = range(1, 12, 50).to_vec();
        // The number is not chosen any more.
        track.push((0, control(1, 6, 3)));
        track.extend([(0, bend(1, -8192)), (0, key(1, 60, 100))]);
        track.push((1, key(1, 60, 0)));
        track.extend(range(1, 127, 0));
        track.push((0, key(1, 60, 100)));
        // Back to the beginning.
        track.extend([(480, control(1, 121, 0)), (0, key(1, 61, 9))]);
        let bends: Vec<_> = notes(&read(&[track])).iter().map(|note| note.3).collect();
        assert_eq!(bends, [-12.5, -WIDEST_RANGE, 0.0]);
    }

    /// Each note on a channel of its own, as keyboards write them that feel each finger.
    #[test]
    fn channels_with_a_single_note_bend_far_and_share_a_pedal() {
        let mut track: Vec<_> = [(101, 0), (100, 6), (6, 15)]
            .map(|(controller, value)| (0, control(1, controller, value)))
            .to_vec();
        track.push((0, control(1, 64, 127)));
        for channel in [2, 10] {
            track.push((0, bend(channel, 4096)));
            track.push((0, control(channel, 74, 127)));
            track.push((0, vec![0xd0 | (channel - 1), 127]));
            track.push((0, key(channel, 60, 100)));
        }
        track.extend([2, 10].map(|channel| (480, key(channel, 60, 0))));
        let file = read(&[track]);
        // The channel of the drums is one like the others here.
        assert_eq!(file.usual(false), [true, true]);
        let score = file.score(&[true, true]);
        assert_eq!(pedals(&score), [(192, 1.0), (score.length, 0.0)]);
        assert_eq!(score.uses(), [true; 4]);
        for note in &file.notes {
            let Strike {
                bend,
                pressure,
                timbre,
                ..
            } = note.strike;
            assert_eq!((bend, pressure, timbre), (24.0, 1.0, 1.0));
        }
    }

    /// Whoever has the pedal down furthest holds it for all.
    #[test]
    fn there_is_one_pedal() {
        let foot = |channel, values: &[(u32, u8)]| {
            let presses = values.iter();
            let mut track: Vec<_> = presses
                .map(|(after, value)| (*after, control(channel, 64, *value)))
                .collect();
            track.insert(0, (0, key(channel, 60, 1)));
            track
        };
        let file = read(&[
            foot(
                1,
                &[(0, 127), (480, 0), (1, 127), (1, 126), (1, 127), (957, 0)],
            ),
            foot(2, &[(960, 127), (960, 0)]),
        ]);
        let up_and_down = [(0, 1.0), (480, 0.0), (672, 1.0)];
        assert_eq!(
            pedals(&file.score(&[true, false])),
            [&up_and_down[..], &[(1440, 0.0)]].concat()
        );
        assert_eq!(
            pedals(&file.score(&[true, true])),
            [(192, 1.0), (480, 0.0), (672, 1.0), (1920, 0.0)]
        );
        assert_eq!(
            pedals(&file.score(&[false, true])),
            [(960, 1.0), (1920, 0.0)]
        );
        assert_eq!(pedals(&file.score(&[false, false])), []);
    }

    /// A change of pedal that no foot can make leaves the dampers their time, and takes no note away. 480
    /// ticks are half a second.
    #[test]
    fn a_change_of_pedal_is_long_enough_for_the_dampers() {
        let presses = |all: &[(u32, u8)]| -> Vec<After> {
            let presses = all.iter();
            presses
                .map(|(after, to)| (*after, control(1, 64, *to)))
                .collect()
        };
        let played = |pedal: &[(u32, u8)]| {
            // The loop has two bars.
            let long = vec![(0, key(1, 30, 1)), (3840, key(1, 30, 0))];
            pedals(&read(&[presses(pedal), long]).score(&[true]))
        };
        let changed = |down| vec![(0, 1.0), (960, 0.0), (down, 1.0), (3000, 0.0)];
        assert_eq!(
            played(&[(0, 127), (960, 0), (10, 127), (2030, 0)]),
            changed(1152)
        );
        assert_eq!(
            played(&[(0, 127), (960, 0), (0, 127), (2040, 0)]),
            changed(1152)
        );
        // Quick ones share the time that there is, and a foot has its own.
        assert_eq!(
            played(&[(0, 127), (960, 0), (10, 127), (90, 0), (10, 127), (1930, 0)]),
            [
                (0, 1.0),
                (960, 0.0),
                (1010, 1.0),
                (1060, 0.0),
                (1252, 1.0),
                (3000, 0.0)
            ]
        );
        assert_eq!(
            played(&[(0, 127), (960, 0), (60, 127), (1980, 0)]),
            changed(1020)
        );
        let slow = played(&[(0, 127), (960, 40), (10, 0), (10, 40), (10, 127), (2010, 0)]);
        assert_eq!(slow[4], (990, 1.0));
        // So does the end of a round that has the pedal down, for the beginning of the next.
        let round = [(192, 1.0), (3840, 0.0)];
        assert_eq!(played(&[(0, 127)]), round);
        assert_eq!(played(&[(5, 127)]), round);
        assert_eq!(played(&[(300, 127)]), [(300, 1.0), (3840, 0.0)]);
        assert_eq!(played(&[(0, 127), (3835, 0)]), [(187, 1.0), (3835, 0.0)]);

    }

    /// What the pedal of the file catches, a later one catches as well.
    #[test]
    fn a_change_of_pedal_takes_no_note_away() {
        // The pedal is up from 960 to 970 in the file, and to 1152 here.
        let track = vec![
            (0, control(1, 64, 127)),
            // One key goes up with the pedal, one before it is down again, and one after that.
            (0, key(1, 40, 9)),
            (0, key(1, 45, 9)),
            (0, key(1, 50, 9)),
            (960, control(1, 64, 0)),
            (0, key(1, 40, 0)),
            (0, key(1, 60, 9)),
            (5, key(1, 45, 0)),
            (5, control(1, 64, 127)),
            (20, key(1, 50, 0)),
            // This one is struck again before the pedal is there.
            (0, key(1, 60, 0)),
            (10, key(1, 60, 9)),
            (20, key(1, 60, 0)),
            (2820, control(1, 64, 0)),
        ];
        // The same keys in another part are nothing to these, whether it is chosen or not.
        let other = [40, 45, 50, 60].map(|one| [(245, key(2, one, 9)), (0, key(2, one, 0))]);
        let file = read(&[track, other.into_iter().flatten().collect()]);
        for is_other in [false, true] {
            let score = file.score(&[true, is_other]);
            let ends = score.steps.iter().filter_map(|step| match step.what {
                What::End(note) if file.notes[note].strike.part == 0 => {
                    Some((file.notes[note].strike.key, step.at))
                }
                _ => None,
            });
            let mut ends: Vec<_> = ends.collect();
            ends.sort_unstable();
            assert_eq!(
                ends,
                [(40, 960), (45, 965), (50, 1152), (60, 1000), (60, 1152)]
            );
        }
    }

    #[test]
    fn every_note_ends_after_it_begins() {
        let file = read(&[vec![
            // Up at once, struck again without going up, and ended with all others.
            (0, key(1, 60, 100)),
            (0, key(1, 60, 0)),
            (10, key(1, 61, 100)),
            (10, key(1, 61, 100)),
            (10, control(1, 123, 0)),
            // Never up, up without having been down, and at the very end.
            (0, key(1, 62, 100)),
            (0, key(1, 63, 0)),
            (5000, key(1, 64, 100)),
        ]]);
        let ends: Vec<_> = notes(&file).iter().map(|note| (note.0, note.1)).collect();
        assert_eq!(ends, [(0, 1), (10, 20), (20, 30), (30, 5030), (5030, 5510)]);
    }

    /// Hours of silence before the first note are left out, in whole bars, so that a loop stays one.
    #[test]
    fn the_music_begins_with_the_bar_of_the_first_note() {
        let waltz = vec![0xff, 0x58, 4, 3, 2, 24, 8];
        let file = read(&[vec![
            (0, waltz),
            (0, tempo(200)),
            (1, control(1, 64, 127)),
            (1440 * 80_000 + 479, key(1, 60, 100)),
            (10, key(1, 60, 0)),
            (1440 * 80_000, key(1, 60, 100)),
            (10, key(1, 60, 0)),
        ]]);
        let score = file.score(&[true]);
        assert_eq!(notes(&file)[0], (480, 490, 60, 0.0));
        assert_eq!(score.length, 1440 * 80_001);
        // At this tempo, it is up for 320 ticks between two rounds.
        assert_eq!(pedals(&score), [(320, 1.0), (score.length, 0.0)]);
        // Those in the middle stay.
        assert!((score.seconds() - 72_000.9).abs() < 1e-6);
    }

    #[test]
    fn frames_of_time_do_not_care_for_a_tempo() {
        for (frames, second) in [(24, 24), (25, 25), (29, 30), (30, 30)] {
            // A negative number of frames, then the ticks in one.
            let division = (256 - frames) * 256 + 40;
            let ticks = 40 * second;
            let bytes = file(
                0,
                division,
                &[vec![
                    (0, tempo(33)),
                    (0, key(1, 60, 1)),
                    (3 * ticks, key(1, 60, 0)),
                ]],
            );
            let score = File::read(&bytes).expect("a valid file").score(&[true]);
            let expected = if frames == 29 { 3.003 } else { 3.0 };
            let seconds = score.paces.seconds(f64::from(3 * ticks));
            assert!((seconds - expected).abs() < 1e-5, "{frames}: {seconds}");
        }
    }

    #[test]
    fn what_cannot_be_played_says_why() {
        let note = || vec![(0, key(1, 60, 100)), (480, key(1, 60, 0))];
        let many = |count: usize| {
            let mut track = Vec::new();
            for _ in 0..count {
                track.extend([(1, key(1, 60, 100)), (1, key(1, 60, 0))]);
            }
            file(0, 480, &[track])
        };
        let long = vec![
            (0, tempo(20)),
            (0, key(1, 60, 1)),
            (0x0fff_ffff, key(1, 60, 1)),
        ];
        // A track without notes, whose pedal is that of many parts.
        let mut everywhere = vec![note(); MOST_PARTS];
        let foot = (0..5_000).map(|count| (5, control(1, 64, [0, 127][count % 2])));
        everywhere.push(foot.collect());
        for (bytes, reason) in [
            (Vec::new(), "no MIDI file"),
            (b"<html>".to_vec(), "no MIDI file"),
            (b"MThd".to_vec(), "damaged"),
            (file(7, 480, &[note()]), "damaged"),
            (file(1, 0, &[note()]), "damaged"),
            (file(1, 0x8028, &[note()]), "damaged"),
            (file(1, 0xe700, &[note()]), "damaged"),
            (file(2, 480, &[note(), note()]), "several pieces"),
            (file(1, 480, &[]), "no notes"),
            (
                file(1, 480, &[vec![(0, tempo(90)), (9, key(1, 60, 0))]]),
                "no notes",
            ),
            (file(1, 480, &vec![note(); MOST_PARTS + 1]), "129 parts"),
            (many(MOST_NOTES + 1), "100001 notes"),
            (file(1, 480, &everywhere), "bends and the like"),
            (vec![0; MOST_BYTES + 1], "2 MB"),
            (file(1, 480, &[long]), "466 hours"),
        ] {
            let error = File::read(&bytes).map(|_| ()).expect_err(reason);
            assert!(error.contains(reason), "{reason}: {error}");
        }
        assert_eq!(
            File::read(&many(MOST_NOTES))
                .expect("just as many")
                .notes
                .len(),
            MOST_NOTES
        );
    }

    /// Whatever is read can be played: it is in order, and within its loop.
    fn check(file: &File) {
        for chosen in [
            vec![true; file.parts.len()],
            file.usual(false),
            file.usual(true),
        ] {
            let score = file.score(&chosen);
            assert!(score.length > 0 && score.seconds() >= SHORTEST_LOOP - 1e-6);
            assert!(score.seconds() <= 3600.0 * MOST_HOURS);
            assert!(
                score
                    .steps
                    .is_sorted_by_key(|step| (step.at, step.what.order()))
            );
            assert!(
                score
                    .steps
                    .iter()
                    .all(|step| (0..=score.length).contains(&step.at))
            );
        }
        for note in &file.notes {
            let Strike {
                bend,
                pressure,
                timbre,
                ..
            } = note.strike;
            assert!(note.start < note.end && bend.abs() <= WIDEST_RANGE);
            assert!(
                [pressure, timbre]
                    .iter()
                    .all(|value| (0.0..=1.0).contains(value))
            );
        }
    }

    /// A song with something of everything.
    fn song() -> Vec<u8> {
        let mut next = numbers(5);
        let mut byte = move |end: usize| u8::try_from(next(end)).expect("small numbers");
        let tracks = (1..=4).map(|channel| {
            let mut track = vec![(0, name(b"A name"))];
            for _ in 0..60 {
                let after = u32::from(byte(200));
                track.push(match byte(8) {
                    0 => (after, bend(channel, i16::from(byte(128)) * 100 - 6400)),
                    1 => (
                        after,
                        control(
                            channel,
                            [1, 6, 64, 74, 100, 101, 121, 123][usize::from(byte(8))],
                            byte(128),
                        ),
                    ),
                    2 => (after, vec![0xd0 | channel, byte(128)]),
                    3 => (after, tempo(40 + u32::from(byte(200)))),
                    4 => (after, vec![0xa0 | channel, 60 + byte(12), byte(128)]),
                    _ => (after, key(channel, 60 + byte(12), byte(2) * 90)),
                });
            }
            track
        });
        file(1, 96, &tracks.collect::<Vec<_>>())
    }

    #[test]
    fn a_file_that_is_cut_off_plays_as_far_as_it_goes() {
        let song = song();
        let whole = File::read(&song).expect("a valid file");
        check(&whole);
        assert!(!whole.is_damaged);
        let mut read = 0;
        for end in 0..song.len() {
            if let Ok(file) = File::read(&song[..end]) {
                // Without the last byte, a length of 0, everything is still there.
                assert!(file.is_damaged || end == song.len() - 1, "{end}");
                assert!(file.notes.len() <= whole.notes.len());
                check(&file);
                read += 1;
            }
        }
        assert!(read > song.len() * 3 / 4);
    }

    #[test]
    fn a_file_with_wrong_bytes_does_no_harm() {
        let song = song();
        let mut next = numbers(1);
        let mut read = 0;
        for _ in 0..20_000 {
            let mut bytes = song.clone();
            for _ in 0..=next(6) {
                let end = [40, bytes.len()][next(3).min(1)];
                let at = next(end);
                bytes[at] = u8::try_from(next(256)).expect("a byte");
            }
            if let Ok(file) = File::read(&bytes) {
                check(&file);
                read += 1;
            }
        }
        assert!(read > 5_000, "{read}");
    }
}

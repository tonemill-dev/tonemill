//! Reads MIDI files, which come from strangers. Whatever is in one, this gives music within the bounds
//! below, or says in a sentence why not.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use midly::{Format, Fps, MetaMessage, MidiMessage, Timing, TrackEventKind};
use tonemill::{Amount, Tempo};

use crate::engine::CATCHES;
use crate::melodies::To;
use crate::score::{Paces, SHORTEST, Score, Step, Strike, What, Who, sorted};

/// The longest file that is read, in bytes.
pub(crate) const MOST_BYTES: usize = 2_000_000;
const MOST_NOTES: usize = 100_000;
const MOST_PARTS: usize = 128;
/// Of bends, pressures, timbres and the pedal, for all parts that hear them.
const MOST_CHANGES: usize = 500_000;
/// Of messages, counted once for each part that they reach, so that a small file is not much to read.
const MOST_HEARD: usize = 20_000_000;
const MOST_HOURS: f64 = 24.0;
/// The most characters of a name that are kept.
const LONGEST_NAME: usize = 60;
/// The shortest loop, in seconds. A shorter one would be a tone of its own, and much to do.
const SHORTEST_LOOP: f64 = 0.5;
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
    /// Before this time, another value takes the place of this one.
    until: i64,
    who: Who,
    to: To,
}

/// The pedal of a part, from 0 to 1.
#[derive(Debug)]
struct Pressed {
    at: i64,
    /// Before this time, another value takes the place of this one.
    until: i64,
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
            for (at, micros) in &read.tempos {
                let milli_bpm = 60_000_000_000_u64.checked_div((*micros).into());
                let milli_bpm = milli_bpm.map(|one| u32::try_from(one).unwrap_or(u32::MAX));
                if let Some(tempo) = milli_bpm.and_then(Tempo::from_milli_bpm) {
                    paces.add(*at, tempo);
                }
            }
        }
        let meters = read.meters.iter();
        let bars = meters.map(|(at, meter)| (*at, bar(quarter, *meter)));
        let bars: Vec<_> = bars.collect();
        Music::new(&read, &paces)?.file(&paces, &bars, read.is_damaged)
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
        let moves = moves.map(|&Moved { at, who, to, .. }| (at, What::Move { who, to, length: 0 }));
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
        let pedals = pedals.into_iter();
        let pedals = pedals.map(|(at, to)| (at, What::Pedal { to, length: 0 }));
        let notes = notes.flat_map(|(id, note)| {
            [
                (note.start, What::Start(id, note.strike)),
                (note.end, What::End(id)),
            ]
        });
        // Without a change, the tempo of the beginning holds for all.
        let tempos = self.paces.iter().filter(|_| self.paces.iter().len() > 1);
        let tempos = tempos.map(|(at, tempo)| (at, What::Tempo(tempo)));
        let steps = notes.chain(moves).chain(pedals).chain(tempos);
        let steps: Vec<_> = steps.map(|(at, what)| Step { at, what }).collect();
        Score::new(self.length, &steps, self.paces.clone())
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
fn bar(quarter: NonZeroU32, (count, power): (u8, u8)) -> i64 {
    let quarter = i64::from(quarter.get());
    let bar = (4 * quarter * i64::from(count)) >> power.min(6);
    if (1..=8 * quarter).contains(&bar) {
        bar
    } else {
        4 * quarter
    }
}

/// The beginning of the bar with this time. Each meter begins a bar, and holds until the next one.
fn bar_begins(bars: &[(i64, i64)], at: i64) -> i64 {
    let (start, length) = bars[bars.partition_point(|(start, _)| *start <= at) - 1];
    at - (at - start) % length
}

/// The end of the bar before this time, which is not the beginning of the music.
fn bar_ends(bars: &[(i64, i64)], at: i64) -> i64 {
    let next = bars.partition_point(|(start, _)| *start < at);
    let (start, length) = bars[next - 1];
    let end = start + (at - start + length - 1) / length * length;
    bars.get(next).map_or(end, |(next, _)| end.min(*next))
}

/// What the tracks say, in the order of time.
#[derive(Debug, Default)]
struct Tracks {
    names: Vec<String>,
    /// When each of them ends.
    ends: Vec<i64>,
    told: Vec<Told>,
    /// Microseconds in a quarter note.
    tempos: Vec<(i64, u32)>,
    /// How many notes a bar has, and which power of 2 divides a whole note into them. The first one is
    /// from the beginning.
    meters: Vec<(i64, (u8, u8))>,
    is_damaged: bool,
}

impl Tracks {
    fn read(tracks: midly::TrackIter<'_>) -> Self {
        let mut read = Self {
            meters: vec![(0, (4, 2))],
            ..Self::default()
        };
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
                        read.meters.push((at, (count, power)));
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
            read.ends.push(at);
            read.is_damaged |= !is_whole;
        }
        read.is_damaged |= read.names.len() < count;
        // What comes at the same time stays in the order of the tracks.
        read.told = sorted(&read.told, |told| (told.at, 0));
        read.tempos = sorted(&read.tempos, |(at, _)| (*at, 0));
        read.meters = sorted(&read.meters, |(at, _)| (*at, 0));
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

/// Where a channel has what moves notes.
#[derive(Debug, Clone, Copy)]
struct Hands {
    /// From -1 to 1, and how far that goes, in semitones and cents.
    bend: f64,
    range: [f64; 2],
    pressure: f64,
    timbre: f64,
}

/// A part while its events go by.
#[derive(Debug)]
struct Line {
    /// The note of each key that is down, and how many these are.
    down: [Option<usize>; 128],
    count: usize,
    /// Those of its own channel, and of the one that speaks for all in its zone.
    hands: [Hands; 2],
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
/// Which hands of a part a message moves.
const OWN: usize = 0;
const ZONE: usize = 1;
/// Values with a number: how far a channel bends, and how many channels have a single note each, so
/// that each note has its own bend, pressure and timbre. These channels are a zone, and the first or the
/// last channel of all speaks for it.
const BEND_RANGE: [u8; 2] = [0, 0];
const SINGLE_NOTES: [u8; 2] = [0, 6];
const NO_NUMBER: [u8; 2] = [127, 127];

impl Music {
    /// The parts without their notes yet.
    fn parts(read: &Tracks) -> Result<Self, String> {
        // For each track and channel.
        let mut counts = BTreeMap::new();
        for one in &read.told {
            if matches!(one.message, MidiMessage::NoteOn { vel, .. } if vel.as_int() > 0) {
                *counts.entry((one.track, one.channel)).or_insert(0) += 1;
            }
        }
        let count = counts.values().sum();
        if count == 0 {
            return Err("There are no notes in this file.".to_owned());
        }
        if count > MOST_NOTES {
            return Err(too_many(count, "notes", MOST_NOTES));
        }
        if counts.len() > MOST_PARTS {
            return Err(too_many(counts.len(), "parts", MOST_PARTS));
        }
        let mut music = Self::default();
        for ((track, channel), notes) in counts {
            music.parts.push(Part {
                name: read.names[track].clone(),
                track: track + 1,
                channel: channel + 1,
                is_drums: channel == DRUMS,
                notes,
            });
            music.lines.push(Line {
                down: [None; 128],
                count: 0,
                hands: [Hands::AT_REST; 2],
                pedal: 0.0,
                moved: [None; 3],
            });
        }
        Ok(music)
    }

    fn new(read: &Tracks, paces: &Paces) -> Result<Self, String> {
        let mut music = Self::parts(read)?;
        // The place of the part of each track and channel, and those on each channel.
        let mut known = BTreeMap::new();
        let mut on = [const { Vec::new() }; 16];
        for (place, part) in music.parts.iter().enumerate() {
            known.insert((part.track - 1, part.channel - 1), place);
            on[usize::from(part.channel - 1)].push(place);
        }
        let mut numbers = vec![[NO_NUMBER; 16]; read.names.len()];
        // The zone of the first channel, and that of the last one.
        let mut zones = [0..0, 0..0];
        // Whom a message means, and which hands of them.
        let mut whom = Vec::new();
        let mut heard = 0;
        for one in &read.told {
            // One message can mean many parts, so a small file could fill the memory.
            let changes = music.moves.len() + music.pedals.len();
            if changes > MOST_CHANGES {
                return Err(too_many(changes, "bends and the like", MOST_CHANGES));
            }
            let (at, channel) = (one.at, one.channel);
            let zone = match channel {
                0 => Some(0),
                15 => Some(1),
                _ => None,
            };
            let number = &mut numbers[one.track][usize::from(channel)];
            if let MidiMessage::Controller { controller, value } = one.message {
                match (controller.as_int(), zone) {
                    (controller::NUMBER, _) => number[0] = value.as_int(),
                    (controller::NUMBER_REST, _) => number[1] = value.as_int(),
                    (controller, _) if controller::OWN_NUMBERS.contains(&controller) => {
                        *number = NO_NUMBER;
                    }
                    (controller::VALUE, Some(zone)) if *number == SINGLE_NOTES => {
                        let count = usize::from(value.as_int().min(15));
                        let before = zones[zone].clone();
                        zones[zone] = [1..1 + count, 15 - count..15][zone].clone();
                        for &place in on[before].iter().flatten() {
                            music.lines[place].hands = [Hands::AT_REST; 2];
                        }
                        for &place in on[zones[zone].clone()].iter().flatten() {
                            music.parts[place].is_drums = false;
                            music.lines[place].hands[OWN].range = [RANGE_OF_ONE_NOTE, 0.0];
                        }
                    }
                    _ => {}
                }
            }
            let number = *number;
            let mut own = usize::from(channel)..usize::from(channel) + 1;
            whom.clear();
            if number == BEND_RANGE && is_value(one.message) {
                // How far one channel of a zone bends holds for all of them.
                let mut zones = zones.iter().filter(|zone| zone.contains(&own.start));
                own = zones.next().cloned().unwrap_or(own);
            }
            match known.get(&(one.track, channel)) {
                // A track with notes means its own. One without any speaks for all on its channel.
                Some(place) if own.len() == 1 => whom.push((*place, OWN)),
                _ => whom.extend(on[own].iter().flatten().map(|place| (*place, OWN))),
            }
            if let Some(zone) = zone {
                let all = on[zones[zone].clone()].iter().flatten();
                whom.extend(all.map(|place| (*place, ZONE)));
            }
            heard += whom.len();
            if heard > MOST_HEARD {
                return Err(too_many(heard, "messages for its parts", MOST_HEARD));
            }
            for &(place, hands) in &whom {
                music.take(place, hands, at, one.message, number, paces);
            }
        }
        // Keys that never go up do so at the end of their track.
        let quarter = i64::from(paces.quarter.get());
        for (line, part) in music.lines.iter().zip(&music.parts) {
            for note in line.down.iter().flatten() {
                let note = &mut music.notes[*note];
                note.end = read.ends[part.track - 1].max(note.start + quarter);
            }
        }
        Ok(music)
    }

    /// Takes a message for a part, which moves these hands of it.
    fn take(
        &mut self,
        place: usize,
        hands: usize,
        at: i64,
        message: MidiMessage,
        number: [u8; 2],
        paces: &Paces,
    ) {
        match message {
            // A key of the channel that speaks for a zone is no key of the others.
            MidiMessage::NoteOn { .. }
            | MidiMessage::NoteOff { .. }
            | MidiMessage::Aftertouch { .. }
                if hands == ZONE => {}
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
                        until: at,
                        who: Who::Note(note),
                        to: To::Pressure(share(vel.as_int())),
                    });
                }
            }
            MidiMessage::ChannelAftertouch { vel } => {
                self.lines[place].hands[hands].pressure = share(vel.as_int());
                self.go(place, at, To::Pressure(self.lines[place].pressure()), paces);
            }
            MidiMessage::PitchBend { bend } => {
                self.lines[place].hands[hands].bend = bend.as_f64();
                self.go(place, at, To::Bend(self.lines[place].bend()), paces);
            }
            MidiMessage::Controller { controller, value } => {
                let told = [controller.as_int(), value.as_int()];
                self.control(place, hands, at, told, number, paces);
            }
            MidiMessage::ProgramChange { .. } => {}
        }
    }

    /// Takes a controller and its value for a part, which move these hands of it.
    fn control(
        &mut self,
        place: usize,
        hands: usize,
        at: i64,
        [controller, value]: [u8; 2],
        number: [u8; 2],
        paces: &Paces,
    ) {
        let line = &mut self.lines[place];
        match controller {
            controller::VALUE | controller::VALUE_REST if number == BEND_RANGE => {
                let half = usize::from(controller == controller::VALUE_REST);
                line.hands[hands].range[half] = value.into();
                self.go(place, at, To::Bend(self.lines[place].bend()), paces);
            }
            controller::PEDAL => self.press(place, at, share(value), paces),
            controller::TIMBRE => {
                // 64 is the middle, but not half of 127.
                let value = f64::from(value);
                line.hands[hands].timbre = (value / 128.0).max((value - 1.0) / 126.0);
                self.go(place, at, To::Timbre(self.lines[place].timbre()), paces);
            }
            controller::RESET => {
                // The one that speaks for all does so here too.
                for hands in &mut line.hands[..=hands] {
                    (hands.bend, hands.pressure) = (0.0, 0.0);
                }
                self.go(place, at, To::Bend(self.lines[place].bend()), paces);
                self.go(place, at, To::Pressure(self.lines[place].pressure()), paces);
                self.press(place, at, 0.0, paces);
            }
            controller::SILENCE | controller::ALL_END..=127 if line.count > 0 => {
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
        line.count += 1;
        let strike = Strike {
            part: number(place),
            key,
            velocity: Amount::clamped(share(velocity)),
            bend: line.bend(),
            pressure: line.pressure(),
            timbre: line.timbre(),
        };
        self.notes.push(Note {
            start: at,
            end: at + 1,
            strike,
        });
    }

    fn end(&mut self, place: usize, at: i64, key: u8) {
        let line = &mut self.lines[place];
        if let Some(note) = line.down[usize::from(key)].take() {
            line.count -= 1;
            let note = &mut self.notes[note];
            note.end = at.max(note.start + 1);
        }
    }

    /// Lets all notes of a part go somewhere. The next ones begin there by themselves.
    fn go(&mut self, place: usize, at: i64, to: To, paces: &Paces) {
        let line = &mut self.lines[place];
        if line.count == 0 && line.pedal == 0.0 {
            return;
        }
        let last = &mut line.moved[match to {
            To::Bend(_) => 0,
            To::Pressure(_) => 1,
            To::Timbre(_) => 2,
        }];
        let before = last.map(|place| &mut self.moves[place]);
        if let Some(before) = before.filter(|before| at < before.until) {
            before.to = to;
        } else {
            *last = Some(self.moves.len());
            let (who, until) = (Who::Part(number(place)), step_ends(at, paces));
            self.moves.push(Moved { at, until, who, to });
        }
    }

    fn press(&mut self, place: usize, at: i64, to: f64, paces: &Paces) {
        self.lines[place].pedal = to;
        let part = number(place);
        // However briefly the pedal goes up, notes end with it.
        let is_same = |before: &&mut Pressed| {
            before.part == part && at < before.until && (before.to >= CATCHES) == (to >= CATCHES)
        };
        if let Some(before) = self.pedals.last_mut().filter(is_same) {
            before.to = to;
            return;
        }
        let until = step_ends(at, paces);
        self.pedals.push(Pressed {
            at,
            until,
            part,
            to,
        });
    }

    /// The file in its own time, from the bar with the first note to the end of the one with the last.
    fn file(self, paces: &Paces, bars: &[(i64, i64)], is_damaged: bool) -> Result<File, String> {
        let Self {
            parts,
            mut notes,
            mut moves,
            mut pedals,
            ..
        } = self;
        let first = notes.iter().map(|note| note.start).min().unwrap_or(0);
        let last = notes.iter().map(|note| note.end).max().unwrap_or(0);
        let (first, end) = (bar_begins(bars, first), bar_ends(bars, last));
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

impl Hands {
    const AT_REST: Self = Self {
        bend: 0.0,
        range: [USUAL_RANGE, 0.0],
        pressure: 0.0,
        timbre: 0.5,
    };
}

/// What the hands of its own channel and those of its zone do together, as the specification leaves to
/// each program: bends and timbres add up, and the harder pressure counts.
impl Line {
    fn bend(&self) -> f64 {
        let bends = self.hands.iter().map(|hands| {
            let [semitones, cents] = hands.range;
            hands.bend * (semitones + cents / 100.0).min(WIDEST_RANGE)
        });
        bends.sum::<f64>().clamp(-WIDEST_RANGE, WIDEST_RANGE)
    }

    fn pressure(&self) -> f64 {
        let [own, zone] = self.hands.map(|hands| hands.pressure);
        own.max(zone)
    }

    fn timbre(&self) -> f64 {
        let [own, zone] = self.hands.map(|hands| hands.timbre);
        (own + zone - 0.5).clamp(0.0, 1.0)
    }
}

/// Before which time a value takes the place of one from this time.
fn step_ends(at: i64, paces: &Paces) -> i64 {
    #[expect(clippy::cast_precision_loss, reason = "for a short time from here")]
    let seconds = paces.seconds(at as f64);
    #[expect(clippy::cast_possible_truncation, reason = "a few ticks more")]
    let until = paces.at(seconds + SHORTEST).ceil() as i64;
    until
}

fn is_value(message: MidiMessage) -> bool {
    use controller::{VALUE, VALUE_REST};
    matches!(message, MidiMessage::Controller { controller, .. }
        if [VALUE, VALUE_REST].contains(&controller.as_int()))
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
        // Nor is it when a number of a maker is.
        for own in [98, 99] {
            let values = [(101, 0), (100, 0), (own, 1), (6, 3)];
            track.extend(values.map(|(controller, value)| (0, control(1, controller, value))));
        }
        track.extend([(0, bend(1, -8192)), (0, key(1, 60, 100))]);
        track.push((1, key(1, 60, 0)));
        track.extend(range(1, 127, 0));
        track.push((0, key(1, 60, 100)));
        // Back to the beginning.
        track.extend([(480, control(1, 121, 0)), (0, key(1, 61, 9))]);
        let bends: Vec<_> = notes(&read(&[track])).iter().map(|note| note.3).collect();
        assert_eq!(bends, [-12.5, -WIDEST_RANGE, 0.0]);
    }

    /// Which channels have a single note each: so many beside the first or the last one, which speaks for
    /// them.
    fn single(speaker: u8, count: u8) -> Vec<After> {
        let values = [(101, 0), (100, 6), (6, count)].into_iter();
        let zone = values.map(|(controller, value)| (0, control(speaker, controller, value)));
        zone.collect()
    }

    /// Its hands move all notes of the zone, and add to what each finger does.
    #[test]
    fn one_channel_speaks_for_those_with_a_single_note() {
        let mut track = single(1, 3);
        // How far one of them bends holds for the others too. The fifth channel is none of them.
        track.extend([(101, 0), (100, 0), (6, 24)].map(|(what, to)| (0, control(3, what, to))));
        for channel in [2, 3, 5] {
            track.extend([(0, bend(channel, 4096)), (0, key(channel, 60, 100))]);
        }
        track.extend([
            (100, bend(1, -4096)),
            (100, vec![0xd0, 127]),
            (100, control(1, 74, 0)),
            (100, control(1, 121, 0)),
            // It has notes of its own, which are none of the others.
            (0, key(1, 40, 100)),
            (80, key(1, 40, 0)),
        ]);
        let file = read(&[track]);
        let bends = |file: &File| notes(file).iter().map(|one| one.3).collect::<Vec<_>>();
        assert_eq!(bends(&file), [12.0, 12.0, 1.0, 0.0]);
        let score = file.score(&[false, true, false, false]);
        let part = Who::Part(1);
        let expected = [
            (100, part, To::Bend(11.0)),
            (200, part, To::Pressure(1.0)),
            (300, part, To::Timbre(0.0)),
            (400, part, To::Bend(0.0)),
            (400, part, To::Pressure(0.0)),
        ];
        assert_eq!(moves(&score), expected);
        assert_eq!(moves(&file.score(&[false, false, false, true])), []);

        // Another zone takes the place of the one before.
        let mut track = [single(1, 3), single(1, 1)].concat();
        for channel in [2, 3] {
            track.extend([(0, bend(channel, 4096)), (0, key(channel, 60, 100))]);
        }
        assert_eq!(bends(&read(&[track])), [24.0, 1.0]);

        // The last channel speaks for those before it.
        let mut track = single(16, 2);
        for channel in [2, 13, 14, 15] {
            track.extend([(0, bend(channel, 4096)), (0, key(channel, 60, 100))]);
        }
        assert_eq!(bends(&read(&[track])), [1.0, 1.0, 24.0, 24.0]);
    }

    /// A note begins with what holds at its start, and hears what comes after it, however soon.
    #[test]
    fn a_note_hears_a_bend_that_follows_at_once() {
        let file = read(&[vec![
            (0, key(1, 60, 100)),
            (480, bend(1, 4096)),
            (0, key(1, 64, 100)),
            (1, bend(1, 0)),
            (480, key(1, 60, 0)),
            (0, key(1, 64, 0)),
        ]]);
        assert_eq!(notes(&file)[1].3, 1.0);
        let part = Who::Part(0);
        let expected = [(480, part, To::Bend(1.0)), (481, part, To::Bend(0.0))];
        assert_eq!(moves(&file.score(&[true])), expected);
    }

    /// Each note on a channel of its own, as keyboards write them that feel each finger.
    #[test]
    fn channels_with_a_single_note_bend_far_and_share_a_pedal() {
        let mut track = single(1, 15);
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
        assert_eq!(pedals(&score), [(0, 1.0), (score.length, 0.0)]);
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
        let up_and_down = [(0, 1.0), (480, 0.0), (481, 1.0)];
        assert_eq!(
            pedals(&file.score(&[true, false])),
            [&up_and_down[..], &[(1440, 0.0)]].concat()
        );
        assert_eq!(
            pedals(&file.score(&[true, true])),
            [(0, 1.0), (480, 0.0), (481, 1.0), (1920, 0.0)]
        );
        assert_eq!(
            pedals(&file.score(&[false, true])),
            [(960, 1.0), (1920, 0.0)]
        );
        assert_eq!(pedals(&file.score(&[false, false])), []);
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
            (0, key(1, 61, 100)),
            (10, control(1, 120, 0)),
            // Never up, up without having been down, and at the very end.
            (0, key(1, 62, 100)),
            (0, key(1, 63, 0)),
            (5000, key(1, 64, 100)),
        ]]);
        let ends: Vec<_> = notes(&file).iter().map(|note| (note.0, note.1)).collect();
        assert_eq!(
            ends,
            [
                (0, 1),
                (10, 20),
                (20, 30),
                (30, 40),
                (40, 5040),
                (5040, 5520)
            ]
        );
        // A drone goes on to the end of its track, whatever the others do.
        let song = vec![(0, key(1, 60, 9)), (9000, key(1, 60, 0))];
        let file = read(&[vec![(0, key(2, 30, 9)), (7000, name(b"The end"))], song]);
        assert_eq!(notes(&file)[0].1, 7000);
    }

    #[test]
    fn a_pedal_catches_keys_that_go_up_with_it() {
        let track = vec![
            (0, key(1, 60, 9)),
            (480, key(1, 60, 0)),
            (0, control(1, 64, 127)),
            (480, control(1, 121, 0)),
        ];
        let steps = read(&[track]).score(&[true]).steps;
        let order: Vec<_> = steps.iter().map(|step| (step.at, step.what)).collect();
        let pedal = |to| What::Pedal { to, length: 0 };
        assert_eq!(order[1..3], [(480, pedal(1.0)), (480, What::End(0))]);
        // All controllers go back, and the pedal with them.
        assert!(order[3..].contains(&(960, pedal(0.0))));
    }

    /// 480 ticks are a quarter note.
    #[test]
    fn the_loop_has_whole_bars() {
        let meter = |count| vec![0xff, 0x58, 4, count, 2, 24, 8];
        let length = |track: &[After]| read(&[track.to_vec()]).length;
        let long = |after, ticks| [(after, key(1, 60, 9)), (ticks, key(1, 60, 0))];
        let [upbeat, after] = [long(0, 480), long(0, 960)];
        let upbeat = [&[(0, meter(1))], &upbeat[..], &[(0, meter(4))], &after];
        assert_eq!(length(&upbeat.concat()), 480 + 1920);
        // A bar of 4/4, as nothing else is said, and one of 3/4.
        let waltz = [&long(0, 1920)[..], &[(0, meter(3))], &long(0, 10)];
        assert_eq!(length(&waltz.concat()), 1920 + 1440);
        // A meter that comes in the middle of a bar begins one, also as the first of the music.
        let early = [&long(0, 100)[..], &[(100, meter(3))]];
        assert_eq!(length(&early.concat()), 480);
        let late = [&[(700, meter(3))], &long(1440 + 5, 100)[..]];
        let file = read(&[late.concat()]);
        assert_eq!((notes(&file)[0].0, file.length), (5, 1440));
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
        assert_eq!(pedals(&score), [(0, 1.0), (score.length, 0.0)]);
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
        // And one that says what nobody hears, as no key is down.
        let mut silent = vec![note(); MOST_PARTS];
        silent.push(vec![(500, vec![0xd0, 9]); 200_000]);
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
            (file(1, 480, &silent), "messages for its parts"),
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

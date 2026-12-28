//! An instrument that plays a melody in a running core, and everything that a listener can change
//! meanwhile.
//!
//! Both sides of the core run on one thread here. Whoever calls [`Engine::compute`] decides how far
//! ahead of the loudspeaker that is.

use std::num::NonZeroU32;

use tonemill::audio::{AudioIo, AudioSide};
use tonemill::condition::Condition;
use tonemill::control::{ControlSide, Core};
use tonemill::curve::{Curve, Point, Shape};
use tonemill::edit::{Change, Edit};
use tonemill::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill::node::Session;
use tonemill::nodes::{compressor, sink, synthesizer};
use tonemill::parameter::Value;
use tonemill::preset::Preset;
use tonemill::registry::Registry;
use tonemill::unit::{Decibels, Plain, Seconds};
use tonemill::{
    Amount, Audio, Flicks, Meter, NoteAction, NoteId, Pitch, Position, SampleRate, Tempo, Transport,
};

use crate::instruments::{INSTRUMENTS, Instrument};
use crate::melodies::{BAR, Melody};
use crate::text::{self, At, Described, Sound};

const INSTRUMENT: NodeId = NodeId::from_name("instrument");
/// Holds down what is so loud that it could hurt. All presets stay below it, and pass bit for bit.
const GUARD: NodeId = NodeId::from_name("guard");
const SPEAKERS: NodeId = NodeId::from_name("speakers");

/// From this mean level on, the guard holds the sound down. A sine at full scale has 0 dB.
const LOUDEST: f64 = -9.0;
/// How long a number takes to where a listener moves it, so that no step is heard. That is shorter
/// than the time between two moves of a hand.
const GLIDE: Flicks = Flicks::new(Flicks::PER_SECOND / 50);
/// The slowest and the fastest tempo, in quarter notes in a minute.
pub(crate) const TEMPOS: [u32; 2] = [40, 200];
/// What counts as silence, as a peak: -100 dB.
const SILENT: f32 = 1e-5;

/// The node types of the page and no others, as each one makes the program larger.
pub(crate) fn types() -> Registry<f32> {
    let mut types = Registry::new();
    let added = types.insert(compressor::Compressor);
    let added = INSTRUMENTS
        .iter()
        .fold(added, |added, one| added.and((one.add)(&mut types)));
    added.expect("each type describes itself, and has a name of its own");
    types
}

pub(crate) struct Engine {
    control: ControlSide<f32>,
    audio: AudioSide<f32>,
    sound: Sound,
    /// What the sound was before somebody changed it.
    origin: Preset,
    transport: Transport,
    tempo: Tempo,
    melody: &'static Melody,
    playing: Option<Playing>,
    /// When the present node comes in. What is sent for an earlier time would go to the one before.
    since: Flicks,
    /// What the page has not been told yet.
    events: Vec<Event>,
}

/// The way through a melody that is repeated.
struct Playing {
    /// Its starts and ends in the order of time, with ends before starts.
    steps: Vec<Step>,
    /// How often the melody was played to its end, and the next step.
    rounds: i64,
    next: usize,
    /// The length of the loop in sixteenths.
    length: u32,
    held: Vec<Held>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Step {
    /// In sixteenths from the start of the loop.
    at: u32,
    /// The place of the note in the melody.
    note: usize,
    /// How it is struck, or `None` for its end.
    start: Option<(Pitch, Amount)>,
}

/// A note that sounds.
#[derive(Debug, Clone, Copy)]
struct Held {
    id: NoteId,
    pitch: Pitch,
    velocity: Amount,
}

/// What changes for somebody who looks at the sound.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Event {
    /// The sample from which on it holds.
    pub(crate) sample: u64,
    /// The frequencies of all notes that are held, in hertz.
    pub(crate) held: Vec<f64>,
    /// Whether a note starts here.
    pub(crate) is_strike: bool,
}

/// Some sound, and what belongs to it.
#[derive(Debug, Default)]
pub(crate) struct Computed {
    /// The left channel, and then the right one.
    pub(crate) channels: [Vec<f32>; 2],
    pub(crate) events: Vec<Event>,
    /// Whether the guard holds it down.
    pub(crate) is_held_down: bool,
    pub(crate) is_silent: bool,
    /// What the core reports, for a log.
    pub(crate) reports: Vec<String>,
}

impl AudioIo<f32> for Computed {
    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        for (channel, samples) in self.channels.iter_mut().zip(sound.channels()) {
            channel.extend_from_slice(samples);
        }
    }
}

impl Engine {
    /// A core for this rate, with the first instrument at its defaults.
    pub(crate) fn new(rate: SampleRate) -> Result<Self, String> {
        let instrument = &INSTRUMENTS[0];
        let core = Core::new(Session::new(rate), types());
        let (control, audio) = core.start(&graph(instrument)).map_err(told)?;
        let tempo = Tempo::from_bpm(96).ok_or("no tempo")?;
        let meter = Meter::new(4, 4).map_err(told)?;
        Ok(Self {
            control,
            audio,
            sound: Sound {
                instrument,
                values: Preset::new(""),
            },
            origin: Preset::new(""),
            transport: Transport::new(rate, tempo, meter),
            tempo,
            melody: &instrument.melodies[0],
            playing: None,
            since: Flicks::ZERO,
            events: Vec::new(),
        })
    }

    /// The first time for which something can be sent to the present node.
    fn now(&self) -> Flicks {
        self.audio.time().max(self.since)
    }

    pub(crate) const fn sound(&self) -> &Sound {
        &self.sound
    }

    pub(crate) const fn origin(&self) -> &Preset {
        &self.origin
    }

    pub(crate) const fn melody(&self) -> &'static Melody {
        self.melody
    }

    pub(crate) const fn types(&self) -> &Registry<f32> {
        self.control.types()
    }

    pub(crate) const fn session(&self) -> &Session {
        self.control.session()
    }

    pub(crate) fn described(&self) -> Result<Described, String> {
        Described::new(&self.sound, self.types(), self.session())
    }

    /// Goes to a preset of an instrument, or to its defaults if the name is empty.
    pub(crate) fn select(
        &mut self,
        instrument: &'static Instrument,
        preset: &str,
    ) -> Result<(), String> {
        let values = if preset.is_empty() {
            Preset::new("")
        } else {
            let presets = self.types().presets(instrument.name).unwrap_or_default();
            let known = presets.into_iter().find(|known| known.name == preset);
            known.ok_or_else(|| format!("There is no preset “{preset}”."))?
        };
        self.exchange(Sound {
            instrument,
            values: values.clone(),
        })?;
        self.origin = values;
        Ok(())
    }

    /// Takes the sound of a text, and says what of it does not count.
    pub(crate) fn load(&mut self, text: &str) -> Result<Vec<String>, String> {
        let (sound, mut problems) = text::read(text, self.types(), self.session())?;
        if let Err(error) = self.exchange(sound.clone()) {
            // Only the node itself knows whether a list of numbers makes sense.
            let mut rest = sound;
            let settings = rest.values.settings.iter();
            let lists = settings.filter(|(_, _, value)| matches!(value, Value::Data(_)));
            let lists = lists.map(|(name, place, _)| At {
                name: name.to_owned(),
                place,
                is_setting: true,
            });
            for list in lists.collect::<Vec<_>>() {
                problems.push(format!("“{}” is left out: {error}.", list.name));
                rest.put(&list, None);
            }
            self.exchange(rest)?;
        }
        let name = self.sound.values.name.clone();
        let presets = self.types().presets(self.sound.instrument.name);
        let mut presets = presets.into_iter().flatten();
        self.origin = presets
            .find(|preset| preset.name == name)
            .unwrap_or_else(|| Preset::new(""));
        Ok(problems)
    }

    /// Changes one value of the sound, given as in a [text].
    pub(crate) fn set(&mut self, key: &str, value: &str) -> Result<Vec<String>, String> {
        let described = self.described()?;
        let mut sound = self.sound.clone();
        let at = sound.read_value(&described, key, value);
        let at = at.map_err(|error| format!("{key}: {error}."))?;
        self.change(sound, &described, &at)
    }

    /// Lets one value go back to where it was in the preset.
    pub(crate) fn reset(&mut self, key: &str) -> Result<Vec<String>, String> {
        let described = self.described()?;
        let (_, at) = described
            .find(key)
            .ok_or_else(|| format!("{key} is not there."))?;
        let mut sound = self.sound.clone();
        let origin = Sound {
            instrument: sound.instrument,
            values: self.origin.clone(),
        };
        let value = origin.value(&at).map(|value| {
            let data = match value {
                Value::Data(id) => origin.values.data.iter().find(|(known, _)| known == id),
                _ => None,
            };
            (value.clone(), data.map(|(_, data)| data.clone()))
        });
        sound.put(&at, value);
        self.change(sound, &described, &at)
    }

    /// Goes to a sound that differs in one value. A parameter moves there. A setting needs another
    /// node, which can be without some of the parameters.
    fn change(
        &mut self,
        mut sound: Sound,
        described: &Described,
        at: &At,
    ) -> Result<Vec<String>, String> {
        if at.is_setting {
            let lost = sound.forget_unknown(&Described::new(&sound, self.types(), self.session())?);
            self.exchange(sound)?;
            return Ok(lost);
        }
        let one = described
            .parameters
            .get(&at.name)
            .ok_or("the parameter is gone")?;
        let value = sound.value(at).or_else(|| one.default_value(at.place));
        let time = self.now();
        match value {
            Some(&Value::Number { number, unit }) if one.kind().numbers().count() == 1 => {
                let point = Point::new(time + GLIDE, number, Shape::Linear);
                let curve = Curve::new_in(unit, time, [point]).map_err(told)?;
                let sent = self
                    .control
                    .send_curve_by_name(INSTRUMENT, &at.name, at.place, &curve);
                sent.map_err(told)?;
            }
            Some(value) => {
                let sent = self
                    .control
                    .send_value_by_name(INSTRUMENT, &at.name, at.place, time, value);
                sent.map_err(told)?;
                // Many of these hold only for notes that start later. A long note would keep the
                // listener waiting.
                if one.kind().numbers().next().is_none() {
                    self.strike_again(time)?;
                }
            }
            None => return Err("the parameter has no value".to_owned()),
        }
        self.sound = sound;
        Ok(Vec::new())
    }

    /// Puts another node in the place of the instrument. What sounds fades out within milliseconds,
    /// and the notes that are held start again on the other one, so the melody goes on.
    fn exchange(&mut self, sound: Sound) -> Result<(), String> {
        // Each node holds the data that it reads, and these handles only bring it there.
        let mut handles = Vec::new();
        let store = self.control.data_mut();
        for (id, data) in &sound.values.data {
            handles.push(match store.get(*id) {
                Some(handle) => handle,
                None => store.insert(*id, data.clone()).map_err(told)?,
            });
        }
        let node = NodeSpec::from_preset(sound.instrument.name, &sound.values);
        let edit = Edit::new([Change::ReplaceNode {
            id: INSTRUMENT,
            node,
        }]);
        let edit = self
            .control
            .preparer()
            .map_err(told)?
            .prepare(edit)
            .map_err(told)?;
        // The other node runs for a whole control step before it is heard.
        let rate = self.session().rate();
        let sample = self.now().sample(rate) + 2 * self.session().step().samples() as u64;
        let time = Flicks::from_sample(sample, rate);
        self.play_until(time)?;
        self.control.send_edit(edit, time).map_err(told)?;
        self.since = time;
        self.control.data_mut().free_unused();
        self.sound = sound;
        let instrument = self.sound.instrument;
        if instrument.melody(self.melody.name).is_some() {
            return self.strike_again(time);
        }
        // Another kind of instrument has melodies of its own.
        self.melody = &instrument.melodies[0];
        if self.playing.is_some() {
            self.begin(time)
        } else {
            Ok(())
        }
    }

    /// Starts the notes that are held once more. As they keep their ids, those before them end.
    fn strike_again(&mut self, time: Flicks) -> Result<(), String> {
        let held = self.playing.iter().flat_map(|playing| playing.held.clone());
        let held: Vec<_> = held.collect();
        for note in &held {
            self.control
                .send_note(INSTRUMENT, time, note.start())
                .map_err(told)?;
        }
        if !held.is_empty() {
            self.tell(time, true);
        }
        Ok(())
    }

    /// Plays the melody from its beginning.
    pub(crate) fn play(&mut self) -> Result<(), String> {
        self.end_all()?;
        self.begin(self.now())
    }

    fn begin(&mut self, time: Flicks) -> Result<(), String> {
        self.transport = self.transport.moved_to(time, Position::ZERO).started(time);
        self.control.send_transport(self.transport).map_err(told)?;
        self.playing = Some(Playing::new(self.melody));
        Ok(())
    }

    /// Lets go of all notes, which ring out.
    pub(crate) fn stop(&mut self) -> Result<(), String> {
        self.end_all()?;
        self.playing = None;
        self.transport = self.transport.stopped(self.now());
        self.control.send_transport(self.transport).map_err(told)
    }

    fn end_all(&mut self) -> Result<(), String> {
        let time = self.now();
        if let Some(playing) = &mut self.playing {
            playing.held.clear();
            self.control
                .send_note(INSTRUMENT, time, NoteAction::AllEnd)
                .map_err(told)?;
            self.tell(time, false);
        }
        Ok(())
    }

    /// Chooses another melody. If one plays, this one begins at once.
    pub(crate) fn choose(&mut self, name: &str) -> Result<(), String> {
        let melody = self.sound.instrument.melody(name);
        self.melody = melody.ok_or_else(|| format!("There is no melody “{name}”."))?;
        if self.playing.is_some() {
            self.play()
        } else {
            Ok(())
        }
    }

    /// Changes the tempo, in quarter notes in a minute. The melody goes on from its place.
    pub(crate) fn set_tempo(&mut self, bpm: u32) -> Result<(), String> {
        let [slowest, fastest] = TEMPOS;
        let tempo = Tempo::from_bpm(bpm).filter(|_| (slowest..=fastest).contains(&bpm));
        self.tempo = tempo.ok_or_else(|| format!("{bpm} is not from {slowest} to {fastest}."))?;
        self.transport = self.transport.with_tempo(self.now(), self.tempo);
        self.control.send_transport(self.transport).map_err(told)
    }

    /// Computes the next samples.
    pub(crate) fn compute(&mut self, frames: u32) -> Result<Computed, String> {
        let rate = self.session().rate();
        let end = self.audio.time().sample(rate) + u64::from(frames);
        self.play_until(Flicks::from_sample(end, rate))?;
        let mut computed = Computed::default();
        self.audio.compute(frames as usize, &mut computed);
        computed.events = std::mem::take(&mut self.events);
        let samples = || computed.channels.iter().flatten().copied();
        computed.is_silent = samples().all(|sample| sample.abs() < SILENT);
        let power = |channel: &Vec<f32>| {
            let squares = channel.iter().map(|&sample| f64::from(sample).powi(2));
            squares.sum::<f64>() / f64::from(frames)
        };
        // A sine at full scale has half the power of full scale. A little less counts as well, as the
        // guard needs a while.
        let loudest = 0.5 * 10_f64.powf((LOUDEST + 0.5) / 10.0);
        computed.is_held_down = computed.channels.iter().any(|one| power(one) > loudest);
        computed.reports = self
            .control
            .take_conditions()
            .iter()
            .filter_map(report)
            .collect();
        Ok(computed)
    }

    /// Sends everything of the melody before a time that the core does not have yet.
    fn play_until(&mut self, end: Flicks) -> Result<(), String> {
        while let Some(playing) = &mut self.playing {
            let (step, position) = playing.next();
            let time = self.transport.time(position).filter(|time| *time < end);
            let Some(time) = time else { break };
            let action = playing.take(step);
            // It may lie within the reach of an edit that was sent before it.
            let time = time.max(self.now());
            self.control
                .send_note(INSTRUMENT, time, action)
                .map_err(told)?;
            self.tell(time, step.start.is_some());
        }
        Ok(())
    }

    /// Notes for the page which notes are held from a time on.
    fn tell(&mut self, time: Flicks, is_strike: bool) {
        let sample = time.sample(self.session().rate());
        let held = self.playing.iter().flat_map(|playing| &playing.held);
        let held: Vec<_> = held.map(|note| note.pitch.hertz()).collect();
        match self.events.last_mut() {
            Some(last) if last.sample == sample => {
                last.held = held;
                last.is_strike |= is_strike;
            }
            _ => self.events.push(Event {
                sample,
                held,
                is_strike,
            }),
        }
    }
}

impl Held {
    const fn start(&self) -> NoteAction {
        let Self {
            id,
            pitch,
            velocity,
        } = *self;
        NoteAction::Start {
            id,
            pitch,
            velocity,
        }
    }
}

impl Playing {
    fn new(melody: &Melody) -> Self {
        let notes = (melody.notes)();
        let steps = notes.iter().enumerate().flat_map(|(note, written)| {
            let pitch = Pitch::new(written.pitch.into()).expect("a key of MIDI");
            let start = Some((pitch, Amount::clamped(written.velocity)));
            let end = written.start + written.length;
            [(written.start, start), (end, None)].map(|(at, start)| Step { at, note, start })
        });
        let mut steps: Vec<_> = steps.collect();
        steps.sort_by_key(|step| (step.at, step.start.is_some()));
        Self {
            steps,
            rounds: 0,
            next: 0,
            length: melody.bars * BAR,
            held: Vec::new(),
        }
    }

    /// The step that comes next, and its place in the music.
    fn next(&self) -> (Step, Position) {
        const QUARTER: NonZeroU32 = NonZeroU32::new(4).expect("not 0");
        let step = self.steps[self.next];
        let sixteenths = self.rounds * i64::from(self.length) + i64::from(step.at);
        let position = Position::from_ticks(sixteenths, QUARTER);
        (step, position.unwrap_or(Position::MAX))
    }

    /// Does the next step. The id of a note says which one of the melody it is, as chance in the
    /// instrument follows from it.
    fn take(&mut self, step: Step) -> NoteAction {
        self.next += 1;
        if self.next == self.steps.len() {
            self.next = 0;
            self.rounds += 1;
        }
        let id = NoteId(step.note as u64);
        if let Some((pitch, velocity)) = step.start {
            let note = Held {
                id,
                pitch,
                velocity,
            };
            self.held.push(note);
            note.start()
        } else {
            self.held.retain(|note| note.id != id);
            NoteAction::End {
                id,
                velocity: Amount::HALF,
            }
        }
    }
}

/// The instrument, the guard behind it, and the way out.
fn graph(instrument: &Instrument) -> Graph {
    let guard = NodeSpec::new(compressor::NAME)
        .with_value(compressor::THRESHOLD, Decibels(LOUDEST))
        .with_value(compressor::RATIO, Plain(20.0))
        .with_value(compressor::KNEE, Decibels(0.0))
        .with_value(compressor::ATTACK, Seconds(0.001))
        .with_value(compressor::RELEASE, Seconds(0.2));
    let mut graph = Graph::default();
    graph
        .nodes
        .insert(INSTRUMENT, NodeSpec::new(instrument.name));
    graph.nodes.insert(GUARD, guard);
    graph.nodes.insert(SPEAKERS, NodeSpec::new(sink::NAME));
    // Every instrument of Tonemill calls its output the same.
    let to_guard = Edge::new((INSTRUMENT, synthesizer::OUT), (GUARD, compressor::IN));
    let to_speakers = Edge::new((GUARD, compressor::OUT), (SPEAKERS, sink::IN));
    graph.edges.insert(EdgeId::from_name("to guard"), to_guard);
    graph
        .edges
        .insert(EdgeId::from_name("to speakers"), to_speakers);
    graph
}

/// What a log should say about a condition. Edits are part of the ordinary course.
fn report(condition: &Condition) -> Option<String> {
    match condition {
        Condition::EditApplied { .. } | Condition::EditOver { .. } => None,
        other => Some(format!("{other:?}")),
    }
}

/// An error with its causes, for people.
fn told(error: impl std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        text.push_str(": ");
        text.push_str(&error.to_string());
        cause = error.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments;

    const RATE: u32 = 48_000;

    fn engine(preset: &str, melody: &str) -> Engine {
        let rate = SampleRate::new(RATE).expect("a valid rate");
        let mut engine = Engine::new(rate).expect("a graph that fits");
        engine
            .select(&INSTRUMENTS[0], preset)
            .expect("a preset that is there");
        engine.choose(melody).expect("a melody that is there");
        engine
    }

    /// Computes as the page does, in small pieces.
    fn run(engine: &mut Engine, milliseconds: u32) -> Computed {
        let mut all = Computed::default();
        for _ in 0..milliseconds / 10 {
            let piece = engine.compute(RATE / 100).expect("a valid melody");
            assert_eq!(piece.reports, [""; 0]);
            for (channel, samples) in all.channels.iter_mut().zip(piece.channels) {
                channel.extend(samples);
            }
            all.events.extend(piece.events);
            all.is_silent = piece.is_silent;
            all.is_held_down |= piece.is_held_down;
        }
        all
    }

    #[test]
    fn every_preset_plays_every_melody() {
        for instrument in INSTRUMENTS {
            let mut presets = types().presets(instrument.name).expect("it is there");
            presets.push(Preset::new(""));
            for preset in presets {
                let mut engine = engine("", "Chords");
                engine.play().expect("a valid melody");
                engine
                    .select(instrument, &preset.name)
                    .expect("a valid preset");
                for melody in instrument.melodies {
                    engine.choose(melody.name).expect("a melody of its own");
                    let heard = run(&mut engine, 1_000);
                    assert!(!heard.is_held_down, "{} is too loud", preset.name);
                    let loudest = heard
                        .channels
                        .iter()
                        .flatten()
                        .fold(0.0, |most: f32, x| most.max(x.abs()));
                    assert!(
                        loudest > 0.001 && loudest < 1.0,
                        "{}: {loudest}",
                        preset.name
                    );
                }
            }
        }
    }

    #[test]
    fn another_preset_goes_on_at_the_same_place() {
        let mut steady = engine("Sub bass", "Slow line");
        let mut changed = engine("Round bass", "Slow line");
        for engine in [&mut steady, &mut changed] {
            engine.play().expect("a valid melody");
            run(engine, 1_000);
        }
        changed
            .select(&INSTRUMENTS[0], "Warm pad")
            .expect("a preset that is there");
        // The note that sounds at the change begins once more. All others are the same, over the end of
        // the loop too.
        let [steady, changed] =
            [&mut steady, &mut changed].map(|engine| run(engine, 25_000).events);
        assert!(changed[0].is_strike && !changed[0].held.is_empty());
        assert!(steady.len() > 20);
        assert_eq!(steady, changed[1..]);
    }

    /// The largest step from one sample to the next.
    fn steepest(sound: &[f32]) -> f32 {
        sound
            .windows(2)
            .fold(0.0, |most, pair| most.max((pair[1] - pair[0]).abs()))
    }

    /// Both are so soft that a click would be steeper than anything in them.
    #[test]
    fn a_change_while_it_plays_makes_no_click() {
        let mut engine = engine("Sub bass", "Long note");
        engine.play().expect("a valid melody");
        run(&mut engine, 500);
        let mut steady = steepest(&run(&mut engine, 500).channels[0]);
        let mut around = Vec::new();
        for preset in ["Hollow bass", "Sub bass", "Hollow bass"] {
            engine
                .select(&INSTRUMENTS[0], preset)
                .expect("a preset that is there");
            around.push(steepest(&run(&mut engine, 100).channels[0]));
            steady = steady.max(steepest(&run(&mut engine, 500).channels[0]));
        }
        for (key, value) in [
            ("cutoff", "300"),
            ("cutoff", "900"),
            ("level", "-3"),
            ("voices", "3"),
        ] {
            engine.set(key, value).expect("a valid value");
            around.push(steepest(&run(&mut engine, 100).channels[0]));
            steady = steady.max(steepest(&run(&mut engine, 300).channels[0]));
        }
        assert!(
            around.iter().all(|step| *step < 1.5 * steady),
            "{steady}: {around:?}"
        );
    }

    #[test]
    fn nothing_hangs_after_many_changes() {
        let mut engine = engine("Warm pad", "Chords");
        engine.play().expect("a valid melody");
        let presets = types().presets("synthesizer").expect("it is there");
        for (index, preset) in (0..).zip(&presets) {
            engine
                .select(&INSTRUMENTS[0], &preset.name)
                .expect("a valid preset");
            if index % 3 == 0 {
                engine.set("tempo", "9").expect_err("no parameter");
                engine.set_tempo(60 + 3 * index).expect("a valid tempo");
            }
            run(&mut engine, 30);
        }
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        assert_eq!(engine.melody().name, "Plain beat");
        run(&mut engine, 1_000);
        engine.stop().expect("it plays");
        let end = run(&mut engine, 15_000);
        assert!(end.is_silent);
        assert_eq!(end.events.last().map(|event| event.held.len()), Some(0));
    }

    /// Whatever somebody sets, or takes from a stranger, it must not hurt.
    #[test]
    fn the_guard_holds_the_loudest_sound_down() {
        let mut engine = engine("Broad saws", "Chords");
        for (key, value) in [
            ("level", "12"),
            ("drive", "24"),
            ("sustain", "1"),
            ("oscillator level 1", "0"),
            ("oscillator level 2", "0"),
        ] {
            engine.set(key, value).expect("a valid value");
        }
        engine.play().expect("a valid melody");
        run(&mut engine, 200);
        let sound = run(&mut engine, 2_000);
        assert!(sound.is_held_down);
        for channel in &sound.channels {
            let power: f64 = channel.iter().map(|&x| f64::from(x).powi(2)).sum();
            let level = 10.0 * (2.0 * power / f64::from(2 * RATE)).log10();
            assert!(level < LOUDEST + 3.0, "{level} dB");
        }
    }

    #[test]
    fn a_value_goes_there_and_back() {
        let mut engine = engine("Round bass", "Bass line");
        let origin = engine.origin().values.clone();
        engine.set("cutoff", "9 hertz").expect_err("too low");
        engine.set("wave", "saw").expect_err("which of the two?");
        assert_eq!(engine.sound().values.values, origin);
        engine.set("cutoff", "1234").expect("a valid value");
        engine.set("wave 2", "saw").expect("a valid value");
        assert_ne!(engine.sound().values.values, origin);
        engine.reset("cutoff").expect("it is there");
        engine.reset("wave 2").expect("it is there");
        assert_eq!(engine.sound().values.values, origin);

        // The last drums have values that a smaller kit has no place for.
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        engine.set("tuning 47", "3").expect("a valid value");
        assert_eq!(engine.sound().values.values.iter().count(), 1);
        let lost = engine.set("places", "40").expect("a valid value");
        assert_eq!(lost, ["tuning 47"]);
        run(&mut engine, 100);
    }
}

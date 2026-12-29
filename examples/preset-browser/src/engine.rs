//! An instrument that plays a melody in a running core, and everything that a listener can change
//! meanwhile.
//!
//! Both sides of the core run on one thread here. Whoever calls [`Engine::compute`] decides how far
//! ahead of the loudspeaker that is.

use std::num::NonZeroU32;
use std::ops::{Range, RangeInclusive};

use tonemill::audio::{AudioIo, AudioSide};
use tonemill::condition::Condition;
use tonemill::control::{ControlSide, Core, PreparedEdit};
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
    Amount, Audio, Flicks, Meter, NoteAction, NoteChange, NoteId, Pitch, Position, SampleRate,
    Tempo, Transport,
};

use crate::instruments::{INSTRUMENTS, Instrument};
use crate::melodies::{Melody, Move, To};
use crate::text::{self, At, Described, Sound};

const INSTRUMENT: NodeId = NodeId::from_name("instrument");
/// Holds down what is so loud that it could hurt. Presets stay below it, and pass bit for bit, except
/// for moments of a few bass notes at the fastest tempo.
const GUARD: NodeId = NodeId::from_name("guard");
const SPEAKERS: NodeId = NodeId::from_name("speakers");

/// From this mean level on, the guard holds the sound down. A sine at full scale has 0 dB.
const LOUDEST: f64 = -9.0;
/// How long a number takes to where a listener moves it, so that no step is heard. That is shorter
/// than the time between two moves of a hand.
const GLIDE: Flicks = Flicks::new(Flicks::PER_SECOND / 50);
/// The slowest and the fastest tempo, in quarter notes in a minute.
pub(crate) const TEMPOS: [u32; 2] = [40, 200];
/// How far a melody can be moved down and up, in semitones.
pub(crate) const TRANSPOSITIONS: [i32; 2] = [-36, 36];
/// The keys of MIDI.
const KEYS: RangeInclusive<i32> = 0..=127;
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
    /// How far notes with a pitch are moved, in semitones.
    transposition: i32,
    playing: Option<Playing>,
    /// When the present node comes in. What is sent for an earlier time would go to the one before.
    since: Flicks,
    /// What the page has not been told yet.
    events: Vec<Event>,
    /// One of each instrument, never played. What the nodes of a type share stays computed with it.
    kept: Vec<PreparedEdit<f32>>,
}

/// The way through a melody that is repeated.
struct Playing {
    /// What happens, in the order of time. At one time, ends come before starts and moves after them.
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
    what: What,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    End,
    /// A note of this key begins.
    Start(i32, Amount),
    Move(Move),
}

/// A note that sounds.
#[derive(Debug, Clone, Copy)]
struct Held {
    id: NoteId,
    /// Where its key is, after transposing.
    key: f64,
    velocity: Amount,
    /// In semitones from the key.
    bend: Way,
    pressure: Way,
    timbre: Way,
}

/// A value of a note that goes somewhere in a straight line, and stays there.
#[derive(Debug, Clone, Copy)]
struct Way {
    from: f64,
    to: f64,
    start: Flicks,
    end: Flicks,
}

/// Where the notes of the melody lie after transposing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The lowest and the highest key that is played, unless there is none.
    pub(crate) keys: Option<[i32; 2]>,
    /// How many notes are left out, as there are no such keys, and how many there are in all.
    pub(crate) left_out: usize,
    pub(crate) all: usize,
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
            transposition: 0,
            playing: None,
            since: Flicks::ZERO,
            events: Vec::new(),
            kept: Vec::new(),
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

    /// Where the melody lies. For an instrument without pitches, this says nothing.
    pub(crate) fn reach(&self) -> Reach {
        let notes = (self.melody.notes)();
        let keys = notes
            .iter()
            .map(|note| i32::from(note.pitch) + self.transposition);
        let mut played: Vec<_> = keys.filter(|key| KEYS.contains(key)).collect();
        played.sort_unstable();
        Reach {
            keys: played
                .first()
                .zip(played.last())
                .map(|(low, high)| [*low, *high]),
            left_out: notes.len() - played.len(),
            all: notes.len(),
        }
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

    /// Makes one of each instrument. The first piano takes so long that the sound would stop if it
    /// were made while another instrument plays.
    pub(crate) fn prepare(&mut self) -> Result<(), String> {
        let preparer = self.control.preparer().map_err(told)?;
        let made = INSTRUMENTS.iter().map(|instrument| {
            let id = INSTRUMENT;
            let node = NodeSpec::new(instrument.name);
            let edit = Edit::new([Change::ReplaceNode { id, node }]);
            preparer.prepare(edit).map_err(told)
        });
        self.kept = made.collect::<Result<_, _>>()?;
        Ok(())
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
            for action in note.again(time) {
                self.control
                    .send_note(INSTRUMENT, time, action)
                    .map_err(told)?;
            }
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

    /// Moves the melody by so many semitones. Notes that sound stay where they are.
    pub(crate) fn transpose(&mut self, semitones: i32) -> Result<(), String> {
        let [lowest, highest] = TRANSPOSITIONS;
        if !(lowest..=highest).contains(&semitones) {
            return Err(format!("{semitones} is not from {lowest} to {highest}."));
        }
        self.transposition = semitones;
        Ok(())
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
        // Each key of a kit is a drum, and not a pitch.
        let is_kit = self.sound.instrument.is_kit;
        let transposition = if is_kit { 0 } else { self.transposition };
        let now = self.now();
        // The eye follows a bend from piece to piece, and a little longer, to where it ends.
        let held = self.playing.iter().flat_map(|playing| &playing.held);
        let mut bends = held.map(|note| note.bend.start..note.bend.end + GLIDE);
        if bends.any(|bend| bend.contains(&now)) {
            self.tell(now, false);
        }
        while let Some(playing) = &mut self.playing {
            let (step, position) = playing.next();
            let time = self.transport.time(position).filter(|time| *time < end);
            let Some(time) = time else { break };
            // It may lie within the reach of an edit that was sent before it.
            let time = time.max(now);
            let until = match step.what {
                What::Move(one) => {
                    let end = self
                        .transport
                        .time(playing.position(one.start + one.length));
                    end.map_or(time, |end| end.max(time))
                }
                _ => time,
            };
            if let Some(action) = playing.take(step, transposition, time..until) {
                self.control
                    .send_note(INSTRUMENT, time, action)
                    .map_err(told)?;
                self.tell(time, matches!(step.what, What::Start(..)));
            }
        }
        Ok(())
    }

    /// Notes for the page which notes are held from a time on.
    fn tell(&mut self, time: Flicks, is_strike: bool) {
        let sample = time.sample(self.session().rate());
        let held = self.playing.iter().flat_map(|playing| &playing.held);
        let held: Vec<_> = held.map(|note| note.pitch(time).hertz()).collect();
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

impl Way {
    /// It has always been there.
    const fn at_rest(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: Flicks::ZERO,
            end: Flicks::ZERO,
        }
    }

    fn at(&self, time: Flicks) -> f64 {
        if time >= self.end {
            return self.to;
        }
        #[expect(clippy::cast_precision_loss, reason = "a few seconds are exact")]
        let [passed, all] =
            [time.max(self.start), self.end].map(|to| (to - self.start).get() as f64);
        self.from + (self.to - self.from) * passed / all
    }

    /// Leaves from where it is at the beginning of a time, and arrives at its end.
    fn go(&mut self, to: f64, over: &Range<Flicks>) {
        *self = Self {
            from: self.at(over.start),
            to,
            start: over.start,
            end: over.end,
        };
    }
}

impl Held {
    fn new(id: NoteId, key: i32, velocity: Amount) -> Self {
        Self {
            id,
            key: f64::from(key),
            velocity,
            bend: Way::at_rest(0.0),
            pressure: Way::at_rest(0.0),
            timbre: Way::at_rest(0.5),
        }
    }

    fn pitch(&self, time: Flicks) -> Pitch {
        self.bent(self.bend.at(time))
    }

    fn bent(&self, bend: f64) -> Pitch {
        Pitch::new(self.key + bend).expect("a bend of a few octaves at most")
    }

    /// What starts it at this time, with everything where it is by then and on its way.
    fn again(&self, time: Flicks) -> impl Iterator<Item = NoteAction> {
        let Self { id, velocity, .. } = *self;
        let start = NoteAction::Start {
            id,
            pitch: self.pitch(time),
            velocity,
        };
        let change = move |to, end: Flicks| NoteAction::Change {
            id,
            to,
            over: end.max(time) - time,
        };
        let pressure = |value| NoteChange::Pressure(Amount::clamped(value));
        let timbre = |value| NoteChange::Timbre(Amount::clamped(value));
        [
            start,
            change(pressure(self.pressure.at(time)), time),
            change(timbre(self.timbre.at(time)), time),
            change(NoteChange::Pitch(self.bent(self.bend.to)), self.bend.end),
            change(pressure(self.pressure.to), self.pressure.end),
            change(timbre(self.timbre.to), self.timbre.end),
        ]
        .into_iter()
    }
}

impl Playing {
    fn new(melody: &Melody) -> Self {
        let notes = (melody.notes)();
        let steps = notes.iter().enumerate().flat_map(|(note, written)| {
            let start = What::Start(written.pitch.into(), Amount::clamped(written.velocity));
            let end = written.start + written.length;
            [(written.start, start), (end, What::End)].map(|(at, what)| Step { at, note, what })
        });
        let moves = melody.moves.iter().map(|one| Step {
            at: one.start,
            note: one.note,
            what: What::Move(*one),
        });
        let mut steps: Vec<_> = steps.chain(moves).collect();
        steps.sort_by_key(|step| {
            let order = match step.what {
                What::End => 0,
                What::Start(..) => 1,
                What::Move(_) => 2,
            };
            (step.at, order)
        });
        Self {
            steps,
            rounds: 0,
            next: 0,
            length: melody.length,
            held: Vec::new(),
        }
    }

    /// The step that comes next, and its place in the music.
    fn next(&self) -> (Step, Position) {
        let step = self.steps[self.next];
        (step, self.position(step.at))
    }

    /// The place of a sixteenth of this round.
    fn position(&self, sixteenth: u32) -> Position {
        const QUARTER: NonZeroU32 = NonZeroU32::new(4).expect("not 0");
        let sixteenths = self.rounds * i64::from(self.length) + i64::from(sixteenth);
        Position::from_ticks(sixteenths, QUARTER).unwrap_or(Position::MAX)
    }

    /// Does the next step, a move over some time and everything else at its beginning. There is
    /// nothing to do for a note that is left out. The id of a note says which one of the melody it is,
    /// as chance in the instrument follows from it.
    fn take(&mut self, step: Step, transposition: i32, over: Range<Flicks>) -> Option<NoteAction> {
        self.next += 1;
        if self.next == self.steps.len() {
            self.next = 0;
            self.rounds += 1;
        }
        let id = NoteId(step.note as u64);
        if let What::Start(key, velocity) = step.what {
            let key = key + transposition;
            if !KEYS.contains(&key) {
                return None;
            }
            let note = Held::new(id, key, velocity);
            self.held.push(note);
            return Some(NoteAction::Start {
                id,
                pitch: note.pitch(over.start),
                velocity,
            });
        }
        let place = self.held.iter().position(|note| note.id == id)?;
        let What::Move(one) = step.what else {
            self.held.remove(place);
            return Some(NoteAction::End {
                id,
                velocity: Amount::HALF,
            });
        };
        let note = &mut self.held[place];
        let to = match one.to {
            To::Bend(to) => {
                note.bend.go(to, &over);
                NoteChange::Pitch(note.bent(to))
            }
            To::Pressure(to) => {
                note.pressure.go(to, &over);
                NoteChange::Pressure(Amount::clamped(to))
            }
            To::Timbre(to) => {
                note.timbre.go(to, &over);
                NoteChange::Timbre(Amount::clamped(to))
            }
        };
        let over = over.end - over.start;
        Some(NoteAction::Change { id, to, over })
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

    /// With the melody that suits it, and with the two that are the loudest for most: chords that are
    /// struck again and again, and notes that pile up. The defaults play all.
    #[test]
    fn every_preset_is_heard_and_stays_below_the_guard() {
        const LOUD: [&str; 4] = [
            "Short chords",
            "Rising arpeggio",
            "Plain beat",
            "Rolls and cymbals",
        ];
        for instrument in INSTRUMENTS {
            let mut presets = types().presets(instrument.name).expect("it is there");
            presets.push(Preset::new(""));
            for preset in presets {
                let mut engine = engine("", "Chords");
                engine.set_tempo(200).expect("the fastest");
                let suggestion = instrument.suggestion(&preset);
                for melody in instrument.melodies {
                    let is_chosen = LOUD.contains(&melody.name) || suggestion == Some(melody.name);
                    if !is_chosen && !preset.name.is_empty() {
                        continue;
                    }
                    // Each time from silence, or a gong would ring on through all of them.
                    engine.stop().expect("it can stop");
                    engine
                        .select(instrument, &preset.name)
                        .expect("a valid preset");
                    engine.choose(melody.name).expect("a melody of its own");
                    engine.play().expect("a valid melody");
                    let heard = run(&mut engine, 2_000);
                    let pair = format!("{}, {}", preset.name, melody.name);
                    assert!(!heard.is_held_down, "{pair}: too loud");
                    let loudest = heard
                        .channels
                        .iter()
                        .flatten()
                        .fold(0.0, |most: f32, x| most.max(x.abs()));
                    assert!(loudest > 0.001 && loudest < 1.0, "{pair}: {loudest}");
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
        let [steady, mut changed] = [&mut steady, &mut changed].map(|engine| run(engine, 25_000));
        assert!(changed.events[0].is_strike && !changed.events[0].held.is_empty());
        assert!(steady.events.len() > 20);
        assert_eq!(steady.events, changed.events[1..]);
        // By a tenth of a second the sound of the other preset is gone, and no other note has begun.
        let next = changed.events[1].sample - changed.events[0].sample;
        let until = usize::try_from(next)
            .expect("a short time")
            .min(RATE as usize / 2);
        changed.channels[0].truncate(until);
        let loudest = changed.channels[0][RATE as usize / 10..].iter();
        let loudest = loudest.fold(0.0, |most: f32, x| most.max(x.abs()));
        assert!(loudest > 0.01, "the note that is held: {loudest}");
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

    /// Notes that sound end in their old pitch, and only later ones are moved.
    #[test]
    fn a_melody_is_transposed_from_the_next_note_on() {
        let mut steady = engine("Sub bass", "Slow line");
        let mut moved = engine("Sub bass", "Slow line");
        for engine in [&mut steady, &mut moved] {
            engine.play().expect("a valid melody");
            run(engine, 500);
        }
        moved.transpose(12).expect("a valid step");
        let [steady, moved] = [&mut steady, &mut moved].map(|engine| run(engine, 4_000).events);
        assert_eq!(steady.len(), moved.len());
        // The first note is held for a while beside the second one.
        let old = steady[0].held[0];
        assert_eq!(moved[0].held[0], old);
        assert!(moved[1..].iter().all(|event| !event.held.contains(&old)));
        for (steady, moved) in steady.iter().zip(&moved) {
            for (one, other) in steady.held.iter().zip(&moved.held) {
                assert!((other / one - 2.0).abs() < 1e-9 || (*one, *other) == (old, old));
            }
        }
    }

    #[test]
    fn keys_that_do_not_exist_are_left_out_and_counted() {
        let mut engine = engine("Sub bass", "Whole range");
        engine.transpose(37).expect_err("too far");
        engine.transpose(36).expect("the farthest");
        let reach = engine.reach();
        assert_eq!((reach.keys, reach.left_out), (Some([72, 127]), 3));
        engine.play().expect("a valid melody");
        let heard = run(&mut engine, 12_000);
        let strikes = heard.events.iter().filter(|event| event.is_strike);
        assert_eq!(strikes.count(), reach.all - reach.left_out);
        engine.transpose(-36).expect("the farthest");
        assert_eq!(engine.reach().keys, Some([0, 60]));
        engine.stop().expect("it plays");
        assert!(run(&mut engine, 3_000).is_silent);

        // Another key would be another drum.
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        let beats = [-36, 0].map(|semitones| {
            engine.transpose(semitones).expect("a valid step");
            engine.play().expect("a valid beat");
            let events = run(&mut engine, 1_000).events;
            events
                .into_iter()
                .map(|event| event.held)
                .collect::<Vec<_>>()
        });
        assert_eq!(beats[0], beats[1]);
    }

    /// The picture follows a bend, and another preset takes over the note where it is.
    #[test]
    fn a_bend_goes_on_in_another_preset() {
        let mut steady = engine("Sub bass", "Bends and pressure");
        let mut changed = engine("Warm pad", "Bends and pressure");
        for engine in [&mut steady, &mut changed] {
            engine.play().expect("a valid melody");
            run(engine, 250);
        }
        changed
            .select(&INSTRUMENTS[0], "Sub bass")
            .expect("a preset that is there");
        let heard = [&mut steady, &mut changed].map(|engine| {
            let events = run(engine, 500).events;
            // Both sound like a sine, and have arrived by now.
            let sound = run(engine, 300).channels;
            let signs = sound[0].windows(2);
            (
                events,
                signs.filter(|two| two[0] < 0.0 && two[1] >= 0.0).count(),
            )
        });
        let [(steady, wanted), (changed, cycles)] = heard;
        assert!(
            wanted > 30 && cycles.abs_diff(wanted) <= 1,
            "{cycles}, not {wanted}"
        );
        let last = |events: &[Event]| events.last().map(|event| event.held.clone());
        assert_eq!(last(&steady), last(&changed));
        for events in [steady, changed] {
            let heard: Vec<_> = events.iter().map(|event| event.held[0]).collect();
            assert!(heard.is_sorted() && heard.len() > 15, "{heard:?}");
            assert!(heard[0] < 415.0 && (heard[heard.len() - 1] - 440.0).abs() < 1e-9);
        }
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

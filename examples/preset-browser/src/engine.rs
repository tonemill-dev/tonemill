//! An instrument that plays a melody in a running core, an effect behind it, and everything that a
//! listener can change meanwhile.
//!
//! Both sides of the core run on one thread here. Whoever calls [`Engine::compute`] decides how far
//! ahead of the loudspeaker that is.

use std::ops::{Range, RangeInclusive};
use std::rc::Rc;

use tonemill::audio::{AudioIo, AudioSide};
use tonemill::condition::Condition;
use tonemill::control::{ControlSide, Core};
use tonemill::curve::{Curve, Point, Shape};
use tonemill::edit::{Change, Edit};
use tonemill::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill::node::Session;
use tonemill::nodes::basic::{Gain, Mix, gain, mix};
use tonemill::nodes::{compressor, piano, sink, synthesizer};
use tonemill::parameter::Value;
use tonemill::preset::Preset;
use tonemill::registry::Registry;
use tonemill::unit::{Decibels, Plain, Ratio, Seconds, Unit};
use tonemill::{
    Amount, Audio, Flicks, Meter, NoteAction, NoteChange, NoteId, Pitch, Position, SampleRate,
    Tempo, Transport,
};

use crate::effects::{self, EFFECTS, Effect};
use crate::instruments::{INSTRUMENTS, Instrument};
use crate::loudness::{self, Loudness};
use crate::melodies::{Melody, To};
use crate::midi::File;
use crate::score::{Score, Step, Strike, What, Who};
use crate::text::{self, At, Described, Kin, Sound};

const INSTRUMENT: NodeId = NodeId::from_name("instrument");
/// All that the instrument gives. A second pair of microphones is an output of its own, and is heard together with
/// the first one.
const HEARD: NodeId = NodeId::from_name("heard");
const FROM_SECOND: EdgeId = EdgeId::from_name("second pair to heard");
/// One effect. Where none is chosen, it is a node that changes nothing, and nobody hears it.
const EFFECT: NodeId = NodeId::from_name("effect");
/// The sound as it came and what the effect gives, one beside the other. Both always run, so a listener
/// can go from one to the other at any moment.
const BOTH: NodeId = NodeId::from_name("both");
/// Holds down what is so loud that it could hurt. Presets stay below it, and pass bit for bit, except
/// for moments of a few bass notes at the fastest tempo, and for single crests of noise.
const GUARD: NodeId = NodeId::from_name("guard");
const SPEAKERS: NodeId = NodeId::from_name("speakers");
/// Lead both to the measure of their loudness. The core lines them up with each other.
const DRY: NodeId = NodeId::from_name("dry");
const WET: NodeId = NodeId::from_name("wet");
/// Their gains say how much is heard of each.
const TO_BOTH: [EdgeId; 2] = [
    EdgeId::from_name("dry to both"),
    EdgeId::from_name("wet to both"),
];
const TO_SIDECHAIN: EdgeId = EdgeId::from_name("to sidechain");
/// Its gain falls when somebody silences what rings out.
const TO_GUARD: EdgeId = EdgeId::from_name("to guard");

/// From this mean level on, the guard holds the sound down. A sine at full scale has 0 dB.
const LOUDEST: f64 = -9.0;
/// How long a number takes to where a listener moves it, so that no step is heard. That is shorter
/// than the time between two moves of a hand.
const GLIDE: Flicks = Flicks::new(Flicks::PER_SECOND / 50);
/// The slowest and the fastest tempo, in quarter notes in a minute.
pub(crate) const TEMPOS: [u32; 2] = [40, 200];
/// How slow and how fast a file can be played, in percent of its own tempo.
pub(crate) const SPEEDS: [u32; 2] = [25, 200];
/// How far a melody can be moved down and up, in semitones.
pub(crate) const TRANSPOSITIONS: [i32; 2] = [-36, 36];
/// The keys of MIDI.
const KEYS: RangeInclusive<i32> = 0..=127;
/// From here on, the pedal holds notes in an instrument that has none, as with a keyboard for MIDI.
pub(crate) const CATCHES: f64 = 0.5;
/// How many notes are held at most. No instrument has so many voices, but a file can pile up notes under
/// a pedal that never goes up. The oldest ones end first.
const MOST_HELD: usize = 128;
/// How many messages the music sends within one piece of sound, or a few more. Then no more notes begin
/// and nothing moves, and the pedal goes only to where it is at the end. Only a damaged file has so many.
const MOST_AT_ONCE: usize = 1024;
/// Room for these, for the end of each note that is held, both also for an effect that takes notes, and
/// for all else that is sent.
const QUEUE: usize = 8192;
/// How long a sound without notes takes to fade out when somebody stops it, and any sound when somebody
/// does not let it ring out.
const FADE: Flicks = Flicks::new(Flicks::PER_SECOND / 5);
/// How long a value of a file takes to the next one, and the sound to that with or without its effect, so
/// that no step is heard. The fades of edits are as long.
const SMOOTH: Flicks = Flicks::new(Flicks::PER_SECOND / 100);
/// How long it takes to become as loud as the measure says, and by how much it has to be wrong before
/// that, as a share of the gain: 0.1 dB.
const SETTLE: Flicks = Flicks::new(Flicks::PER_SECOND / 10);
const UNEQUAL: f64 = 0.0115;
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);
/// The seed of all chance. With some others, wind and surf begin in a long lull each time, and Play seems
/// to do nothing.
const SEED: u64 = 38;
/// What counts as silence, as a peak: -100 dB.
const SILENT: f32 = 1e-5;

/// The node types of the page and no others, as each one makes the program larger.
pub(crate) fn types() -> Registry<f32> {
    let mut types = Registry::new();
    let added = types.insert(Gain).and(types.insert(Mix));
    // The guard is one of the effects.
    let instruments = INSTRUMENTS.iter().map(|one| one.add);
    let added = instruments
        .chain(EFFECTS.iter().map(|one| one.add))
        .fold(added, |added, add| added.and(add(&mut types)));
    added.expect("each type describes itself, and has a name of its own");
    types
}

pub(crate) struct Engine {
    control: ControlSide<f32>,
    audio: AudioSide<f32>,
    instrument: &'static Instrument,
    sound: Sound,
    /// What the sound was before somebody changed it.
    origin: Sound,
    effect: Option<Applied>,
    /// Whether the effect is heard, and whether the louder one of the two is turned down to the other.
    is_with: bool,
    is_equal: bool,
    /// The gains of [`TO_BOTH`] that were sent last.
    gains: [f64; 2],
    loudness: Loudness,
    /// By how many decibels it is louder with the effect, as far as this is known.
    louder: f64,
    /// Whether what rang out was silenced, and nothing has begun since.
    is_silenced: bool,
    /// For how many samples nothing came, not even from an effect that is left out.
    quiet: u64,
    transport: Transport,
    /// How fast a melody is played, in quarter notes in a minute, and a file, in percent.
    tempo: u32,
    speed: u32,
    melody: &'static Melody,
    /// If there is one, it plays instead of the melody.
    file: Option<Opened>,
    /// The file that the page asked about last, and what is in it. It is often the next one to play.
    looked: Option<(Vec<u8>, File)>,
    /// What is played.
    score: Rc<Score>,
    /// How far notes with a pitch are moved, in semitones.
    transposition: i32,
    playing: Option<Playing>,
    /// Where the music begins when it is played, in ticks from the start of its loop.
    first: i64,
    foot: Foot,
    /// When the present node comes in. What is sent for an earlier time would go to the one before.
    since: Flicks,
    /// What the page has not been told yet.
    events: Vec<Event>,
}

/// An effect that is chosen.
#[derive(Debug, Clone)]
pub(crate) struct Applied {
    pub(crate) effect: &'static Effect,
    pub(crate) sound: Sound,
    /// What the sound was before somebody changed it.
    pub(crate) origin: Sound,
}

/// What has values of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Instrument,
    Effect,
}

/// A file that can be played.
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) file: File,
    /// Which of its parts are played by an instrument with pitches, and by a kit.
    chosen: [Vec<bool>; 2],
    /// Where it goes on after an instrument that takes no notes, in ticks.
    waits_at: i64,
}

/// What the pedal of the present node has been told.
#[derive(Debug, Default, Clone, Copy)]
struct Foot {
    is_down: bool,
    /// When it last went up.
    lifted: Flicks,
    /// When the last change begins. None may come before it.
    last: Flicks,
}

/// The way through music that is repeated.
struct Playing {
    score: Rc<Score>,
    /// How often it was played to its end, and the next step.
    rounds: i64,
    next: usize,
    /// The notes whose keys are down, and those that only the pedal holds.
    held: Vec<Held>,
    /// Where the pedal of the melody is, from 0, which is up, to 1.
    pedal: Way,
}

/// A note that sounds.
#[derive(Debug, Clone, Copy)]
struct Held {
    id: NoteId,
    part: u16,
    /// Its key, after transposing.
    key: i32,
    /// Whether the key is up again, and only the pedal holds the note.
    is_up: bool,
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
    /// All notes that are held, by a hand or by the pedal.
    pub(crate) held: Vec<Heard>,
    /// Where the melody has the pedal.
    pub(crate) pedal: f64,
    /// Whether a note starts here.
    pub(crate) is_strike: bool,
}

/// Where the melody has a note at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Heard {
    pub(crate) hertz: f64,
    /// In semitones from its key.
    pub(crate) bend: f64,
    pub(crate) pressure: f64,
    pub(crate) timbre: f64,
}

/// Some sound, and what belongs to it.
#[derive(Debug, Default)]
pub(crate) struct Computed {
    /// The left channel, and then the right one.
    pub(crate) channels: [Vec<f32>; 2],
    pub(crate) events: Vec<Event>,
    /// Where the melody is at the first sample, in seconds from the start of its loop, if it plays.
    pub(crate) place: Option<f64>,
    /// Whether the guard holds it down.
    pub(crate) is_held_down: bool,
    pub(crate) is_silent: bool,
    /// By how many decibels the music is louder with the effect than without it, once that is known.
    pub(crate) louder: Option<f64>,
    /// What the core reports, for a log.
    pub(crate) reports: Vec<String>,
}

/// What leaves the graph: what is heard, the sound as it came, and what the effect gives.
#[derive(Default)]
struct Output {
    speakers: [Vec<f32>; 2],
    dry: [Vec<f32>; 2],
    wet: [Vec<f32>; 2],
}

impl AudioIo<f32> for Output {
    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, f32>) {
        let channels = if sink == DRY {
            &mut self.dry
        } else if sink == WET {
            &mut self.wet
        } else {
            &mut self.speakers
        };
        for (channel, samples) in channels.iter_mut().zip(sound.channels()) {
            channel.extend_from_slice(samples);
        }
    }
}

impl Engine {
    /// A core for this rate, with the first instrument at its defaults.
    pub(crate) fn new(rate: SampleRate) -> Result<Self, String> {
        let instrument = &INSTRUMENTS[0];
        let core = Core::new(Session::new(rate), types())
            .with_queue_size(QUEUE)
            .with_seed(SEED);
        let (control, audio) = core.start(&graph(instrument)).map_err(told)?;
        let melody = &instrument.melodies[0];
        let score = Rc::new(Score::of(melody));
        let meter = Meter::new(4, 4).map_err(told)?;
        Ok(Self {
            control,
            audio,
            instrument,
            sound: Sound::new(instrument.name),
            origin: Sound::new(instrument.name),
            effect: None,
            is_with: true,
            is_equal: false,
            gains: NO_EFFECT,
            loudness: Loudness::new(f64::from(rate.hz())),
            louder: 0.0,
            is_silenced: false,
            quiet: 0,
            transport: Transport::new(rate, score.paces.tempo(0), meter),
            tempo: 96,
            speed: 100,
            melody,
            file: None,
            looked: None,
            score,
            transposition: 0,
            playing: None,
            first: 0,
            foot: Foot::default(),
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

    pub(crate) const fn origin(&self) -> &Sound {
        &self.origin
    }

    pub(crate) const fn instrument(&self) -> &'static Instrument {
        self.instrument
    }

    pub(crate) const fn effect(&self) -> Option<&Applied> {
        self.effect.as_ref()
    }

    pub(crate) const fn is_with(&self) -> bool {
        self.is_with
    }

    pub(crate) const fn is_equal(&self) -> bool {
        self.is_equal
    }

    /// By how many decibels the music is louder with the effect than without it, once that is known.
    pub(crate) fn louder(&self) -> Option<f64> {
        self.loudness.difference()
    }

    /// The melody that is chosen, unless it is a file.
    pub(crate) fn melody(&self) -> Option<&'static Melody> {
        self.played().is_none().then_some(self.melody)
    }

    const fn takes_notes(&self) -> bool {
        self.instrument.takes_notes()
    }

    /// The file that is chosen. What takes no notes leaves it to the other instruments.
    pub(crate) const fn file(&self) -> Option<&Opened> {
        self.file.as_ref()
    }

    /// The file whose notes the instrument plays.
    fn played(&self) -> Option<&Opened> {
        self.file().filter(|_| self.takes_notes())
    }

    pub(crate) fn score(&self) -> &Score {
        &self.score
    }

    /// Where the melody lies. For an instrument without pitches, this says nothing.
    pub(crate) fn reach(&self) -> Reach {
        let keys = || self.score.keys().map(|key| key + self.transposition);
        let played = || keys().filter(|key| KEYS.contains(key));
        let all = keys().count();
        Reach {
            keys: played()
                .min()
                .zip(played().max())
                .map(|(low, high)| [low, high]),
            left_out: all - played().count(),
            all,
        }
    }

    pub(crate) const fn types(&self) -> &Registry<f32> {
        self.control.types()
    }

    pub(crate) const fn session(&self) -> &Session {
        self.control.session()
    }

    /// What the instrument and the effect can be told.
    pub(crate) fn described(&self) -> Result<(Described, Option<Described>), String> {
        let of = |sound| Described::new(sound, self.types(), self.session());
        let effect = self.effect.as_ref().map(|one| of(&one.sound));
        Ok((of(&self.sound)?, effect.transpose()?))
    }

    /// The whole sound as a [text].
    pub(crate) fn text(&self) -> Result<String, String> {
        let (instrument, effect) = self.described()?;
        let effect = self.effect.as_ref().zip(effect.as_ref());
        Ok(text::write(
            (&self.sound, &instrument),
            effect.map(|(one, described)| (&one.sound, described)),
        ))
    }

    /// The sound of a part, and what it was before somebody changed it.
    fn part(&self, part: Part) -> Result<(&Sound, &Sound), String> {
        match (part, &self.effect) {
            (Part::Instrument, _) => Ok((&self.sound, &self.origin)),
            (Part::Effect, Some(one)) => Ok((&one.sound, &one.origin)),
            (Part::Effect, None) => Err("There is no effect.".to_owned()),
        }
    }

    /// The preset of a type with this id, or its defaults if the id is empty.
    fn preset(&self, node: &str, id: &str) -> Result<Preset, String> {
        if id.is_empty() {
            return Ok(Preset::new("", ""));
        }
        let presets = self.types().presets(node).unwrap_or_default();
        let known = presets.into_iter().find(|known| known.id == id);
        known.ok_or_else(|| format!("There is no preset “{id}”."))
    }

    /// Makes one of each instrument and effect, never to be played. What the nodes of a type share stays
    /// computed. The first piano takes so long that the sound would stop if it were made while another
    /// instrument plays.
    pub(crate) fn prepare(&mut self) -> Result<(), String> {
        let preparer = self.control.preparer().map_err(told)?;
        let instruments = INSTRUMENTS.iter().map(|instrument| {
            let id = INSTRUMENT;
            let node = NodeSpec::new(instrument.name);
            vec![Change::ReplaceNode { id, node }]
        });
        let present = self.effect.as_ref().map(|one| one.effect);
        let effects = EFFECTS
            .iter()
            .map(|one| exchanged(present, Some(one), NodeSpec::new(one.name)));
        for changes in instruments.chain(effects) {
            preparer.prepare(Edit::new(changes)).map_err(told)?;
        }
        Ok(())
    }

    /// Goes to a preset of an instrument, or to its defaults if the id is empty.
    pub(crate) fn select(
        &mut self,
        instrument: &'static Instrument,
        preset: &str,
    ) -> Result<(), String> {
        let origin = Sound {
            values: self.preset(instrument.name, preset)?,
            ..Sound::new(instrument.name)
        };
        self.exchange(instrument, origin.clone())?;
        self.origin = origin;
        Ok(())
    }

    /// Goes to a preset of an effect, or to its defaults if the id is empty, or to no effect. It is heard
    /// at once.
    pub(crate) fn select_effect(
        &mut self,
        effect: Option<&'static Effect>,
        preset: &str,
    ) -> Result<(), String> {
        let applied = effect.map(|effect| {
            let origin = self.origin_of(effect, preset)?;
            Ok::<_, String>(Applied {
                effect,
                sound: origin.clone(),
                origin,
            })
        });
        let applied = applied.transpose()?;
        self.is_with = true;
        self.loudness.clear();
        self.louder = 0.0;
        self.put_effect(applied)
    }

    /// An effect as one of its presets has it, in the way that suits it.
    fn origin_of(&self, effect: &Effect, preset: &str) -> Result<Sound, String> {
        let values = self.preset(effect.name, preset)?;
        Ok(Sound {
            node: effect.name,
            way: effect.way(&values),
            values,
        })
    }

    /// Puts another effect in the place of the one that is there, whose tail is cut.
    fn put_effect(&mut self, applied: Option<Applied>) -> Result<(), String> {
        let node = applied.as_ref().map_or_else(
            || NodeSpec::new(gain::NAME),
            |one| NodeSpec::from_preset(one.sound.node, &one.sound.values),
        );
        let [present, next] = [&self.effect, &applied].map(|one| Some(one.as_ref()?.effect));
        let time = self.edit(exchanged(present, next, node), Flicks::ZERO)?;
        self.effect = applied;
        if self.effect_takes_notes() {
            // Those that only a pedal of the instrument holds are over for the effect.
            let has_pedal = self.instrument.pedal.is_some();
            let held = self.playing.iter().flat_map(|playing| &playing.held);
            let held = held.filter(|note| !(has_pedal && note.is_up));
            for action in held.flat_map(|note| note.again(time)) {
                self.control.send_note(EFFECT, time, action).map_err(told)?;
            }
        }
        self.send_gains(time, SMOOTH)
    }

    /// Lets the effect be heard, or the sound without it, at the same place in the music.
    pub(crate) fn set_with(&mut self, is_with: bool) -> Result<(), String> {
        self.is_with = is_with;
        self.send_gains(self.now(), SMOOTH)
    }

    /// Lets both be equally loud, or as loud as they are.
    pub(crate) fn set_equal(&mut self, is_equal: bool) -> Result<(), String> {
        self.is_equal = is_equal;
        self.send_gains(self.now(), SETTLE)
    }

    /// How much is to be heard of the sound as it came, and of the effect.
    fn wanted(&self) -> [f64; 2] {
        let Some(applied) = &self.effect else {
            return NO_EFFECT;
        };
        // The louder one is turned down, as the guard could hold down what is turned up.
        // Beside one that is as good as silent, nothing would be left of the other.
        let can_be_equal = self.is_equal && self.louder.abs() < loudness::MOST;
        let louder = if can_be_equal { self.louder } else { 0.0 };
        let gain = |level: f64| Ratio::from(Decibels(level.min(0.0))).0;
        if self.is_with {
            effects::shares(&applied.sound.way).map(|share| share * gain(-louder))
        } else {
            NO_EFFECT.map(|share| share * gain(louder))
        }
    }

    fn send_gains(&mut self, time: Flicks, over: Flicks) -> Result<(), String> {
        self.gains = self.wanted();
        for (edge, gain) in TO_BOTH.into_iter().zip(self.gains) {
            let point = Point::new(time + over, Ratio(gain), Shape::Linear);
            let curve = Curve::new(time, [point]).map_err(told)?;
            self.control.send_gain_curve(edge, &curve).map_err(told)?;
        }
        Ok(())
    }

    /// Takes the sound of a text, and says what of it does not count.
    pub(crate) fn load(&mut self, text: &str) -> Result<Vec<String>, String> {
        let (sounds, mut problems) = text::read(text, self.types(), self.session())?;
        let (instrument, sound) = sounds.instrument;
        if let Err(error) = self.exchange(instrument, sound.clone()) {
            // Only the node itself knows whether a list of numbers makes sense.
            let mut rest = sound;
            let settings = rest.values.settings.iter();
            let lists = settings.filter(|(_, _, value)| matches!(value, Value::Data(_)));
            let lists = lists.map(|(name, place, _)| At {
                name: name.to_owned(),
                place,
                kin: Kin::Setting,
            });
            for list in lists.collect::<Vec<_>>() {
                problems.push(format!("“{}” is left out: {error}.", list.name));
                rest.put(&list, None);
            }
            self.exchange(instrument, rest)?;
        }
        self.origin = Sound {
            values: self.preset(instrument.name, &self.sound.values.id)?,
            ..Sound::new(instrument.name)
        };
        let effect = sounds.effect.map(|(effect, sound)| {
            Ok::<_, String>(Applied {
                effect,
                origin: self.origin_of(effect, &sound.values.id)?,
                sound,
            })
        });
        self.is_with = true;
        self.louder = 0.0;
        self.put_effect(effect.transpose()?)?;
        Ok(problems)
    }

    /// Changes one value of a part, given as in a [text].
    pub(crate) fn set(
        &mut self,
        part: Part,
        key: &str,
        value: &str,
    ) -> Result<Vec<String>, String> {
        let (sound, _) = self.part(part)?;
        let described = Described::new(sound, self.types(), self.session())?;
        let mut sound = sound.clone();
        let at = sound.read_value(&described, key, value);
        let at = at.map_err(|error| format!("{key}: {error}."))?;
        self.change(part, sound, &described, &at)
    }

    /// Lets one value of a part go back to where it was in the preset.
    pub(crate) fn reset(&mut self, part: Part, key: &str) -> Result<Vec<String>, String> {
        let (sound, origin) = self.part(part)?;
        let described = Described::new(sound, self.types(), self.session())?;
        let (_, at) = described
            .find(key)
            .ok_or_else(|| format!("{key} is not there."))?;
        let mut sound = sound.clone();
        let value = origin.value(&at).map(|value| {
            let data = match value {
                Value::Data(id) => origin.values.data.iter().find(|(known, _)| known == id),
                _ => None,
            };
            (value.clone(), data.map(|(_, data)| data.clone()))
        });
        sound.put(&at, value);
        self.change(part, sound, &described, &at)
    }

    /// Goes to a sound that differs in one value. A parameter moves there. A setting needs another
    /// node, which can be without some of the parameters.
    fn change(
        &mut self,
        part: Part,
        mut sound: Sound,
        described: &Described,
        at: &At,
    ) -> Result<Vec<String>, String> {
        self.loudness.hurry();
        let lost = if at.kin == Kin::Setting {
            sound.forget_unknown(&Described::new(&sound, self.types(), self.session())?)
        } else {
            Vec::new()
        };
        match (part, self.effect.clone()) {
            (Part::Effect, Some(present)) => {
                let applied = Applied { sound, ..present };
                self.change_effect(applied, described, at)?;
            }
            _ => self.change_instrument(sound, described, at)?,
        }
        Ok(lost)
    }

    fn change_effect(
        &mut self,
        applied: Applied,
        described: &Described,
        at: &At,
    ) -> Result<(), String> {
        match at.kin {
            Kin::Setting => return self.put_effect(Some(applied)),
            Kin::Parameter => {
                self.send_parameter(EFFECT, &applied.sound, described, at)?;
                self.effect = Some(applied);
            }
            Kin::Way => {
                self.effect = Some(applied);
                self.send_gains(self.now(), GLIDE)?;
            }
        }
        Ok(())
    }

    fn change_instrument(
        &mut self,
        sound: Sound,
        described: &Described,
        at: &At,
    ) -> Result<(), String> {
        if at.kin == Kin::Setting {
            return self.exchange(self.instrument, sound);
        }
        if !self.takes_notes() && self.playing.is_none() {
            // It is silent, and begins as another node.
            self.sound = sound;
            return Ok(());
        }
        if self
            .instrument
            .pedal
            .is_some_and(|key| key.name() == at.name)
        {
            self.sound = sound;
            return self.send_pedal(self.now(), GLIDE);
        }
        let time = self.now();
        let moves = self.send_parameter(INSTRUMENT, &sound, described, at)?;
        // Many of the others hold only for notes that start later. A long note would keep the listener
        // waiting.
        if !moves {
            self.strike_again(time)?;
        }
        self.sound = sound;
        Ok(())
    }

    /// Brings a parameter of a node to where a sound has it, and says whether it is a number, which moves
    /// there.
    fn send_parameter(
        &mut self,
        node: NodeId,
        sound: &Sound,
        described: &Described,
        at: &At,
    ) -> Result<bool, String> {
        let time = self.now();
        let one = described
            .parameters
            .get(&at.name)
            .ok_or("the parameter is gone")?;
        let value = sound.value(at).or_else(|| one.default_value(at.place));
        let value = value.ok_or("the parameter has no value")?;
        match value {
            Value::Number { number, unit } if one.kind().numbers().count() == 1 => {
                let point = Point::new(time + GLIDE, *number, Shape::Linear);
                let curve = Curve::new_in(*unit, time, [point]).map_err(told)?;
                self.control
                    .send_curve_by_name(node, &at.name, at.place, &curve)
            }
            value => self
                .control
                .send_value_by_name(node, &at.name, at.place, time, value),
        }
        .map_err(told)?;
        Ok(one.kind().numbers().next().is_some())
    }

    /// Goes to another sound. The notes whose keys are down start again there, so the melody goes on.
    /// Those that only the pedal holds are over: a bar of them would start all at once.
    fn exchange(&mut self, instrument: &'static Instrument, sound: Sound) -> Result<(), String> {
        let (was_kit, from_file) = (self.instrument.is_kit, self.played().is_some());
        let time = self.replace(instrument, sound, self.playing.is_some())?;
        self.loudness.clear();
        let to_file = self.played().is_some();
        let goes_on = if from_file && to_file {
            instrument.is_kit == was_kit
        } else {
            from_file == to_file && instrument.melody(self.melody.name).is_some()
        };
        if goes_on {
            if let Some(playing) = &mut self.playing {
                playing.held.retain(|note| !note.is_up);
                self.tell(time, false);
            }
            self.send_pedal(time, Flicks::ZERO)?;
            return self.strike_again(time);
        }
        // Another kind of instrument has melodies of its own, and plays other parts of a file.
        let place = self.tick();
        self.first = match &mut self.file {
            Some(_) if from_file && to_file => place,
            Some(opened) if to_file => opened.waits_at,
            Some(opened) => {
                opened.waits_at = place;
                0
            }
            None => 0,
        };
        self.melody = &instrument.melodies[0];
        self.write();
        if self.playing.is_some() {
            self.begin(time)?;
        }
        Ok(())
    }

    /// Writes out what is to be played.
    fn write(&mut self) {
        let is_kit = self.instrument.is_kit;
        self.score = Rc::new(match self.played() {
            Some(opened) => opened.file.score(opened.chosen(is_kit)),
            None => Score::of(self.melody),
        });
    }

    /// Puts another node in the place of the instrument, and says from when on it is there. What sounds
    /// fades out within milliseconds.
    fn replace(
        &mut self,
        instrument: &'static Instrument,
        sound: Sound,
        is_heard: bool,
    ) -> Result<Flicks, String> {
        // Each node holds the data that it reads, and these handles only bring it there.
        let mut handles = Vec::new();
        let store = self.control.data_mut();
        for (id, data) in &sound.values.data {
            handles.push(match store.get(*id) {
                Some(handle) => handle,
                None => store.insert(*id, data.clone()).map_err(told)?,
            });
        }
        let id = INSTRUMENT;
        let node = instrument.node(&sound, is_heard);
        let gone = has_second(&self.sound).then_some(Change::RemoveEdge { id: FROM_SECOND });
        let added = has_second(&sound).then(|| Change::AddEdge {
            id: FROM_SECOND,
            edge: Edge::new((INSTRUMENT, piano::SECOND), (HEARD, mix::IN.at(1))),
            group: None,
        });
        let changes = [gone, Some(Change::ReplaceNode { id, node }), added];
        let time = self.edit(changes.into_iter().flatten().collect(), Flicks::ZERO)?;
        if self.effect_takes_notes() {
            // It is still there, but the notes start again or are over.
            let sent = self.control.send_note(EFFECT, time, NoteAction::AllEnd);
            sent.map_err(told)?;
        }
        self.foot = Foot::default();
        self.control.data_mut().free_unused();
        (self.instrument, self.sound) = (instrument, sound);
        Ok(time)
    }

    /// Edits the graph as soon as possible, but not before a time, and says when. From then on everything
    /// is sent to what is there after the edit.
    fn edit(&mut self, changes: Vec<Change>, earliest: Flicks) -> Result<Flicks, String> {
        let preparer = self.control.preparer().map_err(told)?;
        let edit = preparer.prepare(Edit::new(changes)).map_err(told)?;
        // The other node runs for a whole control step before it is heard.
        let rate = self.session().rate();
        let begin = self.now().max(earliest).sample(rate);
        let sample = begin + 2 * self.session().step().samples() as u64;
        let time = Flicks::from_sample(sample, rate);
        self.play_until(time)?;
        self.control.send_edit(edit, time).map_err(told)?;
        self.since = time;
        Ok(time)
    }

    fn effect_takes_notes(&self) -> bool {
        self.effect
            .as_ref()
            .is_some_and(|one| one.effect.takes_notes)
    }

    /// Lets the instrument play, and the effect too if it takes notes.
    fn send_note(&mut self, time: Flicks, action: NoteAction) -> Result<(), String> {
        if self.effect_takes_notes() {
            self.control.send_note(EFFECT, time, action).map_err(told)?;
        }
        self.control
            .send_note(INSTRUMENT, time, action)
            .map_err(told)
    }

    /// Brings the pedal of an instrument that has one to where the melody or the listener holds it down
    /// further, within so much time and then on the way of the melody. The value of the listener stays
    /// what it is.
    ///
    /// Notation programs write a change of pedal as up and down again within a moment, or within none. The
    /// instrument hears one value in each control step, so the pedal stays up for one of them. How long its
    /// dampers need is its own matter.
    fn send_pedal(&mut self, time: Flicks, over: Flicks) -> Result<(), String> {
        let Some(key) = self.instrument.pedal else {
            return Ok(());
        };
        let own = match self.sound.values.values.by_name(key.name(), 0) {
            Some(Value::Number { number, .. }) => *number,
            _ => 0.0,
        };
        let playing = self.playing.as_ref();
        let way = playing.map_or(Way::at_rest(0.0), |playing| playing.pedal);
        let is_down = way.to.max(own) >= CATCHES;
        let rate = self.session().rate();
        let step = Flicks::from_sample(self.session().step().samples() as u64, rate);
        let Foot { lifted, last, .. } = self.foot;
        let start = if is_down {
            time.max(lifted + step).max(last)
        } else {
            time.max(last)
        };
        // A press that still waits is never heard, so the pedal has been up since before it.
        if self.foot.is_down && !is_down && start == time {
            self.foot.lifted = time;
        }
        (self.foot.is_down, self.foot.last) = (is_down, start);
        let ends = Some(way.end).filter(|end| *end > start + over);
        let times = [Some(start + over), ends].into_iter().flatten();
        let points = times.map(|time| Point::new(time, way.at(time).max(own), Shape::Linear));
        let points: Vec<_> = points.collect();
        let curve = Curve::new_in(Unit::Ratio, start, points).map_err(told)?;
        let sent = self.control.send_curve(INSTRUMENT, key, &curve);
        sent.map_err(told)
    }

    /// Starts the notes whose keys are down once more. As they keep their ids, those before them end.
    fn strike_again(&mut self, time: Flicks) -> Result<(), String> {
        let held = self.playing.iter().flat_map(|playing| playing.held.clone());
        let held: Vec<_> = held.filter(|note| !note.is_up).collect();
        for note in &held {
            for action in note.again(time) {
                self.send_note(time, action)?;
            }
        }
        if !held.is_empty() {
            self.tell(time, true);
        }
        Ok(())
    }

    /// Plays the music from its beginning, or from where somebody wants it to begin.
    ///
    /// The instrument is replaced by one of the same kind, as strings under a pedal would ring on into
    /// what comes now. The effect goes on, as a room does.
    pub(crate) fn play(&mut self) -> Result<(), String> {
        let time = self.replace(self.instrument, self.sound.clone(), true)?;
        self.begin(time)
    }

    /// Goes to where the music begins, if it plays. What sounds by itself has no part in that.
    fn play_again(&mut self) -> Result<(), String> {
        if self.playing.is_some() && self.takes_notes() {
            self.play()
        } else {
            Ok(())
        }
    }

    fn begin(&mut self, time: Flicks) -> Result<(), String> {
        self.is_silenced = false;
        let first = std::mem::take(&mut self.first);
        let playing = Playing::new(Rc::clone(&self.score), first);
        let tempo = self.paced(self.score.paces.tempo(first));
        self.transport = self
            .transport
            .moved_to(time, playing.position(0, first))
            .with_tempo(time, tempo)
            .started(time);
        self.control.send_transport(self.transport).map_err(told)?;
        self.playing = Some(playing);
        self.tell(time, false);
        self.send_pedal(time, Flicks::ZERO)
    }

    /// How fast the music goes, in percent of its own tempo.
    fn percent(&self) -> u32 {
        if self.played().is_some() {
            self.speed
        } else {
            // A melody has 100 quarter notes in a minute.
            self.tempo
        }
    }

    /// A tempo of the music as it is played.
    fn paced(&self, own: Tempo) -> Tempo {
        let milli_bpm = u64::from(own.milli_bpm()) * u64::from(self.percent()) / 100;
        let milli_bpm = u32::try_from(milli_bpm).unwrap_or(u32::MAX);
        Tempo::from_milli_bpm(milli_bpm.max(1)).expect("not 0")
    }

    /// Where the music is in its loop, or where it will begin, in ticks.
    fn ticks(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "exact for all that is played")]
        let [length, first] = [self.score.length, self.first].map(|ticks| ticks as f64);
        if self.playing.is_none() {
            return first;
        }
        let quarters = self.transport.position(self.now()).as_quarter_notes_f64();
        (quarters * f64::from(self.score.paces.quarter.get())).rem_euclid(length)
    }

    /// The same as a whole tick of the loop, whose end is its beginning.
    fn tick(&self) -> i64 {
        self.nearest(self.ticks())
    }

    #[expect(clippy::cast_possible_truncation, reason = "a tick of the loop")]
    fn nearest(&self, ticks: f64) -> i64 {
        (ticks.round() as i64).rem_euclid(self.score.length)
    }

    /// The length of the music in seconds, and where it is or will begin. Without notes, there is none.
    pub(crate) fn place(&self) -> (f64, f64) {
        if !self.takes_notes() {
            return (0.0, 0.0);
        }
        let own = [self.score.seconds(), self.score.paces.seconds(self.ticks())];
        let [length, place] = own.map(|seconds| 100.0 * seconds / f64::from(self.percent()));
        (length, place)
    }

    /// Goes on from another place, given in seconds from the start of the loop. If nothing plays, it
    /// begins there the next time. Notes that began before that place are not heard.
    pub(crate) fn seek(&mut self, seconds: f64) -> Result<(), String> {
        let (length, _) = self.place();
        if !(0.0..=length).contains(&seconds) {
            return Err(format!("{seconds} is not from 0 to {length} seconds."));
        }
        let own = self
            .score
            .paces
            .at(seconds * f64::from(self.percent()) / 100.0);
        self.first = self.nearest(own);
        self.play_again()
    }

    /// Lets go of all notes and of the pedal. What sounds rings out, or fades out if it takes no notes, and
    /// the effect rings out by itself. If nothing plays any more, that fades out too.
    pub(crate) fn stop(&mut self) -> Result<(), String> {
        if self.playing.is_none() {
            return self.silence();
        }
        self.end_all()?;
        self.playing = None;
        self.send_pedal(self.now(), Flicks::ZERO)?;
        self.transport = self.transport.stopped(self.now());
        self.control.send_transport(self.transport).map_err(told)
    }

    /// Lets everything fade out that still rings. Then other nodes are there, which have heard nothing, so
    /// whatever plays next begins in silence. It begins after the fade.
    fn silence(&mut self) -> Result<(), String> {
        if std::mem::replace(&mut self.is_silenced, true) {
            return Ok(());
        }
        let start = self.now();
        self.send_out(start, start + FADE, 0.0)?;
        let instrument = Change::ReplaceNode {
            id: INSTRUMENT,
            node: self.instrument.node(&self.sound, false),
        };
        let effect = self.effect.as_ref().map(|one| Change::ReplaceNode {
            id: EFFECT,
            node: NodeSpec::from_preset(one.sound.node, &one.sound.values),
        });
        let changes = [instrument].into_iter().chain(effect).collect();
        let time = self.edit(changes, start + FADE)?;
        self.foot = Foot::default();
        // By then those before them are gone.
        self.since = time + GLIDE;
        self.send_out(self.since, self.since, 1.0)
    }

    /// Moves the gain of everything that is heard.
    fn send_out(&mut self, from: Flicks, to: Flicks, gain: f64) -> Result<(), String> {
        let curve = Curve::new(from, [Point::new(to, Ratio(gain), Shape::Linear)]);
        let curve = curve.map_err(told)?;
        self.control.send_gain_curve(TO_GUARD, &curve).map_err(told)
    }

    fn end_all(&mut self) -> Result<(), String> {
        let time = self.now();
        if let Some(playing) = &mut self.playing {
            playing.held.clear();
            playing.pedal = Way::at_rest(0.0);
            match self.instrument.level {
                Some(level) => {
                    let silence = Point::new(time + FADE, SILENCE, Shape::Linear);
                    let curve = Curve::new(time, [silence]).map_err(told)?;
                    let sent = self.control.send_curve(INSTRUMENT, level, &curve);
                    sent.map_err(told)?;
                }
                None => self.send_note(time, NoteAction::AllEnd)?,
            }
            self.tell(time, false);
        }
        Ok(())
    }

    /// Chooses another melody. If one plays, this one begins at once.
    pub(crate) fn choose(&mut self, name: &str) -> Result<(), String> {
        let melody = self.instrument.melody(name);
        self.melody = melody.ok_or_else(|| format!("There is no melody “{name}”."))?;
        self.file = None;
        self.begin_other()
    }

    /// Says why a MIDI file cannot be played, if that is so.
    pub(crate) fn look(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.looked = Some((bytes.to_vec(), File::read(bytes)?));
        Ok(())
    }

    /// Chooses a MIDI file. If a melody plays, this begins at once.
    pub(crate) fn open(&mut self, bytes: &[u8]) -> Result<(), String> {
        let looked = self.looked.take().filter(|(known, _)| known == bytes);
        let file = looked.map_or_else(|| File::read(bytes), |(_, file)| Ok(file))?;
        let chosen = [false, true].map(|is_kit| file.usual(is_kit));
        self.file = Some(Opened {
            file,
            chosen,
            waits_at: 0,
        });
        self.begin_other()
    }

    fn begin_other(&mut self) -> Result<(), String> {
        self.first = 0;
        self.write();
        self.play_again()
    }

    /// Chooses the parts of the file that instruments of this kind play. The music goes on from its
    /// place.
    pub(crate) fn choose_parts(&mut self, parts: &[usize]) -> Result<(), String> {
        let is_kit = self.instrument.is_kit;
        let opened = self.file.as_mut().ok_or("There is no file.")?;
        let chosen = &mut opened.chosen[usize::from(is_kit)];
        if let Some(wrong) = parts.iter().find(|part| **part >= chosen.len()) {
            return Err(format!("There is no part {wrong}."));
        }
        for (part, is_chosen) in chosen.iter_mut().enumerate() {
            *is_chosen = parts.contains(&part);
        }
        self.first = self.tick();
        self.write();
        self.play_again()
    }

    /// Changes the tempo of melodies, in quarter notes in a minute. The music goes on from its place.
    pub(crate) fn set_tempo(&mut self, bpm: u32) -> Result<(), String> {
        self.tempo = within(bpm, TEMPOS)?;
        self.send_tempo()
    }

    /// Changes the speed of files, in percent of their own.
    pub(crate) fn set_speed(&mut self, percent: u32) -> Result<(), String> {
        self.speed = within(percent, SPEEDS)?;
        self.send_tempo()
    }

    fn send_tempo(&mut self) -> Result<(), String> {
        let tempo = self.paced(self.score.paces.tempo(self.tick()));
        self.transport = self.transport.with_tempo(self.now(), tempo);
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
        let mut computed = Computed {
            place: (self.playing.is_some() && self.takes_notes()).then(|| self.place().1),
            ..Computed::default()
        };
        self.play_until(Flicks::from_sample(end, rate))?;
        let mut output = Output::default();
        self.audio.compute(frames as usize, &mut output);
        self.compare(&output)?;
        computed.louder = self.louder();
        computed.is_silent = self.is_over(&output, u64::from(frames));
        computed.channels = output.speakers;
        computed.events = std::mem::take(&mut self.events);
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

    /// Whether nothing is heard, and nothing comes any more unless something begins. What an effect that is
    /// left out still has would be heard later, and an echo may come after a long pause.
    fn is_over(&mut self, output: &Output, frames: u64) -> bool {
        let mut samples = output.speakers.iter().chain(&output.wet).flatten();
        if samples.any(|sample| sample.abs() >= SILENT) {
            self.quiet = 0;
            return false;
        }
        self.quiet += frames;
        let pause = self.effect.as_ref().and_then(|one| {
            let (key, usual) = one.effect.pause?;
            Some(one.sound.values.settings.get(key).unwrap_or(usual))
        });
        let Seconds(pause) = pause.unwrap_or(Seconds(0.0));
        #[expect(clippy::cast_precision_loss, reason = "nobody waits for so long")]
        let quiet = self.quiet as f64 / f64::from(self.session().rate().hz());
        self.is_silenced || quiet > pause
    }

    /// Measures how loud the music is with the effect and without it, and keeps both equal if they are to
    /// be. After the end of the music, only the effect is left.
    fn compare(&mut self, output: &Output) -> Result<(), String> {
        let Some(applied) = self.effect.as_ref().filter(|_| self.playing.is_some()) else {
            return Ok(());
        };
        let shares = effects::shares(&applied.sound.way);
        self.loudness.hear([&output.dry, &output.wet], shares);
        self.louder = self.loudness.difference().unwrap_or(self.louder);
        let mut gains = self.gains.into_iter().zip(self.wanted());
        if gains.any(|(sent, wanted)| (sent - wanted).abs() > UNEQUAL * wanted) {
            self.send_gains(self.now(), SETTLE)?;
        }
        Ok(())
    }

    /// Sends everything of the melody before a time that the core does not have yet.
    fn play_until(&mut self, end: Flicks) -> Result<(), String> {
        // Each key of a kit is a drum, and not a pitch.
        let is_kit = self.instrument.is_kit;
        let transposition = if is_kit { 0 } else { self.transposition };
        let now = self.now();
        let has_pedal = self.instrument.pedal.is_some();
        // The eye follows what moves from piece to piece, and for one piece more, to where it ends.
        let longer = GLIDE.max(end.max(now) - now);
        if self.playing.as_ref().is_some_and(|playing| {
            let mut ways = playing.ways();
            ways.any(|way| (way.start..way.end + longer).contains(&now))
        }) {
            self.tell(now, false);
        }
        let mut left = MOST_AT_ONCE;
        let mut pedal_waits = None;
        while let Some(playing) = &mut self.playing {
            let Some((step, position)) = playing.next() else {
                break;
            };
            let time = self.transport.time(position).filter(|time| *time < end);
            let Some(time) = time else { break };
            let over = match step.what {
                What::Move { length, .. } | What::Pedal { length, .. } => {
                    let end = playing.position(playing.rounds, step.at + i64::from(length));
                    self.transport.time(end)
                }
                _ => None,
            };
            // The last step of a round is the end of it.
            playing.pass();
            if left == 0 && matches!(step.what, What::Start(..) | What::Move { .. }) {
                continue;
            }
            // It may lie within the reach of an edit that was sent before it.
            let time = time.max(now);
            if let What::Tempo(own) = step.what {
                self.transport = self.transport.with_tempo(time, self.paced(own));
                self.control.send_transport(self.transport).map_err(told)?;
                continue;
            }
            let until = over.map_or(time, |until| until.max(time));
            let is_smooth = matches!(
                step.what,
                What::Move {
                    who: Who::Part(_),
                    ..
                }
            );
            let until = if is_smooth { time + SMOOTH } else { until };
            let actions = playing.take(step, transposition, has_pedal, time..until);
            let is_strike = !actions.is_empty() && matches!(step.what, What::Start(..));
            left = left.saturating_sub(actions.len().max(1));
            for action in actions {
                self.send_note(time, action)?;
            }
            if matches!(step.what, What::Pedal { .. }) {
                if left == 0 {
                    pedal_waits = Some(time);
                } else {
                    self.send_pedal(time, Flicks::ZERO)?;
                }
            }
            self.tell(time, is_strike);
        }
        pedal_waits.map_or(Ok(()), |time| self.send_pedal(time, Flicks::ZERO))
    }

    /// Notes for the page which notes are held from a time on, and where the melody has them.
    fn tell(&mut self, time: Flicks, is_strike: bool) {
        let sample = time.sample(self.session().rate());
        let playing = self.playing.as_ref();
        let held = playing.into_iter().flat_map(|playing| &playing.held);
        let held: Vec<_> = held
            .map(|note| Heard {
                hertz: note.pitch(time).hertz(),
                bend: note.bend.at(time),
                pressure: note.pressure.at(time),
                timbre: note.timbre.at(time),
            })
            .collect();
        let pedal = playing.map_or(0.0, |playing| playing.pedal.at(time));
        match self.events.last_mut() {
            Some(last) if last.sample == sample => {
                last.held = held;
                last.pedal = pedal;
                last.is_strike |= is_strike;
            }
            _ => self.events.push(Event {
                sample,
                held,
                pedal,
                is_strike,
            }),
        }
    }
}

/// What is heard of the sound as it came, and of an effect that is not there.
const NO_EFFECT: [f64; 2] = [1.0, 0.0];

impl Instrument {
    /// A node with this sound. One that sounds by itself is silent unless it is to be heard.
    fn node(&self, sound: &Sound, is_heard: bool) -> NodeSpec {
        let node = NodeSpec::from_preset(sound.node, &sound.values);
        match self.level {
            Some(level) if !is_heard => node.with_value(level, SILENCE),
            _ => node,
        }
    }
}

impl Opened {
    /// Which parts an instrument of this kind plays.
    pub(crate) fn chosen(&self, is_kit: bool) -> &[bool] {
        &self.chosen[usize::from(is_kit)]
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
    fn new(id: NoteId, key: i32, strike: &Strike) -> Self {
        Self {
            id,
            part: strike.part,
            key,
            is_up: false,
            velocity: strike.velocity,
            bend: Way::at_rest(strike.bend),
            pressure: Way::at_rest(strike.pressure),
            timbre: Way::at_rest(strike.timbre),
        }
    }

    /// What starts it for the first time.
    fn start(&self, time: Flicks) -> impl Iterator<Item = NoteAction> {
        let is_moved = self.pressure.to > 0.0 || (self.timbre.to - 0.5).abs() > 0.0;
        // The rest would say what holds for every note that starts.
        self.again(time).take(if is_moved { 3 } else { 1 })
    }

    fn pitch(&self, time: Flicks) -> Pitch {
        self.bent(self.bend.at(time))
    }

    fn bent(&self, bend: f64) -> Pitch {
        Pitch::new(f64::from(self.key) + bend).expect("a bend of a few octaves at most")
    }

    /// Lets something about it go elsewhere over some time.
    fn go(&mut self, to: To, over: &Range<Flicks>) -> NoteAction {
        let to = match to {
            To::Bend(to) => {
                self.bend.go(to, over);
                NoteChange::Pitch(self.bent(to))
            }
            To::Pressure(to) => {
                self.pressure.go(to, over);
                NoteChange::Pressure(Amount::clamped(to))
            }
            To::Timbre(to) => {
                self.timbre.go(to, over);
                NoteChange::Timbre(Amount::clamped(to))
            }
        };
        NoteAction::Change {
            id: self.id,
            to,
            over: over.end - over.start,
        }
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
    /// Begins at a tick, with the pedal where the music has it there. Notes come with all that is theirs,
    /// and what is left of earlier ones is not played.
    fn new(score: Rc<Score>, first: i64) -> Self {
        let next = score.steps.partition_point(|step| step.at < first);
        // A foot on its way at that place has arrived.
        let mut before = score.steps[..next].iter().rev();
        let pedal = before.find_map(|step| match step.what {
            What::Pedal { to, .. } => Some(to),
            _ => None,
        });
        // There may be nothing left of this round.
        let is_over = next == score.steps.len();
        Self {
            rounds: is_over.into(),
            next: if is_over { 0 } else { next },
            held: Vec::new(),
            pedal: Way::at_rest(pedal.unwrap_or(0.0)),
            score,
        }
    }

    /// All that can be on its way.
    fn ways(&self) -> impl Iterator<Item = &Way> {
        let notes = self.held.iter();
        let notes = notes.flat_map(|note| [&note.bend, &note.pressure, &note.timbre]);
        notes.chain([&self.pedal])
    }

    /// The step that comes next, and its place in the music. There is none if nothing is to be played.
    fn next(&self) -> Option<(Step, Position)> {
        let step = *self.score.steps.get(self.next)?;
        Some((step, self.position(self.rounds, step.at)))
    }

    /// Goes on to the step after that.
    fn pass(&mut self) {
        self.next += 1;
        if self.next == self.score.steps.len() {
            self.next = 0;
            self.rounds += 1;
        }
    }

    /// The place of a tick of a round.
    fn position(&self, round: i64, tick: i64) -> Position {
        let ticks = round.saturating_mul(self.score.length).saturating_add(tick);
        Position::from_ticks(ticks, self.score.paces.quarter).unwrap_or(Position::MAX)
    }

    /// Does a step, a move over some time and everything else at its beginning, and says what the
    /// instrument has to do. There is nothing to do for a note that is left out. The id of a note says
    /// which one of the melody it is, as chance in the instrument follows from it.
    ///
    /// An instrument that has a pedal hears of each key that goes up, and does the rest. For any other
    /// one, the notes go on until the pedal goes up.
    fn take(
        &mut self,
        step: Step,
        transposition: i32,
        has_pedal: bool,
        over: Range<Flicks>,
    ) -> Vec<NoteAction> {
        let end = |id| NoteAction::End {
            id,
            velocity: Amount::HALF,
        };
        let id = |note: usize| NoteId(note as u64);
        match step.what {
            // The one who sends the steps changes the tempo.
            What::Tempo(_) => Vec::new(),
            What::Pedal { to, .. } => {
                self.pedal.go(to, &over);
                if self.is_caught() {
                    return Vec::new();
                }
                let over = self.let_go(|note| note.is_up);
                if has_pedal {
                    Vec::new()
                } else {
                    over.into_iter().map(end).collect()
                }
            }
            What::Start(note, strike) => {
                let key = i32::from(strike.key) + transposition;
                if !KEYS.contains(&key) {
                    return Vec::new();
                }
                let id = id(note);
                // The same key again, or the same note of the round before: the pedal does not hold
                // two of them.
                let mut before =
                    self.let_go(|note| note.is_up && (note.key == key || note.id == id));
                if has_pedal {
                    before.clear();
                }
                if self.held.len() >= MOST_HELD {
                    before.push(self.held.remove(0).id);
                }
                let mut actions: Vec<_> = before.into_iter().map(end).collect();
                let note = Held::new(id, key, &strike);
                self.held.push(note);
                actions.extend(note.start(over.start));
                actions
            }
            What::End(note) => {
                let id = id(note);
                let is_caught = self.is_caught();
                let Some(place) = self.place(id) else {
                    return Vec::new();
                };
                if is_caught {
                    self.held[place].is_up = true;
                } else {
                    self.held.remove(place);
                }
                if is_caught && !has_pedal {
                    Vec::new()
                } else {
                    vec![end(id)]
                }
            }
            What::Move { who, to, .. } => {
                let held = self.held.iter_mut().filter(|held| match who {
                    Who::Note(note) => held.id == id(note) && !held.is_up,
                    Who::Part(part) => held.part == part,
                });
                held.map(|held| held.go(to, &over)).collect()
            }
        }
    }

    /// Forgets some of the notes, and says which.
    fn let_go(&mut self, which: impl Fn(&Held) -> bool) -> Vec<NoteId> {
        let ids = self
            .held
            .iter()
            .filter(|note| which(note))
            .map(|note| note.id);
        let ids = ids.collect();
        self.held.retain(|note| !which(note));
        ids
    }

    /// Whether the pedal holds the notes whose keys go up.
    fn is_caught(&self) -> bool {
        self.pedal.to >= CATCHES
    }

    /// Where a note is whose key is down.
    fn place(&self, id: NoteId) -> Option<usize> {
        let mut held = self.held.iter();
        held.position(|note| note.id == id && !note.is_up)
    }
}

/// A number that lies between two others.
fn within(number: u32, [low, high]: [u32; 2]) -> Result<u32, String> {
    if (low..=high).contains(&number) {
        Ok(number)
    } else {
        Err(format!("{number} is not from {low} to {high}."))
    }
}

/// What puts an effect in the place of another one. The edge to a sidechain can only be there with it.
fn exchanged(present: Option<&Effect>, next: Option<&Effect>, node: NodeSpec) -> Vec<Change> {
    let id = TO_SIDECHAIN;
    let sidechain = |effect: Option<&Effect>| effect.and_then(|one| one.sidechain);
    let gone = sidechain(present).map(|_| Change::RemoveEdge { id });
    let added = sidechain(next).map(|key| Change::AddEdge {
        id,
        edge: Edge::new((HEARD, mix::OUT), (EFFECT, key)),
        group: None,
    });
    let replaced = Change::ReplaceNode { id: EFFECT, node };
    let changes = [gone, Some(replaced), added];
    changes.into_iter().flatten().collect()
}

/// Whether an instrument has a second pair of microphones.
fn has_second(sound: &Sound) -> bool {
    sound.node == piano::NAME && matches!(sound.values.settings.get(piano::PAIRS), Ok(2))
}

/// The instrument, the way through the effect and the one past it, the guard, and the ways out.
fn graph(instrument: &Instrument) -> Graph {
    let guard = NodeSpec::new(compressor::NAME)
        .with_value(compressor::THRESHOLD, Decibels(LOUDEST))
        .with_value(compressor::RATIO, Plain(20.0))
        .with_value(compressor::KNEE, Decibels(0.0))
        .with_value(compressor::ATTACK, Seconds(0.001))
        .with_value(compressor::RELEASE, Seconds(0.2));
    let mut graph = Graph::default();
    for (id, node) in [
        (INSTRUMENT, NodeSpec::new(instrument.name)),
        (HEARD, NodeSpec::new(mix::NAME)),
        (EFFECT, NodeSpec::new(gain::NAME)),
        (BOTH, NodeSpec::new(mix::NAME)),
        (GUARD, guard),
        (SPEAKERS, NodeSpec::new(sink::NAME)),
        (DRY, NodeSpec::new(sink::NAME)),
        (WET, NodeSpec::new(sink::NAME)),
    ] {
        graph.nodes.insert(id, node);
    }
    // Every instrument and every effect of Tonemill calls its output the same, and every effect its input.
    let [from_instrument, wet] = [INSTRUMENT, EFFECT].map(|node| (node, synthesizer::OUT));
    let dry = (HEARD, mix::OUT);
    let [to_dry, to_wet] = TO_BOTH;
    let [dry_gain, wet_gain] = NO_EFFECT.map(Ratio);
    for (id, edge) in [
        (
            EdgeId::from_name("to heard"),
            Edge::new(from_instrument, (HEARD, mix::IN.at(0))),
        ),
        (
            EdgeId::from_name("to effect"),
            Edge::new(dry, (EFFECT, gain::IN)),
        ),
        (
            to_dry,
            Edge::new(dry, (BOTH, mix::IN.at(0))).with_gain(dry_gain),
        ),
        (
            to_wet,
            Edge::new(wet, (BOTH, mix::IN.at(1))).with_gain(wet_gain),
        ),
        (
            TO_GUARD,
            Edge::new((BOTH, mix::OUT), (GUARD, compressor::IN)),
        ),
        (
            EdgeId::from_name("to speakers"),
            Edge::new((GUARD, compressor::OUT), (SPEAKERS, sink::IN)),
        ),
        (
            EdgeId::from_name("dry out"),
            Edge::new(dry, (DRY, sink::IN)),
        ),
        (
            EdgeId::from_name("wet out"),
            Edge::new(wet, (WET, sink::IN)),
        ),
    ] {
        graph.edges.insert(id, edge);
    }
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
mod with_effect;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments;
    use crate::midi::written::{After, bend, control, file, key, numbers, tempo};

    pub(super) const RATE: u32 = 48_000;

    pub(super) fn engine(preset: &str, melody: &str) -> Engine {
        let rate = SampleRate::new(RATE).expect("a valid rate");
        let mut engine = Engine::new(rate).expect("a graph that fits");
        engine
            .select(&INSTRUMENTS[0], preset)
            .expect("a preset that is there");
        engine.choose(melody).expect("a melody that is there");
        engine
    }

    fn piano(melody: &str) -> Engine {
        let mut engine = engine("", melody);
        let piano = instruments::find("piano").expect("it is there");
        engine.select(piano, "").expect("the defaults");
        engine
    }

    /// Computes as the page does, in small pieces.
    pub(super) fn run(engine: &mut Engine, milliseconds: u32) -> Computed {
        let mut all = Computed::default();
        for _ in 0..milliseconds / 10 {
            let piece = engine.compute(RATE / 100).expect("a valid melody");
            assert_eq!(piece.reports, [""; 0]);
            for (channel, samples) in all.channels.iter_mut().zip(piece.channels) {
                channel.extend(samples);
            }
            all.events.extend(piece.events);
            all.is_silent = piece.is_silent;
            all.louder = piece.louder;
            all.is_held_down |= piece.is_held_down;
        }
        all
    }

    /// With the melody that suits it, and with the two that are the loudest for most: chords that are
    /// struck again and again, and notes that pile up, under the pedal too. The defaults play all.
    #[test]
    fn every_preset_is_heard_and_stays_below_the_guard() {
        const LOUD: [&str; 5] = [
            "Short chords",
            "Rising arpeggio",
            "Broken chords",
            "Plain beat",
            "Rolls and cymbals",
        ];
        for instrument in INSTRUMENTS {
            let mut presets = types().presets(instrument.name).expect("it is there");
            presets.push(Preset::new("", ""));
            for preset in presets {
                let mut engine = engine("", "Chords");
                engine.set_tempo(200).expect("the fastest");
                let suggestion = instrument.suggestion(&preset);
                for melody in instrument.melodies {
                    let is_chosen = LOUD.contains(&melody.name) || suggestion == Some(melody.name);
                    if !is_chosen && !preset.id.is_empty() && instrument.takes_notes() {
                        continue;
                    }
                    // Each time from silence, or a gong would ring on through all of them.
                    engine.stop().expect("it can stop");
                    engine
                        .select(instrument, &preset.id)
                        .expect("a valid preset");
                    engine.choose(melody.name).expect("a melody of its own");
                    engine.play().expect("a valid melody");
                    // Without notes, strong gusts and waves come by chance. A single crest is held down
                    // unnoticed: the page says nothing before the fifth piece in half a second.
                    let (seconds, most) = if instrument.takes_notes() {
                        (2, 0)
                    } else {
                        (60, 4)
                    };
                    let heard: Vec<_> = (0..100 * seconds).map(|_| run(&mut engine, 10)).collect();
                    let pair = format!("{}, {}", preset.id, melody.name);
                    let held = |pieces: &[Computed]| {
                        let held = pieces.iter().filter(|piece| piece.is_held_down);
                        held.count()
                    };
                    let is_loud = heard.windows(50).any(|pieces| held(pieces) > most);
                    assert!(!is_loud, "{pair}: too loud");
                    let loudest = heard
                        .iter()
                        .flat_map(|piece| &piece.channels)
                        .flatten()
                        .fold(0.0, |most: f32, x| most.max(x.abs()));
                    assert!(loudest > 0.001 && loudest < 1.0, "{pair}: {loudest}");
                }
            }
        }
    }

    #[test]
    fn another_preset_goes_on_at_the_same_place() {
        let mut steady = engine("sub-bass", "Slow line");
        let mut changed = engine("round-bass", "Slow line");
        for engine in [&mut steady, &mut changed] {
            engine.play().expect("a valid melody");
            run(engine, 1_000);
        }
        changed
            .select(&INSTRUMENTS[0], "warm-pad")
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
    pub(super) fn steepest(sound: &[f32]) -> f32 {
        sound
            .windows(2)
            .fold(0.0, |most, pair| most.max((pair[1] - pair[0]).abs()))
    }

    /// Both are so soft that a click would be steeper than anything in them.
    #[test]
    fn a_change_while_it_plays_makes_no_click() {
        let mut engine = engine("sub-bass", "Long note");
        engine.play().expect("a valid melody");
        run(&mut engine, 500);
        let mut steady = steepest(&run(&mut engine, 500).channels[0]);
        let mut around = Vec::new();
        for preset in ["hollow-bass", "sub-bass", "hollow-bass"] {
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
            engine
                .set(Part::Instrument, key, value)
                .expect("a valid value");
            around.push(steepest(&run(&mut engine, 100).channels[0]));
            steady = steady.max(steepest(&run(&mut engine, 300).channels[0]));
        }
        engine.seek(9.0).expect("a place within the loop");
        around.push(steepest(&run(&mut engine, 100).channels[0]));
        assert!(
            around.iter().all(|step| *step < 1.5 * steady),
            "{steady}: {around:?}"
        );
    }

    #[test]
    fn nothing_hangs_after_many_changes() {
        let mut engine = engine("warm-pad", "Chords");
        engine.play().expect("a valid melody");
        let presets = types().presets("synthesizer").expect("it is there");
        for (index, preset) in (0..).zip(&presets) {
            engine
                .select(&INSTRUMENTS[0], &preset.id)
                .expect("a valid preset");
            if index % 3 == 0 {
                engine
                    .set(Part::Instrument, "tempo", "9")
                    .expect_err("no parameter");
                engine.set_tempo(60 + 3 * index).expect("a valid tempo");
            }
            run(&mut engine, 30);
        }
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        assert_eq!(
            engine.melody().map(|melody| melody.name),
            Some("Plain beat")
        );
        run(&mut engine, 1_000);
        falls_silent(&mut engine);
    }

    /// Stops, and waits until nothing sounds.
    pub(super) fn falls_silent(engine: &mut Engine) {
        engine.stop().expect("it plays");
        let end = run(engine, 15_000);
        assert!(end.is_silent);
        let last = end.events.last().expect("the notes ended");
        assert!(last.held.is_empty() && last.pedal == 0.0);
    }

    /// With an instrument that has a pedal of its own, and with one that has none.
    #[test]
    fn nothing_hangs_after_changes_under_the_pedal() {
        for name in ["synthesizer", "piano"] {
            let instrument = instruments::find(name).expect("it is there");
            let changes: [fn(&mut Engine); 6] = [
                |_| {},
                |engine| engine.transpose(5).expect("a valid step"),
                |engine| {
                    engine
                        .choose("Slow line")
                        .expect("a melody without a pedal");
                },
                |engine| engine.choose("Broken chords").expect("the same once more"),
                |engine| {
                    engine
                        .set(Part::Instrument, "voices", "8")
                        .expect("a valid value");
                },
                |engine| {
                    let other = ["synthesizer", "piano"];
                    let other = other.iter().find(|name| **name != engine.instrument().name);
                    let other = instruments::find(other.expect("two names")).expect("it is there");
                    engine.select(other, "").expect("the defaults");
                },
            ];
            for change in changes {
                let mut engine = engine("sub-bass", "Broken chords");
                engine.select(instrument, "").expect("the defaults");
                engine.play().expect("a valid melody");
                // The pedal is down, and holds notes whose keys are up.
                let before = run(&mut engine, 1_500);
                let last = before.events.last().expect("it plays");
                assert!(last.pedal > 0.99 && last.held.len() > 3);
                change(&mut engine);
                run(&mut engine, 700);
                falls_silent(&mut engine);
            }
        }
    }

    /// What an instrument without a pedal was told to play is what the page says is held, at each step
    /// of each melody, also when the keys move meanwhile. With a pedal, it hears of each key.
    #[test]
    fn an_instrument_hears_of_the_end_of_each_note() {
        for melody in crate::melodies::TUNES {
            for has_pedal in [false, true] {
                let mut playing = Playing::new(Rc::new(Score::of(melody)), 0);
                let mut sounding: Vec<NoteId> = Vec::new();
                for count in 0..3 * playing.score.steps.len() {
                    let (step, _) = playing.next().expect("a melody");
                    playing.pass();
                    let transposition = if count % 7 < 3 { 5 } else { 0 };
                    let over = Flicks::ZERO..Flicks::ZERO;
                    for action in playing.take(step, transposition, has_pedal, over) {
                        match action {
                            NoteAction::Start { id, .. } => {
                                assert!(!sounding.contains(&id), "{}: {id:?}", melody.name);
                                sounding.push(id);
                            }
                            NoteAction::End { id, .. } => {
                                let before = sounding.len();
                                sounding.retain(|other| *other != id);
                                assert_eq!(sounding.len() + 1, before, "{}", melody.name);
                            }
                            _ => {}
                        }
                    }
                    let held = playing.held.iter();
                    let held = held.filter(|note| !(has_pedal && note.is_up));
                    let mut held: Vec<_> = held.map(|note| note.id).collect();
                    held.sort_unstable_by_key(|id| id.0);
                    sounding.sort_unstable_by_key(|id| id.0);
                    assert_eq!(held, sounding, "{}", melody.name);
                }
            }
        }
    }

    /// After a change under the pedal, the melody plays on to where it goes without one, and there is
    /// silence between its short notes.
    #[test]
    fn no_note_goes_on_after_changes_under_the_pedal() {
        let organ = |engine: &mut Engine| {
            let organ = engine.select(&INSTRUMENTS[0], "simple-organ");
            organ.expect("a preset that is there");
        };
        for change in 0..4 {
            let mut engine = engine("simple-organ", "Without and with");
            engine.set_tempo(200).expect("the fastest");
            engine.play().expect("a valid melody");
            // Into the bars with the pedal, and then to the first one of the next round.
            let before = run(&mut engine, 5_800).events;
            assert!(before.last().is_some_and(|event| event.held.len() > 3));
            match change {
                0 => engine.transpose(5).expect("a valid step"),
                1 => drop(
                    engine
                        .set(Part::Instrument, "voices", "9")
                        .expect("a valid value"),
                ),
                2 => organ(&mut engine),
                _ => {
                    let piano = instruments::find("piano").expect("it is there");
                    engine.select(piano, "").expect("the defaults");
                    run(&mut engine, 100);
                    organ(&mut engine);
                }
            }
            // Another sound does not take over what only the pedal holds.
            let after = run(&mut engine, 10).events;
            let held = after.last().map(|event| event.held.len());
            assert!(
                change == 0 || held.is_some_and(|held| held <= 1),
                "{change}: {held:?}"
            );
            run(&mut engine, 5_000);
            engine.set_tempo(60).expect("a slow one");
            let heard = run(&mut engine, 2_000);
            let parts = heard.channels[0].chunks(RATE as usize / 100);
            let parts: Vec<_> = parts.map(peak).collect();
            let least = parts.iter().copied().fold(1.0, f32::min);
            assert!(least < 0.01 * peak(&parts), "{change}: {least}");
        }
    }

    pub(super) fn peak(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |most, x| most.max(x.abs()))
    }

    /// The pedal of the melody reaches the strings: struck briefly, they ring on for a bar.
    #[test]
    fn a_piano_gets_the_pedal_of_the_melody() {
        let mut engine = piano("High bells");
        engine.set_tempo(200).expect("the fastest");
        engine.play().expect("a valid melody");
        let struck = peak(&run(&mut engine, 1_200).channels[0]);
        run(&mut engine, 800);
        let ringing = peak(&run(&mut engine, 100).channels[0]);
        assert!(ringing > 0.03 * struck, "{ringing} {struck}");
    }

    /// The second pair of microphones comes and goes with its setting, while the melody plays on.
    #[test]
    fn a_piano_is_heard_through_both_pairs() {
        let mut engine = piano("Broken chords");
        // So that each round is struck alike.
        engine
            .set(Part::Instrument, "loose timing", "0")
            .expect("a valid value");
        engine.play().expect("a valid melody");
        let [one, both, again] = ["1", "2", "1"].map(|pairs| {
            engine
                .set(Part::Instrument, "pairs", pairs)
                .expect("a valid value");
            engine.seek(0.0).expect("the beginning");
            decibels(&run(&mut engine, 2_000).channels[0])
        });
        assert!(both > one + 1.0, "{one} {both}");
        assert!((again - one).abs() < 0.5, "{one} {again}");
    }

    /// Notes sound on under the pedal, end with it, and are not held twice, over the end of the loop too.
    #[test]
    fn the_pedal_holds_notes_whose_keys_are_up() {
        let mut engine = engine("sub-bass", "Without and with");
        engine.set_tempo(200).expect("the fastest");
        engine.play().expect("a valid melody");
        // Two rounds of eight bars of 1.2 seconds.
        let events = run(&mut engine, 19_200).events;
        let dry = |event: &&Event| event.pedal == 0.0;
        assert!(events.iter().filter(dry).all(|event| event.held.len() <= 1));
        let most = events.iter().map(|event| event.held.len()).max();
        // A bar has six pitches, and those of the bar before end just after the next one has begun.
        assert_eq!(most, Some(7));
        for event in &events {
            let mut keys: Vec<_> = event.held.iter().map(|note| note.hertz).collect();
            keys.sort_by(f64::total_cmp);
            keys.dedup();
            assert_eq!(keys.len(), event.held.len());
        }
        falls_silent(&mut engine);
    }

    /// The listener's own value of the pedal stays what it is, and nobody else gets the melody's.
    #[test]
    fn the_pedal_of_a_melody_is_no_value_of_the_sound() {
        let mut engine = piano("Broken chords");
        let text = |engine: &Engine| engine.text().expect("a valid sound");
        let before = text(&engine);
        engine.play().expect("a valid melody");
        run(&mut engine, 1_500);
        assert_eq!(text(&engine), before);
        engine
            .set(Part::Instrument, "sustain pedal", "0.7")
            .expect("a valid value");
        let own = engine.sound().values.clone();
        run(&mut engine, 5_000);
        assert_eq!(engine.sound().values, own);
    }

    /// Whatever begins after a jump is the same as without one, and so are the pedal and what moves, into
    /// the next round too.
    #[test]
    fn a_jump_goes_on_as_the_melody_does_there() {
        for (melody, at) in [
            ("Slow line", 5_100),
            ("Bends and pressure", 3_700),
            ("Broken chords", 6_100),
            ("Without and with", 11_100),
            ("Long note", 9_100),
        ] {
            let strikes = |jumps: bool| {
                let mut engine = engine("sub-bass", melody);
                engine.play().expect("a valid melody");
                run(&mut engine, 700);
                if jumps {
                    let seconds = f64::from(at) / 1000.0;
                    engine.seek(seconds).expect("a place within the loop");
                    let (_, place) = engine.place();
                    assert!((place - seconds).abs() < 0.03, "{melody}: {place}");
                }
                // To the end of the next round. What begins before the place does not count.
                let events = run(&mut engine, 40_000).events;
                let start = u64::from(RATE / 1000 * if jumps { 700 } else { at });
                let strikes = events.into_iter().filter(|event| event.is_strike);
                let strikes = strikes.filter(|event| event.sample > start);
                let told =
                    strikes.map(|event| (event.sample, event.held.last().copied(), event.pedal));
                told.take(12).collect::<Vec<_>>()
            };
            let [steady, jumped] = [false, true].map(strikes);
            assert_eq!(steady.len(), jumped.len());
            for (one, other) in steady.iter().zip(&jumped) {
                let [since, other_since] = [one.0 - steady[0].0, other.0 - jumped[0].0];
                assert!(
                    since.abs_diff(other_since) <= 2,
                    "{melody}: {one:?} {other:?}"
                );
                assert_eq!((one.1, one.2), (other.1, other.2), "{melody}");
            }
        }
    }

    /// The strings that ring under the pedal are silent after a jump, and nothing is left of them.
    #[test]
    fn a_jump_leaves_nothing_behind() {
        for engine in [
            &mut piano("Broken chords"),
            &mut engine("warm-pad", "Chords"),
        ] {
            engine.seek(3.0).expect("a place within the loop");
            engine.play().expect("a valid melody");
            assert!((engine.place().1 - 3.0).abs() < 0.03);
            for step in 0..20 {
                engine
                    .seek(f64::from(step * 7 % 10))
                    .expect("a place within the loop");
                run(engine, 10 * (step % 4));
            }
            // Just before the end of the loop, nothing begins any more.
            let (length, _) = engine.place();
            engine.seek(length).expect("the end is the beginning");
            assert!(engine.place().1 < 0.03);
            engine.seek(length - 0.1).expect("a place within the loop");
            run(engine, 60);
            assert!(run(engine, 20).channels[0].iter().all(|x| x.abs() < 1e-3));
            falls_silent(engine);
            assert_eq!(engine.place().1, 0.0);
            for wrong in [-1.0, length + 1.0, f64::NAN, f64::INFINITY] {
                engine.seek(wrong).expect_err("no place in the loop");
            }
        }
    }

    /// With a sound that follows its keys at once, and a file.
    pub(super) fn opened(tracks: &[Vec<After>]) -> Engine {
        let mut engine = engine("sub-bass", "Slow line");
        engine.open(&file(1, 480, tracks)).expect("a valid file");
        assert!(engine.melody().is_none());
        engine
    }

    /// The times of all strikes in milliseconds, and the last note that is held there.
    fn strikes(events: &[Event]) -> Vec<(u64, Heard)> {
        let strikes = events.iter().filter(|event| event.is_strike);
        let told = strikes.map(|event| {
            let note = event.held.last().expect("a note that starts");
            (event.sample / u64::from(RATE / 1000), *note)
        });
        told.collect()
    }

    /// Four quarter notes, each at another tempo, and all bent up by a semitone under the pedal from the
    /// third one on.
    fn four() -> Vec<After> {
        let mut track = Vec::new();
        for (index, bpm) in (0..).zip([60, 120, 240, 120]) {
            if index == 2 {
                track.extend([(0, bend(1, 4096)), (0, control(1, 64, 127))]);
            }
            track.extend([(0, tempo(bpm)), (0, key(1, 60 + index, 100))]);
            track.push((480, key(1, 60 + index, 0)));
        }
        track.push((0, control(1, 121, 0)));
        track
    }

    #[test]
    fn a_file_plays_at_its_own_tempo_and_begins_again() {
        for (speed, times) in [
            (100, [0, 1000, 1500, 1750, 2250, 3250]),
            (200, [0, 500, 750, 875, 1125, 1625]),
            (25, [0, 4000, 6000, 7000, 9000, 13_000]),
        ] {
            let mut engine = opened(&[four()]);
            // A tempo is for melodies.
            engine.set_tempo(40).expect("a valid tempo");
            engine.set_speed(speed).expect("a valid speed");
            assert!((engine.place().0 - 225.0 / f64::from(speed)).abs() < 1e-9);
            engine.play().expect("a valid file");
            let events = run(&mut engine, 14_000).events;
            let all = strikes(&events);
            let heard = all.iter().take(6);
            let heard: Vec<_> = heard.map(|(time, _)| time - all[0].0).collect();
            assert_eq!(heard, times, "{speed}");
            let bends: Vec<_> = all.iter().take(5).map(|(_, note)| note.bend).collect();
            assert_eq!(bends, [0.0, 0.0, 1.0, 1.0, 0.0]);
        }
        let mut engine = opened(&[four()]);
        for wrong in [0, 24, 201] {
            engine.set_speed(wrong).expect_err("too slow or too fast");
        }
        // It changes while it plays, from the present place on, whatever tempo that has.
        engine.play().expect("a valid file");
        run(&mut engine, 1_600);
        engine.set_speed(50).expect("a valid speed");
        let heard = strikes(&run(&mut engine, 600).events);
        assert!((1900..=1906).contains(&heard[0].0), "{heard:?}");
    }

    /// A jump finds the tempo, the pedal and the bend that the file has at that place.
    #[test]
    fn a_jump_in_a_file_finds_what_holds_there() {
        let mut engine = opened(&[four()]);
        engine.play().expect("a valid file");
        run(&mut engine, 300);
        engine.seek(1.7).expect("a place in the file");
        let events = run(&mut engine, 700).events;
        assert_eq!(events[0].pedal, 1.0);
        let heard = strikes(&events);
        // Of the third note nothing is heard, and the last one comes after what is left of it.
        let first = heard[0];
        assert!((345..355).contains(&first.0), "{first:?}");
        assert_eq!(first.1.bend, 1.0);
        assert_eq!(heard[1].0 - first.0, 500);
    }

    #[test]
    fn a_kit_plays_the_drums_and_others_the_rest() {
        let beat = [36, 38, 36, 38].map(|drum| [(0, key(10, drum, 90)), (480, key(10, drum, 0))]);
        let mut engine = opened(&[four(), beat.into_iter().flatten().collect()]);
        engine.play().expect("a valid file");
        let hertz = |key| Pitch::new(key).expect("a key").hertz();
        let heard = |engine: &mut Engine| {
            let events = run(engine, 400).events;
            strikes(&events).first().map(|strike| strike.1.hertz)
        };
        assert_eq!(heard(&mut engine), Some(hertz(60.0)));
        run(&mut engine, 300);
        // The file goes on at its place in the kit, which has its own parts of it.
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        assert!((engine.place().1 - 0.7).abs() < 0.03);
        assert_eq!(heard(&mut engine), Some(hertz(38.0)));
        engine.choose_parts(&[]).expect("no part at all");
        assert_eq!(engine.reach().all, 0);
        assert_eq!(heard(&mut engine), None);
        assert!(engine.place().1 > 1.4, "without notes it goes on as well");
        engine.choose_parts(&[0, 1]).expect("both parts");
        assert_eq!(engine.reach().all, 8);
        engine.choose_parts(&[2]).expect_err("no such part");
        // What was chosen for the kit is nothing to the others.
        let synthesizer = &INSTRUMENTS[0];
        engine
            .select(synthesizer, "sub-bass")
            .expect("a preset that is there");
        assert_eq!(engine.reach().all, 4);
        falls_silent(&mut engine);
        engine.choose("Slow line").expect("it is there");
        engine.choose_parts(&[0]).expect_err("there is no file");
        engine.look(b"MThd").expect_err("a damaged file");
        engine.open(b"MThd").expect_err("a damaged file");
        assert!(engine.melody().is_some(), "the melody stays");
    }

    /// What no file should have: all notes at once, under a pedal that never goes up, and values without
    /// end. The queue stays free, the page is told little, and it ends.
    #[test]
    fn a_file_that_wants_too_much_gets_what_there_is() {
        let mut heap = vec![(0, control(1, 64, 127))];
        for count in 0..90_000_u32 {
            let voice = u8::try_from(count % 1000 / 8).expect("a key");
            heap.push((0, key(1, voice, 100)));
        }
        let mut swarm = vec![(0, tempo(60_000_000))];
        for channel in 1..=16 {
            for voice in 0..100 {
                swarm.push((0, key(channel, voice, 1)));
            }
        }
        for count in 0..60_000_u32 {
            let (channel, value) = (count % 16, count % 127);
            let [channel, value] = [channel + 1, value].map(|x| u8::try_from(x).expect("small"));
            swarm.push((40, bend(channel, i16::from(value) * 64)));
            swarm.push((0, vec![0x9f + channel, 100 + value % 20, 1 + value]));
        }
        // Few bytes that ask for much: each bend moves all keys that are held.
        let mut turns: Vec<_> = (0..120).map(|voice| (0, key(1, voice, 100))).collect();
        for count in 0..200 {
            turns.extend([
                (0, key(1, 120 + count % 8, 100)),
                (0, bend(1, count.into())),
            ]);
        }
        turns.push((480, control(1, 123, 0)));
        // A pedal that trembles, at one time and before the first note.
        let foot = |after| (0..5000).map(move |count| (after, control(1, 64, [127, 0][count % 2])));
        let mut strokes = vec![(0, key(1, 60, 100))];
        strokes.extend(foot(0));
        let mut before: Vec<_> = foot(480).collect();
        before.push((0, key(1, 60, 100)));
        for track in [heap, swarm, turns, strokes, before] {
            for name in ["synthesizer", "piano", "drums"] {
                let mut engine = opened(std::slice::from_ref(&track));
                engine
                    .choose_parts(
                        &(0..engine.file().expect("it is open").file.parts.len())
                            .collect::<Vec<_>>(),
                    )
                    .expect("all parts");
                let instrument = instruments::find(name).expect("it is there");
                engine.select(instrument, "").expect("the defaults");
                engine.play().expect("a valid file");
                for piece in 0..60 {
                    // Nothing is refused, or this would be an error.
                    let computed = engine.compute(512).expect("room for all notes");
                    assert_eq!(computed.reports, [""; 0]);
                    let told: usize = computed.events.iter().map(|event| event.held.len()).sum();
                    assert!(told <= 512 * MOST_HELD);
                    if piece % 20 == 10 {
                        engine
                            .seek(f64::from(piece) * 0.01)
                            .expect("a place in the file");
                        engine.select(instrument, "").expect("the defaults");
                    }
                }
                falls_silent(&mut engine);
            }
        }
    }

    /// A tempo on every tick, thousands in each piece of sound, leaves room for the notes.
    #[test]
    fn a_tempo_that_trembles_does_not_stop_the_engine() {
        let mut track = vec![(0, key(1, 60, 100))];
        track.extend((0..50_000).map(|count| (1, tempo([1000, 990][count % 2]))));
        track.push((1, key(1, 60, 0)));
        let mut engine = engine("sub-bass", "Slow line");
        engine
            .open(&file(1, 32_767, &[track]))
            .expect("a valid file");
        engine.play().expect("a valid file");
        assert_eq!(strikes(&run(&mut engine, 50).events).len(), 1);
    }

    /// A file writes a move as steps. Without a way between them, each would be a click in a soft bass.
    #[test]
    fn steps_of_a_file_make_no_clicks() {
        let mut track = vec![(0, key(1, 45, 100))];
        track.extend((0..40).map(|count| (48, vec![0xd0, [127, 0][count % 2]])));
        track.push((48, key(1, 45, 0)));
        let mut engine = opened(&[track]);
        engine.play().expect("a valid file");
        run(&mut engine, 300);
        let mut sound = run(&mut engine, 1_500).channels[0].clone();
        // Differences of differences leave little of the bass, and much of a click.
        for _ in 0..4 {
            sound = sound.windows(2).map(|pair| pair[1] - pair[0]).collect();
        }
        let clicks = decibels(&sound);
        assert!(clicks < -67.0, "{clicks} dB");
    }

    /// The strongest sample of a channel, in decibels.
    fn decibels(sound: &[f32]) -> f64 {
        20.0 * f64::from(peak(sound)).max(1e-9).log10()
    }

    /// Notes under a pedal that goes up, and down again at the same time or a moment later. They end as if
    /// it had stayed up, in an instrument without a pedal and in one with dampers.
    #[test]
    fn a_change_of_pedal_that_takes_no_time_is_heard() {
        let track = |change: Option<u32>| {
            let mut track = vec![(0, control(1, 64, 127))];
            track.extend([38, 50, 57].map(|low| (0, key(1, low, 100))));
            track.extend([(240, key(1, 38, 0)), (0, key(1, 50, 0)), (0, key(1, 57, 0))]);
            track.push((720, control(1, 64, if change.is_some() { 0 } else { 127 })));
            track.push((change.unwrap_or(0), control(1, 64, 127)));
            track.push((950, key(1, 100, 1)));
            track.push((10, key(1, 100, 0)));
            vec![track]
        };
        for (name, preset) in [("piano", ""), ("synthesizer", "sub-bass")] {
            let level = |change| {
                let mut engine = opened(&track(change));
                let instrument = instruments::find(name).expect("it is there");
                engine.select(instrument, preset).expect("a valid sound");
                engine.play().expect("a valid file");
                run(&mut engine, 1_500);
                decibels(&run(&mut engine, 300).channels[0])
            };
            // The last one is down again only after what is measured.
            let [held, up] = [None, Some(1920)].map(level);
            assert!(held > up + 30.0, "{name}: {held} {up}");
            // 58 ticks are 60 ms, and 96 are 100 ms.
            for ticks in [0, 10, 58, 96] {
                let changed = level(Some(ticks));
                assert!(
                    (changed - up).abs() < 0.1,
                    "{name}, {ticks}: {changed} {up}"
                );
            }
        }
    }

    /// More strokes at one time than a piece of sound takes, and the strings still have the last one.
    #[test]
    fn a_pedal_that_trembles_ends_where_the_file_has_it() {
        let [up, down] = [5000, 5001].map(|strokes: u32| {
            let mut track = vec![(0, key(1, 45, 100))];
            for count in 0..strokes {
                let after = if count == 0 { 240 } else { 0 };
                track.push((after, control(1, 64, if count % 2 == 0 { 127 } else { 0 })));
            }
            track.extend([(480, key(1, 45, 0)), (1920, key(1, 100, 1))]);
            track.push((10, key(1, 100, 0)));
            let mut engine = opened(&[track]);
            let piano = instruments::find("piano").expect("it is there");
            engine.select(piano, "").expect("the defaults");
            engine.play().expect("a valid file");
            run(&mut engine, 1_800);
            decibels(&run(&mut engine, 300).channels[0])
        });
        assert!(down > up + 40.0, "{down} {up}");
    }

    /// Whatever played before, a file or a melody begins as if nothing had: the pedal was up, nothing
    /// rings on, and no note is bent.
    #[test]
    fn what_begins_has_nothing_of_what_played_before() {
        let long = || {
            let mut track = vec![(0, control(1, 64, 127)), (0, bend(1, 8191))];
            track.extend([(0, control(1, 74, 127)), (0, vec![0xd0, 127])]);
            track.extend([33, 45, 57, 69].map(|low| (0, key(1, low, 127))));
            track.push((1920, key(1, 33, 0)));
            file(1, 480, &[track])
        };
        // The first note comes late in the bar, so what is heard before it is from before.
        let late = file(
            1,
            480,
            &[vec![
                (0, control(1, 64, 127)),
                (960, key(1, 60, 100)),
                (960, key(1, 60, 0)),
            ]],
        );
        let ways: [fn(&mut Engine, &[u8]); 4] = [
            |engine, late| engine.open(late).expect("a valid file"),
            |engine, late| {
                engine.stop().expect("it plays");
                run(engine, 50);
                engine.open(late).expect("a valid file");
                engine.play().expect("a valid file");
            },
            |engine, late| {
                engine.choose("Broken chords").expect("it is there");
                run(engine, 900);
                engine.open(late).expect("a valid file");
            },
            |engine, late| {
                engine.open(late).expect("a valid file");
                engine.choose_parts(&[0]).expect("its only part");
            },
        ];
        for (name, preset) in [("piano", ""), ("synthesizer", "warm-pad")] {
            let instrument = instruments::find(name).expect("it is there");
            for (place, way) in ways.iter().enumerate() {
                let mut engine = opened(&[four()]);
                engine.select(instrument, preset).expect("a valid sound");
                engine.open(&long()).expect("a valid file");
                engine.play().expect("a valid file");
                run(&mut engine, 1_000);
                way(&mut engine, &late);
                run(&mut engine, 60);
                let before = run(&mut engine, 800);
                let loudest = decibels(&before.channels[0]);
                assert!(loudest < -70.0, "{name}, {place}: {loudest} dB");
                let heard = strikes(&run(&mut engine, 300).events);
                let Heard {
                    bend,
                    pressure,
                    timbre,
                    ..
                } = heard[0].1;
                assert_eq!((bend, pressure, timbre), (0.0, 0.0, 0.5));
            }
        }
    }

    /// The pedal goes up at the end of a round, also when the next one begins with it down, and all that
    /// moves is where the file has it at its beginning.
    #[test]
    fn the_next_round_begins_like_the_first() {
        let mut track = vec![(0, control(1, 64, 127)), (0, key(1, 60, 100))];
        track.extend([(100, key(1, 60, 0)), (400, bend(1, 8191))]);
        track.extend([(0, control(1, 74, 127)), (0, vec![0xd0, 127])]);
        track.extend([(0, key(1, 64, 100)), (1000, key(1, 64, 0))]);
        let mut engine = opened(&[track]);
        engine.play().expect("a valid file");
        run(&mut engine, 1_900);
        let events = run(&mut engine, 900).events;
        let next = events.iter().position(|event| event.is_strike);
        let next = &events[next.expect("the next round")..];
        // Between the two it was up, or the last note of the round before would still be held.
        assert_eq!((next[0].pedal, next[0].held.len()), (1.0, 1));
        let Heard {
            bend,
            pressure,
            timbre,
            ..
        } = next[0].held[0];
        assert_eq!((bend, pressure, timbre), (0.0, 0.0, 0.5));
        // The pedal holds the note whose key is up.
        let last = next.last().expect("the pedal");
        assert_eq!((last.pedal, last.held.len()), (1.0, 2));
    }

    /// Files with wrong bytes, which can still be read, play without an error.
    #[test]
    fn a_damaged_file_plays() {
        let song = file(1, 96, &[four(), four()]);
        let mut next = numbers(3);
        let mut engine = engine("sub-bass", "Slow line");
        let mut played = 0;
        for _ in 0..400 {
            let mut bytes = song.clone();
            for _ in 0..4 {
                let at = next(bytes.len());
                bytes[at] = u8::try_from(next(256)).expect("a byte");
            }
            if engine.open(&bytes).is_ok() {
                engine.play().expect("a valid file");
                run(&mut engine, 100);
                let (length, _) = engine.place();
                engine.seek(0.9 * length).expect("a place in the file");
                run(&mut engine, 100);
                played += 1;
            }
        }
        assert!(played > 100, "{played}");
        falls_silent(&mut engine);
    }

    /// The higher one counts, so it still holds what sounds after the melody lets go of its own.
    #[test]
    fn the_pedal_of_the_listener_stays_down_without_that_of_the_melody() {
        let level = |own: &str| {
            let mut engine = piano("Broken chords");
            engine
                .set(Part::Instrument, "sustain pedal", own)
                .expect("a valid value");
            engine.play().expect("a valid melody");
            run(&mut engine, 1_500);
            engine.stop().expect("it plays");
            run(&mut engine, 1_000);
            peak(&run(&mut engine, 500).channels[0])
        };
        let [held, damped] = ["0.7", "0"].map(level);
        assert!(held > 20.0 * damped, "{held} {damped}");
    }

    /// A change that comes while the pedal is down.
    #[test]
    fn a_piano_has_the_pedal_where_the_melody_has_it() {
        let level = |engine: &mut Engine| {
            let heard = run(engine, 300);
            let squares = heard.channels[0].iter().map(|x| f64::from(x * x));
            squares.sum::<f64>().sqrt()
        };
        // To a melody without a pedal.
        let mut changed = piano("Broken chords");
        let mut steady = piano("Fast notes");
        changed.play().expect("a valid melody");
        run(&mut changed, 1_500);
        changed.choose("Fast notes").expect("it is there");
        steady.play().expect("a valid melody");
        let [other, usual] = [&mut changed, &mut steady].map(|engine| {
            run(engine, 2_000);
            level(engine)
        });
        assert!((other / usual - 1.0).abs() < 0.1, "{other} {usual}");
        // From an instrument that has none, just before a chord whose keys go up at once.
        let mut changed = engine("", "High bells");
        let mut steady = piano("High bells");
        for engine in [&mut changed, &mut steady] {
            engine.play().expect("a valid melody");
            run(engine, 1_600);
        }
        let piano = steady.instrument();
        changed.select(piano, "").expect("the defaults");
        let [other, usual] = [&mut changed, &mut steady].map(|engine| {
            run(engine, 1_600);
            level(engine)
        });
        assert!(other > 0.3 * usual, "{other} {usual}");
    }

    /// A choice strikes the notes again that keys hold, and not a bar of others all at once.
    #[test]
    fn notes_that_only_the_pedal_holds_are_not_struck_again() {
        let mut engine = engine("", "High bells");
        engine.play().expect("a valid melody");
        let last = run(&mut engine, 3_000).events;
        let last = last.last().expect("it plays");
        assert!(last.held.len() > 3);
        engine
            .set(Part::Instrument, "wave 1", "pulse")
            .expect("a valid value");
        let after = run(&mut engine, 100).events;
        assert!(after.iter().all(|event| !event.is_strike), "{after:?}");
    }

    /// Pieces of 512 samples are long at a low rate, and the pedal can arrive between two of them.
    #[test]
    fn the_page_hears_where_the_pedal_arrives() {
        for rate in [16_000, RATE] {
            let mut engine = Engine::new(SampleRate::new(rate).expect("a valid rate"));
            let engine = engine.as_mut().expect("a graph that fits");
            engine.choose("Broken chords").expect("it is there");
            engine.play().expect("a valid melody");
            let mut told = 0.0;
            for _ in 0..30 * rate / 512 {
                let start = engine.now();
                let events = engine.compute(512).expect("a valid melody").events;
                told = events.last().map_or(told, |event| event.pedal);
                let pedal = engine.playing.as_ref().expect("it plays").pedal;
                if pedal.end <= start {
                    assert!((told - pedal.to).abs() < 1e-9, "{rate}: {told}, {pedal:?}");
                }
            }
        }
    }

    pub(super) fn select(engine: &mut Engine, instrument: &str, preset: &str) {
        let instrument = instruments::find(instrument).expect("it is there");
        engine.select(instrument, preset).expect("a valid preset");
    }

    #[test]
    fn what_takes_no_notes_sounds_from_play_to_stop() {
        let [mut engine, mut goes_on] = [(), ()].map(|()| {
            let mut engine = engine("", "Chords");
            select(&mut engine, "noise", "storm");
            engine
        });
        for engine in [&mut engine, &mut goes_on] {
            assert_eq!(run(engine, 1_000).channels[0], vec![0.0; 48_000]);
        }
        for _ in 0..2 {
            for engine in [&mut engine, &mut goes_on] {
                engine.play().expect("it sounds");
                run(engine, 3_000);
            }
            let [steady, _] = [&mut engine, &mut goes_on].map(|one| run(one, 1_000));
            assert!(steady.events.iter().all(|event| event.held.is_empty()));
            assert_eq!(steady.place, None);
            engine.stop().expect("it plays");
            // Both get the same noise, so what is left of it is the gain of the fade.
            let [end, whole] = [&mut engine, &mut goes_on].map(|one| run(one, 200));
            let pairs = end.channels[0].chunks(96).zip(whole.channels[0].chunks(96));
            let gains: Vec<f32> = pairs
                .map(|(end, whole)| {
                    let both = end.iter().zip(whole).map(|(end, whole)| end * whole);
                    both.sum::<f32>() / whole.iter().map(|one| one * one).sum::<f32>()
                })
                .collect();
            assert!(gains[0] > 0.95 && gains[99] < 0.1, "{gains:?}");
            for pair in gains.windows(2) {
                let falls = pair[0] - pair[1];
                assert!((-0.02..0.05).contains(&falls), "{gains:?}");
            }
            // The last control step is still on its way out.
            let [end, _] = [&mut engine, &mut goes_on].map(|one| run(one, 1_000));
            assert!(end.channels[0][480..].iter().all(|sample| *sample == 0.0));
            assert!(end.is_silent);
        }
    }

    /// Whatever somebody changes in the meantime is heard once it plays.
    #[test]
    fn what_takes_no_notes_is_silent_until_it_plays() {
        let mut engine = engine("sub-bass", "Slow line");
        select(&mut engine, "noise", "");
        let hiss = "Tonemill settings 1\ninstrument = noise\nhigh cut = 9000 hertz";
        let changes: [fn(&mut Engine); 7] = [
            |engine| {
                assert_eq!(
                    engine.set(Part::Instrument, "level", "6").expect("a level"),
                    [""; 0]
                );
            },
            |engine| {
                assert_eq!(
                    engine.reset(Part::Instrument, "level").expect("a level"),
                    [""; 0]
                );
            },
            |engine| {
                assert_eq!(
                    engine
                        .set(Part::Instrument, "colour", "0")
                        .expect("a colour"),
                    [""; 0]
                );
            },
            |engine| select(engine, "noise", "far-wind"),
            |engine| engine.set_tempo(200).expect("a tempo"),
            |engine| engine.seek(0.0).expect("where it is"),
            |engine| engine.stop().expect("once more"),
        ];
        for change in changes {
            change(&mut engine);
            assert_eq!(run(&mut engine, 100).channels[0], vec![0.0; 4_800]);
        }
        assert_eq!(engine.load(hiss).expect("a text"), [""; 0]);
        assert_eq!(run(&mut engine, 100).channels[0], vec![0.0; 4_800]);
        // A value that is out of its range is refused all the same.
        engine
            .set(Part::Instrument, "level", "40")
            .expect_err("too loud");
        engine
            .set(Part::Instrument, "level", "-20")
            .expect("a level");
        engine.play().expect("it sounds");
        let soft = decibels(&run(&mut engine, 2_000).channels[0]);
        engine.set(Part::Instrument, "level", "0").expect("a level");
        run(&mut engine, 100);
        let loud = decibels(&run(&mut engine, 2_000).channels[0]);
        assert!((loud - soft - 20.0).abs() < 1.0, "{soft} dB, {loud} dB");
    }

    /// Or somebody presses Play and hears nothing for some seconds.
    #[test]
    fn no_preset_without_notes_begins_in_a_lull() {
        for instrument in INSTRUMENTS.iter().filter(|one| !one.takes_notes()) {
            for preset in types().presets(instrument.name).expect("it is there") {
                let mut engine = engine("", "Chords");
                select(&mut engine, instrument.name, &preset.id);
                engine.play().expect("it sounds");
                let heard = run(&mut engine, 60_000);
                let mean = |sound: &[f32]| {
                    let squares: f64 = sound.iter().map(|&one| f64::from(one).powi(2)).sum();
                    let count = u32::try_from(sound.len()).expect("a minute at most");
                    10.0 * (squares / f64::from(count)).log10()
                };
                let sound = &heard.channels[0];
                let below = mean(sound) - mean(&sound[..96_000]);
                assert!(below < 8.0, "{}: {below} dB", preset.id);
            }
        }
    }

    /// This one has no gusts. Those of others begin again with the preset, louder or softer than before.
    #[test]
    fn another_preset_without_notes_comes_in_without_a_gap() {
        let mut engine = engine("sub-bass", "Slow line");
        select(&mut engine, "noise", "far-wind");
        engine.play().expect("it sounds");
        let steady = run(&mut engine, 1_000);
        let limit = 1.5 * steepest(&steady.channels[0]);
        select(&mut engine, "noise", "far-wind");
        let around = run(&mut engine, 100);
        assert!(steepest(&around.channels[0]) < limit);
        let whole = decibels(&steady.channels[0]);
        for part in around.channels[0].chunks(960) {
            let away = decibels(part) - whole;
            assert!(away.abs() < 12.0, "{away} dB");
        }
    }

    /// It stays chosen, for the instruments that take notes.
    #[test]
    fn a_file_waits_while_something_without_notes_plays() {
        let mut engine = opened(&[four()]);
        engine.play().expect("a valid file");
        run(&mut engine, 700);
        select(&mut engine, "noise", "");
        let names =
            |engine: &Engine| (engine.melody().map(|one| one.name), engine.file().is_some());
        assert_eq!(names(&engine), (Some("Without notes"), true));
        assert_eq!(engine.place(), (0.0, 0.0));
        let noise = run(&mut engine, 1_000);
        assert!(noise.events.iter().all(|event| event.held.is_empty()));
        select(&mut engine, "synthesizer", "sub-bass");
        assert_eq!(names(&engine), (None, true));
        // It goes on where it was, 0.7 s after its start. The second note comes after 1 s, so 0.3 s later.
        let (_, place) = engine.place();
        assert!((0.69..0.75).contains(&place), "{place}");
        let back = strikes(&run(&mut engine, 500).events);
        assert!(matches!(back[..], [(1_990..2_010, _)]), "{back:?}");
        // The same without playing.
        engine.stop().expect("it plays");
        engine.seek(1.5).expect("a place in it");
        for (instrument, preset) in [("noise", "storm"), ("synthesizer", "sub-bass")] {
            select(&mut engine, instrument, preset);
        }
        assert!((engine.place().1 - 1.5).abs() < 0.01);

        // One that is opened meanwhile does not disturb what sounds.
        select(&mut engine, "noise", "far-wind");
        let since = engine.since;
        engine.open(&file(1, 480, &[four()])).expect("a valid file");
        engine.choose_parts(&[]).expect("none of them");
        assert_eq!(engine.since, since, "it began again");
        assert!(!engine.file().expect("it is there").chosen(false)[0]);
    }

    /// Notes that sound end in their old pitch, and only later ones are moved.
    #[test]
    fn a_melody_is_transposed_from_the_next_note_on() {
        let mut steady = engine("sub-bass", "Slow line");
        let mut moved = engine("sub-bass", "Slow line");
        for engine in [&mut steady, &mut moved] {
            engine.play().expect("a valid melody");
            run(engine, 500);
        }
        moved.transpose(12).expect("a valid step");
        let [steady, moved] = [&mut steady, &mut moved].map(|engine| {
            let events = run(engine, 4_000).events.into_iter();
            let held =
                events.map(|event| event.held.iter().map(|note| note.hertz).collect::<Vec<_>>());
            held.collect::<Vec<_>>()
        });
        assert_eq!(steady.len(), moved.len());
        // The first note is held for a while beside the second one.
        let old = steady[0][0];
        assert_eq!(moved[0][0], old);
        assert!(moved[1..].iter().all(|held| !held.contains(&old)));
        for (steady, moved) in steady.iter().zip(&moved) {
            for (one, other) in steady.iter().zip(moved) {
                assert!((other / one - 2.0).abs() < 1e-9 || (*one, *other) == (old, old));
            }
        }
    }

    #[test]
    fn keys_that_do_not_exist_are_left_out_and_counted() {
        let mut engine = engine("sub-bass", "Whole range");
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
        let mut steady = engine("sub-bass", "Bends and pressure");
        let mut changed = engine("warm-pad", "Bends and pressure");
        for engine in [&mut steady, &mut changed] {
            engine.play().expect("a valid melody");
            run(engine, 250);
        }
        changed
            .select(&INSTRUMENTS[0], "sub-bass")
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
            let heard: Vec<_> = events.iter().map(|event| event.held[0].hertz).collect();
            assert!(heard.is_sorted() && heard.len() > 15, "{heard:?}");
            assert!(heard[0] < 415.0 && (heard[heard.len() - 1] - 440.0).abs() < 1e-9);
        }
    }

    /// Whatever somebody sets, or takes from a stranger, it must not hurt.
    #[test]
    fn the_guard_holds_the_loudest_sound_down() {
        let mut engine = engine("broad-saws", "Chords");
        for (key, value) in [
            ("level", "12"),
            ("drive", "24"),
            ("sustain", "1"),
            ("oscillator level 1", "0"),
            ("oscillator level 2", "0"),
        ] {
            engine
                .set(Part::Instrument, key, value)
                .expect("a valid value");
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
        let mut engine = engine("round-bass", "Bass line");
        let origin = engine.origin().values.values.clone();
        engine
            .set(Part::Instrument, "cutoff", "9 hertz")
            .expect_err("too low");
        engine
            .set(Part::Instrument, "wave", "saw")
            .expect_err("which of the two?");
        assert_eq!(engine.sound().values.values, origin);
        engine
            .set(Part::Instrument, "cutoff", "1234")
            .expect("a valid value");
        engine
            .set(Part::Instrument, "wave 2", "saw")
            .expect("a valid value");
        assert_ne!(engine.sound().values.values, origin);
        engine
            .reset(Part::Instrument, "cutoff")
            .expect("it is there");
        engine
            .reset(Part::Instrument, "wave 2")
            .expect("it is there");
        assert_eq!(engine.sound().values.values, origin);

        // The last drums have values that a smaller kit has no place for.
        let drums = instruments::find("drums").expect("it is there");
        engine.select(drums, "").expect("the defaults");
        engine
            .set(Part::Instrument, "tuning 47", "3")
            .expect("a valid value");
        assert_eq!(engine.sound().values.values.iter().count(), 1);
        let lost = engine
            .set(Part::Instrument, "places", "40")
            .expect("a valid value");
        assert_eq!(lost, ["tuning 47"]);
        run(&mut engine, 100);
    }
}

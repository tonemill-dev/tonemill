//! An instrument that is struck or plucked: bells, mallets, strings, a simple piano.

use tonemill_core::chance::Chance;
use tonemill_core::data::{Content, Data, DataId};
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{ControlStep, Layout, Note, NoteEvent, Sample, SampleRate, math};

mod materials;
mod modes;

use self::modes::{Mode, Modes};
use crate::choices::names;
pub use crate::common::{NOTES, OUT};
use crate::common::{level, ratio, semitones};
use crate::strike::{
    Strike, Strikes, USUAL, audible, heard, phase, pressed, seconds, strength, tilted,
};
use crate::tools::{
    Blow, Burst, Memory, Partial, Partials, Playing, Strokes, Tone, VoiceAction, Voices, number,
    whole,
};

/// The name of the type.
pub const NAME: &str = "struck";
/// The setting for how many notes ring at once, from 1 to 64. It begins at 24.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for up to 80 partials of the application, made with [`OwnPartial::data`]. With them,
/// [`MATERIAL`] begins at [`Material::Own`].
pub const PARTIALS: Key<DataId> = Key::new("partials");
/// The parameter for what is struck, for the notes that start from then on.
pub const MATERIAL: Key<Material> = Key::new("material");
/// The parameter for how hard the mallet is, from something like felt at 0 to metal at 1. It begins at
/// 0.5, as is usual for the material.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
/// The parameter for the place that is struck, from 0 at the edge to 1 in the middle. It begins at
/// 0.5, as is usual for the material.
pub const PLACE: Key<Ratio> = Key::new("place");
/// The parameter for the noise of the strike, from silence to 12 dB. It begins at 0, as is usual for
/// the material.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for how long notes ring, from 0.1 to 4 times as long as is natural. It begins at 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for how firmly a note is damped when it ends, from 0 to 1. It begins at 0.5, as is
/// usual for the material.
pub const DAMPING: Key<Ratio> = Key::new("damping");
/// The parameter for the tuning, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how much wider an octave is than is usual for the material, from -0.5 to 0.5
/// semitones, counted from the A at 440 Hz. It begins at 0.
pub const STRETCH: Key<Semitones> = Key::new("stretch");
/// The parameter for how much velocity changes level and brightness, from 0 to 1. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much pressure damps a note, from 0 to 1. It begins at 1.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre changes the brightness, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");
/// The parameter for how far notes and their partials spread between left and right, from 0 to 1. It
/// begins at 0.5.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// A partial of an application, for [`PARTIALS`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnPartial {
    /// Its pitch as a multiple of that of the note, above 0.
    pub ratio: f64,
    /// Its level as a gain, from 0 to 1,000,000. Only how it compares to the others matters.
    pub level: f64,
    /// The seconds in which it falls by 60 dB, above 0.
    pub seconds: f64,
}

impl OwnPartial {
    /// The data for a list of them: the three numbers of each, in the order of the fields.
    #[must_use]
    pub fn data(partials: &[Self]) -> Data {
        let numbers = partials
            .iter()
            .flat_map(|partial| [partial.ratio, partial.level, partial.seconds]);
        Data::Numbers(numbers.collect())
    }
}

/// The most partials of a note.
const MOST: usize = 80;
/// The seconds for which a note without a damper rings after its end.
const UNDAMPED: f64 = 20.0;
/// The mean level of a note at full velocity. It moves the whole instrument, so that chords have room
/// below full scale.
const LOUD: f64 = 0.08;

/// What is struck, with the mallet, hammer or pick that is usual for it.
///
/// The pitches of partials are those of real instruments, and so is how they change from low notes to
/// high ones. How long they ring follows what is known of the losses in each material.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Material {
    /// A bar of aluminium above a tube, with overtones two octaves and more than three octaves up.
    #[default]
    Vibraphone,
    /// A bar of rosewood above a tube, tuned as that of a vibraphone. High notes are short.
    Marimba,
    /// A bar of steel, whose overtones are not tuned, struck with something hard.
    Glockenspiel,
    /// A tube that hangs, with a tone that the ear finds an octave below the strongest partials.
    TubularBell,
    /// A bell of a tower, tuned with a minor third above its tone and a hum an octave below.
    ChurchBell,
    /// A bell that fits a hand. Each of its partials is a pair that beats slowly.
    SmallBell,
    /// A steel string, plucked and damped with a finger.
    PluckedString,
    /// Strings struck by a hammer of felt, which fall fast at first and then slowly.
    Piano,
    /// The partials of the setting. Without them it is silent.
    Own,
}

names! {
    Material {
        Vibraphone: "vibraphone",
        Marimba: "marimba",
        Glockenspiel: "glockenspiel",
        TubularBell: "tubular bell",
        ChurchBell: "church bell",
        SmallBell: "small bell",
        PluckedString: "plucked string",
        Piano: "piano",
        Own: "own",
    }
}

/// Bells, mallets, plucked strings and a simple piano, made of partials that decay.
///
/// Every note is struck anew and rings until it has decayed, also while it is held. When it ends, it
/// is damped. When there are too many notes, the quietest of those that have ended gives way.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Struck;

/// The settings of a [`Struck`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
    partials: Option<DataId>,
}

impl NodeType for Struck {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays bells, mallets, plucked strings and a simple piano."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let voices = Description::whole(
            VOICES,
            "How many notes ring at once before the quietest one that has ended makes room.",
            1..=64,
            24,
        )?;
        let partials = Description::data(
            PARTIALS,
            "Tones of your own, for a bell or a string that is not among the materials.",
            Content::Numbers {
                meaning:
                    "for each partial its pitch as a multiple of the note, its level as a gain, \
                          and the seconds in which it falls by 60 dB"
                        .to_owned(),
            },
        );
        Ok(Descriptions::settings([voices, partials])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let partials = settings.by_name(PARTIALS.name(), 0);
        Ok(Settings {
            voices: settings.get(VOICES)?,
            partials: partials.map(|_| settings.get(PARTIALS)).transpose()?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_audio_output(
                OUT,
                "The sound of all notes, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters(settings)?)?))
    }
}

/// The descriptions of all parameters.
fn parameters(settings: &Settings) -> Result<[Description; 13], NodeError> {
    let material = if settings.partials.is_some() {
        Material::Own
    } else {
        Material::default()
    };
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok([
        Description::choice(
            MATERIAL,
            "What is struck, for the notes that start from now on.",
            material,
        )?,
        share(
            HARDNESS,
            "How hard the strike is, from dull felt to metal that clicks, where half is usual for the material.",
            0.5,
        )?,
        share(
            PLACE,
            "Less strikes nearer to the edge, which sounds thinner, and more nearer to the middle, \
             which sounds rounder or hollow.",
            0.5,
        )?,
        level(
            NOISE,
            "How loud the knock of the strike is, where 0 is usual for the material.",
            12.0,
            0.0,
        )?,
        Description::number(
            DECAY,
            "How long notes ring, as a multiple of what is natural for the material.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?,
        share(
            DAMPING,
            "More stops a note sooner after its end, none lets it ring on, and half is usual for \
             the material.",
            0.5,
        )?,
        semitones(
            TUNING,
            "Moves all notes up or down.",
            [-24.0, 24.0],
            0.01,
            0.0,
        )?,
        semitones(
            STRETCH,
            "How much wider each octave is than usual, which is pure for all materials except a piano.",
            [-0.5, 0.5],
            0.01,
            0.0,
        )?,
        share(
            VELOCITY,
            "More makes soft notes quieter and darker than hard ones, and at 0 all are the same.",
            1.0,
        )?,
        share(
            PRESSURE,
            "How firmly pressing a key down further damps its note, as a hand on the bar does.",
            1.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes it brighter or darker while it rings.",
            1.0,
        )?,
        share(
            WIDTH,
            "How wide each note is, and how far low notes lie to the left and high ones to the right, where 0 is mono.",
            0.5,
        )?,
        level(LEVEL, "How loud the instrument is.", 12.0, 0.0)?,
    ])
}

impl<S: Sample> MakeNode<S> for Struck {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let own = match settings.partials {
            Some(id) => own(&*start.data(id)?)?,
            None => Box::default(),
        };
        let voices = Voices::new(settings.voices as usize, rate, step);
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                material: start.place(MATERIAL)?,
                hardness: start.place(HARDNESS)?,
                place: start.place(PLACE)?,
                noise: start.place(NOISE)?,
                decay: start.place(DECAY)?,
                damping: start.place(DAMPING)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                width: start.place(WIDTH)?,
                level: start.place(LEVEL)?,
            },
            sounds: Strikes::new(&voices, rate, step, || Sound::new(rate, step)),
            own,
            step,
            now: Now::default(),
            voices,
        })
    }
}

/// The partials of an application.
fn own(data: &Data) -> Result<Box<[Mode]>, NodeError> {
    let refused = |reason: String| NodeError::refused(PARTIALS, reason);
    let Data::Numbers(numbers) = data else {
        return Err(refused("they are no list of numbers".to_owned()));
    };
    if numbers.len() % 3 != 0 {
        let count = numbers.len();
        return Err(refused(format!("{count} numbers are not three for each")));
    }
    if numbers.len() > 3 * MOST {
        let count = numbers.len() / 3;
        return Err(refused(format!("{count} are more than {MOST}")));
    }
    let modes = numbers.chunks_exact(3).enumerate().map(|(index, three)| {
        let [ratio, level, seconds] = [three[0], three[1], three[2]];
        let is_right = [ratio, seconds]
            .iter()
            .all(|one| *one > 0.0 && one.is_finite());
        if !is_right || !(0.0..=1e6).contains(&level) {
            return Err(refused(format!(
                "partial {index} has {ratio}, {level} and {seconds}, which has to be a pitch above \
                 0, a level from 0 to 1,000,000 and a time above 0"
            )));
        }
        Ok(Mode {
            ratio,
            octaves: math::log2(ratio),
            level,
            seconds,
            partial: index,
        })
    });
    modes.collect()
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    material: Place<Material>,
    hardness: Place<Ratio>,
    place: Place<Ratio>,
    noise: Place<Decibels>,
    decay: Place<Plain>,
    damping: Place<Ratio>,
    tuning: Place<Semitones>,
    stretch: Place<Semitones>,
    velocity: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
    width: Place<Ratio>,
    level: Place<Decibels>,
}

/// The values of the parameters at the end of a control step.
#[derive(Debug, Default, Clone, Copy)]
struct Now {
    material: Material,
    hardness: f64,
    place: f64,
    noise: f64,
    decay: f64,
    damping: f64,
    tuning: f64,
    stretch: f64,
    velocity: f64,
    pressure: f64,
    timbre: f64,
}

impl Places {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>) -> Now {
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        Now {
            material: controls.parameter(self.material).now,
            hardness: share(self.hardness),
            place: share(self.place),
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            decay: controls.parameter(self.decay).now.0,
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
            pressure: share(self.pressure),
            timbre: share(self.timbre),
        }
    }
}

/// What moves all partials of a note.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Motion {
    hertz: f64,
    /// How long it rings, as a multiple of what is natural.
    decay: f64,
    /// The part of 60 dB that a hand or a damper takes away in a second.
    damped: f64,
    /// By how many octaves of level each octave of pitch is raised.
    tilt: f64,
    gain: f64,
}

impl Motion {
    fn tone(&self, mode: &Mode) -> Tone {
        /// Soft dampers take away the highs first, and at this pitch in hertz twice as fast as the lows. A
        /// lower number makes them softer.
        const FELT: f64 = 4_000.0;

        let hertz = mode.ratio * self.hertz;
        let damped = self.damped * (1.0 + hertz / FELT);
        Tone::new(hertz, seconds(mode.seconds * self.decay, damped))
            .with_gain(self.gain * tilted(mode.octaves, self.tilt) * audible(hertz))
    }
}

/// The start of a strike whose partials begin in step. Whatever strikes pushes for a moment, and the sound
/// is there in full when it has let go.
#[derive(Debug, Default, Clone, Copy)]
struct Push {
    samples: usize,
    passed: usize,
}

impl Push {
    fn new(seconds: f64, rate: SampleRate) -> Self {
        Self {
            samples: whole((seconds * f64::from(rate.hz())).round()),
            passed: 0,
        }
    }

    /// Lets the next samples of a sound begin softly.
    fn process<S: Sample>(self, sound: &mut [S]) {
        let left = self.samples.saturating_sub(self.passed);
        for (sample, place) in sound.iter_mut().take(left).zip(self.passed + 1..) {
            let part = number(place) / number(self.samples + 1);
            *sample *= S::from_f64(part * part * (3.0 - 2.0 * part));
        }
    }
}

/// The sound of one note.
#[derive(Debug)]
struct Sound<S> {
    rate: SampleRate,
    modes: Modes,
    /// Every other partial, so that they can spread between left and right.
    halves: [Partials<S>; 2],
    /// Where these are, from -1 at the left to 1 at the right.
    sides: [f64; 2],
    burst: Burst,
    push: Push,
    /// The note as it was when the partials last followed it, and whether more than that has changed.
    note: Option<Note>,
    is_stale: bool,
    motion: Motion,
    /// Its pitch at the strike in hertz.
    struck: f64,
    /// Semitones by which the stretch of the tuning moves the note.
    stretched: f64,
    /// How long it rings after its end if damping is as usual, and whether it has ended.
    release: f64,
    is_released: bool,
}

impl<S: Sample> Sound<S> {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            rate,
            modes: Modes::new(),
            halves: [(); 2].map(|()| Partials::new(MOST / 2, rate, step)),
            sides: [0.0; 2],
            burst: Burst::new(rate, step),
            push: Push::default(),
            note: None,
            is_stale: false,
            motion: Motion::default(),
            struck: 0.0,
            stretched: 0.0,
            release: 0.0,
            is_released: false,
        }
    }

    /// Starts a note at a sample.
    fn strike(&mut self, note: &Note, own: &[Mode], now: &Now, chance: Chance, sample: u64) {
        /// How many octaves of highs lie between the softest strike and the hardest one, which leaves
        /// sooner. More makes soft strikes darker and hard ones brighter.
        const HARDER: f64 = 3.0;

        let recipe = now.material.recipe();
        let key = note.pitch(sample).semitones();
        self.stretched = (recipe.stretch + now.stretch) * (key - 69.0) / 12.0;
        self.is_released = false;
        let hertz = self.hertz(note, now, sample);
        // Far below and above what can be heard, a note is made like the last one that can.
        self.struck = math::clamp(hertz, 16.0, 16_000.0);
        let motion = self.motion_of(note, now, sample);
        let hertz = self.struck;
        self.release = if hertz < recipe.undamped_from {
            recipe.release.at(hertz)
        } else {
            UNDAMPED
        };

        let materials::Places {
            edge,
            usual,
            middle,
        } = recipe.places;
        let place = if now.place < 0.5 {
            edge + (usual - edge) * 2.0 * now.place
        } else {
            usual + (middle - usual) * (2.0 * now.place - 1.0)
        };
        self.modes.set(recipe, own, hertz, place);

        let velocity = note.velocity().get();
        let [felt, metal] = recipe.mallet.reach;
        let mallet = 2.0 * now.hardness - 1.0;
        let mallet = mallet * if mallet < 0.0 { felt } else { metal };
        let harder = mallet + HARDER * now.velocity * (velocity - USUAL);
        let usual = recipe.mallet.contact.at(hertz);
        let contact = usual * math::exp2(harder);
        let excited = |hertz: f64, contact: f64| {
            1.0 / (1.0 + math::powf(hertz / contact, recipe.mallet.falls))
        };
        // The parts of a partial add up at the strike.
        let (mut power, mut latest) = (0.0, (0, 0.0));
        for mode in self.modes.get_mut() {
            let audible = audible(mode.ratio * motion.hertz);
            let hertz = mode.ratio * hertz;
            if audible == 0.0 {
                // It does not come back, and costs nothing.
                mode.level = 0.0;
                continue;
            }
            mode.level *= excited(hertz, contact);
            if now.material == Material::Own {
                // Its levels already are those of the usual mallet.
                mode.level /= excited(hertz, usual);
            }
            let loud = mode.level * audible * heard(hertz);
            if mode.partial != latest.0 {
                power += latest.1 * latest.1;
                latest = (mode.partial, 0.0);
            }
            latest.1 += loud;
        }
        power += latest.1 * latest.1;
        // Whatever is struck, and wherever, a note is about as loud.
        let level = LOUD * math::db_to_gain(recipe.level) * strength(velocity, now.velocity);
        let gain = if power > 0.0 {
            level * (2.0 / power).sqrt()
        } else {
            0.0
        };
        self.motion = motion;
        self.push = if recipe.knock.clicks {
            Push::new(0.5 / contact, self.rate)
        } else {
            Push::default()
        };
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = self.modes.get().iter().skip(half).step_by(2);
            partials.strike(modes.map(|mode| Partial {
                tone: motion.tone(mode),
                level: gain * mode.level,
                phase: if recipe.knock.clicks {
                    0.0
                } else {
                    phase(mode.partial)
                },
            }));
        }
        let [low, high] = recipe.knock.band;
        let brighter = math::clamp(math::exp2(0.5 * harder), 0.5, 2.0);
        let band = [low, high * brighter];
        let mut knock = level * now.noise * recipe.knock.level.at(hertz);
        if recipe.knock.clicks {
            let middle = (low * high).sqrt();
            knock *= excited(middle, contact) / excited(middle, usual);
        }
        self.burst.strike(
            chance,
            &Blow {
                band,
                rise: 0.000_1,
                fall: recipe.knock.seconds,
                level: knock,
                strokes: Strokes::NONE,
            },
            band,
        );
        self.sides = self.placed(key - recipe.middle, recipe.wide);
        self.is_stale = true;
    }

    /// Where the two halves of a note lie that is so many semitones above the middle of the keys, which are
    /// so `wide`.
    ///
    /// The half that sounds more is closer to the middle, so that a note leans to neither side by them.
    fn placed(&self, semitones: f64, wide: f64) -> [f64; 2] {
        /// How far the half that sounds less lies from the note. More makes each note wider.
        const HALVES: f64 = 0.5;
        /// Notes are seldom held for more seconds than this, so what rings longer counts no more.
        const LONG: f64 = 2.0;

        let place = wide * math::clamp(semitones / 36.0, -1.0, 1.0);
        let mut energies = [0.0; 2];
        for (mode, half) in self.modes.get().iter().zip([0, 1].into_iter().cycle()) {
            energies[half] += mode.level * mode.level * math::min(mode.seconds, LONG);
        }
        let most = math::max(energies[0], energies[1]);
        let [left, right] = energies.map(|energy| if most > 0.0 { energy / most } else { 0.0 });
        [place - HALVES * right, place + HALVES * left]
    }

    /// What moves the partials at a sample.
    fn motion_of(&self, note: &Note, now: &Now, sample: u64) -> Motion {
        let hertz = self.hertz(note, now, sample);
        let pressure = now.pressure * note.pressure(sample).get();
        let released = if self.is_released {
            damped(now.damping, self.release)
        } else {
            0.0
        };
        Motion {
            hertz,
            decay: now.decay,
            damped: released + pressed(pressure),
            tilt: now.timbre * 2.0 * (note.timbre(sample).get() - 0.5),
            // A bend to where the ear hears more makes it no louder.
            gain: math::min(heard(self.struck) / heard(hertz), 1.0),
        }
    }

    fn hertz(&self, note: &Note, now: &Now, sample: u64) -> f64 {
        let pitch = note.pitch(sample).semitones() + now.tuning + self.stretched;
        440.0 * math::semitones_to_ratio(pitch - 69.0)
    }

    /// Lets the partials go where the note and the parameters are at a sample, a control step from
    /// the next one.
    fn follow(&mut self, note: &Note, now: &Now, sample: u64) {
        self.is_stale = false;
        let motion = self.motion_of(note, now, sample);
        self.note = Some(*note);
        if motion == self.motion {
            return;
        }
        self.motion = motion;
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = self.modes.get().iter().skip(half).step_by(2);
            partials.go_to(modes.map(|mode| motion.tone(mode)));
        }
    }

    /// Whether it has to follow a note.
    fn is_behind(&self, note: &Note) -> bool {
        self.is_stale || self.note.as_ref() != Some(note)
    }
}

impl<S: Sample> Strike<S> for Sound<S> {
    /// Adds the next samples to the middle, and to what the sides differ from it by.
    fn add_rest(&mut self, [middle, side]: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        let [part, ..] = memory;
        let halves = self.halves.iter_mut().zip(self.sides);
        for (half, (partials, place)) in halves.enumerate() {
            part.fill(S::ZERO);
            partials.add_to(part);
            self.push.process(part);
            if half == 0 {
                self.burst.add_to(part);
            }
            let place = S::from_f64(place);
            for ((middle, side), sample) in middle.iter_mut().zip(&mut *side).zip(&*part) {
                *middle += *sample;
                *side += *sample * place;
            }
        }
        self.push.passed = self.push.samples.min(self.push.passed + middle.len());
    }

    fn end_step(&mut self) -> bool {
        let [one, other] = &mut self.halves;
        let parts: &mut [&mut dyn Memory] = &mut [one, other, &mut self.burst];
        parts.end_step()
    }

    fn level(&self) -> f64 {
        let [one, other] = self.halves.each_ref().map(Partials::level);
        (one * one + other * other).sqrt()
    }
}

/// How much of 60 dB a damper takes away in a second, if it usually takes `usual` seconds for them.
fn damped(damping: f64, usual: f64) -> f64 {
    /// The same for the firmest one.
    const FIRMEST: f64 = 0.04;

    let twice = 2.0 * damping;
    if twice <= 1.0 {
        twice * twice * twice / usual
    } else {
        math::powf(usual, twice - 2.0) * math::powf(FIRMEST, 1.0 - twice)
    }
}

/// A [`Struck`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    now: Now,
    own: Box<[Mode]>,
    step: ControlStep,
    voices: Voices,
    /// The sounds of all notes, with the middle and the side as channels.
    sounds: Strikes<Sound<S>, S>,
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, chance: Chance, sample: u64, events: &[NoteEvent]) {
        let (now, own) = (&self.now, &self.own);
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    sounds
                        .begin(place)
                        .strike(note, own, now, chance.of_note(note), sample);
                }
                VoiceAction::Release { place, .. } => {
                    let sound = sounds.get(place);
                    sound.is_released = true;
                    sound.is_stale = true;
                }
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.finish(place),
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        let end = sample + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            if sound.is_behind(voice.note()) {
                sound.follow(voice.note(), now, end);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls);
        let end = controls.sample() + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            self.sounds.get(place).follow(voice.note(), &self.now, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(piece.chance(), piece.sample(), piece.notes());
            }
            let ([middle, side], [widths, levels, ..]) =
                self.sounds
                    .compute(&self.voices, piece.frames(), |sound, _, sum, memory| {
                        sound.add_rest(sum, memory);
                    });
            piece.write_line(piece.parameter(self.places.width), widths);
            piece.write_line(piece.parameter(self.places.level), levels);
            for (side, (width, level)) in side.iter_mut().zip(widths.iter().zip(&*levels)) {
                *side *= *width * *level;
            }
            for (middle, level) in middle.iter_mut().zip(&*levels) {
                *middle *= *level;
            }
            let mut output = piece.output(self.output);
            let [left, right] = output.channel_array_mut().expect("it is stereo");
            for ((left, right), (middle, side)) in
                left.iter_mut().zip(right).zip(middle.iter().zip(&*side))
            {
                *left = *middle - *side;
                *right = *middle + *side;
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        self.sounds.end_step(&mut self.voices)
    }
}

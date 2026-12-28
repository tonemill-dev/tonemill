//! A drum kit: a sound for each pitch.

use std::f64::consts::TAU;

use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{
    ControlStep, Layout, Note, NoteAction, NoteEvent, Pitch, Sample, SampleRate, math,
};

mod kit;
mod recipe;

pub use self::kit::Sound;
use self::kit::{PLACE_COUNT, STANDARD_KIT};
use self::recipe::{Mode, NOISES, Recipe, varied};
use crate::basic::pan::Law;
pub use crate::common::{NOTES, OUT};
use crate::common::{key_of, level, line, ratio, semitones};
use crate::strike::{Strike, Strikes, audible, phase, pressed, seconds, tilted};
use crate::tools::{
    Blow, Burst, GivingWay, Memory, Partial, Partials, Playing, TIMES, Tone, Voice, VoiceAction,
    Voices, number, scatter,
};

/// The name of the type.
pub const NAME: &str = "drums";
/// The setting for how many strikes ring at once, from 1 to 64. It begins at 24.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for how many places the kit has, from 1 to 47, each with a sound and a pitch. It
/// begins at 47.
pub const PLACES: Key<u32> = Key::new("places");
/// The setting for the MIDI pitch that plays each place, from 0 to 127. They begin at 35 and go up to
/// 81, as in General MIDI. If several have the same, the first one plays.
pub const PITCH: Key<u32> = Key::new("pitch");
/// The setting for the sound of each place. They begin in the order of General MIDI.
pub const SOUND: Key<Sound> = Key::new("sound");
/// The parameter for the tuning of each place, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how long each place rings, from 0.1 to 4 times as long as its sound does by
/// itself. It begins at 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for the tone of each place, from -1 for dark to 1 for bright. It begins at 0.
pub const TONE: Key<Plain> = Key::new("tone");
/// The parameter for the noise in the sound of each place, from silence to 12 dB. It begins at 0.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for the level of each place, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");
/// The parameter for where each place is, from -1 at the left to 1 at the right. It begins where the
/// sound usually is, as heard by the drummer.
pub const PAN: Key<Plain> = Key::new("pan");
/// The parameter for the choke group of each place, from 1 to 16, or 0 for none. It begins with that
/// of its sound: the hi-hats, whistles, guiros, cuicas and triangles have one each.
pub const CHOKE_GROUP: Key<u32> = Key::new("choke group");
/// The parameter for how much each strike differs by chance, from 0 to 1. It begins at 0.5.
pub const VARIATION: Key<Ratio> = Key::new("variation");
/// The parameter for how much velocity changes level and tone, from 0 to 1. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much pressure chokes a sound, from 0 to 1. It begins at 1.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre moves the tone, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");

/// The most partials of a sound, where each that builds up counts twice.
const MOST: usize = 128;
/// A drum kit with 47 sounds in the order of General MIDI, or any choice of them.
///
/// Each sound is made of partials that decay, as those of a skin or a plate of metal, and of noise. It
/// rings until it has decayed: the end of a note means nothing. A sound of the same choke group ends
/// it, and so does pressure. A pitch without a place in the kit is silent.
///
/// Whatever the kit, an attack begins at the sample of its note, and without variation it is always the
/// same.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Drums;

/// The settings of a [`Drums`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
    places: Box<[Assigned]>,
}

/// What a place of the kit is.
#[derive(Debug, Clone, Copy)]
struct Assigned {
    pitch: u32,
    sound: Sound,
}

impl NodeType for Drums {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays a drum kit, with another sound for each pitch."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let most = u32::try_from(PLACE_COUNT).unwrap_or(u32::MAX);
        let [(first_pitch, first_sound), ..] = STANDARD_KIT;
        Ok(Descriptions::settings([
            Description::whole(
                VOICES,
                "How many strikes ring at once before the quietest one makes room.",
                1..=64,
                24,
            )?,
            Description::whole(
                PLACES,
                "How many sounds the kit has, each with controls of its own.",
                1..=most,
                most,
            )?,
            Description::whole(
                PITCH,
                "The key that plays this sound, by its number in MIDI.",
                0..=127,
                first_pitch,
            )?
            .repeated_with(STANDARD_KIT.map(|(pitch, _)| pitch))?,
            Description::choice(SOUND, "Which drum this is.", first_sound)?
                .repeated_with(STANDARD_KIT.map(|(_, sound)| sound))?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let place = |place| {
            Ok(Assigned {
                pitch: settings.get(PITCH.at(place))?,
                sound: settings.get(SOUND.at(place))?,
            })
        };
        let places = (0..settings.get(PLACES)?).map(place);
        Ok(Settings {
            voices: settings.get(VOICES)?,
            places: places.collect::<Result<_, NodeError>>()?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The strikes, each with the pitch of its drum.")
            .with_audio_output(
                OUT,
                "The sound of the whole kit, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters(settings)?)?))
    }
}

/// The descriptions of all parameters.
fn parameters(settings: &Settings) -> Result<[Description; 11], NodeError> {
    let places = u32::try_from(settings.places.len()).unwrap_or(u32::MAX);
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    let recipes = settings.places.iter().map(|place| place.sound.recipe());
    let pans = recipes.clone().map(|recipe| Plain(recipe.pan));
    let groups = recipes.map(|recipe| recipe.choke_group);
    let ends = Plain(-1.0)..=Plain(1.0);
    Ok([
        semitones(
            TUNING,
            "Tightens the skin or loosens it, which moves this sound up or down.",
            [-24.0, 24.0],
            0.01,
            0.0,
        )?
        .repeated(places),
        Description::number(
            DECAY,
            "How long this sound rings, as a multiple of what is natural for it.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?
        .repeated(places),
        Description::number(
            TONE,
            "Below 0 this sound gets darker, and above 0 brighter.",
            ends.clone(),
            Plain(0.0),
        )?
        .in_steps_of(Plain(0.01))?
        .repeated(places),
        level(
            NOISE,
            "How loud the wires, the beads or the stick of this sound are, against what rings.",
            12.0,
            0.0,
        )?
        .repeated(places),
        level(LEVEL, "How loud this sound is.", 12.0, 0.0)?.repeated(places),
        Description::number(
            PAN,
            "Below 0 this sound moves to the left, and above 0 to the right.",
            ends,
            Plain(0.0),
        )?
        .in_steps_of(Plain(0.01))?
        .repeated_with(pans)?,
        Description::whole(
            CHOKE_GROUP,
            "Sounds with the same number stop each other, as an open and a closed hi-hat do, and 0 is \
             for none.",
            0..=16,
            0,
        )?
        .repeated_with(groups)?,
        share(
            VARIATION,
            "How much each strike differs from the one before, as with a hand that holds the stick.",
            0.5,
        )?,
        share(
            VELOCITY,
            "More makes soft strikes quieter and darker than hard ones, and at 0 all are the same.",
            1.0,
        )?,
        share(
            PRESSURE,
            "How firmly pressing a key down further stops its sound, as a hand on a cymbal does.",
            1.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes its sound brighter or darker.",
            1.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Drums {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let place = |(place, assigned): (u32, &Assigned)| {
            let recipe = assigned.sound.recipe();
            Ok(KitPlace {
                pitch: f64::from(assigned.pitch),
                choke_group: start.place(CHOKE_GROUP.at(place))?,
                key: scatter(u64::from(place)),
                modes: recipe.modes(),
                recipe,
                tuning: start.place(TUNING.at(place))?,
                decay: start.place(DECAY.at(place))?,
                tone: start.place(TONE.at(place))?,
                noise: start.place(NOISE.at(place))?,
                level: start.place(LEVEL.at(place))?,
                pan: start.place(PAN.at(place))?,
            })
        };
        let places = (0..).zip(&settings.places).map(place);
        Ok(Running {
            output: start.place(OUT)?,
            kit: Kit {
                rate,
                step: step.samples(),
                places: places.collect::<Result<_, NodeError>>()?,
                variation: start.place(VARIATION)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
            },
            rings: Strikes::new(&voices, rate, step, || Ring::new(rate, step)),
            voices,
        })
    }
}

/// The kit, with the places of all parameters.
#[derive(Debug)]
struct Kit {
    rate: SampleRate,
    /// Samples in a control step.
    step: usize,
    places: Box<[KitPlace]>,
    variation: Place<Ratio>,
    velocity: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
}

/// A place of the kit.
#[derive(Debug)]
struct KitPlace {
    pitch: f64,
    choke_group: Place<u32>,
    /// Tells its chance from that of the others.
    key: u64,
    recipe: Recipe,
    modes: Box<[Mode]>,
    tuning: Place<Semitones>,
    decay: Place<Plain>,
    tone: Place<Plain>,
    noise: Place<Decibels>,
    level: Place<Decibels>,
    pan: Place<Plain>,
}

impl Kit {
    /// The place that a note plays which starts with a pitch. Between two keys, it is the one that is
    /// closer.
    fn find(&self, pitch: Pitch) -> Option<usize> {
        let mut places = self.places.iter();
        places.position(|place| (place.pitch - pitch.semitones()).abs() <= 0.5)
    }

    fn seconds(&self, samples: usize) -> f64 {
        number(samples) / f64::from(self.rate.hz())
    }
}

/// What the note and the parameters do to a sound.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Touch {
    /// The pitch, as a multiple of that of the recipe.
    ratio: f64,
    /// How long it rings, as a multiple of what is natural.
    decay: f64,
    /// How often 60 dB are taken away in a second beside that.
    damped: f64,
    /// How many times 6 dB are added for each octave.
    tone: f64,
}

impl Touch {
    fn band(&self, [low, high]: [f64; 2]) -> [f64; 2] {
        let within = |hertz: f64| math::clamp(hertz, 20.0, 20_000.0);
        [
            within(low * self.ratio * math::exp2(0.5 * self.tone)),
            within(high * self.ratio * math::exp2(self.tone)),
        ]
    }
}

/// What a sound does by itself at some age.
#[derive(Debug, Clone, Copy)]
struct Moment {
    ratio: f64,
    gain: f64,
}

impl Moment {
    fn new(recipe: &Recipe, drops: f64, age: f64, settled: f64) -> Self {
        let (drop, trill) = (recipe.drop, recipe.trill);
        // Up and down by turns, from its loudest moment on.
        let wave = if trill.depth > 0.0 {
            math::cos(TAU * (age * trill.hertz).fract())
        } else {
            1.0
        };
        let is_settled = age >= settled;
        Self {
            ratio: if is_settled {
                1.0
            } else {
                (1.0 + drops * (drop.ratio - 1.0) * math::exp(-age / drop.seconds))
                    * (1.0 + 0.1 * trill.depth * wave)
            },
            gain: 1.0 - trill.depth * (0.5 - 0.5 * wave),
        }
    }

    /// The tones of a mode and their signs. One that builds up is two that begin as opposites, of
    /// which one is soon over.
    fn tones(&self, mode: &Mode, touch: &Touch) -> impl Iterator<Item = (f64, Tone)> + use<> {
        let hertz = self.ratio * touch.ratio * mode.hertz;
        let gain = self.gain * tilted(mode.octaves, touch.tone) * audible(hertz);
        let tone = |natural: f64| {
            Tone::new(hertz, seconds(natural * touch.decay, touch.damped)).with_gain(gain)
        };
        let opposite = seconds(mode.seconds, 1.0 / (TIMES * mode.rise));
        let count = if mode.rise > 0.0 { 2 } else { 1 };
        [(1.0, tone(mode.seconds)), (-1.0, tone(opposite))]
            .into_iter()
            .take(count)
    }
}

/// The parameters from which a [`Mix`] follows.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct MixValues {
    level: Decibels,
    noise: Decibels,
    pan: Plain,
}

/// How loud a sound and its noise are, and where its two halves are.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Mix {
    level: f64,
    noise: f64,
    /// The gains of the left and of the right side for each half, with the level.
    halves: [[f64; 2]; 2],
}

impl Mix {
    fn new(values: MixValues, width: f64) -> Self {
        let level = math::db_to_gain(values.level.0);
        let halves = [-width, width].map(|aside| {
            let pan = Plain(math::clamp(values.pan.0 + aside, -1.0, 1.0));
            Law::default().gains(pan, true).map(|gain| gain * level)
        });
        Self {
            level,
            noise: math::db_to_gain(values.noise.0),
            halves,
        }
    }
}

/// Adds sound behind a gain for each sample.
fn add<S: Sample>(sum: &mut [S], sound: &[S], gains: &[S]) {
    for ((sum, sample), gain) in sum.iter_mut().zip(sound).zip(gains) {
        *sum += *sample * *gain;
    }
}

/// The sound of one strike.
///
/// It moves by its own clock, in steps from the strike on. So an attack is the same wherever in a
/// control step it begins.
#[derive(Debug)]
struct Ring<S> {
    /// Its place in the kit.
    place: usize,
    /// Every other partial, so that they can spread between left and right.
    halves: [Partials<S>; 2],
    /// Every other one belongs to the other half.
    bursts: [Burst; NOISES],
    /// By how much this strike is higher and brighter, by chance and velocity.
    higher: f64,
    brighter: f64,
    /// How much of the drop of its pitch there is.
    drops: f64,
    step: ControlStep,
    /// The note as it was when the sound last followed it, and whether more than that has changed.
    note: Option<Note>,
    is_stale: bool,
    touch: Touch,
    /// The values from which the mix follows, and that at both ends of the control step.
    values: MixValues,
    mix: [Mix; 2],
    /// Samples since the strike, and the age in seconds from which on it moves no more by itself.
    age: usize,
    settled: f64,
    /// Whether something has choked it, or its time is over.
    is_stopped: bool,
}

impl<S: Sample> Ring<S> {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            place: 0,
            halves: [(); 2].map(|()| Partials::new(MOST / 2, rate, step)),
            bursts: [(); NOISES].map(|()| Burst::new(rate, step)),
            higher: 0.0,
            brighter: 0.0,
            drops: 0.0,
            step,
            note: None,
            is_stale: false,
            touch: Touch::default(),
            values: MixValues::default(),
            mix: [Mix::default(); 2],
            age: 0,
            settled: 0.0,
            is_stopped: false,
        }
    }

    /// Starts at a sample.
    fn strike(&mut self, voice: &Voice, kit: &Kit, controls: &Controls<'_, S>, sample: u64) {
        let note = voice.note();
        let place = &kit.places[self.place];
        let recipe = &place.recipe;
        let Ratio(variation) = controls.parameter(kit.variation).now;
        let Ratio(velocity) = controls.parameter(kit.velocity).now;
        // Without variation, every strike is the same.
        let key = if variation > 0.0 {
            key_of(voice) ^ place.key
        } else {
            place.key
        };
        let varied = |what: u64, most: f64| variation * most * varied(key, what);
        let hard = note.velocity().get();
        self.higher = varied(1, 0.25);
        self.brighter = velocity * 0.9 * (hard - 0.7) + varied(2, 0.15);
        // The stretch of a skin goes with the energy of the strike.
        self.drops = if recipe.drop.follows {
            math::powf(hard, 2.0 * velocity)
        } else {
            1.0
        };
        let level = math::powf(hard, 1.6 * velocity) * math::db_to_gain(varied(3, 1.2));
        let loudness = recipe.gain() * level;
        self.age = 0;
        self.is_stopped = false;
        self.settled = recipe.settled(kit.seconds(kit.step));
        self.is_stale = true;
        self.touch = self.touched(note, kit, controls, sample);

        let moment = Moment::new(recipe, self.drops, 0.0, self.settled);
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = place.modes.iter().zip(0_u8..).enumerate();
            partials.strike(
                modes
                    .skip(half)
                    .step_by(2)
                    .flat_map(|(index, (mode, what))| {
                        // No strike hits the same spot.
                        let varied = math::db_to_gain(varied(10 + u64::from(what), 2.0));
                        // What is not heard at the strike does not come back, and costs nothing.
                        let is_heard = audible(self.touch.ratio * mode.hertz) > 0.0;
                        let level = if is_heard {
                            level * varied * mode.level
                        } else {
                            0.0
                        };
                        let tones = moment.tones(mode, &self.touch);
                        tones.map(move |(sign, tone)| Partial {
                            tone,
                            level: sign * level,
                            phase: phase(index),
                        })
                    }),
            );
        }
        self.bursts.iter_mut().for_each(Burst::reset);
        for ((burst, blow), other) in self.bursts.iter_mut().zip(recipe.noises).zip(1..) {
            let blow = Blow {
                level: blow.level * loudness,
                ..*blow
            };
            let band = self.touch.band(blow.band);
            burst.strike(scatter(key ^ other), &blow, band);
            burst.go_to(band, self.touch.decay, self.touch.damped);
        }

        let level = controls.parameter(place.level);
        let noise = controls.parameter(place.noise);
        let pan = controls.parameter(place.pan);
        self.values = MixValues {
            level: level.now,
            noise: noise.now,
            pan: pan.now,
        };
        let before = MixValues {
            level: level.before,
            noise: noise.before,
            pan: pan.before,
        };
        self.mix = [before, self.values].map(|values| Mix::new(values, recipe.width));
    }

    /// What the note and the parameters do to it at a sample.
    fn touched(&self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, sample: u64) -> Touch {
        /// How often 60 dB are taken away in a second from what stops. Two hi-hats that close need
        /// about as long.
        const STOPS: f64 = 20.0;

        let place = &kit.places[self.place];
        let Semitones(tuning) = controls.parameter(place.tuning).now;
        let Plain(tone) = controls.parameter(place.tone).now;
        let Ratio(pressure) = controls.parameter(kit.pressure).now;
        let Ratio(timbre) = controls.parameter(kit.timbre).now;
        // The key itself only says which drum it is.
        let bend = note.pitch(sample).semitones() - place.pitch;
        let stops = if self.is_stopped { STOPS } else { 0.0 };
        Touch {
            ratio: math::semitones_to_ratio(tuning + bend + self.higher),
            decay: controls.parameter(place.decay).now.0,
            damped: stops + pressed(pressure * note.pressure(sample).get()),
            tone: tone + self.brighter + timbre * 2.0 * (note.timbre(sample).get() - 0.5),
        }
    }

    /// Lets it go where the note and the parameters are at a sample, a control step from the next
    /// one. `is_due` says that it moves by itself as well.
    fn follow(
        &mut self,
        note: &Note,
        kit: &Kit,
        controls: &Controls<'_, S>,
        sample: u64,
        is_due: bool,
    ) {
        let place = &kit.places[self.place];
        let touch = self.touched(note, kit, controls, sample);
        self.note = Some(*note);
        self.is_stale = false;
        let is_touched = touch != self.touch;
        if !is_touched && !is_due {
            return;
        }
        self.touch = touch;
        let age = kit.seconds(self.age + kit.step);
        let moment = Moment::new(&place.recipe, self.drops, age, self.settled);
        for (half, partials) in self.halves.iter_mut().enumerate() {
            let modes = place.modes.iter().skip(half).step_by(2);
            partials.go_to(modes.flat_map(|mode| {
                let tones = moment.tones(mode, &touch);
                tones.map(|(_, tone)| tone)
            }));
        }
        if is_touched {
            for (burst, blow) in self.bursts.iter_mut().zip(place.recipe.noises) {
                burst.go_to(touch.band(blow.band), touch.decay, touch.damped);
            }
        }
    }

    /// Begins a control step that ends at a sample.
    fn begin_step(&mut self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, end: u64) {
        let place = &kit.places[self.place];
        self.mix[0] = self.mix[1];
        let values = MixValues {
            level: controls.parameter(place.level).now,
            noise: controls.parameter(place.noise).now,
            pan: controls.parameter(place.pan).now,
        };
        if values != self.values {
            self.values = values;
            self.mix[1] = Mix::new(values, place.recipe.width);
        }
        self.follow(note, kit, controls, end, false);
    }

    /// Adds the samples of a piece to the left and to the right.
    fn play(
        &mut self,
        note: &Note,
        kit: &Kit,
        piece: &Stretch<'_, S>,
        [left, right]: [&mut [S]; 2],
        mut memory: [&mut [S]; 3],
    ) {
        let controls = piece.controls();
        let mut passed = 0;
        while passed < piece.frames() {
            let within = self.age % kit.step;
            let is_settled = kit.seconds(self.age) >= self.settled;
            let samples = if is_settled {
                piece.frames() - passed
            } else {
                if within == 0 {
                    let next = kit.seconds(self.age + kit.step);
                    self.is_stopped |= next > kit.places[self.place].recipe.hold;
                    let end = piece.sample() + (passed + kit.step) as u64;
                    self.follow(note, kit, &controls, end, true);
                }
                (kit.step - within).min(piece.frames() - passed)
            };
            let part = passed..passed + samples;
            let sides = [&mut left[part.clone()], &mut right[part]];
            self.add_to(
                piece.offset() + passed,
                sides,
                memory.each_mut().map(|one| &mut **one),
            );
            self.age += samples;
            passed += samples;
        }
    }

    /// Adds the next samples to both sides. The first one has this place in the control step.
    fn add_to(&mut self, first: usize, mut sides: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        let samples = sides[0].len();
        let [part, noise, gains] = memory.map(|memory| &mut memory[..samples]);
        let [before, now] = self.mix;
        for (half, partials) in self.halves.iter_mut().enumerate() {
            part.fill(S::ZERO);
            partials.add_to(part);
            noise.fill(S::ZERO);
            let mut bursts = self.bursts.iter_mut().skip(half).step_by(2);
            let mut is_noisy = false;
            for burst in bursts.by_ref().filter(|burst| !burst.is_over()) {
                burst.add_to(noise);
                is_noisy = true;
            }
            if is_noisy {
                line([before.noise, now.noise], self.step).write(first, gains);
                add(part, noise, gains);
            }
            let ways = before.halves[half].into_iter().zip(now.halves[half]);
            for (side, (before, now)) in sides.iter_mut().zip(ways) {
                line([before, now], self.step).write(first, gains);
                add(side, part, gains);
            }
        }
    }

    /// Whether it has to follow a note.
    fn is_behind(&self, note: &Note) -> bool {
        self.is_stale || self.note.as_ref() != Some(note)
    }

    /// Stops it, as two hi-hats do that close.
    fn stop(&mut self) {
        self.is_stopped = true;
        self.is_stale = true;
    }
}

impl<S: Sample> Strike<S> for Ring<S> {
    fn add_rest(&mut self, sum: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        // From the end of the control step on, the mix stands still.
        self.add_to(self.step.samples(), sum, memory);
    }

    fn level(&self) -> f64 {
        let [one, other] = self.halves.each_ref().map(Partials::level);
        let noises = self.bursts.iter().map(|burst| {
            let level = self.mix[1].noise * burst.level();
            level * level
        });
        self.mix[1].level * (one * one + other * other + noises.sum::<f64>()).sqrt()
    }

    fn end_step(&mut self) -> bool {
        let [one, other] = &mut self.halves;
        self.bursts.end_step() & one.end_step() & other.end_step()
    }
}

/// A [`Drums`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    kit: Kit,
    voices: Voices,
    /// The sounds of all strikes, with the left and the right as channels.
    rings: Strikes<Ring<S>, S>,
}

/// Starts the sound of a voice, and stops those of the same choke group.
fn start<S: Sample>(
    rings: &mut Strikes<Ring<S>, S>,
    place: usize,
    voice: &Voice,
    kit: &Kit,
    controls: &Controls<'_, S>,
    sample: u64,
) {
    let Some(sound) = kit.find(voice.first_pitch()) else {
        return;
    };
    let group = |place: usize| controls.parameter(kit.places[place].choke_group).now;
    let own = group(sound);
    if own != 0 {
        // Sounds that begin together do not stop each other.
        let others = rings.iter_mut().filter(|ring| ring.age > 0);
        others
            .filter(|ring| group(ring.place) == own)
            .for_each(Ring::stop);
    }
    let ring = rings.begin(place);
    ring.place = sound;
    ring.strike(voice, kit, controls, sample);
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, controls: &Controls<'_, S>, sample: u64, events: &[NoteEvent]) {
        let kit = &self.kit;
        let playing = Playing {
            giving_way: GivingWay::Quietest,
            ..Playing::default()
        };
        let events = events.iter().map(|event| {
            let mut event = *event;
            if let NoteAction::Start {
                id,
                pitch,
                velocity,
            } = event.action
            {
                if kit.find(pitch).is_none() {
                    // It takes no voice from others, but ends the note that had its id, as every
                    // start does.
                    event.action = NoteAction::End { id, velocity };
                }
            }
            event
        });
        self.voices.hear(
            sample,
            events,
            playing,
            &mut self.rings,
            Strikes::level,
            |rings, action| match action {
                VoiceAction::Start { place, voice } => {
                    start(rings, place, &voice, kit, controls, sample);
                }
                VoiceAction::Move { from, to } => rings.give_way(from, to),
                VoiceAction::Finish { place, .. } => rings.finish(place),
                // A drum rings until it has decayed, and there is no legato.
                VoiceAction::Release { .. } | VoiceAction::Continue { .. } => {}
            },
        );
        let end = sample + kit.step as u64;
        for (place, voice) in self.voices.sounding() {
            let ring = self.rings.get(place);
            if ring.is_behind(voice.note()) {
                ring.follow(voice.note(), kit, controls, end, false);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let end = controls.sample() + self.kit.step as u64;
        for (place, voice) in self.voices.sounding() {
            self.rings
                .get(place)
                .begin_step(voice.note(), &self.kit, controls, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(&piece.controls(), piece.sample(), piece.notes());
            }
            let (sum, _) =
                self.rings
                    .compute(&self.voices, piece.frames(), |ring, voice, sum, memory| {
                        ring.play(voice.note(), &self.kit, &piece, sum, memory);
                    });
            let mut output = piece.output(self.output);
            for (output, sum) in output.channels_mut().zip(sum) {
                output.copy_from_slice(sum);
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        self.rings.end_step(&mut self.voices)
    }
}

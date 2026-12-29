//! A drum kit: a sound for each pitch.

use std::f64::consts::TAU;

use tonemill_core::chance::Chance;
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
#[cfg(feature = "presets")]
mod presets;
mod recipe;

pub use self::kit::Sound;
use self::kit::{PLACE_COUNT, STANDARD_KIT};
use self::recipe::{Brush, NOISES, Parts, Plate, Recipe, Sine, Sweep, yields};
use crate::basic::pan::Law;
pub use crate::common::{NOTES, OUT};
use crate::common::{level, line, ratio, semitones};
use crate::strike::{Strike, Strikes, USUAL, audible, phase, pressed, seconds, strength, tilted};
use crate::tools::{
    Blow, Burst, GivingWay, Memory, Partial, Partials, Playing, Reblow, Restrike, Tone, Voice,
    VoiceAction, Voices, number,
};

/// The name of the type.
pub const NAME: &str = "drums";
/// The setting for how many strikes ring at once, from 1 to 64. It begins at 24. Cymbals ring on beside
/// them, each of them once.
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
/// itself. A sweep of a brush takes longer by it as well. It begins at 1.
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
/// The parameter for how much each strike differs by chance, from 0 to 1. It begins at 0.5. A brush that is
/// drawn over the skin also gets brighter and darker on its way by it, and follows while it sounds.
pub const VARIATION: Key<Ratio> = Key::new("variation");
/// The parameter for how much velocity changes level and tone, from 0 to 1. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much pressure chokes a sound, from 0 to 1. It begins at 1.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre moves the tone, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");
/// The parameter for the level of the whole kit, from silence to 12 dB. It begins at 0.
pub const KIT_LEVEL: Key<Decibels> = Key::new("kit level");

/// A drum kit with the 47 sounds of General MIDI in their order, or any choice of what is in [`Sound`].
///
/// Each sound is made of partials that decay, as those of a skin or a plate of metal, and of noise. It
/// rings until it has decayed: the end of a note means nothing. A sound of the same choke group ends
/// it, and so does pressure. A pitch without a place in the kit is silent.
///
/// A cymbal is one plate, and a further strike adds to what rings. So a roll costs little more than a
/// single strike, whatever the number of voices is. The note of the last strike is the hand on the
/// plate: its pitch, pressure and timbre move all that rings. When its voice gives way to another one,
/// the cymbal rings on as the note has left it.
///
/// Whatever the kit, an attack begins at the sample of its note. Without variation it is always the same,
/// but for a cymbal that still rings, which answers with a tone that depends on how much it does.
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

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

/// The descriptions of all parameters.
fn parameters(settings: &Settings) -> Result<[Description; 12], NodeError> {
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
            "How long this sound rings, and how long the sweep of a brush takes, as a multiple of what is \
             natural for it.",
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
            "How much each strike differs from the one before, as with a hand that holds the stick, and how \
             unevenly a hand presses that draws a brush, which no other sound has.",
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
        level(KIT_LEVEL, "How loud the whole kit is.", 12.0, 0.0)?,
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
                own: recipe.parts(),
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
        let places = places.collect::<Result<Box<[_]>, NodeError>>()?;
        let most = places.iter().map(|place| place.own.most()).max();
        let cymbals = (places.iter().enumerate()).map(|(number, place)| {
            let body = place.recipe.plate()?;
            let parts = place.recipe.shared(body);
            let ring = Ring::new(number, parts.most(), rate, step);
            Some(Cymbal::new(ring, &place.recipe, *body, parts))
        });
        let cymbals = cymbals.collect();
        Ok(Running {
            output: start.place(OUT)?,
            level: start.place(KIT_LEVEL)?,
            kit: Kit {
                rate,
                step: step.samples(),
                places,
                variation: start.place(VARIATION)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
            },
            sounds: Sounds {
                strikes: Strikes::new(&voices, rate, step, || {
                    Ring::new(0, most.unwrap_or(0), rate, step)
                }),
                cymbals,
            },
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
    recipe: Recipe,
    /// What each strike has for itself.
    own: Parts,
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
    /// The band of a noise, which a hand makes brighter by some `tone` as well.
    fn band(&self, [low, high]: [f64; 2], tone: f64) -> [f64; 2] {
        let within = |hertz: f64| math::clamp(hertz, 20.0, 20_000.0);
        let tone = self.tone + tone;
        [
            within(low * self.ratio * math::exp2(0.5 * tone)),
            within(high * self.ratio * math::exp2(tone)),
        ]
    }
}

/// How far something is from the bend and the timbre of a note, in semitones and from -1 to 1.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Behind {
    bend: f64,
    timbre: f64,
}

/// What a sound does by itself at some age.
#[derive(Debug, Clone, Copy)]
struct Moment {
    ratio: f64,
    gain: f64,
}

impl Moment {
    fn new(recipe: &Recipe, drops: f64, age: f64, settled: f64) -> Self {
        /// How far a trill moves the pitch for its depth. With 0 only the level goes up and down.
        const SWAYS: f64 = 0.1;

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
                    * (1.0 + SWAYS * trill.depth * wave)
            },
            gain: 1.0 - trill.depth * (0.5 - 0.5 * wave),
        }
    }

    fn tone(&self, sine: &Sine, touch: &Touch) -> Tone {
        let hertz = self.ratio * touch.ratio * sine.hertz;
        let gain = self.gain * tilted(sine.octaves, touch.tone) * audible(hertz);
        Tone::new(hertz, seconds(sine.seconds * touch.decay, touch.damped)).with_gain(gain)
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

/// What a note and chance make of a strike.
struct Stroke {
    /// Without variation, it is the same for every strike.
    chance: Chance,
    variation: f64,
    /// How much the velocity of the note counts, and that velocity.
    depth: f64,
    hard: f64,
}

impl Stroke {
    fn new<S: Sample>(place: usize, note: &Note, kit: &Kit, controls: &Controls<'_, S>) -> Self {
        let Ratio(variation) = controls.parameter(kit.variation).now;
        let Ratio(depth) = controls.parameter(kit.velocity).now;
        let chance = controls.chance().of(place as u64);
        Self {
            chance: if variation > 0.0 {
                chance.of_note(note)
            } else {
                chance
            },
            variation,
            depth,
            hard: note.velocity().get(),
        }
    }

    /// A number for some purpose, from -`most` to `most` with full variation.
    fn varied(&self, what: u64, most: f64) -> f64 {
        self.variation * most * (2.0 * self.chance.of(what).share() - 1.0)
    }

    fn level(&self) -> f64 {
        /// How many decibels chance makes a strike louder or quieter at most. More is a less even hand.
        const UNEVEN: f64 = 1.2;

        self.loudness() * math::db_to_gain(self.varied(2, UNEVEN))
    }

    /// The level against that of the hardest strike, before chance.
    fn loudness(&self) -> f64 {
        strength(self.hard, self.depth)
    }

    /// The level of a mode against that of the others. No strike hits the same spot.
    fn level_of(&self, mode: usize) -> f64 {
        /// By how much of itself it differs at most. More makes the strikes less alike in tone.
        const SPOT: f64 = 0.23;

        1.0 + self.varied(10 + mode as u64, SPOT)
    }

    /// Whether a partial of a plate begins the other way up, by chance. The pitches stay, but no two
    /// strikes have the same wave, so fast ones do not sound like a loop.
    fn is_turned(&self, mode: usize) -> bool {
        self.variation > 0.0 && self.chance.of(1_000 + mode as u64).share() < 0.5
    }

    /// How many times 6 dB are added for each octave.
    fn tone(&self) -> f64 {
        /// How much brighter a hard strike is than a soft one.
        const BRIGHTER: f64 = 0.9;
        /// How much chance makes a strike brighter or darker at most.
        const UNEVEN: f64 = 0.15;

        self.depth * BRIGHTER * (self.hard - USUAL) + self.varied(1, UNEVEN)
    }

    /// The energy against that of the hardest strike. The stretch of a skin goes with it, and so does
    /// what goes from the low partials of a plate to the high ones.
    fn energy(&self) -> f64 {
        math::powf(self.hard, 2.0 * self.depth)
    }

    fn brush(&self, sweep: Sweep) -> Brush {
        Brush::new(sweep, self.chance.of(8), self.variation)
    }

    /// The chance of a noise that each strike has for itself, and of one that all of them share.
    fn noise(&self, number: usize) -> Chance {
        self.chance.of(3 + number as u64)
    }

    fn shared_noise(&self, number: usize) -> Chance {
        self.chance.of(9).of(number as u64)
    }
}

/// The sound of one strike, or that of a plate.
///
/// It moves by its own clock, in steps from the strike on. So an attack is the same wherever in a
/// control step it begins.
#[derive(Debug)]
struct Ring<S> {
    /// Its place in the kit.
    place: usize,
    halves: [Partials<S>; 2],
    /// Every other one belongs to the other half.
    bursts: [Burst; NOISES],
    /// By how much this strike is higher and brighter, by chance and velocity.
    higher: f64,
    brighter: f64,
    /// How much of the drop of its pitch there is.
    drops: f64,
    /// The brush that makes the sound, if one is drawn over the skin.
    brush: Option<Brush>,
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
    /// How often 60 dB are taken away in a second, as something has choked it or its time is over.
    stops: f64,
    /// How far a plate still is from the note of its last strike.
    behind: Behind,
    /// Which strike on its cymbal it is, as long as that rings by it. Then its voice has to stay, as its
    /// note can still choke the cymbal. Otherwise 0.
    number: u64,
}

impl<S: Sample> Ring<S> {
    /// One with room for so many partials in each half.
    fn new(place: usize, most: usize, rate: SampleRate, step: ControlStep) -> Self {
        Self {
            place,
            halves: [(); 2].map(|()| Partials::new(most, rate, step)),
            bursts: [(); NOISES].map(|()| Burst::new(rate, step)),
            higher: 0.0,
            brighter: 0.0,
            drops: 0.0,
            brush: None,
            step,
            note: None,
            is_stale: false,
            touch: Touch::default(),
            values: MixValues::default(),
            mix: [Mix::default(); 2],
            age: 0,
            settled: 0.0,
            stops: 0.0,
            behind: Behind::default(),
            number: 0,
        }
    }

    /// What is left of the way to the note of the last strike, some samples from now.
    fn behind(&self, kit: &Kit, samples: usize) -> Behind {
        /// The seconds in which a cymbal goes to the bend and the timbre of its next note. With less a soft
        /// strike changes at once what still rings, and with more the note itself comes late.
        const GLIDE: f64 = 0.05;

        let left = math::max(1.0 - kit.seconds(self.age + samples) / GLIDE, 0.0);
        Behind {
            bend: left * self.behind.bend,
            timbre: left * self.behind.timbre,
        }
    }

    /// Starts at a sample, as the only sound of its strike or beside that of a plate.
    fn strike(&mut self, voice: &Voice, kit: &Kit, controls: &Controls<'_, S>, sample: u64) {
        /// How many semitones a strike differs in pitch at most, as a skin is not equally tight
        /// everywhere. A plate of metal has its pitches wherever it is struck.
        const TIGHTER: f64 = 0.25;

        let note = voice.note();
        let place = &kit.places[self.place];
        let recipe = &place.recipe;
        let stroke = Stroke::new(self.place, note, kit, controls);
        self.higher = if recipe.plate().is_some() {
            0.0
        } else {
            stroke.varied(0, TIGHTER)
        };
        self.brighter = stroke.tone();
        self.drops = if recipe.drop.follows {
            stroke.energy()
        } else {
            1.0
        };
        self.brush = recipe.sweep.map(|sweep| stroke.brush(sweep));
        let level = stroke.level();
        self.age = 0;
        self.stops = 0.0;
        self.settled = recipe.settled(kit.seconds(kit.step));
        self.is_stale = true;
        self.touch = self.touched(note, kit, controls, sample);

        let moment = Moment::new(recipe, self.drops, 0.0, self.settled);
        let parts = &place.own;
        for (partials, sines) in self.halves.iter_mut().zip(&parts.halves) {
            partials.strike(sines.iter().map(|sine| {
                // What is not heard at the strike does not come back, and costs nothing.
                let is_heard = audible(self.touch.ratio * sine.hertz) > 0.0;
                Partial {
                    tone: moment.tone(sine, &self.touch),
                    level: if is_heard {
                        level * stroke.level_of(sine.mode) * sine.level
                    } else {
                        0.0
                    },
                    phase: phase(sine.mode),
                }
            }));
        }
        self.bursts.iter_mut().for_each(Burst::reset);
        let brushed = self.brush_tone();
        for ((burst, blow), number) in self.bursts.iter_mut().zip(&parts.noises).zip(0..) {
            let blow = Blow {
                level: level * blow.level,
                ..*blow
            };
            let band = self.touch.band(blow.band, brushed);
            burst.strike(stroke.noise(number), &blow, band);
            burst.go_to(band, self.touch.decay, self.touch.damped);
        }
        self.mix = self.mixed(kit, controls);
    }

    /// How many times 6 dB for each octave the brush adds to its noises.
    fn brush_tone(&self) -> f64 {
        self.brush.as_ref().map_or(0.0, Brush::tone)
    }

    /// The mix at both ends of the control step.
    fn mixed(&mut self, kit: &Kit, controls: &Controls<'_, S>) -> [Mix; 2] {
        let place = &kit.places[self.place];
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
        [before, self.values].map(|values| Mix::new(values, place.recipe.width))
    }

    /// What the note and the parameters do to it at a sample.
    fn touched(&self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, sample: u64) -> Touch {
        let place = &kit.places[self.place];
        let Semitones(tuning) = controls.parameter(place.tuning).now;
        let Plain(tone) = controls.parameter(place.tone).now;
        let Ratio(pressure) = controls.parameter(kit.pressure).now;
        let Ratio(timbre) = controls.parameter(kit.timbre).now;
        // The key itself only says which drum it is.
        let behind = self.behind(kit, kit.step);
        let bend = note.pitch(sample).semitones() - place.pitch + behind.bend;
        let timbre = timbre * 2.0 * (note.timbre(sample).get() - 0.5 + behind.timbre);
        Touch {
            ratio: math::semitones_to_ratio(tuning + bend + self.higher),
            decay: controls.parameter(place.decay).now.0,
            damped: self.stops + pressed(pressure * note.pressure(sample).get()),
            tone: tone + self.brighter + timbre,
        }
    }

    /// Lets it go where the note and the parameters are at a sample, a control step from the next
    /// one. `is_due` says that it moves by itself as well.
    fn follow(
        &mut self,
        note: &Note,
        parts: &Parts,
        kit: &Kit,
        controls: &Controls<'_, S>,
        sample: u64,
        is_due: bool,
    ) {
        let touch = self.touched(note, kit, controls, sample);
        self.note = Some(*note);
        self.is_stale = false;
        if let Some(brush) = &mut self.brush {
            brush.uneven = controls.parameter(kit.variation).now.0;
        }
        if is_due || touch != self.touch {
            let recipe = &kit.places[self.place].recipe;
            self.tune(recipe, parts, touch, kit.seconds(self.age + kit.step));
        }
    }

    /// Lets it go to what is done to it, and where it is by itself at an age.
    fn tune(&mut self, recipe: &Recipe, parts: &Parts, touch: Touch, age: f64) {
        let is_touched = touch != self.touch;
        self.touch = touch;
        let moment = Moment::new(recipe, self.drops, age, self.settled);
        for (partials, sines) in self.halves.iter_mut().zip(&parts.halves) {
            partials.go_to(sines.iter().map(|sine| moment.tone(sine, &touch)));
        }
        if is_touched || self.brush.is_some() {
            let brushed = self.brush_tone();
            for (burst, blow) in self.bursts.iter_mut().zip(&parts.noises) {
                let band = touch.band(blow.band, brushed);
                burst.go_to(band, touch.decay, touch.damped);
            }
        }
    }

    /// Begins a control step that ends at a sample.
    fn begin_step(
        &mut self,
        note: &Note,
        parts: &Parts,
        kit: &Kit,
        controls: &Controls<'_, S>,
        end: u64,
    ) {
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
        self.follow(note, parts, kit, controls, end, false);
    }

    /// Adds the samples of a piece to the left and to the right.
    fn play(
        &mut self,
        note: &Note,
        parts: &Parts,
        kit: &Kit,
        piece: &Stretch<'_, S>,
        [left, right]: [&mut [S]; 2],
        mut memory: [&mut [S]; 3],
    ) {
        /// How often 60 dB are taken away in a second where a brush comes to rest, as the skin and the wires
        /// below it ring on. With less they do so for longer.
        const RESTS: f64 = 1.3;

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
                    let recipe = &kit.places[self.place].recipe;
                    if next > recipe.hold {
                        self.stop();
                    }
                    if let Some(brush) = &mut self.brush {
                        brush.go_on(kit.seconds(kit.step), self.touch.decay);
                        if brush.rests() {
                            self.stops = math::max(self.stops, RESTS);
                        }
                    }
                    let end = piece.sample() + (passed + kit.step) as u64;
                    self.follow(note, parts, kit, &controls, end, true);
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
            if let Some(brush) = &self.brush {
                line(brush.gains, self.step).write(self.age % self.step.samples(), gains);
                (part.iter_mut().zip(&*gains)).for_each(|(sample, gain)| *sample *= *gain);
            }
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
        /// How often 60 dB are taken away in a second. Two hi-hats that close need about as long.
        const SHUT: f64 = 20.0;

        self.stops = SHUT;
        self.is_stale = true;
    }
}

impl<S: Sample> Strike<S> for Ring<S> {
    fn add_rest(&mut self, sum: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        // From the end of the control step on, the mix stands still, and so does a brush.
        if let Some(brush) = &mut self.brush {
            brush.gains = [brush.gains[1]; 2];
        }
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
        let is_silent = self.bursts.end_step() & one.end_step() & other.end_step();
        is_silent && self.number == 0
    }
}

/// A plate of metal, which all its strikes share. They cost as much as one, however many they are.
///
/// Each strike adds to what rings. What moves the plate as a whole is up to the note of the last one:
/// it bends the plate, chokes it and makes it brighter or darker. The plate glides to where that note is. If
/// the voice of the note gives way to others, the plate rings on as the note has left it.
#[derive(Debug)]
struct Cymbal<S> {
    plate: Plate,
    parts: Parts,
    ring: Ring<S>,
    /// The note of the last strike, and how many strikes there have been.
    hand: Option<Note>,
    strikes: u64,
    is_silent: bool,
    /// How loud its partials are together after the hardest strike.
    full: f64,
    /// Memory for the level of each mode at a strike.
    levels: Box<[f64]>,
}

impl<S: Sample> Cymbal<S> {
    fn new(mut ring: Ring<S>, recipe: &Recipe, plate: Plate, parts: Parts) -> Self {
        // The turns of all partials take longer than the rest of a strike. With the usual touch they are
        // ready before the first one.
        let usual = Touch {
            ratio: 1.0,
            decay: 1.0,
            ..Touch::default()
        };
        ring.tune(recipe, &parts, usual, 0.0);
        ring.halves.iter_mut().for_each(Partials::prepare);

        let modes = || {
            parts
                .halves
                .iter()
                .flatten()
                .filter(|sine| !sine.is_opposite)
        };
        let squares = modes().map(|sine| sine.level * sine.level);
        Self {
            full: squares.sum::<f64>().sqrt(),
            levels: modes().map(|_| 0.0).collect(),
            plate,
            parts,
            ring,
            hand: None,
            strikes: 0,
            is_silent: true,
        }
    }

    /// Whether it rings by the strike of which this is the stick.
    fn is_held_by(&self, stick: &Ring<S>) -> bool {
        !self.is_silent && self.strikes == stick.number
    }

    /// Strikes it at a sample.
    ///
    /// The strike meets a plate that may ring already. The stick takes a little of that away, and with
    /// what is left, the new strike is brighter than on a silent plate.
    fn strike(&mut self, note: &Note, kit: &Kit, controls: &Controls<'_, S>, sample: u64) {
        /// The share of the highs that is missing right after the hardest strike. With more a crash
        /// starts softer and swells, and with less it is there at once.
        const LATE: f64 = 0.7;
        /// How many times 6 dB for each octave a strike gets brighter by what rings already. More
        /// lets a roll swell, and at 0 all its strokes have the same tone.
        const SWELLS: f64 = 0.5;
        /// What rings counts up to this level, against that of the hardest strike. So a long roll does
        /// not get brighter without end.
        const MOST: f64 = 1.0;
        /// What the tip of the hardest strike takes away of what rings from 10 kHz up. Lower partials lose
        /// less, and so does a softer strike. More makes fast strokes drier and clearer, as with a tip of
        /// nylon or felt that stays longer, and with less they run into one another.
        const TIP: f64 = 0.25;

        let (ring, parts) = (&mut self.ring, &self.parts);
        let stroke = Stroke::new(ring.place, note, kit, controls);
        let last = self.hand.replace(*note).filter(|_| !self.is_silent);
        ring.behind = last.map_or(Behind::default(), |last| {
            let left = ring.behind(kit, 0);
            let bend = |note: &Note| note.pitch(sample).semitones();
            let timbre = |note: &Note| note.timbre(sample).get();
            Behind {
                bend: bend(&last) - bend(note) + left.bend,
                timbre: timbre(&last) - timbre(note) + left.timbre,
            }
        });
        self.strikes += 1;
        let [one, other] = ring.halves.each_ref().map(Partials::level);
        let rings = math::min((one * one + other * other).sqrt() / self.full, MOST);
        ring.age = 0;
        ring.stops = 0.0;
        ring.is_stale = true;
        if self.is_silent {
            self.is_silent = false;
            let touch = ring.touched(note, kit, controls, sample);
            ring.halves.iter_mut().for_each(Partials::reset);
            // Partials that are silent move at once, and are still where they were the last time.
            if touch != ring.touch {
                ring.tune(&kit.places[ring.place].recipe, parts, touch, 0.0);
            }
            for (burst, blow) in ring.bursts.iter_mut().zip(&parts.noises) {
                let band = touch.band(blow.band, 0.0);
                burst.prepare(blow, band);
                burst.go_to(band, touch.decay, touch.damped);
            }
            ring.mix = ring.mixed(kit, controls);
        }

        // What goes from the low partials to the high ones follows all the energy that is in the plate.
        // So the highs of a cymbal that rings already are louder and there sooner.
        let own = stroke.loudness();
        let stays = |yields: f64| 1.0 - TIP * own * yields;
        let all = (own * own + rings * rings).sqrt();
        let level = stroke.level();
        let tone = stroke.tone() + SWELLS * (all - own);
        let climbs = if rings > 0.0 {
            stroke.energy() * own / all
        } else {
            stroke.energy()
        };
        for (partials, sines) in ring.halves.iter_mut().zip(&parts.halves) {
            partials.restrike(sines.iter().map(|sine| {
                // An opposite comes after its mode, and is as loud.
                let loud = &mut self.levels[sine.mode];
                if !sine.is_opposite {
                    let varied = stroke.level_of(sine.mode) * tilted(sine.octaves, tone);
                    let is_down = (phase(sine.mode) > 0.0) != stroke.is_turned(sine.mode);
                    let way = if is_down { -1.0 } else { 1.0 };
                    *loud = way * level * varied * sine.level;
                }
                Restrike {
                    stays: stays(sine.yields),
                    level: if sine.is_opposite {
                        -LATE * climbs * *loud
                    } else {
                        *loud
                    },
                }
            }));
        }
        for ((burst, blow), number) in ring.bursts.iter_mut().zip(&parts.noises).zip(0..) {
            let [low, high] = blow.band;
            let middle = (low * high).sqrt();
            let blow = Reblow {
                stays: stays(yields(middle)),
                level: level * tilted(self.plate.octaves(middle), tone),
                missing: climbs,
            };
            burst.restrike(stroke.shared_noise(number), blow);
        }
    }
}

/// All that sounds.
#[derive(Debug)]
struct Sounds<S> {
    /// The sounds of the strikes, with the left and the right as channels. Of a strike on a cymbal,
    /// that is only the tip of the stick.
    strikes: Strikes<Ring<S>, S>,
    /// The cymbal of each place of the kit that is one.
    cymbals: Box<[Option<Cymbal<S>>]>,
}

/// The cymbal that rings on after a strike, if no other has followed.
fn held<'a, S: Sample>(
    cymbals: &'a mut [Option<Cymbal<S>>],
    ring: &Ring<S>,
) -> Option<&'a mut Cymbal<S>> {
    let cymbal = cymbals[ring.place].as_mut();
    cymbal.filter(|cymbal| cymbal.is_held_by(ring))
}

/// The cymbals that ring, each with the note of its last strike and what it plays.
fn ringing<S: Sample>(
    cymbals: &mut [Option<Cymbal<S>>],
) -> impl Iterator<Item = (&mut Ring<S>, Note, &Parts)> {
    let ringing = cymbals
        .iter_mut()
        .flatten()
        .filter(|cymbal| !cymbal.is_silent);
    ringing.filter_map(|cymbal| Some((&mut cymbal.ring, cymbal.hand?, &cymbal.parts)))
}

impl<S: Sample> Sounds<S> {
    /// Hands the notes of the voices to the cymbals.
    fn hand_over(&mut self, voices: &Voices) {
        for (place, voice) in voices.sounding() {
            if let Some(cymbal) = held(&mut self.cymbals, self.strikes.get(place)) {
                cymbal.hand = Some(*voice.note());
            }
        }
    }

    /// Starts the sound of a voice, and stops those of the same choke group.
    fn start(
        &mut self,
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
            let cymbals = self.cymbals.iter_mut().flatten();
            let rings = (self.strikes.iter_mut()).chain(cymbals.map(|cymbal| &mut cymbal.ring));
            // Sounds that begin together do not stop each other. Neither do two strikes on one cymbal.
            let others = rings.filter(|ring| {
                let is_same = ring.place == sound && kit.places[sound].recipe.plate().is_some();
                ring.age > 0 && !is_same && group(ring.place) == own
            });
            others.for_each(Ring::stop);
        }
        let ring = self.strikes.begin(place);
        ring.place = sound;
        ring.strike(voice, kit, controls, sample);
        if let Some(cymbal) = &mut self.cymbals[sound] {
            cymbal.strike(voice.note(), kit, controls, sample);
            ring.number = cymbal.strikes;
        }
    }

    /// Lets a sound fade in a spare place. A cymbal rings on.
    fn give_way(&mut self, from: usize, to: usize) {
        self.strikes.give_way(from, to);
        self.strikes.get(to).number = 0;
    }

    /// How loud the sound of a voice is, with the cymbal that is up to it.
    fn level(&self, place: usize) -> f64 {
        let ring = self.strikes.peek(place);
        let cymbal = self.cymbals[ring.place].as_ref();
        let cymbal = cymbal.filter(|cymbal| cymbal.is_held_by(ring));
        self.strikes.level(place) + cymbal.map_or(0.0, |cymbal| cymbal.ring.level())
    }

    fn end_step(&mut self, voices: &mut Voices) -> Activity {
        let mut is_silent = true;
        for cymbal in self.cymbals.iter_mut().flatten() {
            if !cymbal.is_silent {
                cymbal.is_silent = cymbal.ring.end_step();
                is_silent &= cymbal.is_silent;
            }
        }
        // As long as a cymbal rings, a hand can choke it.
        for (place, _) in voices.sounding() {
            let ring = self.strikes.get(place);
            if held(&mut self.cymbals, ring).is_none() {
                ring.number = 0;
            }
        }
        let strikes = self.strikes.end_step(voices);
        if is_silent {
            strikes
        } else {
            Activity::Sounding
        }
    }
}

/// A [`Drums`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    level: Place<Decibels>,
    kit: Kit,
    voices: Voices,
    sounds: Sounds<S>,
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
            &mut self.sounds,
            Sounds::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    sounds.start(place, &voice, kit, controls, sample);
                }
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.strikes.finish(place),
                // A drum rings until it has decayed, and there is no legato.
                VoiceAction::Release { .. } | VoiceAction::Continue { .. } => {}
            },
        );
        let end = sample + kit.step as u64;
        for (place, voice) in self.voices.sounding() {
            let ring = self.sounds.strikes.get(place);
            if ring.is_behind(voice.note()) {
                let parts = &kit.places[ring.place].own;
                ring.follow(voice.note(), parts, kit, controls, end, false);
            }
        }
        self.sounds.hand_over(&self.voices);
        for (ring, hand, parts) in ringing(&mut self.sounds.cymbals) {
            if ring.is_behind(&hand) {
                ring.follow(&hand, parts, kit, controls, end, false);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let end = controls.sample() + self.kit.step as u64;
        for (place, voice) in self.voices.sounding() {
            let ring = self.sounds.strikes.get(place);
            let parts = &self.kit.places[ring.place].own;
            ring.begin_step(voice.note(), parts, &self.kit, controls, end);
        }
        for (ring, hand, parts) in ringing(&mut self.sounds.cymbals) {
            ring.begin_step(&hand, parts, &self.kit, controls, end);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(&piece.controls(), piece.sample(), piece.notes());
            }
            let (strikes, frames) = (&mut self.sounds.strikes, piece.frames());
            let (mut sum, mut memory) =
                strikes.compute(&self.voices, frames, |ring, voice, sum, memory| {
                    let parts = &self.kit.places[ring.place].own;
                    ring.play(voice.note(), parts, &self.kit, &piece, sum, memory);
                });
            for (ring, hand, parts) in ringing(&mut self.sounds.cymbals) {
                let sum = sum.each_mut().map(|sum| &mut **sum);
                let memory = memory.each_mut().map(|memory| &mut **memory);
                ring.play(&hand, parts, &self.kit, &piece, sum, memory);
            }
            let [levels, ..] = memory;
            piece.write_line(piece.parameter(self.level), levels);
            let mut output = piece.output(self.output);
            for (output, sum) in output.channels_mut().zip(sum) {
                for ((output, sample), level) in output.iter_mut().zip(sum).zip(&*levels) {
                    *output = *sample * *level;
                }
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        self.sounds.end_step(&mut self.voices)
    }
}

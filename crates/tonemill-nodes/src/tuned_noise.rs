//! An instrument that plays notes with noise: a breath of air at each pitch, or a wind harp.
//!
//! It makes its own noise, in four bands for each note. The [`resonators`](crate::resonators) do something
//! similar with the sound that they hear, and are the ones to take if that is a drum, a voice or a mix.
//! For plain noise this instrument costs a fraction of them, keeps its loudness, and only here a band can be
//! as wide as a breath.
//!
//! Here is a wind harp:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Ratio, Seconds};
//! # use tonemill_nodes::tuned_noise;
//! let harp = NodeSpec::new(tuned_noise::NAME)
//!     .with_value(tuned_noise::RINGING, Ratio(1.0))
//!     .with_value(tuned_noise::ATTACK, Seconds(4.0))
//!     .with_value(tuned_noise::RELEASE, Seconds(8.0));
//! ```

mod hiss;
#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Seconds, Semitones};
use tonemill_core::{ControlStep, Layout, Line, Note, NoteEvent, Sample, SampleRate, math};

use self::hiss::Hiss;
use crate::common::{
    Following, decibels, level, line, octaves, ratio, scale, seconds, semitones, steps_per_second,
};
pub use crate::common::{NOTES, OUT};
use crate::strike::{Strikes, audible, heard};
use crate::sustained::{Looks, Sound, Tones, find_beats};
use crate::tools::{
    Block, Carriers, EnvelopeRates, EnvelopeTimes, Gains, Meetings, Playing, SlowNoise, Spreads,
    Swings, VoiceAction, Voices, Yielding, number, swell, whites, whole,
};

/// The name of the type.
pub const NAME: &str = "tuned noise";
/// The setting for how many notes sound at once, from 1 to 64. It begins at 16.
pub const VOICES: Key<u32> = Key::new("voices");

/// The parameters for how far each of the four bands of a note lies from it, from -24 to 48 semitones. They
/// begin at 0, 12, 24 and 36, which are the note and its octaves.
///
/// Whole semitones keep a band on the pitches of other notes. A fifth above the octave is 19.
pub const BAND_TUNING: Key<Semitones> = Key::new("band tuning");
/// The parameters for the level of each band, from silence to 0 dB. They begin at 0, -2, -7 and -15.
///
/// Only the differences count, as a note is always equally loud. With all four at silence there is none.
pub const BAND_LEVEL: Key<Decibels> = Key::new("band level");
/// The parameter for how much of each band rings, from 0, where it begins, to 1.
///
/// At 0 the bands are air, [`BANDWIDTH`] wide. At 1 they are 0.3 Hz wide, so each one is a tone that swells
/// and fades by chance within some seconds. In between both are heard. There is no width between them,
/// because noise in a band of some hertz trembles.
pub const RINGING: Key<Ratio> = Key::new("ringing");
/// The parameter for how wide the air around each pitch is, from 50 to 500 Hz. It begins at 70.
///
/// A narrow band has a clear pitch and flutters a little, a wide one hisses. None is wider than its pitch in
/// hertz.
pub const BANDWIDTH: Key<Hertz> = Key::new("bandwidth");
/// The parameter for a soft hiss over all notes, as wind or breath has it beside any pitch, from silence,
/// where it begins, to 0 dB, where it is as loud as they are.
///
/// It comes and goes with the loudest note, and gets weaker above the [`HIGH_CUT`] as the bands do, but is the
/// same for all pitches. The bands make room for it, so the sound stays about as loud. Even -40 dB of it are
/// heard where nothing else has highs.
pub const HISS: Key<Decibels> = Key::new("hiss");
/// The parameter for the frequency above which bands get weaker, by 12 dB with each octave, from 100 to
/// 40,000 Hz. It begins at 1,800. The note stays as loud, so it gets darker and not softer.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how far each band of each note swells and fades by itself, from 0 to 1. It begins at
/// 0.5. At 1 each one is gone for a moment now and then.
pub const MOVEMENT: Key<Ratio> = Key::new("movement");
/// The parameter for how far a band swells and fades in all notes together, as if a gust went through them,
/// from 0, where it begins, to 1.
pub const GUSTS: Key<Ratio> = Key::new("gusts");
/// The parameter for how long a swell of [`MOVEMENT`] or [`GUSTS`] takes, from 1 to 300 seconds. It begins at
/// 24. One takes up to twice as long as another.
pub const MOVEMENT_TIME: Key<Seconds> = Key::new("movement time");
/// The parameter for how much left and right differ, from 0 to 1. It begins at 0.9. At 1 they have nothing in
/// common, and at 0 the noise is in the middle.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the time in which a note comes, from 0.001 to 30 seconds. It begins at 0.3.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The parameter for the time in which a note falls by 60 dB after its end, from 0.001 to 60 seconds. It
/// begins at 1.5.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// The parameter for how much quieter the softest notes are, up to 60 dB. It begins at 20.
pub const VELOCITY_TO_LEVEL: Key<Decibels> = Key::new("velocity to level");
/// The parameter for how much louder full pressure makes a note, up to 24 dB. It begins at 6.
pub const PRESSURE_TO_LEVEL: Key<Decibels> = Key::new("pressure to level");
/// The parameter for how far the timbre of a note moves the [`HIGH_CUT`], up to 6 octaves in both directions.
/// It begins at 2.
pub const TIMBRE_TO_HIGH_CUT: Key<Octaves> = Key::new("timbre to high cut");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The bands of a note.
const BANDS: usize = 4;
/// How far each one lies from the note in semitones, and its level in decibels, if nothing else is said.
const TUNINGS: [f64; BANDS] = [0.0, 12.0, 24.0, 36.0];
const LEVELS: [f64; BANDS] = [0.0, -2.0, -7.0, -15.0];
/// How wide a band is that rings, in hertz.
const RINGS: f64 = 0.3;
/// The level at which a note plays, which is about as loud as in other instruments.
const LOUD: f64 = 0.06;

/// Plays notes with noise in four bands, by default at the note and its octaves.
///
/// A band is either as wide as a breath, or so narrow that it rings like a string in the wind, or both at
/// once. Each note has a noise of its own, and swells in its own way.
///
/// Nothing but [`LEVEL`] and what the player does is a volume: whatever the other parameters say, a note is
/// about equally loud, only its colour changes. A chord is about as loud as its loudest note, so notes can
/// come and go without anything getting louder.
///
/// Where ringing bands of two notes would beat with each other, as in a semitone, the weaker one fades
/// within about two seconds. Of two that are equally strong the lower one stays.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TunedNoise;

/// The settings of [`TunedNoise`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
}

impl NodeType for TunedNoise {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays notes with noise, as breaths of air at each pitch or as strings that ring in the wind."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([Description::whole(
            VOICES,
            "How many notes can sound at once, after which older ones give way to new ones.",
            1..=64,
            16,
        )?])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        let voices = settings.get(VOICES)?;
        Ok(Settings { voices })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_audio_output(
                OUT,
                "The sound of all notes, in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

type Described = Result<Vec<Description>, NodeError>;

fn parameters() -> Described {
    Ok([of_the_noise()?, of_the_notes()?].concat())
}

fn of_the_noise() -> Described {
    let hertz = |key, text, [low, high]: [f64; 2], default| -> Result<Description, NodeError> {
        let hertz = Description::number(key, text, Hertz(low)..=Hertz(high), Hertz(default))?;
        Ok(hertz.logarithmic()?.in_steps_of(Hertz(1.0))?)
    };
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok(vec![
        semitones(
            BAND_TUNING,
            "How far above or below the note this band of noise lies, where 12 is an octave.",
            [-24.0, 48.0],
            1.0,
            0.0,
        )?
        .repeated_with(TUNINGS.map(Semitones))?,
        level(
            BAND_LEVEL,
            "How loud this band is against the others, which makes the note bright or dark.",
            0.0,
            0.0,
        )?
        .repeated_with(LEVELS.map(Decibels))?,
        share(
            RINGING,
            "From a breath of air at each pitch to strings that ring in the wind, with both in between.",
            0.0,
        )?,
        hertz(
            BANDWIDTH,
            "How wide the air around each pitch is, from a clear pitch to a hiss.",
            [50.0, 500.0],
            70.0,
        )?,
        level(
            HISS,
            "How loud a hiss over all notes is beside them, as of wind or breath.",
            0.0,
            f64::NEG_INFINITY,
        )?,
        hertz(
            HIGH_CUT,
            "Above this frequency the bands get weaker, which makes high notes as dark as low ones.",
            [100.0, 40_000.0],
            1_800.0,
        )?,
        share(
            MOVEMENT,
            "How far each part of each note swells and fades by itself.",
            0.5,
        )?,
        share(
            GUSTS,
            "How far all notes swell and fade together, like gusts of wind.",
            0.0,
        )?,
        seconds(
            MOVEMENT_TIME,
            "How long it takes to swell, fade and come back.",
            [1.0, 300.0],
            0.1,
            24.0,
        )?,
        share(
            WIDTH,
            "How much the noise differs between left and right, from the middle to all around.",
            0.9,
        )?,
    ])
}

fn of_the_notes() -> Described {
    Ok(vec![
        seconds(
            ATTACK,
            "How long a note takes to come.",
            [0.001, 30.0],
            0.001,
            0.3,
        )?,
        seconds(
            RELEASE,
            "How long a note takes to fade after its end.",
            [0.001, 60.0],
            0.001,
            1.5,
        )?,
        decibels(
            VELOCITY_TO_LEVEL,
            "How much quieter soft notes are than hard ones, where 0 makes all equally loud.",
            60.0,
            20.0,
        )?,
        decibels(
            PRESSURE_TO_LEVEL,
            "How much louder a key makes its note when it is pressed further.",
            24.0,
            6.0,
        )?,
        octaves(
            TIMBRE_TO_HIGH_CUT,
            "How far the timbre of a note, such as a finger that slides along its key, moves the high cut.",
            [0.0, 6.0],
            2.0,
        )?,
        level(
            LEVEL,
            "How loud the instrument is, down to silence.",
            12.0,
            0.0,
        )?,
    ])
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    tunings: [Place<Semitones>; BANDS],
    levels: [Place<Decibels>; BANDS],
    ringing: Place<Ratio>,
    bandwidth: Place<Hertz>,
    hiss: Place<Decibels>,
    high_cut: Place<Hertz>,
    movement: Place<Ratio>,
    gusts: Place<Ratio>,
    movement_time: Place<Seconds>,
    width: Place<Ratio>,
    attack: Place<Seconds>,
    release: Place<Seconds>,
    velocity: Place<Decibels>,
    pressure: Place<Decibels>,
    timbre: Place<Octaves>,
    level: Place<Decibels>,
}

/// What holds for all notes at the end of a control step.
#[derive(Debug, Default, Clone, Copy)]
struct Now {
    /// Those of the bands, as multiples of the pitch of the note.
    ratios: [f64; BANDS],
    levels: [f64; BANDS],
    /// How much of a band is air, and how much rings.
    parts: [f64; 2],
    bandwidth: f64,
    high_cut: f64,
    movement: f64,
    gusts: [f64; BANDS],
    /// How much of its own noise each side has, and how much of that of the other one.
    shares: [f64; 2],
    velocity: f64,
    pressure: f64,
    timbre: f64,
}

/// What the chance of the node and of a note is for.
const GUST: u64 = 0;
const HISSES: u64 = 1;
const SWINGS: u64 = 0;
const PHASES: u64 = 1;
const BEGIN: u64 = 2;
const NOISE: u64 = 4;

/// Things that hold for a node as long as it lives.
#[derive(Debug, Clone, Copy)]
struct Fixed {
    rate: f64,
    /// Samples from one value of the noise to the next, and how many of them there are in a control step.
    piece: usize,
    pieces: usize,
    following: Following,
    /// How much of its way a band that gives way has before it after a control step.
    yields: f64,
}

/// The bands of one note.
#[derive(Debug)]
struct Bands<S> {
    fixed: Fixed,
    chance: Chance,
    /// Which swings are its own.
    swings: usize,
    carriers: Carriers<S, BANDS>,
    /// The air and what rings.
    noises: [SlowNoise<BANDS>; 2],
    spreads: [Spreads<BANDS>; 2],
    /// From what the spreads were computed.
    bandwidths: [f64; BANDS],
    /// The number of the next value of the noise.
    next: u64,
    /// The levels of both at the start of the control step and at its end, and how many pieces of it have
    /// passed.
    levels: [[[f64; BANDS]; 2]; 2],
    passed: usize,
    shares: [f64; 2],
    /// The gains at both ends of the piece, by turns, and which of them is the later one.
    gains: [Gains<BANDS>; 2],
    last: usize,
    /// How many samples of the piece are computed.
    done: usize,
    /// The gain by what the player does, and how loud the note is with what is left of its bands.
    played: f64,
    loud: f64,
    /// How far each band has given way where it rings.
    yielding: Yielding<BANDS>,
    /// How loud others find each band.
    strengths: [f64; BANDS],
}

impl<S: Sample> Bands<S> {
    fn new(fixed: Fixed, rate: SampleRate) -> Self {
        let values = fixed.rate / number(fixed.piece);
        Self {
            fixed,
            chance: Chance::new(0),
            swings: 0,
            carriers: Carriers::new(rate, fixed.piece),
            noises: [SlowNoise::SILENT; 2],
            spreads: [RINGS, RINGS].map(|hertz| Spreads::new([hertz; BANDS], values)),
            bandwidths: [RINGS; BANDS],
            next: 0,
            levels: [[[0.0; BANDS]; 2]; 2],
            passed: 0,
            shares: [0.0; 2],
            gains: [[[0.0; BANDS]; 4]; 2],
            last: 0,
            done: 0,
            played: 0.0,
            loud: 0.0,
            yielding: Yielding::NONE,
            strengths: [0.0; BANDS],
        }
    }

    /// Starts a note at a sample.
    fn start(&mut self, note: &Note, chance: Chance, sample: u64, shared: &Shared) {
        self.chance = chance;
        // As far as they are apart, their paces have nothing in common.
        self.swings = whole(chance.of(SWINGS).share() * 1_000.0) * BANDS;
        self.yielding = Yielding::NONE;
        let hertz = self.hertz(note, sample, &shared.now);
        let places = chance.of(PHASES);
        let phases = std::array::from_fn(|band| places.of(band as u64).share());
        self.carriers.start(hertz, phases);
        self.follow(note, sample, shared, true);
        self.next = 0;
        for (noise, (spreads, name)) in self
            .noises
            .iter_mut()
            .zip(self.spreads.iter().zip([BEGIN, BEGIN + 1]))
        {
            *noise = SlowNoise::new(chance.of(name), spreads);
        }
        self.arrive();
    }

    /// Prepares the first sample of the note.
    fn arrive(&mut self) {
        self.go_on();
        self.done = self.fixed.piece;
    }

    fn hertz(&self, note: &Note, sample: u64, now: &Now) -> [f64; BANDS] {
        let hertz = note.pitch(sample).hertz();
        now.ratios
            .map(|ratio| math::clamp(hertz * ratio, 1.0, 0.5 * self.fixed.rate))
    }

    /// Lets everything go where the note and the parameters are at a sample, a control step from the next
    /// one.
    fn follow(&mut self, note: &Note, sample: u64, shared: &Shared, at_once: bool) {
        /// The part of the sample rate below Nyquist in which bands fade out.
        const LAST: f64 = 0.025;
        /// What the ear hears less of is made up for, but by no more than this.
        const FAINTEST: f64 = 0.25;

        let now = &shared.now;
        let hertz = self.hertz(note, sample, now);
        if !at_once {
            self.carriers
                .go_to(hertz, self.fixed.piece * self.fixed.pieces);
        }
        // A band around a low pitch must not reach below 0 Hz, where it would rumble.
        let bandwidths = hertz.map(|hertz| math::min(now.bandwidth, hertz));
        if bandwidths.map(f64::to_bits) != self.bandwidths.map(f64::to_bits) {
            let values = self.fixed.rate / number(self.fixed.piece);
            self.spreads[0] = Spreads::new(bandwidths, values);
            self.bandwidths = bandwidths;
        }

        let timbre = 2.0 * note.timbre(sample).get() - 1.0;
        let cut = now.high_cut * math::exp2(timbre * now.timbre);
        let pressure = note.pressure(sample).get() * now.pressure;
        let softer = (1.0 - note.velocity().get()) * now.velocity;
        self.played = math::db_to_gain(pressure - softer);
        let levels: [f64; BANDS] = std::array::from_fn(|band| {
            let above = hertz[band] / cut;
            let squared = above * above;
            now.levels[band] / (1.0 + squared * squared).sqrt()
        });
        let powers: [f64; BANDS] = std::array::from_fn(|band| {
            let loud = levels[band] * math::max(heard(hertz[band]), FAINTEST);
            loud * loud
        });
        let power: f64 = powers.iter().sum();
        let gain = if power > 0.0 {
            LOUD * self.played * (2.0 / power).sqrt()
        } else {
            0.0
        };
        self.strengths = std::array::from_fn(|band| {
            let hertz = hertz[band];
            let below = math::clamp((0.5 - hertz / self.fixed.rate) / LAST, 0.0, 1.0);
            gain * levels[band] * audible(hertz) * below
        });
        let chance = self.chance.of(SWINGS);
        let wanted: [f64; BANDS] = std::array::from_fn(|band| {
            let swing = shared.swings.value(self.swings + band, chance);
            self.strengths[band] * swell(now.movement, swing) * now.gusts[band]
        });

        self.yielding
            .go(if at_once { 0.0 } else { self.fixed.yields });
        let left = self.yielding.left();
        let following = self.fixed.following;
        let before = self.levels[1];
        let [air, ringing] = now.parts;
        let stays = powers.iter().zip(left).map(|(power, left)| {
            let rings = ringing * left;
            power * (air * air + rings * rings)
        });
        self.loud = if power > 0.0 {
            self.played * (stays.sum::<f64>() / power).sqrt()
        } else {
            0.0
        };
        self.levels[1] = [
            std::array::from_fn(|band| following.go(before[0][band], wanted[band] * air, at_once)),
            std::array::from_fn(|band| {
                let wanted = wanted[band] * ringing * left[band];
                following.go(before[1][band], wanted, at_once)
            }),
        ];
        self.levels[0] = if at_once { self.levels[1] } else { before };
        self.shares =
            std::array::from_fn(|side| following.go(self.shares[side], now.shares[side], at_once));
        self.passed = 0;
    }

    /// Whether anything of the air and of what rings is heard in this control step.
    fn heard_noises(&self) -> [bool; 2] {
        /// Far below what a sample of 24 bits can hold.
        const LEAST: f64 = 1e-9;

        std::array::from_fn(|part| {
            let mut levels = self.levels.iter().flat_map(|ends| ends[part]);
            levels.any(|level| level > LEAST)
        })
    }

    /// Goes on to the gains by the present values of the noises.
    fn go_on(&mut self) {
        let way = number(self.passed.min(self.fixed.pieces)) / number(self.fixed.pieces);
        let [from, to] = &self.levels;
        let mut own = [[0.0; BANDS]; 4];
        let heard = self.heard_noises();
        for (part, noise) in self.noises.iter().enumerate() {
            if heard[part] {
                let levels = std::array::from_fn(|band| {
                    from[part][band] + (to[part][band] - from[part][band]) * way
                });
                noise.add_to(&mut own, &levels, &self.spreads[part]);
            }
        }
        self.last = 1 - self.last;
        let gains = &mut self.gains[self.last];
        let [near, far] = self.shares;
        for (row, gains) in gains.iter_mut().enumerate() {
            for (band, gain) in gains.iter_mut().enumerate() {
                *gain = own[row][band] * near + own[(row + 2) % 4][band] * far;
            }
        }
    }
}

impl<S: Sample> Tones<S> for Bands<S> {
    fn block(&self) -> usize {
        self.carriers.block()
    }

    fn next_block(&mut self, block: &mut Block<S>) {
        let piece = self.fixed.piece;
        if self.done == piece {
            // Both noises go by the same chance. The one that rings is so narrow that it has next to nothing
            // in common with the other one.
            let whites = whites(self.chance.of(NOISE).of(self.next));
            self.next = self.next.wrapping_add(1);
            // One that is not heard may stand still, as its values are by chance at any time.
            let heard = self.heard_noises();
            for (part, noise) in self.noises.iter_mut().enumerate() {
                if heard[part] {
                    noise.step(&whites, &self.spreads[part]);
                }
            }
            self.passed += 1;
            self.go_on();
            self.done = 0;
        }
        let ends = [&self.gains[1 - self.last], &self.gains[self.last]];
        for side in block.iter_mut() {
            side.fill(S::ZERO);
        }
        self.carriers.add_block(ends, self.done, piece, block);
        self.done += self.carriers.block();
    }

    fn played(&self) -> f64 {
        self.played
    }

    fn tell(&self, meetings: &mut Meetings, note: usize, share: f64) {
        for (band, hertz) in self.carriers.hertz().iter().enumerate() {
            meetings.add([note, band], *hertz, share * self.strengths[band]);
        }
    }

    fn come_back(&mut self) {
        self.yielding.come_back();
    }

    fn give_way(&mut self, place: usize) {
        self.yielding.give_way(place);
    }
}

/// The level of the loudest one of some notes, and the gain by which all of them are no louder than that, as
/// their powers add up.
fn crowd(levels: impl Iterator<Item = f64>) -> [f64; 2] {
    let powers = levels.map(|level| level * level);
    let (all, most) = powers.fold((0.0, 0.0), |(all, most), power| {
        (all + power, math::max(most, power))
    });
    [
        most.sqrt(),
        if all > 0.0 { (most / all).sqrt() } else { 1.0 },
    ]
}

/// What all notes share.
#[derive(Debug)]
struct Shared {
    now: Now,
    swings: Swings,
}

impl<S: Sample> MakeNode<S> for TunedNoise {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let (rate, step) = (start.session().rate(), start.session().step());
        let steps = steps_per_second(start.session());
        let piece = step.samples().min(ControlStep::for_rate(rate).samples());
        let fixed = Fixed {
            rate: f64::from(rate.hz()),
            piece,
            pieces: step.samples() / piece,
            following: Following::new(rate, step),
            yields: math::exp(-1.0 / steps),
        };
        let voices = Voices::new(settings.voices as usize, rate, step);
        let band = |band| -> Result<_, NodeError> {
            Ok((
                start.place(BAND_TUNING.at(band))?,
                start.place(BAND_LEVEL.at(band))?,
            ))
        };
        let bands = [band(0)?, band(1)?, band(2)?, band(3)?];
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                tunings: bands.map(|(tuning, _)| tuning),
                levels: bands.map(|(_, level)| level),
                ringing: start.place(RINGING)?,
                bandwidth: start.place(BANDWIDTH)?,
                hiss: start.place(HISS)?,
                high_cut: start.place(HIGH_CUT)?,
                movement: start.place(MOVEMENT)?,
                gusts: start.place(GUSTS)?,
                movement_time: start.place(MOVEMENT_TIME)?,
                width: start.place(WIDTH)?,
                attack: start.place(ATTACK)?,
                release: start.place(RELEASE)?,
                velocity: start.place(VELOCITY_TO_LEVEL)?,
                pressure: start.place(PRESSURE_TO_LEVEL)?,
                timbre: start.place(TIMBRE_TO_HIGH_CUT)?,
                level: start.place(LEVEL)?,
            },
            step,
            rate,
            step_seconds: 1.0 / steps,
            looks: Looks::new(start.session()),
            shared: Shared {
                now: Now::default(),
                swings: Swings::default(),
            },
            rates: EnvelopeTimes::default().rates(rate),
            following: fixed.following,
            level: [0.0; 2],
            crowd: [1.0; 2],
            loudest: 0.0,
            hissing: 0.0,
            attack: 0.0,
            hiss: Hiss::new(rate, step),
            is_silent: true,
            meetings: Meetings::new(voices.places() * BANDS),
            sounds: Strikes::new(&voices, rate, step, || Sound::new(Bands::new(fixed, rate))),
            voices,
        })
    }
}

/// A [`TunedNoise`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    step: ControlStep,
    rate: SampleRate,
    /// The length of a control step.
    step_seconds: f64,
    looks: Looks,
    shared: Shared,
    rates: EnvelopeRates,
    following: Following,
    /// The time in which notes come, in seconds.
    attack: f64,
    /// The gain of all notes at both ends of the control step, and the one by which many of them are no
    /// louder than one.
    level: [f64; 2],
    crowd: [f64; 2],
    /// The strength of the loudest note and the gain of the hiss at the end of the control step.
    loudest: f64,
    hissing: f64,
    hiss: Hiss,
    is_silent: bool,
    voices: Voices,
    sounds: Strikes<Sound<Bands<S>, S>, S>,
    meetings: Meetings,
}

impl<S: Sample> Running<S> {
    /// Finds out which ringing bands give way.
    fn find_beats(&mut self) {
        let Self {
            meetings,
            voices,
            sounds,
            ..
        } = self;
        find_beats(meetings, voices, sounds, self.attack);
    }

    /// Does what the events before a sample of the control step lead to. A bend follows with the next step.
    fn hear(&mut self, chance: Chance, events: &[NoteEvent], sample: u64, first: usize) {
        if events.is_empty() {
            return;
        }
        let shared = &self.shared;
        let mut has_started = false;
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    has_started = true;
                    let sound = sounds.begin(place);
                    sound.start(first);
                    sound
                        .tones
                        .start(note, chance.of_note(note), sample, shared);
                }
                VoiceAction::Release { place, .. } => sounds.get(place).envelope.release(),
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.finish(place),
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        if !has_started {
            return;
        }
        if self.shared.now.parts[1] > 0.0 && self.looks.start() {
            self.find_beats();
            for (place, voice) in self.voices.sounding() {
                let sound = self.sounds.get(place);
                // Nobody has heard it yet, so what gives way has nothing to fade.
                if sound.is_unheard() {
                    sound.tones.follow(voice.note(), sample, &self.shared, true);
                    sound.tones.arrive();
                }
            }
        }
        if self.is_silent {
            // They come together, and none of them may stand out before the others are heard.
            let sounds = &self.sounds;
            let loud = self.voices.sounding();
            let loud = loud.map(|(place, _)| sounds.peek(place).tones.loud);
            let [_, crowd] = crowd(loud);
            self.crowd = [crowd; 2];
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let places = &self.places;
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        self.attack = controls.parameter(places.attack).now.0;
        let swings = &mut self.shared.swings;
        let time = controls.parameter(places.movement_time);
        swings.begin(time.map(|time| time.0), self.step_seconds);
        if self.is_silent {
            // What came before a silence has no part in what follows, as the core may have left it out.
            swings.restart();
        }
        let gusts = share(places.gusts);
        let chance = controls.chance().of(GUST);
        let turn = FRAC_PI_2 * share(places.ringing);
        let apart = FRAC_PI_4 * (1.0 - share(places.width));
        self.shared.now = Now {
            ratios: places
                .tunings
                .map(|place| math::semitones_to_ratio(controls.parameter(place).now.0)),
            levels: places
                .levels
                .map(|place| math::db_to_gain(controls.parameter(place).now.0)),
            parts: [math::cos(turn), math::sin(turn)],
            bandwidth: controls.parameter(places.bandwidth).now.0,
            high_cut: controls.parameter(places.high_cut).now.0,
            movement: share(places.movement),
            gusts: std::array::from_fn(|band| swell(gusts, swings.value(band, chance))),
            shares: [math::cos(apart), math::sin(apart)],
            velocity: controls.parameter(places.velocity).now.0,
            pressure: controls.parameter(places.pressure).now.0,
            timbre: controls.parameter(places.timbre).now.0,
        };
        self.rates = EnvelopeTimes {
            attack: self.attack,
            decay: 0.0,
            release: controls.parameter(places.release).now.0,
        }
        .rates(self.rate);

        let step = controls.sample() / self.step.samples() as u64;
        if self.looks.begin_step(step) && self.shared.now.parts[1] > 0.0 {
            self.find_beats();
        }
        let end = controls.sample() + self.step.samples() as u64;
        let sounds = &self.sounds;
        let loud = self.voices.sounding().map(|(place, _)| {
            let sound = sounds.peek(place);
            sound.envelope.level() * sound.tones.loud
        });
        let [loudest, crowd] = crowd(loud);
        let before = if self.is_silent { crowd } else { self.crowd[1] };
        self.crowd = [before, self.following.go(before, crowd, false)];
        for (place, voice) in self.voices.sounding() {
            let tones = &mut self.sounds.get(place).tones;
            tones.follow(voice.note(), end, &self.shared, false);
        }
        let level = controls.parameter(self.places.level);
        self.level = [level.before, level.now].map(|level| math::db_to_gain(level.0));
        let wanted = math::db_to_gain(controls.parameter(self.places.hiss).now.0);
        let go = |from, to| self.following.go(from, to, self.is_silent);
        let hiss = [
            if self.is_silent { wanted } else { self.hissing },
            go(self.hissing, wanted),
        ];
        self.hissing = hiss[1];
        // The last note has ended. If it did so within some milliseconds, the hiss stops here too.
        let is_over = self.voices.sounding().next().is_none();
        self.loudest = if is_over {
            loudest
        } else {
            go(self.loudest, loudest)
        };
        for (level, hiss) in self.level.iter_mut().zip(hiss) {
            // As loud together as without it.
            *level /= (1.0 + hiss * hiss).sqrt();
        }
        let now = &self.shared.now;
        let loud = LOUD * self.loudest * hiss[1] * self.level[1];
        self.hiss.begin(loud, now.shares, now.high_cut);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let (chance, sample, first) = (piece.chance(), piece.sample(), piece.offset());
            self.hear(piece.chance(), piece.notes(), piece.sample(), first);
            let full = Line::new(1.0, 1.0, self.step);
            let rates = &self.rates;
            let (sum, [levels, ..]) =
                self.sounds
                    .compute(&self.voices, piece.frames(), |sound, _, sum, memory| {
                        let [levels, ..] = memory;
                        sound.envelope.process(rates, full, first, levels);
                        sound.add_to(sum, levels);
                    });
            let gains = std::array::from_fn(|end| self.level[end] * self.crowd[end]);
            line(gains, self.step).write(first, levels);
            let mut output = piece.output(self.output);
            let mut sides = output.channel_array_mut::<2>().expect("it is stereo");
            for (side, sum) in sides.iter_mut().zip(sum) {
                scale(side, sum, levels);
            }
            self.hiss.add_to(chance.of(HISSES), sample, first, sides);
        }
    }

    fn end_step(&mut self) -> Activity {
        let mut activity = self.sounds.end_step(&mut self.voices);
        if !self.hiss.is_silent() {
            activity = Activity::Sounding;
        }
        self.is_silent = activity == Activity::Resting;
        activity
    }
}

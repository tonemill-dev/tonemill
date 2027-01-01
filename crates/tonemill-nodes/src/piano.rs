//! A piano: a grand or an upright.

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::profile::Fidelity;
use tonemill_core::unit::{Decibels, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{ControlStep, Layout, NoteEvent, Sample, SampleRate, math};

mod board;
mod four;
mod numbers;
#[cfg(feature = "presets")]
mod presets;
mod sound;
mod strings;
mod uneven;

use self::board::{Bank, Crossing, highest};
use self::sound::Sound;
use self::strings::{Along, Felt, Instrument, Tuned};
use crate::choices::names;
use crate::common::{Library, activity, level, ratio, samples, semitones};
pub use crate::common::{NOTES, OUT};
use crate::strike::{Strike, Strikes, spread};
use crate::tools::{
    Factor, Memory, PhaseResponse, Playing, Point, Raiser, VoiceAction, Voices, number, whole,
};

/// The name of the type.
pub const NAME: &str = "piano";
/// The setting for the kind of piano. It begins with the [`Grand`](Kind::Grand).
pub const KIND: Key<Kind> = Key::new("kind");
/// The setting for how many notes ring at once, from 1 to 64. It begins at 32.
pub const VOICES: Key<u32> = Key::new("voices");
/// The setting for the rate at which the piano is computed. It begins as the quality says.
///
/// At half the rate, notes begin at every other sample. At the usual rates the piano is heard about a tenth of
/// a millisecond later, and its highest partials two to four times as late. That is no single number of samples, and too
/// little for a graph to delay all that plays beside it, so the latency is 0 as with a synthesizer. The highs
/// are a trace louder.
pub const COMPUTING_RATE: Key<ComputingRate> = Key::new("computing rate");
/// The parameter for the pedal that lifts all dampers, from 0 to 1. It begins at 0. In between, the
/// dampers only touch the strings.
pub const SUSTAIN_PEDAL: Key<Ratio> = Key::new("sustain pedal");
/// The parameter for whether the dampers finish what a change of pedal begins. It begins on.
///
/// A change is a jump of the [`SUSTAIN_PEDAL`] from fully down to fully up, within two control steps at
/// most, as switches and notation programs make it. They are often down again long before dampers can have
/// done anything. What only the pedal held then fades until it is silent. So do notes whose keys go up
/// before the pedal is down again, as long as dampers would still be at work. A note that a key holds until
/// then rings on. Half a pedal, and any way through the places between, are no change and are followed as
/// they are.
///
/// Off, a short lift of the pedal thins the sound and no more, also as a jump.
pub const WHOLE_PEDAL_CHANGES: Key<bool> = Key::new("whole pedal changes");
/// The parameter for how hard the felt of the hammers is, from 0 to 1, for the notes that start from then
/// on. It begins at 0.5. Soft notes are dark as they are, and change little below half.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
/// The parameter for how thick the strip of felt is that hangs between hammers and strings, from 0, which is
/// none, to 1, for the notes that start from then on. It begins at 0. Half is the strip that many uprights
/// have for the hours in which others sleep. More is darker and quieter, and leaves the knock as loud against
/// the tone as it was.
pub const FELT: Key<Ratio> = Key::new("felt");
/// The parameter for the knock of the hammers, from silence to 12 dB, for the notes that start from then
/// on. It begins at 0.
pub const NOISE: Key<Decibels> = Key::new("noise");
/// The parameter for how long all strings ring, from 0.1 to 4 times as long as is natural. It begins at
/// 1.
pub const DECAY: Key<Plain> = Key::new("decay");
/// The parameter for how firmly the dampers stop a note when it ends, and all that rings along when the
/// pedal goes up, from 0 to 1. It begins at 0.5.
pub const DAMPING: Key<Ratio> = Key::new("damping");
/// The parameter for how loud the strings that are not struck ring along, from silence to 18 dB, where 0 is
/// what is usual, at which it begins. With the [`SUSTAIN_PEDAL`] these are all strings, and without it only
/// the highest ones, which have no dampers. Those that ring already follow it at once.
pub const RINGING_ALONG: Key<Decibels> = Key::new("ringing along");
/// The parameter for the tuning, from -24 to 24 semitones. It begins at 0.
pub const TUNING: Key<Semitones> = Key::new("tuning");
/// The parameter for how much wider each octave is than a tuner makes it on this piano, from -0.5 to 0.5
/// semitones, counted from the A at 440 Hz. It begins at 0.
pub const STRETCH: Key<Semitones> = Key::new("stretch");
/// The parameter for how much of the velocity counts, for level and brightness, from 0 to 1, for the notes that
/// start from then on. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
/// The parameter for how much brighter hard strikes are than soft ones, from 0 to 1, for the notes that
/// start from then on. It begins at 0.5, as on real pianos. At 0 all of them have the color of a strike of
/// middle strength. It leaves the level alone.
pub const VELOCITY_TO_BRIGHTNESS: Key<Ratio> = Key::new("velocity to brightness");
/// The parameter for how late a hammer can arrive, by chance, from 0 to 20 ms, for the notes that start from then
/// on. It begins at 0.5 ms. At 0 each one arrives at the sample of its note. The key, its damper and the pedal
/// never wait, so there is no latency.
pub const LOOSE_TIMING: Key<Seconds> = Key::new("loose timing");
/// The parameter for how much stronger or weaker each note can be than it was played, by chance, from 0 to 0.3
/// of its strength, for the notes that start from then on. It begins at 0. No note gets stronger than the
/// strongest one. It comes after what [`VELOCITY`] leaves of the differences.
pub const LOOSE_STRENGTH: Key<Ratio> = Key::new("loose strength");
/// The parameter for how much pressure damps a note, from 0 to 1. It begins at 0, as a key of a
/// piano does nothing more once it is down.
pub const PRESSURE: Key<Ratio> = Key::new("pressure");
/// The parameter for how much timbre changes the brightness, from 0 to 1. It begins at 1.
pub const TIMBRE: Key<Ratio> = Key::new("timbre");
/// The parameter for from where one hears the piano. It begins at the [`Player`](Seat::Player). A note
/// keeps the place that it has at its start, and how far all of them spread around their places follows
/// at once.
pub const SEAT: Key<Seat> = Key::new("seat");
/// The parameter for how far away the microphones are, from 0, right over the strings, to 1, in the room.
/// It begins at 0.25. Closer has more hammer and edge, and further away one hears more of the soundboard,
/// darker and narrower.
pub const DISTANCE: Key<Ratio> = Key::new("distance");
/// The parameter for how wide the piano is, from 0, which is mono, to 1. It begins at 0.5.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the level, from silence to 12 dB. It begins at 0.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// What kind of piano a [`Piano`] is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// A grand piano, with a deep bass that rings for long.
    #[default]
    Grand,
    /// A tall upright, close to a small grand, with less of the lowest tones and slower dampers.
    TallUpright,
    /// A small upright, with softer hammers, a rough bass with more of their knock, and slow dampers.
    SmallUpright,
}

/// The rate at which a [`Piano`] is computed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ComputingRate {
    /// The whole one with full [fidelity](Fidelity), as in a render, and half of it with reduced
    /// fidelity, as in a draft.
    #[default]
    ByQuality,
    /// Half the rate of the session, which takes much less time to compute.
    ///
    /// It is the whole rate where the highest partials of the piano would not fit into half of it, which is
    /// at rates a little below 44.1 kHz and lower, and where a rate or a control step cannot be halved.
    Half,
    /// The rate of the session, whatever the quality of the rest is.
    Whole,
}

/// From where one hears a [`Piano`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Seat {
    /// At the keyboard: low keys are on the left and high ones on the right.
    #[default]
    Player,
    /// In front of the open lid: low keys are on the right, and all of them closer together.
    Front,
}

names! {
    Kind {
        Grand: "grand",
        TallUpright: "tall upright",
        SmallUpright: "small upright",
    }
    ComputingRate {
        ByQuality: "by quality",
        Half: "half",
        Whole: "whole",
    }
    Seat {
        Player: "player",
        Front: "front",
    }
}

impl ComputingRate {
    /// Half the rate of a session and its control step, if the piano is to be computed at that.
    fn half(self, session: &Session) -> Option<(SampleRate, ControlStep)> {
        let is_half = match self {
            Self::ByQuality => session.profile().fidelity() == Fidelity::Reduced,
            Self::Half => true,
            Self::Whole => false,
        };
        let (hz, samples) = (session.rate().hz(), session.step().samples());
        if !is_half || hz % 2 != 0 {
            return None;
        }
        let rate = SampleRate::new(hz / 2)?;
        let has_all = highest(rate) >= highest(session.rate());
        has_all.then_some((rate, ControlStep::new(samples / 2)?))
    }
}

impl Seat {
    /// How far the keyboard spreads out, against how one hears it at the keyboard.
    fn span(self) -> f64 {
        match self {
            Self::Player => 1.0,
            // The other way round.
            Self::Front => -numbers::FRONT_SPAN,
        }
    }

    /// How far the partials spread, likewise.
    fn spread(self) -> f64 {
        match self {
            Self::Player => 1.0,
            Self::Front => numbers::FRONT_SPREAD,
        }
    }
}

/// A grand piano or an upright with all its keys, computed from what is known of hammers, strings and soundboards.
///
/// The hammer of each key meets its strings, is pressed and is thrown back. How long that takes makes a
/// note dark or brilliant, and gives it its knock. The strings pull at the bridge together, lose their
/// sound fast, drift apart, and sing on. All of it is heard through one soundboard, which makes no two
/// keys alike. All this belongs to the piano: it is the same for each note of a key, and in each session.
///
/// A note rings while it is held, and with the [`SUSTAIN_PEDAL`] after its end as well. Then the other strings
/// ring along. The highest keys have no dampers.
///
/// The C in the middle is in the middle. In mono everything is there as without any [`WIDTH`].
///
/// All pianos that are made by one value of this type, or by its clones, share what is computed of
/// their keys. It takes much longer to compute than any other node takes to be made, and stays for as long
/// as one of these values does, as in the [registry](tonemill_core::registry::Registry) of a core. So
/// [prepare](tonemill_core::control::Preparer::prepare) an edit that adds a piano before the music needs one,
/// and drop it. Every later piano of the same [`KIND`] with the same [`COMPUTING_RATE`] in effect is there at
/// once.
#[derive(Debug, Default, Clone)]
pub struct Piano {
    /// What is computed of each [`Kind`].
    instruments: [Library; 3],
}

/// The settings of a [`Piano`].
#[derive(Debug, Clone)]
pub struct Settings {
    kind: Kind,
    voices: u32,
    computing_rate: ComputingRate,
}

impl NodeType for Piano {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays a grand piano or an upright."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let kind = Description::choice(
            KIND,
            "What kind of piano it is, from a grand to a small upright with a rough bass and slow dampers.",
            Kind::default(),
        )?;
        let voices = Description::whole(
            VOICES,
            "How many notes ring at once before the quietest one that has ended makes room.",
            1..=64,
            32,
        )?;
        let computing_rate = Description::choice(
            COMPUTING_RATE,
            "At which rate the piano is computed, against that of the session, where half takes less time and \
             changes the sound a trace, and by quality a draft takes half and a render the whole.",
            ComputingRate::default(),
        )?;
        Ok(Descriptions::settings([kind, voices, computing_rate])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            kind: settings.get(KIND)?,
            voices: settings.get(VOICES)?,
            computing_rate: settings.get(COMPUTING_RATE)?,
        })
    }

    fn describe(&self, _: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes to play.")
            .with_audio_output(
                OUT,
                "The sound of all notes, always in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

/// The descriptions of all parameters.
#[expect(clippy::too_many_lines, reason = "a list")]
fn parameters() -> Result<[Description; 20], NodeError> {
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok([
        share(
            SUSTAIN_PEDAL,
            "Lifts the dampers, so that notes ring on after their end.",
            0.0,
        )?,
        Description::switch(
            WHOLE_PEDAL_CHANGES,
            "When on, a pedal that jumps up and is soon down again still ends all notes that only it held.",
            true,
        ),
        share(
            HARDNESS,
            "How hard the felt of the hammers is, where more is brighter and half is usual, for notes \
             that start from then on, while soft notes are dark as they are and change little below half.",
            0.5,
        )?,
        level(
            NOISE,
            "How loud the knock of the hammers is, where 0 is usual, for notes that start from then on.",
            12.0,
            0.0,
        )?,
        Description::number(
            DECAY,
            "How long notes ring, as a multiple of what is natural.",
            Plain(0.1)..=Plain(4.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?,
        share(
            DAMPING,
            "More stops a note sooner after its end, none lets it ring on, and half is usual.",
            0.5,
        )?,
        level(
            RINGING_ALONG,
            "How loud the strings that are not struck ring along while the pedal is down, where 0 is usual.",
            18.0,
            0.0,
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
            "How much wider each octave is than a tuner makes it.",
            [-0.5, 0.5],
            0.01,
            0.0,
        )?,
        share(
            VELOCITY,
            "How much quieter and darker soft notes are than hard ones, where 0 makes all the same, for \
             notes that start from then on.",
            1.0,
        )?,
        share(
            PRESSURE,
            "How firmly pressing a key down further damps its note.",
            0.0,
        )?,
        share(
            TIMBRE,
            "How much the timbre of each note makes it brighter or darker while it rings.",
            1.0,
        )?,
        Description::choice(
            SEAT,
            "From where one hears the piano, while each note keeps the place it had at its start.",
            Seat::default(),
        )?,
        share(
            DISTANCE,
            "Less has more hammer and edge, and more is darker, narrower and more of the soundboard.",
            USUAL_DISTANCE,
        )?,
        share(
            WIDTH,
            "More spreads the keyboard and each note out to the sides, and 0 is mono.",
            0.5,
        )?,
        level(LEVEL, "How loud the instrument is.", 12.0, 0.0)?,
        share(
            VELOCITY_TO_BRIGHTNESS,
            "How much brighter hard strikes are than soft ones, for notes that start from then on.",
            0.5,
        )?,
        share(
            FELT,
            "How thick a strip of felt mutes the hammers, for notes that start from then on.",
            0.0,
        )?,
        Description::number(
            LOOSE_TIMING,
            "How late each hammer can arrive, by chance, for notes that start from then on, where 0 is exact.",
            Seconds(0.0)..=Seconds(0.02),
            Seconds(0.000_5),
        )?
        .in_steps_of(Seconds(0.000_1))?,
        ratio(
            LOOSE_STRENGTH,
            "By which part of its strength each note can be stronger or weaker, by chance, for notes that start from then on.",
            [0.0, 0.3],
            0.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Piano {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let half = settings.computing_rate.half(session);
        let raised = half.map(|_| Raised::new(session));
        let touch = whole(numbers::TOUCH * f64::from(rate.hz())) as u64;
        // From here on, all of the piano has the rate at which it is computed.
        let (rate, step) = half.unwrap_or((rate, step));
        let body = settings.kind.body();
        let [grand, tall, small] = &self.instruments;
        let instruments = match settings.kind {
            Kind::Grand => grand,
            Kind::TallUpright => tall,
            Kind::SmallUpright => small,
        };
        let instrument = instruments.get(rate, || Instrument::<S>::new(body, rate));
        let along = Along::new(body);
        let along_banks = along.banks(Tuned::USUAL, rate);
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                pedal: start.place(SUSTAIN_PEDAL)?,
                has_whole_changes: start.place(WHOLE_PEDAL_CHANGES)?,
                hardness: start.place(HARDNESS)?,
                felt: start.place(FELT)?,
                noise: start.place(NOISE)?,
                decay: start.place(DECAY)?,
                damping: start.place(DAMPING)?,
                ringing_along: start.place(RINGING_ALONG)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                velocity_to_brightness: start.place(VELOCITY_TO_BRIGHTNESS)?,
                loose_timing: start.place(LOOSE_TIMING)?,
                loose_strength: start.place(LOOSE_STRENGTH)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                seat: start.place(SEAT)?,
                distance: start.place(DISTANCE)?,
                width: start.place(WIDTH)?,
                level: start.place(LEVEL)?,
            },
            sounds: Strikes::new(&voices, rate, step, || {
                Sound::new(rate, step, instrument.clone())
            }),
            crossing: Crossing::new(rate),
            board: instrument.bank.clone(),
            ended: along_banks[0].clone(),
            is_changing: false,
            pedal_before: 0.0,
            ending: memory(step),
            along_banks,
            along,
            tuned: Tuned::USUAL,
            air: Air::new(rate),
            heard: [(); 2].map(|()| memory(step)),
            input: memory(step),
            rate,
            step,
            raised,
            touch,
            offset: 0,
            now: Now::default(),
            voices,
        })
    }
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    pedal: Place<Ratio>,
    has_whole_changes: Place<bool>,
    hardness: Place<Ratio>,
    felt: Place<Ratio>,
    noise: Place<Decibels>,
    decay: Place<Plain>,
    damping: Place<Ratio>,
    ringing_along: Place<Decibels>,
    tuning: Place<Semitones>,
    stretch: Place<Semitones>,
    velocity: Place<Ratio>,
    velocity_to_brightness: Place<Ratio>,
    loose_timing: Place<Seconds>,
    loose_strength: Place<Ratio>,
    pressure: Place<Ratio>,
    timbre: Place<Ratio>,
    seat: Place<Seat>,
    distance: Place<Ratio>,
    width: Place<Ratio>,
    level: Place<Decibels>,
}

/// The values of the parameters at the end of a control step.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Now {
    pedal: f64,
    hammer: Felt,
    noise: f64,
    decay: f64,
    damping: f64,
    tuning: f64,
    stretch: f64,
    velocity: f64,
    /// How many samples late a hammer can arrive.
    late: usize,
    /// By which part of its strength a note can be off.
    off: f64,
    pressure: f64,
    timbre: f64,
    seat: Seat,
}

impl Places {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>, rate: SampleRate) -> Now {
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        Now {
            pedal: share(self.pedal),
            hammer: Felt {
                hardness: share(self.hardness),
                brightens: share(self.velocity_to_brightness),
                strip: share(self.felt),
            },
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            decay: controls.parameter(self.decay).now.0,
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
            late: samples(controls.parameter(self.loose_timing).now, rate),
            off: share(self.loose_strength),
            pressure: share(self.pressure),
            timbre: share(self.timbre),
            seat: controls.parameter(self.seat).now,
        }
    }
}

impl Now {
    fn tuned(&self) -> Tuned {
        Tuned {
            tuning: self.tuning,
            stretch: self.stretch,
            decay: self.decay,
        }
    }

    /// The same for what a change of pedal ends: the pedal does not lift its dampers again.
    fn with_dampers(self) -> Self {
        let pedal = if self.pedal > PEDAL_UP {
            0.0
        } else {
            self.pedal
        };
        Self { pedal, ..self }
    }

    /// How much the dampers do, against what is usual without the pedal.
    fn damps(&self) -> f64 {
        let twice = 2.0 * self.damping;
        let firm = if twice <= 1.0 {
            twice * twice * twice
        } else {
            math::powf(numbers::RELEASE_FIRMEST, twice - 1.0)
        };
        let lifted = 1.0 - self.pedal;
        firm * lifted * lifted
    }
}

/// What chance decides of a note: how late its hammer is, and how strong.
const LATE: u64 = 0;
const OFF: u64 = 1;

/// From here on the pedal is fully down, as the dampers do next to nothing.
const PEDAL_DOWN: f64 = 0.9;
/// Up to here it is fully up.
const PEDAL_UP: f64 = 0.1;

/// The distance at which it begins, and for which all keys are equally loud.
const USUAL_DISTANCE: f64 = 0.25;

/// How fast a filter with one pole follows, with each sample.
fn follows(hertz: f64, rate: SampleRate) -> f64 {
    1.0 - math::exp(-std::f64::consts::TAU * hertz / f64::from(rate.hz()))
}

/// What is heard of the strings themselves, beside the soundboard, of a tone at a pitch in hertz: how much,
/// and how far it is behind, from the usual distance.
fn close_by(hertz: f64, rate: SampleRate) -> Point {
    let back = Point::at(1.0, -std::f64::consts::TAU * hertz / f64::from(rate.hz()));
    let follows = follows(numbers::CLOSE_FROM, rate);
    let held = (Point::ONE * follows).over(Point::ONE - back * (1.0 - follows));
    (Point::ONE - held) * (math::db_to_gain(numbers::CLOSE) * (1.0 - USUAL_DISTANCE))
}

/// What the air and the microphones do.
#[derive(Debug)]
struct Air<S> {
    /// How fast each filter follows, for what is close and what is far.
    follow: [S; 2],
    /// Where they are: what is close, and the two sides from far away.
    held: [S; 3],
    /// How far the partials spread to the sides from the seat, and how fast this changes.
    spread: S,
    turns: S,
}

impl<S: Sample> Air<S> {
    fn new(rate: SampleRate) -> Self {
        /// In hertz, slow enough that nobody hears a click when the seat changes.
        const TURNS: f64 = 5.0;
        let follow = |hertz: f64| S::from_f64(follows(hertz, rate));
        Self {
            follow: [numbers::CLOSE_FROM, numbers::FAR_FROM].map(follow),
            held: [S::ZERO; 3],
            spread: S::ONE,
            turns: follow(TURNS),
        }
    }

    /// Adds what is heard of the strings themselves, and takes away highs and width with the distance.
    fn process(&mut self, seat: Seat, force: &[S], distances: &[S], [middle, side]: [&mut [S]; 2]) {
        let spread = S::from_f64(seat.spread());
        let close = S::from_f64(math::db_to_gain(numbers::CLOSE));
        let dull = S::from_f64(1.0 - math::db_to_gain(numbers::FAR_DULL));
        let narrow = S::from_f64(1.0 - numbers::FAR_WIDTH);
        let [close_by, far] = self.follow;
        let [held, low_middle, low_side] = &mut self.held;
        let sound = middle.iter_mut().zip(side);
        for (((middle, side), force), distance) in sound.zip(force).zip(distances) {
            *held += close_by * (*force - *held);
            let direct = close * (S::ONE - *distance) * (*force - *held);
            self.spread += self.turns * (spread - self.spread);
            let wide = *side * self.spread * (S::ONE - narrow * *distance);
            let whole = *middle + direct;
            *low_middle += far * (whole - *low_middle);
            *low_side += far * (wide - *low_side);
            let less = dull * *distance;
            *middle = whole - less * (whole - *low_middle);
            *side = wide - less * (wide - *low_side);
        }
    }

    /// Ends a control step in which the piano is silent or not.
    fn end_step(&mut self, seat: Seat, is_silent: bool) {
        if is_silent {
            self.held = [S::ZERO; 3];
            self.spread = S::from_f64(seat.spread());
        }
    }
}

/// The way from half the rate to that of the session, for both sides.
#[derive(Debug)]
struct Raised<S> {
    raisers: [Raiser<S>; 2],
    /// A control step at the rate of the session.
    sound: [Box<[S]>; 2],
}

impl<S: Sample> Raised<S> {
    fn new(session: &Session) -> Self {
        // Nobody has to wait for it. All that plays beside a node with latency would have to be delayed.
        let phase = PhaseResponse::Minimum;
        let raiser = || Raiser::new(Factor::X2, session.profile().fidelity(), phase);
        Self {
            raisers: [(); 2].map(|()| raiser()),
            sound: [(); 2].map(|()| memory(session.step())),
        }
    }

    /// Raises the samples from a place in the control step on.
    fn raise(&mut self, from: usize, sound: [&[S]; 2]) {
        let ways = self.raisers.iter_mut().zip(&mut self.sound);
        for ((raiser, raised), sound) in ways.zip(sound) {
            raiser.process(sound, &mut raised[2 * from..2 * (from + sound.len())]);
        }
    }

    /// Ends a control step, and tells whether nothing is left.
    fn end_step(&mut self) -> bool {
        let is_silent = self.raisers.end_step();
        if is_silent {
            // The next sound can begin at the second sample of a pair, of which nobody computes the first.
            for sound in &mut self.sound {
                sound.fill(S::ZERO);
            }
        }
        is_silent
    }
}

/// Memory for a control step.
fn memory<S: Sample>(step: ControlStep) -> Box<[S]> {
    vec![S::ZERO; step.samples()].into()
}

/// A [`Piano`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    now: Now,
    /// The rate at which it is computed, and a control step at that.
    rate: SampleRate,
    step: ControlStep,
    /// What there is only at half the rate.
    raised: Option<Raised<S>>,
    /// The sample of the session's control step at which the next stretch begins.
    offset: usize,
    /// How many samples of the session a hammer touches strings that ring.
    touch: u64,
    voices: Voices,
    /// The forces of all notes on the soundboard, and what of them belongs to the sides.
    sounds: Strikes<Sound<S>, S>,
    /// The way across the soundboard, and the board itself, which both of them move.
    crossing: Crossing,
    board: Bank<S, 2>,
    /// The strings that ring along, with dampers and without, and how they are tuned.
    along: Along,
    along_banks: [Bank<S, 1>; 2],
    /// What a change of pedal ends of those with dampers.
    ended: Bank<S, 1>,
    /// The pedal has jumped up, and is not down again.
    is_changing: bool,
    /// Where the pedal was before the last control step, or 0 if that belongs to a change already.
    pedal_before: f64,
    tuned: Tuned,
    air: Air<S>,
    /// Memory for a control step: what is heard in the middle and at the sides, and what comes in.
    heard: [Box<[S]>; 2],
    input: Box<[S]>,
    /// The part of the force that is of notes which a change of pedal ends.
    ending: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// How many samples of the session there are for one that is computed.
    const fn ratio(&self) -> usize {
        if self.raised.is_some() { 2 } else { 1 }
    }

    /// The first sample to compute that is not before a sample of the session, both in the control step.
    const fn place(&self, sample: usize) -> usize {
        sample.div_ceil(self.ratio())
    }

    /// Finds out whether the pedal [changes](WHOLE_PEDAL_CHANGES) in a control step.
    fn change_pedal(&mut self, controls: &Controls<'_, S>) {
        let pedal = controls.parameter(self.places.pedal);
        let has_whole_changes = controls.parameter(self.places.has_whole_changes).now;
        let is_up = pedal.now.0 <= PEDAL_UP;
        // Behind a latency that is no whole number of control steps, a jump takes two of them.
        let was_down = math::max(self.pedal_before, pedal.before.0) >= PEDAL_DOWN;
        self.pedal_before = pedal.before.0;
        if has_whole_changes && is_up && was_down {
            self.pedal_before = 0.0;
            self.is_changing = true;
            for (place, _) in self.voices.sounding() {
                self.sounds.get(place).pedal_up(&self.now);
            }
        } else if self.is_changing && !is_up {
            self.is_changing = false;
            for (place, _) in self.voices.sounding() {
                self.sounds.get(place).pedal_down();
            }
            self.ended.take(&mut self.along_banks[0]);
        }
    }

    /// Does what the events of a sample lead to.
    fn hear(&mut self, chance: Chance, sample: u64, events: &[NoteEvent]) {
        let (now, touch, ratio) = (&self.now, self.touch, self.ratio() as u64);
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.sounds,
            Strikes::level,
            |sounds, action| match action {
                VoiceAction::Start { place, voice } => {
                    let note = voice.note();
                    let pitch = note.pitch(sample).semitones();
                    let chance = chance.of_note(note);
                    let waits = whole(number(now.late) * chance.of(LATE).share());
                    let arrives = sample + ratio * waits as u64;
                    let touches = arrives..arrives + touch;
                    for sound in sounds.iter_mut() {
                        if (sound.pitch - pitch).abs() < 0.5 {
                            sound.strike_again(sample, &touches);
                        }
                    }
                    let off = now.off * (2.0 * chance.of(OFF).share() - 1.0);
                    sounds.begin(place).strike(note, now, sample, waits, off);
                }
                VoiceAction::Release { place, .. } => sounds.get(place).release(),
                VoiceAction::Move { from, to } => sounds.give_way(from, to),
                VoiceAction::Finish { place, .. } => sounds.finish(place),
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
        self.follow(sample, false);
    }

    /// Lets the notes go from a sample to where they are at the end of the control step.
    fn follow(&mut self, sample: u64, is_all: bool) {
        let samples = self.step.samples();
        let end = sample + (samples * self.ratio() - self.offset) as u64;
        let ahead = samples - self.place(self.offset);
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            if is_all || sound.is_behind(voice.note()) {
                sound.follow(voice.note(), &self.now, end, ahead);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls, self.rate);
        self.offset = 0;
        self.change_pedal(controls);
        let tuned = self.now.tuned();
        if tuned != self.tuned {
            self.tuned = tuned;
            for (index, bank) in self.along_banks.iter_mut().enumerate() {
                bank.turn_by(self.along.turns(index, tuned, self.rate));
            }
            self.ended.turn_by(self.along.turns(0, tuned, self.rate));
        }
        let damped = [
            (&mut self.along_banks[0], self.now),
            (&mut self.ended, self.now.with_dampers()),
        ];
        for (bank, now) in damped {
            bank.damp(now.damps() * numbers::ALONG_DAMPED, self.rate);
        }
        self.follow(controls.sample(), true);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            self.offset = piece.offset();
            if !piece.notes().is_empty() {
                self.hear(piece.chance(), piece.sample(), piece.notes());
            }
            let here = self.offset..self.offset + piece.frames();
            let [from, to] = [here.start, here.end].map(|sample| self.place(sample));
            let (frames, step) = (to - from, self.step);
            let ending = &mut self.ending[..frames];
            ending.fill(S::ZERO);
            let ([force, aside], [first, second, silence]) =
                self.sounds
                    .compute(&self.voices, frames, |sound, _, sum, [one, more, most]| {
                        sound.add_rest(sum, [&mut *one, more, most]);
                        if sound.is_ending() {
                            for (ending, one) in ending.iter_mut().zip(&*one) {
                                *ending += *one;
                            }
                        }
                    });
            let input = &mut self.input[..frames];
            let pedal = piece.parameter(self.places.pedal).line(step);
            pedal.write(from, first);
            // What a change ends would otherwise set the strings in motion that ring for the new harmony.
            let lasting = force
                .iter()
                .zip(&*ending)
                .map(|(force, ending)| *force - *ending);
            for ((input, force), pedal) in input.iter_mut().zip(lasting).zip(&*first) {
                *input = force * *pedal;
            }
            let [damped, open] = &mut self.along_banks;
            first.copy_from_slice(force);
            // Behind the strings, so that those that ring already get quieter as well.
            let ringing_along = piece.parameter(self.places.ringing_along).line(step);
            ringing_along.write(from, second);
            damped.add([&*input], |at| second[at], [&mut *force, &mut *aside]);
            open.add([&*first], |at| second[at], [&mut *force, &mut *aside]);
            silence.fill(S::ZERO);
            self.ended
                .add([&*silence], |at| second[at], [&mut *force, &mut *aside]);
            // What is heard of the strings themselves does not cross the soundboard.
            input.copy_from_slice(force);
            self.crossing.process([&mut *force, &mut *aside]);

            let [middle, side] = self.heard.each_mut().map(|heard| &mut heard[..frames]);
            middle.fill(S::ZERO);
            side.fill(S::ZERO);
            self.board
                .add([&*force, &*aside], |_| S::ONE, [&mut *middle, &mut *side]);
            let distance = piece.parameter(self.places.distance).line(step);
            distance.write(from, first);
            self.air
                .process(self.now.seat, input, first, [&mut *middle, &mut *side]);
            // In front of the filter as well, so that they cost half as much.
            let width = piece.parameter(self.places.width).line(step);
            width.write(from, first);
            let level = piece.parameter(self.places.level).line(step);
            level.write(from, second);
            let (sound, lines) = ([&*middle, &*side], [&*first, &*second]);
            let mut output = piece.output(self.output);
            let sides = output.channel_array_mut().expect("it is stereo");
            if let Some(raised) = &mut self.raised {
                spread([&mut *force, &mut *aside], sound, lines);
                raised.raise(from, [&*force, &*aside]);
                for (side, raised) in sides.into_iter().zip(&raised.sound) {
                    side.copy_from_slice(&raised[here.clone()]);
                }
            } else {
                spread(sides, sound, lines);
            }
        }
    }

    fn end_step(&mut self) -> Activity {
        let sounds = self.sounds.end_step(&mut self.voices);
        let [damped, open] = &mut self.along_banks;
        let banks: &mut [&mut dyn Memory] = &mut [damped, open, &mut self.ended, &mut self.board];
        let is_silent = banks.end_step() && (sounds == Activity::Resting);
        if is_silent {
            self.crossing.rest();
            // There is nothing that a change could end.
            (self.is_changing, self.pedal_before) = (false, 0.0);
        }
        self.air.end_step(self.now.seat, is_silent);
        let is_raised = self.raised.as_mut().is_none_or(Raised::end_step);
        activity(is_silent && is_raised)
    }
}

#[cfg(test)]
mod tests {
    use tonemill_core::control::Core;
    use tonemill_core::graph::{Graph, NodeId, NodeSpec};
    use tonemill_core::profile::Profile;
    use tonemill_core::registry::Registry;

    use super::*;

    /// It takes a while and some megabytes to compute one, so it is there once for all of them, also for one
    /// that comes back after the last one has gone.
    #[test]
    fn pianos_share_what_is_computed_of_their_keys() {
        let piano = Piano::default();
        let mut types = Registry::<f32>::new();
        types.insert(piano.clone()).expect("a new name");
        let mut graph = Graph::default();
        graph.nodes.insert(NodeId::new(1), NodeSpec::new(NAME));
        let rate = SampleRate::new(48_000).expect("a valid rate");
        drop(Core::new(Session::new(rate), types).start(&graph));
        let is_there = || -> Instrument<f32> { unreachable!("the piano in the graph has made it") };
        let [grands, tall, _] = &piano.instruments;
        let _grand = grands.get(rate, is_there);
        // Another kind is computed for itself.
        let mut is_made = false;
        tall.get(rate, || is_made = true);
        assert!(is_made);
    }

    /// The quality chooses the rate, unless the setting does. Where half the rate would not hold all
    /// partials, or where there is none, it stays whole.
    #[test]
    fn the_quality_chooses_the_rate_unless_somebody_does() {
        use ComputingRate::{ByQuality, Half, Whole};

        let session = |hz| Session::new(SampleRate::new(hz).expect("a valid rate"));
        let half = |rate: ComputingRate, session: &Session| {
            let half = rate.half(session);
            half.map(|(rate, step)| (rate.hz(), step.samples()))
        };
        for (profile, by_quality) in [
            (Profile::render(), None),
            (Profile::draft(), Some((24_000, 16))),
        ] {
            let session = session(48_000).with_profile(profile);
            assert_eq!(half(ByQuality, &session), by_quality);
            assert_eq!(half(Half, &session), Some((24_000, 16)));
            assert_eq!(half(Whole, &session), None);
        }

        for (hz, expected) in [
            (32_000, None),
            (42_222, None),
            (42_224, Some((21_112, 16))),
            (48_001, None),
            (96_000, Some((48_000, 32))),
        ] {
            assert_eq!(half(Half, &session(hz)), expected, "{hz} Hz");
        }
        let step = ControlStep::new(1).expect("a power of two");
        assert_eq!(half(Half, &session(48_000).with_step(step)), None);
    }
}

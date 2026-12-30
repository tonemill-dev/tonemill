//! A grand piano.

use tonemill_core::node::{
    Activity, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{ControlStep, Layout, NoteEvent, Sample, SampleRate, math};

mod board;
mod four;
mod grand;
#[cfg(feature = "presets")]
mod presets;
mod sound;
mod strings;
mod uneven;

use self::board::{Bank, Crossing};
use self::sound::Sound;
use self::strings::{Along, Grand, Tuned};
use crate::choices::names;
use crate::common::{Library, activity, level, ratio, semitones};
pub use crate::common::{NOTES, OUT};
use crate::strike::{Strike, Strikes, spread};
use crate::tools::{Memory, Playing, Point, VoiceAction, Voices};

/// The name of the type.
pub const NAME: &str = "piano";
/// The setting for how many notes ring at once, from 1 to 64. It begins at 32.
pub const VOICES: Key<u32> = Key::new("voices");
/// The parameter for the pedal that lifts all dampers, from 0 to 1. It begins at 0. In between, the
/// dampers only touch the strings.
pub const SUSTAIN_PEDAL: Key<Ratio> = Key::new("sustain pedal");
/// The parameter for how hard the felt of the hammers is, from 0 to 1, for the notes that start from then
/// on. It begins at 0.5. Soft notes are dark as they are, and change little below half.
pub const HARDNESS: Key<Ratio> = Key::new("hardness");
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
/// The parameter for how much velocity changes level and brightness, from 0 to 1, for the notes that
/// start from then on. It begins at 1.
pub const VELOCITY: Key<Ratio> = Key::new("velocity");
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
    Seat {
        Player: "player",
        Front: "front",
    }
}

impl Seat {
    /// How far the keyboard spreads out, against how one hears it at the keyboard.
    fn span(self) -> f64 {
        match self {
            Self::Player => 1.0,
            // The other way round.
            Self::Front => -grand::FRONT_SPAN,
        }
    }

    /// How far the partials spread, likewise.
    fn spread(self) -> f64 {
        match self {
            Self::Player => 1.0,
            Self::Front => grand::FRONT_SPREAD,
        }
    }
}

/// A grand piano with all its keys, computed from what is known of hammers, strings and soundboards.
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
/// their keys.
#[derive(Debug, Default, Clone)]
pub struct Piano {
    grands: Library,
}

/// The settings of a [`Piano`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
}

impl NodeType for Piano {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Plays a grand piano."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let voices = Description::whole(
            VOICES,
            "How many notes ring at once before the quietest one that has ended makes room.",
            1..=64,
            32,
        )?;
        Ok(Descriptions::settings([voices])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            voices: settings.get(VOICES)?,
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
fn parameters() -> Result<[Description; 15], NodeError> {
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok([
        share(
            SUSTAIN_PEDAL,
            "Lifts the dampers, so that notes ring on after their end.",
            0.0,
        )?,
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
    ])
}

impl<S: Sample> MakeNode<S> for Piano {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step());
        let voices = Voices::new(settings.voices as usize, rate, step);
        let grand = self.grands.get(rate, || Grand::<S>::new(rate));
        let along = Along::new();
        let memory = |()| vec![S::ZERO; step.samples()].into_boxed_slice();
        Ok(Running {
            output: start.place(OUT)?,
            places: Places {
                pedal: start.place(SUSTAIN_PEDAL)?,
                hardness: start.place(HARDNESS)?,
                noise: start.place(NOISE)?,
                decay: start.place(DECAY)?,
                damping: start.place(DAMPING)?,
                ringing_along: start.place(RINGING_ALONG)?,
                tuning: start.place(TUNING)?,
                stretch: start.place(STRETCH)?,
                velocity: start.place(VELOCITY)?,
                pressure: start.place(PRESSURE)?,
                timbre: start.place(TIMBRE)?,
                seat: start.place(SEAT)?,
                distance: start.place(DISTANCE)?,
                width: start.place(WIDTH)?,
                level: start.place(LEVEL)?,
            },
            sounds: Strikes::new(&voices, rate, step, || {
                Sound::new(rate, step, grand.clone())
            }),
            crossing: Crossing::new(rate),
            board: grand.bank.clone(),
            along_banks: along.banks(Tuned::USUAL, rate),
            along,
            tuned: Tuned::USUAL,
            air: Air::new(rate),
            heard: [(); 2].map(memory),
            input: memory(()),
            rate,
            step,
            left: 0,
            now: Now::default(),
            voices,
        })
    }
}

/// The places of the parameters.
#[derive(Debug)]
struct Places {
    pedal: Place<Ratio>,
    hardness: Place<Ratio>,
    noise: Place<Decibels>,
    decay: Place<Plain>,
    damping: Place<Ratio>,
    ringing_along: Place<Decibels>,
    tuning: Place<Semitones>,
    stretch: Place<Semitones>,
    velocity: Place<Ratio>,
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
    hardness: f64,
    noise: f64,
    decay: f64,
    damping: f64,
    tuning: f64,
    stretch: f64,
    velocity: f64,
    pressure: f64,
    timbre: f64,
    seat: Seat,
}

impl Places {
    fn read<S: Sample>(&self, controls: &Controls<'_, S>) -> Now {
        let share = |place| controls.parameter::<Ratio>(place).now.0;
        Now {
            pedal: share(self.pedal),
            hardness: share(self.hardness),
            noise: math::db_to_gain(controls.parameter(self.noise).now.0),
            decay: controls.parameter(self.decay).now.0,
            damping: share(self.damping),
            tuning: controls.parameter(self.tuning).now.0,
            stretch: controls.parameter(self.stretch).now.0,
            velocity: share(self.velocity),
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

    /// How much the dampers do, against what is usual without the pedal.
    fn damps(&self) -> f64 {
        let twice = 2.0 * self.damping;
        let firm = if twice <= 1.0 {
            twice * twice * twice
        } else {
            math::powf(grand::RELEASE_FIRMEST, twice - 1.0)
        };
        let lifted = 1.0 - self.pedal;
        firm * lifted * lifted
    }
}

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
    let follows = follows(grand::CLOSE_FROM, rate);
    let held = (Point::ONE * follows).over(Point::ONE - back * (1.0 - follows));
    (Point::ONE - held) * (math::db_to_gain(grand::CLOSE) * (1.0 - USUAL_DISTANCE))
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
            follow: [grand::CLOSE_FROM, grand::FAR_FROM].map(follow),
            held: [S::ZERO; 3],
            spread: S::ONE,
            turns: follow(TURNS),
        }
    }

    /// Adds what is heard of the strings themselves, and takes away highs and width with the distance.
    fn process(&mut self, seat: Seat, force: &[S], distances: &[S], [middle, side]: [&mut [S]; 2]) {
        let spread = S::from_f64(seat.spread());
        let close = S::from_f64(math::db_to_gain(grand::CLOSE));
        let dull = S::from_f64(1.0 - math::db_to_gain(grand::FAR_DULL));
        let narrow = S::from_f64(1.0 - grand::FAR_WIDTH);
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

/// A [`Piano`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    places: Places,
    now: Now,
    rate: SampleRate,
    step: ControlStep,
    /// How many samples are left of this one.
    left: usize,
    voices: Voices,
    /// The forces of all notes on the soundboard, and what of them belongs to the sides.
    sounds: Strikes<Sound<S>, S>,
    /// The way across the soundboard, and the board itself, which both of them move.
    crossing: Crossing,
    board: Bank<S, 2>,
    /// The strings that ring along, with dampers and without, and how they are tuned.
    along: Along,
    along_banks: [Bank<S, 1>; 2],
    tuned: Tuned,
    air: Air<S>,
    /// Memory for a control step: what is heard in the middle and at the sides, and what comes in.
    heard: [Box<[S]>; 2],
    input: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// Does what the events of a sample lead to.
    fn hear(&mut self, sample: u64, events: &[NoteEvent]) {
        let now = &self.now;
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
                    for sound in sounds.iter_mut() {
                        if (sound.pitch - pitch).abs() < 0.5 {
                            sound.strike_again(sample);
                        }
                    }
                    sounds.begin(place).strike(note, now, sample);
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
        let end = sample + self.left as u64;
        for (place, voice) in self.voices.sounding() {
            let sound = self.sounds.get(place);
            if is_all || sound.is_behind(voice.note()) {
                sound.follow(voice.note(), &self.now, end, self.left);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        self.now = self.places.read(controls);
        self.left = self.step.samples();
        let tuned = self.now.tuned();
        if tuned != self.tuned {
            self.tuned = tuned;
            for (index, bank) in self.along_banks.iter_mut().enumerate() {
                bank.turn_by(self.along.turns(index, tuned, self.rate));
            }
        }
        self.along_banks[0].damp(self.now.damps() * grand::ALONG_DAMPED, self.rate);
        self.follow(controls.sample(), true);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            if !piece.notes().is_empty() {
                self.hear(piece.sample(), piece.notes());
            }
            let frames = piece.frames();
            self.left -= frames;
            let ([force, aside], [first, second, _]) =
                self.sounds
                    .compute(&self.voices, frames, |sound, _, sum, memory| {
                        sound.add_rest(sum, memory);
                    });
            let input = &mut self.input[..frames];
            piece.write_line(piece.parameter(self.places.pedal), first);
            for ((input, force), pedal) in input.iter_mut().zip(&*force).zip(&*first) {
                *input = *force * *pedal;
            }
            let [damped, open] = &mut self.along_banks;
            first.copy_from_slice(force);
            // Behind the strings, so that those that ring already get quieter as well.
            piece.write_line(piece.parameter(self.places.ringing_along), second);
            damped.add([&*input], |at| second[at], [&mut *force, &mut *aside]);
            open.add([&*first], |at| second[at], [&mut *force, &mut *aside]);
            // What is heard of the strings themselves does not cross the soundboard.
            input.copy_from_slice(force);
            self.crossing.process([&mut *force, &mut *aside]);

            let [middle, side] = self.heard.each_mut().map(|heard| &mut heard[..frames]);
            middle.fill(S::ZERO);
            side.fill(S::ZERO);
            self.board
                .add([&*force, &*aside], |_| S::ONE, [&mut *middle, &mut *side]);
            piece.write_line(piece.parameter(self.places.distance), first);
            self.air
                .process(self.now.seat, input, first, [&mut *middle, &mut *side]);
            piece.write_line(piece.parameter(self.places.width), first);
            piece.write_line(piece.parameter(self.places.level), second);
            let mut output = piece.output(self.output);
            let sides = output.channel_array_mut().expect("it is stereo");
            spread(sides, [&*middle, &*side], [&*first, &*second]);
        }
    }

    fn end_step(&mut self) -> Activity {
        let sounds = self.sounds.end_step(&mut self.voices);
        let [damped, open] = &mut self.along_banks;
        let banks: &mut [&mut dyn Memory] = &mut [damped, open, &mut self.board];
        let is_silent = banks.end_step() && (sounds == Activity::Resting);
        if is_silent {
            self.crossing.rest();
        }
        self.air.end_step(self.now.seat, is_silent);
        activity(is_silent)
    }
}

#[cfg(test)]
mod tests {
    use tonemill_core::control::Core;
    use tonemill_core::graph::{Graph, NodeId, NodeSpec};
    use tonemill_core::registry::Registry;

    use super::*;

    /// It takes a while and some megabytes to compute one, so it is there once for all of them.
    #[test]
    fn pianos_share_what_is_computed_of_their_keys() {
        let piano = Piano::default();
        let mut types = Registry::<f32>::new();
        types.insert(piano.clone()).expect("a new name");
        let mut graph = Graph::default();
        graph.nodes.insert(NodeId::new(1), NodeSpec::new(NAME));
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let _sides = Core::new(Session::new(rate), types).start(&graph);
        let is_there = || -> Grand<f32> { unreachable!("the piano in the graph has made it") };
        let _grand = piano.grands.get(rate, is_there);
    }
}

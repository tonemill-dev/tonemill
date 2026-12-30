//! An effect that lets held notes ring out of any sound.
//!
//! Noise becomes a wind harp, and drums or a voice play chords. Here is a harp in the wind, whose
//! notes come and go slowly:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Ratio, Seconds};
//! # use tonemill_nodes::resonators;
//! let harp = NodeSpec::new(resonators::NAME)
//!     .with_value(resonators::DECAY, Seconds(12.0))
//!     .with_value(resonators::RELEASE, Seconds(6.0))
//!     .with_value(resonators::FIFTH, Ratio(0.6));
//! ```
//!
//! If nothing but plain noise is to go in, [`tuned_noise`](crate::tuned_noise) makes its own. It costs less,
//! stays equally loud, and can also be a breath.

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Ratio, Seconds};
use tonemill_core::{ControlStep, NoteEvent, Sample, math};

mod ring;

use self::ring::{Pace, Ring, Shared, levels};
use crate::common::{Gliding, activity, hold, mix, ratio, steps_per_second};
pub use crate::common::{IN, NOTES, OUT};
use crate::tools::{Memory, Playing, Tail, VoiceAction, Voices, whole};

/// The name of the type.
pub const NAME: &str = "resonators";
/// The setting for how many notes ring at once, from 1 to 64. It begins at 16.
pub const VOICES: Key<u32> = Key::new("voices");

/// The parameter for the time in which a held note falls by 60 dB once nothing comes in, from 0.1 to
/// 60 seconds. It begins at 3.
///
/// The longer it is, the narrower are the resonances. Noise in a narrow band swells and fades, always
/// about as far, but the slower the narrower the band is. So a short decay flutters, and with about 8
/// seconds the notes come and go as in a wind harp. Below about 0.3 seconds, tones that lie close together
/// sound rough.
pub const DECAY: Key<Seconds> = Key::new("decay");
/// The parameter for the time in which a note falls by 60 dB after its end, from 0.01 to 60 seconds. It
/// begins at 1. It is never longer than the [`DECAY`].
///
/// A note that has ended hears nothing any more.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// The parameter for how much of one, two and three octaves above each note rings along, from 0 to 1.
/// It begins at 0.7.
pub const OCTAVES: Key<Ratio> = Key::new("octaves");
/// The parameter for how much of the fifth above the first two octaves of each note rings along, from
/// 0 to 1. It begins at 0.3.
pub const FIFTH: Key<Ratio> = Key::new("fifth");
/// The parameter for how the [`OCTAVES`] and the [`FIFTH`] compare to the note itself, from 0 to 1. At
/// 0 each octave is 12 dB weaker than the one below, at 0.5, where it begins, 3 dB, and at 1 it is 6 dB
/// stronger. A note keeps its loudness, unless its octaves get too high to be heard.
pub const BRIGHTNESS: Key<Ratio> = Key::new("brightness");
/// The parameter for how far the resonances spread between left and right, from 0 to 1. It begins at
/// 0.5. With 0, everything rings where it comes in. In mono it does nothing.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for how much of the result rings. The rest is the sound as it came. It begins at 1,
/// where only the notes are heard.
///
/// That suits noise, or a send. On a mix with other parts, about 0.3 lets the notes ring behind them, and
/// from about 0.6 on they cover them.
pub const MIX: Key<Ratio> = Key::new("mix");

/// The least time in seconds in which the mix goes from 0 to 1. A leap within a control step would
/// tick.
const LEAP: f64 = 0.01;

/// Lets held notes ring out of the sound that comes in: each opens narrow resonances at its pitch, its
/// octaves and its fifth.
///
/// A resonance raises a tone at its pitch far more than noise. So each one is held down to the loudness of
/// what comes in near its pitch. A steady tone at the pitch comes out louder than it went in, whatever the
/// decay, and one that is slightly out of tune nearly as loud. White noise comes out much quieter, and the
/// more so the longer the [`DECAY`], as only a small part of it is near the pitch. Where nothing but noise
/// goes in, a gain behind the node makes up for that. A chord gets about as loud as its loudest note,
/// but notes that share a resonance, such as octaves, add up there. The velocity of a note sets its level
/// against the others.
///
/// What plays far from the pitch leaves a note alone. A louder sound with partials within a few semitones
/// of it, or a wider range for low notes, lets the note swell. When everything stops, a note falls by the decay, and while something goes
/// on within a few semitones, it falls more slowly.
///
/// Each channel rings from its own sound, but a note is held down by as much in all of them, so that it
/// stays where it is. A tone on the left also makes quieter what the same note rings on the right. A
/// channel for low effects, as in 5.1, is not heard and does not ring.
///
/// It is neutral with a [`MIX`] of 0: every bit passes. There is no latency.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Resonators;

/// The settings of [`Resonators`].
#[derive(Debug, Clone)]
pub struct Settings {
    voices: u32,
}

impl NodeType for Resonators {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Lets the notes that are held ring out of any sound."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        Ok(Descriptions::settings([Description::whole(
            VOICES,
            "How many notes can ring at once, after which older ones give way to new ones.",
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
            .with_audio_input(IN, "The sound that makes the notes ring.", Channels::OfNode)
            .with_note_input(NOTES, "The notes that ring while they are held.")
            .with_audio_output(
                OUT,
                "The ringing notes, with as much of the original as the mix leaves.",
                Channels::OfNode,
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }
}

fn parameters() -> Result<[Description; 7], NodeError> {
    let time = |key, text, shortest, default| -> Result<Description, NodeError> {
        let range = Seconds(shortest)..=Seconds(60.0);
        let time = Description::number(key, text, range, Seconds(default))?;
        Ok(time.logarithmic()?.in_steps_of(Seconds(0.01))?)
    };
    let share = |key, text, default| ratio(key, text, [0.0, 1.0], default);
    Ok([
        time(
            DECAY,
            "How long a held note rings on after the sound that made it ring.",
            0.1,
            3.0,
        )?,
        time(
            RELEASE,
            "How long a note rings on after its end, but no longer than the decay.",
            0.01,
            1.0,
        )?,
        share(
            OCTAVES,
            "More lets the octaves above each note ring along.",
            0.7,
        )?,
        share(
            FIFTH,
            "More lets the fifth above the octaves of each note ring along, as in a wind harp.",
            0.3,
        )?,
        share(
            BRIGHTNESS,
            "More brings octaves and fifths forward, the higher the more, and less leaves the \
             notes dark.",
            0.5,
        )?,
        share(
            WIDTH,
            "More spreads the resonances between left and right, and at 0 they ring where the \
             sound is.",
            0.5,
        )?,
        share(
            MIX,
            "More brings the ringing notes forward and the original back: on a mix, they ring \
             behind the rest at about 0.3, and at 1 only the notes are left.",
            1.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Resonators {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let (rate, step) = (start.session().rate(), start.session().step());
        let channels = start.layout(IN)?.channels().iter().enumerate();
        let ringing = channels.filter(|(_, channel)| !channel.is_for_low_effects());
        let (seats, sides): (Vec<_>, Vec<_>) = ringing
            .map(|(seat, channel)| (seat, channel.side()))
            .unzip();
        let voices = Voices::new(settings.voices as usize, rate, step);
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            times: [start.place(DECAY)?, start.place(RELEASE)?],
            shares: [
                start.place(OCTAVES)?,
                start.place(FIFTH)?,
                start.place(BRIGHTNESS)?,
                start.place(WIDTH)?,
                start.place(MIX)?,
            ],
            step,
            pace: Pace::new(rate, step),
            mix: Gliding::default(),
            shared: Shared::default(),
            is_silent: true,
            is_passing: false,
            rings: vec![Ring::new(sides); voices.places()].into(),
            tails: vec![Tail::new(rate); seats.len()].into(),
            seats: seats.into(),
            voices,
            memory: vec![S::ZERO; step.samples()].into(),
        })
    }
}

/// [`Resonators`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    times: [Place<Seconds>; 2],
    shares: [Place<Ratio>; 5],
    step: ControlStep,
    pace: Pace,
    mix: Gliding,
    shared: Shared,
    /// Whether nothing at all is left of any sound.
    is_silent: bool,
    /// Whether anything came in during this control step, also where nothing rings.
    is_passing: bool,
    voices: Voices,
    /// What rings in the place of each voice.
    rings: Box<[Ring]>,
    /// The channels that ring, by their places in the layout.
    seats: Box<[usize]>,
    /// The ends of notes that lost their place in a flood, one for each of these channels.
    tails: Box<[Tail<S>]>,
    /// Memory for a control step.
    memory: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// Does what the events before a sample of the control step lead to. A bend follows with the next
    /// step, and so does the faster fall of a note that has ended.
    fn hear(&mut self, events: &[NoteEvent], sample: u64, first: usize) {
        self.voices.hear(
            sample,
            events,
            Playing::default(),
            &mut self.rings,
            |rings, place| rings[place].loudness(),
            |rings, action| match action {
                VoiceAction::Start { place, voice } => {
                    let pitch = voice.first_pitch();
                    rings[place].start(pitch.semitones(), voice.note().velocity().get());
                    rings[place].go_on(pitch.hertz(), &self.shared, &self.pace);
                }
                VoiceAction::Release { place, .. } => rings[place].is_held = false,
                VoiceAction::Move { from, to } => {
                    rings.swap(from, to);
                    rings[to].is_held = false;
                    rings[to].gives_way = true;
                }
                VoiceAction::Finish { place, .. } => {
                    let samples = whole(Voices::FADE_SECONDS * self.pace.rate);
                    rings[place].finish(first, samples);
                    for (channel, tail) in self.tails.iter_mut().enumerate() {
                        for later in (0..samples).step_by(self.memory.len()) {
                            let samples = self.memory.len().min(samples - later);
                            let sound = &mut self.memory[..samples];
                            sound.fill(S::ZERO);
                            rings[place].add_to(channel, &[], later, sound);
                            tail.add(later, sound);
                        }
                    }
                }
                // There is no legato.
                VoiceAction::Continue { .. } => {}
            },
        );
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let [decay, release] = self.times.map(|place| controls.parameter(place).now.0);
        let shares = self.shares.map(|place| controls.parameter(place).now.0);
        let [octaves, fifth, brightness, width, mix] = shares;
        // Without any sound left nothing can tick. It also makes no difference then whether the core
        // left the node out while a parameter moved.
        let most = (!self.is_silent).then(|| 1.0 / (LEAP * steps_per_second(controls.session())));
        self.mix.begin(mix, most);

        // As the powers of all notes add up, a chord gets no louder than the loudest one of them.
        let rings = self.voices.sounding().map(|(place, _)| &self.rings[place]);
        let (all, most) = rings
            .map(Ring::loudness)
            .fold((0.0, 0.0), |(all, most), power| {
                (all + power, math::max(most, power))
            });
        let crowd = math::min((most / all).sqrt(), 1.0);
        // Each note follows them in the same way, so that a leap begins without a corner either.
        let wanted = levels(octaves, fifth, brightness);
        let before = self.shared.levels;
        let glide = |lane| {
            self.pace
                .following
                .go(before[lane], wanted[lane], self.is_silent)
        };
        self.shared = Shared {
            decay,
            release,
            width,
            levels: std::array::from_fn(glide),
            crowd: self
                .pace
                .following
                .go(self.shared.crowd, crowd, self.is_silent),
        };

        let end = controls.sample() + self.step.samples() as u64;
        for (place, voice) in self.voices.sounding() {
            self.rings[place].go_on(voice.pitch(end).hertz(), &self.shared, &self.pace);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let first = piece.offset();
            self.hear(piece.notes(), piece.sample(), first);

            let input = piece.input(self.input);
            let mut samples = input.channels().flatten();
            self.is_passing |= samples.any(|sample| *sample != S::ZERO);

            let mut output = piece.output(self.output);
            output.silence();
            for ((channel, seat), tail) in self.seats.iter().enumerate().zip(&mut self.tails) {
                let (Some(input), Some(output)) = (input.channel(*seat), output.channel_mut(*seat))
                else {
                    continue;
                };
                for (place, _) in self.voices.sounding() {
                    self.rings[place].add_to(channel, input, first, output);
                }
                tail.add_to(output);
            }
            let memory = &mut self.memory[..input.frames()];
            mix(input, &mut output, self.mix, self.step, first, memory);
            hold(&mut output);
        }
    }

    fn end_step(&mut self) -> Activity {
        let mut is_silent = self.tails.end_step();
        is_silent &= !std::mem::take(&mut self.is_passing);
        self.voices.end_step_with(|place| {
            let ring = &mut self.rings[place];
            let is_over = ring.end_step(&self.pace);
            is_silent &= is_over;
            // One that is held rings again with the next sound.
            is_over && !ring.is_held
        });
        self.is_silent = is_silent;
        activity(is_silent)
    }
}

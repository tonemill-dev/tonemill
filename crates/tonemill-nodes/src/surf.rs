//! Surf close by: waves that boom, roar and spray, and then run up the beach and drain.
//!
//! No note starts it. It sounds as soon as it is in a graph, and [`LEVEL`] fades it in and out, by hand, by
//! a curve, or by an [envelope](crate::control::Envelope) that follows notes. Here are long and heavy waves:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Ratio, Seconds};
//! # use tonemill_nodes::surf;
//! let heavy = NodeSpec::new(surf::NAME)
//!     .with_value(surf::WAVE_TIME, Seconds(13.0))
//!     .with_value(surf::SIZE, Ratio(0.8))
//!     .with_value(surf::CRASH_TIME, Seconds(2.0));
//! ```
//!
//! For a surf further away, the waves of the node [`noise`](crate::noise) cost less. They are one noise that
//! gets louder and brighter, without a boom and a wash of their own.

mod bands;
mod breakers;
#[cfg(feature = "presets")]
mod presets;

use tonemill_core::node::{
    AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Ratio, Seconds};
use tonemill_core::{Layout, Sample, math};

use self::bands::{Bands, Powers};
use self::breakers::{Breakers, Kind, SHORTEST};
pub use crate::common::OUT;
use crate::common::{level, ratio, seconds, steps_per_second};

/// The name of the type.
pub const NAME: &str = "surf";

/// The parameter for the time from one wave to the next, from 4 to 60 seconds. It begins at 9. Two
/// waves come up to a third closer or further apart than that, in uneven sets of about seven.
pub const WAVE_TIME: Key<Seconds> = Key::new("wave time");
/// The parameter for how large the waves are, from 0 to 1. It begins at 0.5.
///
/// Large ones are deeper and darker, and take longer to fade. How loud they are is a matter of the
/// [`LEVEL`].
pub const SIZE: Key<Ratio> = Key::new("size");
/// The parameter for how long a wave breaks, from its first piece to its last one, from 0.5 to 3 seconds. It
/// begins at 1.
///
/// A wave that breaks all at once is a short and loud crash. One that breaks piece by piece rolls.
pub const CRASH_TIME: Key<Seconds> = Key::new("crash time");
/// The parameter for how far away the waves break, from 0 to 1. It begins at 0.5.
///
/// These are about 10, 30 and 80 metres. From further away a crash has fewer highs, and comes from all around.
pub const DISTANCE: Key<Ratio> = Key::new("distance");
/// The parameter for how far a wave moves while it breaks, from 0 to 1, where it begins.
///
/// Chance says for each wave whether it comes closer, and gets louder and brighter, or goes away. At 1 the
/// far end is up to four times as far away as the near one, and at 0 every wave stays where it is.
pub const DISTANCE_MOVEMENT: Key<Ratio> = Key::new("distance movement");
/// The parameter for how far a wave goes from one side to the other while it breaks, from 0, where it begins
/// and all waves are in the middle, to 1. Chance says to which side.
pub const SIDE_MOVEMENT: Key<Ratio> = Key::new("side movement");
/// The parameter for how loud the water is that runs up the beach after a wave and drains, from silence to 12
/// dB. It begins at 0.
pub const WASH: Key<Decibels> = Key::new("wash");
/// The parameter for how loud the surf along the rest of the coast is, from silence to 12 dB. It begins at 0.
/// It sounds without a pause, and moves only a little.
pub const FAR_SURF: Key<Decibels> = Key::new("far surf");
/// The parameter for how much left and right differ, from 0 to 1, where it begins.
///
/// Even at 1 the lows have much in common, so that they are as strong in mono, and so does a crash close by.
/// How far waves go to one side is a matter of [`SIDE_MOVEMENT`].
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for the level, from silence to 12 dB. It begins at 0, which leaves room for the loudest waves.
/// Small ones close by that go from one side to the other need about 2 dB less to stay below full scale.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The gain at a [`LEVEL`] of 0 dB. It leaves room for the loudest waves, which are far above the mean.
const LOUDNESS: Decibels = Decibels(-10.0);

/// Surf close by.
///
/// A wave keeps what the parameters say when it begins, as a note does. Only [`WAVE_TIME`],
/// [`FAR_SURF`], [`WIDTH`] and [`LEVEL`] act at once.
///
/// Two of them in a graph have nothing in common, and neither do two seeds. Waves of the same time only keep
/// the same pace. While waves are heard, it costs two to three times as much as between them.
///
/// It takes no input that could wake it, so it never rests. While its level is silence it hardly costs
/// anything, and the waves go on unheard.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Surf;

impl NodeType for Surf {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Makes the surf of a beach, wave after wave, without any notes."
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_output(
                OUT,
                "The surf, in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }
}

fn parameters() -> Result<[Description; 10], NodeError> {
    Ok([
        seconds(
            WAVE_TIME,
            "The time from one wave to the next, which are never evenly spaced.",
            [SHORTEST, 60.0],
            0.1,
            9.0,
        )?,
        ratio(
            SIZE,
            "How large the waves are: large ones are deeper and darker, and take longer to fade.",
            [0.0, 1.0],
            0.5,
        )?,
        seconds(
            CRASH_TIME,
            "How long a wave breaks, from one short crash to a long roll.",
            [0.5, 3.0],
            0.01,
            1.0,
        )?,
        ratio(
            DISTANCE,
            "How far away the waves break: from further away they are duller, and come from all around.",
            [0.0, 1.0],
            0.5,
        )?,
        ratio(
            DISTANCE_MOVEMENT,
            "How far each wave comes closer or goes away while it breaks, as chance says.",
            [0.0, 1.0],
            1.0,
        )?,
        ratio(
            SIDE_MOVEMENT,
            "How far each wave goes from one side to the other while it breaks, to the left or to the right.",
            [0.0, 1.0],
            0.0,
        )?,
        level(
            WASH,
            "How loud the water is that runs up the beach after a wave and drains.",
            12.0,
            0.0,
        )?,
        level(
            FAR_SURF,
            "How loud the surf along the rest of the coast is, which never pauses.",
            12.0,
            0.0,
        )?,
        ratio(
            WIDTH,
            "How much the noise of the surf differs between left and right, from the middle to all around.",
            [0.0, 1.0],
            1.0,
        )?,
        level(LEVEL, "How loud the surf is.", 12.0, 0.0)?,
    ])
}

impl<S: Sample> MakeNode<S> for Surf {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        Ok(Running {
            output: start.place(OUT)?,
            wave_time: start.place(WAVE_TIME)?,
            crash_time: start.place(CRASH_TIME)?,
            size: start.place(SIZE)?,
            distance: start.place(DISTANCE)?,
            distance_movement: start.place(DISTANCE_MOVEMENT)?,
            side_movement: start.place(SIDE_MOVEMENT)?,
            wash: start.place(WASH)?,
            far_surf: start.place(FAR_SURF)?,
            width: start.place(WIDTH)?,
            level: start.place(LEVEL)?,
            step_seconds: 1.0 / steps_per_second(session),
            breakers: Breakers::new(),
            bands: Bands::<S>::new(session.rate(), session.step()),
        })
    }
}

/// A [`Surf`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    wave_time: Place<Seconds>,
    crash_time: Place<Seconds>,
    size: Place<Ratio>,
    distance: Place<Ratio>,
    distance_movement: Place<Ratio>,
    side_movement: Place<Ratio>,
    wash: Place<Decibels>,
    far_surf: Place<Decibels>,
    width: Place<Ratio>,
    level: Place<Decibels>,
    /// The length of a control step.
    step_seconds: f64,
    breakers: Breakers,
    bands: Bands<S>,
}

/// What the chance of the node is for.
const NOISE: u64 = 0;
const WAVES: u64 = 1;

/// How many metres a [`DISTANCE`] stands for.
fn metres(distance: f64) -> f64 {
    const MIDDLE: f64 = 28.0;
    /// From the shortest to the longest one.
    const OCTAVES: f64 = 3.0;

    MIDDLE * math::exp2(OCTAVES * (distance - 0.5))
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let ratio = |place: Place<Ratio>| controls.parameter(place).now.0;
        let gain = |place: Place<Decibels>| math::db_to_gain(controls.parameter(place).now.0);
        let kind = || Kind {
            size: ratio(self.size),
            crash: controls.parameter(self.crash_time).now.0,
            distance: metres(ratio(self.distance)),
            movement: ratio(self.distance_movement),
            sideways: ratio(self.side_movement),
            wash: gain(self.wash),
        };
        let time = controls.parameter(self.wave_time).map(|time| time.0);
        let chance = controls.chance().of(WAVES);
        self.breakers.begin(chance, time, self.step_seconds, kind);

        let level = math::db_to_gain(controls.parameter(self.level).now.0 + LOUDNESS.0);
        let powers = if level > 0.0 {
            self.breakers.powers(chance, gain(self.far_surf))
        } else {
            Powers::default()
        };
        self.bands.begin(&powers, level, ratio(self.width));
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // An output that nobody asks for is silent.
        if self.bands.is_silent() {
            return;
        }
        let (chance, sample, first) = (
            stretch.chance().of(NOISE),
            stretch.sample(),
            stretch.offset(),
        );
        if let Some(sides) = stretch.output(self.output).channel_array_mut() {
            self.bands.process(chance, sample, first, sides);
        }
    }
}

//! Noise that lasts: wind, surf, a waterfall, or the air of a room.
//!
//! No note starts it. It sounds as soon as it is in a graph, and [`LEVEL`] fades it in and out, by hand, by
//! a curve, or by an [envelope](crate::control::Envelope) that follows notes. Here is a wind far away:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::{Hertz, Ratio, Seconds};
//! # use tonemill_nodes::noise;
//! let wind = NodeSpec::new(noise::NAME)
//!     .with_value(noise::HIGH_CUT, Hertz(500.0))
//!     .with_value(noise::MOVEMENT, Ratio(0.8))
//!     .with_value(noise::MOVEMENT_TIME, Seconds(40.0));
//! ```

mod gusts;
#[cfg(feature = "presets")]
mod presets;

use tonemill_core::node::{
    AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Seconds};
use tonemill_core::{Layout, Sample, math};

use self::gusts::{Gusts, Kind, Strength};
pub use crate::common::OUT;
use crate::common::{level, ratio, share_of_step, steps_per_second, toward_hertz};
use crate::tools::{MovingNoise, Swings, Tint};

/// The name of the type.
pub const NAME: &str = "noise";

/// The parameter for how much stronger each octave is than the one below, in each hertz, from -6 to 0 dB.
/// It begins at -4.5.
///
/// At 0 the noise is white, at -3 pink, and at -6 brown. The slope begins at 12 Hz.
pub const COLOUR: Key<Decibels> = Key::new("colour");
/// The parameter for the frequency below which the noise gets weaker, by 6 dB with each octave against what
/// its colour says, from 20 to 2,000 Hz. It begins at 40.
pub const LOW_CUT: Key<Hertz> = Key::new("low cut");
/// The parameter for the frequency above which the noise falls, by 6 dB with each octave more than its
/// colour says, from 100 to 40,000 Hz. It begins at 1,500. At the end it takes nothing away that is heard.
pub const HIGH_CUT: Key<Hertz> = Key::new("high cut");
/// The parameter for how much left and right differ, from 0 to 1, where it begins.
///
/// At 1 the highs of both sides have nothing in common. Below 200 Hz they have the more, the lower they
/// are, so that the lows are as strong in mono.
pub const WIDTH: Key<Ratio> = Key::new("width");
/// The parameter for how far the colour of each part of the noise moves by itself, from 0 to 1. It begins at
/// 0.3.
///
/// Eight parts, each with one and a half octaves, get darker and brighter at a pace of their own. At 1 the
/// [`COLOUR`] of each goes 3 dB down and up, but never beyond white and brown.
pub const MOVEMENT: Key<Ratio> = Key::new("movement");
/// The parameter for how long a part takes to get darker, brighter, and back, from 1 to 300 seconds. It
/// begins at 20. One part takes up to twice as long as another.
pub const MOVEMENT_TIME: Key<Seconds> = Key::new("movement time");
/// The parameter for how much louder a strong gust is than a lull, from 0, where it begins, to 40 dB.
///
/// 6 dB are a steady breeze, 15 a wind in trees, and 25 a storm. From 30 on the wind nearly fades out between
/// two gusts. They come by chance, long ones with short ones upon them.
///
/// The level is the mean, so this makes the noise about as loud over time. The strongest gusts are far above
/// it, so deep ones need a lower [`LEVEL`] to stay below full scale.
pub const GUST_DEPTH: Key<Decibels> = Key::new("gust depth");
/// The parameter for how long the longest gusts take, or the time from one wave to the next, from 2 to 120
/// seconds. It begins at 15. In open land they take longer than among trees and houses, and in a strong wind
/// less than in a weak one.
pub const GUST_TIME: Key<Seconds> = Key::new("gust time");
/// The parameter for how many gusts come at once, within about a second, from 0, where it begins, to 1. Then
/// there is one in about every [`GUST_TIME`]. They stand out where the wind is weak at that moment, and fade
/// slowly. At a depth of more than 20 dB one can startle.
pub const SUDDEN_GUSTS: Key<Ratio> = Key::new("sudden gusts");
/// The parameter for how much further a strong gust opens the [`HIGH_CUT`] than a lull does, from 0 to 6
/// octaves. It begins at 2. At 0 a gust is only louder, as in dry leaves. In needles, wires and surf it is
/// brighter too. Below a [`GUST_DEPTH`] of 2 dB it opens less far.
pub const GUSTS_TO_HIGH_CUT: Key<Octaves> = Key::new("gusts to high cut");
/// The parameter for how far the gusts come as waves on a shore do, from 0, where it begins, to 1.
///
/// Waves break one after the other in uneven sets, fast to come and slow to go, and some brighter than others.
pub const WAVES: Key<Ratio> = Key::new("waves");
/// The parameter for how much the gusts and waves differ between left and right, from 0, where it begins and
/// they come everywhere at once, to 1, where each reaches one side a little before the other and short
/// gusts blow on one side only. [`WIDTH`] is that of the noise itself.
pub const GUST_WIDTH: Key<Ratio> = Key::new("gust width");
/// The parameter for the level, from silence to 12 dB. It begins at 0, where the noise is about as loud as a
/// note of an instrument.
pub const LEVEL: Key<Decibels> = Key::new("level");

/// The loudness at a [`LEVEL`] of 0 dB, against a sine of 1 kHz at full scale.
const LOUDNESS: Decibels = Decibels(-20.0);

/// Noise that lasts and slowly changes.
///
/// It is equally loud whatever its colour, its cuts, its width and its movement are, so each of them only
/// changes how it sounds. Gusts and waves make it louder and softer, but not in the mean. So nothing but
/// [`LEVEL`] is a volume. Loudness is estimated as in ITU-R BS.1770, up to 20 kHz.
/// The more of the noise is low, the higher are its peaks.
///
/// Two of them in a graph have nothing in common, and neither do two seeds. Waves of the same time only
/// keep the same pace.
///
/// It takes no input that could wake it, so it never rests. While its level is silence it hardly costs
/// anything.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Noise;

impl NodeType for Noise {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Makes noise that lasts, such as wind, surf or a waterfall, without any notes."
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
                "The noise, in stereo.",
                Channels::Fixed(Layout::stereo()),
            )
            .with_parameters(Descriptions::parameters(parameters()?)?))
    }
}

fn parameters() -> Result<[Description; 13], NodeError> {
    let colour = Description::number(
        COLOUR,
        "How much stronger each octave is than the one below: 0 hisses as white noise, -3 is pink, and -6 \
         rumbles as brown noise.",
        Decibels(-6.0)..=Decibels(0.0),
        Decibels(-4.5),
    )?;
    let cut = |key, text, [low, high]: [f64; 2], default| -> Result<Description, NodeError> {
        let cut = Description::number(key, text, Hertz(low)..=Hertz(high), Hertz(default))?;
        Ok(cut.logarithmic()?.in_steps_of(Hertz(1.0))?)
    };
    let time = Description::number(
        MOVEMENT_TIME,
        "How long a part of the noise takes to get darker, brighter and back.",
        Seconds(1.0)..=Seconds(300.0),
        Seconds(20.0),
    )?;
    let gusts = Description::number(
        GUST_DEPTH,
        "How much louder strong gusts are than lulls, from steady air to a storm.",
        Decibels(0.0)..=Decibels(40.0),
        Decibels(0.0),
    )?;
    let gust_time = Description::number(
        GUST_TIME,
        "How long gusts take, or the time from one wave to the next.",
        Seconds(2.0)..=Seconds(120.0),
        Seconds(15.0),
    )?;
    let opens = Description::number(
        GUSTS_TO_HIGH_CUT,
        "How much brighter strong gusts are than lulls, as in needles, wires or surf.",
        Octaves(0.0)..=Octaves(6.0),
        Octaves(2.0),
    )?;
    Ok([
        colour.in_steps_of(Decibels(0.1))?,
        cut(
            LOW_CUT,
            "Below this frequency the noise gets softer, which takes away rumble.",
            [20.0, 2_000.0],
            40.0,
        )?,
        cut(
            HIGH_CUT,
            "Above this frequency the noise gets softer still, as if it came from further away.",
            [100.0, 40_000.0],
            1_500.0,
        )?,
        ratio(
            WIDTH,
            "How much the noise differs between left and right, from the middle to all around.",
            [0.0, 1.0],
            1.0,
        )?,
        ratio(
            MOVEMENT,
            "How far the noise gets darker and brighter by itself, a little for air and a lot for wind.",
            [0.0, 1.0],
            0.3,
        )?,
        time.logarithmic()?.in_steps_of(Seconds(0.1))?,
        gusts.in_steps_of(Decibels(0.1))?,
        gust_time.logarithmic()?.in_steps_of(Seconds(0.1))?,
        ratio(
            SUDDEN_GUSTS,
            "How many gusts come at once, where the others rise slowly.",
            [0.0, 1.0],
            0.0,
        )?,
        opens.in_steps_of(Octaves(0.01))?,
        ratio(
            WAVES,
            "From gusts of wind by chance to waves that break one after the other.",
            [0.0, 1.0],
            0.0,
        )?,
        ratio(
            GUST_WIDTH,
            "How much gusts and waves differ between left and right, from everywhere at once to one side \
             after the other.",
            [0.0, 1.0],
            0.0,
        )?,
        level(
            LEVEL,
            "How loud the noise is, whatever its colour.",
            12.0,
            0.0,
        )?,
    ])
}

impl<S: Sample> MakeNode<S> for Noise {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        Ok(Running {
            output: start.place(OUT)?,
            colour: start.place(COLOUR)?,
            cuts: [start.place(LOW_CUT)?, start.place(HIGH_CUT)?],
            cuts_at: [0.0; 2],
            width: start.place(WIDTH)?,
            movement: start.place(MOVEMENT)?,
            movement_time: start.place(MOVEMENT_TIME)?,
            level: start.place(LEVEL)?,
            depth: start.place(GUST_DEPTH)?,
            gust_time: start.place(GUST_TIME)?,
            opens: start.place(GUSTS_TO_HIGH_CUT)?,
            sudden: start.place(SUDDEN_GUSTS)?,
            waves: start.place(WAVES)?,
            gust_width: start.place(GUST_WIDTH)?,
            gusts: Gusts::default(),
            strength: Strength::default(),
            gains: [0.0; 2],
            step_seconds: 1.0 / steps_per_second(session),
            share_of_step: share_of_step(session.rate(), session.step()),
            swings: Swings::default(),
            noise: MovingNoise::<S>::new(session.rate(), session.step()),
        })
    }
}

/// A [`Noise`] in a graph.
#[derive(Debug)]
struct Running<S> {
    output: Place<AudioOutput>,
    colour: Place<Decibels>,
    cuts: [Place<Hertz>; 2],
    /// Where they are at the end of the control step, in hertz.
    cuts_at: [f64; 2],
    width: Place<Ratio>,
    movement: Place<Ratio>,
    movement_time: Place<Seconds>,
    level: Place<Decibels>,
    depth: Place<Decibels>,
    gust_time: Place<Seconds>,
    opens: Place<Octaves>,
    sudden: Place<Ratio>,
    waves: Place<Ratio>,
    gust_width: Place<Ratio>,
    gusts: Gusts,
    /// How strong they were heard at the end of the control step.
    strength: Strength,
    /// What the gusts do to the level of each side at the end of the control step.
    gains: [f64; 2],
    /// The length of a control step.
    step_seconds: f64,
    share_of_step: f64,
    swings: Swings,
    noise: MovingNoise<S>,
}

/// By how many decibels the mean power is above that of the middle, if the level swings by so many decibels
/// around it, in gusts or so far in waves.
fn more(depth: f64, waves: f64) -> f64 {
    /// A tenth of the logarithm of ten, by half, as for swings without bounds.
    const HALF: f64 = 0.115_129_254_649_702_3;
    /// Deeper swings feel that no gust is stronger than about two.
    const BOUND: f64 = 6.5;
    /// By how much less it is in waves, whose crests are more alike.
    const WAVES: f64 = 0.3;

    let round = math::min(depth, BOUND);
    let gusts = HALF * round * (round + 2.0 * (depth - round));
    gusts * (1.0 - WAVES * waves)
}

/// How narrow a cut by 6 dB with each octave is.
const SOFT: f64 = 0.5;

/// What the chance of the node is for.
const NOISE: u64 = 0;
const SWINGS: u64 = 1;
const GUST: u64 = 2;

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let time = controls.parameter(self.movement_time);
        self.swings
            .begin(time.map(|time| time.0), self.step_seconds);

        let time = controls.parameter(self.gust_time);
        self.gusts.begin(time.map(|time| time.0), self.step_seconds);

        let level = controls.parameter(self.level);
        let gains = [level.before, level.now].map(|level| math::db_to_gain(level.0 + LOUDNESS.0));
        if gains.iter().all(|gain| *gain == 0.0) {
            self.noise.rest();
            return;
        }
        let is_silent = self.noise.is_silent();
        let width = controls.parameter(self.width).now.0;
        let before = self.gains;
        let mut opens = 1.0;
        let depth = controls.parameter(self.depth);
        if depth.now.0 > 0.0 {
            let [waves, apart, sudden] = [self.waves, self.gust_width, self.sudden]
                .map(|place| controls.parameter(place).now.0);
            let kind = Kind {
                waves,
                apart,
                sudden,
            };
            let strength = self.gusts.strength(controls.chance().of(GUST), kind);
            let is_heard = !is_silent && depth.before.0 > 0.0;
            self.strength = if is_heard {
                strength.after(self.strength, self.step_seconds)
            } else {
                strength
            };
            // From a lull to a strong gust it is a way of 4.
            let depth = 0.25 * depth.now.0;
            let sides = self.strength.sides;
            self.gains =
                sides.map(|strength| math::db_to_gain(depth * strength - more(depth, waves)));
            // Gusts that are hardly heard hardly open it, so that they can begin from nothing.
            let far = 0.25 * controls.parameter(self.opens).now.0 * math::min(2.0 * depth, 1.0);
            opens = math::exp2(far * self.strength.highs);
        } else {
            self.gains = [1.0; 2];
        }

        let fall = controls.parameter(self.colour).now.0 / -6.0;
        let movement = controls.parameter(self.movement).now.0;
        let chance = controls.chance().of(SWINGS);
        let falls = std::array::from_fn(|part| {
            let swing = 0.5 * movement * self.swings.value(part, chance);
            math::clamp(fall + swing, 0.0, 1.0)
        });
        // A cut that opened at once would let out much more until the gain has followed.
        let opens = [1.0, opens];
        for ((cut, place), opens) in self.cuts_at.iter_mut().zip(self.cuts).zip(opens) {
            let wanted = controls.parameter(place).now.0 * opens;
            *cut = if is_silent {
                wanted
            } else {
                toward_hertz(*cut, wanted, SOFT, self.share_of_step)
            };
        }
        let tint = Tint {
            falls,
            cuts: self.cuts_at,
            width,
        };
        let before = if is_silent { self.gains } else { before };
        let sides = [before, self.gains];
        let gains = std::array::from_fn(|end| sides[end].map(|side| gains[end] * side));
        self.noise.begin(&tint, gains);
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        // An output that nobody asks for is silent.
        if self.noise.is_silent() {
            return;
        }
        let (chance, sample, first) = (
            stretch.chance().of(NOISE),
            stretch.sample(),
            stretch.offset(),
        );
        if let Some(sides) = stretch.output(self.output).channel_array_mut() {
            self.noise.process(chance, sample, first, sides);
        }
    }
}

#[cfg(test)]
mod tests {
    use tonemill_core::chance::Chance;
    use tonemill_core::parameter::Reading;

    use super::*;

    /// In the mean over so many hours that chance has no part in it.
    #[test]
    fn gusts_and_waves_of_any_depth_are_as_loud_as_still_air() {
        for waves in [0.0, 0.25, 0.5, 1.0] {
            let kind = Kind {
                waves,
                apart: 0.0,
                sudden: 0.0,
            };
            let time = Reading {
                before: 10.0,
                now: 10.0,
            };
            let mut strengths = Vec::new();
            for seed in 0..100 {
                let mut gusts = Gusts::default();
                for _ in 0..3_000 {
                    gusts.begin(time, 0.2);
                    strengths.push(gusts.strength(Chance::new(seed), kind).sides[0]);
                }
            }
            for decibels in [8.0, 20.0, 40.0] {
                let depth = 0.25 * decibels;
                let gains = strengths
                    .iter()
                    .map(|strength| math::db_to_gain(depth * strength - more(depth, waves)));
                let power = gains.map(|gain| gain * gain).sum::<f64>() / 300_000.0;
                let mean = 10.0 * math::log10(power);
                assert!(mean.abs() < 2.0, "{decibels}, {waves}: {mean} dB");
            }
        }
    }
}

//! An effect that raises and lowers parts of the spectrum.
//!
//! Each parameter is there once for each band. [`Key::at`] says for which one, counted from 0:
//!
//! ```
//! # use tonemill_core::graph::NodeSpec;
//! # use tonemill_core::unit::Decibels;
//! # use tonemill_nodes::equalizer;
//! let spec = NodeSpec::new(equalizer::NAME).with_value(equalizer::GAIN.at(2), Decibels(3.0));
//! ```

#[cfg(feature = "presets")]
mod presets;

use std::f64::consts::FRAC_1_SQRT_2;

use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, Controls, MakeNode, Node, NodeDescription,
    NodeError, NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Choice, Description, DescriptionError, Descriptions, Key, Values};
use tonemill_core::unit::{Decibels, Hertz, Plain, Seconds, Semitones};
use tonemill_core::{AudioBuffer, AudioMut, ControlStep, Line, Sample, math};

pub use crate::common::{IN, OUT};
use crate::common::{
    Steering, activity, count, hold, is_zero, samples, share_of_step, steps_per_second,
    toward_hertz,
};
use crate::dynamics::{Follower, MEAN_TIME, Pace, Threshold, kept};
use crate::tools::{
    self, Filter, FilterKind, MeanLevel, Memory, MovingBand, ResponseLine, process_in_turn,
};

/// The name of the type.
pub const NAME: &str = "equalizer";
/// Another sound that bands can listen to, in any layout.
pub const SIDECHAIN: Key<AudioInput> = Key::new("sidechain");
/// The setting for the number of bands, from 1 to 32. It begins at 4.
pub const BANDS: Key<u32> = Key::new("bands");

/// Whether a band does anything. It begins switched on.
pub const ON: Key<bool> = Key::new("on");
/// What a band does. The first one begins as a low shelf, the last one as a high shelf, and all
/// between them as bells, as does a single one.
pub const KIND: Key<Kind> = Key::new("kind");
/// The frequency of a band, from 10 Hz to 40 kHz. The bands begin evenly spread from 100 Hz to
/// 10 kHz, and a single one at 1 kHz.
pub const FREQUENCY: Key<Hertz> = Key::new("frequency");
/// The gain of a bell or a shelf, from -18 to 18 dB. It begins at 0.
pub const GAIN: Key<Decibels> = Key::new("gain");
/// How narrow a bell is, or how much a cut or a shelf bends up at its frequency, from 0.1 to 10. It
/// begins at the square root of a half, which has no bump.
///
/// A shelf goes no further than 2, whatever stands here. There it swings beyond its ends: one of 6 dB
/// reaches 8.7 dB on one side of its frequency, and -2.8 dB on the other. The highest values suit a
/// bell that takes away a single tone. At 10, one of -6 dB still takes 2.6 dB from the next semitone.
pub const Q: Key<Plain> = Key::new("q");
/// The level in decibels from which on a bell or a shelf reacts, from -80 to 0. It begins at -24.
/// It is that of the sound which the band raises or lowers, in the loudest channel but those for low
/// effects, where a sine at full scale has 0.
pub const THRESHOLD: Key<Decibels> = Key::new("threshold");
/// How a band reacts above its threshold, from 0.5 to 20. Above 1 it lowers its gain, so that
/// one decibel comes out for so many more that come in. Below 1 it raises it. It begins at 1, where
/// it does not react.
pub const RATIO: Key<Plain> = Key::new("ratio");
/// The most by which a band reacts, from 0 to 36 dB. It begins at 36, which is the most that its gain
/// and its reaction do together.
pub const RANGE: Key<Decibels> = Key::new("range");
/// The time in which 63% of a reaction is reached, from 1 to 500 ms. It begins at 10 ms.
pub const ATTACK: Key<Seconds> = Key::new("attack");
/// The time in which 63% of it is gone, from 10 ms to 5 s. It begins at 150 ms.
pub const RELEASE: Key<Seconds> = Key::new("release");
/// Whether a band reacts to the [`SIDECHAIN`] and not to the sound itself. It begins switched off,
/// also where something is connected there.
pub const EXTERNAL: Key<bool> = Key::new("external");

/// The width of the bend around a threshold, in decibels.
const KNEE: f64 = 6.0;
/// The time in which a band is switched on or off, or gets another kind.
const FADE: Seconds = Seconds(0.01);
/// The lowest tone whose level stands still, in hertz. A band that follows the swing of a lower one
/// adds harmonics to it.
const LOWEST_TONE: f64 = 20.0;
/// The most that a gain and a reaction do together, in decibels.
const HIGHEST_GAIN: f64 = 36.0;
/// The highest `q` at which shelves come close to their analog models.
const HIGHEST_Q_OF_SHELF: f64 = 2.0;

/// What a band does.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// Raises or lowers what lies around its frequency.
    #[default]
    Bell,
    /// Raises or lowers what lies below its frequency, where half of the decibels are reached.
    LowShelf,
    /// Raises or lowers what lies above it.
    HighShelf,
    /// Takes away what lies below its frequency, by 12 dB for each octave.
    LowCut12,
    /// The same by 24 dB. This and the high cut are two filters each, whose errors add up. From
    /// 44.1 kHz on, both aim for about 0.5 dB from the analog curve up to 20 kHz for a [`Q`] from
    /// 0.3 to 2, where they let more than -24 dB through.
    LowCut24,
    /// Takes away what lies above its frequency, by 12 dB for each octave.
    HighCut12,
    /// The same by 24 dB.
    HighCut24,
}

impl Choice for Kind {
    const ALL: &'static [Self] = &[
        Self::Bell,
        Self::LowShelf,
        Self::HighShelf,
        Self::LowCut12,
        Self::LowCut24,
        Self::HighCut12,
        Self::HighCut24,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Bell => "bell",
            Self::LowShelf => "low shelf",
            Self::HighShelf => "high shelf",
            Self::LowCut12 => "low cut 12 dB",
            Self::LowCut24 => "low cut 24 dB",
            Self::HighCut12 => "high cut 12 dB",
            Self::HighCut24 => "high cut 24 dB",
        }
    }
}

/// Raises and lowers parts of the spectrum with bells, shelves and cuts, one after the other. Its
/// curves are those of analog filters, at every sample rate.
///
/// It is neutral as long as no band is a cut and all gains are 0 dB, as at first: every bit
/// passes, without a latency.
///
/// A bell or a shelf can react to level. It then listens to the part of the sound that it changes,
/// as it came into the equalizer, or to another sound. Its gain follows by one control step later.
/// The harmonics that this adds to a single tone from 20 Hz up stay below -75 dB with the attack and
/// the release at their defaults, and below -48 dB with the shortest ones, in *draft* as in *render*.
/// That is a tone of 20 Hz at 192 kHz, with the highest `q` and ratio. At 48 kHz and with the `q` at
/// its default, they stay below -89 and -60 dB. Tones that sound together get more, as with every
/// effect whose gain moves that fast.
///
/// Bands move without clicks. One that is switched, or gets another kind, fades for 10 ms, while the
/// old and the new one run side by side. One whose
/// values leap goes there as fast as sound can follow. For ten octaves it takes about 50 ms at 48 kHz,
/// and about 0.2 seconds with the highest `q`. It goes so far in each control step, so it takes longer
/// where the [usual](ControlStep::for_rate) one is longer, as at 32 kHz by half, and in a session with
/// longer ones than usual. Shorter ones change nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Equalizer;

/// The settings of an [`Equalizer`].
#[derive(Debug, Clone)]
pub struct Settings {
    bands: u32,
}

/// What the kind of a band is at first, out of so many.
const fn first_kind(band: u32, bands: u32) -> Kind {
    if bands == 1 {
        Kind::Bell
    } else if band == 0 {
        Kind::LowShelf
    } else if band == bands - 1 {
        Kind::HighShelf
    } else {
        Kind::Bell
    }
}

fn first_frequency(band: u32, bands: u32) -> Hertz {
    if bands == 1 {
        return Hertz(1_000.0);
    }
    let part = f64::from(band) / f64::from(bands - 1);
    Hertz(100.0 * math::powf(100.0, part))
}

/// What each of so many bands does to the sound.
fn of_curve(bands: u32) -> Result<[Description; 5], DescriptionError> {
    let kinds = (0..bands).map(|band| first_kind(band, bands));
    let frequencies = (0..bands).map(|band| first_frequency(band, bands));
    Ok([
        Description::switch(ON, "When off, the band leaves the sound as it is.", true)
            .repeated(bands),
        Description::choice(
            KIND,
            "A bell changes what is around the frequency, a shelf changes all on one side of it, \
             and a cut removes one side.",
            Kind::default(),
        )?
        .repeated_with(kinds)?,
        Description::number(
            FREQUENCY,
            "Where in the spectrum the band works, from bass to treble.",
            Hertz(10.0)..=Hertz(40_000.0),
            Hertz(1_000.0),
        )?
        .logarithmic()?
        // Fine enough for a narrow bell.
        .in_steps_of(Semitones(0.1))?
        .repeated_with(frequencies)?,
        Description::number(
            GAIN,
            "Above 0 the band makes its part louder, and below 0 quieter, while cuts ignore this.",
            Decibels(-18.0)..=Decibels(18.0),
            Decibels(0.0),
        )?
        .in_steps_of(Decibels(0.1))?
        .repeated(bands),
        Description::number(
            Q,
            "More makes a bell narrower, and gives a shelf or a cut a bump at its edge.",
            Plain(0.1)..=Plain(10.0),
            Plain(FRAC_1_SQRT_2),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.01))?
        .repeated(bands),
    ])
}

/// How each of so many bands reacts to level.
fn of_reaction(bands: u32) -> Result<[Description; 6], DescriptionError> {
    let time = |key, text, from, to, default| {
        Description::number(key, text, Seconds(from)..=Seconds(to), Seconds(default))?
            .logarithmic()?
            .in_steps_of(Seconds(0.001))
    };
    let all = [
        Description::number(
            THRESHOLD,
            "The band reacts when its part of the sound is louder than this, so less makes it \
             react more often.",
            Decibels(-80.0)..=Decibels(0.0),
            Decibels(-24.0),
        )?
        .in_steps_of(Decibels(0.1))?,
        Description::number(
            RATIO,
            "Above 1 loud sound is held down, below 1 it is pushed up, and at 1 the band does not \
             react.",
            Plain(0.5)..=Plain(20.0),
            Plain(1.0),
        )?
        .logarithmic()?
        .in_steps_of(Plain(0.1))?,
        Description::number(
            RANGE,
            "How far the band can go at most when it reacts.",
            Decibels(0.0)..=Decibels(HIGHEST_GAIN),
            Decibels(HIGHEST_GAIN),
        )?
        .in_steps_of(Decibels(0.1))?,
        time(
            ATTACK,
            "How long the band takes to react when the sound gets loud.",
            0.001,
            0.5,
            0.01,
        )?,
        time(
            RELEASE,
            "How long the band takes to go back when the sound gets quieter.",
            0.01,
            5.0,
            0.15,
        )?,
        Description::switch(
            EXTERNAL,
            "When on, the band reacts to the sidechain instead of the sound itself.",
            false,
        ),
    ];
    Ok(all.map(|one| one.repeated(bands)))
}

impl NodeType for Equalizer {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Makes parts of the spectrum louder or quieter, from bass to treble."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let bands = Description::whole(
            BANDS,
            "How many parts of the spectrum can be changed, each with controls of its own.",
            1..=32,
            4,
        )?;
        Ok(Descriptions::settings([bands])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            bands: settings.get(BANDS)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let bands = settings.bands;
        let parameters = of_curve(bands)?.into_iter().chain(of_reaction(bands)?);
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound to shape.", Channels::OfNode)
            .with_audio_input(
                SIDECHAIN,
                "Another sound to which bands can react.",
                Channels::Own,
            )
            .with_audio_output(OUT, "The shaped sound.", Channels::OfNode)
            .with_parameters(Descriptions::parameters(parameters)?))
    }

    #[cfg(feature = "presets")]
    fn presets(&self) -> Vec<tonemill_core::preset::Preset> {
        presets::presets()
    }
}

impl<S: Sample> MakeNode<S> for Equalizer {
    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let channels = count(start, IN)?;
        let steering = Steering::new(start, SIDECHAIN)?;
        let listened = steering.channels();
        let step = session.step().samples();
        let fade = samples(FADE, session.rate()).div_ceil(step);
        let band = |band| -> Result<Band, NodeError> {
            Ok(Band {
                parameters: Parameters::new(start, band)?,
                stages: [0, 1].map(|_| Stage::pair(session, channels)),
                ear: Ear::new(session, listened),
                follower: Follower::default(),
                fade: Fade {
                    kinds: [None; 2],
                    to: 0,
                    faded: fade.max(1),
                    steps: fade.max(1),
                },
                shares: [1.0; 2],
                shape: Shape {
                    hertz: 1_000.0,
                    q: 1.0,
                    gain: 0.0,
                },
            })
        };
        Ok(Running {
            input: start.place(IN)?,
            steering,
            output: start.place(OUT)?,
            bands: (0..settings.bands).map(band).collect::<Result<_, _>>()?,
            most: Most::new(session),
            is_settled: false,
            is_sound_silent: true,
            is_input_zero: true,
            heard: AudioBuffer::new(listened, step),
            old: AudioBuffer::new(channels, step),
            levels: vec![S::ZERO; step].into(),
        })
    }
}

/// An [`Equalizer`] in a graph.
#[derive(Debug)]
struct Running<S> {
    input: Place<AudioInput>,
    steering: Steering,
    output: Place<AudioOutput>,
    bands: Box<[Band]>,
    most: Most,
    /// Whether all bands stay as they are until something moves them.
    is_settled: bool,
    /// Whether nothing of the sound is left: silence came in for a whole control step, and no filter
    /// that it goes through rings.
    is_sound_silent: bool,
    /// Whether only zeros came in so far in this control step.
    is_input_zero: bool,
    /// For a stretch: what a band listens to, the sound with its old kind, and a level.
    heard: AudioBuffer<S>,
    old: AudioBuffer<S>,
    levels: Box<[S]>,
}

impl<S: Sample> Node<S> for Running<S> {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        if self.is_settled && controls.are_still() {
            return;
        }
        self.is_settled = true;
        for band in &mut self.bands {
            self.is_settled &= band.begin(controls, &self.most, self.is_sound_silent);
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (first, frames) = (stretch.offset(), stretch.frames());
        let step = stretch.session().step();
        for band in self.bands.iter_mut().filter(|band| band.ear.kind.is_some()) {
            let is_external = stretch.parameter(band.parameters.external).now;
            let mut heard = self.heard.write(0..frames);
            self.steering.listen(stretch, is_external, &mut heard);
            band.ear
                .listen(heard, first, step, &mut self.levels[..frames]);
        }
        // An earlier stretch of this control step can have left something in the filters.
        let is_silent = self.is_sound_silent && self.is_input_zero;
        if !is_silent || !stretch.is_silent(self.input) {
            let input = stretch.input(self.input);
            self.is_input_zero &= is_zero(input);
            let mut output = stretch.output(self.output);
            for (output, input) in output.channels_mut().zip(input.channels()) {
                output.copy_from_slice(input);
            }
            // Those that do not fade go through the sound together.
            for bands in self.bands.split_inclusive_mut(Band::is_fading) {
                let steady = bands.iter().take_while(|band| !band.is_fading()).count();
                let (steady, fading) = bands.split_at_mut(steady);
                let stages = steady
                    .iter_mut()
                    .flat_map(|band| &mut band.stages[band.fade.to]);
                process_in_turn(stages.filter_map(Stage::used), first, &mut output);
                for band in fading {
                    let old = self.old.write(0..frames);
                    band.fade_over(&mut output, first, step, old, &mut self.levels[..frames]);
                }
            }
            hold(&mut output);
        }
    }

    fn go_on_from(&mut self, old: &Self) {
        for (own, old) in self.bands.iter_mut().zip(&old.bands) {
            // It holds the reaction until the ear has found the level again, which takes milliseconds. A
            // band that does not react forgets it at once.
            own.follower.go_on_from(&old.follower);
        }
    }

    fn end_step(&mut self) -> Activity {
        self.is_sound_silent = std::mem::replace(&mut self.is_input_zero, true);
        let mut are_levels_silent = true;
        for band in &mut self.bands {
            self.is_sound_silent &= band.stages.as_flattened_mut().end_step();
            let level: &mut [&mut dyn Memory] = &mut [&mut band.ear, &mut band.follower];
            are_levels_silent &= level.end_step();
        }
        activity(self.is_sound_silent && are_levels_silent)
    }
}

#[derive(Debug)]
struct Parameters {
    on: Place<bool>,
    kind: Place<Kind>,
    frequency: Place<Hertz>,
    gain: Place<Decibels>,
    q: Place<Plain>,
    threshold: Place<Decibels>,
    ratio: Place<Plain>,
    range: Place<Decibels>,
    attack: Place<Seconds>,
    release: Place<Seconds>,
    external: Place<bool>,
}

impl Parameters {
    fn new(start: &Start<'_>, band: u32) -> Result<Self, NodeError> {
        Ok(Self {
            on: start.place(ON.at(band))?,
            kind: start.place(KIND.at(band))?,
            frequency: start.place(FREQUENCY.at(band))?,
            gain: start.place(GAIN.at(band))?,
            q: start.place(Q.at(band))?,
            threshold: start.place(THRESHOLD.at(band))?,
            ratio: start.place(RATIO.at(band))?,
            range: start.place(RANGE.at(band))?,
            attack: start.place(ATTACK.at(band))?,
            release: start.place(RELEASE.at(band))?,
            external: start.place(EXTERNAL.at(band))?,
        })
    }
}

#[derive(Debug)]
struct Band {
    parameters: Parameters,
    /// The filters of both kinds of its fade. Only steeper cuts need the second one of a pair.
    stages: [[Stage; 2]; 2],
    ear: Ear,
    follower: Follower,
    fade: Fade,
    /// How much is heard of the kind to which it fades, at the end of the step before, and of this
    /// one.
    shares: [f64; 2],
    shape: Shape,
}

/// Where a band is at the end of a control step, whatever its kind is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    hertz: f64,
    q: f64,
    gain: f64,
}

/// How far a band goes in a control step.
#[derive(Debug, Clone, Copy)]
struct Most {
    share_of_step: f64,
    /// A factor, and decibels.
    q: f64,
    gain: f64,
}

impl Most {
    fn new(session: &Session) -> Self {
        let share_of_step = share_of_step(session.rate(), session.step());
        Self {
            share_of_step,
            q: math::powf(1.06, share_of_step),
            gain: 3.0 * share_of_step,
        }
    }
}

impl Shape {
    /// Goes toward another one as far as sound can follow within a control step.
    ///
    /// All limits hold ticks as low as that of [`toward_hertz`] does. A gain moves by up to 3 dB, as
    /// one of a [`gain`](crate::basic::gain) does that is sent there quickly.
    fn toward(self, other: Self, most: &Most) -> Self {
        Self {
            hertz: toward_hertz(self.hertz, other.hertz, self.q, most.share_of_step),
            q: math::clamp(other.q, self.q / most.q, self.q * most.q),
            gain: math::clamp(other.gain, self.gain - most.gain, self.gain + most.gain),
        }
    }

    /// What each stage of a kind does. Only steeper cuts have a second one.
    fn stages(self, kind: Kind) -> [Option<tools::Band>; 2] {
        let band = |kind, q| {
            Some(tools::Band {
                kind,
                hertz: self.hertz,
                q,
                gain: self.gain,
            })
        };
        let of_shelf = math::min(self.q, HIGHEST_Q_OF_SHELF);
        // Two pairs of poles as in a Butterworth filter. What the `q` of the band adds goes to both
        // of them alike.
        let steep = |kind| {
            let more = (self.q / FRAC_1_SQRT_2).sqrt();
            [0.541_196_1, 1.306_562_96].map(|q| band(kind, q * more))
        };
        match kind {
            Kind::Bell => [band(FilterKind::Bell, self.q), None],
            Kind::LowShelf => [band(FilterKind::LowShelf, of_shelf), None],
            Kind::HighShelf => [band(FilterKind::HighShelf, of_shelf), None],
            Kind::LowCut12 => [band(FilterKind::LowCut, self.q), None],
            Kind::HighCut12 => [band(FilterKind::HighCut, self.q), None],
            Kind::LowCut24 => steep(FilterKind::LowCut),
            Kind::HighCut24 => steep(FilterKind::HighCut),
        }
    }
}

/// How a band gets another kind. While it is switched off it has none, and the sound just passes.
///
/// No values lie between two kinds. So the old and the new one run side by side for a while, and one
/// fades into the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fade {
    kinds: [Option<Kind>; 2],
    /// Which of them is the new one.
    to: usize,
    /// Control steps out of so many. At the end, only the new one is left.
    faded: usize,
    steps: usize,
}

impl Fade {
    /// Turns toward a kind, and tells whether it is a new one, and not that from which the fade
    /// comes. Something else has to wait until the fade is over.
    fn turn(&mut self, wanted: Option<Kind>) -> bool {
        let old = 1 - self.to;
        let is_over = self.faded == self.steps;
        if wanted == self.kinds[self.to] || !(is_over || wanted == self.kinds[old]) {
            return false;
        }
        self.kinds[old] = wanted;
        self.to = old;
        self.faded = self.steps - self.faded;
        is_over
    }

    /// Goes on by a control step, and gives the share of the new one before and after it.
    fn next(&mut self) -> [f64; 2] {
        let before = self.share();
        self.faded = (self.faded + 1).min(self.steps);
        [before, self.share()]
    }

    /// Goes to the end at once.
    fn jump(&mut self, wanted: Option<Kind>) {
        self.kinds[self.to] = wanted;
        self.faded = self.steps;
    }

    #[expect(clippy::cast_precision_loss, reason = "a fade has few steps")]
    fn share(self) -> f64 {
        self.faded as f64 / self.steps as f64
    }
}

impl Band {
    /// Works out where a control step goes.
    ///
    /// Without any sound left, nothing has to fade. It also makes no difference then whether the
    /// core left the node out while it was silent and a parameter moved.
    ///
    /// Tells whether it has arrived where its parameters lead, and stays there while they do not move.
    fn begin<S: Sample>(
        &mut self,
        controls: &Controls<'_, S>,
        most: &Most,
        is_sound_silent: bool,
    ) -> bool {
        let parameters = &self.parameters;
        let is_on = controls.parameter(parameters.on).now;
        let wanted = is_on.then(|| controls.parameter(parameters.kind).now);
        if is_sound_silent {
            self.fade.jump(wanted);
            self.stages.as_flattened_mut().reset();
        } else if self.fade.turn(wanted) {
            self.stages[self.fade.to].reset();
        }
        self.shares = self.fade.next();
        let new = self.fade.kinds[self.fade.to];
        // Unless it is gone already.
        let old = self.fade.kinds[1 - self.fade.to].filter(|_| self.shares[0] < 1.0);

        // How many decibels are taken away for each one above the threshold.
        let slope = 1.0 - 1.0 / controls.parameter(parameters.ratio).now.0;
        // A cut has no gain that could react.
        let reacts = |kind: &Kind| slope != 0.0 && Ear::bands(*kind, self.shape).is_some();
        self.ear.open([new, old].into_iter().flatten().find(reacts));
        let reaction = if self.ear.kind.is_some() {
            let threshold = Threshold {
                level: controls.parameter(parameters.threshold).now.0,
                knee: KNEE,
            };
            let rate = steps_per_second(controls.session());
            let pace = Pace {
                attack: kept(controls.parameter(parameters.attack).now.0, rate),
                release: kept(controls.parameter(parameters.release).now.0, rate),
                slow: None,
            };
            let Decibels(range) = controls.parameter(parameters.range).now;
            // What lies beyond the range is not even asked for, so nothing of it has to be let go
            // before the release is heard.
            let excess = math::min(threshold.excess(self.ear.power), range / slope.abs());
            let excess = self.follower.follow(excess, &pace);
            math::clamp(-slope * excess, -range, range)
        } else {
            self.follower.reset();
            0.0
        };

        let gain = controls.parameter(parameters.gain).now.0 + reaction;
        let wanted = Shape {
            hertz: controls.parameter(parameters.frequency).now.0,
            q: controls.parameter(parameters.q).now.0,
            gain: math::clamp(gain, -HIGHEST_GAIN, HIGHEST_GAIN),
        };
        let was_heard = old.is_some() || (new.is_some() && self.shares[0] > 0.0);
        let before = if is_sound_silent || !was_heard {
            wanted
        } else {
            self.shape
        };
        self.shape = before.toward(wanted, most);
        for (index, stages) in self.stages.iter_mut().enumerate() {
            let kind = if index == self.fade.to { new } else { old };
            let ways = |shape: Shape| kind.map_or([None; 2], |kind| shape.stages(kind));
            for (stage, way) in stages
                .iter_mut()
                .zip(ways(before).into_iter().zip(ways(self.shape)))
            {
                stage.begin(way);
            }
        }
        self.ear.begin([before, self.shape]);
        // One that listens moves with what it hears.
        self.shares[0] >= 1.0 && before == self.shape && self.ear.kind.is_none()
    }

    /// Whether it still fades from one kind to another in this control step.
    fn is_fading(&self) -> bool {
        self.shares[0] < 1.0
    }

    /// Changes the sound of a stretch while it fades. The stretch begins at sample `first` of a
    /// control step of `step` samples. The rest is memory for it.
    fn fade_over<S: Sample>(
        &mut self,
        output: &mut AudioMut<'_, S>,
        first: usize,
        step: ControlStep,
        mut old: AudioMut<'_, S>,
        shares: &mut [S],
    ) {
        for (old, output) in old.channels_mut().zip(output.channels_mut()) {
            old.copy_from_slice(output);
        }
        let to = self.fade.to;
        let from = self.stages[1 - to].iter_mut();
        process_in_turn(from.filter_map(Stage::used), first, &mut old);
        let to = self.stages[to].iter_mut();
        process_in_turn(to.filter_map(Stage::used), first, output);
        let [before, now] = self.shares.map(S::from_f64);
        Line::new(before, now, step).write(first, shares);
        for (old, output) in old.channels_mut().zip(output.channels_mut()) {
            for ((sample, old), share) in output.iter_mut().zip(old).zip(&*shares) {
                *sample = *old + (*sample - *old) * *share;
            }
        }
    }
}

/// A filter whose band can move.
#[derive(Debug)]
struct Stage {
    is_used: bool,
    band: MovingBand,
    filter: Filter,
}

impl Stage {
    fn new(session: &Session, channels: usize) -> Self {
        let nothing = tools::Band {
            kind: FilterKind::Bell,
            hertz: 1_000.0,
            q: 1.0,
            gain: 0.0,
        };
        Self {
            is_used: false,
            band: MovingBand::new(nothing, session.rate(), session.step()),
            filter: Filter::new(channels),
        }
    }

    fn pair(session: &Session, channels: usize) -> [Self; 2] {
        [Self::new(session, channels), Self::new(session, channels)]
    }

    /// Begins a control step in which its band goes from one to another, if there is one at all.
    fn begin(&mut self, way: (Option<tools::Band>, Option<tools::Band>)) {
        self.is_used = false;
        if let (Some(before), Some(now)) = way {
            self.is_used = true;
            self.band.begin(before, now);
        }
    }

    /// The filter and how it moves, if there is anything to do.
    fn used(&mut self) -> Option<(&mut Filter, &ResponseLine)> {
        self.is_used.then(|| (&mut self.filter, self.band.line()))
    }
}

impl Memory for Stage {
    fn reset(&mut self) {
        self.filter.reset();
    }

    /// What is left of a kind that has gone does not count, as it is never heard again.
    fn end_step(&mut self) -> bool {
        !self.is_used || self.filter.end_step()
    }
}

/// Finds the level of the part of a sound that a band changes.
#[derive(Debug)]
struct Ear {
    /// The kind of the band, if it reacts at all.
    kind: Option<Kind>,
    /// They let only that part through. That of a shelf needs only one.
    stages: [Stage; 2],
    /// What takes away again by how much they raise the frequency of the band, at the end of the
    /// step before, and of this one.
    scales: [f64; 2],
    level: MeanLevel,
    /// The level at the end of the latest stretch.
    power: f64,
}

impl Ear {
    fn new(session: &Session, channels: usize) -> Self {
        Self {
            kind: None,
            stages: Stage::pair(session, channels),
            scales: [1.0; 2],
            level: MeanLevel::new(channels, session.rate(), MEAN_TIME, LOWEST_TONE),
            power: 0.0,
        }
    }

    /// The filters for a kind that has a gain, and what takes away how much they raise its frequency.
    fn bands(kind: Kind, shape: Shape) -> Option<([Option<tools::Band>; 2], f64)> {
        let band = |kind, q| {
            Some(tools::Band {
                kind,
                hertz: shape.hertz,
                q,
                gain: 0.0,
            })
        };
        match kind {
            // Both together let the frequency itself through at the square of `q`.
            Kind::Bell => Some((
                [FilterKind::LowCut, FilterKind::HighCut].map(|kind| band(kind, shape.q)),
                1.0 / (shape.q * shape.q),
            )),
            Kind::LowShelf => Some(([band(FilterKind::HighCut, FRAC_1_SQRT_2), None], 1.0)),
            Kind::HighShelf => Some(([band(FilterKind::LowCut, FRAC_1_SQRT_2), None], 1.0)),
            Kind::LowCut12 | Kind::LowCut24 | Kind::HighCut12 | Kind::HighCut24 => None,
        }
    }

    /// Opens it for a kind, or closes it. Once closed it forgets everything.
    fn open(&mut self, kind: Option<Kind>) {
        if kind == self.kind {
            return;
        }
        self.kind = kind;
        if kind.is_some() {
            // What rings in the filters of one kind is far too loud for those of another one.
            self.stages.reset();
        } else {
            self.reset();
        }
    }

    /// Begins a control step in which the band goes from one shape to another.
    fn begin(&mut self, shapes: [Shape; 2]) {
        let [before, now] = shapes.map(|shape| Self::bands(self.kind?, shape));
        if let (Some((before, scale_before)), Some((now, scale))) = (before, now) {
            self.scales = [scale_before, scale];
            for (stage, way) in self.stages.iter_mut().zip(before.into_iter().zip(now)) {
                stage.begin(way);
            }
        }
    }

    /// Hears a stretch, which begins at sample `first` of a control step of `step` samples. It changes
    /// what it has `heard`, and `levels` is memory for it.
    fn listen<S: Sample>(
        &mut self,
        mut heard: AudioMut<'_, S>,
        first: usize,
        step: ControlStep,
        levels: &mut [S],
    ) {
        let stages = self.stages.iter_mut().filter_map(Stage::used);
        process_in_turn(stages, first, &mut heard);
        // Those of a shelf raise nothing.
        if self.kind == Some(Kind::Bell) {
            let [before, now] = self.scales.map(S::from_f64);
            Line::new(before, now, step).write(first, levels);
            for heard in heard.channels_mut() {
                for (sample, scale) in heard.iter_mut().zip(&*levels) {
                    *sample *= *scale;
                }
            }
        }
        let heard = heard.channels_mut().map(|heard| &*heard);
        self.level.process(heard, levels);
        self.power = levels[levels.len() - 1].into();
    }
}

impl Memory for Ear {
    fn reset(&mut self) {
        self.stages.reset();
        self.level.reset();
        self.power = 0.0;
    }

    fn end_step(&mut self) -> bool {
        if self.kind.is_none() {
            // It has forgotten everything.
            return true;
        }
        let is_silent = self.stages.end_step() & self.level.end_step();
        if is_silent {
            self.power = 0.0;
        }
        is_silent
    }
}

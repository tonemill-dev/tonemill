//! The parameters: the numbers at both ends of a control step, as a voice needs them, and the choices
//! with which its notes begin.

use tonemill_core::chance::Chance;
use tonemill_core::node::{Controls, NodeError, Place, Start};
use tonemill_core::parameter::{Choice, Key, Reading};
use tonemill_core::unit::{
    Decibels, Hertz, Octaves, QuarterNotes, Rate, Ratio, Seconds, Semitones,
};
use tonemill_core::{Flicks, Sample, math};

use super::unison::UNISON;
use super::{
    AT_ONCE, ATTACK, BREATH_LEVEL, CUTOFF, DECAY, DRIVE, ENVELOPE_TO_CUTOFF,
    ENVELOPE_TO_FREQUENCY_MODULATION, ENVELOPE_TO_OSCILLATOR_LEVEL, ENVELOPE_TO_PITCH, FILTER,
    FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE, FILTER_SUSTAIN, FINE_TUNING, FREQUENCY_MODULATION,
    Filtering, GLIDE, GLIDE_NOTES, GLIDE_TIME, INPUT_MODULATION, KEY_TO_CUTOFF, LEVEL, MODE,
    NOISE_COLOUR, NOISE_LEVEL, NOISE_WIDTH, OSCILLATOR_LEVEL, PRESSURE_TO_CUTOFF,
    PRESSURE_TO_LEVEL, RELEASE, RESONANCE, RING_LEVEL, SLOPE, SLOW_FADE_IN, SLOW_RATE,
    SLOW_RESTART, SLOW_TO_CUTOFF, SLOW_TO_LEVEL, SLOW_TO_PITCH, SLOW_TO_WAVE_POSITION,
    SLOW_TO_WIDTH, SLOW_WAVE, START_PHASE, SUSTAIN, SlowWave, StartPhase, TIMBRE_TO_CUTOFF,
    TIMBRE_TO_WIDTH, TUNING, UNISON_COUNT, UNISON_DETUNE, UNISON_SPREAD, VELOCITY_TO_CUTOFF,
    VELOCITY_TO_LEVEL, WAVE, WAVE_POSITION, WIDTH, Waveform,
};
use crate::tools::{
    EnvelopeTimes, Glide, GlideNotes, GlideTime, NoiseColour, Playing, Slope, VoiceMode,
};

fn plain(number: f64) -> f64 {
    number
}

/// Makes a type with a number for each parameter, and one with their places in the graph.
macro_rules! numbers {
    ($places:ident, $name:ident { $($(#[$doc:meta])* $field:ident: $unit:ty = $key:expr, $as:expr;)* }) => {
        #[derive(Debug, Clone, Copy)]
        struct $places { $($field: Place<$unit>,)* }

        #[derive(Debug, Clone, Copy, PartialEq)]
        pub(super) struct $name { $($(#[$doc])* pub(super) $field: f64,)* }

        impl $places {
            fn new(start: &Start<'_>, place: u32) -> Result<Self, NodeError> {
                Ok(Self { $($field: start.place($key.at(place))?,)* })
            }

            /// As they were sent, at the end of the control step before and of this one.
            fn read<S: Sample>(&self, controls: &Controls<'_, S>) -> [$name; 2] {
                $(let $field = controls.parameter(self.$field);)*
                [
                    $name { $($field: $field.before.into(),)* },
                    $name { $($field: $field.now.into(),)* },
                ]
            }
        }

        impl $name {
            /// In the units in which they are used, and which go in straight lines.
            fn converted(self) -> Self {
                Self { $($field: $as(self.$field),)* }
            }

            fn between(&self, other: &Self, share: f64) -> Self {
                Self { $($field: self.$field + (other.$field - self.$field) * share,)* }
            }
        }
    };
}

numbers! {
    CommonPlaces, Common {
        ring: Decibels = RING_LEVEL, math::db_to_gain;
        by_other: Ratio = FREQUENCY_MODULATION, plain;
        by_input: Ratio = INPUT_MODULATION, plain;
        noise: Decibels = NOISE_LEVEL, math::db_to_gain;
        noise_width: Ratio = NOISE_WIDTH, plain;
        /// Against the tone.
        breath: Decibels = BREATH_LEVEL, math::db_to_gain;
        /// In octaves above 1 Hz.
        cutoff: Hertz = CUTOFF, math::log2;
        resonance: Ratio = RESONANCE, plain;
        /// In decibels.
        drive: Decibels = DRIVE, plain;
        key_to_cutoff: Ratio = KEY_TO_CUTOFF, plain;
        envelope_to_cutoff: Octaves = ENVELOPE_TO_CUTOFF, plain;
        envelope_to_pitch: Semitones = ENVELOPE_TO_PITCH, plain;
        envelope_to_other: Ratio = ENVELOPE_TO_FREQUENCY_MODULATION, plain;
        velocity_to_cutoff: Octaves = VELOCITY_TO_CUTOFF, plain;
        velocity_to_level: Decibels = VELOCITY_TO_LEVEL, plain;
        sustain: Ratio = SUSTAIN, plain;
        filter_sustain: Ratio = FILTER_SUSTAIN, plain;
        pressure_to_level: Decibels = PRESSURE_TO_LEVEL, plain;
        pressure_to_cutoff: Octaves = PRESSURE_TO_CUTOFF, plain;
        timbre_to_cutoff: Octaves = TIMBRE_TO_CUTOFF, plain;
        timbre_to_width: Ratio = TIMBRE_TO_WIDTH, plain;
        level: Decibels = LEVEL, math::db_to_gain;
    }
}

numbers! {
    OscillatorPlaces, Oscillator {
        /// In semitones.
        tuning: Semitones = TUNING, plain;
        fine_tuning: Semitones = FINE_TUNING, plain;
        level: Decibels = OSCILLATOR_LEVEL, math::db_to_gain;
        envelope_to_level: Ratio = ENVELOPE_TO_OSCILLATOR_LEVEL, plain;
        width: Ratio = WIDTH, plain;
        position: Ratio = WAVE_POSITION, plain;
        detune: Semitones = UNISON_DETUNE, plain;
        spread: Ratio = UNISON_SPREAD, plain;
    }
}

numbers! {
    SlowPlaces, Slow {
        pitch: Semitones = SLOW_TO_PITCH, plain;
        width: Ratio = SLOW_TO_WIDTH, plain;
        position: Ratio = SLOW_TO_WAVE_POSITION, plain;
        cutoff: Octaves = SLOW_TO_CUTOFF, plain;
        level: Decibels = SLOW_TO_LEVEL, plain;
    }
}

/// All parameters that are numbers, at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Moment {
    pub(super) common: Common,
    pub(super) oscillators: [Oscillator; 2],
    pub(super) slow: [Slow; 2],
}

impl Moment {
    fn converted(self) -> Self {
        Self {
            common: self.common.converted(),
            oscillators: self.oscillators.map(Oscillator::converted),
            slow: self.slow.map(Slow::converted),
        }
    }

    /// Whether the second oscillator may swing the first one.
    pub(super) fn is_swung(&self) -> bool {
        self.common.by_other != 0.0 || self.common.envelope_to_other != 0.0
    }

    /// What holds after a share of the way to another moment.
    pub(super) fn between(&self, other: &Self, share: f64) -> Self {
        let oscillator =
            |place: usize| self.oscillators[place].between(&other.oscillators[place], share);
        let slow = |place: usize| self.slow[place].between(&other.slow[place], share);
        Self {
            common: self.common.between(&other.common, share),
            oscillators: [oscillator(0), oscillator(1)],
            slow: [slow(0), slow(1)],
        }
    }
}

/// Reads the parameters that are numbers.
#[derive(Debug)]
pub(super) struct Numbers {
    common: CommonPlaces,
    oscillators: [OscillatorPlaces; 2],
    slow: [SlowPlaces; 2],
    /// The latest ones as they were sent, and what became of them, so that nothing is computed for a
    /// parameter that stands still.
    latest: Option<(Moment, Moment)>,
}

impl Numbers {
    pub(super) fn new(start: &Start<'_>) -> Result<Self, NodeError> {
        Ok(Self {
            common: CommonPlaces::new(start, 0)?,
            oscillators: [
                OscillatorPlaces::new(start, 0)?,
                OscillatorPlaces::new(start, 1)?,
            ],
            slow: [SlowPlaces::new(start, 0)?, SlowPlaces::new(start, 1)?],
            latest: None,
        })
    }

    /// The moments between which a control step lies.
    pub(super) fn read<S: Sample>(&mut self, controls: &Controls<'_, S>) -> [Moment; 2] {
        let common = self.common.read(controls);
        let oscillators = self.oscillators.map(|places| places.read(controls));
        let slow = self.slow.map(|places| places.read(controls));
        let [before, now] = [0, 1].map(|end| Moment {
            common: common[end],
            oscillators: oscillators.map(|ends| ends[end]),
            slow: slow.map(|ends| ends[end]),
        });
        let start = match self.latest {
            Some((sent, latest)) if sent == before => latest,
            _ => before.converted(),
        };
        let end = if now == before {
            start
        } else {
            now.converted()
        };
        self.latest = Some((now, end));
        [start, end]
    }
}

/// The parameters that are no numbers, and those that no voice follows.
#[derive(Debug)]
pub(super) struct Places {
    mode: Place<VoiceMode>,
    glide: Place<Seconds>,
    glide_time: Place<GlideTime>,
    glide_notes: Place<GlideNotes>,
    start_phase: Place<StartPhase>,
    waves: [Place<Waveform>; 2],
    unison: [Place<u32>; 2],
    noise_colour: Place<NoiseColour>,
    filter: Place<Filtering>,
    slope: Place<Slope>,
    /// Attack, decay and release for the level, and then for the filter and the pitch.
    times: [[Place<Seconds>; 3]; 2],
    slow_rates: [Place<Rate>; 2],
    slow_waves: [Place<SlowWave>; 2],
    slow_restarts: [Place<bool>; 2],
    slow_fades: [Place<Seconds>; 2],
}

/// The place of a parameter for both of what there are two.
fn both<T: Choice>(start: &Start<'_>, key: Key<T>) -> Result<[Place<T>; 2], NodeError> {
    Ok([start.place(key.at(0))?, start.place(key.at(1))?])
}

/// The seconds that something takes, which are none at the lowest value.
fn seconds<S: Sample>(controls: &Controls<'_, S>, place: Place<Seconds>) -> f64 {
    let Seconds(seconds) = controls.parameter(place).now;
    if seconds > AT_ONCE { seconds } else { 0.0 }
}

impl Places {
    pub(super) fn new(start: &Start<'_>) -> Result<Self, NodeError> {
        let times = |[attack, decay, release]: [Key<Seconds>; 3]| -> Result<_, NodeError> {
            Ok([
                start.place(attack)?,
                start.place(decay)?,
                start.place(release)?,
            ])
        };
        Ok(Self {
            mode: start.place(MODE)?,
            glide: start.place(GLIDE)?,
            glide_time: start.place(GLIDE_TIME)?,
            glide_notes: start.place(GLIDE_NOTES)?,
            start_phase: start.place(START_PHASE)?,
            waves: both(start, WAVE)?,
            unison: [
                start.place(UNISON_COUNT.at(0))?,
                start.place(UNISON_COUNT.at(1))?,
            ],
            noise_colour: start.place(NOISE_COLOUR)?,
            filter: start.place(FILTER)?,
            slope: start.place(SLOPE)?,
            times: [
                times([ATTACK, DECAY, RELEASE])?,
                times([FILTER_ATTACK, FILTER_DECAY, FILTER_RELEASE])?,
            ],
            slow_rates: [start.place(SLOW_RATE.at(0))?, start.place(SLOW_RATE.at(1))?],
            slow_waves: both(start, SLOW_WAVE)?,
            slow_restarts: [
                start.place(SLOW_RESTART.at(0))?,
                start.place(SLOW_RESTART.at(1))?,
            ],
            slow_fades: [
                start.place(SLOW_FADE_IN.at(0))?,
                start.place(SLOW_FADE_IN.at(1))?,
            ],
        })
    }

    pub(super) fn playing<S: Sample>(&self, controls: &Controls<'_, S>) -> Playing {
        Playing {
            mode: controls.parameter(self.mode).now,
            glide: Glide {
                seconds: seconds(controls, self.glide),
                time: controls.parameter(self.glide_time).now,
                notes: controls.parameter(self.glide_notes).now,
            },
            ..Playing::default()
        }
    }

    pub(super) fn times<S: Sample>(&self, controls: &Controls<'_, S>) -> [EnvelopeTimes; 2] {
        self.times.map(|times| {
            let [attack, decay, release] = times.map(|place| controls.parameter(place).now.0);
            EnvelopeTimes {
                attack,
                decay,
                release,
            }
        })
    }

    pub(super) fn begins<S: Sample>(
        &self,
        controls: &Controls<'_, S>,
        bars: [Option<f64>; 2],
    ) -> Begins {
        let count = |place| {
            let count = usize::try_from(controls.parameter(place).now);
            count.map_or(UNISON, |count| count.clamp(1, UNISON))
        };
        Begins {
            waves: self.waves.map(|place| controls.parameter(place).now),
            counts: self.unison.map(count),
            filter: controls.parameter(self.filter).now,
            slope: controls.parameter(self.slope).now,
            colour: controls.parameter(self.noise_colour).now,
            phase: controls.parameter(self.start_phase).now,
            restarts: self
                .slow_restarts
                .map(|place| controls.parameter(place).now),
            fades: self.slow_fades.map(|place| seconds(controls, place)),
            bars,
            chance: controls.chance(),
        }
    }

    pub(super) fn slow_waves<S: Sample>(&self, controls: &Controls<'_, S>) -> [SlowWave; 2] {
        self.slow_waves.map(|place| controls.parameter(place).now)
    }

    /// In hertz.
    pub(super) fn slow_rates<S: Sample>(&self, controls: &Controls<'_, S>) -> [Reading<f64>; 2] {
        self.slow_rates
            .map(|place| controls.parameter(place).map(f64::from))
    }

    /// The length of a cycle of each slow oscillator, if it was sent in quarter notes.
    pub(super) fn cycles<S: Sample>(
        &self,
        controls: &Controls<'_, S>,
    ) -> [Option<QuarterNotes>; 2] {
        self.slow_rates.map(|place| controls.cycle(place))
    }

    /// Where the bars say that oscillators with these cycles are at the end of the control step.
    pub(super) fn bars<S: Sample>(
        cycles: [Option<QuarterNotes>; 2],
        controls: &Controls<'_, S>,
    ) -> [Option<f64>; 2] {
        let transports = controls.transports();
        let transport = transports.at_end();
        let end = controls.sample() + controls.session().step().samples() as u64;
        cycles.map(|cycle| {
            let QuarterNotes(length) = cycle?;
            let time = Flicks::from_sample(end, controls.session().rate());
            let position = transport.position(time).as_quarter_notes_f64();
            (transport.is_running() && length > 0.0).then_some(position / length)
        })
    }
}

/// How the notes that start in a control step begin.
#[derive(Debug, Clone, Copy)]
pub(super) struct Begins {
    pub(super) waves: [Waveform; 2],
    pub(super) counts: [usize; 2],
    pub(super) filter: Filtering,
    pub(super) slope: Slope,
    pub(super) colour: NoiseColour,
    pub(super) phase: StartPhase,
    pub(super) restarts: [bool; 2],
    /// In seconds.
    pub(super) fades: [f64; 2],
    pub(super) bars: [Option<f64>; 2],
    /// That of the node.
    pub(super) chance: Chance,
}

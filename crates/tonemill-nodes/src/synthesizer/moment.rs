//! The parameters at the ends of a control step, as numbers with which a voice can be computed.

use tonemill_core::node::{Controls, NodeError, Place, Start};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Semitones};
use tonemill_core::{Sample, math};

use super::{
    CUTOFF, DRIVE, ENVELOPE_TO_CUTOFF, ENVELOPE_TO_PITCH, FILTER_SUSTAIN, FINE_TUNING,
    FREQUENCY_MODULATION, INPUT_MODULATION, KEY_TO_CUTOFF, LEVEL, NOISE_LEVEL, OSCILLATOR_LEVEL,
    PRESSURE_TO_CUTOFF, PRESSURE_TO_LEVEL, RESONANCE, RING_LEVEL, SLOW_TO_CUTOFF, SLOW_TO_LEVEL,
    SLOW_TO_PITCH, SLOW_TO_WIDTH, SUSTAIN, TIMBRE_TO_CUTOFF, TIMBRE_TO_WIDTH, TUNING,
    UNISON_DETUNE, UNISON_SPREAD, VELOCITY_TO_CUTOFF, VELOCITY_TO_LEVEL, WIDTH,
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
        /// In octaves above 1 Hz.
        cutoff: Hertz = CUTOFF, math::log2;
        resonance: Ratio = RESONANCE, plain;
        /// In decibels.
        drive: Decibels = DRIVE, plain;
        key_to_cutoff: Ratio = KEY_TO_CUTOFF, plain;
        envelope_to_cutoff: Octaves = ENVELOPE_TO_CUTOFF, plain;
        envelope_to_pitch: Semitones = ENVELOPE_TO_PITCH, plain;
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
        width: Ratio = WIDTH, plain;
        detune: Semitones = UNISON_DETUNE, plain;
        spread: Ratio = UNISON_SPREAD, plain;
    }
}

numbers! {
    SlowPlaces, Slow {
        pitch: Semitones = SLOW_TO_PITCH, plain;
        width: Ratio = SLOW_TO_WIDTH, plain;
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

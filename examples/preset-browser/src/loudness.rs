//! How much louder a sound is with its effect than without it.

use std::f64::consts::PI;

/// Over how much of the past the measure goes, in seconds. A melody is about as long.
const MEMORY: f64 = 8.0;
/// How much has to be heard before it says something, in seconds.
const FIRST: f64 = 0.4;
/// What is left of the past when the sound changes a little, in seconds.
const REST: f64 = 0.5;
/// What counts as silence, as a mean power: -100 dB.
const SILENT: f64 = 1e-10;
/// The largest difference that is told, in decibels. Beyond it, one of the two is as good as silent.
pub(crate) const MOST: f64 = 40.0;

/// The mean power of two sounds in the last seconds, weighted as the ear does.
#[derive(Debug)]
pub(crate) struct Loudness {
    rate: f64,
    ears: [Ear; 2],
    /// Without the effect, and with it.
    energies: [f64; 2],
    seconds: f64,
}

impl Loudness {
    pub(crate) fn new(rate: f64) -> Self {
        Self {
            rate,
            ears: [Ear::new(rate), Ear::new(rate)],
            energies: [0.0; 2],
            seconds: 0.0,
        }
    }

    /// Hears a little more of the same music: the sound as it comes and what the effect gives, and how
    /// much of each belongs to the sound with the effect.
    pub(crate) fn hear(&mut self, [dry, wet]: [&[Vec<f32>; 2]; 2], shares: [f64; 2]) {
        for (channel, (dry, wet)) in dry.iter().zip(wet).enumerate() {
            for (dry, wet) in dry.iter().zip(wet) {
                let [dry, wet] = [dry, wet].map(|sample| f64::from(*sample));
                let with = shares[0] * dry + shares[1] * wet;
                for ((ear, energy), sound) in self
                    .ears
                    .iter_mut()
                    .zip(&mut self.energies)
                    .zip([dry, with])
                {
                    *energy += ear.hear(channel, sound).powi(2);
                }
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "a short piece")]
        let seconds = dry[0].len() as f64 / self.rate;
        self.seconds += seconds;
        self.keep(MEMORY);
    }

    /// By how many decibels it is louder with the effect, once enough was heard.
    pub(crate) fn difference(&self) -> Option<f64> {
        let [without, with] = self.energies;
        let is_heard = self.seconds >= FIRST && without > SILENT * self.rate * self.seconds;
        is_heard.then(|| (10.0 * (with / without).log10()).clamp(-MOST, MOST))
    }

    /// Lets most of the past go, as the sound is a little different from here on.
    pub(crate) fn hurry(&mut self) {
        self.keep(REST);
    }

    /// Begins again, for another sound.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.rate);
    }

    /// Weighs the past as if it had been this long at most.
    fn keep(&mut self, seconds: f64) {
        if self.seconds > seconds {
            let share = seconds / self.seconds;
            self.energies = self.energies.map(|energy| share * energy);
            self.seconds = seconds;
        }
    }
}

/// The two filters of ITU-R BS.1770, one for the head and one for how little the ear hears of lows, for
/// both channels.
#[derive(Debug)]
struct Ear {
    filters: [[f64; 5]; 2],
    states: [[[f64; 2]; 2]; 2],
}

impl Ear {
    /// The standard has numbers for 48 kHz only. These are the analogue filters behind them.
    fn new(rate: f64) -> Self {
        let filter = |hertz: f64, q: f64, [high, middle, low]: [f64; 3]| {
            let k = (PI * hertz / rate).tan();
            let whole = 1.0 + k / q + k * k;
            [
                (high + middle * k / q + low * k * k) / whole,
                2.0 * (low * k * k - high) / whole,
                (high - middle * k / q + low * k * k) / whole,
                2.0 * (k * k - 1.0) / whole,
                (1.0 - k / q + k * k) / whole,
            ]
        };
        let high = 10_f64.powf(3.999_843_853_973_347 / 20.0);
        let head = [high, high.powf(0.499_666_774_154_541_6), 1.0];
        let [_, _, _, a1, a2] = filter(38.135_470_876_024_44, 0.500_327_037_323_877_3, [0.0; 3]);
        Self {
            filters: [
                filter(1_681.974_450_955_533, 0.707_175_236_955_419_6, head),
                // The standard leaves the gain of this one as it is.
                [1.0, -2.0, 1.0, a1, a2],
            ],
            states: [[[0.0; 2]; 2]; 2],
        }
    }

    fn hear(&mut self, channel: usize, mut value: f64) -> f64 {
        for ([b0, b1, b2, a1, a2], state) in self.filters.iter().zip(&mut self.states[channel]) {
            let out = b0 * value + state[0];
            *state = [b1 * value - a1 * out + state[1], b2 * value - a2 * out];
            value = out;
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hertz: f64, level: f64, rate: f64, seconds: f64) -> [Vec<f32>; 2] {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a short sound"
        )]
        let channel: Vec<_> = (0..(rate * seconds) as usize)
            .map(|at| (level * (2.0 * PI * hertz * at as f64 / rate).sin()) as f32)
            .collect();
        [channel.clone(), channel]
    }

    /// Those that the standard prints.
    #[test]
    fn the_filters_are_those_of_the_standard() {
        let numbers = [
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
                -1.690_659_293_182_41,
                0.732_480_774_215_85,
            ],
            [1.0, -2.0, 1.0, -1.990_047_454_833_98, 0.990_072_250_366_21],
        ];
        for (one, other) in Ear::new(48_000.0).filters.iter().zip(&numbers) {
            for (one, other) in one.iter().zip(other) {
                assert!((one - other).abs() < 1e-9, "{one} {other}");
            }
        }
    }

    /// Bass counts for less than what a voice has, at each rate.
    #[test]
    fn it_tells_the_difference_that_the_ear_hears() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let middle = sine(1_000.0, 0.1, rate, 2.0);
            let bass = sine(30.0, 0.1, rate, 2.0);
            let told = |sounds: [&[Vec<f32>; 2]; 2], shares| {
                let mut loudness = Loudness::new(rate);
                loudness.hear(sounds, shares);
                loudness.difference().expect("enough was heard")
            };
            let half = told([&middle, &middle], [0.0, 0.5]);
            assert!((half + 6.02).abs() < 0.01, "{half}");
            let both = told([&middle, &middle], [1.0, 1.0]);
            assert!((both - 6.02).abs() < 0.01, "{both}");
            let low = told([&middle, &bass], [0.0, 1.0]);
            assert!((low + 9.01).abs() < 0.05, "{low}");
        }
    }

    #[test]
    fn it_waits_forgets_and_is_never_endless() {
        let rate = 48_000.0;
        let [loud, soft, none] = [0.1, 0.05, 0.0].map(|level| sine(1_000.0, level, rate, 0.1));
        let mut loudness = Loudness::new(rate);
        let hear = |loudness: &mut Loudness, wet, pieces| {
            for _ in 0..pieces {
                loudness.hear([&loud, wet], [0.0, 1.0]);
            }
        };
        hear(&mut loudness, &loud, 3);
        assert_eq!(loudness.difference(), None);
        hear(&mut loudness, &loud, 200);
        let before = loudness.difference().expect("enough was heard");
        assert!(before.abs() < 0.01);
        // Two seconds at a quarter of the power, and half a second of what was before.
        loudness.hurry();
        hear(&mut loudness, &soft, 20);
        let after = loudness.difference().expect("enough was heard");
        assert!((after + 3.98).abs() < 0.05, "{after}");
        loudness.clear();
        hear(&mut loudness, &none, 10);
        assert_eq!(loudness.difference(), Some(-MOST));
        // Nothing can be said of an effect behind silence.
        let mut loudness = Loudness::new(rate);
        for _ in 0..10 {
            loudness.hear([&none, &loud], [0.0, 1.0]);
        }
        assert_eq!(loudness.difference(), None);
    }
}

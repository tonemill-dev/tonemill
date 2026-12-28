//! How a sound of the kit is made, and what follows from that.

use tonemill_core::chance::Chance;
use tonemill_core::math;

use crate::strike::heard;
use crate::tools::{Blow, number};

/// The mean level of what rings at full velocity, before the level of the sound itself.
const LOUD: f64 = 0.078;

/// How a sound is made: something that rings, noises, and what moves them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Recipe {
    pub(super) body: Body,
    /// Up to [`NOISES`] of them. Their levels are against that of what rings.
    pub(super) noises: &'static [Blow],
    pub(super) drop: Drop,
    pub(super) trill: Trill,
    /// The seconds after which it stops, for what is blown or rubbed.
    pub(super) hold: f64,
    /// Sounds with the same number stop each other, and 0 is for none.
    pub(super) choke_group: u32,
    /// Where it is, from -1 at the left to 1 at the right.
    pub(super) pan: f64,
    /// How far its two halves lie to the left and to the right of that. Every other partial and
    /// every other noise belong to each half.
    pub(super) width: f64,
    /// In decibels.
    pub(super) level: f64,
}

/// Noises in a sound, at most.
pub(super) const NOISES: usize = 4;

/// How the pitch falls after the strike, as the blow has stretched the skin.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drop {
    /// The pitch at the strike, as a multiple of that at which it stays.
    pub(super) ratio: f64,
    /// The seconds in which 63% of the way are gone.
    pub(super) seconds: f64,
    /// Whether a softer strike makes it smaller, as that stretches a skin less.
    pub(super) follows: bool,
}

/// How a sound goes up and down in level and pitch.
#[derive(Debug, Clone, Copy)]
pub(super) struct Trill {
    /// How often in a second.
    pub(super) hertz: f64,
    /// From 0 to 1.
    pub(super) depth: f64,
}

/// What rings.
#[derive(Debug, Clone, Copy)]
pub(super) enum Body {
    /// Nothing but noise.
    None,
    Tones(&'static [Single]),
    Skin(Skin),
    Plate(Plate),
}

/// A single tone.
#[derive(Debug, Clone, Copy)]
pub(super) struct Single {
    pub(super) hertz: f64,
    pub(super) level: f64,
    /// The seconds in which it falls by 60 dB.
    pub(super) seconds: f64,
}

/// A round skin.
#[derive(Debug, Clone, Copy)]
pub(super) struct Skin {
    /// Its lowest pitch.
    pub(super) hertz: f64,
    /// The seconds in which that falls by 60 dB.
    pub(super) seconds: f64,
    /// The level of the others, which fall by 3 dB with each doubling of their number.
    pub(super) others: f64,
}

/// A plate of metal, with so many partials that none is heard alone.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plate {
    /// From where to where they lie, in hertz.
    pub(super) band: [f64; 2],
    pub(super) count: u8,
    /// The seconds in which the lowest and the highest one fall by 60 dB.
    pub(super) seconds: [f64; 2],
    /// The seconds in which 63% of the highest one have built up. The energy of a blow goes from the
    /// low ones to the high ones.
    pub(super) rise: f64,
    /// Tones that stand out of them, as those of the dome in the middle.
    pub(super) dome: &'static [Single],
    /// Tells it from other plates.
    pub(super) key: u64,
}

/// A partial of a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Mode {
    pub(super) hertz: f64,
    /// How many octaves it is above the middle of the sound, around which the tone tilts.
    pub(super) octaves: f64,
    pub(super) level: f64,
    pub(super) seconds: f64,
    /// The time in seconds in which 63% of it have built up.
    pub(super) rise: f64,
}

/// The ratios of a round skin: the zeros of the Bessel functions, against the first one.
const SKIN: [f64; 12] = [
    1.0, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.5, 3.598, 3.647, 4.059, 4.132,
];

impl Recipe {
    /// Its partials, with their levels at full velocity. Whatever rings, it is about as loud.
    pub(super) fn modes(&self) -> Box<[Mode]> {
        let mut modes = self.body.modes();
        let loud = modes.iter().map(|mode| mode.level * heard(mode.hertz));
        let power: f64 = loud.map(|loud| loud * loud).sum();
        for mode in &mut modes {
            mode.level *= self.gain() * (2.0 / power).sqrt();
        }
        modes.into()
    }

    /// The mean level at full velocity, of what rings and of a noise with a level of 1.
    pub(super) fn gain(&self) -> f64 {
        LOUD * math::db_to_gain(self.level)
    }

    /// The age in seconds from which on it moves no more by itself.
    pub(super) fn settled(&self, step: f64) -> f64 {
        /// After this many times the time of a drop, less than 1% of it is left.
        const OVER: f64 = 5.0;

        let drops = if (self.drop.ratio - 1.0).abs() > 0.0 {
            OVER * self.drop.seconds
        } else {
            0.0
        };
        let holds = if self.hold < f64::INFINITY {
            self.hold + step
        } else {
            0.0
        };
        let trills = if self.trill.depth > 0.0 {
            f64::INFINITY
        } else {
            0.0
        };
        math::max(math::max(drops, holds), trills)
    }
}

impl Body {
    fn modes(&self) -> Vec<Mode> {
        match *self {
            Self::None => Vec::new(),
            Self::Tones(tones) => (tones.iter())
                .map(|tone| Mode {
                    hertz: tone.hertz,
                    octaves: math::log2(tone.hertz / tones[0].hertz),
                    level: tone.level,
                    seconds: tone.seconds,
                    rise: 0.0,
                })
                .collect(),
            Self::Skin(skin) => (SKIN.into_iter().enumerate())
                .map(|(place, ratio)| Mode {
                    hertz: skin.hertz * ratio,
                    octaves: math::log2(ratio),
                    level: if place == 0 {
                        1.0
                    } else {
                        skin.others / number(place + 1).sqrt()
                    },
                    seconds: skin.seconds / math::powf(ratio, 0.8),
                    rise: 0.0,
                })
                .collect(),
            Self::Plate(plate) => plate.modes(),
        }
    }
}

impl Plate {
    fn modes(&self) -> Vec<Mode> {
        let [low, high] = self.band;
        let octaves = |hertz| math::log2(hertz) - 0.5 * math::log2(low * high);
        let mode = |place: u8| {
            let chance = Chance::new(self.key).of(u64::from(place));
            let share = |what: u64| chance.of(what).share();
            // Each somewhere in a part of the band of its own.
            let part = (f64::from(place) + share(0)) / f64::from(self.count);
            let [first, last] = self.seconds;
            // A plate has about as many modes in each hertz. Here there are somewhat more of the low
            // ones, which are heard one by one.
            let hertz = low + (high - low) * part * part.sqrt();
            Mode {
                hertz,
                octaves: octaves(hertz),
                level: (0.3 + 0.7 * share(1)) * (1.0 - 0.5 * part),
                seconds: first * math::powf(last / first, part) * (0.7 + 0.6 * share(2)),
                rise: self.rise * part * part,
            }
        };
        let dome = self.dome.iter().map(|tone| Mode {
            hertz: tone.hertz,
            octaves: octaves(tone.hertz),
            level: tone.level,
            seconds: tone.seconds,
            rise: 0.0,
        });
        (0..self.count).map(mode).chain(dome).collect()
    }
}

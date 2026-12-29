//! How a sound of the kit is made, and what follows from that.

use std::f64::consts::PI;

use tonemill_core::chance::Chance;
use tonemill_core::math;

use crate::strike::{heard, seconds};
use crate::tools::{Blow, Strokes, TIMES, number, whole};

/// The mean level of what rings at full velocity, before the level of the sound itself. It moves the
/// whole kit, so that a dense beat has room below full scale.
const LOUD: f64 = 0.078;

/// How a sound is made: something that rings, noises, and what moves them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Recipe {
    pub(super) body: Body,
    /// Those that each strike has for itself, up to [`NOISES`]. Their levels are against that of what
    /// rings.
    pub(super) noises: &'static [Blow],
    pub(super) drop: Drop,
    pub(super) trill: Trill,
    pub(super) sweep: Option<Sweep>,
    /// The seconds after which it stops, for what is blown or rubbed. A sweep ends with its way instead.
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

/// How the pitch falls after the strike, as the blow has stretched the skin. A deep and short fall is
/// heard as a click with weight, and a long one as an electric drum.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drop {
    /// The pitch at the strike, as a multiple of that at which it stays.
    pub(super) ratio: f64,
    /// The seconds in which 63% of the way are gone.
    pub(super) seconds: f64,
    /// Whether a softer strike makes it smaller, as that stretches a skin less.
    pub(super) follows: bool,
}

/// How a sound goes up and down in level and pitch, as the ball in a whistle makes it do.
#[derive(Debug, Clone, Copy)]
pub(super) struct Trill {
    /// How often in a second.
    pub(super) hertz: f64,
    /// From 0 to 1.
    pub(super) depth: f64,
}

/// How a hand draws a brush over a skin. The nearer it is to its highest speed, the louder and the brighter
/// that sounds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sweep {
    /// The seconds that it takes.
    pub(super) seconds: f64,
    /// How many ways it goes from one side to the other. Where it turns, it is slow.
    pub(super) ways: f64,
}

/// A brush on its way.
#[derive(Debug, Clone, Copy)]
pub(super) struct Brush {
    sweep: Sweep,
    chance: Chance,
    /// How unevenly the hand presses, from 0 to 1.
    pub(super) uneven: f64,
    /// The share of its way that is behind it, and the seconds that it has taken for that.
    part: f64,
    seconds: f64,
    /// The gains that follow from its speed, at both ends of a step.
    pub(super) gains: [f64; 2],
}

impl Brush {
    /// One that lands.
    pub(super) fn new(sweep: Sweep, chance: Chance, uneven: f64) -> Self {
        let lands = Self {
            sweep,
            chance,
            uneven,
            part: 0.0,
            seconds: 0.0,
            gains: [0.0; 2],
        };
        Self {
            gains: [lands.gain(); 2],
            ..lands
        }
    }

    /// Goes on by a step of so many seconds, if the whole takes `longer` than usual by this multiple.
    pub(super) fn go_on(&mut self, step: f64, longer: f64) {
        if !self.rests() {
            self.part += step / (self.sweep.seconds * longer);
            self.seconds += step;
        }
        self.gains = [self.gains[1], self.gain()];
    }

    pub(super) fn rests(&self) -> bool {
        self.part >= 1.0
    }

    /// Against the highest one.
    fn speed(&self) -> f64 {
        /// The share of its first way that is behind it when it lands, as it lands in motion. With less the
        /// sound begins softer.
        const LANDS: f64 = 0.15;
        /// The speed at a turn, as a hand goes round there and does not stop. More makes one breath of all
        /// ways.
        const TURN: f64 = 0.15;

        let part = math::min(self.part, 1.0);
        let across = math::sin(PI * (LANDS + (self.sweep.ways - LANDS) * part));
        (TURN * TURN + (1.0 - TURN * TURN) * across * across).sqrt()
    }

    fn gain(&self) -> f64 {
        /// To which power of the speed it goes. With 0 only the tone tells how fast the hand is.
        const LOUDER: f64 = 0.4;

        math::powf(self.speed(), LOUDER)
    }

    /// How many times 6 dB are added for each octave.
    pub(super) fn tone(&self) -> f64 {
        /// How much double speed adds. With 0 only the level tells how fast the hand is.
        const BRIGHTER: f64 = 0.6;
        /// How much the most uneven hand adds or takes away by chance.
        const UNEVEN: f64 = 0.7;

        let uneven = UNEVEN * self.uneven * wander(self.chance, self.seconds);
        BRIGHTER * math::log2(self.speed()) + uneven
    }
}

/// Goes by chance between -1 and 1 as time passes, smoothly.
fn wander(chance: Chance, seconds: f64) -> f64 {
    /// How often in a second it goes somewhere else. More sounds like grains.
    const OFTEN: f64 = 9.0;

    let passed = seconds * OFTEN;
    let (place, part) = (passed.floor(), passed.fract());
    let [from, to] =
        [place, place + 1.0].map(|place| 2.0 * chance.of(whole(place) as u64).share() - 1.0);
    from + (to - from) * part * part * (3.0 - 2.0 * part)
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
    /// The level of the others, which get weaker with their number. More sounds like a drum with an open
    /// skin, and less like a round and muffled one.
    pub(super) others: f64,
}

/// A plate of metal. Its partials lie so close that the ear hears one sound and no tones: with only a
/// few of them in reach of each other, each group of them beats in a pattern of its own.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plate {
    /// The lowest partial and the highest one, in hertz. Partials get weaker towards the highest one, so
    /// a higher end makes the whole sound brighter. Whatever is changed, a cymbal stays about as loud,
    /// so more highs also mean quieter lows.
    pub(super) band: [f64; 2],
    /// The hertz from one of the low partials to the next. A small number makes a smooth cymbal, as a
    /// large and thin one is, and a large number one that rings like a bell, as a small and thick one.
    /// Higher up, where more partials than enough would lie together, they are further apart than this.
    pub(super) apart: f64,
    /// The seconds in which the lowest partials fall by 60 dB. The wash follows it.
    pub(super) seconds: f64,
    /// The pitch in hertz at which they ring half as long. Higher, the sound stays bright while it
    /// rings.
    pub(super) shorter: f64,
    /// The pitch in hertz above which they get weaker. Higher, the sound is brighter, but only as far as
    /// the end of `band` lets it. Where that is close, as in hats and rides, turn `band` first.
    pub(super) bright: f64,
    /// How much weaker the low partials are than those in the middle. More takes away rumble, and too much
    /// leaves a thin sound. Below 0 the cymbal has more body.
    pub(super) slope: f64,
    /// The seconds in which 63% of what is at 10 kHz have built up after the hardest strike, whose
    /// energy goes from low partials to high ones. Longer, a crash swells more. The wash follows it.
    pub(super) rise: f64,
    pub(super) wash: Wash,
    /// Tones that stand out of them, as those of the dome in the middle.
    pub(super) dome: &'static [Single],
    /// The chance from which the pitches of its partials follow. Another number gives another cymbal of
    /// the same kind.
    pub(super) key: u64,
}

/// The noise of partials that lie too close to tell and push each other about. The levels are against
/// that of the partials that stay.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wash {
    /// Those above the middle. More makes it airy, and too much makes it hiss.
    pub(super) highs: f64,
    /// Below that. More makes it rough and dense, as after a hard strike, and less makes its tones
    /// clearer.
    pub(super) middle: f64,
    /// The time in which the highs fall, as a multiple of that of the lowest partials.
    pub(super) fall: f64,
}

impl Wash {
    pub(super) const NONE: Self = Self {
        highs: 0.0,
        middle: 0.0,
        fall: 0.0,
    };

    /// Its noises on a plate, each for both halves.
    fn blows(&self, plate: &Plate) -> [Blow; NOISES] {
        /// The time in which the highs come, against that of the partials around them.
        const RISE: f64 = 0.6;

        let (rise, fall) = (RISE * plate.rise, self.fall * plate.seconds);
        // Where they meet, and how far they go. A higher end of the middle makes the tail sound like air.
        let highs = Blow {
            band: [5_500.0, 11_000.0],
            rise,
            fall,
            level: self.highs,
            strokes: Strokes::NONE,
        };
        let middle = Blow {
            band: [300.0, 3_000.0],
            rise: 0.5 * rise,
            fall: 2.0 * fall,
            level: self.middle,
            strokes: Strokes::NONE,
        };
        [highs, highs, middle, middle]
    }
}

/// How much a stick that touches a plate damps what rings at a pitch in hertz, against what it takes from
/// 10 kHz up.
pub(super) fn yields(hertz: f64) -> f64 {
    math::min(hertz / 10_000.0, 1.0)
}

/// What sounds, with its levels at full velocity.
#[derive(Debug, Default)]
pub(super) struct Parts {
    /// The sines of every other mode, so that they can spread between left and right.
    pub(super) halves: [Box<[Sine]>; 2],
    /// Every other one belongs to the other half.
    pub(super) noises: Box<[Blow]>,
}

/// A partial of a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    hertz: f64,
    /// How many octaves it is above the middle of the sound, around which the tone tilts.
    octaves: f64,
    level: f64,
    seconds: f64,
    /// The time in seconds in which 63% of it have built up, as far as the strike makes it do so.
    rise: f64,
}

/// A decaying sine of a mode.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sine {
    /// The place of its mode among the others.
    pub(super) mode: usize,
    pub(super) hertz: f64,
    pub(super) octaves: f64,
    pub(super) level: f64,
    pub(super) seconds: f64,
    /// How much a further strike damps it, against what it takes from the highest ones.
    pub(super) yields: f64,
    /// A mode that builds up is two that begin as opposites, of which this one falls faster.
    pub(super) is_opposite: bool,
}

/// The ratios of a round skin: the zeros of the Bessel functions, against the first one.
const SKIN: [f64; 12] = [
    1.0, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.5, 3.598, 3.647, 4.059, 4.132,
];

impl Parts {
    /// The sines of its larger half.
    pub(super) fn most(&self) -> usize {
        self.halves
            .each_ref()
            .map(|sines| sines.len())
            .into_iter()
            .max()
            .unwrap_or(0)
    }
}

impl Recipe {
    /// Its partials, with their levels at full velocity. Whatever rings, it is about as loud.
    fn modes(&self) -> Box<[Mode]> {
        let mut modes = self.body.modes();
        let loud = modes.iter().map(|mode| mode.level * heard(mode.hertz));
        let power: f64 = loud.map(|loud| loud * loud).sum();
        for mode in &mut modes {
            mode.level *= self.gain() * (2.0 / power).sqrt();
        }
        modes.into()
    }

    /// What each strike has for itself. If a plate rings, that is only the noise of the stick.
    pub(super) fn parts(&self) -> Parts {
        Parts {
            halves: if self.plate().is_some() {
                Default::default()
            } else {
                self.halves()
            },
            noises: self.loud(self.noises),
        }
    }

    /// The plate that rings, if it is one.
    pub(super) fn plate(&self) -> Option<&Plate> {
        match &self.body {
            Body::Plate(plate) => Some(plate),
            _ => None,
        }
    }

    /// What all strikes on its plate share.
    pub(super) fn shared(&self, plate: &Plate) -> Parts {
        Parts {
            halves: self.halves(),
            noises: self.loud(&plate.wash.blows(plate)),
        }
    }

    /// Noises with their levels at full velocity.
    fn loud(&self, noises: &[Blow]) -> Box<[Blow]> {
        let noises = noises.iter().map(|blow| Blow {
            level: self.gain() * blow.level,
            ..*blow
        });
        noises.collect()
    }

    /// The sines of both halves, to which its modes belong by turns. Opposites come last, as the end
    /// of a list costs nothing once it is silent.
    fn halves(&self) -> [Box<[Sine]>; 2] {
        let modes = self.modes();
        let sine = |(place, mode): (usize, &Mode), is_opposite| Sine {
            mode: place,
            hertz: mode.hertz,
            octaves: mode.octaves,
            level: mode.level,
            seconds: if is_opposite {
                seconds(mode.seconds, 1.0 / (TIMES * mode.rise))
            } else {
                mode.seconds
            },
            yields: yields(mode.hertz),
            is_opposite,
        };
        [0, 1].map(|half| {
            let modes = || modes.iter().enumerate().skip(half).step_by(2);
            let rising = modes().filter(|(_, mode)| mode.rise > 0.0);
            let opposites = rising.map(|mode| sine(mode, true));
            modes()
                .map(|mode| sine(mode, false))
                .chain(opposites)
                .collect()
        })
    }

    /// The mean level at full velocity, of what rings and of a noise with a level of 1.
    fn gain(&self) -> f64 {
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
        let goes_on = if self.trill.depth > 0.0 || self.sweep.is_some() {
            f64::INFINITY
        } else {
            0.0
        };
        math::max(math::max(drops, holds), goes_on)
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
                    // Higher ones are over sooner. With less it rings like metal, and with more it is dull.
                    seconds: skin.seconds / math::powf(ratio, 0.8),
                    rise: 0.0,
                })
                .collect(),
            Self::Plate(plate) => plate.modes(),
        }
    }
}

/// The width in hertz of the band around a pitch in which the ear does not tell tones apart, after
/// Glasberg and Moore.
fn reach(hertz: f64) -> f64 {
    24.7 + 0.107_939 * hertz
}

impl Plate {
    /// How many octaves a pitch is above the middle, around which the tone tilts.
    pub(super) fn octaves(&self, hertz: f64) -> f64 {
        let [lowest, highest] = self.band;
        math::log2(hertz) - 0.5 * math::log2(lowest * highest)
    }

    fn modes(&self) -> Vec<Mode> {
        /// So many partials within the reach of each other sound like any larger number. A plate has as
        /// many in each hertz everywhere, but higher up more would only cost time.
        const CROWD: f64 = 16.0;

        let [lowest, highest] = self.band;
        let mut modes = Vec::new();
        let mut hertz = lowest;
        for place in 0.. {
            let chance = Chance::new(self.key).of(place);
            let share = |what: u64| chance.of(what).share();
            // Some lie close and others far apart, as steps of the same size would be heard as a buzz.
            let apart = math::max(self.apart, reach(hertz) / CROWD);
            hertz -= apart * math::ln(1.0 - share(0));
            if hertz > highest {
                break;
            }
            let [above, dull] = [hertz / self.bright, hertz / self.shorter];
            let top = hertz / highest;
            // No two are as strong or as long. But one far stronger than those around it would be heard
            // alone.
            let chosen = 0.5 + share(1);
            modes.push(Mode {
                hertz,
                octaves: self.octaves(hertz),
                // Fewer of them are as loud together.
                level: chosen
                    * (apart / self.apart).sqrt()
                    * math::powf(hertz / 1_000.0, self.slope)
                    / (1.0 + above * above)
                    * (1.0 - top * top),
                seconds: self.seconds / (1.0 + dull * dull) * (0.7 + 0.6 * share(2)),
                rise: self.rise * hertz / 10_000.0,
            });
        }
        modes.extend(self.dome.iter().map(|tone| Mode {
            hertz: tone.hertz,
            octaves: self.octaves(tone.hertz),
            level: tone.level,
            seconds: tone.seconds,
            rise: 0.0,
        }));
        modes
    }
}

//! What the materials are, as numbers. To tune them, nothing else has to be read.
//!
//! Each number says where it comes from. "Measured" means from recordings of the Versilian Community
//! Sample Library (<https://github.com/sgossner/VCSL>), which are in the public domain under CC0: a
//! marimba, a vibraphone, a glockenspiel, tubular bells, two grand pianos and an upright one, most of
//! them at eight pitches or more. Only pitches, levels and times were read from them, and only curves
//! through these are here. "Theory" is that of bars, strings and bells. What is "chosen" has neither.

use super::Material;
use tonemill_core::math;

/// How a material sounds.
#[derive(Debug)]
pub(super) struct Recipe {
    pub(super) body: Body,
    pub(super) mallet: Mallet,
    pub(super) places: Places,
    pub(super) knock: Knock,
    /// How long a note rings after its end, in seconds, if the control for that is in the middle.
    pub(super) release: Curve,
    /// From this pitch in hertz on, nothing damps a note when it ends.
    pub(super) undamped_from: f64,
    /// By how many semitones each octave is wider than pure, counted from the A at 440 Hz.
    pub(super) stretch: f64,
    /// In decibels, against a level that is as loud for each material at the strike.
    pub(super) level: f64,
}

/// A number that follows from the pitch of the note.
#[derive(Debug, Clone, Copy)]
pub(super) struct Curve {
    /// What it is at some pitch in hertz.
    pub(super) at: f64,
    pub(super) value: f64,
    /// How many times it doubles with each octave above that.
    pub(super) doubles: f64,
    /// It never gets lower or higher than this.
    pub(super) within: [f64; 2],
}

/// The usual mallet, hammer or pick.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mallet {
    /// Up to about here it excites everything, in hertz. It is half the inverse of the time for which
    /// it touches: small things are struck with small mallets, which leave sooner.
    pub(super) contact: Curve,
    /// Above that, what it excites falls by so many times 6 dB with each octave.
    pub(super) falls: f64,
}

/// Where it is struck with the control at 0, in the middle and at 1, in parts of the length.
#[derive(Debug, Clone, Copy)]
pub(super) struct Places {
    pub(super) edge: f64,
    pub(super) usual: f64,
    pub(super) middle: f64,
}

/// The noise of the strike.
#[derive(Debug, Clone, Copy)]
pub(super) struct Knock {
    /// Its level against that of the tone.
    pub(super) level: Curve,
    /// Its lowest and its highest pitch in hertz.
    pub(super) band: [f64; 2],
    /// The seconds in which it falls by 60 dB.
    pub(super) seconds: f64,
}

/// What rings.
#[derive(Debug)]
pub(super) enum Body {
    Bar(Bar),
    Tube(Tube),
    Bell(Bell),
    String(Strings),
    /// The partials of an application.
    Own,
}

/// How long partials ring. All of this adds up, so the least of it matters most.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ring {
    /// The seconds in which the first one falls by 60 dB.
    pub(super) first: Curve,
    /// How many times this halves with each octave of a partial above the note.
    pub(super) falls: f64,
    /// How little the material itself loses with each cycle.
    pub(super) quality: f64,
    /// The seconds in which something at 1 kHz loses 60 dB as sound. Twice as high, it takes a quarter
    /// of that.
    pub(super) radiated: f64,
}

/// A bar that is free at both ends.
#[derive(Debug)]
pub(super) struct Bar {
    /// From the lowest to the highest.
    pub(super) tunings: &'static [Tuning<5>],
    /// How much louder the tube below makes the first partial, or how much weaker it is without one.
    pub(super) resonator: f64,
    pub(super) ring: Ring,
}

/// The ratios of the partials of a bar with some pitch.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tuning<const N: usize> {
    pub(super) hertz: f64,
    pub(super) ratios: [f64; N],
}

/// A tube that hangs.
#[derive(Debug)]
pub(super) struct Tube {
    pub(super) partials: u8,
    /// Below this pitch in hertz it is too thin to be loud.
    pub(super) radiates: f64,
    pub(super) ring: Ring,
}

/// A bell, whose halves are never quite the same, so that each partial is a pair that beats.
#[derive(Debug)]
pub(super) struct Bell {
    /// The pitch of the note on the scale of those of the partials.
    pub(super) pitch: f64,
    pub(super) partials: &'static [Pair],
    /// How loud the second one of each pair is against the first.
    pub(super) other_half: f64,
    pub(super) ring: Ring,
}

/// A partial of a bell.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pair {
    pub(super) pitches: [f64; 2],
    /// Half a wave between the rim and the top for each circle around the bell that stands still.
    pub(super) half_waves: f64,
    pub(super) level: f64,
}

/// A string, or the strings of one note.
#[derive(Debug)]
pub(super) struct Strings {
    pub(super) partials: u8,
    pub(super) stiffness: Stiffness,
    /// How many times the level of the partials halves with each octave, before the hammer.
    pub(super) falls: f64,
    /// Below this pitch in hertz, the soundboard is too small to be loud.
    pub(super) radiates: f64,
    /// While the strings swing together.
    pub(super) ring: Ring,
    pub(super) after: Option<After>,
}

/// How far the partials of a string are from whole multiples.
#[derive(Debug, Clone, Copy)]
pub(super) enum Stiffness {
    Of(f64),
    /// Two curves over the keys, for the bass with its wound strings and for the treble.
    OfPiano,
}

/// What is left once the strings of a note swing against each other.
#[derive(Debug, Clone, Copy)]
pub(super) struct After {
    /// Its level against that of the start.
    pub(super) level: f64,
    /// Its pitch against that of the start.
    pub(super) detuned: f64,
    /// How many of the partials have it. In the others nobody hears it.
    pub(super) partials: u8,
    pub(super) ring: Ring,
}

impl Curve {
    /// The same at every pitch.
    const fn flat(value: f64) -> Self {
        Self {
            at: 440.0,
            value,
            doubles: 0.0,
            within: [0.0, f64::INFINITY],
        }
    }

    /// The same at every pitch, for a start.
    const fn at_middle_c(value: f64) -> Self {
        Self {
            at: 261.6,
            ..Self::flat(value)
        }
    }

    /// Its value for a note.
    pub(super) fn at(&self, hertz: f64) -> f64 {
        let [low, high] = self.within;
        let value = self.value * math::exp2(self.doubles * math::log2(hertz / self.at));
        math::clamp(value, low, high)
    }
}

/// Nothing is lost this way.
const NOTHING: f64 = f64::INFINITY;

impl Material {
    pub(super) const fn recipe(self) -> &'static Recipe {
        match self {
            Self::Vibraphone => &VIBRAPHONE,
            Self::Marimba => &MARIMBA,
            Self::Glockenspiel => &GLOCKENSPIEL,
            Self::TubularBell => &TUBULAR_BELL,
            Self::ChurchBell => &CHURCH_BELL,
            Self::SmallBell => &SMALL_BELL,
            Self::PluckedString => &PLUCKED_STRING,
            Self::Piano => &PIANO,
            Self::Own => &OWN,
        }
    }
}

/// Bars of aluminium. The ratios are those that the thesis "Acoustics of Bar Percussion Instruments"
/// (Ohio State University, 1970) has measured. How long they ring is measured.
static VIBRAPHONE: Recipe = Recipe {
    body: Body::Bar(Bar {
        tunings: &[
            Tuning {
                hertz: 220.0,
                ratios: [1.0, 4.01, 10.55, 17.33, 25.6],
            },
            Tuning {
                hertz: 440.0,
                ratios: [1.0, 4.02, 9.11, 13.88, 20.08],
            },
            Tuning {
                hertz: 880.0,
                ratios: [1.0, 3.79, 7.4, 11.56, 16.5],
            },
        ],
        // Chosen.
        resonator: 1.5,
        // The first partial has 10 to 17 s from F3 to F5, 9 at A5 and 6 at E6. The second one has 1 to
        // 4 s in the lower half and 0.3 to 0.6 in the upper one.
        ring: Ring {
            first: Curve::flat(16.0),
            falls: 1.4,
            quality: NOTHING,
            radiated: 14.0,
        },
    }),
    // Chosen so that the second partial falls behind towards the top, as measured. The places and the
    // noise are chosen.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.25,
            ..Curve::at_middle_c(1_100.0)
        },
        falls: 2.0,
    },
    places: Places {
        edge: 0.0,
        usual: 0.42,
        middle: 0.5,
    },
    knock: Knock {
        level: Curve::flat(0.12),
        band: [200.0, 2_500.0],
        seconds: 0.03,
    },
    release: Curve::flat(0.35),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: -2.0,
};

/// Bars of rosewood. The ratios are from the same thesis. It has none for the last places of the higher
/// bars, where these numbers go on as those before.
static MARIMBA: Recipe = Recipe {
    body: Body::Bar(Bar {
        tunings: &[
            Tuning {
                hertz: 110.0,
                ratios: [1.0, 4.03, 10.07, 17.9, 26.0],
            },
            Tuning {
                hertz: 220.0,
                ratios: [1.0, 4.01, 10.0, 16.86, 25.15],
            },
            Tuning {
                hertz: 440.0,
                ratios: [1.0, 4.04, 9.14, 15.0, 22.0],
            },
            Tuning {
                hertz: 880.0,
                ratios: [1.0, 3.32, 6.43, 10.3, 15.0],
            },
        ],
        // Chosen.
        resonator: 1.5,
        // Measured: from 8 s at C3 to 0.5 s at C7, which is a quality of about 600 for all partials.
        // The tubes of the lowest bars take more.
        ring: Ring {
            first: Curve::flat(25.0),
            falls: 0.0,
            quality: 600.0,
            radiated: NOTHING,
        },
    }),
    // Chosen so that of the highest bars only the first partial is heard, as measured. The places and
    // the noise are chosen.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.2,
            ..Curve::at_middle_c(800.0)
        },
        falls: 2.5,
    },
    places: Places {
        edge: 0.0,
        usual: 0.42,
        middle: 0.5,
    },
    knock: Knock {
        level: Curve::flat(0.3),
        band: [120.0, 1_600.0],
        seconds: 0.05,
    },
    // Nobody damps it.
    release: Curve::flat(4.0),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: 0.0,
};

/// Bars of steel. The ratios are from the same thesis.
static GLOCKENSPIEL: Recipe = Recipe {
    body: Body::Bar(Bar {
        tunings: &[
            Tuning {
                hertz: 885.0,
                ratios: [1.0, 2.72, 5.29, 8.64, 12.68],
            },
            Tuning {
                hertz: 1_777.0,
                ratios: [1.0, 2.69, 5.11, 8.25, 12.0],
            },
            Tuning {
                hertz: 3_552.0,
                ratios: [1.0, 2.62, 4.91, 7.8, 11.2],
            },
        ],
        // Chosen, with the mallet and the place: short bars give off little of their lowest partial.
        resonator: 0.4,
        // Measured: from 11 s at G5 to 2 s at C8, and a seventh of that for the second partial.
        ring: Ring {
            first: Curve {
                at: 1_000.0,
                value: 8.5,
                doubles: -1.0,
                within: [0.35, 20.0],
            },
            falls: 1.9,
            quality: NOTHING,
            radiated: NOTHING,
        },
    }),
    // Chosen so that hard and fast strikes are clearly brighter. In the first 0.1 s of recordings, the
    // middle of the spectrum is at 1.4 to 4.5 kHz if soft and at 6 to 8 kHz if loud. Here it is at 2.5
    // to 3.6 and at 4 to 7.6 kHz.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.4,
            ..Curve::at_middle_c(6_000.0)
        },
        falls: 2.5,
    },
    // Chosen: near the middle, the second partial is weak and the third one strong, as in recordings of
    // loud strikes. The noise is chosen as well.
    places: Places {
        edge: 0.0,
        usual: 0.45,
        middle: 0.5,
    },
    knock: Knock {
        level: Curve::flat(0.25),
        band: [2_000.0, 9_000.0],
        seconds: 0.02,
    },
    release: Curve::flat(2.5),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: 0.0,
};

/// Tubes of brass. The ratios are those of the theory of thin bars.
static TUBULAR_BELL: Recipe = Recipe {
    body: Body::Tube(Tube {
        partials: 10,
        // Measured: those that give the pitch are 15 to 20 dB louder than those below.
        radiates: 1_100.0,
        // Measured: whichever the note, more than 20 s at 500 Hz, about 10 at 1.2 kHz, 4 at 2 kHz and
        // 2 at 2.8 kHz.
        ring: Ring {
            first: Curve::flat(30.0),
            falls: 0.0,
            quality: NOTHING,
            radiated: 25.0,
        },
    }),
    // Chosen, as are the places and the noise.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.3,
            ..Curve::at_middle_c(1_800.0)
        },
        falls: 2.0,
    },
    places: Places {
        edge: 0.0,
        usual: 0.01,
        middle: 0.4,
    },
    knock: Knock {
        level: Curve::flat(0.12),
        band: [500.0, 5_000.0],
        seconds: 0.04,
    },
    release: Curve::flat(1.2),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: -3.0,
};

/// A bell of bronze. The ratios are those to which founders tune hum, prime, tierce, quint and nominal,
/// and the usual ones above that.
static CHURCH_BELL: Recipe = Recipe {
    body: Body::Bell(Bell {
        pitch: 1.0,
        // The levels are chosen.
        partials: &[
            Pair {
                pitches: [0.5, 0.5002],
                half_waves: 0.5,
                level: 0.5,
            },
            Pair {
                pitches: [1.0, 1.0004],
                half_waves: 1.5,
                level: 0.8,
            },
            Pair {
                pitches: [1.2, 1.20048],
                half_waves: 0.5,
                level: 1.0,
            },
            Pair {
                pitches: [1.5, 1.5006],
                half_waves: 1.5,
                level: 0.35,
            },
            Pair {
                pitches: [2.0, 2.0008],
                half_waves: 1.5,
                level: 1.2,
            },
            Pair {
                pitches: [2.5, 2.501],
                half_waves: 1.5,
                level: 0.4,
            },
            Pair {
                pitches: [2.67, 2.671_068],
                half_waves: 1.5,
                level: 0.35,
            },
            Pair {
                pitches: [3.0, 3.0012],
                half_waves: 1.5,
                level: 0.9,
            },
            Pair {
                pitches: [4.0, 4.0016],
                half_waves: 1.5,
                level: 0.8,
            },
            Pair {
                pitches: [5.33, 5.332_132],
                half_waves: 1.5,
                level: 0.5,
            },
        ],
        other_half: 1.0,
        // Chosen: a usual quality of bronze.
        ring: Ring {
            first: Curve::flat(30.0),
            falls: 0.0,
            quality: 1_000.0,
            radiated: NOTHING,
        },
    }),
    // Chosen, as are the places and the noise.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.5,
            ..Curve::at_middle_c(1_500.0)
        },
        falls: 2.0,
    },
    places: Places {
        edge: 0.0,
        usual: 0.05,
        middle: 0.8,
    },
    knock: Knock {
        level: Curve::flat(0.12),
        band: [800.0, 6_000.0],
        seconds: 0.05,
    },
    release: Curve::flat(4.0),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: -1.0,
};

/// A handbell. The pitches of its pairs are those of the one in the table of modes of the Csound
/// manual.
static SMALL_BELL: Recipe = Recipe {
    body: Body::Bell(Bell {
        pitch: 1_312.0,
        // The levels are chosen.
        partials: &[
            Pair {
                pitches: [1_312.0, 1_314.5],
                half_waves: 0.5,
                level: 1.0,
            },
            Pair {
                pitches: [2_353.3, 2_362.9],
                half_waves: 1.5,
                level: 0.75,
            },
            Pair {
                pitches: [3_306.5, 3_309.4],
                half_waves: 1.5,
                level: 0.63,
            },
            Pair {
                pitches: [3_923.8, 3_928.2],
                half_waves: 1.5,
                level: 0.58,
            },
            Pair {
                pitches: [4_966.6, 4_993.7],
                half_waves: 1.5,
                level: 0.51,
            },
            Pair {
                pitches: [5_994.4, 6_003.0],
                half_waves: 1.5,
                level: 0.47,
            },
            Pair {
                pitches: [6_598.9, 6_619.7],
                half_waves: 1.5,
                level: 0.45,
            },
            Pair {
                pitches: [7_753.2, 7_971.7],
                half_waves: 1.5,
                level: 0.41,
            },
            Pair {
                pitches: [8_413.1, 8_453.3],
                half_waves: 1.5,
                level: 0.39,
            },
            Pair {
                pitches: [9_292.4, 9_305.2],
                half_waves: 1.5,
                level: 0.38,
            },
        ],
        // A strike excites one half more than the other, so the pair never beats to silence.
        other_half: 0.3,
        // Chosen.
        ring: Ring {
            first: Curve {
                at: 1_312.0,
                value: 4.0,
                doubles: -0.5,
                within: [0.35, 20.0],
            },
            falls: 1.0,
            quality: NOTHING,
            radiated: NOTHING,
        },
    }),
    // Chosen, as are the places and the noise.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.4,
            ..Curve::at_middle_c(2_200.0)
        },
        falls: 2.0,
    },
    places: Places {
        edge: 0.0,
        usual: 0.05,
        middle: 0.8,
    },
    knock: Knock {
        level: Curve::flat(0.08),
        band: [2_500.0, 10_000.0],
        seconds: 0.03,
    },
    release: Curve::flat(0.6),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: 0.5,
};

/// A string of steel. Its partials are those of the theory of a string that is plucked.
static PLUCKED_STRING: Recipe = Recipe {
    body: Body::String(Strings {
        partials: 64,
        // Chosen, as are the times.
        stiffness: Stiffness::Of(0.000_06),
        falls: 1.0,
        radiates: 0.0,
        ring: Ring {
            first: Curve {
                at: 110.0,
                value: 9.0,
                doubles: -0.45,
                within: [0.35, 30.0],
            },
            falls: 0.0,
            quality: 3_000.0,
            radiated: NOTHING,
        },
        after: None,
    }),
    mallet: Mallet {
        contact: Curve {
            doubles: 0.2,
            ..Curve::at_middle_c(2_500.0)
        },
        falls: 2.0,
    },
    places: Places {
        edge: 0.03,
        usual: 0.19,
        middle: 0.5,
    },
    knock: Knock {
        level: Curve::flat(0.15),
        band: [1_000.0, 7_000.0],
        seconds: 0.025,
    },
    release: Curve::flat(0.12),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: -1.5,
};

/// Strings of steel and a hammer of felt. How they ring, how bright they are and how they knock is
/// measured. The stiffness is that of published curves.
static PIANO: Recipe = Recipe {
    body: Body::String(Strings {
        partials: 64,
        stiffness: Stiffness::OfPiano,
        falls: 0.5,
        radiates: 60.0,
        // Measured, together with what follows: the first partial loses about 8 dB in half a second at
        // C4, 14 at C5, 18 at C6 and 30 at C7.
        ring: Ring {
            first: Curve {
                doubles: -0.75,
                within: [0.2, 20.0],
                ..Curve::at_middle_c(4.2)
            },
            falls: 0.3,
            quality: 8_000.0,
            radiated: NOTHING,
        },
        // After 1 s, 14 to 20 dB are gone at C4, 15 to 26 at C5, 16 to 24 at C6 and 29 to 47 at C7.
        // After 3 s, 26 to 31 are gone at C4 and 30 to 43 at C5. C6 is that of the one that rings longest,
        // which loses 39.
        after: Some(After {
            level: 0.25,
            detuned: 1.000_4,
            partials: 16,
            ring: Ring {
                first: Curve {
                    doubles: -0.5,
                    within: [0.35, 40.0],
                    ..Curve::at_middle_c(17.0)
                },
                falls: 0.3,
                quality: 15_000.0,
                radiated: NOTHING,
            },
        }),
    }),
    // Chosen so that the second and third partial are as far behind the first as measured, from C3 up:
    // at C6 by 10 to 17 and by 18 to 31 dB.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.1,
            ..Curve::at_middle_c(700.0)
        },
        falls: 3.0,
    },
    // Theory: a hammer strikes at about an eighth.
    places: Places {
        edge: 0.03,
        usual: 0.12,
        middle: 0.5,
    },
    // Measured from C4 up: against the first partial, what is below it has about -13 dB at C4, -9 at C6
    // and -3 at C8, and 5 to 20 dB less after 0.1 s.
    knock: Knock {
        level: Curve {
            doubles: 0.6,
            within: [0.18, 0.55],
            ..Curve::at_middle_c(0.18)
        },
        band: [60.0, 700.0],
        seconds: 0.45,
    },
    release: Curve {
        doubles: -0.25,
        ..Curve::at_middle_c(0.25)
    },
    // The highest strings have no dampers.
    undamped_from: 1_450.0,
    // Octaves are as wide as this on the two grand pianos.
    stretch: 0.03,
    level: 0.0,
};

/// What an application gives has its own levels. This is what strikes it.
static OWN: Recipe = Recipe {
    body: Body::Own,
    mallet: Mallet {
        contact: Curve::flat(2_000.0),
        falls: 2.0,
    },
    places: Places {
        edge: 0.0,
        usual: 0.5,
        middle: 1.0,
    },
    knock: Knock {
        level: Curve::flat(0.12),
        band: [300.0, 4_000.0],
        seconds: 0.03,
    },
    release: Curve::flat(0.5),
    undamped_from: f64::INFINITY,
    stretch: 0.0,
    level: 0.0,
};

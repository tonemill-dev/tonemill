//! What the materials are, as numbers. To tune them, nothing else has to be read.
//!
//! The bars, the tubes and the piano follow recordings of the Versilian Community Sample Library
//! (<https://github.com/sgossner/VCSL>), which are in the public domain under CC0, and the theory of
//! bars, tubes and strings. The ear has decided the rest.
//!
//! What the church bell should come close to was found by listening to and measuring these recordings, of
//! which nothing is copied here. Both are under CC BY 4.0
//! (<https://creativecommons.org/licenses/by/4.0/>):
//!
//! - "Lurie Carillon samples", recorded and edited by Isaac Levine with the assistance of Ashton Baker,
//!   Rowena Ng, Rachael Park and Anjana Rajagopal
//!   (<https://gobluebells.wordpress.com/2016/09/21/lurie-carillon-samples/>).
//! - "WWS Bellfoundry8211firsttrialofthebell" by Work With Sounds / Museum of Municipal Engineering
//!   (<https://commons.wikimedia.org/wiki/File:WWS_Bellfoundry8211firsttrialofthebell.ogg>).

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
    /// The key in the middle of those that such an instrument usually has, which lies neither to the left
    /// nor to the right.
    pub(super) middle: f64,
    /// How far notes three octaves from there, and all beyond, lie to one side, from 0 to 0.5. More makes
    /// the keys wider, and a part that stays among low or high ones leans as a whole.
    pub(super) wide: f64,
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

/// The usual mallet, hammer, clapper or pick.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mallet {
    /// Up to about here it excites everything, in hertz. It is half the inverse of the time for which
    /// it touches: small things are struck with small mallets, which leave sooner.
    pub(super) contact: Curve,
    /// Above that, what it excites falls by so many times 6 dB with each octave. More makes a soft strike
    /// rounder.
    pub(super) falls: f64,
    /// By how many octaves the control for hardness moves `contact`, down to felt and up to metal. More
    /// makes the ends of the control differ more.
    pub(super) reach: [f64; 2],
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
    /// Whether all partials begin in step, as one push starts them. Then they add up to a click, which
    /// is as bright as the mallet lets it be. Otherwise they begin either way up, and the strike is round.
    pub(super) clicks: bool,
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
    /// How little the material itself loses with each cycle. Lower is more like wood, where high notes
    /// are short, and higher more like metal.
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
    /// Below this pitch in hertz it is too thin to be loud. Higher, the partials below the pitch that is
    /// heard fall behind, and the note is clearer and thinner.
    pub(super) radiates: f64,
    /// Up to this pitch in hertz, all tubes are as thick as each other. Those above are smaller copies of
    /// this one, whose partials nearly keep their balance, but for the mallet. With a higher number,
    /// high notes sound more like a chord, as their lower partials win.
    pub(super) copied_from: f64,
    pub(super) ring: Ring,
}

/// A bell, whose halves are never quite the same, so that each partial is a pair that beats.
#[derive(Debug)]
pub(super) struct Bell {
    pub(super) partials: &'static [Pair],
    pub(super) above: Above,
    /// How loud the weaker one of each pair is against the other. At 1 each partial swells and is gone
    /// by turns, and at 0 the bell stands as still as an electric one.
    pub(super) weaker: f64,
    pub(super) ring: Ring,
}

/// A partial of a bell.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pair {
    /// As a multiple of the pitch of the note.
    pub(super) pitch: f64,
    /// By which part of its pitch the weaker one is higher. More makes it beat faster. Each partial has
    /// one of its own, or the beats run through the whole bell in one sweep.
    pub(super) apart: f64,
    /// Half a wave between the rim and the top for each circle around the bell that stands still. It says
    /// how a partial fades when the clapper strikes further up.
    pub(super) half_waves: f64,
    /// Before the clapper, which excites high ones less, by the pitch of the note.
    pub(super) level: Curve,
    /// How long it rings, as a multiple of what is usual for its pitch.
    pub(super) rings: f64,
}

/// The many partials of a bell above those that have a name. No one hears them one by one, but they make a
/// clapper ring where it hits. They lie at irregular distances, each a little further from the next.
#[derive(Debug, Clone, Copy)]
pub(super) struct Above {
    /// Those of the largest bells. Fewer sound like glass, and more like a cymbal.
    pub(super) partials: u8,
    /// Where they begin, as a multiple of the pitch of the note, and where they end in hertz.
    pub(super) from: f64,
    pub(super) to: f64,
    /// The level of the lowest one, before the clapper. More makes the strike brighter.
    pub(super) level: f64,
    /// By how many times 6 dB they get weaker with each octave. Less makes the strike sharper.
    pub(super) falls: f64,
    /// How long they ring, as a multiple of what is usual for their pitch. Less turns the ring of the
    /// strike into a tick.
    pub(super) rings: f64,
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

/// How far most mallets go.
const REACH: [f64; 2] = [2.5, 2.5];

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

/// Bars of aluminium. The ratios are from the thesis "Acoustics of Bar Percussion Instruments" (Ohio
/// State University, 1970).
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
        resonator: 1.5,
        // The first partial rings on long after the others. A higher `falls` leaves it alone sooner.
        ring: Ring {
            first: Curve::flat(16.0),
            falls: 1.4,
            quality: NOTHING,
            radiated: 14.0,
        },
    }),
    // The second partial falls behind towards the top. More `doubles` keeps high notes brighter.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.25,
            ..Curve::at_middle_c(1_100.0)
        },
        falls: 2.0,
        reach: REACH,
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
        clicks: false,
    },
    release: Curve::flat(0.35),
    undamped_from: f64::INFINITY,
    middle: 71.0,
    // Nearly all of a note is its first partial, so only its place makes a part wide.
    wide: 0.5,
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
        resonator: 1.5,
        // Wood loses a part of its energy with each cycle, so low notes ring and high ones are dry. The
        // tubes of the lowest bars take more, which is what `first` is for.
        ring: Ring {
            first: Curve::flat(25.0),
            falls: 0.0,
            quality: 600.0,
            radiated: NOTHING,
        },
    }),
    // Of the highest bars only the first partial is heard. More `doubles` brings back the others.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.2,
            ..Curve::at_middle_c(800.0)
        },
        falls: 2.5,
        reach: REACH,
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
        clicks: false,
    },
    // Nobody damps it.
    release: Curve::flat(4.0),
    undamped_from: f64::INFINITY,
    middle: 62.0,
    wide: 0.5,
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
        // Short bars give off little of their lowest partial. More makes the note rounder.
        resonator: 0.4,
        // Low bars ring much longer than high ones, and the second partial is soon gone.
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
    // Hard and fast strikes are clearly brighter than soft ones. A lower `contact` makes all of them
    // softer, as with a mallet of rubber.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.4,
            ..Curve::at_middle_c(6_000.0)
        },
        falls: 2.5,
        reach: REACH,
    },
    // Near the middle, the second partial is weak and the third one strong. Further out they change
    // places.
    places: Places {
        edge: 0.0,
        usual: 0.45,
        middle: 0.5,
    },
    knock: Knock {
        level: Curve::flat(0.25),
        band: [2_000.0, 9_000.0],
        seconds: 0.02,
        clicks: false,
    },
    release: Curve::flat(2.5),
    undamped_from: f64::INFINITY,
    middle: 94.0,
    wide: 0.25,
    stretch: 0.0,
    level: 0.0,
};

/// Tubes of brass. The ratios are those of the theory of thin bars.
static TUBULAR_BELL: Recipe = Recipe {
    body: Body::Tube(Tube {
        // Those far above the note are the ring of the hammer.
        partials: 24,
        // Those that give the pitch are much louder than those below.
        radiates: 1_100.0,
        // Just above C5.
        copied_from: 523.5,
        // Whichever the note, the lows ring on and the highs are soon gone. A higher `radiated` keeps
        // the bell bright.
        ring: Ring {
            first: Curve::flat(30.0),
            falls: 0.0,
            quality: NOTHING,
            radiated: 25.0,
        },
    }),
    mallet: Mallet {
        contact: Curve {
            doubles: 0.3,
            ..Curve::at_middle_c(1_800.0)
        },
        falls: 2.0,
        reach: REACH,
    },
    places: Places {
        edge: 0.0,
        usual: 0.01,
        middle: 0.4,
    },
    knock: Knock {
        level: Curve::flat(0.12),
        band: [500.0, 5_000.0],
        seconds: 0.01,
        clicks: true,
    },
    release: Curve::flat(1.2),
    undamped_from: f64::INFINITY,
    middle: 69.0,
    wide: 0.25,
    stretch: 0.0,
    level: -3.0,
};

/// A bell of bronze, struck by its clapper. Founders tune hum, prime, tierce, quint and nominal. The ear
/// finds the pitch from the nominal and the third and the fourth octave of the rim, which stretch more
/// and more, and a bell without them, or with short ones, sounds like an electric piano.
static CHURCH_BELL: Recipe = Recipe {
    body: Body::Bell(Bell {
        partials: &[
            // The hum, on which a bell ends.
            Pair {
                pitch: 0.5,
                apart: 0.0011,
                half_waves: 0.5,
                level: Curve::flat(0.3),
                rings: 2.4,
            },
            // The prime and the tierce. In low notes the ear cannot part them, and they rub against each
            // other. A higher `doubles` keeps low notes calmer, and a lower one makes them darker.
            Pair {
                pitch: 1.0,
                apart: 0.0007,
                half_waves: 1.5,
                level: Curve {
                    doubles: 0.5,
                    within: [0.0, 0.8],
                    ..Curve::at_middle_c(0.8)
                },
                rings: 1.0,
            },
            // The tierce, a minor third above the prime.
            Pair {
                pitch: 1.195,
                apart: 0.0013,
                half_waves: 0.5,
                level: Curve {
                    doubles: 1.0,
                    within: [0.0, 1.0],
                    ..Curve::at_middle_c(1.0)
                },
                rings: 1.0,
            },
            // The quint.
            Pair {
                pitch: 1.5,
                apart: 0.0021,
                half_waves: 1.5,
                level: Curve::flat(0.12),
                rings: 0.6,
            },
            // The nominal, which together with those at 3 and 4.15 gives the pitch.
            Pair {
                pitch: 2.0,
                apart: 0.00045,
                half_waves: 1.5,
                level: Curve::flat(1.1),
                rings: 0.9,
            },
            // The tenths and the eleventh, which color the stroke.
            Pair {
                pitch: 2.52,
                apart: 0.0017,
                half_waves: 1.5,
                level: Curve::flat(0.1),
                rings: 0.4,
            },
            Pair {
                pitch: 2.61,
                apart: 0.0009,
                half_waves: 1.5,
                level: Curve::flat(0.2),
                rings: 0.5,
            },
            Pair {
                pitch: 2.67,
                apart: 0.0012,
                half_waves: 1.5,
                level: Curve::flat(0.1),
                rings: 0.8,
            },
            // The twelfth.
            Pair {
                pitch: 3.0,
                apart: 0.0006,
                half_waves: 1.5,
                level: Curve::flat(0.55),
                rings: 1.0,
            },
            Pair {
                pitch: 3.29,
                apart: 0.0015,
                half_waves: 1.5,
                level: Curve::flat(0.06),
                rings: 0.8,
            },
            Pair {
                pitch: 3.75,
                apart: 0.001,
                half_waves: 1.5,
                level: Curve::flat(0.06),
                rings: 0.4,
            },
            // The upper octave.
            Pair {
                pitch: 4.15,
                apart: 0.00035,
                half_waves: 1.5,
                level: Curve::flat(0.55),
                rings: 1.0,
            },
            Pair {
                pitch: 4.5,
                apart: 0.0008,
                half_waves: 1.5,
                level: Curve::flat(0.07),
                rings: 0.8,
            },
            Pair {
                pitch: 4.77,
                apart: 0.0014,
                half_waves: 1.5,
                level: Curve::flat(0.06),
                rings: 0.5,
            },
            // Those of the rim above it have more level than those between them.
            Pair {
                pitch: 5.42,
                apart: 0.0005,
                half_waves: 1.5,
                level: Curve::flat(0.25),
                rings: 1.0,
            },
            Pair {
                pitch: 6.05,
                apart: 0.001_3,
                half_waves: 1.5,
                level: Curve::flat(0.05),
                rings: 0.7,
            },
            Pair {
                pitch: 6.78,
                apart: 0.0004,
                half_waves: 1.5,
                level: Curve::flat(0.16),
                rings: 0.9,
            },
            Pair {
                pitch: 8.2,
                apart: 0.00055,
                half_waves: 1.5,
                level: Curve::flat(0.1),
                rings: 0.9,
            },
            Pair {
                pitch: 9.66,
                apart: 0.0003,
                half_waves: 1.5,
                level: Curve::flat(0.07),
                rings: 0.9,
            },
        ],
        above: Above {
            partials: 42,
            from: 10.6,
            to: 15_000.0,
            level: 0.08,
            falls: 0.1,
            rings: 0.8,
        },
        weaker: 0.35,
        // Larger bells ring longer, and high partials nearly as long as low ones.
        ring: Ring {
            first: Curve {
                doubles: -0.55,
                within: [1.0, 30.0],
                ..Curve::at_middle_c(9.0)
            },
            falls: 0.25,
            quality: NOTHING,
            radiated: 60.0,
        },
    }),
    mallet: Mallet {
        // The clapper is iron. A lower number makes it wood, and felt lies at the low end of `reach`.
        contact: Curve {
            doubles: 0.3,
            ..Curve::at_middle_c(1_800.0)
        },
        falls: 2.0,
        reach: [4.0, 2.5],
    },
    places: Places {
        edge: 0.0,
        usual: 0.05,
        middle: 0.8,
    },
    knock: Knock {
        // Shorter than noise that can be told from a click.
        level: Curve::flat(0.12),
        band: [800.0, 7_000.0],
        seconds: 0.004,
        clicks: true,
    },
    release: Curve::flat(4.0),
    undamped_from: f64::INFINITY,
    middle: 57.0,
    wide: 0.25,
    stretch: 0.0,
    level: -1.0,
};

/// A handbell, of which founders tune only the lowest partial and the twelfth above it. The lowest one
/// rings on nearly alone. The others give the stroke its ring and are soon gone, each at its own pace.
static SMALL_BELL: Recipe = Recipe {
    body: Body::Bell(Bell {
        partials: &[
            // The note itself.
            Pair {
                pitch: 1.0,
                apart: 0.0011,
                half_waves: 0.5,
                level: Curve::flat(1.0),
                rings: 1.0,
            },
            // The octave, which founders avoid.
            Pair {
                pitch: 2.0,
                apart: 0.0023,
                half_waves: 0.5,
                level: Curve::flat(0.1),
                rings: 0.9,
            },
            // The twelfth, which they tune.
            Pair {
                pitch: 3.0,
                apart: 0.0007,
                half_waves: 0.5,
                level: Curve::flat(0.5),
                rings: 0.9,
            },
            // The ring of the stroke.
            Pair {
                pitch: 3.53,
                apart: 0.0019,
                half_waves: 1.5,
                level: Curve::flat(0.45),
                rings: 0.35,
            },
            Pair {
                pitch: 4.24,
                apart: 0.0009,
                half_waves: 1.5,
                level: Curve::flat(0.35),
                rings: 0.6,
            },
            Pair {
                pitch: 4.86,
                apart: 0.0026,
                half_waves: 1.5,
                level: Curve::flat(0.3),
                rings: 0.3,
            },
            Pair {
                pitch: 5.57,
                apart: 0.0013,
                half_waves: 0.5,
                level: Curve::flat(0.4),
                rings: 0.5,
            },
            Pair {
                pitch: 6.71,
                apart: 0.0008,
                half_waves: 1.5,
                level: Curve::flat(0.25),
                rings: 0.35,
            },
            Pair {
                pitch: 7.64,
                apart: 0.0016,
                half_waves: 1.5,
                level: Curve::flat(0.25),
                rings: 0.25,
            },
            Pair {
                pitch: 8.93,
                apart: 0.0006,
                half_waves: 0.5,
                level: Curve::flat(0.25),
                rings: 0.4,
            },
            Pair {
                pitch: 10.7,
                apart: 0.001,
                half_waves: 1.5,
                level: Curve::flat(0.2),
                rings: 0.25,
            },
        ],
        above: Above {
            partials: 24,
            from: 11.9,
            to: 16_000.0,
            level: 0.15,
            falls: 0.5,
            rings: 0.3,
        },
        weaker: 0.25,
        ring: Ring {
            first: Curve {
                doubles: -0.5,
                within: [0.5, 20.0],
                ..Curve::at_middle_c(9.0)
            },
            falls: 0.6,
            quality: NOTHING,
            radiated: NOTHING,
        },
    }),
    mallet: Mallet {
        // The clapper has a tip of hard plastic. A lower number makes it leather or felt.
        contact: Curve {
            doubles: 0.4,
            ..Curve::at_middle_c(2_800.0)
        },
        falls: 2.0,
        reach: [4.0, 2.5],
    },
    places: Places {
        edge: 0.0,
        usual: 0.05,
        middle: 0.8,
    },
    knock: Knock {
        level: Curve::flat(0.08),
        band: [2_500.0, 10_000.0],
        seconds: 0.004,
        clicks: true,
    },
    release: Curve::flat(0.6),
    undamped_from: f64::INFINITY,
    middle: 78.0,
    wide: 0.25,
    stretch: 0.0,
    level: 0.5,
};

/// A string of steel. Its partials are those of the theory of a string that is plucked.
static PLUCKED_STRING: Recipe = Recipe {
    body: Body::String(Strings {
        partials: 64,
        // More makes the string sound like a bar.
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
        reach: REACH,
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
        clicks: false,
    },
    release: Curve::flat(0.12),
    undamped_from: f64::INFINITY,
    middle: 60.0,
    wide: 0.25,
    stretch: 0.0,
    level: -1.5,
};

/// Strings of steel and a hammer of felt. The stiffness is that of published curves.
static PIANO: Recipe = Recipe {
    body: Body::String(Strings {
        partials: 64,
        stiffness: Stiffness::OfPiano,
        falls: 0.5,
        radiates: 60.0,
        // The start of a note, which falls fast, and faster towards the top.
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
        // What sings on after that. More `level` makes a note sing sooner and louder.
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
    // The felt keeps the higher partials behind the first one. A higher `contact` is a harder hammer.
    mallet: Mallet {
        contact: Curve {
            doubles: 0.1,
            ..Curve::at_middle_c(700.0)
        },
        falls: 3.0,
        reach: REACH,
    },
    // A hammer strikes at about an eighth.
    places: Places {
        edge: 0.03,
        usual: 0.12,
        middle: 0.5,
    },
    // The thud of the keys and the frame, which is heard most in high notes.
    knock: Knock {
        level: Curve {
            doubles: 0.6,
            within: [0.18, 0.55],
            ..Curve::at_middle_c(0.18)
        },
        band: [60.0, 700.0],
        seconds: 0.45,
        clicks: false,
    },
    release: Curve {
        doubles: -0.25,
        ..Curve::at_middle_c(0.25)
    },
    // The highest strings have no dampers.
    undamped_from: 1_450.0,
    // Octaves are a little wider than pure, as on a grand piano.
    middle: 64.0,
    wide: 0.25,
    stretch: 0.03,
    level: 0.0,
};

/// What an application gives has its own levels. This is what strikes it.
static OWN: Recipe = Recipe {
    body: Body::Own,
    mallet: Mallet {
        contact: Curve::flat(2_000.0),
        falls: 2.0,
        reach: REACH,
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
        clicks: false,
    },
    release: Curve::flat(0.5),
    undamped_from: f64::INFINITY,
    middle: 60.0,
    wide: 0.25,
    stretch: 0.0,
    level: 0.0,
};

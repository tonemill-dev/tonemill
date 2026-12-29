//! The names of what a parameter can choose from.

use crate::tools::{Detector, GlideNotes, GlideTime, NoiseColour, Slope, SlowWave, VoiceMode};

/// Gives choices the names by which a parameter knows them. They are permanent.
macro_rules! names {
    ($($type:ident { $($choice:ident: $name:literal,)* })*) => {
        $(impl ::tonemill_core::parameter::Choice for $type {
            const ALL: &'static [Self] = &[$(Self::$choice),*];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$choice => $name,)*
                }
            }
        })*
    };
}
pub(crate) use names;

// What nodes share. The tools know nothing of parameters.
names! {
    Detector {
        MeanLevel: "mean level",
        Peaks: "peaks",
    }
    VoiceMode {
        Poly: "poly",
        Mono: "mono",
        Legato: "legato",
    }
    GlideTime {
        Step: "for each step",
        Octave: "for each octave",
    }
    GlideNotes {
        Overlapping: "overlapping",
        All: "all",
    }
    NoiseColour {
        White: "white",
        Pink: "pink",
        Brown: "brown",
    }
    Slope {
        Db12: "12 dB",
        Db24: "24 dB",
    }
    SlowWave {
        Sine: "sine",
        Triangle: "triangle",
        Rise: "rise",
        Fall: "fall",
        Square: "square",
        Random: "random",
        Wander: "wander",
    }
}

//! The names of what a parameter can choose from.

use crate::tools::{GlideNotes, GlideTime, NoiseColour, Slope, VoiceMode};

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

// What instruments share. The tools know nothing of parameters.
names! {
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
}

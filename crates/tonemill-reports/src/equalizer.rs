//! The report on the equalizer: its graphs, and the numbers in its text.

mod facts;
mod listen;
pub(crate) mod measure;
#[cfg(test)]
mod tests;

use crate::measure::{RATE, rate_from};
use crate::music;
use crate::report::{Axis, Comparison, Control, Graph, Report};
use crate::rig::Layout;
use measure::{FAST, SLOW};

pub(crate) const REPORT: Report = Report {
    name: "equalizer",
    node: || measure::empty(48_000, Layout::stereo(), 1),
    graphs: GRAPHS,
    comparisons: COMPARISONS,
    facts: facts::all,
    facts_of_cost: facts::of_cost,
};

const KINDS: &[&str] = &[
    "bell",
    "low shelf",
    "high shelf",
    "low cut 12 dB",
    "low cut 24 dB",
    "high cut 12 dB",
    "high cut 24 dB",
];
/// Those that have a gain, and so can react to level.
const WITH_GAIN: &[&str] = &["bell", "low shelf", "high shelf"];
const CUTS: &[&str] = &["low cut", "high cut"];

const KIND: Control = Control::choice("kind", "Kind", KINDS, "bell");
const KIND_WITH_GAIN: Control = Control::choice("kind", "Kind", WITH_GAIN, "bell");
const fn frequency(default: f64) -> Control {
    Control::number("frequency", "Frequency", "Hz", [20.0, 40_000.0], default).logarithmic()
}

const fn gain(default: f64) -> Control {
    Control::number("gain", "Gain", "dB", [-18.0, 18.0], default).only_with("kind", WITH_GAIN)
}

const fn q(default: f64) -> Control {
    Control::number("q", "Q", "", [0.1, 10.0], default).logarithmic()
}

const fn attack(default: f64) -> Control {
    Control::number("attack", "Attack", "ms", [1.0, 500.0], default).logarithmic()
}

const fn release(default: f64) -> Control {
    Control::number("release", "Release", "ms", [10.0, 1_000.0], default).logarithmic()
}

const fn ratio(default: f64) -> Control {
    Control::number("ratio", "Ratio", "", [0.5, 20.0], default).logarithmic()
}

const fn level(low: f64, high: f64) -> Axis {
    Axis::new("Gain", "dB", low, high)
}

/// One band that is hard to get right: close below 20 kHz, at every rate.
const HIGH_BAND: &[Control] = &[KIND, frequency(12_000.0), gain(12.0), q(1.0)];

/// The gains of several bands together.
const SHELF: Control = Control::number("shelf", "Low shelf, 120 Hz", "dB", [-18.0, 18.0], 4.0);
const LOW: Control = Control::number("low", "Bell, 400 Hz", "dB", [-18.0, 18.0], -5.0);
const HIGH: Control = Control::number("high", "Bell, 3 kHz", "dB", [-18.0, 18.0], 4.0);
const AIR: Control = Control::number("air", "High shelf, 9 kHz", "dB", [-18.0, 18.0], 6.0);

const COMPARISONS: &[Comparison] = &[
    Comparison {
        name: "hear-mix",
        sides: ["Without", "With five bands"],
        controls: &[SHELF, LOW, HIGH, AIR],
        make: listen::mix,
    },
    Comparison {
        name: "hear-band",
        sides: ["Without", "With the band"],
        controls: &[
            Control::choice("sound", "Sound", music::NAMES, "all together"),
            KIND,
            frequency(1_000.0),
            gain(12.0),
            q(3.0),
        ],
        make: listen::one_band,
    },
    Comparison {
        name: "hear-reaction",
        sides: ["Standing still", "Making room"],
        controls: &[
            Control::number("threshold", "Threshold", "dB", [-60.0, 0.0], -40.0),
            ratio(8.0),
            attack(3.0),
            release(120.0),
        ],
        make: listen::making_room,
    },
    Comparison {
        name: "hear-leap",
        sides: ["In a line", "At once"],
        controls: &[
            Control::number("gain", "Gain", "dB", [0.0, 18.0], 18.0),
            Control::number("time", "Length of the line", "ms", [5.0, 250.0], 50.0).logarithmic(),
        ],
        make: listen::leap,
    },
];

const GRAPHS: &[Graph] = &[
    Graph::bode(
        "bode",
        level(-6.0, 15.0),
        &[
            KIND,
            frequency(12_000.0),
            gain(12.0),
            q(1.0),
            rate_from("44.1 kHz"),
        ],
        measure::bode,
    )
    .with_plane(),
    Graph::stored(
        "worst-by-frequency",
        Axis::new("Frequency of the band", "Hz", 20.0, 40_000.0).logarithmic(),
        Axis::new("Largest difference", "dB", 0.0, 0.6),
        measure::worst_by_frequency,
    ),
    Graph::live(
        "bands",
        Axis::frequency(),
        level(-18.0, 12.0),
        &[SHELF, LOW, HIGH, AIR, RATE],
        measure::bands,
    ),
    Graph::live(
        "deviation",
        Axis::frequency(),
        Axis::new("Difference from the model", "dB", -1.0, 1.0),
        HIGH_BAND,
        measure::deviation,
    ),
    Graph::stored(
        "worst-by-q",
        Axis::new("Q", "", 0.1, 10.0).logarithmic(),
        Axis::new("Largest difference", "dB", 0.0, 3.0),
        measure::worst_by_q,
    ),
    Graph::live(
        "gains",
        Axis::frequency(),
        level(-20.0, 20.0),
        &[KIND_WITH_GAIN, frequency(1_000.0), q(1.0), RATE],
        measure::gains,
    ),
    Graph::live(
        "widths",
        Axis::frequency(),
        level(-6.0, 15.0),
        &[KIND, frequency(1_000.0), gain(12.0), RATE],
        measure::widths,
    ),
    Graph::live(
        "cuts",
        Axis::frequency(),
        level(-60.0, 6.0),
        &[
            Control::choice("side", "Kind", CUTS, "high cut"),
            frequency(5_000.0),
            q(0.707),
            RATE,
        ],
        measure::cuts,
    ),
    Graph::live(
        "group-delay",
        Axis::frequency(),
        Axis::new("Group delay", "ms", -1.0, 6.0),
        &[KIND, frequency(100.0), gain(12.0), q(1.0)],
        measure::group_delay,
    ),
    Graph::live(
        "impulse",
        Axis::new("Time", "ms", -0.5, 10.0),
        Axis::new("Level of a sample", "", -0.2, 0.4).fixed(),
        &[KIND, frequency(1_000.0), gain(12.0), RATE],
        measure::impulse,
    ),
    Graph::live(
        "step",
        Axis::new("Time", "ms", 0.0, 100.0),
        Axis::new("Level", "", 0.0, 2.5),
        HIGH_BAND,
        measure::step,
    ),
    Graph::live(
        "static",
        Axis::new("Level that comes in", "dB", -60.0, 0.0),
        Axis::new("Level that comes out", "dB", -60.0, 30.0),
        &[
            Control::number("threshold", "Threshold", "dB", [-60.0, 0.0], -30.0),
            Control::number("range", "Range", "dB", [0.0, 36.0], 36.0),
        ],
        measure::static_curve,
    ),
    Graph::live(
        "reaction",
        Axis::new("Time", "ms", -20.0, 800.0),
        level(-15.0, 1.0),
        &[attack(10.0), release(150.0), ratio(4.0)],
        measure::reaction,
    ),
    Graph::live(
        "reaction-by-frequency",
        Axis::frequency(),
        level(-10.0, 8.0),
        &[KIND_WITH_GAIN, gain(6.0), q(1.0), attack(20.0), ratio(4.0)],
        measure::reaction_by_frequency,
    ),
    Graph::live(
        "swing",
        Axis::frequency(),
        Axis::new("Level against the tone", "dB", -200.0, 6.0),
        &[
            Control::number("tone", "Tone", "Hz", [40.0, 16_000.0], 1_000.0).logarithmic(),
            Control::number("octaves", "Swing", "octaves", [0.1, 4.0], 1.0).logarithmic(),
            gain(12.0),
            q(2.0),
            RATE,
        ],
        measure::swing,
    ),
    Graph::live(
        "leap",
        Axis::new("Time", "ms", -10.0, 80.0),
        Axis::new("Level above 4 kHz", "dBFS", -160.0, 0.0),
        &[RATE],
        measure::leap,
    ),
    Graph::live(
        "distortion",
        Axis::new("Frequency of the tone", "Hz", 20.0, 20_000.0).logarithmic(),
        Axis::new("What is added, against the sound", "dB", -300.0, 0.0),
        &[
            Control::choice(
                "sound",
                "Sound",
                &["one tone", "a note with one overtone"],
                "one tone",
            ),
            ratio(4.0),
            RATE,
        ],
        measure::distortion,
    ),
    // From 20 Hz on, two tones so close to each other would be one line.
    Graph::live(
        "two-tones",
        Axis::new("Frequency", "Hz", 500.0, 1_600.0),
        Axis::new("Level", "dBFS", -140.0, 0.0).fixed(),
        &[
            Control::number("distance", "Distance", "Hz", [10.0, 400.0], 50.0).logarithmic(),
            ratio(4.0),
            RATE,
        ],
        measure::two_tones,
    ),
    Graph::live(
        "noise",
        Axis::frequency(),
        Axis::new("Noise in a third of an octave", "dBFS", -360.0, -120.0),
        &[
            Control::choice("bands", "Bands", &["1", "2", "4", "8", "16"], "8"),
            frequency(50.0),
            Control::number("gain", "Gain", "dB", [-18.0, 18.0], 12.0),
            q(1.0),
            RATE,
        ],
        measure::noise_floor,
    ),
    Graph::cost(
        Axis::new("Bands", "", 1.0, 32.0).logarithmic(),
        measure::cost,
    ),
];

/// How often a swinging band goes to and fro, in one length of the transform.
const SWINGS: [usize; 2] = [SLOW, FAST];

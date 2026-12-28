//! The report on the equalizer: its graphs, and the numbers in its text.

mod facts;
mod listen;
pub(crate) mod measure;

use crate::music;
use crate::report::{Axis, Comparison, Control, Graph, Report, Source};
use measure::{FAST, SLOW};

pub(crate) const REPORT: Report = Report {
    name: "equalizer",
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
const RATE: Control = Control::choice(
    "rate",
    "Sample rate",
    &[
        "44.1 kHz",
        "48 kHz",
        "88.2 kHz",
        "96 kHz",
        "176.4 kHz",
        "192 kHz",
    ],
    "48 kHz",
);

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

/// Of sound.
const HEARD: Axis = Axis::new("Frequency", "Hz", 20.0, 96_000.0).logarithmic();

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
    Graph {
        name: "bands",
        x: HEARD,
        y: level(-18.0, 12.0),
        controls: &[SHELF, LOW, HIGH, AIR, RATE],
        source: Source::Live,
        measure: measure::bands,
    },
    Graph {
        name: "magnitude",
        x: Axis::new("Frequency", "Hz", 1_000.0, 96_000.0).logarithmic(),
        y: level(-6.0, 15.0),
        controls: HIGH_BAND,
        source: Source::Live,
        measure: measure::magnitude,
    },
    Graph {
        name: "deviation",
        x: Axis::new("Frequency", "Hz", 1_000.0, 96_000.0).logarithmic(),
        y: Axis::new("Difference from the model", "dB", -1.0, 1.0),
        controls: HIGH_BAND,
        source: Source::Live,
        measure: measure::deviation,
    },
    Graph {
        name: "worst-by-frequency",
        x: Axis::new("Frequency of the band", "Hz", 1_000.0, 40_000.0).logarithmic(),
        y: Axis::new("Largest difference", "dB", 0.0, 0.6),
        controls: &[],
        source: Source::Stored,
        measure: measure::worst_by_frequency,
    },
    Graph {
        name: "worst-by-q",
        x: Axis::new("Q", "", 0.1, 10.0).logarithmic(),
        y: Axis::new("Largest difference", "dB", 0.0, 3.0),
        controls: &[],
        source: Source::Stored,
        measure: measure::worst_by_q,
    },
    Graph {
        name: "gains",
        x: HEARD,
        y: level(-20.0, 20.0),
        controls: &[KIND_WITH_GAIN, frequency(1_000.0), q(1.0), RATE],
        source: Source::Live,
        measure: measure::gains,
    },
    Graph {
        name: "widths",
        x: HEARD,
        y: level(-6.0, 15.0),
        controls: &[KIND, frequency(1_000.0), gain(12.0), RATE],
        source: Source::Live,
        measure: measure::widths,
    },
    Graph {
        name: "cuts",
        x: HEARD,
        y: level(-60.0, 6.0),
        controls: &[
            Control::choice("side", "Kind", CUTS, "high cut"),
            frequency(5_000.0),
            q(0.707),
            RATE,
        ],
        source: Source::Live,
        measure: measure::cuts,
    },
    Graph {
        name: "phase",
        x: Axis::new("Frequency", "Hz", 1_000.0, 96_000.0).logarithmic(),
        y: Axis::new("Phase", "°", -90.0, 90.0),
        controls: HIGH_BAND,
        source: Source::Live,
        measure: measure::phase,
    },
    Graph {
        name: "group-delay",
        x: HEARD,
        y: Axis::new("Group delay", "ms", -1.0, 6.0),
        controls: &[KIND, frequency(100.0), gain(12.0), q(1.0)],
        source: Source::Live,
        measure: measure::group_delay,
    },
    Graph {
        name: "impulse",
        x: Axis::new("Time", "ms", -0.5, 10.0),
        y: Axis::new("Level of a sample", "", -0.2, 0.4).fixed(),
        controls: &[KIND, frequency(1_000.0), gain(12.0), RATE],
        source: Source::Live,
        measure: measure::impulse,
    },
    Graph {
        name: "step",
        x: Axis::new("Time", "ms", 0.0, 100.0),
        y: Axis::new("Level", "", 0.0, 2.5),
        controls: HIGH_BAND,
        source: Source::Live,
        measure: measure::step,
    },
    Graph {
        name: "static",
        x: Axis::new("Level that comes in", "dB", -60.0, 0.0),
        y: Axis::new("Level that comes out", "dB", -60.0, 30.0),
        controls: &[
            Control::number("threshold", "Threshold", "dB", [-60.0, 0.0], -30.0),
            Control::number("range", "Range", "dB", [0.0, 36.0], 36.0),
        ],
        source: Source::Live,
        measure: measure::static_curve,
    },
    Graph {
        name: "reaction",
        x: Axis::new("Time", "ms", -20.0, 800.0),
        y: level(-15.0, 1.0),
        controls: &[attack(10.0), release(150.0), ratio(4.0)],
        source: Source::Live,
        measure: measure::reaction,
    },
    Graph {
        name: "reaction-by-frequency",
        x: Axis::new("Frequency", "Hz", 50.0, 20_000.0).logarithmic(),
        y: level(-10.0, 8.0),
        controls: &[KIND_WITH_GAIN, gain(6.0), q(1.0), attack(20.0), ratio(4.0)],
        source: Source::Live,
        measure: measure::reaction_by_frequency,
    },
    Graph {
        name: "swing",
        x: HEARD,
        y: Axis::new("Level against the tone", "dB", -200.0, 6.0),
        controls: &[
            Control::number("tone", "Tone", "Hz", [40.0, 16_000.0], 1_000.0).logarithmic(),
            Control::number("octaves", "Swing", "octaves", [0.1, 4.0], 1.0).logarithmic(),
            gain(12.0),
            q(2.0),
            RATE,
        ],
        source: Source::Live,
        measure: measure::swing,
    },
    Graph {
        name: "leap",
        x: Axis::new("Time", "ms", -10.0, 80.0),
        y: Axis::new("Level above 4 kHz", "dBFS", -160.0, 0.0),
        controls: &[RATE],
        source: Source::Live,
        measure: measure::leap,
    },
    Graph {
        name: "distortion",
        x: Axis::new("Frequency of the tone", "Hz", 20.0, 20_000.0).logarithmic(),
        y: Axis::new("Strongest other tone", "dB", -340.0, 0.0),
        controls: &[ratio(4.0), release(150.0), RATE],
        source: Source::Live,
        measure: measure::distortion,
    },
    Graph {
        name: "two-tones",
        x: Axis::new("Frequency", "Hz", 500.0, 1_600.0),
        y: Axis::new("Level", "dBFS", -140.0, 0.0).fixed(),
        controls: &[
            Control::number("distance", "Distance", "Hz", [10.0, 400.0], 50.0).logarithmic(),
            ratio(4.0),
            release(150.0),
            RATE,
        ],
        source: Source::Live,
        measure: measure::two_tones,
    },
    Graph {
        name: "noise",
        x: HEARD,
        y: Axis::new("Noise in a third of an octave", "dBFS", -360.0, -120.0),
        controls: &[
            Control::choice("bands", "Bands", &["1", "2", "4", "8", "16", "32"], "8"),
            frequency(50.0),
            gain(12.0),
            q(1.0),
            RATE,
        ],
        source: Source::Live,
        measure: measure::noise_floor,
    },
    Graph {
        name: "cost",
        x: Axis::new("Bands", "", 1.0, 32.0).logarithmic(),
        y: Axis::new("Share of one processor core", "%", 0.05, 10.0).logarithmic(),
        controls: &[],
        source: Source::Timed,
        measure: measure::cost,
    },
];

/// How often a swinging band goes to and fro, in one length of the transform.
const SWINGS: [usize; 2] = [SLOW, FAST];

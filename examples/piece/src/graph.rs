//! The graph: a strip for each sound, a room, an echo, and what holds the mix together.

use tonemill::graph::{Edge, EdgeId, End, Graph, Group, GroupId, NodeId, NodeSpec, Target};
use tonemill::nodes::basic::{gain, mix, pan};
use tonemill::nodes::compressor;
use tonemill::nodes::delay;
use tonemill::nodes::drums;
use tonemill::nodes::equalizer::{self, Kind};
use tonemill::nodes::limiter;
use tonemill::nodes::reverb;
use tonemill::nodes::sink;
use tonemill::nodes::synthesizer;
use tonemill::unit::{Decibels, Hertz, Plain, QuarterNotes, Ratio, Seconds};

use crate::sounds;

/// The bass, to which its notes go, as with all instruments.
pub const BASS: NodeId = NodeId::from_name("bass");
/// The pad.
pub const PAD: NodeId = NodeId::from_name("pad");
/// The lead.
pub const LEAD: NodeId = NodeId::from_name("lead");
/// The plucked string.
pub const PLUCK: NodeId = NodeId::from_name("pluck");
/// The bell.
pub const BELL: NodeId = NodeId::from_name("bell");
/// The piano.
pub const PIANO: NodeId = NodeId::from_name("piano");
/// The organ.
pub const ORGAN: NodeId = NodeId::from_name("organ");
/// The drums.
pub const DRUMS: NodeId = NodeId::from_name("drums");
/// The level of the organ, which the music moves.
pub const ORGAN_FADER: NodeId = NodeId::from_name("organ fader");
/// All strips lead here, and what the room and the echo give back.
pub const MAIN: NodeId = NodeId::from_name("main");
/// What goes to the room.
pub const TO_ROOM: NodeId = NodeId::from_name("to room");
/// The reverb.
pub const ROOM: NodeId = NodeId::from_name("room");
/// What goes to the echo.
pub const TO_ECHO: NodeId = NodeId::from_name("to echo");
/// The echo.
pub const ECHO: NodeId = NodeId::from_name("echo");
/// Hears only the kick of the drums, for the ducker.
pub const KICK: NodeId = NodeId::from_name("kick");
/// Moves the bass down while the kick sounds.
pub const DUCKER: NodeId = NodeId::from_name("ducker");
/// Holds the mix together.
pub const GLUE: NodeId = NodeId::from_name("glue");
/// Catches the highest peaks of the mix.
pub const LIMITER: NodeId = NodeId::from_name("limiter");
/// The way out.
pub const SPEAKERS: NodeId = NodeId::from_name("speakers");
/// How much of the plucked string goes to the echo.
pub const PLUCK_TO_ECHO: EdgeId = EdgeId::from_name("pluck to echo");
/// How much of the lead goes to the echo.
pub const LEAD_TO_ECHO: EdgeId = EdgeId::from_name("lead to echo");

/// The output of every strip.
const OUT: &str = "out";

/// What is between an instrument and the mix. All levels are in decibels.
struct Strip {
    name: &'static str,
    instrument: NodeSpec,
    /// Takes away what the sound does not need, or what others need more.
    equalizer: NodeSpec,
    /// From -1 at the left to 1 at the right.
    pan: f64,
    level: f64,
    /// Whether the kick moves it down. There is one ducker, so only one strip can have this.
    ducked: bool,
    to_room: f64,
    to_echo: Option<f64>,
}

/// The strips, one for each sound.
fn strips() -> Vec<Strip> {
    vec![
        Strip {
            name: "bass",
            instrument: sounds::bass(),
            equalizer: bands([(Kind::LowCut12, 32.0, 0.0), (Kind::Bell, 700.0, 2.0)]),
            pan: 0.0,
            level: -1.0,
            ducked: true,
            to_room: -30.0,
            to_echo: None,
        },
        Strip {
            name: "pad",
            instrument: sounds::pad(),
            equalizer: bands([(Kind::LowCut12, 150.0, 0.0), (Kind::Bell, 350.0, -2.0)]),
            pan: 0.0,
            level: -2.0,
            ducked: false,
            to_room: -8.0,
            to_echo: None,
        },
        Strip {
            name: "lead",
            instrument: sounds::lead(),
            equalizer: bands([(Kind::LowCut12, 180.0, 0.0), (Kind::Bell, 2_200.0, 1.5)]),
            pan: 0.0,
            level: 0.0,
            ducked: false,
            to_room: -7.0,
            to_echo: Some(-12.0),
        },
        Strip {
            name: "pluck",
            instrument: sounds::pluck(),
            equalizer: bands([
                (Kind::LowCut12, 140.0, 0.0),
                (Kind::HighShelf, 3_000.0, 5.0),
            ]),
            pan: -0.35,
            level: 5.0,
            ducked: false,
            to_room: -9.0,
            to_echo: Some(-12.0),
        },
        Strip {
            name: "bell",
            instrument: sounds::bell(),
            equalizer: bands([
                (Kind::LowCut12, 250.0, 0.0),
                (Kind::HighShelf, 5_000.0, 0.0),
            ]),
            pan: 0.3,
            // An accent, more than 10 LU behind all the others together.
            level: 2.0,
            ducked: false,
            to_room: -5.0,
            to_echo: Some(-14.0),
        },
        Strip {
            name: "piano",
            instrument: sounds::piano(),
            equalizer: bands([(Kind::LowCut12, 60.0, 0.0), (Kind::HighShelf, 2_500.0, 6.0)]),
            pan: 0.0,
            // It stays about 4 LU behind the lead where both play the melody.
            level: -4.0,
            ducked: false,
            to_room: -10.0,
            to_echo: None,
        },
        Strip {
            name: "organ",
            instrument: sounds::organ(),
            equalizer: bands([(Kind::LowCut12, 160.0, 0.0), (Kind::Bell, 500.0, -2.0)]),
            pan: 0.15,
            level: -13.0,
            ducked: false,
            to_room: -9.0,
            to_echo: None,
        },
        Strip {
            name: "drums",
            instrument: sounds::drums(),
            equalizer: bands([(Kind::Bell, 300.0, -2.0), (Kind::HighShelf, 5_000.0, 3.0)]),
            pan: 0.0,
            level: 3.0,
            ducked: false,
            to_room: -13.0,
            to_echo: None,
        },
    ]
}

/// An equalizer with a kind, a frequency in hertz and a gain in decibels for each band.
fn bands<const N: usize>(bands: [(Kind, f64, f64); N]) -> NodeSpec {
    let count = u32::try_from(N).expect("a few bands");
    let equalizer = NodeSpec::new(equalizer::NAME).with_setting(equalizer::BANDS, count);
    (0..)
        .zip(bands)
        .fold(equalizer, |equalizer, (band, (kind, hertz, gain))| {
            equalizer
                .with_value(equalizer::KIND.at(band), kind)
                .with_value(equalizer::FREQUENCY.at(band), Hertz(hertz))
                .with_value(equalizer::GAIN.at(band), Decibels(gain))
        })
}

impl Strip {
    /// The strip with its instrument, as one thing in the graph with one output.
    fn into_group(self) -> Group {
        let name = self.name;
        let instrument = NodeId::from_name(name);
        let equalizer = NodeId::from_name(&format!("{name} equalizer"));
        let pan = NodeId::from_name(&format!("{name} pan"));
        let fader = NodeId::from_name(&format!("{name} fader"));

        let mut inside = Graph::default();
        inside.nodes.extend([
            (instrument, self.instrument),
            (equalizer, self.equalizer),
            (
                pan,
                NodeSpec::new(pan::NAME).with_value(pan::PAN, Plain(self.pan)),
            ),
            (
                fader,
                NodeSpec::new(gain::NAME).with_value(gain::GAIN, Decibels(self.level)),
            ),
        ]);
        let mut connect =
            |what, from, to| connect(&mut inside, &format!("{name} {what}"), from, to);
        // The sound of all three kinds of instruments comes out under the same name.
        connect(
            "to equalizer",
            (instrument, synthesizer::OUT),
            (equalizer, equalizer::IN),
        );
        connect("to pan", (equalizer, equalizer::OUT), (pan, pan::IN));
        connect("to fader", (pan, pan::OUT), (fader, gain::IN));
        Group {
            graph: inside,
            outputs: [(OUT.to_owned(), (fader, gain::OUT).into())].into(),
            ..Group::default()
        }
    }
}

/// The graph with which the piece starts.
#[must_use]
pub fn build() -> Graph {
    let mut graph = Graph::default();
    graph.nodes.extend([
        (MAIN, NodeSpec::new(mix::NAME)),
        (TO_ROOM, NodeSpec::new(mix::NAME)),
        (ROOM, room()),
        (TO_ECHO, NodeSpec::new(mix::NAME)),
        (ECHO, echo()),
        (KICK, bands([(Kind::HighCut24, 90.0, 0.0)])),
        (DUCKER, ducker()),
        (GLUE, glue()),
        (LIMITER, limiter()),
        (SPEAKERS, NodeSpec::new(sink::NAME)),
    ]);

    // Whatever adds up sounds does so in the order of the numbers of its inputs: first what the room
    // and the echo give back, then the strips.
    let (room, echo) = (mix::IN.at(0), mix::IN.at(1));
    for (number, strip) in (2..).zip(strips()) {
        add_strip(&mut graph, number, strip);
    }
    let mut connect = |name, from: End, to: Target| connect(&mut graph, name, from, to);
    connect(
        "into room",
        (TO_ROOM, mix::OUT).into(),
        (ROOM, reverb::IN).into(),
    );
    connect(
        "room to main",
        (ROOM, reverb::OUT).into(),
        (MAIN, room).into(),
    );
    connect(
        "into echo",
        (TO_ECHO, mix::OUT).into(),
        (ECHO, delay::IN).into(),
    );
    connect(
        "echo to main",
        (ECHO, delay::OUT).into(),
        (MAIN, echo).into(),
    );

    connect(
        "drums to kick",
        (DRUMS, drums::OUT).into(),
        (KICK, equalizer::IN).into(),
    );
    let ear = (DUCKER, compressor::SIDECHAIN);
    connect("kick to ducker", (KICK, equalizer::OUT).into(), ear.into());

    connect(
        "main to glue",
        (MAIN, mix::OUT).into(),
        (GLUE, compressor::IN).into(),
    );
    connect(
        "limiter to speakers",
        (LIMITER, limiter::OUT).into(),
        (SPEAKERS, sink::IN).into(),
    );

    // This makes the whole piece louder, by so much that the limiter has something to do at the
    // loudest places alone.
    send(
        &mut graph,
        "glue to limiter",
        (GLUE, compressor::OUT),
        (LIMITER, limiter::IN),
        3.5,
    );
    // The echo sounds in the same room.
    send(
        &mut graph,
        "echo to room",
        (ECHO, delay::OUT),
        (TO_ROOM, echo),
        -8.0,
    );
    graph
}

/// Leads a strip to the mix, the room and the echo, to the input with this number at each.
fn add_strip(graph: &mut Graph, number: u32, strip: Strip) {
    let name = strip.name;
    let id = GroupId::from_name(name);
    let (is_ducked, to_room, to_echo) = (strip.ducked, strip.to_room, strip.to_echo);
    graph.groups.insert(id, strip.into_group());

    let input = mix::IN.at(number);
    let mut out = End::new(id, OUT);
    if is_ducked {
        connect(graph, "bass to ducker", out, (DUCKER, compressor::IN));
        out = (DUCKER, compressor::OUT).into();
    }
    send(
        graph,
        &format!("{name} to room"),
        out.clone(),
        (TO_ROOM, input),
        to_room,
    );
    if let Some(level) = to_echo {
        send(
            graph,
            &format!("{name} to echo"),
            out.clone(),
            (TO_ECHO, input),
            level,
        );
    }
    connect(graph, &format!("{name} to main"), out, (MAIN, input));
}

/// A hall that leaves the bass alone.
fn room() -> NodeSpec {
    NodeSpec::new(reverb::NAME)
        .with_value(reverb::SIZE, Ratio(0.7))
        .with_value(reverb::DECAY, Seconds(2.6))
        .with_value(reverb::HIGH_DECAY_RATIO, Ratio(0.45))
        .with_value(reverb::PRE_DELAY, Seconds(0.025).into())
        .with_value(reverb::LOW_CUT, Hertz(180.0))
        .with_value(reverb::HIGH_CUT, Hertz(9_000.0))
}

/// Echoes from side to side, each a dotted eighth after the one before.
fn echo() -> NodeSpec {
    NodeSpec::new(delay::NAME)
        .with_value(delay::TIME.at(0), QuarterNotes(0.75).into())
        .with_value(delay::PING_PONG, true)
        .with_value(delay::FEEDBACK, Ratio(0.4))
        .with_value(delay::FEEDBACK_LOW_CUT, Hertz(300.0))
        .with_value(delay::FEEDBACK_HIGH_CUT, Hertz(4_000.0))
}

/// Makes a little room for the kick in the bass. The threshold is high enough that only the stroke
/// moves it, not all that rings after it: a held note would be heard to dip.
fn ducker() -> NodeSpec {
    NodeSpec::new(compressor::NAME)
        .with_value(compressor::EXTERNAL, true)
        .with_value(compressor::THRESHOLD, Decibels(-26.0))
        .with_value(compressor::RATIO, Plain(1.3))
        .with_value(compressor::ATTACK, Seconds(0.004))
        .with_value(compressor::RELEASE, Seconds(0.06))
}

/// Holds loud and soft passages a little closer together. It is slower than the beat, or the drums
/// would move the pad and the organ up and down with them.
fn glue() -> NodeSpec {
    NodeSpec::new(compressor::NAME)
        .with_value(compressor::THRESHOLD, Decibels(-16.0))
        .with_value(compressor::RATIO, Plain(1.5))
        .with_value(compressor::KNEE, Decibels(12.0))
        .with_value(compressor::ATTACK, Seconds(0.2))
        .with_value(compressor::RELEASE, Seconds(3.0))
        .with_value(compressor::SIDECHAIN_LOW_CUT, Hertz(90.0))
        .with_value(compressor::MAKE_UP, Decibels(1.5))
}

/// Holds the few highest peaks 1 dB below full scale, and leaves all else alone.
fn limiter() -> NodeSpec {
    NodeSpec::new(limiter::NAME).with_value(limiter::CEILING, Decibels(-1.0))
}

/// Adds an edge under the id of its name.
fn connect(graph: &mut Graph, name: &str, from: impl Into<End>, to: impl Into<Target>) {
    insert(graph, name, Edge::new(from, to));
}

/// The same with a level in decibels.
fn send(graph: &mut Graph, name: &str, from: impl Into<End>, to: impl Into<Target>, level: f64) {
    let gain = Ratio::from(Decibels(level));
    insert(graph, name, Edge::new(from, to).with_gain(gain));
}

/// A name that is there already would take the place of the other edge without a word.
fn insert(graph: &mut Graph, name: &str, edge: Edge) {
    let other = graph.edges.insert(EdgeId::from_name(name), edge);
    assert!(other.is_none(), "two edges have the name {name:?}");
}

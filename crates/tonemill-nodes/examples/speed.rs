//! How long each effect, and each node that makes sound without notes, computes for a second of sound at
//! 48 kHz, in a graph. The sound is stereo and the profile is *render* where a name says nothing
//! else.
//!
//! ```sh
//! cargo run --release -p tonemill-nodes --example speed
//! cargo run --release -p tonemill-nodes --example speed --target wasm32-wasip1
//! ```
//!
//! After `--` can follow a part of a name, which leaves out all others, then the seconds of sound to
//! compute at once, and how many times. All of them take turns, so what else a computer does meets
//! each of them alike, and the least time of each is the one it was disturbed least in. Compare two
//! versions by running their programs in turns too.
//!
//! How the program is built counts as well. An application often sets `lto = "fat"` and one unit of
//! code for its release, where the compiler inlines more. What gets faster there can get slower
//! without, so try both, by `CARGO_PROFILE_RELEASE_LTO` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS`.

#![expect(clippy::print_stdout, reason = "it is there to print")]
#![expect(
    clippy::disallowed_types,
    reason = "it measures time, and is no part of the engine"
)]

use std::error::Error;
use std::hint::black_box;
use std::time::Instant;

use tonemill_core::audio::{AudioIo, AudioSide};
use tonemill_core::control::Core;
use tonemill_core::curve::{Curve, CurveError, Point, Shape};
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::Session;
use tonemill_core::nodes::{sink, source};
use tonemill_core::parameter::Key;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Hertz, Plain, Quantity, Ratio, Seconds};
use tonemill_core::{Audio, AudioMut, Flicks, Layout, SampleRate};
use tonemill_nodes::{
    compressor, delay, equalizer, limiter, noise, registry, reverb, saturation, stream, surf,
};

const RATE: u32 = 48_000;
const SOURCE: NodeId = NodeId::new(1);
const NODE: NodeId = NodeId::new(2);
const SINK: NodeId = NodeId::new(3);

/// Sound that goes round after a second: noise in strokes, so that whatever reacts to level has
/// something to do.
struct Device {
    sound: Vec<f32>,
    place: usize,
}

impl Device {
    fn new() -> Self {
        let mut state = 1_u32;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            f64::from(state) / f64::from(u32::MAX) * 2.0 - 1.0
        };
        let level = |sample: u32| 1.0 - f64::from(sample % (RATE / 4)) / f64::from(RATE / 4);
        #[expect(clippy::cast_possible_truncation, reason = "only digits get lost")]
        let sound = (0..RATE).map(|sample| (0.7 * level(sample) * noise()) as f32);
        Self {
            sound: sound.collect(),
            place: 0,
        }
    }
}

impl AudioIo<f32> for Device {
    fn read(&mut self, _: NodeId, _: usize, sound: &mut AudioMut<'_, f32>) -> usize {
        let frames = sound.frames();
        for (channel, sound) in sound.channels_mut().enumerate() {
            // The channels hear different parts of it.
            let start = (self.place + channel * self.sound.len() / 2) % self.sound.len();
            sound.copy_from_slice(&self.sound[start..start + frames]);
        }
        self.place += frames;
        frames
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        black_box(sound.channel(0));
    }
}

/// An effect with values for it, and the curves on which some of them move.
struct Case {
    name: &'static str,
    /// Without it, the sound goes straight through the graph.
    effect: Option<NodeSpec>,
    curves: Vec<(&'static str, u32, Curve)>,
    /// Whether it makes sound and hears none.
    has_no_input: bool,
    layout: Layout,
    profile: Profile,
}

impl Case {
    fn new(name: &'static str, effect: impl Into<Option<NodeSpec>>) -> Self {
        Self {
            name,
            effect: effect.into(),
            curves: Vec::new(),
            has_no_input: false,
            layout: Layout::stereo(),
            profile: Profile::render(),
        }
    }

    /// The same with a parameter that swings between two values, a second each way, for longer than
    /// anybody measures.
    fn moving<Q: Quantity>(
        mut self,
        key: Key<Q>,
        place: u32,
        ends: [Q; 2],
    ) -> Result<Self, CurveError> {
        let points = (0..10_000).map(|second| {
            let end = ends[usize::from(second % 2 == 1)];
            Point::new(Flicks::from_seconds(second), end, Shape::Linear)
        });
        let curve = Curve::new(Flicks::ZERO, points)?;
        self.curves.push((key.name(), place, curve));
        Ok(self)
    }

    fn without_input(self) -> Self {
        Self {
            has_no_input: true,
            ..self
        }
    }

    fn in_layout(self, layout: Layout) -> Self {
        Self { layout, ..self }
    }

    fn in_draft(self) -> Self {
        Self {
            profile: Profile::draft(),
            ..self
        }
    }

    fn start(&self) -> Result<AudioSide<f32>, Box<dyn Error>> {
        let into = Edge::new((SOURCE, source::OUT), (NODE, reverb::IN));
        let out = Edge::new((NODE, reverb::OUT), (SINK, sink::IN));
        let edges = match self.effect {
            Some(_) if self.has_no_input => vec![out],
            Some(_) => vec![into, out],
            None => vec![Edge::new((SOURCE, source::OUT), (SINK, sink::IN))],
        };
        let mut graph = Graph::default();
        let source = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, self.layout.clone());
        let sink = NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, self.layout.clone());
        graph.nodes.insert(SOURCE, source);
        graph.nodes.insert(SINK, sink);
        if let Some(effect) = &self.effect {
            graph.nodes.insert(NODE, effect.clone());
        }
        graph.edges = (10..).map(EdgeId::new).zip(edges).collect();

        let rate = SampleRate::new(RATE).ok_or("no such rate")?;
        let session = Session::new(rate).with_profile(self.profile.clone());
        let core = Core::new(session, registry());
        let (mut control, audio) = core.start(&graph)?;
        for (name, place, curve) in &self.curves {
            control.send_curve_by_name(NODE, name, *place, curve)?;
        }
        Ok(audio)
    }
}

/// So many bells, each at a frequency of its own.
fn bells(count: u32) -> NodeSpec {
    let bells = NodeSpec::new(equalizer::NAME).with_setting(equalizer::BANDS, count);
    (0..count).fold(bells, |bells, band| {
        let gain = if band % 2 == 0 { 3.0 } else { -3.0 };
        bells
            .with_value(
                equalizer::FREQUENCY.at(band),
                Hertz(100.0 * f64::from(1 << band)),
            )
            .with_value(equalizer::GAIN.at(band), Decibels(gain))
    })
}

fn equalizers() -> Result<Vec<Case>, CurveError> {
    let frequency = [Hertz(400.0), Hertz(4_000.0)];
    let mut all_move = Case::new("equalizer, 3 bands move", bells(3));
    for band in 0..3 {
        all_move = all_move.moving(equalizer::FREQUENCY, band, frequency)?;
    }
    let reacts = bells(3).with_value(equalizer::RATIO.at(1), Plain(2.0));
    Ok(vec![
        Case::new("equalizer, 3 bands", bells(3)),
        Case::new("equalizer, 8 bands", bells(8)),
        Case::new("equalizer, 3 bands in 5.1", bells(3)).in_layout(Layout::surround_5_1()),
        Case::new("equalizer, 1 of 3 moves", bells(3)).moving(
            equalizer::FREQUENCY,
            1,
            frequency,
        )?,
        all_move,
        Case::new("equalizer, 1 of 3 reacts", reacts),
        Case::new("equalizer, 4 at 0 dB", NodeSpec::new(equalizer::NAME)),
    ])
}

fn cases() -> Result<Vec<Case>, CurveError> {
    let reverb = || NodeSpec::new(reverb::NAME);
    let saturation = NodeSpec::new(saturation::NAME).with_value(saturation::DRIVE, Decibels(6.0));
    let biased = saturation.clone().with_value(saturation::BIAS, Plain(0.5));
    // Far below the peaks of the sound.
    let limiter = NodeSpec::new(limiter::NAME).with_value(limiter::CEILING, Decibels(-12.0));
    let mut cases = vec![Case::new("nothing", None)];
    cases.extend(equalizers()?);
    cases.extend([
        Case::new("reverb", reverb()),
        Case::new("reverb in draft", reverb()).in_draft(),
        Case::new(
            "reverb of 64 lines",
            reverb().with_setting(reverb::ECHO_LINES, reverb::EchoLines::SixtyFour),
        ),
        Case::new("reverb in 5.1", reverb()).in_layout(Layout::surround_5_1()),
        Case::new("reverb, all moves", reverb())
            .moving(reverb::SIZE, 0, [Ratio(0.2), Ratio(0.9)])?
            .moving(reverb::DECAY, 0, [Seconds(1.0), Seconds(4.0)])?
            .moving(reverb::LOW_DECAY_RATIO, 0, [Ratio(0.5), Ratio(2.0)])?
            .moving(reverb::HIGH_CROSSOVER, 0, [Hertz(2_000.0), Hertz(9_000.0)])?,
        Case::new("saturation", saturation.clone()),
        Case::new("saturation in draft", saturation).in_draft(),
        Case::new("saturation with bias", biased),
        Case::new("compressor", NodeSpec::new(compressor::NAME)),
        Case::new("limiter", limiter),
        Case::new("delay", NodeSpec::new(delay::NAME)),
        Case::new("noise", NodeSpec::new(noise::NAME)).without_input(),
        Case::new(
            "noise in gusts",
            NodeSpec::new(noise::NAME).with_value(noise::GUST_DEPTH, Decibels(15.0)),
        )
        .without_input(),
        Case::new("surf", NodeSpec::new(surf::NAME)).without_input(),
        Case::new("stream", NodeSpec::new(stream::NAME)).without_input(),
    ]);
    Ok(cases)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let wanted = arguments.next().unwrap_or_default();
    let seconds: u32 = arguments.next().map_or(Ok(2), |text| text.parse())?;
    let turns: usize = arguments.next().map_or(Ok(15), |text| text.parse())?;

    let mut device = Device::new();
    let mut running = Vec::new();
    for case in cases()? {
        if case.name.contains(&wanted) {
            let mut audio = case.start()?;
            // Fades, and what is slow the first time, are over by then.
            audio.compute(RATE as usize, &mut device);
            running.push((case.name, audio, Vec::with_capacity(turns)));
        }
    }
    for _ in 0..turns {
        for (_, audio, times) in &mut running {
            let start = Instant::now();
            for _ in 0..seconds {
                audio.compute(RATE as usize, &mut device);
            }
            times.push(start.elapsed().as_secs_f64() * 1_000.0 / f64::from(seconds));
        }
    }
    println!("ms for each second of sound: least, median");
    for (name, _, mut times) in running {
        times.sort_by(f64::total_cmp);
        if let (Some(least), Some(median)) = (times.first(), times.get(times.len() / 2)) {
            println!("{name:28} {least:7.3} {median:7.3}");
        }
    }
    Ok(())
}

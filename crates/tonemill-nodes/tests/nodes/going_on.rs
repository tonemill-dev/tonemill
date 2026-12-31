//! What is heard of a node that follows a level when an edit puts another one in its place.

use tonemill_core::audio::AudioIo;
use tonemill_core::control::Core;
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{CvAction, Edge, EdgeId, Graph, NodeId, NodeSpec, Target};
use tonemill_core::node::Session;
use tonemill_core::nodes::{sink, source};
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds};
use tonemill_core::{Audio, AudioMut, Flicks, Layout, math};
use tonemill_nodes::basic::{gain, meter};
use tonemill_nodes::compressor::{self, Detector};
use tonemill_nodes::control::follower;
use tonemill_nodes::{equalizer, limiter, piano, registry, synthesizer};

use crate::every_instrument::start;
use crate::support::{db, noise, number, rate, sine};

const HZ: u32 = 48_000;
const SOURCE: NodeId = NodeId::new(1);
const EFFECT: NodeId = NodeId::new(2);
const GAINS: [NodeId; 2] = [NodeId::new(3), NodeId::new(4)];
const SINK: NodeId = NodeId::new(5);
/// The sample of the edit, long after everything has found its level.
const MOMENT: usize = 48_100;
/// 10 ms.
const FADE: usize = 480;
const SAMPLES: usize = MOMENT + 24_000;
/// Those over which a level is taken.
const WINDOW: usize = 240;

/// Gives one sound to all channels, and keeps the first channel of what comes out.
struct Io<'a> {
    sound: &'a [f64],
    heard: Vec<f64>,
}

impl AudioIo<f64> for Io<'_> {
    fn read(&mut self, _: NodeId, first: usize, sound: &mut AudioMut<'_, f64>) -> usize {
        for channel in sound.channels_mut() {
            channel.copy_from_slice(&self.sound[first..first + channel.len()]);
        }
        sound.frames()
    }

    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f64>) {
        self.heard
            .extend(sound.channels().next().expect("a channel"));
    }
}

/// A source, an effect and a sink. Behind a meter, both of its levels steer a gain. That of a follower
/// steers one that hears the source.
fn graph(effect: &NodeSpec, layout: &Layout) -> Graph {
    let mut graph = Graph::default();
    let source = NodeSpec::new(source::NAME).with_setting(source::LAYOUT, layout.clone());
    let is_meter = effect.type_name == meter::NAME;
    graph.nodes.extend([
        (SOURCE, source),
        (EFFECT, effect.clone()),
        (SINK, NodeSpec::new(sink::NAME)),
    ]);
    let mut edges = vec![Edge::new((SOURCE, source::OUT), (EFFECT, meter::IN))];
    if effect.type_name == follower::NAME {
        let [gain, _] = GAINS;
        graph.nodes.insert(gain, NodeSpec::new(gain::NAME));
        edges.extend([
            Edge::new((SOURCE, source::OUT), (gain, gain::IN)),
            Edge::new((gain, gain::OUT), (SINK, sink::IN)),
            Edge::new(
                (EFFECT, follower::LEVEL),
                Target::parameter(gain, gain::GAIN, CvAction::Replaces),
            ),
        ]);
    } else if is_meter {
        let [peak, mean] = GAINS;
        let gains = GAINS.map(|gain| (gain, NodeSpec::new(gain::NAME)));
        graph.nodes.extend(gains);
        edges.extend([
            Edge::new((EFFECT, meter::OUT), (peak, gain::IN)),
            Edge::new((peak, gain::OUT), (mean, gain::IN)),
            Edge::new((mean, gain::OUT), (SINK, sink::IN)),
            Edge::new(
                (EFFECT, meter::PEAK),
                Target::parameter(peak, gain::GAIN, CvAction::Replaces),
            ),
            Edge::new(
                (EFFECT, meter::MEAN),
                Target::parameter(mean, gain::GAIN, CvAction::Replaces),
            ),
        ]);
    } else {
        edges.push(Edge::new((EFFECT, compressor::OUT), (SINK, sink::IN)));
    }
    graph.edges.extend((6..).map(EdgeId::new).zip(edges));
    graph
}

/// What is heard of a graph, with an edit at its moment, and by how many samples it is late at the end.
fn play(sound: &[f64], graph: &Graph, edit: Vec<Change>) -> (Vec<f64>, usize) {
    play_edits(sound, graph, vec![(MOMENT, edit)], None)
}

/// The same with more edits, each at a sample, and with a note that starts at once in a node.
fn play_edits(
    sound: &[f64],
    graph: &Graph,
    edits: Vec<(usize, Vec<Change>)>,
    note: Option<NodeId>,
) -> (Vec<f64>, usize) {
    let core = Core::new(Session::new(rate(HZ)), registry());
    let (mut control, mut audio) = core.start(graph).expect("the graph makes sense");
    if let Some(node) = note {
        let sent = control.send_note(node, Flicks::ZERO, start(1, 60.0, 0.8));
        sent.expect("there is room");
    }
    for (sample, edit) in edits.into_iter().filter(|(_, edit)| !edit.is_empty()) {
        let preparer = control.preparer().expect("nothing is withdrawn");
        let edit = preparer.prepare(Edit::new(edit));
        let time = Flicks::from_sample(sample as u64, rate(HZ));
        let sent = control.send_edit(edit.expect("it fits"), time);
        sent.expect("there is room");
    }
    let mut heard = Vec::with_capacity(sound.len());
    let used = allocation_counter::measure(|| {
        for sound in sound.chunks(480) {
            let mut io = Io {
                sound,
                heard: std::mem::take(&mut heard),
            };
            audio.compute(sound.len(), &mut io);
            heard = io.heard;
        }
    });
    assert_eq!((used.count_total, used.count_current), (0, 0));
    let latency = control.latency().sample(rate(HZ));
    (heard, usize::try_from(latency).expect("a short time"))
}

/// The level in decibels from each sample on.
fn levels(sound: &[f64]) -> Vec<f64> {
    let windows = sound.windows(WINDOW);
    let power = |window: &[f64]| window.iter().map(|sample| sample * sample).sum::<f64>();
    windows
        .map(|window| db((power(window) / number(WINDOW)).sqrt()))
        .collect()
}

/// Strokes that ring out, eight in a second, with a quiet noise beneath.
fn drums() -> Vec<f64> {
    let noise = noise::<f64>(SAMPLES);
    let sound = noise.into_iter().enumerate().map(|(at, noise)| {
        let within = at % 6_000;
        let ring = math::exp(-number(within) / 1_200.0);
        ring * (0.6 * sine(8, 6_000, within) + 0.25 * noise) + 0.01 * noise
    });
    sound.collect()
}

fn tone() -> Vec<f64> {
    (0..SAMPLES).map(|at| 0.8 * sine(80, 4_800, at)).collect()
}

/// Whether an effect goes on after an edit from where the one before it was. It is compared with
/// graphs in which one of both always was: it is never louder than the louder of them, nor quieter than
/// the quieter one once it has faded in. Behind another look ahead a stroke is heard at another time, so
/// what was there before counts in both places.
///
/// The filters of a new effect hear only the end of a stroke, so there it may miss by a margin in decibels.
fn goes_on(before: &NodeSpec, after: &NodeSpec, [layout, next_layout]: [&Layout; 2], margin: f64) {
    let change = if layout == next_layout {
        Change::ChangeSettings {
            id: EFFECT,
            settings: after.settings.clone(),
        }
    } else {
        let source = NodeSpec::new(source::NAME);
        Change::ReplaceNode {
            id: SOURCE,
            node: source.with_setting(source::LAYOUT, next_layout.clone()),
        }
    };
    for (sound, margin) in [(drums(), margin), (tone(), 0.1)] {
        let graph_before = graph(before, layout);
        let (heard, latency) = play(&sound, &graph_before, vec![change.clone()]);
        let (old, old_latency) = play(&sound, &graph_before, vec![]);
        let (new, new_latency) = play(&sound, &graph(after, next_layout), vec![]);
        assert_eq!(latency, new_latency);
        let [heard, old, new] = [heard, old, new].map(|sound| levels(&sound));
        let faded_in = MOMENT + latency.max(old_latency) + FADE;
        for at in MOMENT - WINDOW..SAMPLES - 5 * WINDOW {
            let as_it_was = [old[at], old[at + old_latency - latency]];
            let highest = as_it_was.into_iter().fold(new[at], math::max);
            let lowest = as_it_was.into_iter().fold(new[at], math::min);
            assert!(
                heard[at] < highest + margin,
                "{}, {} samples after the edit: {} dB instead of {highest}",
                before.type_name,
                at - MOMENT,
                heard[at]
            );
            assert!(
                at < faded_in || heard[at] > lowest - margin,
                "{}, {} samples after the edit: {} dB instead of {lowest}",
                before.type_name,
                at - MOMENT,
                heard[at]
            );
        }
    }
}

/// A setting changes, or mono sound becomes stereo.
fn goes_on_in_any_case(before: &NodeSpec, after: &NodeSpec, margin: f64) {
    let (mono, stereo) = (Layout::mono(), Layout::stereo());
    goes_on(before, after, [&mono, &mono], margin);
    goes_on(before, before, [&mono, &stereo], margin);
    goes_on(before, before, [&stereo, &mono], margin);
}

#[test]
fn a_compressor_goes_on_from_the_level_of_the_one_before_it() {
    // One that is quick and one that is slow, and one with a slow stage.
    for (attack, release, slow_stage) in
        [(0.001, 0.02, false), (0.1, 0.3, false), (0.01, 0.05, true)]
    {
        let before = NodeSpec::new(compressor::NAME)
            .with_value(compressor::THRESHOLD, Decibels(-30.0))
            .with_value(compressor::RATIO, Plain(4.0))
            .with_value(compressor::ATTACK, Seconds(attack))
            .with_value(compressor::RELEASE, Seconds(release))
            .with_value(compressor::SLOW_STAGE, slow_stage);
        let ahead = |spec: &NodeSpec, seconds| {
            let spec = spec.clone();
            spec.with_setting(compressor::LOOK_AHEAD, Seconds(seconds))
        };
        let peaks = before.clone();
        let peaks = peaks.with_setting(compressor::DETECTOR, Detector::Peaks);
        goes_on_in_any_case(&before, &ahead(&before, 0.005), 1.7);
        goes_on_in_any_case(&ahead(&before, 0.005), &ahead(&before, 0.001), 1.7);
        goes_on_in_any_case(&peaks, &ahead(&peaks, 0.005), 1.7);
    }
}

#[test]
fn a_limiter_goes_on_from_the_gain_of_the_one_before_it() {
    for slow_stage in [false, true] {
        let ahead = |seconds| {
            NodeSpec::new(limiter::NAME)
                .with_setting(limiter::LOOK_AHEAD, Seconds(seconds))
                .with_value(limiter::CEILING, Decibels(-20.0))
                .with_value(limiter::RELEASE, Seconds(0.1))
                .with_value(limiter::SLOW_STAGE, slow_stage)
        };
        goes_on_in_any_case(&ahead(0.005), &ahead(0.015), 0.6);
        goes_on_in_any_case(&ahead(0.005), &ahead(0.0015), 0.6);
    }
}

/// After a loud passage the slow stage holds on to its gain for a while. The edit comes in that time, which
/// must not begin again.
#[test]
fn a_limiter_goes_on_waiting_for_as_long_as_the_one_before_it_would() {
    let sound = tone().into_iter().enumerate();
    let sound = sound.map(|(at, sample)| if at < 14_400 { sample } else { 0.05 * sample });
    let sound: Vec<_> = sound.collect();
    let before = NodeSpec::new(limiter::NAME)
        .with_value(limiter::CEILING, Decibels(-20.0))
        .with_value(limiter::SLOW_STAGE, true);
    let after = before.clone();
    let after = after.with_setting(limiter::LOOK_AHEAD, Seconds(0.0055));
    let change = Change::ChangeSettings {
        id: EFFECT,
        settings: after.settings,
    };
    let graph = graph(&before, &Layout::mono());
    let [heard, left] = [vec![change], vec![]].map(|edit| levels(&play(&sound, &graph, edit).0));
    // By the end the gain rises faster.
    assert!(left[SAMPLES - WINDOW] > left[MOMENT] + 2.0);
    let after = heard.into_iter().zip(left).enumerate();
    for (at, (heard, left)) in after.skip(MOMENT + 2 * FADE) {
        assert!(
            (heard - left).abs() < 0.1,
            "{at}: {heard} dB instead of {left}"
        );
    }
}

#[test]
fn a_band_goes_on_from_the_level_of_the_one_before_it() {
    for (attack, release) in [(0.001, 0.02), (0.05, 0.3)] {
        let before = NodeSpec::new(equalizer::NAME)
            .with_setting(equalizer::BANDS, 1)
            .with_value(equalizer::FREQUENCY.at(0), Hertz(200.0))
            .with_value(equalizer::Q.at(0), Plain(0.5))
            .with_value(equalizer::THRESHOLD.at(0), Decibels(-40.0))
            .with_value(equalizer::RATIO.at(0), Plain(4.0))
            .with_value(equalizer::RANGE.at(0), Decibels(18.0))
            .with_value(equalizer::ATTACK.at(0), Seconds(attack))
            .with_value(equalizer::RELEASE.at(0), Seconds(release));
        let after = before.clone().with_setting(equalizer::BANDS, 8);
        goes_on_in_any_case(&before, &after, 2.1);
        goes_on_in_any_case(&after, &before, 2.1);
    }
}

#[test]
fn a_meter_goes_on_from_the_level_of_the_one_before_it() {
    let before = NodeSpec::new(meter::NAME);
    let after = before.clone().with_setting(meter::MEAN_TIME, Seconds(0.4));
    goes_on_in_any_case(&before, &after, 0.5);
}

#[test]
fn a_follower_goes_on_from_the_level_of_the_one_before_it() {
    let [slow, quick] = [(0.05, 0.5), (0.0001, 0.001)].map(|(attack, release)| {
        NodeSpec::new(follower::NAME)
            .with_value(follower::ATTACK, Seconds(attack))
            .with_value(follower::RELEASE, Seconds(release))
    });
    let peaks = slow.clone();
    let peaks = peaks.with_setting(follower::DETECTOR, Detector::Peaks);
    goes_on_in_any_case(&slow, &peaks, 1.0);
    goes_on_in_any_case(&peaks, &slow, 1.0);
    // This one is quicker than the mean level is found, which also has to go on.
    let (mono, stereo) = (Layout::mono(), Layout::stereo());
    goes_on(&quick, &quick, [&mono, &stereo], 3.0);
    goes_on(&quick, &quick, [&stereo, &mono], 3.0);
}

/// The second edit takes latency away in front of the new effect, so that it hears sound sooner than the
/// edit that has brought it had planned.
#[test]
fn an_effect_goes_on_also_if_sound_reaches_it_earlier_than_planned() {
    let compressor = NodeSpec::new(compressor::NAME)
        .with_value(compressor::THRESHOLD, Decibels(-30.0))
        .with_value(compressor::RATIO, Plain(10.0))
        .with_value(compressor::ATTACK, Seconds(0.1));
    let first = GAINS[0];
    let limiter =
        |seconds| NodeSpec::new(limiter::NAME).with_setting(limiter::LOOK_AHEAD, Seconds(seconds));
    let mut graph = graph(&compressor, &Layout::mono());
    graph.nodes.insert(first, limiter(0.02));
    graph.edges = [
        Edge::new((SOURCE, source::OUT), (first, limiter::IN)),
        Edge::new((first, limiter::OUT), (EFFECT, compressor::IN)),
        Edge::new((EFFECT, compressor::OUT), (SINK, sink::IN)),
    ]
    .into_iter()
    .zip(6..)
    .map(|(edge, id)| (EdgeId::new(id), edge))
    .collect();
    let settings = |id, node: NodeSpec| Change::ChangeSettings {
        id,
        settings: node.settings,
    };
    let ahead = compressor.with_setting(compressor::LOOK_AHEAD, Seconds(0.005));
    let sound = tone();
    let before = levels(&play(&sound, &graph, vec![]).0)[MOMENT - WINDOW];
    for distance in [1, 100, 400, 900, 1_500] {
        let edits = vec![
            (MOMENT, vec![settings(EFFECT, ahead.clone())]),
            (MOMENT + distance, vec![settings(first, limiter(0.0005))]),
        ];
        let (heard, _) = play_edits(&sound, &graph, edits, None);
        let loudest = levels(&heard)[MOMENT - WINDOW..]
            .iter()
            .fold(f64::NEG_INFINITY, |most, level| math::max(most, *level));
        assert!(
            loudest < before + 0.2,
            "{distance} samples apart: {loudest} dB instead of {before}"
        );
    }
}

/// Two effects of which one changes nothing sound the same in both orders. So nothing must be heard but
/// that the filters of the new ones begin.
#[test]
fn effects_that_change_places_go_on_from_their_levels() {
    let compressor = NodeSpec::new(compressor::NAME)
        .with_value(compressor::THRESHOLD, Decibels(-30.0))
        .with_value(compressor::RATIO, Plain(4.0))
        .with_value(compressor::RELEASE, Seconds(0.3));
    let limiter = NodeSpec::new(limiter::NAME)
        .with_value(limiter::CEILING, Decibels(-20.0))
        .with_value(limiter::RELEASE, Seconds(0.3));
    let next = GAINS[0];
    let ways = |nodes: [NodeId; 4]| {
        let pairs = nodes.windows(2).map(|pair| [pair[0], pair[1]]);
        let edges = pairs.map(|[from, to]| Edge::new((from, gain::OUT), (to, gain::IN)));
        (6..).map(EdgeId::new).zip(edges).collect::<Vec<_>>()
    };
    let before = ways([SOURCE, EFFECT, next, SINK]);
    let after = ways([SOURCE, next, EFFECT, SINK]).into_iter();
    let swap: Vec<_> = after
        .map(|(id, edge)| Change::ReplaceEdge { id, edge })
        .collect();
    for (effect, margin) in [(compressor, 1.7), (limiter, 0.6)] {
        let mut graph = graph(&effect, &Layout::mono());
        graph.nodes.insert(next, NodeSpec::new(gain::NAME));
        graph.edges = before.iter().cloned().collect();
        for (sound, margin) in [(drums(), margin), (tone(), 0.1)] {
            let (heard, _) = play(&sound, &graph, swap.clone());
            let (left, _) = play(&sound, &graph, vec![]);
            for (at, (heard, left)) in levels(&heard).into_iter().zip(levels(&left)).enumerate() {
                assert!(
                    (heard - left).abs() < margin,
                    "{}, {at}: {heard} dB instead of {left}",
                    effect.type_name
                );
            }
        }
    }
}

/// The level of one instrument moves another one, and then the other way around. Both hear each other
/// during the fade if both stay, and the note of the first one ends if none does.
#[test]
fn an_instrument_keeps_its_notes_where_it_changes_places_with_another() {
    let [first, second] = GAINS;
    let instrument = || NodeSpec::new(synthesizer::NAME);
    let mut graph = graph(&NodeSpec::new(meter::NAME), &Layout::stereo());
    graph.nodes = [
        (EFFECT, NodeSpec::new(meter::NAME)),
        (first, instrument()),
        (second, instrument()),
        (SINK, NodeSpec::new(sink::NAME)),
    ]
    .into();
    let ways = |from, to| {
        let level = Target::parameter(to, synthesizer::LEVEL, CvAction::Moves);
        [
            Edge::new((from, synthesizer::OUT), (EFFECT, meter::IN)),
            Edge::new((EFFECT, meter::PEAK), level).with_gain(Ratio(0.0)),
        ]
    };
    let ids = || (6..).map(EdgeId::new);
    graph.edges = ids().zip(ways(first, second)).collect();
    let heard = Edge::new((first, synthesizer::OUT), (SINK, sink::IN));
    graph.edges.insert(EdgeId::new(8), heard);
    let back = ids().zip(ways(second, first));
    let back = back.map(|(id, edge)| Change::ReplaceEdge { id, edge });
    let silence = vec![0.0; SAMPLES];
    let edits = vec![(MOMENT, back.collect())];
    let (heard, _) = play_edits(&silence, &graph, edits, Some(first));
    let (left, _) = play_edits(&silence, &graph, vec![], Some(first));
    assert!(levels(&left)[MOMENT..].iter().all(|level| *level > -40.0));
    assert!(heard == left, "its sound changes");
}

/// Something else begins to listen to a piano while its hammer still waits.
#[test]
fn a_hammer_that_waits_still_arrives_after_an_edit() {
    let late = NodeSpec::new(piano::NAME).with_value(piano::LOOSE_TIMING, Seconds(0.02));
    let mut graph = Graph::default();
    graph
        .nodes
        .extend([(EFFECT, late), (SINK, NodeSpec::new(sink::NAME))]);
    let edge = Edge::new((EFFECT, piano::OUT), (SINK, sink::IN));
    graph.edges.insert(EdgeId::new(6), edge);
    let silence = vec![0.0; 9_600];
    let (left, _) = play_edits(&silence, &graph, vec![], Some(EFFECT));
    let arrives = left.iter().position(|one| *one != 0.0).expect("a sound");
    assert!(arrives > 96, "{arrives}");
    let node = NodeSpec::new(meter::NAME);
    let add = Change::AddNode {
        id: SOURCE,
        node,
        group: None,
    };
    let edge = Edge::new((EFFECT, piano::OUT), (SOURCE, meter::IN));
    let listen = Change::AddEdge {
        id: EdgeId::new(7),
        edge,
        group: None,
    };
    let edits = vec![(arrives / 2, vec![add, listen])];
    let (heard, _) = play_edits(&silence, &graph, edits, Some(EFFECT));
    assert!(heard == left, "its sound changes");
}

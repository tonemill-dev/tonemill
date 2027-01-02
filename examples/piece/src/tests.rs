//! What the piece promises to an application.

#![expect(
    clippy::manual_assert_eq,
    reason = "a failure would print minutes of sound"
)]

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use tonemill::audio::AudioIo;
use tonemill::control::Core;
use tonemill::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec, Owner, Target};
use tonemill::node::Session;
use tonemill::nodes::basic::gain;
use tonemill::nodes::{self, reverb, sink, synthesizer};
use tonemill::unit::{Decibels, Ratio};
use tonemill::{Amount, Audio, Flicks, NoteAction, NoteId, Pitch, SampleRate, Transport};

use crate::{Content, Message, Moved, Plan, Player, graph, sounds};

/// Where high tones do not matter, so that minutes of music take seconds.
const LOW: u32 = 16_000;
/// Where they do.
const USUAL: u32 = 48_000;

#[test]
fn any_cut_of_time_gives_the_same_messages() {
    let plan = Plan::new(rate(LOW), Flicks::ZERO);
    let all = plan.during(Flicks::ZERO..Flicks::MAX);
    assert!(all.is_sorted_by_key(|message| message.time));

    // Right at each message, where one that is lost or comes twice would show, and with many at once.
    let at_messages = all.iter().map(|message| message.time).collect();
    let seconds = (1..30).map(|some| Flicks::from_seconds(7 * some)).collect();
    let all_cuts: [Vec<Flicks>; 2] = [at_messages, seconds];
    for cuts in all_cuts {
        let mut start = Flicks::ZERO;
        let mut pieces: Vec<Message> = Vec::new();
        for end in cuts.into_iter().chain([Flicks::MAX]) {
            pieces.extend_from_slice(plan.during(start..end));
            start = end;
        }
        assert!(pieces == all);
    }
}

#[test]
fn it_can_start_at_any_time() {
    let start = Flicks::from_seconds(100);
    let [early, late] = [Flicks::ZERO, start].map(|start| Plan::new(rate(LOW), start));
    assert_eq!(late.end(), early.end() + start);
    let [early, late] = [&early, &late].map(|plan| plan.during(Flicks::ZERO..Flicks::MAX));
    assert_eq!(early.len(), late.len());
    for (early, late) in early.iter().zip(late) {
        assert_eq!(late.time, early.time + start);
        match (&early.content, &late.content) {
            (Content::Curve(early, on_time), Content::Curve(late, later)) => {
                assert_eq!(early, late);
                let times = on_time.points().iter().map(|point| point.time + start);
                assert!(times.eq(later.points().iter().map(|point| point.time)));
            }
            (Content::Transport(early), Content::Transport(late)) => {
                assert_eq!(early.bars(), late.bars());
            }
            (early, late) => assert_eq!(early, late),
        }
    }
}

#[test]
fn filters_faders_and_sends_move() {
    let plan = Plan::new(rate(LOW), Flicks::ZERO);
    let messages = plan.during(Flicks::ZERO..Flicks::MAX).iter();
    let moved: Vec<_> = messages
        .filter_map(|message| match &message.content {
            Content::Curve(moved, _) => Some(*moved),
            _ => None,
        })
        .collect();
    for expected in [
        Moved::Parameter(graph::PAD, synthesizer::CUTOFF.name(), 0),
        Moved::Parameter(graph::ORGAN_FADER, gain::GAIN.name(), 0),
        Moved::Parameter(graph::ROOM, reverb::DECAY.name(), 0),
        Moved::Gain(graph::LEAD_TO_ECHO),
    ] {
        assert!(moved.contains(&expected), "{expected:?}");
    }
}

#[test]
fn held_chords_keep_the_tones_that_they_share() {
    let plan = Plan::new(rate(LOW), Flicks::ZERO);
    // A part begins with a new chord, whatever sounded before.
    let parts: Vec<_> = transports(&plan).iter().map(|(time, _)| *time).collect();
    let mut held = BTreeMap::new();
    let mut ended = BTreeMap::new();
    let messages = plan.during(Flicks::ZERO..Flicks::MAX);
    for (index, message) in messages.iter().enumerate() {
        match message.content {
            Content::Note(graph::PAD, NoteAction::Start { id, pitch, .. }) => {
                let key = pitch.semitones().to_bits();
                let sounds = held.values().any(|other| *other == key);
                let again = sounds || ended.get(&key) == Some(&message.time);
                assert!(
                    !again || parts.contains(&message.time),
                    "{pitch:?} is struck again"
                );
                held.insert(id, key);
            }
            Content::Note(graph::PAD, NoteAction::End { id, .. }) => {
                let key = held.remove(&id).expect("a note that sounds");
                ended.insert(key, message.time);
            }
            _ => {}
        }
        // Once all of a moment has happened, a chord has its four tones.
        if messages
            .get(index + 1)
            .is_none_or(|next| next.time > message.time)
        {
            let count = held.len();
            assert!(matches!(count, 0 | 4), "{count} at {:?}", message.time);
        }
    }
    assert!(held.is_empty() && !ended.is_empty());
}

#[test]
fn meters_and_tempos_are_where_the_piece_says() {
    let plan = Plan::new(rate(LOW), Flicks::ZERO);
    let transports = transports(&plan);
    // The bar with which each part begins, counted from 0, its meter, and its tempo there.
    let parts = [
        (0, [4, 4], 84),
        (6, [4, 4], 84),
        (18, [3, 4], 84),
        (34, [7, 8], 84),
        (50, [4, 4], 96),
        (62, [4, 4], 96),
    ];
    for (bar, meter, tempo) in parts {
        let begins = transports.iter().position(|(time, transport)| {
            let beat = transport.beat(*time);
            beat.bar == bar && beat.beat == 0
        });
        let place = begins.expect("a transport at the bar line");
        let (time, transport) = &transports[place];
        // The one before it comes to the same bar line then, and not to another one or past it.
        if let Some((_, before)) = place.checked_sub(1).map(|before| transports[before]) {
            let last = before.beat(*time - Flicks::new(MILLISECOND));
            assert_eq!(
                (last.bar, before.beat(*time).bar),
                (bar - 1, bar),
                "bar {bar}"
            );
        }
        let found = transport.bars().meter;
        assert_eq!([found.numerator(), found.denominator()], meter, "bar {bar}");
        assert_eq!(
            transport.tempo(*time).milli_bpm(),
            tempo * 1_000,
            "bar {bar}"
        );
    }

    // It gets faster once, and slower once, and both take several bars.
    let tempo = |time| transport_at(&transports, time).tempo(time).milli_bpm();
    let [fast, slow] = [50, 62].map(|bar| {
        let mut times = transports.iter().map(|(time, _)| *time);
        let time = times.find(|time| transport_at(&transports, *time).beat(*time).bar == bar);
        time.expect("a transport at the bar line")
    });
    assert!((84_001..96_000).contains(&tempo(fast - Flicks::from_seconds(1))));
    assert!((56_001..96_000).contains(&tempo(slow + Flicks::from_seconds(10))));
    let tempos: Vec<_> = (0..=plan.end().get() / Flicks::PER_SECOND)
        .map(|second| tempo(Flicks::from_seconds(second)))
        .collect();
    let mut ways: Vec<_> = tempos.windows(2).map(|two| two[1].cmp(&two[0])).collect();
    ways.retain(|way| way.is_ne());
    ways.dedup();
    assert_eq!(ways, [Ordering::Greater, Ordering::Less]);
    assert_eq!(tempos.last(), Some(&56_000));
    let (_, last) = transports.last().expect("the end");
    assert!(!last.is_running());
    let three_minutes = Flicks::from_seconds(170)..Flicks::from_seconds(200);
    assert!(three_minutes.contains(&plan.end()));
}

#[test]
fn the_graph_is_accepted() {
    let second = How {
        rate: LOW,
        until: Some(Flicks::from_seconds(1)),
        ..HOW
    };
    let heard = hear(&graph::build(), &second, graph::SPEAKERS);
    assert_eq!(heard.len(), LOW as usize);
}

/// One test for all of it, as it takes long to play.
#[test]
fn the_whole_piece_plays_without_a_condition() {
    let mut graph = graph::build();
    assert_eq!(graph.groups.len(), 8);
    // What each strip, the room and the echo give to the mix.
    let into_main = |edge: &&Edge| edge.to.end().of == Owner::Node(graph::MAIN);
    let edges: Vec<_> = graph.edges.values().filter(into_main).cloned().collect();
    assert_eq!(edges.len(), 10);
    for (number, edge) in (1..).zip(edges) {
        listen(&mut graph, number, edge);
    }
    for (sink, node) in [(BEFORE_GLUE, graph::GLUE), (BEFORE_LIMITER, graph::LIMITER)] {
        let into_node = |edge: &&Edge| edge.to.end().of == Owner::Node(node);
        let edge = graph.edges.values().find(into_node).cloned();
        listen(&mut graph, sink, edge.expect("the mix"));
    }
    let [before_glue, before_limiter] = [BEFORE_GLUE, BEFORE_LIMITER].map(NodeId::new);
    let mut whole = Whole {
        peaks: Peaks::default(),
        glued: Change::new(before_glue, before_limiter),
        limited: Change::new(before_limiter, graph::SPEAKERS),
    };
    play(&graph, &HOW, &mut whole);
    let Whole {
        peaks,
        glued,
        limited,
    } = whole;

    let loudest = |blocks: &[f32]| blocks.iter().copied().fold(0.0, larger);
    let mix = &peaks.0[&graph::SPEAKERS];
    let peak = decibels(loudest(mix));
    assert!((-1.1..-0.95).contains(&peak), "peak {peak} dB");
    let tail = loudest(&mix[mix.len() - USUAL as usize / HOW.frames..]);
    assert!(tail < 0.001, "it still sounds: {tail}");
    assert_eq!(peaks.0.len(), 13);
    for (sink, blocks) in &peaks.0 {
        let peak = loudest(blocks);
        assert!(peak > 0.02, "what sink {sink} hears of the mix: {peak}");
    }

    // The sound before the limiter comes to its sink as late as the sound after it. So both are the
    // same, to the last bit, wherever the limiter has nothing to do.
    let deepest = decibels(limited.least);
    assert!((-3.0..-1.0).contains(&deepest), "{deepest} dB");
    let [same, all] = [limited.same, limited.all].map(f64::from);
    assert!(same > 0.9 * all, "{same} samples of {all} pass as they are");

    // Beside the gain that it has where the mix is soft. With more, one hears it at work.
    let taken = decibels(glued.least / glued.most);
    assert!((-2.0..-0.5).contains(&taken), "the glue takes {taken} dB");
}

#[test]
fn how_far_ahead_it_is_sent_makes_no_difference() {
    let play = |ahead, frames, queue| {
        let how = How {
            rate: LOW,
            until: Some(Flicks::from_seconds(40)),
            ahead,
            frames,
            queue,
        };
        hear(&graph::build(), &how, graph::SPEAKERS)
    };
    let at_once = play(Flicks::MAX, 1_000, 10_000);
    assert!(play(Flicks::new(20 * MILLISECOND), 160, 1_024) == at_once);
    // More than the core has room for: the player goes on where it stopped.
    assert!(play(Flicks::MAX, 1_000, 200) == at_once);
}

#[test]
fn the_kick_moves_the_bass_down() {
    let how = How {
        rate: LOW,
        until: Some(Flicks::from_seconds(34)),
        ..HOW
    };
    let [with, without] = [true, false].map(|listens| {
        let mut graph = graph::build();
        let is_bass = |edge: &&Edge| edge.from.of == Owner::Node(graph::DUCKER);
        let bass = graph.edges.values().find(is_bass).cloned();
        listen(&mut graph, 1, bass.expect("the bass"));
        let is_ear = |edge: &Edge| edge.from.of == Owner::Node(graph::KICK);
        graph.edges.retain(|_, edge| listens || !is_ear(edge));
        hear(&graph, &how, NodeId::new(1))
    });
    // A tenth of a second after the first kick, and a second and a half before, without a drum.
    let kick = Plan::new(rate(LOW), Flicks::ZERO)
        .during(Flicks::ZERO..Flicks::MAX)
        .iter()
        .find_map(|message| match message.content {
            Content::Note(graph::DRUMS, NoteAction::Start { pitch, .. }) => {
                (pitch == Pitch::new(36.0).expect("a pitch")).then_some(message.time)
            }
            _ => None,
        })
        .expect("a kick");
    let change = |from: Flicks| {
        let first = frames(from, LOW);
        let stretch = first..first + LOW as usize / 10;
        let level =
            |sound: &[[f32; 2]]| mean_square(sound[stretch.clone()].iter().map(|both| both[0]));
        10.0 * (level(&with) / level(&without)).log10()
    };
    let during = change(kick + Flicks::new(20 * MILLISECOND));
    assert!((-3.0..-1.0).contains(&during), "{during} dB");
    // It is back while the note is still held, or the bass would be heard to pump.
    let after = change(kick + Flicks::new(250 * MILLISECOND));
    assert!(after > -0.5, "{after} dB");
    let before = change(Flicks::new(kick.get() - 1_500 * MILLISECOND));
    assert!(before.abs() < 0.1, "{before} dB");
}

#[test]
fn every_sound_is_as_loud_in_mono() {
    let sounds = [
        ("bass", sounds::bass(), &[38.0][..]),
        ("pad", sounds::pad(), &[57.0, 62.0, 64.0, 66.0]),
        ("lead", sounds::lead(), &[78.0]),
        ("pluck", sounds::pluck(), &[57.0, 64.0]),
        ("bell", sounds::bell(), &[57.0, 66.0]),
        ("piano", sounds::piano(), &[50.0, 57.0, 66.0]),
        ("organ", sounds::organ(), &[53.0, 57.0, 60.0, 62.0]),
    ];
    for (name, sound, pitches) in sounds {
        check_mono(name, sound, pitches);
    }
}

#[test]
fn every_drum_sounds_and_is_as_loud_in_mono() {
    let plan = Plan::new(rate(LOW), Flicks::ZERO);
    let messages = plan.during(Flicks::ZERO..Flicks::MAX).iter();
    let keys: BTreeSet<_> = messages
        .filter_map(|message| match message.content {
            Content::Note(graph::DRUMS, NoteAction::Start { pitch, .. }) => {
                Some(pitch.semitones().to_bits())
            }
            _ => None,
        })
        .collect();
    assert!(!keys.is_empty());
    for pitch in keys.into_iter().map(f64::from_bits) {
        check_mono(&format!("drum {pitch}"), sounds::drums(), &[pitch]);
    }
}

/// That these notes sound, and lose at most 1.5 dB in mono.
fn check_mono(name: &str, sound: NodeSpec, pitches: &[f64]) {
    let mut graph = Graph::default();
    graph.nodes.insert(graph::BASS, sound);
    let edge = Edge::new((graph::BASS, synthesizer::OUT), (graph::MAIN, sink::IN));
    listen(&mut graph, 1, edge);
    let (mut control, mut audio) = core(USUAL, 1_024).start(&graph).expect("a graph");
    for (id, pitch) in (0..).zip(pitches) {
        let start = NoteAction::Start {
            id: NoteId(id),
            pitch: Pitch::new(*pitch).expect("a pitch"),
            velocity: Amount::HALF,
        };
        let sent = control.send_note(graph::BASS, Flicks::ZERO, start);
        sent.expect("an instrument");
    }
    let mut heard = Heard(NodeId::new(1), Vec::new());
    audio.compute(USUAL as usize * 3, &mut heard);
    let sound = &heard.1;
    let sides = mean_square(sound.as_flattened().iter().copied());
    let middle = mean_square(sound.iter().map(|[left, right]| (left + right) / 2.0));
    let change = 10.0 * (middle / sides).log10();
    assert!(sides > 1e-9, "{name} is silent");
    assert!(change > -1.5, "{name}: {change} dB");
}

const MILLISECOND: u64 = Flicks::PER_SECOND / 1_000;

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).expect("a rate")
}

fn core(hz: u32, queue: usize) -> Core<f32> {
    Core::new(Session::new(rate(hz)), nodes::registry())
        .with_data(sounds::data())
        .with_queue_size(queue)
}

/// How a test plays the piece.
struct How {
    rate: u32,
    /// Up to this time, or until it has rung out.
    until: Option<Flicks>,
    ahead: Flicks,
    /// How many are computed at once.
    frames: usize,
    queue: usize,
}

const HOW: How = How {
    rate: USUAL,
    until: None,
    ahead: Flicks::from_seconds(1),
    frames: 512,
    queue: 1_024,
};

/// All that one sink takes, in frames.
struct Heard(NodeId, Vec<[f32; 2]>);

impl AudioIo<f32> for Heard {
    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, f32>) {
        if sink == self.0 {
            let channel = |index| sound.channel(index).expect("stereo").iter();
            let frames = channel(0).zip(channel(1));
            self.1.extend(frames.map(|(left, right)| [*left, *right]));
        }
    }
}

/// The loudest sample of each block at each sink.
#[derive(Default)]
struct Peaks(BTreeMap<NodeId, Vec<f32>>);

impl AudioIo<f32> for Peaks {
    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, f32>) {
        let samples = sound.channels().flatten().map(|sample| sample.abs());
        let peak = samples.fold(0.0, larger);
        let blocks = self.0.entry(sink).or_default();
        // A block comes in parts.
        match blocks.last_mut() {
            Some(last) if first > 0 => *last = larger(*last, peak),
            _ => blocks.push(peak),
        }
    }
}

/// What the test of the whole piece looks at.
struct Whole {
    peaks: Peaks,
    glued: Change,
    limited: Change,
}

impl AudioIo<f32> for Whole {
    fn write(&mut self, sink: NodeId, first: usize, sound: Audio<'_, f32>) {
        self.peaks.write(sink, first, sound);
        self.glued.write(sink, first, sound);
        self.limited.write(sink, first, sound);
    }
}

/// The numbers of the sinks that hear the mix on its way.
const BEFORE_LIMITER: u64 = 11;
const BEFORE_GLUE: u64 = 12;

/// What happens to the samples between two sinks.
struct Change {
    before: NodeId,
    after: NodeId,
    heard: Vec<f32>,
    given: Vec<f32>,
    all: u32,
    /// How many stay as they are.
    same: u32,
    /// The lowest and the highest gain of a loud sample.
    least: f32,
    most: f32,
}

impl Change {
    fn new(before: NodeId, after: NodeId) -> Self {
        Self {
            before,
            after,
            heard: Vec::new(),
            given: Vec::new(),
            all: 0,
            same: 0,
            least: f32::INFINITY,
            most: 0.0,
        }
    }
}

impl AudioIo<f32> for Change {
    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, f32>) {
        let own = if sink == self.after {
            &mut self.given
        } else if sink == self.before {
            &mut self.heard
        } else {
            return;
        };
        own.extend(sound.channels().flatten());
        // Both sinks get the same stretch, one after the other.
        if self.heard.len() != self.given.len() {
            return;
        }
        for (heard, given) in self.heard.drain(..).zip(self.given.drain(..)) {
            self.all += 1;
            self.same += u32::from(heard.to_bits() == given.to_bits());
            if heard.abs() > 0.1 {
                let gain = given / heard;
                self.least = -larger(-self.least, -gain);
                self.most = larger(self.most, gain);
            }
        }
    }
}

fn decibels(gain: f32) -> f64 {
    let Decibels(level) = Ratio(f64::from(gain)).into();
    level
}

fn larger(one: f32, other: f32) -> f32 {
    if one > other { one } else { other }
}

/// Plays the piece from its start. The core must have nothing to report. Gives the latency, by which
/// the sound comes later than the music.
fn play(graph: &Graph, how: &How, io: &mut impl AudioIo<f32>) -> Flicks {
    let core = core(how.rate, how.queue);
    let (mut control, mut audio) = core.start(graph).expect("the graph is accepted");
    let mut player = Player::new(Plan::new(rate(how.rate), Flicks::ZERO));
    let ring_out = Flicks::from_seconds(10);
    let until = how.until.unwrap_or(player.plan().end() + ring_out);
    let latency = control.latency();
    while audio.time() < until + latency {
        let sent = player.send_until(&mut control, audio.time() + how.ahead);
        sent.expect("nothing is refused");
        audio.compute(how.frames, io);
        assert_eq!(control.take_conditions(), []);
    }
    latency
}

/// What one sink takes of the music from its start up to a time.
fn hear(graph: &Graph, how: &How, sink: NodeId) -> Vec<[f32; 2]> {
    let mut heard = Heard(sink, Vec::new());
    let latency = play(graph, how, &mut heard);
    heard.1.drain(..frames(latency, how.rate));
    let until = how.until.expect("a time");
    heard.1.truncate(frames(until, how.rate));
    heard.1
}

/// Adds a sink that hears what an edge brings somewhere else.
fn listen(graph: &mut Graph, sink: u64, edge: Edge) {
    let id = NodeId::new(sink);
    graph.nodes.insert(id, NodeSpec::new(sink::NAME));
    let to = Target::from((id, sink::IN));
    // Nodes and edges share their numbers.
    let edge_id = EdgeId::new(100 + sink);
    graph.edges.insert(edge_id, Edge { to, ..edge });
}

fn transports(plan: &Plan) -> Vec<(Flicks, Transport)> {
    let messages = plan.during(Flicks::ZERO..Flicks::MAX).iter();
    messages
        .filter_map(|message| match message.content {
            Content::Transport(transport) => Some((message.time, transport)),
            _ => None,
        })
        .collect()
}

/// The one that holds at a time.
fn transport_at(transports: &[(Flicks, Transport)], time: Flicks) -> Transport {
    let mut latest_first = transports.iter().rev();
    let holds = latest_first.find(|(since, _)| *since <= time);
    holds.expect("one at the start").1
}

fn frames(time: Flicks, rate: u32) -> usize {
    let frames = time.get() / (Flicks::PER_SECOND / u64::from(rate));
    usize::try_from(frames).expect("a short time")
}

fn mean_square(samples: impl Iterator<Item = f32>) -> f64 {
    let add = |(sum, count), sample| (sum + f64::from(sample).powi(2), count + 1.0);
    let (sum, count) = samples.fold((0.0, 0.0), add);
    sum / count
}

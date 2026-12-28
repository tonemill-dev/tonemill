//! What chance promises: the same numbers each time, and nothing in common between them.

use std::collections::VecDeque;

use tonemill_core::audio::AudioIo;
use tonemill_core::chance::Chance;
use tonemill_core::condition::Condition;
use tonemill_core::control::Core;
use tonemill_core::edit::{Change, Edit};
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::{
    AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, NoteInput,
    NoteInputs, NoteOutput, Place, Session, Start, Stretch,
};
use tonemill_core::nodes::sink;
use tonemill_core::parameter::{Key, Values};
use tonemill_core::registry::Registry;
use tonemill_core::{
    Amount, Audio, Flicks, Layout, Note, NoteAction, NoteEvent, NoteId, NoteOrigin, Pitch, Sample,
    SampleRate,
};

#[test]
fn numbers_are_those_that_are_known() {
    // The first ones of the generator `SplitMix64`, as it is published.
    let known = [
        0xE220_A839_7B1D_CDAF,
        0x6E78_9E6A_A1B9_65F4,
        0x06C4_5D18_8009_454F,
        0xF88B_B8A8_724C_81EC,
    ];
    let first = [0, 1, 2, 3].map(|name| Chance::new(0).of(name));
    assert_eq!(first.map(Chance::bits), known);
    let shares = [14_819_496.0, 7_239_838.0, 443_485.0, 16_288_696.0];
    let shares = shares.map(|share| share / 16_777_216.0);
    assert_eq!(
        first.map(Chance::share).map(f64::to_bits),
        shares.map(f64::to_bits)
    );
}

/// What so many names lead to must look like throws of a coin: each bit alone, each bit from one
/// number to the next, and shares against others up to 64 places later.
#[expect(clippy::cast_precision_loss, reason = "small numbers")]
fn check_chance(name: &str, number: impl Fn(u64) -> Chance) {
    const COUNT: usize = 1 << 16;
    // By how many times its usual size a sum of coins may be off. The farthest of the 1,920 sums
    // here is off by 3.8 times, which is usual for so many.
    const MOST: f64 = 5.0;
    let numbers: Vec<_> = (0..COUNT as u64).map(number).collect();
    let coins = |heads: usize, throws: usize| {
        (heads as f64 - throws as f64 / 2.0) / (throws as f64 / 4.0).sqrt()
    };
    for bit in 0..64 {
        let is_set = |chance: &Chance| chance.bits() >> bit & 1 == 1;
        let set = numbers.iter().filter(|chance| is_set(chance)).count();
        let off = coins(set, COUNT);
        assert!(off.abs() < MOST, "{name}: bit {bit} is off by {off}");
        let changes = numbers
            .windows(2)
            .filter(|two| is_set(&two[0]) != is_set(&two[1]));
        let off = coins(changes.count(), COUNT - 1);
        assert!(
            off.abs() < MOST,
            "{name}: changes of bit {bit} are off by {off}"
        );
    }
    // Around 0, with a mean square of 1.
    let even = numbers
        .iter()
        .map(|chance| (chance.share() - 0.5) * 12_f64.sqrt());
    let even: Vec<_> = even.collect();
    let power = even.iter().map(|share| share * share).sum::<f64>() / COUNT as f64;
    assert!(
        (power - 1.0).abs() < 0.02,
        "{name}: a mean square of {power}"
    );
    for later in 1..=64 {
        let pairs = even.iter().zip(&even[later..]);
        let sum: f64 = pairs.map(|(one, other)| one * other).sum();
        let off = sum / ((COUNT - later) as f64).sqrt();
        assert!(
            off.abs() < MOST,
            "{name}: {later} places later, off by {off}"
        );
    }
    // Pairs of neighbours fill a square evenly, but not more evenly than chance does.
    let mut square = [[0_usize; 16]; 16];
    for two in numbers.chunks_exact(2) {
        let [across, up] = [two[0], two[1]].map(|chance| (chance.bits() >> 60) as usize);
        square[across][up] += 1;
    }
    let usual = COUNT as f64 / 2.0 / 256.0;
    let uneven = square
        .iter()
        .flatten()
        .map(|count| *count as f64 - usual)
        .map(|off| off * off / usual);
    // 255 is usual, with a deviation of 23.
    let uneven: f64 = uneven.sum();
    assert!(
        (130.0..400.0).contains(&uneven),
        "{name}: uneven by {uneven}"
    );
}

#[test]
fn every_bit_of_a_name_moves_half_of_the_number() {
    const NAMES: u32 = 1 << 14;
    type Way = fn(u64) -> Chance;
    let ways: [(&str, Way); 2] = [
        ("names", |name| Chance::new(0).of(name)),
        ("seeds", Chance::new),
    ];
    for (what, number) in ways {
        for bit in 0..64 {
            let mut moved = [0_u32; 64];
            for name in 0..u64::from(NAMES) {
                let change = number(name).bits() ^ number(name ^ 1 << bit).bits();
                for (place, moved) in moved.iter_mut().enumerate() {
                    *moved += u32::from(change >> place & 1 == 1);
                }
            }
            for (place, moved) in moved.into_iter().enumerate() {
                let share = f64::from(moved) / f64::from(NAMES);
                let where_to = format!("{what}: bit {bit} moves bit {place} in {share}");
                assert!((share - 0.5).abs() < 0.03, "{where_to}");
            }
        }
    }
}

/// A note, by how it came to a node, its id and its first sample.
fn note(origin: NoteOrigin, id: u64, sample: u64) -> Note {
    let mut event = NoteEvent::new(sample, start(id));
    event.origin = origin;
    Note::start(&event).expect("a start")
}

fn start(id: u64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(60.0).expect("in range"),
        velocity: Amount::ONE,
    }
}

#[test]
fn neighbours_have_nothing_in_common() {
    const APPLICATION: NoteOrigin = NoteOrigin::Application;
    let node = Chance::new(0).of(1);
    check_chance("samples", |sample| node.of(sample));
    check_chance("samples far into a piece", |sample| {
        node.of((1 << 33) + sample)
    });
    check_chance("steps", |step| node.of(32 * step));
    check_chance("samples of 2 channels", |place| {
        node.of(place % 2).of(place / 2)
    });
    check_chance("things of a sample", |place| {
        node.of(place / 4).of(place % 4)
    });
    check_chance("seeds", |seed| Chance::new(seed).of(1).of(48_000));
    check_chance("nodes", |id| Chance::new(0).of(id).of(48_000));
    check_chance("notes", |id| node.of_note(&note(APPLICATION, id, 48_000)));
    check_chance("times of a note", |sample| {
        node.of_note(&note(APPLICATION, 60, sample))
    });
    check_chance("inputs", |place| {
        let origin = NoteOrigin::Input {
            input: u16::try_from(place % 4).expect("below 4"),
            number: u32::try_from(place / 4).expect("a small number"),
        };
        node.of_note(&note(origin, 60, 48_000))
    });
}

#[test]
fn the_order_of_names_matters() {
    let chance = Chance::new(3);
    assert_ne!(chance.of(1).of(2), chance.of(2).of(1));
    assert_ne!(chance.of(0), chance);
    assert_ne!(chance.of(0).of(0), chance.of(0));
}

const NOTES: Key<NoteInput> = Key::new("notes");
const OTHERS: Key<NoteInputs> = Key::new("others");
const NOTES_OUT: Key<NoteOutput> = Key::new("notes out");
const HISS: Key<AudioOutput> = Key::new("hiss");
const DRAWN: Key<AudioOutput> = Key::new("drawn");

/// Gives a share for each sample, and beside it the share of the latest note: from the application
/// in the first channel, and from the inputs in those after it.
struct Dice;

impl NodeType for Dice {
    type Settings = ();

    fn name(&self) -> &'static str {
        "dice"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let [mono, large] = [Layout::mono(), Layout::surround_5_1()].map(Channels::Fixed);
        Ok(NodeDescription::new()
            .with_note_inputs(OTHERS, "The notes that it hears.")
            .with_audio_output(HISS, "The sound that it gives.", mono)
            .with_audio_output(DRAWN, "The sound that it gives.", large))
    }
}

impl<S: Sample> MakeNode<S> for Dice {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(DiceNode {
            hiss: start.place(HISS)?,
            drawn: start.place(DRAWN)?,
            shares: [0.0; 6],
        })
    }
}

struct DiceNode {
    hiss: Place<AudioOutput>,
    drawn: Place<AudioOutput>,
    shares: [f64; 6],
}

impl<S: Sample> Node<S> for DiceNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let mut pieces = stretch.pieces();
        while let Some(mut piece) = pieces.next_piece() {
            let (chance, first) = (piece.chance(), piece.sample());
            for event in piece.notes() {
                let channel = match event.origin {
                    NoteOrigin::Input { number, .. } => 1 + number as usize,
                    _ => 0,
                };
                if let Some(note) = Note::start(event) {
                    self.shares[channel] = chance.of_note(&note).share();
                }
            }
            for channel in piece.output(self.hiss).channels_mut() {
                for (output, sample) in channel.iter_mut().zip(first..) {
                    *output = S::from_f64(chance.of(sample).share());
                }
            }
            let mut drawn = piece.output(self.drawn);
            for (channel, share) in drawn.channels_mut().zip(self.shares) {
                channel.fill(S::from_f64(share));
            }
        }
    }
}

/// Hands on the notes that it hears, so many samples later.
struct Relay(usize);

impl NodeType for Relay {
    type Settings = ();

    fn name(&self) -> &'static str {
        if self.0 == 0 { "relay" } else { "late relay" }
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes that it hears.")
            .with_note_output(NOTES_OUT, "The notes that it gives.")
            .with_latency(self.0))
    }
}

impl<S: Sample> MakeNode<S> for Relay {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(RelayNode {
            output: start.place(NOTES_OUT)?,
            by: self.0 as u64,
            events: VecDeque::new(),
        })
    }
}

struct RelayNode {
    output: Place<NoteOutput>,
    by: u64,
    /// The notes on their way, each with its new sample.
    events: VecDeque<NoteEvent>,
}

impl<S: Sample> Node<S> for RelayNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let rate = stretch.session().rate();
        let later = |event: &NoteEvent| event.later(self.by, rate);
        self.events.extend(stretch.notes().iter().map(later));
        let end = stretch.sample() + stretch.frames() as u64;
        while self.events.front().is_some_and(|event| event.sample < end) {
            let event = self.events.pop_front().expect("it was seen");
            stretch.send_note(self.output, event);
        }
    }
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// Two dice, and a relay that is twice before the first one.
const FIRST: NodeId = NodeId::new(1);
const SECOND: NodeId = NodeId::new(2);
const RELAY: NodeId = NodeId::new(3);
/// What is heard of the first one, of its notes, and of the second one.
const SINKS: [NodeId; 3] = [NodeId::new(10), NodeId::new(11), NodeId::new(12)];

fn graph() -> Graph {
    let mut graph = Graph::default();
    let nodes = [(FIRST, "dice"), (SECOND, "dice"), (RELAY, "relay")];
    let nodes = nodes.map(|(id, name)| (id, NodeSpec::new(name)));
    let layouts = [Layout::mono(), Layout::surround_5_1(), Layout::mono()];
    let sinks = layouts.map(|layout| NodeSpec::new(sink::NAME).with_setting(sink::LAYOUT, layout));
    graph.nodes = nodes
        .into_iter()
        .chain(SINKS.into_iter().zip(sinks))
        .collect();
    let edges = [
        Edge::new((RELAY, NOTES_OUT), (FIRST, OTHERS.at(0))),
        Edge::new((RELAY, NOTES_OUT), (FIRST, OTHERS.at(1))),
        Edge::new((FIRST, HISS), (SINKS[0], sink::IN)),
        Edge::new((FIRST, DRAWN), (SINKS[1], sink::IN)),
        Edge::new((SECOND, HISS), (SINKS[2], sink::IN)),
    ];
    graph.edges = (100..).map(EdgeId::new).zip(edges).collect();
    graph
}

/// What came out of the sinks, channel by channel.
#[derive(Debug, Default, PartialEq)]
struct Heard([Vec<Vec<f64>>; 3]);

impl<S: Sample> AudioIo<S> for Heard {
    fn write(&mut self, sink: NodeId, _: usize, sound: Audio<'_, S>) {
        let place = SINKS
            .iter()
            .position(|id| *id == sink)
            .expect("one of them");
        let heard = &mut self.0[place];
        heard.resize_with(sound.channels().len(), Vec::new);
        for (heard, sound) in heard.iter_mut().zip(sound.channels()) {
            heard.extend(sound.iter().map(|sample| (*sample).into()));
        }
    }
}

const SAMPLES: usize = 4_000;
/// The first sample at which the sinks have faded in.
const START: usize = 480;
/// When the note begins that the application sends to the first node and to the relay, and when it
/// begins again.
const TIMES: [usize; 2] = [1_005, 3_000];

/// Plays a graph in calls of so many samples, with an edit at a sample.
fn play<S: Sample>(graph: &Graph, seed: Option<u64>, call: usize, edit: Option<Change>) -> Heard {
    let mut types = Registry::<S>::new();
    types.insert(Dice).expect("a new name");
    types.insert(Relay(0)).expect("a new name");
    types.insert(Relay(LATER)).expect("a new name");
    let mut core = Core::new(Session::new(rate()), types);
    if let Some(seed) = seed {
        core = core.with_seed(seed);
    }
    let (mut control, mut audio) = core.start(graph).expect("a right graph");
    let time = |sample| Flicks::from_sample(sample as u64, rate());
    for sample in TIMES {
        for node in [FIRST, RELAY] {
            control
                .send_note(node, time(sample), start(60))
                .expect("room");
        }
    }
    if let Some(change) = edit {
        let preparer = control.preparer().expect("nothing is withdrawn");
        let edit = preparer.prepare(Edit::new([change])).expect("it fits");
        control.send_edit(edit, time(1_500)).expect("room");
    }
    let mut heard = Heard::default();
    let mut left = SAMPLES;
    while left > 0 {
        let frames = call.min(left);
        audio.compute(frames, &mut heard);
        left -= frames;
    }
    let mut conditions = control.take_conditions().into_iter();
    let edits = |one| {
        matches!(
            one,
            Condition::EditApplied { .. } | Condition::EditOver { .. }
        )
    };
    assert!(conditions.all(edits), "nothing is lost");
    heard
}

/// How many samples of two sounds are the same, once the sinks have faded in.
fn same(one: &[f64], other: &[f64]) -> usize {
    let pairs = one.iter().zip(other).skip(START);
    pairs
        .filter(|(one, other)| one.to_bits() == other.to_bits())
        .count()
}

#[test]
fn a_graph_draws_the_same_each_time() {
    let whole = play::<f32>(&graph(), None, SAMPLES, None);
    // Any change of this number changes the sound of every piece.
    assert_eq!(whole.0[0][0][START] * 16_777_216.0, 4_651_636.0);
    for call in [1, 7, 32, 1_000] {
        assert_eq!(
            whole,
            play::<f32>(&graph(), None, call, None),
            "calls of {call}"
        );
    }
    assert_eq!(whole, play::<f32>(&graph(), Some(0), 32, None));
    let longer = play::<f64>(&graph(), None, 32, None);
    for (one, other) in whole.0.iter().flatten().zip(longer.0.iter().flatten()) {
        assert_eq!(one[START..], other[START..]);
    }
}

#[test]
fn chance_follows_from_the_seed_and_the_id() {
    let [first, _, second] = play::<f32>(&graph(), None, 32, None).0;
    assert!(same(&first[0], &second[0]) < 5);
    for seed in [1, u64::MAX] {
        let [other, ..] = play::<f32>(&graph(), Some(seed), 32, None).0;
        assert!(same(&first[0], &other[0]) < 5, "seed {seed}");
    }
    // Without the other node, the first one draws the same as with it.
    let mut alone = graph();
    alone.nodes.remove(&SECOND);
    alone.edges.retain(|_, edge| edge.from.of != SECOND.into());
    let [other, ..] = play::<f32>(&alone, None, 32, None).0;
    assert_eq!(first, other);
}

#[test]
fn notes_with_the_same_id_are_different_things() {
    let [_, notes, _] = play::<f32>(&graph(), None, 32, None).0;
    let drawn = |sample: usize| [0, 1, 2].map(|origin| notes[origin][sample]);
    assert_eq!(drawn(TIMES[0] - 1), [0.0; 3]);
    // From the application and through two inputs, and each again when it starts another time.
    let all = TIMES.map(drawn).concat();
    for (place, one) in all.iter().enumerate() {
        assert!(!all[..place].contains(one), "{all:?}");
    }
    // While a note sounds, its chance stays.
    assert_eq!(drawn(TIMES[0]), drawn(TIMES[1] - 1));
}

/// The latency of a late relay.
const LATER: usize = 100;

#[test]
fn a_note_keeps_its_chance_behind_latency() {
    let [_, without, _] = play::<f32>(&graph(), None, 32, None).0;
    let mut late = graph();
    late.nodes.insert(RELAY, NodeSpec::new("late relay"));
    // Its own notes hear this latency as well, as they sound together with those behind the relay.
    let [_, late, _] = play::<f32>(&late, None, 32, None).0;
    for (without, late) in without.iter().zip(&late).take(3) {
        assert_eq!(without[START..SAMPLES - LATER], late[START + LATER..]);
        assert!(without[START..].iter().any(|share| *share != 0.0));
    }
}

/// A node without latency that hears the music later gives its notes later as well.
#[test]
fn a_note_keeps_its_chance_through_a_node_behind_latency() {
    let before = NodeId::new(4);
    let mut graph = graph();
    graph.edges.insert(
        EdgeId::new(200),
        Edge::new((before, NOTES_OUT), (RELAY, NOTES)),
    );
    let [without, late] = ["relay", "late relay"].map(|name| {
        graph.nodes.insert(before, NodeSpec::new(name));
        let [_, notes, _] = play::<f32>(&graph, None, 32, None).0;
        notes
    });
    for (without, late) in without.iter().zip(&late).take(3) {
        assert_eq!(without[START..SAMPLES - LATER], late[START + LATER..]);
        assert!(without[START..].iter().any(|share| *share != 0.0));
    }
}

#[test]
fn a_node_that_takes_the_place_of_another_goes_on_with_its_chance() {
    let [before, ..] = play::<f32>(&graph(), None, 32, None).0;
    let node = NodeSpec::new("dice");
    for change in [
        Change::ClearNode { id: FIRST },
        Change::ReplaceNode { id: FIRST, node },
    ] {
        let [after, ..] = play::<f32>(&graph(), None, 32, Some(change)).0;
        // Both draw the same during the fade as well, so the sound does not change at all.
        for (before, after) in before[0].iter().zip(&after[0]) {
            assert!((before - after).abs() < 1e-6, "{after} instead of {before}");
        }
    }
}

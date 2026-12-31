//! How many places edits need that wait, are withdrawn and are sent again.

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;

use super::*;
use crate::Audio;
use crate::audio::AudioIo;
use crate::edit::Change;
use crate::graph::{Edge, NodeSpec, Owner};
use crate::nodes::{sink, source};

const SOURCE: NodeId = NodeId::new(0);
const WAY: EdgeId = EdgeId::new(1);

struct Nobody;

impl AudioIo<f32> for Nobody {
    fn write(&mut self, _: NodeId, _: usize, _: Audio<'_, f32>) {}
}

/// Both sides of a core that plays a source, and the edits that are neither over nor withdrawn.
struct Playing {
    control: ControlSide<f32>,
    audio: AudioSide<f32>,
    /// Each with the sample for which it was sent.
    waiting: Vec<(EditNumber, u64)>,
    /// For how many samples it has played.
    played: u64,
    /// The last sink so far. No other one had its id.
    sink: u64,
}

impl Playing {
    fn new() -> Self {
        let mut graph = Graph::default();
        graph
            .nodes
            .insert(NodeId::new(2), NodeSpec::new(sink::NAME));
        graph.nodes.insert(SOURCE, NodeSpec::new(source::NAME));
        graph.edges.insert(WAY, way(NodeId::new(2)));
        let core = Core::new(Session::new(rate()), Registry::new());
        let (control, audio) = core.start(&graph).expect("a graph that makes sense");
        Self {
            control,
            audio,
            waiting: Vec::new(),
            played: 0,
            sink: 2,
        }
    }

    /// Puts another sink in the place of the one that is there, with the edge to it, so many samples ahead or
    /// with the last edit.
    fn send(&mut self, ahead: u64) {
        let present = &self.control.last().graph.edges[&WAY];
        let Owner::Node(present) = present.to.end().of else {
            unreachable!("no groups");
        };
        self.sink += 1;
        let next = NodeId::new(self.sink);
        let edit = Edit::new([
            Change::AddNode {
                id: next,
                node: NodeSpec::new(sink::NAME),
                group: None,
            },
            Change::ReplaceEdge {
                id: WAY,
                edge: way(next),
            },
            Change::RemoveNode { id: present },
        ]);
        let ready = self.control.preparer().expect("nothing is withdrawn");
        let edit = ready.prepare(edit).expect("an edit that makes sense");
        let last = self.waiting.last().map_or(0, |(_, sample)| *sample);
        let sample = last.max(self.played + ahead);
        let sent = self
            .control
            .send_edit(edit, Flicks::from_sample(sample, rate()));
        let sent = sent.expect("there is room");
        self.waiting.push((sent.number, sample));
    }

    /// Withdraws the edits from one of those on that are not over.
    fn withdraw(&mut self, (from, _): (EditNumber, u64)) {
        self.control.withdraw_edits(from).expect("there is room");
        self.play(0);
    }

    fn play(&mut self, frames: usize) {
        self.audio.compute(frames, &mut Nobody);
        self.played += frames as u64;
        for condition in self.control.take_conditions() {
            match condition {
                Condition::EditOver { edit } => self.waiting.retain(|(own, _)| *own != edit),
                Condition::EditsWithdrawn { from, applied } => {
                    let has_applied = |own| applied.is_some_and(|applied| own <= applied);
                    self.waiting
                        .retain(|(own, _)| *own < from || has_applied(*own));
                }
                _ => {}
            }
        }
    }

    /// How many places nodes and values have, with those that somebody can still name.
    fn places(&self) -> [usize; 2] {
        let rooms = &self.control.accounts.rooms;
        [rooms.nodes.used(), rooms.values.used()]
    }
}

fn way(sink: NodeId) -> Edge {
    Edge::new((SOURCE, source::OUT), (sink, sink::IN))
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("a valid rate")
}

/// Several edits that wait together, and some behind others that go on waiting.
#[test]
fn what_is_withdrawn_and_sent_again_needs_no_more_places_each_time() {
    for (before, count) in [(0, 1), (0, 2), (0, 5), (1, 1), (2, 3)] {
        let mut playing = Playing::new();
        for _ in 0..before {
            playing.send(48_000);
        }
        let mut places = playing.places();
        for round in 0..200 {
            for _ in 0..count {
                playing.send(48_000);
            }
            playing.withdraw(playing.waiting[before]);
            assert_eq!(playing.waiting.len(), before);
            if round == 0 {
                places = playing.places();
            }
        }
        assert_eq!(playing.places(), places, "{count} behind {before}");
    }
}

#[derive(Debug, Clone)]
enum Step {
    Send(u64),
    Withdraw(Index),
    Play(usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..6000_u64).prop_map(Step::Send),
        1 => any::<Index>().prop_map(Step::Withdraw),
        2 => (0..2000_usize).prop_map(Step::Play),
    ]
}

proptest! {
    /// Each edit brings one node and one gain, and takes as many away, which others can still name. If the last
    /// one of those is withdrawn, these places wait for the next one that is over, and more can join them until
    /// then. In the end there is only what the graph has.
    #[test]
    fn places_are_in_use_only_for_the_edits_that_are_not_over(steps in vec(step(), 300)) {
        let mut playing = Playing::new();
        let (at_first, mut most) = (playing.places(), 0);
        for step in steps {
            match step {
                Step::Send(ahead) if playing.waiting.len() < 8 => playing.send(ahead),
                Step::Withdraw(place) if !playing.waiting.is_empty() => {
                    playing.withdraw(*place.get(&playing.waiting));
                }
                Step::Play(frames) => playing.play(frames),
                Step::Send(_) | Step::Withdraw(_) => {}
            }
            most = most.max(playing.waiting.len());
            let places = playing.places();
            let is_right = places.iter().zip(at_first).all(|(now, first)| *now <= first + 3 * most);
            prop_assert!(is_right, "{places:?}, {most} at once");
        }
        // What an edit could name that was withdrawn is free when the next one is over.
        playing.send(0);
        while !playing.waiting.is_empty() {
            playing.play(1000);
        }
        prop_assert_eq!(playing.places(), at_first);
    }
}

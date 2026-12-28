//! What a node makes of chance is the same however it is called, and follows from the seed.

use tonemill_core::node::{
    AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Key, Values};
use tonemill_core::{Layout, Sample};

use crate::rig::{Rig, Way};

const IN: Key<AudioInput> = Key::new("in");
const OUT: Key<AudioOutput> = Key::new("out");

/// Adds noise to what it hears, another one in each channel.
#[derive(Default)]
struct Hiss;

impl NodeType for Hiss {
    type Settings = ();

    fn name(&self) -> &'static str {
        "hiss"
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new()
            .with_audio_input(IN, "The sound that it hears.", Channels::OfNode)
            .with_audio_output(OUT, "The sound that it gives.", Channels::OfNode))
    }
}

impl<S: Sample> MakeNode<S> for Hiss {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(HissNode(start.place(IN)?, start.place(OUT)?))
    }
}

struct HissNode(Place<AudioInput>, Place<AudioOutput>);

impl<S: Sample> Node<S> for HissNode {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (chance, first) = (stretch.chance(), stretch.sample());
        let input = stretch.input(self.0);
        let mut output = stretch.output(self.1);
        let channels = output.channels_mut().zip(input.channels());
        for ((output, input), channel) in channels.zip(0..) {
            let chance = chance.of(channel);
            for ((output, input), sample) in output.iter_mut().zip(input).zip(first..) {
                *output = *input + S::from_f64(chance.of(sample).share());
            }
        }
    }
}

fn hiss<S: Sample>(way: Way, seed: u64) -> Vec<Vec<S>> {
    let rig = Rig::<S>::new::<Hiss>(192_000, Layout::stereo());
    let silence = vec![vec![S::ZERO; 3_200]; 2];
    rig.way(way).seed(seed).run(&[&silence]).sound
}

#[test]
fn noise_from_chance_is_the_same_however_a_node_is_called() {
    let whole = hiss::<f64>(Way::Whole, 5);
    assert_eq!(whole, hiss(Way::Awake, 5));
    assert_eq!(whole, hiss(Way::CutAndSkipped, 5));
    let shorter = hiss::<f32>(Way::Whole, 5).into_iter();
    let shorter = shorter.map(|channel| channel.into_iter().map(f64::from).collect());
    assert_eq!(whole, shorter.collect::<Vec<Vec<_>>>());

    // Another seed gives another noise, and so does the other channel.
    let other = hiss::<f64>(Way::Whole, 6);
    for (one, other) in [(0, &other[0]), (1, &other[1]), (0, &whole[1])] {
        let same = whole[one]
            .iter()
            .zip(other)
            .filter(|(a, b)| a.to_bits() == b.to_bits());
        assert!(same.count() < 5);
    }
}

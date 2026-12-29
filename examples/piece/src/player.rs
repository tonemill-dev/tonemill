//! Sending the piece to a core.

use tonemill::control::{ControlSide, SendError};
use tonemill::{Flicks, Sample};

use crate::plan::{Content, Message, Moved, Plan};

/// Sends a [`Plan`] to a core, as far ahead as the application likes.
#[derive(Debug, Clone)]
pub struct Player {
    plan: Plan,
    /// How many of its messages the core has.
    sent: usize,
}

impl Player {
    /// A player that has sent nothing yet.
    #[must_use]
    pub const fn new(plan: Plan) -> Self {
        Self { plan, sent: 0 }
    }

    /// What it plays.
    #[must_use]
    pub const fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Sends everything before a time that the core does not have yet.
    ///
    /// # Errors
    ///
    /// If the core refuses something. A full queue is no error: the next call goes on with what is
    /// left, once the core has played some of what waits.
    pub fn send_until<S: Sample>(
        &mut self,
        control: &mut ControlSide<S>,
        time: Flicks,
    ) -> Result<(), SendError> {
        let due = self.plan.during(Flicks::ZERO..time);
        for message in due.get(self.sent..).unwrap_or_default() {
            match send(control, message) {
                Err(SendError::Full) => return Ok(()),
                sent => sent?,
            }
            self.sent += 1;
        }
        Ok(())
    }
}

fn send<S: Sample>(control: &mut ControlSide<S>, message: &Message) -> Result<(), SendError> {
    match &message.content {
        Content::Transport(transport) => control.send_transport(*transport),
        Content::Curve(Moved::Parameter(node, name, place), curve) => {
            control.send_curve_by_name(*node, name, *place, curve)
        }
        Content::Curve(Moved::Gain(edge), curve) => control.send_gain_curve(*edge, curve),
        Content::Note(node, action) => control.send_note(*node, message.time, *action),
    }
}

#[cfg(test)]
mod tests {
    use tonemill::audio::AudioIo;
    use tonemill::control::Core;
    use tonemill::curve::Shape::Linear;
    use tonemill::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
    use tonemill::node::Session;
    use tonemill::nodes::synthesizer::{self, OSCILLATOR_LEVEL};
    use tonemill::nodes::{self, sink};
    use tonemill::unit::{Decibels, Ratio};
    use tonemill::{Audio, Flicks, SampleRate};

    use super::Player;
    use crate::plan::Plan;
    use crate::score::{Score, Writer};

    struct Loudest(f32);

    impl AudioIo<f32> for Loudest {
        fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
            for sample in sound.channels().flatten() {
                if sample.abs() > self.0 {
                    self.0 = sample.abs();
                }
            }
        }
    }

    const SYNTH: NodeId = NodeId::from_name("synth");
    const WAY_OUT: EdgeId = EdgeId::from_name("out");

    /// That a note of the second oscillator, which sounds alone, goes silent in its second bar.
    fn check_that_it_goes_silent(what: &str, moved: impl FnOnce(&mut Writer<'_>)) {
        let out = NodeId::from_name("out");
        let silence = Decibels(f64::NEG_INFINITY);
        let mut graph = Graph::default();
        graph.nodes.extend([
            (
                SYNTH,
                NodeSpec::new(synthesizer::NAME)
                    .with_value(OSCILLATOR_LEVEL.at(0), silence)
                    .with_value(OSCILLATOR_LEVEL.at(1), Decibels(-6.0)),
            ),
            (out, NodeSpec::new(sink::NAME)),
        ]);
        let edge = Edge::new((SYNTH, synthesizer::OUT), (out, sink::IN));
        graph.edges.insert(WAY_OUT, edge);

        let mut score = Score::new(60);
        let mut part = score.part(2, [4, 4], None);
        part.melody(SYNTH, &[(0, 0, 32, 60, 0.8)]);
        moved(&mut part);

        let rate = SampleRate::new(16_000).expect("a rate");
        let core = Core::new(Session::new(rate), nodes::registry());
        let (mut control, mut audio) = core.start(&graph).expect("a graph");
        let mut player = Player::new(Plan::of(&score, rate, Flicks::ZERO));
        let sent = player.send_until(&mut control, Flicks::MAX);
        sent.expect("nothing is refused");
        // Each bar takes four seconds.
        let mut loudest = |seconds: usize| {
            let mut loudest = Loudest(0.0);
            audio.compute(seconds * 16_000, &mut loudest);
            loudest.0
        };
        assert!(loudest(1) > 0.05, "{what}");
        loudest(4);
        assert!(loudest(1) < 1e-4, "{what}");
    }

    #[test]
    fn a_parameter_that_repeats_moves_at_its_own_place() {
        let silence = Decibels(f64::NEG_INFINITY);
        check_that_it_goes_silent("the level", |part| {
            part.movement(SYNTH, OSCILLATOR_LEVEL.at(1), 0, &[(1, 0, silence, Linear)]);
        });
    }

    #[test]
    fn the_gain_of_an_edge_moves() {
        check_that_it_goes_silent("the gain", |part| {
            part.movement_of_gain(WAY_OUT, 0, &[(1, 0, Ratio(0.0), Linear)]);
        });
    }
}

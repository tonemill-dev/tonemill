//! What the control side writes into the log of an application.

mod simple;

use std::fmt::{Debug, Write};
use std::sync::mpsc::{Sender, channel};

use tonemill_core::audio::AudioIo;
use tonemill_core::control::Core;
use tonemill_core::graph::{Graph, NodeId, NodeSpec};
use tonemill_core::node::Session;
use tonemill_core::nodes::source;
use tonemill_core::unit::QuarterNotes;
use tonemill_core::{Audio, Layout, SampleRate};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Sends each line of the log on: its level and all that it says.
struct Lines(Sender<String>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        self.0.send(line.0).expect("the test listens");
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        write!(self.0, " {field}={value:?}").expect("a text takes everything");
    }
}

/// A device without sound for a source.
struct Silent;

impl AudioIo<f32> for Silent {
    fn write(&mut self, _: NodeId, _: usize, _: Audio<'_, f32>) {}
}

/// What the control side writes while something is done.
fn lines_of(act: impl FnOnce()) -> Vec<String> {
    let (lines, log) = channel();
    tracing::subscriber::with_default(Lines(lines), act);
    log.try_iter().collect()
}

fn core() -> Core<f32> {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    Core::new(Session::new(rate, Layout::mono()), simple::registry())
}

#[test]
fn an_application_finds_in_the_log_what_went_wrong_and_where() {
    let lines = lines_of(|| {
        let mut graph = Graph::default();
        graph
            .nodes
            .insert(NodeId::new(1), NodeSpec::new("theremin"));
        core().start(&graph).expect_err("there is no such type");

        graph
            .nodes
            .insert(NodeId::new(1), NodeSpec::new(source::NAME));
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        for _ in 0..3 {
            audio.compute(32, &mut Silent);
        }
        let _ = control.take_conditions();
    });
    let count = |start: &str, part: &str| {
        let fits = |line: &&String| line.starts_with(start) && line.contains(part);
        lines.iter().filter(fits).count()
    };
    let refused = "there is no node type \"theremin\"";
    assert_eq!(count("DEBUG", refused), 1, "{lines:#?}");
    assert_eq!(count("INFO", "nodes=1"), 1, "{lines:#?}");
    // It lasts, but only its beginning is a warning.
    assert_eq!(count("WARN", "0000000000001"), 1, "{lines:#?}");
}

#[test]
fn an_application_finds_in_the_log_what_the_tempo_holds() {
    let lines = lines_of(|| {
        let mut graph = Graph::default();
        let swing = NodeSpec::new("swing").with_value(simple::TIME, QuarterNotes(16.0).into());
        graph.nodes.insert(NodeId::new(5), swing);
        let (mut control, mut audio) = core().start(&graph).expect("a right graph");
        audio.compute(320, &mut Silent);
        let _ = control.take_conditions();
    });
    let warning = |line: &&String| {
        line.starts_with("WARN")
            && line.contains("tempo")
            && line.contains("0000000000005")
            && line.contains("\"time\"")
    };
    assert_eq!(lines.iter().filter(warning).count(), 1, "{lines:#?}");
}

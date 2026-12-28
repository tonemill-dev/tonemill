//! Nothing on the audio side takes or gives back memory, and a graph takes no more than it needs.

mod simple;

use tonemill_core::control::Core;
use tonemill_core::graph::{Edge, EdgeId, Graph, NodeId, NodeSpec};
use tonemill_core::node::Session;
use tonemill_core::{
    Amount, AudioBuffer, Bars, ControlStep, Conversion, Flicks, Layout, Meter, NoteAction,
    NoteBuffer, NoteEvent, NoteId, Pitch, Position, SampleRate, Tempo, Transport, TransportBuffer,
};

/// Runs this and checks that it leaves the memory alone.
fn without_allocations(run: impl FnOnce()) {
    let info = allocation_counter::measure(run);
    // The total leaves out what is only given back.
    assert_eq!((info.count_total, info.count_current), (0, 0));
}

#[test]
fn what_the_audio_side_does_with_its_buffers_takes_no_memory() {
    const STEP: usize = 32;
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let step = ControlStep::for_rate(rate);
    let bars = Bars::from(Meter::new(4, 4).expect("a valid meter"));
    let start = Transport::new(rate, Tempo::from_bpm(120).expect("not 0"), bars);

    let mut transports = TransportBuffer::new(step, start);
    let mut notes = NoteBuffer::new(8);
    let (mono, mut all) = (AudioBuffer::<f32>::new(1, STEP), AudioBuffer::new(6, STEP));
    let conversion = Conversion::new(&Layout::mono(), &Layout::surround_5_1());

    without_allocations(|| {
        for first in [0, 32, 64] {
            transports.next_step(first);
            notes.clear();
            // Many more than there are samples, and than there is room for.
            for i in 0..1000 {
                let sample = first + i / 40;
                let time = Flicks::from_sample(sample, rate) + Flicks::new(i);
                let beat = Position::from_quarter_notes(i32::from(i % 2 == 0));
                transports.change(start.moved_to(time, beat).started(time));

                let (id, velocity) = (NoteId(i), Amount::HALF);
                let pitch = Pitch::new(60.0).expect("in range");
                let action = if i % 2 == 0 {
                    NoteAction::Start {
                        id,
                        pitch,
                        velocity,
                    }
                } else {
                    NoteAction::End { id, velocity }
                };
                notes.push(NoteEvent::new(sample, action));
            }

            conversion.apply(mono.read(0..STEP), &mut all.write(0..STEP));
        }
    });
    assert!(notes.dropped() > 900);
    assert_eq!(transports.read(0..STEP).changes.len(), 26);
}

#[test]
fn a_long_chain_needs_no_more_memory_for_sound_than_a_short_one() {
    let step = ControlStep::new(1024).expect("a power of two");
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let bytes = |length: u64| {
        let mut graph = Graph::default();
        for place in 0..length {
            let id = NodeId::new(place);
            graph.nodes.insert(id, NodeSpec::new("level"));
            if place > 0 {
                let from = (NodeId::new(place - 1), simple::OUT);
                let edge = Edge::new(from, (id, simple::IN));
                graph.edges.insert(EdgeId::new(length + place), edge);
            }
        }
        let session = Session::new(rate, Layout::surround_5_1()).with_step(step);
        let core = Core::<f64>::new(session, simple::registry());
        let mut started = None;
        let used = allocation_counter::measure(|| started = Some(core.start(&graph)));
        started.expect("it ran").expect("a right graph");
        used.bytes_current
    };
    // The sound of one output.
    let buffer = i64::try_from(size_of::<f64>() * 6 * step.samples()).expect("a small number");
    assert!(bytes(3) > buffer);
    assert!(bytes(30) - bytes(3) < 27 * buffer / 4);
}

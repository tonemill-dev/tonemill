//! Nothing on the audio side takes or gives back memory.

use tonemill_core::{
    Amount, AudioBuffer, Bars, Blocks, ControlStep, Conversion, CvBuffer, Flicks, InputDelay,
    Layout, Meter, Note, NoteAction, NoteBuffer, NoteEvent, NoteId, Pitch, Position, SampleRate,
    Tempo, Transport, TransportBuffer, pieces,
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
    let mut delay = InputDelay::<f32>::new(step);
    let mut blocks = Blocks::new(step, 2 * STEP).expect("two steps");
    let (mut mono, mut all) = (AudioBuffer::<f32>::new(1, STEP), AudioBuffer::new(6, STEP));
    let mut cv = CvBuffer::<f32>::new(1, step, 0.0);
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

            blocks.next_part(STEP);
            delay.read(
                &mut &[0.5; 40][..],
                mono.write(0..STEP).channel_mut(0).expect("mono"),
            );
            delay.keep(&[0.5; 100]);
            cv.next_block(1);
            cv.set(0, 1.0);

            let mut output = mono.write(0..STEP);
            let mut note = None;
            for piece in pieces(first, STEP, transports.read(0..STEP), notes.events()) {
                for event in piece.notes {
                    if note
                        .as_mut()
                        .is_some_and(|note: &mut Note| note.hear(event, rate, step).is_some())
                    {
                        note = None;
                    }
                    note = Note::start(event).or(note);
                }
                let end = piece.sample + piece.frames.len() as u64;
                assert!(piece.transport.beats(piece.sample..end).count() <= 1);
                let mut output = output.slice_mut(piece.frames.clone());
                let [output] = output.channel_array_mut().expect("mono");
                cv.line(0).write(piece.frames.start, output);
            }
            conversion.apply(mono.read(0..STEP), &mut all.write(0..STEP));
        }
    });
    assert!(notes.dropped() > 900);
    assert_eq!(transports.read(0..STEP).changes.len(), 26);
}

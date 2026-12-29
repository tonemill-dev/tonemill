# The piece

Three minutes of music that need every part of [Tonemill](https://github.com/tonemill-dev/tonemill), written as data in Rust. This is a library without a device: an application gives it a core, and does with the sound what it likes. It uses `tonemill` and nothing else, as any application would, and is not published. The music shows what Tonemill can do at present, and may change at any time.

| File | What it holds |
|---|---|
| `sounds.rs` | Eight sounds: instruments of Tonemill with values for their parameters |
| `graph.rs` | A strip for each sound, a room, an echo, and what holds the mix together |
| `music.rs` | Harmony, melodies, rhythms, and what moves |
| `score.rs` | How music is written down there: in bars and sixteenths |
| `plan.rs` | From bars to the clock: a list of everything to send, in the order of time |
| `player.rs` | Sending it to a core |

## Playing it

```rust,no_run
use piece::{Plan, Player, graph, sounds};
use tonemill::audio::AudioIo;
use tonemill::control::Core;
use tonemill::graph::NodeId;
use tonemill::node::Session;
use tonemill::nodes;
use tonemill::{Audio, Flicks, SampleRate};

/// Takes the sound, as a device or a file would.
struct Left(Vec<f32>);

impl AudioIo<f32> for Left {
    fn write(&mut self, _: NodeId, _: usize, sound: Audio<'_, f32>) {
        self.0.extend(sound.channel(0).into_iter().flatten());
    }
}

let rate = SampleRate::new(48_000).expect("a valid rate");
let core = Core::new(Session::new(rate), nodes::registry()).with_data(sounds::data());
let (mut control, mut audio) = core.start(&graph::build())?;

let mut player = Player::new(Plan::new(rate, Flicks::ZERO));
let mut left = Left(Vec::new());
// The first second, sent a tenth of a second ahead.
let ahead = Flicks::new(Flicks::PER_SECOND / 10);
while audio.time() < Flicks::from_seconds(1) {
    player.send_until(&mut control, audio.time() + ahead)?;
    audio.compute(480, &mut left);
    for condition in control.take_conditions() {
        println!("{condition:?}");
    }
}
assert!(left.0.iter().any(|sample| *sample != 0.0));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Here both sides of the core are on one thread. With a device, `audio` goes to its thread, and the loop runs with `control` and the time that `control.time()` gives. As that core already runs, the plan has to start some time after its present one, not at zero.

The limiter looks ahead, so all sound comes a little later than the time for which it was sent. `control.latency()` says by how much. Who writes a file leaves out as much at its beginning and computes as much more at its end. Who shows a position asks `control.heard_at` which time of the music is heard, also while an edit changes the latency.

## Adding a ninth instrument

1. In `sounds.rs`, write a function that gives a `NodeSpec`: the name of an instrument, and a value for each parameter that should differ from its default. The module of each instrument in `tonemill::nodes` lists them.
2. In `graph.rs`, give it a constant with an id from its name, and a `Strip` with the same name in `strips`. A test counts the strips.
3. In `music.rs`, let it play: `part.melody` takes notes one by one, `part.hold` holds chords, and `part.figure` repeats a figure over them.

## What needs care here

- Ids follow from names, and chance in an instrument follows from its id. A strip or a node with another name sounds a little different.
- Everything is sent with a time on the clock, so how far ahead makes no difference to the sound.
- Every sound is almost as loud in mono as in stereo. A pad with more spread would not be.
- The bell has a partial that is no harmonic: a minor third above the note, and almost as loud. So its notes are chosen by how that fits the chord, and it stays behind the others.
- Nobody should notice the compressors. The one for the whole mix is slower than the beat and takes less than 2 dB, and the kick moves the bass down only as long as its stroke lasts. When a strip gets louder, look at both again.
- The limiter has something to do at the loudest places alone, where it takes about 2 dB. How loud the piece is follows from the level at which the mix goes into it, in `build` in `graph.rs`. A strip that gets louder makes it work more.

`tests/piece.rs` checks the sound in mono, that the time of sending makes no difference, that the whole piece plays without a condition and does not clip, that the limiter changes nothing but the highest peaks, and that the compressors take little. It also checks that meters and tempos are where the music says. Nothing checks the notes, or how the bell fits the chords: that takes ears.

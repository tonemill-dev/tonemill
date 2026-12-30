# tonemill-core

The core of [Tonemill](https://github.com/tonemill-dev/tonemill), an audio engine. Applications usually depend on the crate `tonemill`, which re-exports everything.

It is at a very early stage. So far it plays graphs of nodes that an application gives it, with audio, CV, notes, a transport with tempo and meter, chance that comes out the same each time, and any layout of channels, which each node takes from what reaches it. The graph can change while it plays: what goes fades out within 10 ms from the exact sample on, and what was silent before begins there with its whole attack. A node may give its sound later than it hears it, as a limiter does that looks ahead. The core then delays all other ways by as much, and what is sent to a node reaches it together with its sound. Sound and CV can lead back into themselves through a loop delay, from one sample on, and such a loop lasts as long as it says with any node in it. There are no nodes yet but these and those through which sound comes in and goes out. The module `control` has an example, and the module `node` says how to write a node.

Time is kept in whole numbers, so that every computer places a beat on the same sample:

```rust
use tonemill_core::{Bars, Beat, Flicks, Meter, SampleRate, Tempo, Transport};

let rate = SampleRate::new(48_000).expect("a valid rate");
let tempo = Tempo::from_bpm(120).expect("a valid tempo");
let waltz = Bars::from(Meter::new(3, 4)?);

// The music starts after a second.
let music = Transport::new(rate, tempo, waltz).started(Flicks::from_seconds(1));

// The third bar begins after six quarter notes, which is three seconds later at this tempo.
let third_bar = waltz.position(Beat { bar: 2, beat: 0 }).expect("in range");
let time = music.time(third_bar).expect("the music runs");
assert_eq!(time.sample(rate), 4 * 48_000);
# Ok::<_, tonemill_core::MeterError>(())
```

Its mathematics gives the same bits on every platform, in `f32` and in `f64`, which that of the standard library does not:

```rust
use tonemill_core::math;

assert_eq!(math::semitones_to_ratio(12.0_f32), 2.0);
assert_eq!(math::db_to_gain(20.0_f64), 10.0);
```

Until version 0.1.0, any release may change anything.

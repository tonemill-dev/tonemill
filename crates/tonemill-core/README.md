# tonemill-core

The core of [Tonemill](https://github.com/tonemill-dev/tonemill), an audio engine. Applications usually depend on the crate `tonemill`, which re-exports everything.

It is at a very early stage. So far it keeps time, in whole numbers, so that every computer places a beat on the same sample:

```rust
use tonemill_core::{Beat, Flicks, Meter, Position, SampleRate, Tempo};

let rate = SampleRate::new(48_000).expect("a valid rate");
let tempo = Tempo::from_bpm(120).expect("a valid tempo");
let waltz = Meter::new(3, 4).expect("a valid meter");

// The third bar starts after six quarter notes, which is three seconds at this tempo.
let third_bar = Position::from_beat(Beat { bar: 2, beat: 0 }, waltz).expect("in range");
let start = third_bar.time(tempo).expect("in range");
assert_eq!(start, Flicks::new(3 * Flicks::PER_SECOND));
assert_eq!(start.sample(rate), 144_000);
```

Until version 0.1.0, any release may change anything.

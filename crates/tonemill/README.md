# tonemill

An audio engine for applications that make or process sound, in native programs and in the browser. [The repository](https://github.com/tonemill-dev/tonemill) says more.

It is at a very early stage. So far it keeps time: moments in exact units, sample positions at any rate, tempo, and bars and beats in any meter.

```rust
use tonemill::{Position, Tempo};

// The first beat at 120 beats per minute ends after half a second.
let tempo = Tempo::from_bpm(120).expect("a valid tempo");
let beat = Position::from_quarter_notes(1);
assert_eq!(beat.time(tempo).map(|time| time.get()), Some(352_800_000));
```

Until version 0.1.0, any release may change anything.

# tonemill

An audio engine for applications that make or process sound, in native programs and in the browser. [The repository](https://github.com/tonemill-dev/tonemill) says more.

It is at a very early stage. So far it has time and signals: a transport that starts, stops and jumps, with tempo that can move and bars in any meter, and what audio, CV and notes consist of.

```rust
use tonemill::{Flicks, Meter, Position, SampleRate, Tempo, Transport};

// At 120 beats per minute, the first beat ends after half a second.
let rate = SampleRate::new(48_000).expect("a valid rate");
let tempo = Tempo::from_bpm(120).expect("a valid tempo");
let music = Transport::new(rate, tempo, Meter::new(4, 4)?).started(Flicks::ZERO);
let half_a_second = Flicks::new(Flicks::PER_SECOND / 2);
assert_eq!(music.time(Position::from_quarter_notes(1)), Some(half_a_second));
# Ok::<_, tonemill::MeterError>(())
```

With the feature `nodes` (`cargo add tonemill --features nodes`), the module `nodes` also has effects and instruments: a synthesizer, struck and plucked instruments, a drum kit, an equalizer, a compressor, a reverb, a delay and more, most of them with presets, which `default-features = false` leaves out.

Until version 0.1.0, any release may change anything.

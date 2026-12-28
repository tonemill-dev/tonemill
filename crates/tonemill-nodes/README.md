# tonemill-nodes

Effects and instruments for [Tonemill](https://github.com/tonemill-dev/tonemill), an audio engine, and the tools they are made of.

It is at a very early stage. So far it has only tools: an oversampler, filters, a line that delays, levels, a curve for saturation, and what instruments are made of: voices, tables for waves, envelopes, noise, partials that decay, and the ends of voices that had to give way. They are ordinary types that know nothing of graphs, so any program that processes sound can use them.

This bends one channel without false tones. The rate is raised 32 times, and only what the curve changes goes through the filters. The rest of the sound is just delayed:

```rust
use tonemill_core::{ControlStep, Line};
use tonemill_nodes::tools::{ChangeOversampler, Factor, Quality, SoftSaturation};

let mut oversampler =
    ChangeOversampler::new(Factor::X32, Quality::Render, SoftSaturation::<f32>::LATE);
let mut saturation = SoftSaturation::default();

// The drive rises from 1 to 4 during this control step, and the level stays.
let step = ControlStep::new(32 * 32).expect("a power of two");
let (drive, level) = (Line::new(1.0, 4.0, step), Line::new(0.5, 0.5, step));

let mut sound = [0.25_f32; 32];
oversampler.process(&mut sound, |place, raised| {
    saturation.change(raised, drive, level, place);
});
assert_eq!(oversampler.latency(), 89);
```

What needs care here:

- Every tool gives the same bits on every platform and however the sound is cut into stretches. `tests/tools` checks both for each of them.
- Tools allocate only when they are made. A test counts it.
- At the end of each control step, `Memory::end_step` clears what is not a number or too quiet to matter, and tells whether a tool is silent.
- Numbers of filters are computed and not copied from somewhere, so that they fit every sample rate.

Until version 0.1.0, any release may change anything.

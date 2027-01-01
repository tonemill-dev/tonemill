# tonemill-nodes

Effects and instruments for [Tonemill](https://github.com/tonemill-dev/tonemill), an audio engine, and the tools they are made of.

It is at a very early stage. So far it has simple nodes (gain, mix, pan, width, multiply, meter, a pure delay, and three that convert, split and combine layouts), nodes for CV that move what a knob would turn (a slow oscillator, an envelope, a follower, a constant, a mix, a conversion between units, and sound into CV and back), seven effects (a saturation, an equalizer, a compressor, a limiter, a reverb, a delay, and resonators through which held notes ring out of any sound), six instruments (a synthesizer, a piano (a grand and two uprights), one that plays bells, mallets and plucked strings, one that plays notes with noise, as breath or as strings in the wind, one that adds up partials for pads, organs and basses, and a drum kit), and three nodes that need no notes: noise for wind, water or air, the surf of a beach, and running water. `registry()` has them all. An application that needs only some of them registers these:

```rust
use tonemill_core::graph::NodeSpec;
use tonemill_core::registry::Registry;
use tonemill_core::unit::Decibels;
use tonemill_nodes::basic::{Gain, gain};

let mut types = Registry::<f32>::new();
types.insert(Gain)?;

// What a graph says of one of them.
let quieter = NodeSpec::new(gain::NAME).with_value(gain::GAIN, Decibels(-6.0));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each instrument and each effect but the resonators has presets, which are good places to start from: `Registry::presets` lists them, each with an id, a name, a category and a sentence. An application copies the values into a node, so saved work keeps its sound when a preset changes. Ids stay, so an id with the name of the node type is what an application keeps in a list of favourites or a link. All the rest may change with any version. To translate names, categories and sentences, an application has a table of its own by type and id, and shows those of the preset where that has no entry.

Presets are there by default, and `default-features = false` leaves them out, with all their texts.

Beside them it has the tools of which nodes are made: an oversampler, filters, a line that delays, levels, a curve for saturation, and what instruments are made of: voices, tables for waves, envelopes, noise and short bursts of it, partials that decay, and the ends of voices that had to give way. They are ordinary types that know nothing of graphs, so any program that processes sound can use them.

This bends one channel without false tones. The rate is raised 32 times, and only what the curve changes goes through the filters. The rest of the sound is just delayed:

```rust
use tonemill_core::profile::Fidelity;
use tonemill_core::{ControlStep, Line};
use tonemill_nodes::tools::{ChangeOversampler, Factor, SoftSaturation};

let mut oversampler =
    ChangeOversampler::new(Factor::X32, Fidelity::Full, SoftSaturation::<f32>::LATE);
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

- The filters between two rates come with linear and with minimum phase. Linear is for every effect: a sound beside it lines up with a latency that is the same for all frequencies. Minimum has no latency and is only for what makes sound. `PhaseResponse` says more.
- A node gives its input back bit for bit at its neutral values, and says so in its documentation. `tests/nodes` checks it, and puts every node through random CV, cut control steps and rest.
- What a node gives is always a number, whatever numbers it hears. Sound that gets too large for its type is held at the largest one.
- What depends on level follows the loudest channel, and all channels get the same gain. So a sound is treated alike on one side and on both. In the compressor and the equalizer, channels for low effects do not count for that, also in a sidechain. The limiter and the meter go by all channels.
- A node, and each of its inputs, outputs, settings and parameters, has one sentence that tells somebody who mixes music what it does, as help in an application. Every number suggests a step for its control. `tests/nodes/names.txt` lists all of this but the sentences.
- The presets of a node are in the module `presets` beside it, and `tests/nodes/presets.txt` lists their ids, which stay. Each one is a clear step away from the others, its sentence is true of what is heard, and sounds of an instrument are about equally loud. Only what differs from the defaults is written down. The file `presets.rs` of each instrument that has presets says at its top how to add a sound.
- An instrument gives exact silence before its first note and after its last one, also while something comes into its other inputs, and rests. A note begins at its own sample, or at the next one where a piano has half the rate, and the first one sounds without any setting. Only the hammers of a piano arrive a little later, by chance. With its parameter `loose timing` at 0 they are exact as well. `tests/nodes/every_instrument.rs` checks this, with notes by chance.
- A node says which layouts it supports, and is made for the one that reaches it. `tests/nodes/every_node.rs` lists what each one takes. A sidechain can have another layout than the sound.
- Every tool gives the same bits on every platform and however the sound is cut into stretches. `tests/tools` checks both for each of them.
- Nodes and tools allocate only when they are made. Tests count it.
- A node without inputs never rests, as nothing could wake it. One with a level computes no sound while that is silence.
- What a node keeps while it is silent follows from its parameters alone, so it makes no difference whether the core leaves out one that rests.
- At the end of each control step, `Memory::end_step` clears what is not a number or too quiet to matter, and tells whether a tool is silent.
- Numbers of filters are computed and not copied from somewhere, so that they fit every sample rate.
- `examples/speed.rs` measures how long each effect and the nodes `noise`, `surf` and `stream` compute, natively and in WASM. Its head says how to use it.

Until version 0.1.0, any release may change anything.

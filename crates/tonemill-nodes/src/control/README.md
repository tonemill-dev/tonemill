# Nodes for CV

What moves the parameters of other nodes: a slow oscillator, an envelope, a follower, a constant, a mix, a conversion between units, and sound into CV and back. Each is in a file of its own, with the names of its inputs, outputs, settings and parameters as typed keys. `slow_oscillator.rs` is the place to begin. [The design](../../../../docs/design/04-parameters-and-cv.md) says how CV acts on a parameter.

What needs care here:

- A node gives one value for each control step, which belongs to the end of the step. The core leads a straight line there. Something that happens at a sample within the step, such as a note, counts from that sample.
- However a step is cut, the value is the same bit for bit. So a state only goes on at the end of a step, or where something happens in it. `tests/nodes/control.rs` checks it.
- What repeats with the bars is computed from the position in the music, so it is right after every jump.
- Chance comes from the core, and follows from the number of a cycle or from a note.
- The core wakes a node that rests for a note, for sound, or when the transport changes, but not when a parameter or CV moves. So only a node whose value stands still whatever its parameters do may rest.
- Where a unit is a setting, `units.rs` knows what usually occurs in each. What gets too large for the sample type is held.
- What instruments use too is in `tools/`: the waves of the slow oscillator, and the shape of the envelope.

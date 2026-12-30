# Nodes that only the core can offer

Sound enters the graph through a source and leaves it through a sink. A loop delay leads sound or CV back into itself. The first two reach out of the graph, and the third gives something in a control step before it has heard what the others make of that. No node of another crate can do this: the audio side runs them itself, in `audio.rs`. Here is what they declare.

Every other node belongs into another crate, also those that come with Tonemill.

A source gives sound one control step late, whatever number of samples a device asks for. The random test in `tests/all/random.rs` guards it, with calls of odd lengths.

A loop delay is two parts for the rest of the core, one that gives and one that stores. What goes into it is stored for the time at which it comes out, in `past/held.rs`. So an edit that changes its length, or the latency in its loop, exchanges only the part that stores. `schedule/loops.rs` finds out for how long each loop delay holds everything, and in what stretches a loop is computed.

# Nodes that only the core can offer

Sound enters the graph through a source and leaves it through a sink. Both reach out of the graph, which no node of another crate can do: the audio side runs them itself, in `audio.rs`. Here is what they declare.

Every other node belongs into another crate, also those that come with Tonemill.

A source gives sound one control step late, whatever number of samples a device asks for. The random test in `tests/random.rs` guards it, with calls of odd lengths.

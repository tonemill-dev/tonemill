# Simple nodes

What every graph needs between its instruments and effects: gain, mix, pan, width, multiply, meter, a pure delay, and what changes layouts: convert, split and combine. Each is in a file of its own, with the names of its inputs, outputs, settings and parameters as typed keys. `gain.rs` is the place to begin.

What needs care here:

- At its neutral values a node gives its input back bit for bit. A sum with zero is not good enough: it turns a negative zero into a positive one. `tests/nodes/basic.rs` checks it.
- A gain moves in a straight line from step to step, as a ratio, also from and to silence. `tests/nodes/every_node.rs` puts all parameters through random CV and jumps.
- Whatever multiplies or adds ends with `common::hold`, so that it gives numbers also for the loudest sound that its type can hold.
- A node says that it rests as soon as it would stay silent without input. For a node without memory that is always.
- Effects belong one folder up, and nodes that only make or change CV into a folder of their own.

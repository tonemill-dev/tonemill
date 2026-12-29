---
name: measure-speed
description: How to compare the speed of two versions so that the result can be trusted. Use before saying that a change is faster, slower or costs nothing, and for every change to an inner loop.
---

## First, the same sound

`cargo test -p tonemill-nodes` has to pass without a digest that moves. Another order of the same arithmetic moves the last bits already. If that has to be, it is a change of sound too: the skill `change-nodes` says what follows.

## What is measured

`crates/tonemill-nodes/examples/speed.rs` plays sound through effects, and its head says how to use it. It sends no notes, so it cannot measure an instrument before somebody extends it.

The change has to run in one of its cases. A node that it lacks, or a setting that takes another way through the code, needs a case first, also in the version before the change. A tool is used by several nodes: search for them all.

## Build both versions in both ways

Have the version before the change in a worktree of its own. In each of the two folders, build the plain release and the one that many applications use, with everything optimized as one unit:

```sh
cargo build --release -p tonemill-nodes --example speed --target-dir target/plain
CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  cargo build --release -p tonemill-nodes --example speed --target-dir target/fat
```

The programs are `target/plain/release/examples/speed` and `target/fat/release/examples/speed`. For the browser, add `--target wasm32-wasip1` to both, and start `target/plain/wasm32-wasip1/release/examples/speed.wasm` and the other one with `wasmtime`.

## Run them in turns

Before, after, before, after, at least five times each, with nothing else running on the machine. Compare the least time of each case.

- Run all cases, without a name after the program. The case `nothing`, and effects that the change does not touch, have to stay the same. By as much as they move, everything else is uncertain.
- A gain has to show in both ways of building. When one gets faster and the other slower, say so, with both.
- Measure a loop over samples, channels or voices in WASM too. Its vectors are shorter there than on many processors.

## Say what was measured

In the pull request: which cases, both ways of building, native or WASM, and the kind of processor. No times in a README or a comment, since they become untrue. A report keeps its own, as `docs/reports/README.md` says.

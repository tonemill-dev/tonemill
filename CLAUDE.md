# Tonemill

A general audio engine in Rust: a graph of nodes for audio, CV and notes, for digital audio workstations, synthesizers and generative music. It runs natively and in a browser.

@docs/domain-language.md

## Where things are decided

- `docs/design/overview.md`: what the engine promises, its principles, and the contracts between its parts. Read it before changing anything.
- `docs/design/NN-*.md`: one design for each part, with smaller choices in its `.decisions.md` file. Code that has to depart from a design changes the design first, with the owner's agreement. A contract between parts changes in the overview.
- The README of a folder: what belongs there, and what needs care.

## What comes first

Sound quality goes before speed, memory and convenience. A node changes the sound only as it is meant to, and gives its input back bit for bit where it has nothing to do. When a cheaper way is worse to hear or to measure, take the better one, and leave the cheaper one to the profile *draft*.

## Rules that are easy to break

- Nothing on the audio side allocates, frees, locks, waits, logs directly or panics.
- The same graph and messages give the same samples at every block size and on every platform. No clock, thread, hash map or source of chance in a node, and no `sin`, `exp`, `powf` or `max` from the standard library: their results differ between platforms. `tonemill_core::math` has them, and `clippy.toml` lists what is forbidden.
- Nothing assumes a sample rate, a block size, a layout or a sample type.
- `unsafe` is forbidden in every crate of this repository.
- Nodes use only what the core offers publicly, so that a node by somebody else can do the same.
- An example depends on `tonemill` and on no other crate of this repository, as an application would.
- Words matter: node, input, output, edge. Not port, not connection. New terms go into `docs/domain-language.md`.
- A README, a comment or a design describes how things are, not how they came about.

## Checks before a pull request

CI runs the same, and the tests on ARM as well. The tests in WASM need `wasmtime`.

```sh
cargo fmt --all -- --check
cmp crates/tonemill-core/clippy.toml crates/tonemill-nodes/clippy.toml
! grep --line-number 'tonemill[-_]' examples/*/Cargo.toml
cmp crates/tonemill-core/clippy.toml crates/tonemill-reports/clippy.toml
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p tonemill-nodes --all-targets --no-default-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --exclude tonemill-reports --locked --target wasm32-wasip1
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo build --workspace --locked --target wasm32-unknown-unknown
cargo package --workspace --exclude piece --exclude preset-browser --exclude tonemill --exclude tonemill-reports --locked
npm --prefix docs/reports run build
npm --prefix examples/preset-browser run build
actionlint
```

When a change of a node moves its numbers, a test of `tonemill-reports` fails. `docs/reports/README.md` says how to renew them. Read the text beside them again: it may no longer be true.

Then let the reviewers in `.claude/agents` read the change, those whose subject it touches:

| Agent | Looks for |
|---|---|
| `real-time` | Allocation, waiting and panics on the audio side |
| `sound` | False tones, fixed rates, results that depend on block or platform, clicks |
| `rust` | Rust that an experienced author would write differently, in designs too |
| `speed` | Work that could be avoided, claims without a measurement |
| `tests` | Tests that prove nothing, test the implementation, or are too many |
| `logging` | Decisions that leave no trace, messages that help nobody |

## Commits and pull requests

Every change goes through a pull request, which becomes one commit with the title as its subject and the description as its body. The title has a conventional prefix (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `chore:`, `ci:`), with a `!` when users have to change their code.

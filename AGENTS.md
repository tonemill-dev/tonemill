# Tonemill

A general audio engine in Rust: a graph of nodes for audio, CV and notes, for digital audio workstations, synthesizers and generative music. It runs natively and in a browser.

Its words have fixed meanings. Read them before you write any: @docs/domain-language.md

## Where things are decided

- `docs/design/overview.md`: what the engine promises, its principles, and the contracts between its parts. Read it before changing anything.
- `docs/design/<number>-<name>.md`: one design for each part, with smaller choices in its `.decisions.md` file. Code that has to depart from a design changes the design first, with the owner's agreement: ask in an issue. A contract between parts changes in the overview. Designs also describe what is still to be built.
- The README of a folder: what belongs there, and what needs care.
- `.agents/skills/<name>/SKILL.md`: steps for one kind of work. Read `change-nodes` before you add, change or repair a node, a parameter or a preset, and `measure-speed` before you say anything about speed.

## What comes first

Sound quality goes before speed, memory and convenience. A node changes the sound only as it is meant to, and gives its input back bit for bit where it has nothing to do. When a cheaper way is worse to hear or to measure, take the better one, and leave the cheaper one to the profile *draft*.

## Rules that are easy to break

Each names what enforces it. The tests are in `crates/tonemill-core/tests` and `crates/tonemill-nodes/tests`. Where it says only care, nothing will tell you.

- Nothing on the audio side allocates, frees, locks, waits, logs directly or panics. *Tests count memory while graphs and nodes compute (`random.rs`, `every_node.rs`, `every_instrument.rs`), the first of them with random input. `clippy.toml` forbids locks. For logging and the rest: the reviewer `real-time`.*
- The same graph and messages give the same samples at every block size and on every platform. No clock, thread, hash map or source of chance in a node, and no `sin`, `exp`, `powf` or `max` from the standard library: their results differ between platforms. `tonemill_core::math` has them. *`clippy.toml` has the whole list. `random.rs`, `every_node.rs` and `every_instrument.rs` compute the same in pieces of other lengths. CI compares digests on ARM, x86 and in WASM (`every_node.rs`, `every_instrument.rs`, `every_tool.rs`, `math.rs`).*
- Nothing assumes a sample rate, a block size, a layout or a sample type. *`random.rs` for the core; `every_node.rs` and `every_instrument.rs` for the nodes in their lists; the reviewer `sound`.*
- `unsafe` is forbidden in every crate of this repository. *The compiler, through `Cargo.toml`.*
- Nodes use only what the core offers publicly, so that a node by somebody else can do the same. *The compiler: they are in another crate.*
- An example depends on `tonemill` and on no other crate of this repository, as an application would. *The `grep` among the checks.*
- Whoever changes an expected value of an existing test says in the pull request why the new one is right. That it matches the output is no reason. *The reviewer `tests` judges the reason. That the pull request has it: only care.*
- Words matter: node, input, output, edge. Not port, not connection. New terms go into `docs/domain-language.md`. *Only care.*
- A README, a comment or a design describes how things are, not how they came about. *Only care.*

## Checks before a pull request

Commit first, or `cargo package` refuses. CI runs the same but for `actionlint`, and the tests on ARM as well, with the version of Rust that `.github/workflows/ci.yml` names. This needs both WASM targets of Rust that appear below, `wasmtime`, Node.js 22.18 or later, and `actionlint`.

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

Then have the change reviewed. The reviewers are the skills `review-<name>`: `rust` for every change, and `real-time`, `sound`, `speed`, `tests` and `logging` when it touches their subject. The description at the top of each says when that is:

```sh
grep '^description' .agents/skills/review-*/SKILL.md
```

Give each to an agent of its own that has not seen your work, with the diff and the reason for the change. In Claude Code these are the agents in `.claude/agents`. If you cannot start others, go through the skills yourself, one after the other. Say in the pull request which ones ran, and what became of their findings.

## Commits and pull requests

Every change goes through a pull request, which becomes one commit with the title as its subject and the description as its body. The title has a conventional prefix (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `chore:`, `ci:`), with a `!` when users have to change their code. *CI checks the prefix. The `!`: only care.*

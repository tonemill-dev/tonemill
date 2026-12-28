# Tonemill

An audio engine in Rust, for applications that make or process sound: synthesizers, generative music, a digital audio workstation. It is meant to run in native programs and, as WebAssembly, in the browser.

It is at a very early stage. So far it plays graphs of nodes for audio, control signals and notes, with a transport whose tempo can move, bars in any meter, changes to the graph while it plays, and paths that stay lined up whatever latency their nodes have. [The overview](docs/design/overview.md) says what it is going to be. Until version 0.1.0, any release may change anything.

| Crate | What it holds |
|---|---|
| [`tonemill`](crates/tonemill) | What applications use. It re-exports the core, and with the feature `nodes` effects and instruments |
| [`tonemill-core`](crates/tonemill-core) | The core, without effects or instruments |
| [`tonemill-nodes`](crates/tonemill-nodes) | Effects and instruments: so far simple nodes, a saturation, an equalizer, a compressor, a limiter, a reverb, a delay and resonators, a synthesizer, a grand piano, an instrument for struck and plucked sounds, a drum kit, and the tools that they are made of |
| [`tonemill-reports`](crates/tonemill-reports) | Measures the nodes for the [reports](docs/reports), pages with graphs of what each does to a sound. It is not published |

[`examples/piece`](examples/piece) is a piece of music for eight instruments, and shows how an application uses all this. [`examples/preset-browser`](examples/preset-browser) is a page that plays the instruments, to go through their presets and change them.

## Build and test

With [Rust](https://rustup.rs) installed:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo build --workspace --locked --target wasm32-unknown-unknown
```

CI runs the same. The last command needs `rustup target add wasm32-unknown-unknown`.

Every change reaches `main` through a pull request, whose title starts with `feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `chore:` or `ci:`.

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

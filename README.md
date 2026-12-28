# Tonemill

An audio engine in Rust, for applications that make or process sound: synthesizers, generative music, a digital audio workstation. It is meant to run in native programs and, as WebAssembly, in the browser.

It is at a very early stage. So far it has time and signals: a transport that starts, stops and jumps, with tempo that can move and bars in any meter, and what audio, CV and notes consist of. A graph of nodes for audio, control signals and notes is [being designed](docs/design/overview.md). Until version 0.1.0, any release may change anything.

| Crate | What it holds |
|---|---|
| [`tonemill`](crates/tonemill) | What applications use. It re-exports the crates below |
| [`tonemill-core`](crates/tonemill-core) | The core, without effects or instruments |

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

# Reports

Pages that show what the nodes do to a sound, measured with the engine. They contain the engine as WebAssembly and compute most graphs while they are read.

## Build and read

This needs Rust with `rustup target add wasm32-wasip1`, and Node.js 22.18 or later.

```sh
npm --prefix docs/reports run build
npm --prefix docs/reports run preview
```

The built pages are in `dist`, for any web server and any folder on it. They do not work when opened as files, because browsers do not let such pages start a worker. `npm --prefix docs/reports run dev` shows changes to the pages at once.

## What is where

| Place | What it holds |
|---|---|
| `<report>/index.html` | The text of a report, with an empty `<figure data-graph="…">` for each graph |
| `<report>/measured.json` | Its graphs with their axes and controls, and the lines of those that take too long to compute in the page. Written by the program |
| `<report>/cost.json` | What was timed, and on which kind of machine. Written by the program |
| `page` | What all reports share: style, fonts, controls and graphs. Nothing in it knows a report |
| `public/licenses` | The licenses of what is built into the pages |
| [`crates/tonemill-reports`](../../crates/tonemill-reports) | The program that measures. The page runs it in a worker, through the few calls of WASI in `page/wasi.ts`. `program.mjs` builds it for that |

## Numbers in the text

A number that was measured stands in `<data value="name">`. A test fails when it differs from what the engine does, except for times. From the root of the repository, this renews the numbers and the stored graphs:

```sh
cargo run --release -p tonemill-reports -- equalizer write
```

Times are renewed by hand, on a machine with nothing else to do. Name only the kind of machine:

```sh
cargo run --release -p tonemill-reports -- equalizer cost "a desktop processor with ARM cores, 2023"
```

Then read the text again. The test compares numbers, and does not notice when a sentence around one stops being true.

## Another report

1. In `crates/tonemill-reports/src`, write a file with a `Report`: its graphs, with axes, controls and the function that measures each, and the numbers for the text. Add it to the list in `main.rs`. `rig.rs` plays sound through a node, `signal.rs` has spectra and test sounds.
2. Write `<report>/index.html`, beginning with a copy of the head and the last script of the equalizer's. Say with each graph why it is there. Show weaknesses as plainly as the rest.
3. Run `write` and `cost`, and add the page to the list in `index.html` and to the tests in `tests.rs`.
4. Check each kind of measurement against a second method, as `tests.rs` does.

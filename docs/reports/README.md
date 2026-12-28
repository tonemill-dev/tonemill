# Reports

Pages that show what the nodes do to a sound, measured with the engine. They contain the engine as WebAssembly, and compute most graphs and all sounds while they are read.

## Build and read

This needs Rust with `rustup target add wasm32-wasip1`, and Node.js 22.18 or later.

```sh
npm --prefix docs/reports run build
npm --prefix docs/reports run preview
```

The built pages are in `dist`, for any web server and any folder on it. They do not work when opened as files, because browsers do not let such pages start a worker. `npm --prefix docs/reports run dev` shows changes to the pages at once.

## What every report has

In this order, so that a reader who stops early has seen what matters most. A test checks the first three sections.

1. **What it is.** Two sentences under the title.
2. **Key figures**, `<section id="key">`. A table of the class `key-figures` with the figures that matter for this node, each with the conditions under which it holds. For an effect these are how far it is from what it promises, its latency, noise and distortion, its cost, and what it changes when it is neutral. Then the one or two graphs that say most, and the weaknesses, each with a link to its measurement.
3. **How it works**, `<section id="path">`. The signal path as a drawing: what the sound passes, what listens and steers, what is worked out once per control step or at another rate, and on what each parameter acts.
4. **Listen**, `<section id="listen">`. Pairs of sounds, with and without the node or in two settings. Say with each pair what to listen for, and measure first that it is there. Include what the node does badly, if it can be heard.
5. **The details**, in the sections that the node needs: curves, phase, reaction, movement, other tones and noise, what stays unchanged, cost.
6. **Method.** How it was measured, and what limits it.

## What is where

| Place | What it holds |
|---|---|
| `<report>/index.html` | The text of a report, with an empty `<figure>` that has only a caption for each graph (`data-graph="…"`), each pair of sounds (`data-comparison="…"`) and the drawing (`data-path`) |
| `<report>/path.json` | The signal path as parts and edges. `Path` in `page/data.ts` says what they mean |
| `<report>/measured.json` | Its graphs and sounds with their controls, and the lines of those that take too long to compute in the page. Written by the program |
| `<report>/cost.json` | What was timed, and on which kind of machine. Written by the program |
| `page` | What all reports share: style, fonts, controls, graphs, the drawing of the path and the player. Nothing in it knows a report |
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

## The drawing

Each part of `path.json` has a place as column and row, once for wide pages and once for phones, and the text is wrapped to fit. A line has at most one corner, so put parts that belong together into the same row or column. `isSlow` puts a part on the shaded ground of what is worked out once per control step. `section` makes its name a link. A part names its parameters as in the code, and a test fails when one is missing.

The drawing is also there as text, made from the same file, for those who cannot see it.

## The sounds

The program plays them with the instruments of the engine, so there are no recordings. `music.rs` has loops of two bars that all are equally loud, and `looped` plays one through a node as if it had always run, so that it has no seam. A comparison returns two sounds of the same length.

The player runs both at once and fades between them within some milliseconds, so the place in the music stays the same, also when a control changes. It lowers the louder one to the loudness of the other, as measured after ITU-R BS.1770, unless the reader switches that off. Nothing plays before a click, and it begins at −18 dB.

No number in a text may depend on how an instrument sounds, because the instruments change.

## Another report

1. In `crates/tonemill-reports/src`, write a file with a `Report`: its graphs, with axes, controls and the function that measures each, its comparisons, and the numbers for the text. Add it to the list in `main.rs`. `rig.rs` plays sound through a node, `signal.rs` has spectra, loudness and test sounds, and `music.rs` has the loops.
2. Write `<report>/path.json`, and `<report>/index.html` in the order above, beginning with a copy of the head and the last script of the equalizer's. Say with each graph why it is there. Show weaknesses as plainly as the rest.
3. Run `write` and `cost`, and add the page to the list in `index.html` and to the tests in `tests.rs`.
4. Check each kind of measurement against a second method, as `tests.rs` does.

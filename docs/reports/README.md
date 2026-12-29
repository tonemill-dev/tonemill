# Reports

Pages that show what the nodes do to a sound, measured with the engine. They contain the engine as WebAssembly, and compute most graphs and all sounds while they are read.

## Build and read

This needs Rust with `rustup target add wasm32-wasip1`, and Node.js 22.18 or later.

```sh
npm --prefix docs/reports run build
npm --prefix docs/reports run preview
```

The built pages are in `dist`, for any web server and any folder on it. They do not work when opened as files, because browsers do not let such pages start a worker. `npm --prefix docs/reports run dev` shows changes to the pages at once.

On `main`, [a workflow](../../.github/workflows/pages.yml) publishes them with GitHub Pages when they or the engine change. It can also be started by hand. It puts the [preset browser](../../examples/preset-browser) into the folder `preset-browser` beside them, to which the first page links. In a build on your computer that link leads nowhere.

## What every report has

In this order, so that a reader who stops early has seen what matters most. A test checks the first three sections, and that the key figures have a table of the class `key-figures`, one or two graphs and one list of words, the only one of the page.

1. **What it is.** Two sentences under the title.
2. **Key figures**, `<section id="key">`. A table of the class `key-figures` with the figures that matter for this node, each with the conditions under which it holds in its row: rate, format, level, times, and what sound it was. Where the worst case is much worse than the usual one, it stands beside it. For an effect these are how far it is from what it promises, its latency, noise and distortion, its cost, and what it changes when it is neutral. Then the one or two graphs that say most, the weaknesses, each with a link to its measurement, and the words that a musician may not know. For a filter, a Bode plot is one of the graphs.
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
| `<report>/cost.json` | What was timed, and on which kind of machine. Written by the program, and empty when the report has no graph of the cost |
| `page` | What all reports share: style, fonts, controls, graphs, the plane of poles and zeros, the drawing of the path, the player and `terms.json` with the words. Nothing in it knows a report |
| `public/licenses` | The licenses of what is built into the pages |
| [`crates/tonemill-reports`](../../crates/tonemill-reports) | The program that measures. The page runs it in a worker, through the few calls of WASI in `page/wasi.ts`. `program.mjs` builds it for that |

## Numbers in the text

A number that was measured stands in `<data value="name">`. A test fails when it differs from what the engine does, except for times. From the root of the repository, this renews the numbers and the stored graphs:

```sh
cargo run --release -p tonemill-reports -- equalizer --write
```

Times are renewed by hand, on a machine with nothing else to do. Name only the kind of machine:

```sh
cargo run --release -p tonemill-reports -- equalizer --cost "a desktop processor with ARM cores, 2023"
```

Such a number stands in the text exactly as the program writes it, with its unit. Every number that the program gives has to be in the text, and the other way round. Before the first run, put `?` in its place.

Then read the text again. The test compares numbers, and does not notice when a sentence around one stops being true.

## Graphs

A report names its graphs in Rust, and the page draws what it finds. The first one in the list has to be computed in the page: a test compares its digits there with those of the program on a computer. `report.rs` has these kinds:

| Kind | For |
|---|---|
| `Graph::live` | What the page computes in up to about a second, with controls |
| `Graph::stored` | A search that takes longer. It has no controls |
| `Graph::bode` | Gain above and phase below, with one axis, one cursor and one set of controls. `measure::bode` makes its lines, the first one the model, if there is one |
| `Graph::cost` | What `--cost` has timed. Its name is `cost` |

- An axis of frequencies is `Axis::frequency()` and begins at 20 Hz. Where something else is right, a comment says why. The page adds a button that shows only what lies from 1 kHz up.
- `.with_step()` after `Graph::bode` draws what becomes of a step below it, moved by the same controls. `measure::step` makes the line of the node and finds where the axis ends: where the rest of the tail would no longer be seen, also when it swings. `measure::times` gives the places for a model beside it. A filter has this graph.
- `.with_plane()` after `Graph::bode` draws poles and zeros beside it. Their points come from `poles::Section`, and one control has to be the sample rate, `RATE` or `rate_from(…)`.
- An axis of time is linear and has the unit `ms` or `s`. The page then lets a reader drag the graph along it, with the mouse or a finger, and its buttons zoom in towards the start of what is shown. On all other graphs, dragging with the mouse selects a part to zoom into. A line of text below each graph says which it is.
- An axis across grows until it shows everything, unless it is `.fixed()`. One in decibels grows up to three times its size.
- In a graph of single tones, along a linear axis in Hz, the cursor reads the highest tone close to it.
- Lines that differ in kind have `Ink::Kind`, of which there are six. Steps of one value have `Ink::Rank`, values on both sides of zero `Ink::Side`, and a model `Ink::Model`.
- Plot the frequency that was played, not the one that was asked for, where a measurement rounds it.

## Measurements

`measure.rs` has what more than one node needs. Look there first, and add what is missing to the module of the report. Move it when a second report needs it.

| To find | Use |
|---|---|
| Gain and phase, or delay | `response`, `delays` |
| What becomes of a step | `step`. For something else that dies away, `end_of_tail` says how long to show it |
| Poles and zeros | `Section::of` with the answer of one filter of up to two poles. It finds them from what the node gives back, so nothing has to be public. Put filters in a row through it one by one |
| What is added to one or more steady tones | `play_tones`, then `added` or `levels`. Give the time after which nothing moves any more, which is long for a narrow filter in the bass |
| Noise of the arithmetic | `roundings`, `thirds` |
| How a gain moves | `gain_over_time`, `gains` |
| What is heard of a leap | `ticks` |
| Whether a neutral node changes anything | `unchanged` |
| Cost | `share` |

`rig.rs` plays sound, or notes, through one node in a graph and only through public parts. It lines the output up with the input when a node has latency, and `latency_found` measures whether it reports the right one. For that it wraps the node (`hidden.rs`) and declares no latency to the graph. `impulse_response(quiet_for)` listens until so many samples in a row are silent. Give more than the longest gap between two echoes.

A measurement needs something to compare it with: a formula, or a second way to measure.

## Words

A musician should be able to read the first sections. The page lists the words that it names, separated by semicolons, from `page/terms.json`:

```html
<ul data-terms="latency; Q; pole and zero"></ul>
```

A test fails when one is missing there. A word that only one node has is better explained where it is used.

## The drawing

Each part of `path.json` has a place as column and row, once for wide pages and once for phones, and the text is wrapped to fit. A line has at most one corner, so put parts that belong together into the same row or column. `grounds` names up to three shaded grounds with what is said about each, such as "worked out once per control step", and `ground` puts a part on one. Each is one rectangle around all of its parts. `section` makes its name a link. A part names its parameters as in the code, and a test fails when one is missing.

The drawing is also there as text, made from the same file, for those who cannot see it.

## The sounds

The program plays them with the instruments of the engine, so there are no recordings. `music.rs` has loops of two bars that all are equally loud, and `looped` plays one through a node as if it had always run, so that it has no seam. Its second argument says how many times the loop is heard before it counts: more often for a long reverb or an echo with much feedback. A comparison returns two sounds of the same length.

The player runs both at once and fades between them within some milliseconds, so the place in the music stays the same, also when a control changes. It lowers the louder one to the loudness of the other, as measured after ITU-R BS.1770, unless the reader switches that off. Nothing plays before a click, and it begins at −18 dB.

No number in a text may depend on how an instrument sounds, because the instruments change.

## Another report

Everything about a report is in two places of its own, so several can be written at the same time. These files are shared, and may conflict in a line or two:

- `main.rs` gets two lines from every report.
- `page/terms.json` gets the words that several reports need.
- `measure.rs` gets what a second report needs.

1. Write the module `crates/tonemill-reports/src/<report>.rs` with `pub(crate) const REPORT`, and what belongs to it in a folder of the same name, its tests as `tests.rs` among it. `<report>` is the name of the node, with `_` between words, for the module and for the folder in `docs/reports`.
2. In `main.rs`, add `mod <report>;` and the name in the list `reports!`, in the order of the alphabet. This also gives the page its tests.
3. Write `docs/reports/<report>/path.json`, and `index.html` in the order above, beginning with the head and the last script of the equalizer's. The first page lists it by its `<h1>` and its description. Say with each graph why it is there. Show weaknesses as plainly as the rest.
4. Run `--write`, and `--cost` if there is a graph of the cost, and read the page in a browser, wide and narrow, light and dark.
5. Check each kind of measurement against a second method, as the tests do. All tests of a report should take no longer than about 20 seconds with `--release`.

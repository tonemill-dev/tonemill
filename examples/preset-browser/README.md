# The preset browser

A page that plays the instruments of [Tonemill](https://github.com/tonemill-dev/tonemill) one at a time. A melody runs, transposed and from any place if one likes, while a listener goes through the presets, changes every value of the sound, and sees its waveform. The engine runs in the page as WebAssembly.

## Build and open

This needs Rust with `rustup target add wasm32-wasip1`, and Node.js 22.18 or later.

```sh
npm --prefix examples/preset-browser run build
npm --prefix examples/preset-browser run preview
```

The built page is in `dist`, for any web server and any folder on it. It does not work when opened as a file, and browsers play its sound only from `localhost` or over HTTPS. `npm --prefix examples/preset-browser run dev` shows changes to the page at once.

On `main`, [a workflow](../../.github/workflows/pages.yml) publishes the page beside the reports when it or the engine changes.

## What is where

| File | What it holds |
|---|---|
| `src/instruments.rs` | The list of instruments |
| `src/melodies.rs` | What they play, as data |
| `src/engine.rs` | A core with one instrument, and what changes while it plays |
| `src/text.rs` | The sound as text |
| `src/main.rs` | The commands with which the page asks for all this |
| `src/state.rs`, `src/json.rs` | What the page is told |
| `page/worker.ts`, `page/speaker.ts`, `page/player.ts` | The way of the sound: computed ahead in a worker, taken on the thread of the device, controlled by the page |
| `page/scope.ts` | Which part of the sound the picture shows, so that a steady note stands still |
| `page/moves.ts` | The indicators below the picture: bend, pressure, timbre and pedal, as the melody moves them |
| `page/place.ts` | The slider for the place in the melody |
| `page/changes.ts` | The order in which changes happen |
| `page/settings.ts` | The panel, built from what the engine says about its parameters |

Fonts, colors, sliders and the few system calls for the program are those of the [reports](../../docs/reports).

## Adding to it

- **A preset** or **a parameter** of an instrument needs nothing here. Both appear by themselves.
- **An instrument** needs an entry in the list in `src/instruments.rs`: its type, what it plays, and headings for its parameters.
- **A melody that suits** a category, a preset, by its id, or the defaults can be named in the same entry. Without one, the page suggests nothing.
- **A melody** needs an entry in `src/melodies.rs`, in the group where it is to be found. Its notes can bend, and change their pressure and timbre, and it can press the sustain pedal. An instrument that has such a pedal needs to name it in its entry. For all others, `src/engine.rs` holds the notes.

## From a text to a preset

The page gives each sound as a text that people can read:

```text
Tonemill settings 1

instrument = synthesizer
preset = round-bass

[settings]
voices = 4

[parameters]
mode = legato
wave 2 = sine
cutoff = 480 hertz
```

It holds every value that differs from the defaults of the instrument, whatever the preset says, so it is the whole sound. To write a preset from it:

- The names are those that the instrument gives its parameters. Searching its module for `"cutoff"` finds the constant.
- Where there are several, they count from 1. `wave 2` is the parameter `wave` with `.at(1)`.
- `[settings]` are settings of the node, and `[parameters]` are its parameters.
- Units are written out. `silence` is a level of minus infinity.
- `preset` says from which preset the sound came, by its id. It changes nothing. A preset of your own needs another id, which then stays, and a name.
- What plays the sound is not part of it: melody, tempo, transposition and volume.

`src/text.rs` says how a text is read that is damaged, or from another version.

## Checks

`npm run check` tests the page without a browser. `npm run browsers` plays all presets of the built page in Chromium, Firefox and WebKit, without a sound from the loudspeaker. It takes some minutes, needs [Playwright](https://playwright.dev) with its browsers, installed globally or in the folder that `PLAYWRIGHT` names, and is not part of CI.

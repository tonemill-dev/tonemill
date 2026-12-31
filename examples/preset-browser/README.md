# The preset browser

A page that plays the instruments of [Tonemill](https://github.com/tonemill-dev/tonemill) one at a time. A melody or a MIDI file of one's own runs, transposed and from any place if one likes, while a listener goes through the presets, changes every value of the sound, and sees its waveform. A node that makes sound without notes sounds from Play to Stop. One effect at a time can follow the instrument, and be compared with the sound without it. The engine runs in the page as WebAssembly.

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
| `src/effects.rs` | The list of effects, and whether the sound goes through one or it is added beside |
| `src/loudness.rs` | How much louder the sound is with an effect |
| `src/melodies.rs` | What they play, as data |
| `src/midi.rs` | What a MIDI file says, checked and within bounds |
| `src/score.rs` | Melodies and files as one list of steps in time |
| `src/engine.rs` | A core with one instrument and one effect, and what changes while it plays |
| `src/text.rs` | The sound as text |
| `src/main.rs` | The commands with which the page asks for all this |
| `src/state.rs`, `src/json.rs` | What the page is told |
| `page/worker.ts`, `page/speaker.ts`, `page/player.ts` | The way of the sound: computed ahead in a worker, taken on the thread of the device, controlled by the page |
| `page/loud.ts` | When the page says that a sound is held down |
| `page/scope.ts` | Which part of the sound the picture shows, so that a steady note stands still. A sound without notes is shown 50 ms at a time |
| `page/moves.ts` | The indicators below the picture: bend, pressure, timbre and pedal, as the melody moves them |
| `page/place.ts` | The slider for the place in the melody |
| `page/midi.ts` | MIDI files: opening, choosing parts, removing |
| `page/store.ts` | Where the browser keeps them |
| `page/changes.ts` | The order in which changes happen |
| `page/compare.ts` | With an effect, without it, and at equal loudness |
| `page/settings.ts` | The panels, built from what the engine says about its parameters |

Fonts, colors, sliders and the few system calls for the program are those of the [reports](../../docs/reports).

## MIDI files

A file comes from the button “Open MIDI files”, or is dropped anywhere on the page. It then stands in the list of melodies until somebody removes it, also after a reload, and every sound that takes notes plays it. While one without notes is chosen, the file waits at its place. It stays in the browser: nothing is sent anywhere, and “Share or keep this sound” gives the sound without the file.

- **Parts** are the notes of one channel in one track. A kit plays those on channel 10, and every other instrument the rest. The button “Parts” chooses others, for kits and for instruments with pitches separately.
- **What counts** are notes with their velocity, tempos, the sustain pedal (one for all parts, as far down as the lowest of them), pitch bend with its range, pressure of a channel or of a key, and timbre (controller 74). Files with one channel for each note (MPE) work as well: bends and timbres of the channel that speaks for all add to those of each note, and of two pressures the harder one counts. Everything else has no effect: volume, expression, modulation, pan, programs, and the velocity with which a key goes up.
- **The pedal** goes where the file has it. Each time it goes up, however briefly, the notes end that only the pedal held. An instrument with a pedal of its own, as the piano, hears each lift, and what its dampers do in that time is its own matter.
- **What played before** is silent when a file or a melody begins, and the pedal is up.
- **The loop** begins with the bar of the first note and ends with the bar of the last one, by the meters of the file. A note that never ends goes on to the end of its track. The slider for the tempo is in percent of the file's own.
- **Voices**: a sound has as many as its preset says. When a file wants more, the quietest note that has ended gives way, otherwise the oldest one, but not the lowest. In a kit it is the quietest one, held or not. No more than 128 notes are held at once.
- **Bounds**: 2 MB, 100,000 notes, 128 parts, 500,000 changes of what moves, 20 million messages, counted once for each part that they reach, 24 hours, and 100 files in the list. A file beyond them is refused with a reason, and so is one of format 2, which has several pieces of music. One that is damaged or cut off plays as far as it can be read.

The engine reads the files, in `src/midi.rs`, and the page keeps them as they are in IndexedDB, behind the music: a file plays as soon as it is read. Only a slow device lets it wait, while the engine gets ready after the page opens, and the page then says so. It holds bytes, and many more of them than the few megabytes of text in the local storage. Where a browser forbids to keep them or has no room, they play until the page is closed, and the page says so. Private windows forget them when they are closed. The page asks the browser to keep them for good. Firefox asks the listener about that, and without a yes they stay as long as there is room. Safari forgets what a page keeps after a week of use without a visit to that page.

## Effects

The instrument goes through one effect, or the effect is added beside it, as behind a send. Which of the two a preset begins with follows from what it is made for: a hall that gives nothing but the room is beside the sound, a compressor has all of it. Both can be changed, and so can the level of the send.

- **With and without** changes over within 10 ms, at the same place in the music. The effect goes on in the meantime, so its tail is there when it comes back.
- **The difference in loudness** is that of the last seconds, weighted as the ear hears it. At equal loudness, the louder of the two is turned down by it, unless 40 dB or more lie between them.
- **An effect with a second input**, which a producer would give another track, listens to the sound itself.
- **Stop** ends the notes, and the effect rings out. A second press silences it.

## Adding to it

- **A preset** or **a parameter** of an instrument or an effect needs nothing here. Both appear by themselves.
- **An instrument** needs an entry in the list in `src/instruments.rs`: its type, what it plays, and headings for its parameters.
- **A node that takes no notes** and sounds by itself, as noise does, is an instrument as well. Its entry names the parameter for its level, which the page fades in and out with Play and Stop, and `NO_NOTES` as its melodies. Melody, place, tempo and transposition sleep while it is chosen.
- **An effect** needs an entry in the list in `src/effects.rs`: its type and headings for its parameters, the level of its send if its presets give nothing but the effect, its second input if it has one, and the setting for its longest time if silence is not its end, as between two echoes.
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
- An effect follows in the same form below the line `[effect]`, and the text then begins with `Tonemill settings 2`. `way` and `send level` belong to the page: with `beside`, the effect goes into a send of that level, and otherwise all of the sound goes through it.
- What plays the sound is not part of it: melody, tempo, transposition, volume, and whether the effect is left out.

`src/text.rs` says how a text is read that is damaged, or from another version.

## Checks

`npm run check` tests the page without a browser. `npm run browsers` plays all presets of the built page in Chromium, Firefox and WebKit, without a sound from the loudspeaker. It takes some minutes, needs [Playwright](https://playwright.dev) with its browsers, installed globally or in the folder that `PLAYWRIGHT` names, and is not part of CI.

# Example

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

Tests show that each part keeps its promises. They do not show whether the parts together make an application that somebody wants to use, whether it is fast enough on a normal computer, or how one writes it. The example does, and is the first thing that people read and hear.

**Goals.** A short piece of music that needs every part. Two small applications around it, one for the browser and one for the command line, that use only what is published. Code that is worth copying.

**Done when**

- The page plays the piece to its end without a gap, in Chromium, Firefox and WebKit, also in a hidden tab.
- The command line plays the piece live, and bounces the mix, each channel strip and the notes.
- Live playback and bounces use the profile *render*, and give the same samples at the same sample rate, every time, in both applications.
- Somebody who knows Rust and not Tonemill can add a ninth instrument by reading the example alone.
- The owner has listened to it.

## Approach

![Parts](diagrams/08-example-parts.svg)
(source: diagrams/08-example-parts.mmd)

**The piece** is three minutes long and written as data in Rust: notes, chords, curves, tempos and meters. It has eight instruments with a channel strip each, a send to a reverb and one to an echo in time with the music, a kick that moves the bass down, a compressor for the whole mix and a limiter. It begins in 4/4, has a part in 3/4 and one in 7/8, slows down once, and speeds up once.

**Example pieces show the present state of things.** This one may change with any version, and nobody should rely on its notes. More can follow, each for some of the features.

**What the piece still lacks.** The levels of strips on the page, and the test that strips and returns add up to the mix, wait for a way to tap a graph. The speed of the early slice was measured with the library alone, natively and in WASM, without the page.

**The page** has a button to play and stop, a position that can be clicked, the level of each strip with mute and solo, and the piece as it goes by. Three things show what a graph can do during playback: exchange the reverb, add a strip with another instrument, and play notes with the keys of the computer. Below is what the core reports: speed, latency and conditions.

**The preset browser** is a page of its own beside the piece, to try the instruments one at a time, with one effect behind them if one likes. An effect can be left out and brought back while the music goes on, and the page says how much louder it makes the sound. A melody runs while a listener goes through the presets, changes every setting, and sees the waveform. It takes presets and settings from what the engine says about its nodes, so they appear there by themselves. A sound can be passed on as a text, from which a developer can write a preset.

**The command line** plays the piece through the speakers or bounces it. With an option it lists node types and their parameters, and prints the graph.

**In the browser** both sides run on one thread. Compiled Rust can share memory between threads there only with an unfinished part of the compiler. So the core runs in a worker, computes ahead and passes sound to the audio thread of the browser. That hides slow moments, also in a hidden tab, and delays what a hand does by the time computed ahead.

**Rate.** Live playback takes the rate of the device, so that nothing outside Tonemill converts the sound. A bounce takes the rate that the user names, 48 kHz otherwise. At the end of the piece they let it ring out and stop.

## Structure

| Folder | Responsibility |
|---|---|
| `examples/piece` | The music, the graph, and sending both to a core. A library without a device, used by the other two |
| `examples/browser` | The page, its worker, and passing sound to the browser |
| `examples/command-line` | Playing live on two threads, bouncing, listing node types |
| `examples/preset-browser` | The page for the instruments and effects, with its engine, its melodies and the text form of a sound. It needs none of the others |

None of them is published on crates.io. They depend on `tonemill` like any other application: CI fails if they use one of the other crates by name.

## Boundaries and contracts

**The piece and its player.** The piece gives the graph for the start, and for any stretch of time everything that has to be sent for it, in the order of time. The same call twice gives the same. The player, the part of `examples/piece` that sends both to a core, can therefore be told how far ahead to send.

**Jumping.** On the page a click on a position withdraws what still waits, ends the notes that sound, and sends a jump of the transport, the values that hold there, and the piece from there on. The graph stays as the listener left it, and tails ring out. A note that began before the position stays silent.

**Ahead.** The page computes 100 ms ahead. In a hidden tab it computes further ahead, because browsers slow such tabs down. What is computed is always played, so every action is heard after the time computed ahead.

**What is published.** The preset browser is on GitHub Pages, in the folder `preset-browser` beside the reports, and each links to the other. It has its style and its controls from them. The page loads nothing from other servers and sends nothing. What somebody pastes into it or opens by a link comes from strangers: it is checked by the engine, bounded in its size, and shown as text only.

**Errors.** What the core refuses is shown as text, with the reason. Losing the audio device stops playback, and the button starts it again.

## Critical procedures

None beyond those of the core.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| A composed piece | Music that is generated | It is the same for everybody, short, and shows what goes wrong by comparison with itself |
| A worker that computes ahead | The core in the audio thread of the browser | Preparing an edit there would stop the sound. The early slice measures both, and a later version can offer the direct way for playing live |
| A jump in the running core | A second core from a snapshot | A workstation moves the playhead and leaves the mixer alone. Every position is reached equally fast |
| *Render* everywhere | *Draft* while playing | Sound comes first. A computer that is too slow says so by a condition, and does not sound worse in secret |
| Live playback on the command line too | Bouncing only | It is the only place where the two sides run on two threads with a real device |
| A page without a framework | React or another | Three hundred lines that everybody can read |
| No mixer beyond levels, mute and solo | A mixing console | It would be an application of its own |

Smaller choices: [decisions file](08-example.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `piece` | Any cut of time gives the same messages; the graph is accepted; meters and tempos are where the piece says | 90% |
| `command-line` | Options and errors; listing | 80% |
| `browser` | Computing ahead, and jumping, without a browser | 80% |

**Integration tests**

| Scenario | Proves |
|---|---|
| The command line bounces the piece twice, at two block sizes, and the files are equal | One result |
| The strips and the returns of reverb and echo add up to the mix before the compressor | Taps and routing |
| The page plays the piece in three browsers in CI, no sound is missing at the output, and the samples that it passes on are compared with a bounce by the command line | The page, no gaps, the same samples |
| All live actions of the page, one after the other, at random moments | Edits in an application |
| Speed of the piece at 48 kHz, on the command line and in Chromium, compared with the version before | Speed |

Sound output is replaced by a sink that takes sound at the pace of a device and counts what is missing, because computers in CI have no speakers. Everything else runs for real.

**Manual.** The owner listens to the piece on the page and in a bounce, plays with the keys, exchanges the reverb while it sounds, and lets the page play in a hidden tab.

## Build order

1. The player, and a first version of the piece with two instruments, on the page: this is the early slice, step 3 of the overview.
2. The whole piece and the command line, once effects, instruments and files are there.
3. The live actions and the jump on the page.
4. Version 0.1.0.

## Out of scope

- Editing the piece in the page.
- Publishing the page of the piece. It is built from the repository.
- MIDI keyboards.
- Phones: the page may work there, and nobody tests it.

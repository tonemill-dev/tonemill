# Example

- **Status:** Draft
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

Tests show that each part keeps its promises. They do not show whether the parts together make an application that somebody wants to use, whether it is fast enough on a normal computer, or how one writes it. The example does, and is the first thing that people read and hear.

**Goals.** A short piece of music that needs every part. Two small applications around it, one for the browser and one for the command line, that use only what is published. Code that is worth copying.

**Done when**

- The page plays the piece without a gap for ten minutes, in Chromium, Firefox and WebKit, also in a hidden tab.
- The command line plays the piece live, and bounces the mix, each channel strip and the notes.
- Both give the same music, and each gives the same samples every time.
- Somebody who knows Rust and not Tonemill can add a ninth instrument by reading the example alone.
- The owner has listened to it.

## Approach

![Parts](diagrams/08-example-parts.svg)
(source: diagrams/08-example-parts.mmd)

**The piece** is three minutes long and written as data in Rust: notes, chords, curves, tempos and meters. It has eight instruments with a channel strip each, a send to a reverb and one to an echo in time with the music, a kick that moves the bass down, a compressor for the whole mix and a limiter. It begins in 4/4, has a part in 3/4 and one in 7/8, slows down once, and speeds up once.

**The page** has a button to play and stop, a position that can be clicked, the level of each strip with mute and solo, and the piece as it goes by. Three things show what a graph can do during playback: exchange the reverb, add a strip with another instrument, and play notes with the keys of the computer. Below is what the core reports: speed, latency and conditions.

**The command line** plays the piece through the speakers or bounces it. With an option it lists node types and their parameters, and prints the graph.

**In the browser** both sides run on one thread. Compiled Rust can share memory between threads there only with an unfinished part of the compiler. So the core runs in a worker, computes ahead and passes sound to the audio thread of the browser. That hides slow moments, also in a hidden tab, and delays what a hand does by the time computed ahead.

## Structure

| Folder | Responsibility |
|---|---|
| `examples/piece` | The music, the graph, and sending both to a core. A library without a device, used by the other two |
| `examples/browser` | The page, its worker, and passing sound to the browser |
| `examples/command-line` | Playing live on two threads, bouncing, listing node types |

None of them is published on crates.io. They depend on `tonemill` like any other application: CI fails if they use one of the other crates by name.

## Boundaries and contracts

**The piece and its player.** The piece gives the graph for the start, and for any stretch of time everything that has to be sent for it, in the order of time. The same call twice gives the same. So the player decides how far ahead it sends, and a jump sends again from another place.

**Jumping.** On the page a click on a position starts a second core from the nearest snapshot before it, computes up to the position, and fades over. The page keeps a snapshot for every ten seconds of the piece.

**Ahead.** The page computes 100 ms ahead while somebody plays with the keys, and one second otherwise. In a hidden tab it computes further ahead, because browsers slow such tabs down.

**Errors.** What the core refuses is shown as text, with the reason. Losing the audio device stops playback, and the button starts it again.

## Critical procedures

None beyond those of the core.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| A composed piece | Music that is generated | It is the same for everybody, short, and shows what goes wrong by comparison with itself |
| A worker that computes ahead | The core in the audio thread of the browser | Preparing an edit there would stop the sound. The early slice measures both, and a later version can offer the direct way for playing live |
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
| The strips add up to the mix before the compressor | Taps and routing |
| The page plays in three browsers in CI, and the samples that it passes on are compared with a bounce in WASM | The page, no gaps |
| All live actions of the page, one after the other, at random moments | Edits in an application |
| Speed of the piece at 48 kHz, on the command line and in Chromium, compared with the version before | Speed |

Sound output is replaced by a sink that counts, because computers in CI have no speakers. Everything else runs for real.

**Manual.** The owner listens to the piece on the page and in a bounce, plays with the keys, and exchanges the reverb while it sounds.

## Build order

1. The player, and a first version of the piece with two instruments, on the page: this is the early slice, step 3 of the overview.
2. The whole piece and the command line, once effects, instruments and files are there.
3. The live actions and the jump on the page.
4. Version 0.1.0.

## Out of scope

- Editing the piece in the page.
- MIDI keyboards.
- Phones: the page may work there, and nobody tests it.

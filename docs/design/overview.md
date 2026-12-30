# Tonemill: overview

- **Status:** Approved
- **Date:** 2026-12-27

## Problem

An application that makes or mixes sound needs the same things underneath: a clock with tempo and meter, instruments, effects, routing, automation, and changes to all of them while sound plays. Libraries offer parts of it, but none that was compared for this design continues exactly from a saved state (see Decisions).

**Goals.** An audio engine in which everything is a node in a graph, complete enough to build a digital audio workstation on. Sound quality comes first: what is not meant to colour the sound passes it on unchanged. The engine suits generative music and synthesizers just as well, and is shaped for no single application.

**Done when**

- An example that needs all of it plays without gaps in a browser, on one thread, and renders to files on the command line: eight instruments, sends, sidechains, reverb, echo and a limiter, with changes of tempo and meter.
- Processor and memory alone limit the number of nodes, edges, sinks and channels.
- Every built-in node passes the conformance tests at every rate, layout and block size, in `f32` and in `f64`.
- The graph can be edited during playback without a click or a gap.
- The owner has listened to every effect and instrument, and to the example.

## Approach

![Components](diagrams/overview-components.svg)
(source: diagrams/overview-components.mmd)

**Graph.** Nodes have inputs and outputs for audio, CV or notes. Edges lead from an output to an input of the same kind, and each has a gain, which scales sound, a control value or the velocity of notes. An output can feed any number of edges, so a destination and a send are the same thing. An input takes one edge. A node type may have an input that repeats as often as needed, as a mix has.

**Audio and CV.** Audio has a value for every sample, CV one for every control step. Between the steps, CV moves in a straight line from the last value to the present one, so a live change is late by one step at most. Fast modulation uses audio inputs. Changing one kind into the other takes a node.

**Notes.** Instruments turn notes into sound. Other nodes take notes and give notes: they transpose, or repeat them as an echo does.

**Two sides.** The control side checks, allocates, logs and frees. The audio side only computes. The application calls each of them, on the threads it likes: the core starts none.

Two instruments with channel strips, a shared reverb and a compressor that holds the mix together:

![Example](diagrams/overview-example.svg)
(source: diagrams/overview-example.mmd)

## Structure

One Cargo workspace. Its crates are in `crates` and are published on crates.io.

| Crate or folder | Responsibility |
|---|---|
| `tonemill` | What applications depend on. It re-exports the core, and the nodes and files as features |
| `tonemill-core` | Time, signals, graph, parameters, state. No effects, no instruments, no file formats |
| `tonemill-nodes` | Built-in effects and instruments, and the tools they are made of, such as filters and the oversampler |
| `tonemill-files` | Audio and MIDI files, written from what is bounced |
| `tonemill-conformance` | The tests for built-in nodes and those of others |
| Folder `examples` | The example application, for the browser and the command line |
| Folder `docs` | Designs and glossary |
| Folder `.agents/skills` | Reviewers with one narrow subject each, and steps for other work |

`tonemill-core` depends on none of the other crates.

Each of these gets a design of its own, in this order.

| # | Sub-design | Charter | Status |
|---|---|---|---|
| 1 | Practices | Agents, lints, conformance tests, READMEs, logging | Approved |
| 2 | Time and signals | Clock, tempo, meter; sample types, rates, layouts, blocks, control steps | Approved |
| 3 | Graph | Node contract, edges, groups, schedule, latency, loops, edits, conditions | Approved |
| 4 | Parameters and CV | Units, descriptions, curves, how CV acts on a parameter | Approved |
| 5 | State and files | Snapshots, bouncing, audio and MIDI files | Approved |
| 6 | Effects | Delay, reverb, equalizer, dynamics, saturation, mix; the oversampler | Approved |
| 7 | Instruments | Notes, chords, voices, harmonics up to Nyquist | Approved |
| 8 | Example | What it plays, its page and its command line, speed | Approved |

## Principles

The README of each folder says what they mean there and names the check behind each one. Where two of them pull in different directions, the upper one wins.

| Principle | Meaning | Enforced by |
|---|---|---|
| Sound first | Quality goes before speed, memory and convenience. Whatever a node adds or takes away is meant and documented. Where it has nothing to do, it gives its input back bit for bit | Neutral nodes compared with their input; tests for false tones and response; agent; listening |
| One result | The same build, graph, settings and input give the same samples, whatever the block size and the number of threads | Nodes get no clock, thread or random source; conformance tests |
| Real time | The audio side never allocates, frees, waits or logs, and no message can make it panic | Allocation tests; random input; agent |
| Every rate | A node computes for the rate of the session. None has a fixed inner rate | Conformance tests from 8 to 192 kHz |
| Nyquist | Nodes that can produce sound up to Nyquist do, except for a narrow margin. What folds back stays below a stated level that cannot be heard. Whatever creates new frequencies uses the shared oversampler, or passes the same test without it | Conformance test for false tones; agent |
| Typed | Parameters and CV have a unit, such as hertz, decibels or seconds | Compiler; refused edges |
| Open | A built-in node can do nothing that another author's cannot | `tonemill-nodes` is a crate of its own |
| Idiomatic Rust | In designs as well as in code. The core has no `unsafe` code of its own | Compiler; Clippy; agent |
| Fast | Data is laid out for vectors, and nodes share nothing that changes, so that they can run side by side. Speed is measured | Speed comparison; agent |
| Tests with intent | High coverage, by tests of what is meant and not of how it is done. A branch without a testable intent is removed | Coverage; agent |
| Inspectable | What the control side decides and what the audio side reports is logged. Messages that do not help are removed | Agent |

## Boundaries and contracts

### Application and core

**Start.** The application gives the node types that graphs may name, the sample rate, the control step, a quality profile and whether nodes must be exact. Changing one means starting again. The sample type, `f32` or `f64`, is a type parameter. The control step is a power of two in samples, and a block a whole number of control steps.

**Graph and edits** are plain data. Nodes, edges and groups have ids, which are never sequential and unique among what is in the graph, and can carry a text in Markdown, which the core keeps and does not interpret. Edits that belong together are accepted or refused together, and count as accepted once they are sent. A refusal gives its reasons and leaves playback alone. Refused are unknown types, sound with more channels than a node takes, ids that are in use, changes to what is not there, edges without an end, edges between different kinds or units, second edges into an input, loops without a loop delay, nodes that need whole control steps, as those for CV do, in a loop without a loop delay of that length, graphs that need more memory to line up their paths than the session allows, edits timed before one that was already sent and, on request, nodes that are not exact. An input without an edge hears nothing.

**Time.** Notes, values, curves, changes of the transport and edits have a time and go through one queue. At the same time, they apply in the order in which they were sent, except that a note also reaches a node that an edit brings at the same moment, even if the note was sent first. Notes and edits are exact to the sample. What comes too late applies at the next block, and the application learns the actual time. What is addressed to a node that is not there is dropped and reported.

**Time behind latency.** A node that hears its input later, because of the latency before it, gets its messages and its place in the music later by the same amount. So a curve drawn for a beat meets the sound of that beat, wherever the node stands. What an edit changes there is heard later as well.

**Withdrawing.** The application can take back notes, values, curves and changes of the transport from a time on, for everything or for one node, parameter or gain. It can also take back an edit that still waits, together with all edits sent after it, which build on it. The core answers which of them had already applied. After that, an edit with an earlier time can be sent.

**Clearing.** On request a node, or the whole graph, fades out within milliseconds and starts again from silence, as when somebody presses stop twice.

**Curves.** A parameter or the gain of an edge changes at once or along a curve: hold, linear, exponential, S-shaped or Bézier segments, sent once. Curves follow the control steps.

**Meter.** The numerator and the denominator are free, and every change of the transport says where the bars are. A tempo counts quarter notes in every meter, and has no limit that music could reach.

**Input.** There can be any number of sources, nodes through which the application feeds sound into the graph: a microphone, or a recording that it reads from a disk. The application hands over the samples together with each call for output.

**Data** that nodes only read, such as a recorded sound, the room of a reverb or a list of partials, is handed over once under an id. The graph names the id, and nodes share the data without copying it.

**Output.** There can be any number of sinks. A live sink fades in when it starts and out when it stops, so that it never clicks. Only a core that continues from a snapshot goes on at once. Every output of every node can also be read or bounced: audio in its own layout, CV as mono, notes as MIDI. A bounce does not fade in, so that a first attack stays whole. The application decides where the end of a bounce is quiet enough to stop. Sound comes later by a latency that the core reports and that an edit can change.

**Quality profiles** group what trades fidelity for speed: oversampling, the shortest loop delay, the level below which a node may rest, and whether nodes take their better or their faster way. *Render* is the reference and *draft* is faster. Applications can define others.

**Conditions** are data: loops that cost speed or that a profile changed, high latency, blocks that took too long, notes and values that found no node, nodes that started again from silence, values that are not numbers. They never stop playback. The core also logs through `tracing`.

### Core and node

**Declared by the type, for given settings:** a permanent name, the inputs and outputs, the parameters with their units, the latency, whether its state is *exact* or *settings only*, and what the conformance tests need to know, such as test tones and the values at which it is neutral. A type can also list presets: ready values with an id and a name, as places to start from.

**Given for each stretch,** which is a control step or a part of one: its inputs, its parameters, the place in time and bars, the rate, the quality profile, and chance that follows from the seed and its id. A node knows nothing else.

**CV on a parameter** either replaces its value, in the same unit, or moves around it. A signal without a unit, such as that of a slow oscillator, moves it by a depth, which is the gain of its edge.

**Layouts.** A node lists the layouts that it can work in, and takes the one that reaches its inputs. An edge can bring sound into a larger layout, such as mono into stereo. Into a smaller one leads only a node made for that, so that no channel gets lost by accident.

**Times and rates** are given in seconds and hertz, or in quarter notes. The core turns quarter notes into seconds at the tempo of the moment.

**Notes** carry an id, a pitch finer than semitones, a velocity and an end. While a note sounds, its pitch, pressure and timbre can change. The same edge carries the present chord and the next one.

**Rest.** A node says when it is silent and will stay so without input. The core then skips it. In render quality, silent means zero.

**Faults.** An output that is not a number is replaced by silence and reported, so that it cannot spread.

### Exact state

A snapshot holds the whole state of the core, with everything that was sent and still waits. The same build continues from it with the same samples. Damaged ones are refused. One that somebody forged can make a core panic, so an application takes none from strangers. It can be taken during playback: the audio side copies its state between two blocks into memory that the control side prepared. Taking and restoring snapshots is a Cargo feature, which applications can leave out. Node types are written the same way with and without it. A node of the type *settings only* starts from silence, and a condition says so. An application that seeks by going back to a snapshot asks for exact nodes only.

## Critical procedures

**Editing during playback** (protects playback without gaps, and one result).

![Edit](diagrams/overview-edit.svg)
(source: diagrams/overview-edit.mmd)

Preparing an edit and sending it are two calls, so that preparation can run on another thread and holds up no notes. Sending checks again whether the edit still fits, and refuses it if not. As edits apply in the order of sending, one that was sent always finds the graph it was made for.

**Order within a block** (protects latency and one result). A loop delay counts as two parts: it gives what it stored earlier, and takes in what comes back. So the graph can be sorted. Where paths meet, the earlier one is delayed to match the later one. Sums add in the order of the inputs. A loop runs in stretches no longer than its longest loop delay, so its sound depends neither on the block nor on the control step. Latency inside a loop is taken off its loop delays, so a repeat comes when they say, unless they are shorter than that latency.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| A general graph | Fixed channels, sends and master | Other applications need other shapes, and routing, sends and sidechains become one concept |
| One edge per input, and inputs that repeat | Inputs that add up all their edges; mixes of a fixed size | What is summed stays visible, and a channel can be added to a running mix |
| The gain of an edge takes values and curves, and no CV | Only edits, or CV as well | A send is an edge. For CV there are gain nodes |
| One queue for everything that is sent | Notes past the edits | A note cannot overtake the edit that it needs |
| Messages follow the latency of their node | Messages at clock time everywhere | Automation would come early behind every node with latency, and no application could make up for it |
| Edits in the order of their times, and withdrawing | Edits in any order | Waiting edits would have to be prepared again, and an accepted one could turn out not to fit |
| CV in control steps | CV for every sample | Slow control stays cheap, and fast modulation has audio inputs |
| Control steps and loop delays in samples | A control rate that follows the block, loops that are late by a block | The block size would change the sound |
| Instruments as single nodes | A graph for each note | Attacks are exact to the sample, and voices are computed together. A group copied for each note can be added |
| Nodes may be *settings only* | Only exact ones | Some nodes can never save what still sounds. Applications can insist |
| Floating point only | Whole-number samples for small processors | Every node would need a second algorithm. The graph only stores, adds and scales samples, so such nodes can be added |
| `tracing` for logs, `rtrb` for the queue between the sides | Our own | Applications know the first. The second saves `unsafe` code |
| A Rust API with plain data | Protocol buffers as the API or beside it | The compiler finds mistakes, and there are no project files yet |
| An early slice in the browser | Measuring once all is built | It shows whether the graph is fast enough while it is cheap to change |
| Own core | Firewheel, FunDSP, Tracktion | None continues exactly from a snapshot |

Smaller choices: [decisions file](overview.decisions.md).

## Test plan

Unit tests belong to the sub-designs. Nothing is faked in these scenarios.

| Scenario | Proves |
|---|---|
| Random valid graphs at several block sizes, with loops and all layouts | One result, order within a block |
| A sound cancels its delayed copy on every kind of path; a mute on a beat hits that beat behind nodes with latency | Latency |
| A graph of neutral nodes, one of each type, gives its input back bit for bit | Sound first |
| Random edits during playback with notes that need them, also refused, late and withdrawn ones | No click, no gap, no allocation, state and order kept |
| A snapshot at a random moment, also during a fade, then the same samples | Exact state |
| Every registered node goes through the conformance tests, and its outputs are bounced | Node contract, principles, bouncing |
| A test node that breaks each rule in turn is caught, and each agent finds planted faults | The checks themselves |
| 1,000 resting channel strips slow a playing graph by less than 10% | Rest, no limit |
| The example at 48 kHz in a browser and on the command line | All parts together, enough speed |

**Manual.** The owner listens after steps 4, 5 and 7.

## Build order

0. The agents and the checks.
1. Signals, graph, state and a few simple nodes in `tonemill-core`, beside the time that is there, and `tonemill-conformance`.
2. Parameters, CV and curves.
3. An early slice: two instruments, a reverb and a glue, in the browser. It may take at most 10% longer than its nodes called one after the other, one control step at a time. Otherwise the graph is changed first.
4. The oversampler and the effects.
5. The instruments.
6. Bouncing and `tonemill-files`.
7. The example, and version 0.1.0.

## Out of scope

- Clips, recording, project files and undo, which belong to applications.
- Hosting plugins. The node contract leaves room for it.
- Leaving single paths out of the compensation, for playing live through a mix with high latency. An edge can get such a mark later.
- Several threads, and a graph for each note. Both can be added.
- Controls to look at, such as mixers and knobs.

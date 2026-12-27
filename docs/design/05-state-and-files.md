# State and files

- **Status:** Draft
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

An application wants to go back to a moment and play on from there, write a mix to a file, write each part of it to its own file, and show what happens inside while it plays. All of that reads what the audio side holds, which must never wait for anybody.

**Goals.** One way to keep the state, one way to listen to outputs, and both work live and faster than real time. Files that other programs read without surprises.

**Done when**

- A snapshot taken during playback, at any moment, continues with the same samples in a second core of the same build.
- Taking it stops the sound for no block, up to 8 MB of state at blocks of 128 samples at 48 kHz. A larger one never comes as a surprise.
- The parts of a mix, bounced one by one, add up to the mix where nothing after them changes their sound.
- An audio editor and a digital audio workstation open the files, and everything starts at the right place.

## Approach

![State and outputs](diagrams/05-state-and-files-flow.svg)
(source: diagrams/05-state-and-files-flow.mmd)

**A snapshot is a value** that belongs to the application: bytes and a small head. The control side prepares memory and sends it through the queue. Between two blocks the audio side has every node write its state into it, adds what it holds itself, and gives it back. To continue, the application starts a core from the snapshot instead of from a graph.

**Taps.** An application names outputs that it wants to read, of any nodes and of any kind. The audio side copies each block of them into memory that the control side prepared and later collects. A mixer that shows levels taps nodes that measure them, and moves only one value per control step.

**A bounce is an ordinary run** without a device. The application starts a core with the profile *render*, taps what it wants to keep, and calls both sides in turn as fast as it can. So a bounce can start from a graph or from a snapshot, on any thread, several side by side, and also in a browser.

**Files** are written from taps by `tonemill-files`, as the blocks come. It knows nothing of graphs.

## Structure

| File | Responsibility |
|---|---|
| `crates/tonemill-core/src/snapshot.rs` | Taking, keeping and starting from snapshots; behind the feature `snapshots` |
| `crates/tonemill-core/src/tap.rs` | Copies of outputs for the application |
| `crates/tonemill-core/src/bounce.rs` | Runs without a device, from a start to an end, in time with the sound |
| `crates/tonemill-files/src/wav.rs` | Audio files |
| `crates/tonemill-files/src/midi.rs` | MIDI files, from notes and changes of the transport |

## Boundaries and contracts

### Snapshots

**What is in it:** the graph, the state of every node, base values and curves in progress, the clock and the transport, what is being compensated or faded, what waits in the queue, and the seed. Not in it: texts of the application other than those in the graph, taps, data that nodes only read, which the application hands over again, and the state of nodes of the type *settings only*.

**What a node owes.** Its state is a type of its own that can be written and read with `serde`. Everything that affects later sound is in it. What follows from settings and rate, such as tables, is not, and is computed again.

**Which cores accept it.** The same build with the same start: sample type, rate, layout, control step, profile and node types. Any other is refused, with the reason. The block size may differ. A snapshot is not a file format: a program that has to open old work keeps its graph and starts from that.

**During playback** it takes about 0.2 ms for 8 MB on a fast computer. Long echoes make it large: ten seconds in stereo hold 4 MB at 48 kHz, and 31 MB in `f64` at 192 kHz. So the core says how large a snapshot would be before one is taken, and the application gives a limit for playback, above which none is. It can always take one while no device waits. If the prepared memory turns out too small, nothing is taken, playback goes on, and the control side prepares more and tries again.

**Untrusted bytes** cannot make the core do anything but refuse or play. They may come from storage that something else wrote to.

### Taps

- A tap gives blocks in order, each with the clock time of its first sample.
- When the application does not collect them in time, blocks are lost, and the next one says how many. In a bounce none can be lost, because the audio side then waits for its turn.
- A tap on audio gives the layout of the output, one on CV a value for each control step, one on notes its events.
- Adding or removing a tap does not change the sound, and can be done during playback.

### Bounces

- **Beginning.** A bounce begins at a clock time. The first sample of the result belongs to that time: the latency up to the tapped output is already taken off. So files from different outputs lie exactly over each other.
- **End.** The application gives an end, or a length after which the sound may ring out until it stays below a level, and a longest time for that. The end fades out if it was not silent.
- **From the middle.** A bounce that does not begin at the start of the music needs a snapshot of the same profile or has to compute from the start. The application decides.
- **Sound from outside.** What sources need is given for each block, as during playback.
- **Progress.** It returns after each block, so the application can show progress, and stop.

### Files

| What | Written as |
|---|---|
| Audio | WAV with 16 or 24 bits or 32-bit floats, any rate and layout. Files above 4 GB use RF64 |
| CV | WAV with 32-bit floats, mono, at the rate of the session, so that it lies over the audio |
| Notes | MIDI file with the tempos and meters of the transport |

**Loudness.** Nothing is changed. In a file with whole numbers, samples beyond full scale are cut off, and the writer says how many there were and how far the highest went.

**Rounding.** Files with 16 bits get dither, noise of the size of the last bit that keeps rounding from distorting quiet sounds. It is the same each time, and can be left out. 24 bits need none, as their rounding lies at -144 dB.

**Fine pitches.** MIDI has whole semitones and bends for a channel. Notes with fractions or changes are spread over channels as MPE prescribes, up to 15 at once. When more sound at the same time, further ones share a channel with the note whose bend is nearest, and the writer counts them. Chords are not written.

**Failure.** Writing goes to anything that can be written to and moved in, and its errors come back unchanged. A file that was not finished is recognizable as such, because its head is written last.

## Critical procedures

**Taking a snapshot** (protects exact state).

1. The control side sends prepared memory through the queue. Everything sent before it is in the queue of the audio side.
2. Between two blocks the audio side writes the state of all nodes and its own, with everything that still waits in its hands.
3. It returns the memory. What was sent after step 1 is not in the snapshot, and the application knows it, because it sent it later.

So the snapshot has one place in the order of all messages.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Nodes write bytes on the audio side | A second copy of each node; a pause of the sound | An ordinary copy in Rust allocates without saying so. Writing 8 MB was measured at 0.2 ms and needs one description of the state |
| A snapshot fits one build only | A format that lasts | Every change of a node would have to read all older states. What lasts is the graph |
| Start a core from a snapshot | Put it into the running one | The application fades from one core to the other, and the old one plays until the new one is ready |
| A bounce is a run of the same core | A second way to compute without a device | One result, tested once |
| Taps | Sinks for everything that is read | A sink changes the graph and its latency. A tap changes nothing |
| WAV and MIDI | FLAC, compressed formats | They have to be exact and simple. Applications can encode what taps give |

Smaller choices: [decisions file](05-state-and-files.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `snapshot.rs` | Refusals for each difference; too little memory; damaged bytes, by random changes | 95% |
| `tap.rs` | Order and times; loss is counted; all three kinds | 95% |
| `bounce.rs` | Beginning, end, ringing out, fade, stop | 95% |
| `wav.rs` | Files read back by another library, for each format, rate and layout; a quiet tone in 16 bits has no overtones; the head of a file above 4 GB; an unfinished file | 90% |
| `midi.rs` | Files read back; tempos, meters, fine pitches, more than 15 notes | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| Random graph, random messages, snapshot at a random moment, also during fades and with messages waiting; the rest is compared sample by sample | Exact state |
| The same on two threads in real time, counting allocations and frees on the audio side | Taking it during playback |
| A click on every beat is bounced from outputs with different latencies, and each file is compared with the times of the beats | Beginning of a bounce |
| All channel strips bounced at once and added up, against a mix without effects on the sum | Taps, one result |
| Audio, CV and notes of the same run opened by two independent programs in CI | Files |

Nothing is faked. Real time runs on the computer that tests, so its time limits are generous.

**Manual.** The owner opens the files of one example in a digital audio workstation.

## Build order

1. Snapshots, with the first nodes of the graph, so that every later node is tested with them.
2. Taps.
3. Bounces.
4. WAV, then MIDI.

Steps 1 and 2 belong to step 1 of the overview, the others to its step 6.

## Out of scope

- Project files, and undo, which applications make from graphs and edits.
- Reading audio and MIDI files, which belongs to applications as long as no node needs it.
- Compressing snapshots.

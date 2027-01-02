# State and files

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

An application wants to go back to a moment and play on from there, write a mix to a file, write each part of it to its own file, and show what happens inside while it plays. All of that reads what the audio side holds, which must never wait for anybody.

**Goals.** One way to keep the state, one way to listen to outputs, and both work live and faster than real time. Files that other programs read without surprises.

**Done when**

- A snapshot taken during playback, at any moment, continues with the same samples in a second core of the same build.
- On a fast computer, taking 8 MB of state needs less than a tenth of a block of 128 samples at 48 kHz. On every computer the application sets the limit, so a larger one never comes as a surprise.
- The parts of a mix, bounced one by one, add up to the mix where nothing after them changes their sound.
- An audio editor and a digital audio workstation open the files, and everything starts at the right place.
- Every graph that a release has saved can be opened by all later ones, unless a change that breaks something for users says otherwise.

## Approach

![State and outputs](diagrams/05-state-and-files-flow.svg)
(source: diagrams/05-state-and-files-flow.mmd)

**A snapshot is a value** that belongs to the application: bytes and a small head. The control side prepares memory and sends it through the queue. Between two blocks the audio side has every node write its state into it, adds what it holds itself, and gives it back. To continue, the application starts a core from the snapshot instead of from a graph. Its sinks go on too, without fading in again. An application that does not start the core in silence or under a fade of its own hears the sound begin at once.

**Taps.** An application names outputs that it wants to read, of any nodes and of any kind. The audio side copies each block of them into memory that the control side prepared and later collects. A mixer that shows levels taps nodes that measure them, and moves only one value per control step.

**A bounce is an ordinary run** without a device. The application starts a core with the profile it wants, normally *render*, taps what it wants to keep, and calls both sides in turn as fast as it can. So a bounce can start from a graph or from a snapshot, on any thread, several side by side, and also in a browser.

**Files** are written from taps by `tonemill-files`, as the blocks come. It knows nothing of graphs.

## Structure

| File | Responsibility |
|---|---|
| `crates/tonemill-core/src/snapshot.rs` | Taking, keeping and starting from snapshots; behind the feature `snapshots` |
| `crates/tonemill-core/src/tap.rs` | Copies of outputs for the application |
| `crates/tonemill-core/src/bounce.rs` | Runs without a device, from a start to an end, in time with the sound |
| `crates/tonemill/tests/graphs/` | A saved graph of each release from 0.1.0 on |
| `crates/tonemill-files/src/wav.rs` | Audio files |
| `crates/tonemill-files/src/midi.rs` | MIDI files, from notes, controllers and changes of the transport |

## Boundaries and contracts

### Snapshots

**What is in it:** the graph, the state of every node, base values and curves in progress, the clock and the transport, what is being compensated or faded, what waits in the queue, and the seed. Not in it: texts of the application other than those in the graph, taps, data that nodes only read, which the application hands over again, and the state of nodes of the type *settings only*.

The head can be read without starting a core. It gives the clock time, the transport at that time, and what a core must match.

**Graphs last.** The graph, edits, settings, values and the small types of the core, such as times and ids, can be written and read with `serde`. The names of their fields are part of the public interface, and a field that is added has a default. So an application chooses its own file format.

From 0.1.0 on, each release adds one saved graph, written by that release, which uses every node type and gives every setting and parameter a value that is not its default. It never changes afterwards. A test opens all of them: a core accepts each, with the values that were saved. A file goes only with a change that breaks something for users and says so.

**What a node owes.** Its state is a type of its own that can be written and read with `serde`, for both sample types. The documentation shows how, also for long arrays. Everything that affects later sound is in it. What follows from settings and rate, such as tables, is not, and is computed again. Lists that grow while playing need their full room again after a snapshot: the core offers one that keeps it.

**Which cores accept it.** The same build with the same start: sample type, rate, control step, profile and node types. Any other is refused, with the reason. The block size may differ. A snapshot is not a file format: a program that has to open old work keeps its graph and starts from that.

**Outside the program.** While a program runs, a snapshot is a value and always fits its build. When it leaves the program as bytes, the application gives an identity of its build, such as a digest of the program, and gives it again when it reads them. The core adds its own version and the platform, and refuses any difference. An application that changes a node and not the identity gets wrong sound from old bytes.

**During playback** it takes about 0.2 ms for 8 MB of samples on a fast computer. Long echoes make it large: ten seconds in stereo hold 4 MB at 48 kHz, and 31 MB in `f64` at 192 kHz. So the core says how large a snapshot would be before one is taken, and the application gives a limit for playback, above which none is. It can always take one while no device waits. If the prepared memory turns out too small, nothing is taken, playback goes on, and the application learns it and can ask again.

**Damaged bytes** are refused: a checksum covers all of them. It does not protect against bytes that somebody forged. Those can make a core panic, so an application takes no snapshots from strangers. What people exchange is graphs.

### Taps

- A tap gives blocks in order, each with the clock time of its first sample. That is the time at which it was computed. Only a bounce takes the latency off.
- When the application does not collect them in time, blocks are lost, and the next one says how many. In a bounce none can be lost, because the audio side then waits for its turn.
- A tap on audio gives the layout that the output has when the tap is made, or a larger one that the application names. If an edit makes the output larger than that, the tap ends, and a condition says so. One on CV gives a value for each control step, one on notes its events.
- Adding or removing a tap does not change the sound, and can be done during playback.

### Bounces

- **Beginning.** A bounce begins at a clock time. The first sample of the result belongs to that time: the latency is already taken off. So files from different outputs lie exactly over each other.
- **One delay.** A bounce fixes at its start by how much all its files are delayed: by the highest latency that the application names, or by that of the first graph if it names none. Every tapped output waits until it is as late as that. So an edit that changes the latency and stays below moves nothing in the files. If an edit goes beyond it, all files are late together from there on by the rest, and the core reports by how much. An application that knows its edits prepares them first and names the highest latency that they bring.
- **As much at the end.** The end is a time of the music, as the beginning is. So the core computes as many samples more at the end as it leaves out at the beginning, and asks the sources for them as well.
- **End.** The application gives an end, or a length after which the sound may ring out until it stays below a level, and a longest time for that. The level is that of the files, which means after the delay is taken off. At an end that was given, the file simply ends, so that parts can be joined or looped. Where the longest time cuts off what still rings, or the application stops early, audio fades out within about 10 ms. CV and notes never fade.
- **From the middle.** A bounce that does not begin at the start of the music needs a snapshot of the same profile or has to compute from the start. The application decides.
- **Sound from outside.** What sources need is given for each block, as during playback.
- **Progress.** It returns after each block, so the application can show progress, and stop.

### Files

| What | Written as |
|---|---|
| Audio | WAV with 16 or 24 bits or 32-bit floats, any rate and layout. Files above 4 GB use RF64 |
| CV | WAV with 32-bit floats, mono, at the rate of the session, so that it lies over the audio |
| Notes | MIDI file with the tempos and meters of the transport. The application hands the writer the values of the transport, which it keeps anyway, together with the notes |

**Speakers.** Files in the built-in layouts say which channel belongs to which speaker. In other layouts the channels are only numbered.

**Loudness.** Nothing is changed. In a file with whole numbers, samples beyond full scale are cut off, and the writer says how many there were and how far the highest went.

**Rounding.** Files with 16 bits get dither, noise of the size of the last bit that keeps rounding from distorting quiet sounds. It is the same each time, and can be left out. 24 bits need none, as their rounding lies at -144 dB.

**Fine pitches.** MIDI has whole semitones and bends for a channel. Notes with fractions or changes are spread over channels as MPE prescribes, up to 15 at once. When more sound at the same time, further ones share a channel with the note whose bend is nearest, and the writer counts them. Chords are not written.

**Controllers.** The application can hand the writer changes of controllers for each track, such as the sustain pedal: a number, a time and a value. They are written as they are, at their time on the clock, and apply to all notes of the track, also where its notes are spread over channels.

**Tracks.** A track can have a name and a program, and a file can have markers. A track can also be put on one channel, such as channel 10 for drums. Its notes are then not spread, and the writer counts those whose pitch it could not write exactly.

**Time in MIDI.** The file follows the clock, so that notes lie over the audio. A moving tempo becomes many small steps, close enough that no note is off by a millisecond. While the transport stands still, the last tempo goes on, and jumps are laid end to end. MIDI knows only meters over a power of two, so others are left out. The writer reports those, and jumps after which the bars differ from those of the piece.

**Failure.** Writing goes to anything that can be written to and moved in, and its errors come back unchanged. Finishing a file is a call of its own, which returns errors too. A file that was not finished is recognizable as such, because its head is written last.

## Critical procedures

**Taking a snapshot** (protects exact state).

1. The control side writes the graph into prepared memory and sends it through the queue: the graph as it was before the oldest edit that the audio side has not finished, and that edit and all sent after it. Everything sent before the memory is in the queue of the audio side.
2. Between two blocks the audio side writes the state of all nodes and its own, with everything that still waits in its hands. It also writes how far each of these edits is: waiting, applied but not yet heard, fading, finished or withdrawn.
3. It returns the memory. What was sent after step 1 is not in the snapshot, and the application knows it, because it sent it later.

So the snapshot has one place in the order of all messages.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Nodes write bytes on the audio side | A second copy of each node; a pause of the sound | An ordinary copy in Rust allocates without saying so. Writing 8 MB of samples was measured at 0.2 ms and needs one description of the state |
| The application names its build | A version of the state in every node type; checking restored state in every node | Nothing more for authors of nodes to do or to forget |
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
| `midi.rs` | Files read back; tempos that move, meters that MIDI lacks, standing still, jumps, fine pitches, more than 15 notes, controllers of notes that are spread, a track on channel 10 | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| Random graph, random messages, snapshot at a random moment, also during fades and with messages waiting; the rest is compared sample by sample | Exact state |
| The same on two threads in real time, counting allocations and frees on the audio side | Taking it during playback |
| A click on every beat is bounced from outputs with different latencies, while edits change one of them, first below the delay of the bounce and then beyond it, and the files are compared with the beats and with each other | Beginning and end of a bounce, one delay |
| All channel strips bounced at once and added up, against a mix without effects on the sum | Taps, one result |
| The saved graphs of all releases are opened, every value in the file is found in the graph, and a core starts with it | Graphs last |
| Audio, CV and notes of the same run opened by two independent programs in CI | Files |

Nothing is faked. Real time runs on the computer that tests, so its time limits are generous.

**Manual.** The owner opens the files of one example in a digital audio workstation.

## Build order

1. Snapshots, with the first nodes of the graph, so that every later node is tested with them.
2. Taps.
3. Bounces.
4. MIDI, which needs nothing of the steps before and can come first, then WAV.

Steps 1 and 2 belong to step 1 of the overview, the others to its step 6.

## Out of scope

- Project files, and undo, which applications make from graphs and edits. The core finds the edit between two graphs.
- Reading audio and MIDI files, which belongs to applications as long as no node needs it.
- Compressing snapshots.

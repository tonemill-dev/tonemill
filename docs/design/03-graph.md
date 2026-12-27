# Graph

- **Status:** Draft
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

The graph is what an application builds and changes while sound plays, and what the audio side works through. It has to find an order, lead sound back into itself, line up paths that take different times, and exchange its parts without a click. Authors of nodes should notice none of this.

**Goals.** A node is written once and works in every graph, at every block size, in and out of loops. An edit during playback sounds like a short fade and nothing else. The application learns what costs time and what went wrong.

**Done when**

- Random graphs with random edits, notes and loops give the same samples at every block size, and whether or not silent nodes are skipped.
- The audio side allocates and frees nothing in any of them.
- An instrument that is added together with its first note plays that note as if it had always been there.
- A filter in a graph takes at most a third longer than the same filter called on its own, also in a browser.
- An edit costs the audio side time for what it changes, and not for the size of the graph.

## Approach

![Parts](diagrams/03-graph-parts.svg)
(source: diagrams/03-graph-parts.mmd)

**A graph is data, a schedule is work.** The graph lists nodes, edges and groups, and the application can keep, compare and store it. From it the control side makes a schedule: which node runs when, on which buffers, behind which delays. The audio side knows only schedules.

**Step by step.** The audio side runs the whole schedule for one control step, then for the next. So a node is always called in the same way, whatever the block. That costs about a fifth more than longer runs would, and removes a whole class of mistakes: everything a node decides once per call would otherwise depend on the block.

**Loops** run in shorter stretches, and only for the nodes on the short path. A loop delay of one sample makes its loop run sample by sample. From the length of a control step on, a loop costs nothing extra.

**An edit is a fade.** Old and new parts run side by side for about 5 ms while one fades into the other. What stays keeps its state and never notices.

**What is wholly new does not fade in.** An instrument that starts with its first note would lose its attack. So a new part fades in only if it takes over a sound that was already there.

**Silent nodes are skipped.** A node says that it is silent, and the core wakes it when something reaches it.

## Structure

In `crates/tonemill-core/src`:

| File | Responsibility |
|---|---|
| `graph.rs` | Nodes, edges, groups and ids as data |
| `edit.rs` | Edits of a graph, the check, reasons for refusal |
| `node.rs` | What a node type declares and what a node does |
| `registry.rs` | The node types that a graph may name |
| `profile.rs` | Quality profiles |
| `schedule.rs` | Order, loops, latency, buffers |
| `fade.rs` | From one schedule to the next |
| `queue.rs` | What was sent, in order, and what is withdrawn |
| `control.rs` | The control side |
| `audio.rs` | The audio side |
| `condition.rs` | What the core reports |
| `nodes/` | The three nodes that only the core can offer: source, sink, loop delay |

## Boundaries and contracts

### The graph as data

**A node** has an id, a type, settings, first values and a text. **An edge** has an id, an output, an input, a first gain and a text. For CV it also says how it acts on its parameter. An input that repeats is addressed by its name and a number that the application chooses. Sums add in the order of these numbers, and gaps are allowed.

**A group** holds nodes, edges and other groups, and gives names to some of their inputs, outputs and parameters. For the audio side it does not exist: the control side works with the nodes in it. All ids are unique in the whole graph, so a node in a group can be addressed directly. An application that uses a preset twice gives the second copy other ids. One knob for several parameters is a constant node in the group, with an edge to each.

**An edit** is a list of changes: add, remove or replace a node, an edge or a group. A node with an id that exists replaces that one. While the old node fades, everything that is sent goes to the new one.

**Clearing** is an edit as well. It replaces nodes by fresh ones with the same settings, which keep their base values and curves. So it needs nothing from the author of a node.

### Applying an edit

- An edit applies at the beginning of the control step in which its time lies. So it is there before every note that is sent with it, and notes keep their exact sample. One that comes too late applies at the next step.
- It need not wait until the one before has faded out. Fades in progress go on from where they stand.
- What was sent before the edit reaches the graph as it was before.
- Preparing takes about 6 ms for 3,000 nodes. If another edit was sent since, sending checks and sorts again. Nodes are not created a second time.
- When an edge for notes goes, its reader ends the notes of that input.
- The application learns when an edit took effect and when its fade is over.

**Withdrawing** takes back waiting edits from one of them on. The audio side answers with the last edit that has applied, and until then the control side refuses edits. So the application has to keep calling the audio side, or say that no device is running.

### Loops

- A loop needs a loop delay, for audio or for CV. Its length is a setting: from one sample for audio, from one control step for CV.
- The quality profile can demand a longer one. Then the loop is lengthened, and a condition says so.
- Notes cannot loop. A node that gave two notes for each would never stop. A node that repeats notes does it inside.
- Latency in a loop is not compensated and makes the loop longer. A condition says by how much, so that the application can shorten the loop delay.
- A loop rests as a whole, when all its nodes are silent and the loop delay holds silence.

### Latency

Each node declares its latency for given settings and profile. It cannot change while the node exists. The core delays every path that arrives early, for audio, notes and CV. All sinks are lined up with each other, so the core has one latency to report.

When an edit changes delays, all its fades start together, once the longest new delay has filled. Until then the old paths play. In a fade between two delays some tones can become quieter for a few milliseconds.

Notes that wait in a delay are given exactly once, also when an edit changes it. Values and curves of a node whose latency changes fade from one time to the other.

### What a node does

**On the control side** a type describes itself for given settings, and makes a node from settings, first values, data, rate, layout, control step, profile and seed. Making one can fail, with a reason, and the edit is then refused. All memory is taken here.

**On the audio side** a node has one job: compute a stretch. It gets:

| What | Contract |
|---|---|
| Audio inputs | Samples in the layout that it declared, or the word that the input is silent. For an input that repeats, only those that sound |
| CV inputs | The value at the end of the control step and the one before |
| Notes, and changes of the transport | A list with the sample of each, in the order of time. At the same sample the transport comes first, then what the application sent, then edges in the order of the inputs |
| Parameters | As in [Parameters and CV](04-parameters-and-cv.md) |
| Outputs | Memory to fill completely, or to declare silent |
| Place | The clock, the transport, where the stretch lies in the control step |

- A stretch is a control step. In a loop it can be shorter, down to one sample. The samples must be the same however a step is cut. What a node does once for each step it does at the beginning of the step, and remembers.
- For nodes that make sound, the core offers a tool that cuts a stretch where notes and transport change. So the author writes one loop for sound without changes, and pays nothing for it.
- A node that gives CV is always called with whole steps. One in a loop shorter than a step is refused.
- A node can be moved between threads and is never used by two at once: `Send`, and not `Sync`. Shared data is both.
- A node never sees ids of others, and cannot find out what it is connected to.

### Silence and rest

A node may declare after each control step that it rests. It promises that it stays silent without input, and that its state does not move meanwhile. In *render* that means exact zeros. In another profile a node may stop below the level of the profile, and then clears its state.

The core wakes it for the step in which an input begins to sound, or a note or a change of the transport for which its type asks arrives. Parameters can move while a node rests: when it wakes it finds them where they are by then.

### Limits

- An output gives up to 64 note events in one control step, unless the application chooses another number at the start. More are dropped and reported. If the end of a note does not fit, it becomes the end of all notes, so that none hangs.
- The queue has a size chosen at the start. If it is full, sending is refused, and the application sends again later. Nothing is lost silently.

### Conditions

The application collects them from the control side. Each names what it concerns and, for something that lasts, begins and ends. What repeats is counted, not repeated.

| Lasting | Happening |
|---|---|
| A loop runs in stretches shorter than a control step | A note, value or curve found no node |
| A profile lengthened a loop | Something came too late, and by how much |
| Latency lengthens a loop | Notes were dropped |
| Latency is above a limit that the application chose | A node started again from silence |
| An output gave a value that is not a number | A call took longer than its sound lasts |
| | A source got too few samples |

The core reads no clock of the computer. To hear about calls that took too long, the application gives it a function that tells the time.

**Values that are not numbers** are replaced by zero, each sample for itself. If the fault stays, the node has to be cleared, which the application decides.

### Source and sink

A source and a sink have a layout as their setting. With each call the application hands over samples for the sources and memory for the sinks, by their ids. A source without samples is silent. A sink without memory is computed all the same, so that nothing depends on who listens.

## Critical procedures

**Order with loops** (protects one result, and speed).

1. Each loop delay is taken as two parts that belong together. Nodes that lead into each other then form a cluster.
2. In each cluster, only the longest loop delays are cut in two: one part gives what was stored, the other stores. The cluster runs in stretches of that length.
3. What still forms a loop inside is a smaller cluster with shorter delays, and is treated in the same way.
4. The rest has no loops and is sorted.

So a node runs in stretches only as short as the loops that it is part of.

**From one schedule to the next** (protects playback without clicks, and one result).

![Edit](diagrams/03-graph-edit.svg)
(source: diagrams/03-graph-edit.mmd)

1. The control side prepares two schedules: one with old and new parts together, and one without the old parts for afterwards.
2. At the beginning of its step the audio side takes over the first. It exchanges only what changed.
3. Nodes that stay go on. New parts that hear only notes, or other such new parts, are heard at once. All others fade once their delays have filled.
4. Old and new together can form a loop that neither has alone, as when two effects change places. Only then the old edge is cut, and its last value fades out.
5. After the last fade the audio side takes over the second schedule, and sends everything old back to be freed.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Always one control step at a time | Whole blocks where there is no loop | A fifth more time for simple nodes. In return no node can depend on the block |
| Edits apply at control steps | At their exact sample | CV that follows a sound needs its whole step. An edit fades for 5 ms anyway |
| Nodes get notes and transport changes with their sample | The core cuts the step for every node | Same speed and same sound. CV keeps whole steps, and an author can choose |
| Old and new run side by side | Fade out, exchange, fade in | No dip in the sound |
| Wholly new parts start at once | Everything fades in | First attacks stay whole |
| Clearing replaces nodes | Every node can reset itself | One duty less for authors, and one that is easily done wrong |
| Groups exist only in the data | Groups as nodes that run a graph | No cost, and paths into a group line up like all others |
| All sinks are lined up | A latency for each sink | Two devices, or a mix and its parts, stay together |
| Latency is fixed for a node | Latency that moves with a parameter | Every change would be an edit of the whole graph |
| Loop delays for audio and CV only | Also for notes | Notes could multiply without end |

Smaller choices: [decisions file](03-graph.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `graph.rs`, `edit.rs` | Each reason for refusal; all reasons at once; groups in groups; an id that returns | 95% |
| `node.rs`, `registry.rs` | None of their own: the conformance tests use them | |
| `profile.rs` | Draft, render, own ones; refusals | 95% |
| `schedule.rs` | Order; nested and overlapping loops; latencies on random graphs | 95% |
| `fade.rs` | What starts at once and what fades; edits during fades; old and new forming a loop | 95% |
| `queue.rs` | Order of random messages; withdrawing; a full queue | 95% |
| `control.rs`, `audio.rs` | Covered by the integration tests | 90% |
| `condition.rs` | Beginning, end and counting | 95% |
| `nodes/` | Conformance tests | 95% |

**Integration tests**

| Scenario | Proves |
|---|---|
| Random graphs, edits, notes, loops and layouts, at several block sizes, with and without skipping silent nodes, every call checked for allocations | One result, loops, rest, real time |
| Six pairs of loops, nested and overlapping, against a program that computes sample by sample | Order with loops |
| A sound cancels its copy on paths of audio, notes and CV with different latency, while an edit changes one | Latency, notes given once |
| A steady tone while effects around it are added, removed, exchanged and swapped; what is heard above 6 kHz stays at least 50 dB below the tone | Fades |
| An instrument is added with its first note, and compared with a graph that always had it | Wholly new parts |
| Notes, values and edits are withdrawn and sent again, and compared with sending once | Withdrawing |
| Two threads, one of them slow, with a queue that fills | Queue, order |
| 1,000 silent channel strips beside a playing graph; 60 filters in and out of a graph | Rest, cost |
| A node that gives wrong numbers, too many notes or too much latency for a loop | Conditions |

Nothing is faked. All run in `f32`, the random graphs also in `f64`.

**Conformance tests** of nodes come from this contract: random cuts of a step, silence, memory filled completely, and the promise to rest.

## Build order

1. The random test with the simplest possible nodes, graphs without loops, and the audio side.
2. Edits and fades.
3. Latency, then loops.
4. Rest, conditions, groups.
5. Conformance tests for the contract of a node.

## Out of scope

- Computing on several threads. The schedule knows what depends on what, so it can be added.
- Nodes that take over the state of the node they replace.
- Bypassing nodes. An edit can lead around a node, and effects have a mix of their own.
- Choosing paths that are not delayed, for playing live. The overview explains it.

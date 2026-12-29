# Graph

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

The graph is what an application builds and changes while sound plays, and what the audio side works through. It has to find an order, lead sound back into itself, line up paths that take different times, and exchange its parts without a click. Authors of nodes should notice none of this.

**Goals.** A node is written once and works in every graph, at every block size, in and out of loops. An edit during playback sounds like a short fade and nothing else, or like a short dip where effects change places. The application learns what costs time and what went wrong.

**Done when**

- Random graphs with random edits, notes and loops give the same samples at every block size, and whether or not silent nodes are skipped.
- The audio side allocates and frees nothing in any of them.
- An instrument that is added together with its first note plays that note as if it had always been there.
- The core adds at most 70 ns to each call of a node on a current desktop computer, and 100 ns in a browser. 1,000 nodes that all sound then take a tenth of one processor core at 48 kHz.
- An edit costs the audio side time for what it changes, and not for the size of the graph.

## Approach

![Parts](diagrams/03-graph-parts.svg)
(source: diagrams/03-graph-parts.mmd)

**A graph is data, a schedule is work.** The graph lists nodes, edges and groups, and the application can keep, compare and store it. From it the control side makes a schedule: which node runs when, on which buffers, behind which delays. The audio side knows only schedules.

**Step by step.** The audio side runs the whole schedule for one control step, then for the next. So a node is always called in the same way, whatever the block. That costs about a fifth more than longer runs would, and removes a whole class of mistakes: everything a node decides once per call would otherwise depend on the block.

**Loops** run in shorter stretches, and only for the nodes on the short path. A loop delay of one sample makes its loop run sample by sample. A loop with one loop delay of at least a control step costs nothing extra.

**An edit is a fade.** Old and new parts run side by side while one fades into the other for about 10 ms. What stays keeps its state and never notices.

**What was silent is heard at once.** An instrument that starts with its first note would lose its attack in a fade. So one rule decides for each edge that leaves a new node: if nothing came out of the node before the moment of the edit, all that comes from then on counts, and otherwise it fades in. Silent means below -100 dB. An instrument that replaces another is so heard from its first note on, while the old one fades out.

**A new effect hears the sound fade in.** Its own output was silent until then, so it is heard at once, and the old way fades out by as much as comes through the new one. An echo so begins without a click that it would repeat, and no edit has to wait.

**Silent nodes are skipped.** A node says that it is silent, and the core wakes it when something reaches it.

## Structure

In `crates/tonemill-core/src`:

| File | Responsibility |
|---|---|
| `graph.rs` | Nodes, edges, groups and ids as data |
| `edit.rs` | Edits of a graph, the check, reasons for refusal |
| `node.rs` | What a node type declares and what a node does |
| `registry.rs` | The node types that a graph may name |
| `preset.rs` | Presets of node types: ready values for a node |
| `layouts.rs` | The layout of each node, from what reaches it |
| `profile.rs` | Quality profiles |
| `schedule.rs` | Order, loops, latency, buffers |
| `past.rs` | What is kept for those that hear the music later |
| `heard.rs` | Which music is heard at a time on the clock |
| `parts.rs` | What the audio side computes: nodes, edges and their gains |
| `crossing.rs` | From one graph to the next: what changes, and when each edge begins and ends |
| `exchange.rs` | From one schedule to the next |
| `fade.rs` | Fades |
| `queue.rs` | What was sent, in order, and what is withdrawn |
| `control.rs` | The control side |
| `audio.rs` | The audio side |
| `condition.rs` | What the core reports |
| `nodes/` | The three nodes that only the core can offer: source, sink, loop delay |

## Boundaries and contracts

### The graph as data

**A node** has an id, a type, settings, first values and a text. **An edge** has an id, an output, an input, a first gain and a text. For CV it also says how it acts on its parameter. The gain has a unit, so a gain of -6 dB cannot be taken for a factor of -6. For audio it is a factor, and a level in decibels converts to one. An exponential curve between two such gains is a straight line in decibels. CV without a unit needs a gain that says how far it moves the parameter. An input that repeats is addressed by its name and a number that the application chooses. Sums add in the order of these numbers, and gaps are allowed.

**A group** holds nodes, edges and other groups, and gives names to some of their inputs, outputs and parameters. For the audio side it does not exist: the control side works with the nodes in it. All ids are unique in the whole graph, so a node in a group can be addressed directly. An application that uses a saved group twice gives the second copy other ids. An id can follow from a name. The kind goes into it, so a node, an edge and a group may share a name. One knob for several parameters is a constant node in the group, with an edge to each.

**An edit** is a list of changes: add, remove or replace a node, an edge or a group, change the settings of a node, or clear nodes. Adding something under an id that is in use is refused, and so is replacing something that is not there.

- A replacement begins with the first values that it brings, and defaults for the rest. A node whose settings change keeps its base values and curves, as [Parameters and CV](04-parameters-and-cv.md) says.
- Clearing exchanges a node for a fresh one with the same settings, and keeps values as well. So it needs nothing from the author of a node.
- Removing a node or a group removes the edges that lead to it or from it. Any other edge without an end is a reason for refusal.
- An application can apply an edit to its own copy of the graph with the same function that the core uses. It checks the graph and finds the layouts, so it needs the node types and the session as well.

### Which layout a node gets

Most audio inputs count for the layout of the node. An input for another sound, such as a sidechain or the second sound of a product, does not. It finds a layout of its own by the same rules. An output has the layout of the node, or one that a setting chooses.

- The node takes the largest layout that reaches the inputs that count. Mono is smaller than stereo, and stereo is smaller than all others.
- If its type does not support that one, it takes the next larger one that it does support. A node that needs stereo so gets mono as stereo. A type without stereo names at most one layout above it, because there would be no telling which of two is meant.
- If there is none, if two different layouts above stereo meet, or if the type refuses what its inputs got together, the edit is refused. The refusal names the node, which of these three it is, and the edges at fault with their layouts.
- In a loop, layouts grow until nothing changes any more. This is the smallest solution, and it does not depend on the order in which nodes are looked at.
- A node that no layout reaches, alone or in a loop without a source, keeps the one that it had. So pulling out the cable before a reverb does not cut its tail. If it had none, it takes the smallest that it supports, so an empty strip changes nothing in a mix.
- The graph holds the layout that each node got, as it holds first values. The same graph therefore always gives the same layouts, also after it was saved. If a kept layout would lead to a refusal, the search does without all of them.
- When its layout or that of one of its inputs changes, a node is exchanged as if a setting had changed, and so may be those after it: they keep their values, and what still rings fades out. A prepared edit says which nodes this concerns. A *convert* set to stereo at the entrance of a bus keeps it stereo whatever arrives.

A source, a sink and the nodes that convert, split and combine have their layout as a setting, which begins at stereo. An application can give any layout there, also one of its own.

### Applying an edit

An edit has one moment, to the sample.

- The audio side exchanges the schedule at the beginning of the control step in which this moment lies. New nodes are computed from one step earlier on, but nothing reaches them and nothing of them is heard before the moment. CV and values that a node keeps have one value for each step, so they follow at the end of the step. An edit needs one whole control step of notice. If it comes later than that, it applies at the first step that allows it. Only the audio side knows how late it is, so the control side can count on the order of edits, but not on how far the fades of earlier ones are by then.
- What is timed before that moment goes to the graph as it was, and everything from then on to the graph as it is afterwards, whenever it was sent. So notes sent ahead for the next bars play on the new instrument. A node that goes hears no notes from that moment on, and the transport stands still for it. So a drum machine that is exchanged on a beat plays this beat once, and it is the new one that does.
- What an application moves goes to the old and the new node alike until the fade is over, so automation keeps its time.
- Behind latency an edit moves with the sound, as messages do. Each fade begins when the sound of that moment has come through the new parts at its place. By then new delays, and nodes that look ahead, have filled, and until then the old parts play on.
- An edit waits for others only on a loop, as when effects change places: if what is there and what comes would form one, and the edit changes something on it, it is planned for when everything there has faded in. All later edits wait with it, and one that was sent for a later time comes at least a control step after it, so that what is sent for the time between the two reaches the nodes of the first. Otherwise no edit waits. At most 32 edits can wait like this, as each carries what all before it have not finished: another one that would have to wait is refused, and the application sends it again later. If an edit comes later than planned, only those after it move with it that rely on something being silent by then. Fades in progress go on from where they stand, and the next edit takes them along. The control side keeps the graph as each edit leaves it until the audio side reports the end of its fade, and a snapshot uses the same data. Many edits at one moment cost the audio side time for each, so what belongs together goes into one edit.
- For preparing, the control side gives out a value of its own, which can go to another thread and holds up nothing. It can also prepare an edit that builds on one that is prepared and not yet sent. Sending answers with the number of the edit, the graph as it will be, and the nodes that are exchanged. If it is refused, the prepared edit comes back with the reason. A core refuses edits that were prepared for another one.
- For 3,000 nodes, preparing takes about 3 ms, and so does sending. If another edit was sent since, sending checks again. Nodes are not created a second time, unless an edit in between has changed their layout.
- When an edge for notes goes, or the node that sends through it is replaced or cleared, its reader ends the notes of that input at that moment. In the step of the edit both edges for notes are there: the old one gives notes until the moment, and the new one from then on. What a new node sends before the moment is dropped. Notes that sound in a replaced node end with its fade.
- If nodes for notes change places, there is no order in which that step could be computed with both. Such an edit applies at the next step. What has to land exactly goes into an edit of its own.
- Sending an edit answers when it applies and when its fades begin and end, also where effects change places. When it did apply and when its fades were over comes as a condition.

**Withdrawing** takes back waiting edits from one of them on. The edits that are taken back are freed with their nodes. The audio side answers with the last edit that has applied, and until then the control side refuses to prepare or send edits. At most 16 withdrawals can be on their way to the audio side, and one call to it takes them all in. So the application has to keep calling the audio side, or say that no device is running.

### Loops

- A loop needs a loop delay, for audio or for CV. Its length is a setting: from one sample for audio, from one control step for CV.
- The quality profile can demand a longer one. Then the loop is lengthened, and a condition says so.
- Notes cannot loop. A node that gave two notes for each would never stop. A node that repeats notes does it inside.
- Latency in a loop is not compensated and makes the loop longer. A condition says by how much, so that the application can shorten the loop delay. For everything outside, the longest way forward through the loop counts like any other latency, without the time of the loop delays.
- A loop rests as a whole, when all its nodes are silent and the loop delay holds silence.

### Latency

Each node declares its latency for given settings and profile. It cannot change while the node exists. The core delays every path that arrives early, for audio, notes and CV. All sinks are lined up with each other, so the core has one latency to report. It also knows the latency up to every output. A node declares its latency in samples, and the core reports times. In a bounce, taps are delayed to the highest of them, outside the graph.

Where CV or a curve arrives between two control steps, the core reads its straight line at the end of each step. So every value is exact, and only a corner of the line is rounded within a step.

When an edit changes a delay, the old and the new one fade over like everything else, and the taps of a bounce all together. Where latency rises, a short part is heard twice, and where it falls, one is left out. What a display shows meanwhile is in [Time and signals](02-time-and-signals.md). In a fade between two delays some tones can become quieter for a few milliseconds.

Notes reach a node in the order of their times, each exactly once, also when an edit changes a delay. Those that a shorter delay would leave behind come together when the fade begins, as do messages. Values and curves of a node whose latency changes fade from one time to the other.

What has to wait is kept once, at the output that gave it, and each reader looks back as far as it needs. An edit that changes a delay brings other memory, which goes in front of what is there, and moves nothing. So the work for it in one control step does not grow with the latency. Many such edits within the time of one latency cost more than the same edits further apart: all of them are on their way together, and a reader can have to look back through the memory of each.

Before the control side accepts an edit, it counts the memory that the graph needs for its delays. It refuses the edit if that is more than the session allows, which is 256 MiB unless the application chooses another number. The memory of the graph before the edit stays for as long as somebody can look back to it, and is not counted. That holds for each edit that is still on its way, so many of them together can take several times what the session allows. A prepared edit says which latency the core has with it, before it is sent.

### What a node does

**At the start** the core takes the graph, the node types and the data, and gives its two sides. If it refuses the graph, it gives everything back with the reasons.

**On the control side** a node type is a value, which may hold what its nodes share, such as tables. It lists its settings, for which it needs to know nothing. It turns the plain values from a graph into settings of its author's own type, or refuses them with reasons. From those it describes itself for a given rate, control step and profile. The description says which layouts it supports, and of each input and output whether it has the layout of the node, one of its own or a fixed one. Then it makes a node, for the layouts that were found. Only making a node depends on the sample type. It can fail, with a reason, and the edit is then refused. All memory is taken here.

Inputs and outputs are declared with typed keys, as parameters are. When a node is made, it exchanges its keys for places, and a key that was not declared is refused. So nothing can be missing on the audio side.

A node does not ask which profile it is. It reads the values in it, among them whether to take its better or its faster way where it has two.

For each audio input the type can say that the node only *listens* to it, as a compressor does to a sidechain: sound at this input alone leaves the node silent. How a node gives its state for a snapshot is described in [State and files](05-state-and-files.md), and what its author states for the tests in [Practices](01-practices.md).

**On the audio side** a node has one job: compute a stretch. It gets one value, which can offer more in later versions, with:

| What | Contract |
|---|---|
| Audio inputs | Samples in the layout that the input got, and the word whether the input is silent. A silent one can be read as zeros. For an input that repeats, only those that sound, each with its number. The node keeps no memory for single ones of them |
| CV inputs | The value at the end of the control step and the one before, in the unit that the key names. Decibels become factors in the same way as for parameters, and a line from or to silence is a fade |
| Chance | Numbers that follow from the seed, the id of the node and what the node names, such as a note or a sample. A note is named by its id, where it came from and the sample at which it starts. The seed is given to the core at the start, and is 0 otherwise. Another node under the same id has the same chance |
| Notes, and changes of the transport | A list with the sample of each, in the order of time, and where it came from: the application, or an input, with its number if it repeats. The same id from two places means two notes. At the same sample the transport comes first, then what the application sent, then edges in the order of the inputs |
| Parameters | As in [Parameters and CV](04-parameters-and-cv.md) |
| Outputs | Memory to fill completely. One that the node does not ask for is silent |
| Place | The clock, the transport, where the stretch lies in the control step |

- Inputs and several outputs can be used side by side. For tests, a stretch can be made from plain samples.
- A stretch is a control step. In a loop it can be shorter, down to one sample. The samples must be the same however a step is cut. What a node does once for each step it does in a method of its own, before the first stretch or after the last one. The first sees parameters, CV and the transport, but no sound. The second says whether the node rests.
- The core says whether a node stands still: no parameter, no CV and no change of the transport has moved it since the last control step that it computed. Then it can keep what it worked out from them, such as the numbers of a filter, but not what follows from the time, such as the position. A node that never asks works them out again and gets the same.
- For nodes that make sound, the core offers a tool that cuts a stretch where notes and transport change. It gives one piece after the other, each with the events at its beginning, and a piece is itself a stretch. So the author writes one loop for sound without changes, and pays nothing for it.
- A type can ask to be called with whole steps only, and one that gives CV always is. So every loop that such a node is part of needs one loop delay of at least a control step, or the edit is refused.
- Nodes are `Send`, and are never used by two threads at once. Node types and shared data are `Send` and `Sync`. Each side of the core can be moved to a thread.
- A duty of nodes that comes in a later version has a default.
- A node never sees ids of others, and cannot find out what it is connected to.

### Silence and rest

A node may declare after each control step that it rests. This speaks of the time after the step: what the node wrote is heard, so a note can end within it. The node promises that it stays silent without input, and that its state does not move meanwhile. Its CV stays where it is, so a node whose CV still moves does not rest. In *render* that means exact zeros. In another profile a node may stop below the level of the profile, and then clears its state.

The core wakes it for the step in which an input begins to sound, or a note or a change of the transport for which its type asks arrives. Parameters can move while a node rests: when it wakes it finds them where they are by then.

### Limits

- An output gives up to 64 note events in one control step, unless the application chooses another number at the start. More are dropped and reported. If the end of a note does not fit, it becomes the end of all notes, so that none hangs.
- Behind latency, 16 times as many events as in one control step can be on their way from an output. More are dropped and reported. Notes that the application sent keep their place in the queue until their node hears them or goes.
- Up to 256 changes of the transport can be on their way behind latency. With more, nodes miss the oldest ones and hear too early what holds after them, which is reported.
- The queue has a size chosen at the start. If it is full, sending is refused, and the application sends again later. Edits take three quarters of it at most, so they never keep out notes and values. Nothing is lost silently.

### Conditions

The application collects them from the control side. Each names what it concerns and, for something that lasts, begins and ends. What repeats is counted, not repeated.

| Lasting | Happening |
|---|---|
| A loop runs in stretches shorter than a control step | A note, value or curve found no node |
| A profile lengthened a loop | Something came too late, and by how much |
| Latency lengthens a loop | Notes were dropped |
| Latency is above a limit that the application chose | A node started again from silence |
| The tempo brings a time or a rate beyond its range | Changes of the transport were skipped behind latency |
| An output gave a value that is not a number | A node gave notes outside the time that it was asked for |
| | A call took longer than its sound lasts |
| | A source got too few samples |

The core reads no clock of the computer. To hear about calls that took too long, the application gives it a function that tells the time.

**Now.** The control side knows the time up to which sound is computed, and a note or a value can also be sent for "now", which is never late. A curve is late only when its first target has passed, because a movement starts where the value stands.

**Values that are not numbers** are replaced by zero, each sample for itself, also where a high gain makes them on the way into a node. If the fault stays, the node has to be cleared, which the application decides.

### Source and sink

A graph can have any number of sinks, each with its own layout: the main output, a cue for headphones, single instruments. The application decides which channels of which device each one goes to. As all are lined up, a cue also waits for the slowest path in the graph. The core has one clock, so an application that feeds devices with clocks of their own has to correct for their drift.

With each call the application hands over one value of its own. The core asks it for the samples of each source and gives it those of each sink, by id and a part at a time. So nothing has to be collected in lists, and an application can write straight into the buffer of its device, however that is ordered. A source without samples is silent. It has a latency of one control step, which is compensated like any other. A sink that nobody takes is computed all the same, so that nothing depends on who listens.

A source that an edit adds fades in from the moment of the edit on. When the core starts from a graph, every sink fades in, and nothing else does. An application sends its first note slightly later. A sink that an edit adds follows the rule for all edges, as sound that moves from one sink to another would otherwise lose level. A sink fades out when an edit removes it. To stop without a click, the application removes the sinks and goes on calling until their fades are over. The fades are part of the state, so a core that starts from a snapshot does not begin them again. Taps do not fade, so a bounce begins whole.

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

1. The control side prepares a schedule with old and new parts together, one without the old parts for afterwards, and one between them if the order of computing has to change on the way.
2. At the beginning of the step before the one in which the edit lies, the audio side takes over the first. It exchanges only what changed. Fades begin at the sample of the edit.
3. Nodes that stay go on. New nodes have run for one control step, unheard, so it is known which of their outputs are silent. Sound from these counts from the exact sample on. All other edges that are new fade in when the sound of the edit's moment arrives, and those that go fade out.
4. Old and new together can form a loop that neither has alone, as when two effects change places. Then the old edges of the loop, and those that lead out of it, fade out before the new ones fade in. So sound never goes around one of the effects. This leaves a gap of about 13 ms. It is longer by the latency of the effects that came first, because the last sound from before the edit still comes through them. Its three fades cannot become two: the way into the first effect, the edge between them and the way out of the second have to close one after the other, or sound goes through one effect alone. An effect that is replaced by one with another id while it changes places is not recognised as such a loop.
5. Without a loop, one order of computing holds for old and new together, however late an edit comes. On a loop, the order changes as the fades go on. There the edit has waited until only its own fades count, so their distances are certain. If it or one before it comes late, it applies later by at least as much as those before it, and by whole control steps. So all that its schedules leave out is silent by then.
6. After the last fade the audio side takes over the last schedule, and sends everything old back to be freed. If another edit applied before that, its schedules have taken along what still fades, and the unused ones go back.

**Finding the layouts** (protects one result).

1. Every node begins without a layout. Outputs with a fixed one give theirs, and each node takes the largest that arrives, until nothing changes. As layouts only grow, this ends, and the order does not matter.
2. All nodes that no layout has reached take the one that the graph holds for them, or the smallest that they support, and the search goes on from there.
3. If that ends in a conflict, both steps run once more, and nodes that no layout has reached take the smallest.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Always one control step at a time | Whole blocks where there is no loop | A fifth more time for simple nodes. In return no node can depend on the block |
| Time decides which graph a message reaches | The order of sending | Notes are sent ahead. Nothing has to be sent again when an instrument is exchanged |
| Edits move with the latency | One clock time everywhere | An exchanged effect on the master lands on the bar line, together with its automation |
| Edits are exact to the sample | They apply at control steps | An instrument would change up to 0.7 ms early, which a trained ear can notice in an attack. Schedules still change only between steps |
| A node takes its layout from what reaches it | A setting for each node; one layout for the project | The same chain works on mono, stereo and 5.1 without a word from the user. One layout for the project could not hold 5.1 and 7.1.4 together |
| Sound with more channels than a node takes is refused | It is mixed down | Lost channels would go unnoticed |
| A node that no layout reaches keeps the one it had, and the graph holds it | It takes the smallest; the core remembers it; nodes only ever grow | An echo or a room would lose its tail when its input is unplugged. What only the core remembers would be gone after loading. If nodes only grew, two graphs that look the same would pan the same mono sound differently |
| Nodes get notes and transport changes with their sample | The core cuts the step for every node | Same speed and same sound. CV keeps whole steps, and an author can choose |
| Old and new run side by side | Fade out, exchange, fade in | No dip in the sound |
| An edit on a loop waits until all that is there has faded in | The control side takes away what should be silent by then; the audio side finds the order from what is playing | A late edit would cut off sound that has not faded out, which is a loud click. Finding the order needs memory and time on the audio side that grow with the graph. Edits of a loop that follow each other closely come later instead, and what belongs together goes into one edit |
| Effects that change places fade out and in | Holding the last value; a continuation that is computed; copies that play on | A held value clicks at up to -26 dB, and sound goes around an effect, up to 28 dB too loud. The gap of about 13 ms, plus the latency of the effects that came first, is certain. Copies would leave no trace, and need nodes that can copy their state |
| What was silent before the moment is heard at once | Everything fades in; a fade for what sounds before its first note | First attacks stay whole. The other rule took the attack from a drum machine that is exchanged on a beat |
| The transport stands still for a node that goes | It goes on during the fade | Old and new drum machine would both play the beat |
| Clearing replaces nodes | Every node can reset itself | One duty less for authors, and one that is easily done wrong |
| Groups exist only in the data | Groups as nodes that run a graph | No cost, and paths into a group line up like all others |
| All sinks are lined up | A latency for each sink | Two devices, or a mix and its parts, stay together |
| What waits for a later reader stays where it is when an edit changes a delay | Moving it into the memory that the edit brings | For a second on 100 paths, moving took longer than a control step lasts |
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
| `crossing.rs`, `exchange.rs`, `fade.rs` | What starts at once and what fades; edits during fades; old and new forming a loop | 95% |
| `queue.rs` | Order of random messages; withdrawing; a full queue | 95% |
| `control.rs`, `audio.rs` | Covered by the integration tests | 90% |
| `condition.rs` | Beginning, end and counting | 95% |
| `heard.rs` | What is forgotten makes no difference | 95% |
| `nodes/` | Conformance tests | 95% |

**Integration tests**

| Scenario | Proves |
|---|---|
| Random layouts on random graphs, looked at in any order; a graph after edits against the same one loaded | Finding the layouts |
| Random graphs, edits, notes, loops and layouts, at several block sizes, with and without skipping silent nodes, every call checked for allocations | One result, loops, rest, real time |
| Six pairs of loops, nested and overlapping, against a program that computes sample by sample | Order with loops |
| A sound cancels its copy on paths of audio, notes and CV with different latency, while an edit makes one longer or shorter. CV in a straight line cancels at every latency, CV with corners at whole steps | Latency, notes given once and in order |
| Random edits change the latency under a loop of the transport, and what the core says is heard is compared with the sound | Time of what is heard |
| An effect behind 100 ms of latency is exchanged on a beat, and a second one 20 ms later | Edits move with the sound, and neither waits |
| A steady tone while effects around it and sinks are added, removed, exchanged and swapped; what is heard above 6 kHz stays at least 50 dB below the tone, and nothing gets louder than both old and new sound | Fades |
| An instrument is added with its first note, with a sidechain and CV from nodes that were there, or replaces another for which notes were sent ahead. It is compared with a graph that always had it | Wholly new parts, time of messages |
| Notes, values and edits are withdrawn and sent again, and compared with sending once | Withdrawing |
| Random edits of random graphs, sent in the middle of long calls, against the same edits sent long before the times at which those have applied | Late edits, no allocation while they arrive |
| A steady tone through a chain of effects that are added, removed, exchanged and swapped at random by edits sent in the middle of a long call; no two neighbouring samples differ by more than fades allow | Late edits |
| Two threads, one of them slow, with a queue that fills | Queue, order |
| 1,000 silent channel strips beside a playing graph; 60 filters in and out of a graph | Rest, cost |
| A node that gives wrong numbers, too many notes or too much latency for a loop | Conditions |

Nothing is faked. All run in `f32`, the random graphs also in `f64`.

**Conformance tests** of nodes come from this contract: random cuts of a step, silence, memory filled completely, the promise to rest, and inputs that a node only listens to.

## Build order

1. The random test with the simplest possible nodes, graphs without loops, and the audio side.
2. Edits and fades, withdrawing.
3. Latency, then loops.
4. Rest, conditions, groups.
5. Conformance tests for the contract of a node.

## Out of scope

- Computing on several threads. The schedule knows what depends on what, so it can be added.
- Nodes that take over the state of the node they replace.
- Bypassing nodes. An edit can lead around a node, and effects have a mix of their own.
- Choosing paths that are not delayed, for playing live. The overview explains it.

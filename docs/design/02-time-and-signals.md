# Time and signals

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

Everything in the core happens at a time and passes along edges as one of three kinds of signal. This design says what time is, how music moves through it, and what audio, CV and notes consist of. `tonemill-core` 0.0.1 has units of time, tempo and meter, but only for music that keeps one tempo and one meter from its start.

**Goals.** Music that starts, stops, jumps and changes tempo and meter while sound goes on. Results that do not depend on how a device cuts time into buffers. Signals that suit a keyboard played live as well as a composition.

**Done when**

- A tempo that changes in a straight line puts every beat on the same sample at every block size.
- The application and a node that watches the beat agree on the sample at which a beat begins.
- The core fills buffers of any length, such as the 441 samples that some devices ask for.
- Everything here works with `f32` and with `f64`, and in layouts from one channel to 35.

## Approach

![Time](diagrams/02-time-and-signals-time.svg)
(source: diagrams/02-time-and-signals-time.mmd)

**Two kinds of time.** The *clock* starts at zero with the session and only moves forward (it is monotonic), whether music plays, stops or loops. The *transport* says where the music is: it runs or stands still, and it can jump. Reverb rings out while the transport stands still, because the clock goes on.

**What is sent has clock time.** An application that thinks in bars converts them with the same code as the core. So the core needs no map of the whole piece, and nothing that waits in the queue changes its meaning when somebody turns the tempo.

**What was sent can be taken back.** An application sends notes, curves and jumps ahead, so that they are in time. When somebody presses stop or turns the tempo, it withdraws what still waits and sends it anew.

**Changes of the transport are messages** in the queue, like notes. Each says from when the music is at which position, whether it runs, its tempo, its meter and where the bars are. A tempo is fixed or moves to another one in a straight line over a stretch of time. That line can also be made from two tempos and a distance in the score, such as four bars, and is still a line over time. A loop is a jump back that the application sends in time for each round, with the notes and values of that round. A note that is held over the end of the loop needs its end sent there. Whatever rings goes on ringing, as the clock does not jump.

**Control steps.** The core computes whole control steps. When a device asks for another number of samples, the core computes one step more and keeps the rest for the next call. A change of the transport within a step reaches nodes with its sample, like a note, and a node that makes sound can stop there.

**Signals.** An audio buffer holds the samples of each channel next to each other. A CV buffer holds one value for each control step, and the last one before it. A note signal is a list of events in the order of their time.

## Structure

In `crates/tonemill-core/src`:

| File | Responsibility |
|---|---|
| `time.rs` | Flicks, sample rates, samples |
| `tempo.rs` | Tempo, also one that moves, and positions |
| `meter.rs` | Meters, bars and beats |
| `transport.rs` | Where the music is at a time, and when it reaches a position |
| `steps.rs` | Control steps |
| `sample.rs` | What `f32` and `f64` have in common |
| `layout.rs` | Channels, and what an edge does between two layouts |
| `signal.rs` | Buffers for audio and CV |
| `note.rs` | Notes, their changes, chords |

## Boundaries and contracts

### Time

**Rounding.** What has a time applies at the first sample that does not begin before it. A node that watches the position finds a beat at the same sample. One case is left out: a beat that the music reaches less than a sample before it jumps or stops has no sample of its own any more. A node does not find it, and the application leaves it out as well. The same holds for a meter that changes within a sample after a beat, unless it changes at a bar line.

**The present.** Each sample that the application asks for moves the clock on by one sample. So it knows the clock time of every buffer, and can place a key that was pressed. Nothing else moves the clock: a test can advance it as it likes, and a render can take longer than its sound lasts. What was sent before the clock reaches it gives the same samples each time.

**What is heard** at a time on the clock is music of an earlier time, because of the latency of the graph. The control side tells which, for any time of the last minute. A display asks with the time that its device plays, and then asks the transport that it sent for that music. So a jump, also that of a loop, shows when it is heard. The answers never go back, also while an edit changes the latency. Where a part is heard twice, they stand still until the music comes to something that was not heard before. Where a part is left out, they jump over it as the fade begins. They are exact but for the fades of such an edit, and there they are right to about the difference of the two latencies.

**Positions** are whole numbers and may be negative, for a count-in. A position says how many quarter notes the music has moved, and the meter says which bar and beat that is. No rounding adds up, also not while the tempo moves.

**The transport as an application sees it** is a value that it can keep, copy and ask: which position has this time, at which time does the music reach this position, which bar and beat is it. A value holds from one change to the next, and an application that plans several changes keeps their values in order. In a loop, each round has a value of its own. So a position has at most one time in each value, and another one in each round. The answer to the second question is "never" when the transport stands still or begins after that position. For planning there is one more question: which beats are heard in these samples, and at which. Applications and nodes ask it alike, so both leave out the same ones. For this the value knows the rate of the session.

**The transport as a node sees it.** For each stretch a node gets the same value and can ask it the same questions. If the transport changes within the stretch, the node also gets the new values, each with the sample from which it holds, and learns which of them are jumps. Tempo and meter stay known while the transport stands still, so that an echo in time with the music keeps its length.

**Bars.** A meter comes with the position and the number of one bar line. So a start, a jump or a change of tempo in the middle of a bar leaves the bars where they are.

**Late changes.** A change of the transport that comes too late counts as if it had been on time: the music is already further on. So the application's own value stays right. An application that wants to hear the first beat whole sends the start slightly ahead.

**Withdrawing.** An application can take back all notes, values, curves and changes of the transport from a time on, or only those for one node, one parameter or the gain of one edge. A curve in progress stops at that time, and the value stays there. Notes that sound go on, and need their end sent again. Edits of the graph have their own rule, as others may build on them.

### Rates and steps

**Control step.** The default is the longest power of two, in samples, that still gives 1,000 values a second: 8 samples at 8 kHz, 32 at 44.1 and 48 kHz, 128 at 192 kHz. An application may choose another power of two.

**Calls.** An application can ask the audio side for any number of samples at a time, also a different number each time, and gets the same sound. Messages reach the samples that are not computed yet. At 48 kHz, what is kept from the call before is less than 0.7 ms. Sound that comes in from the application is always delayed by one control step, whatever the length of the calls.

### Signals

**Sample type.** Exactly `f32` and `f64`. Other types cannot be added from outside, so that the core can add to what a sample can do without breaking anybody. Only buffers, nodes and the running core have a sample type. Times, layouts, notes, curves, values and graphs do not, so one graph plays in both. Their numbers are `f64`.

**Layouts.** A layout is a list of channels in any order. Each has the name of its place and may be the left or the right one there, so the channels of a pair, such as the rear, share a name. The pair in front is left and right. Each channel also has a position, as two angles in degrees from the listener: to the side, counted to the left as in ITU-R BS.2051, and upward. Only the channel for low effects has none. Two layouts are the same if all this is the same, except for the names.

Mono, stereo, 5.1, 7.1 and 7.1.4 are built in, with their channels in the order of WAV files and at the positions of that standard. An application can describe others, with a position and a role for each channel. The four above in 7.1.4 are 30 degrees up. Everything else than mono and stereo is called surround, also a pair at other angles. A node says that it supports mono, stereo, every surround layout, or only certain ones.

With the positions, a node can place a sound in space, or compute a room in which all channels belong together, in any surround layout.

**Between layouts,** sound goes like this:

| From | To | Rule | By |
|---|---|---|---|
| Mono | Stereo or larger | Unchanged into left and right | Every edge |
| Stereo | Larger | Into left and right | Every edge |
| Larger | Stereo | Each channel to its side, as below | The node *convert* |
| Stereo | Mono | Half of left and right | The node *convert* |
| Larger | Mono | As into stereo, then into mono | The node *convert* |

Two different layouts that are both larger than stereo do not lead into each other. For that, a sound is split and put together again.

Mono into stereo and back gives the same samples. Each channel other than left and right goes to its own side with 0.7071, and one in the middle to both. The channel for low effects goes nowhere. For 5.1 these are the shares of ITU-R BS.775.

**CV** has one channel. The value of a control step holds at its end, and the signal reaches it in a straight line from the value before.

**Notes.** A note signal carries these events, each with the sample at which it happens:

| Event | Carries |
|---|---|
| Start | Id, pitch, velocity |
| Change | Id, a new pitch, pressure or timbre, and how long it takes to get there |
| End | Id, release velocity |
| Chord | The present chord, the next one, and when it comes, if known |
| All end | Nothing: every note ends as if released |

A pitch counts semitones with 69 at 440 Hz, as MIDI does, with a fraction. So any tuning can be played, and the sender decides it. A chord is a root and a set of pitches without octave.

Velocity, release velocity, pressure and timbre go from 0 to 1, also behind the gain of an edge. A note starts with pressure 0 and timbre 0.5. A change moves in a straight line for as long as it says, and at least for one control step. Only a change without a length at the time of the start holds from the first sample.

An end or a change for a note that does not sound has no effect. A second start with the same id ends the first note.

## Critical procedures

**Position under a moving tempo** (protects one result). While the tempo moves in a straight line, the position is the exact area under that line, computed from the start of the movement and rounded down. It is never a sum of small steps, so neither the block nor the control step can change it. Finding the time of a position is a search over that same function, so both directions always agree.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| A clock and a transport | One time for both | Tails, live playing and changes of the graph go on while the music stands still or jumps |
| Messages have clock time | Bars and beats as times | A message would move when the tempo does, and the queue could not be kept in order |
| The core knows the present transport only | A map of all tempos and meters in the core | The map belongs to the piece, which the application owns |
| Changes of the transport reach nodes with their sample | Changes that wait for the next step; steps that the core cuts for every node | A loop would be up to a step too long, and nodes would disagree with the application about a beat. A CV signal that follows a sound needs the whole step |
| The core tells which music is heard | The application subtracts the latency from the clock | What is heard can still have the latency of an earlier graph, and a playhead would go back when it rises |
| Withdrawing by time | Applications that send only a little ahead; changes that erase what waits | How far ahead to send depends on the application. Erasing everything would also take what should stay |
| Tempo moves in a straight line over time | Over beats, or in any curve | One exact formula. Other curves are made of several lines |
| Buffers of any length | Only multiples of the control step | Some devices ask for 441 samples, and every application would solve it again |
| Changes of single notes, with a length | Only start and end; a change for every small step | Expressive keyboards need them. MIDI calls it MPE. A slow glide is one event and not 1,500 a second |
| Edges only lead into larger layouts | Edges that convert both ways | A sound that loses channels would do so unnoticed |
| Channels have a position | Only their shares of left and right | The shares follow from it, and nodes that work in space need it. Placing a sound in space stays the work of a node |

Smaller choices: [decisions file](02-time-and-signals.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `time.rs` | Exact times at common rates; samples and back, for random rates | 100% |
| `tempo.rs`, `meter.rs` | Known bars and beats; random ones there and back; negative positions; refusals | 100% |
| `transport.rs` | Standing, running, moving tempo; bars after a jump into a bar; late changes; time of a position and back, for random transports | 95% |
| `steps.rs` | Default step at every rate | 95% |
| `sample.rs` | None: the conformance tests use both types everywhere | |
| `layout.rs` | Each row of the table; a layout of 35 channels; mono there and back | 95% |
| `signal.rs` | The straight line of CV ends on its value | 95% |
| `note.rs` | Order of events; an end without a start; a second start; ranges | 95% |

**Integration tests**

| Scenario | Proves |
|---|---|
| A node that clicks on every beat and clicks that the application sends for the same beats cancel each other, under random tempos, meters and jumps | Rounding, transport on both sides |
| The same music in calls of one sample to 4,096, and of random lengths | Calls, one result |
| A tone with a tail while the transport stops, jumps back and runs again | Clock and transport apart |
| Notes, a curve and a loop sent a bar ahead, then stopped in the middle | Withdrawing |
| Four hours of music with moving tempos end on the beat that exact fractions give | No rounding adds up |

Nothing is faked. All of them run in `f32` and `f64`.

## Build order

1. Rounding, negative positions and the moving tempo, in the files that exist.
2. The transport.
3. Samples, layouts, steps and signals.
4. Notes.

The integration tests come with the graph, which they need.

## Out of scope

- Swing and groove, which move the times of notes before they are sent.
- Following the tempo of other programs or devices. An application can do it by sending changes of the transport.
- Tuning tables. The sender gives the pitch.

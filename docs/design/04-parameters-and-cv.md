# Parameters and CV

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

A node has numbers that somebody turns: a cutoff in hertz, a level in decibels, the time of an echo. They change by hand, along drawn curves and under the control of other nodes, often all at once. This design says how a node describes them, how they move, and how CV acts on them.

**Goals.** An application can show and automate every parameter of a node it has never heard of. A movement sounds the same at every block size. The author of a node asks for a value and gets it, with its unit.

**Done when**

- A program that knows no node type can list the parameters of each, with names, units and ranges, and draw a sensible control for it.
- Every kind of curve ends exactly on its last value, and gives the same values wherever a block or a snapshot cuts it.
- An oscillator with the range of an octave moves a cutoff by an octave, wherever the cutoff stands.
- A parameter that nothing moves costs less than 1% of the time of one stereo filter.

## Approach

![Value](diagrams/04-parameters-and-cv-value.svg)
(source: diagrams/04-parameters-and-cv-value.mmd)

**Settings and parameters.** A setting is fixed when a node is created, such as how many bands an equalizer has or how long an echo can become. Changing it replaces the node, and the two fade over. A parameter can move at any time.

**Three things make a value.** The *base* is what the application sent: a number, or a curve in progress. CV replaces the base or moves the value around it. At the end the value is kept within the range of the parameter. The node gets the result: the value at the end of the control step, and the one before.

**A movement starts where the base stands.** So a hand on a knob sends "to 800 Hz within 20 ms" again and again, and hears a smooth movement. A plain number arrives within one control step, which is fast enough to be heard as a jump. The core smooths nothing on its own.

**Frequencies move by intervals.** Moving a cutoff up and down by 500 Hz sounds like nothing at the top and like a siren at the bottom. So a parameter states the unit in which it is moved: a frequency by semitones, a time by octaves, which double and halve it, others by their own unit.

## Structure

| File | Responsibility |
|---|---|
| `crates/tonemill-core/src/unit.rs` | Units, which can be moved by which, and note values |
| `crates/tonemill-core/src/parameter.rs` | Descriptions of parameters and settings, and how a node reads a value |
| `crates/tonemill-core/src/data.rs` | Data that nodes share, and when it is freed |
| `crates/tonemill-core/src/curve.rs` | Curves and their shapes |
| `crates/tonemill-core/src/live.rs` | Base, CV and range make one value for each control step |
| `crates/tonemill-nodes/src/control/` | Nodes for CV: constant, slow oscillator, envelope, follower, mix, conversion between units, audio into CV and back |

## Boundaries and contracts

### What a node type declares

For each **parameter**: a permanent name, a text for people, the kind, and its default. Where a parameter repeats, each place can have its own default, as the bands of an equalizer begin at different frequencies. A **setting** is described in the same way.

What parameters there are, their units and how far they reach can depend on the settings. So an application asks a type for its description with given settings, before there is a node. A parameter can repeat, such as the frequency for each band, and is then addressed by its name and its place.

| Kind | Also declares | Moves |
|---|---|---|
| Number | Unit, lowest and highest value, the unit it is moved by, and whether a control for it should be linear or logarithmic | Along curves, and by CV |
| Time | Lowest and highest value in seconds, and in quarter notes | As a number, by octaves |
| Rate | Lowest and highest value in hertz, and in quarter notes for one cycle | As a number, by octaves |
| Whole number | Lowest and highest value | At once |
| Choice | The names of its values | At once |
| Switch | | At once |
| Layout, only for settings | | Never |
| Data, only for settings | What it holds: sound, or a list of numbers and what they mean | Never |

**Data** is what does not fit into a number: a recorded sound, the room of a reverb, a list of partials. The application hands it to the control side once, under an id, and settings name the id. Nodes share it and only read it, in the sample type in which it came. The application gets a handle. When the last copy of it is dropped and no graph, waiting edit or running node uses the data, the control side frees it.

**A time** is sent in seconds or in quarter notes, and the base remembers in which. The node always gets seconds: the core turns quarter notes into them at the tempo of the moment, so they follow every change of tempo. A **rate** is sent in hertz or as the length of one cycle in quarter notes, and the node gets hertz. Beside this it can ask for the length in quarter notes, if that is what was sent.

- The order is: base, seconds or hertz, CV, range. So one octave more always means twice the time, or twice the speed.
- The tempo is that of the place where the node hears the music, behind its latency, at the end of the control step.
- The length is that of the present tempo. With a steady tempo it is exact. While the tempo falls from 120 by 3 beats per minute in each second, an echo after four beats comes about 60 ms after the beat, because the present tempo is slower than the one in which the sound was played.

- All points of a curve have the same unit. If the base stands in the other one when a movement begins, it is converted first, at the tempo of that moment. So a movement can lead from half a second to a dotted eighth.
- CV that replaces the base has one of the two units. CV that moves around it does so by octaves, in both. The range in quarter notes holds for what is sent and for CV that replaces it. CV that moves a rate can go beyond that one, up to the range in hertz, and the length that the node reads always says the same as the hertz.
- A value is checked against its range when it is sent. If the tempo later brings it beyond the range in seconds or hertz, it is held there, and a condition names the parameter. Where CV alone goes beyond the range, there is none, as that is normal.

**A step for controls.** The description of a number can suggest a step in its own unit or in one that can move it, such as 0.1 dB or a semitone, so that a control moves in amounts that make sense. For lengths in quarter notes the core has one list for all: the note values from a whole note to 1/64, each also dotted and as a triplet, with their names, such as "1/8", "1/8D" and "1/16T". It turns names into lengths and back. Nothing enforces a step: curves and CV pass through everything between, and an application can send any value.

**Presets.** A type can list places to start from. Each has a permanent id, a name, a category and a sentence for people, and the settings, first values and data that differ from the defaults. A registry gives them out by the name of the type, also for the types of an application. The application copies one into a node, so nothing in a graph leads back to it, and saved work keeps its sound when a preset changes. The values are checked when they are used, like all others, and the type sees to it that no id is there twice.

The id is what programs keep of a preset, together with the name of the type: in a list of favourites or in a link. It can be read, as in `round-bass`, because people come across it there, and because it says what is meant when a version does not have that preset. Name, category and sentence are for people only, and may change with any version. An application that translates them has a table of its own by type and id, and shows those of the preset where that has no entry.

The id of the data follows from its content, so another content never comes under an id that a saved graph has. A list is made each time somebody asks and takes memory, so only the control side asks: the audio side knows values, and not where they came from.

**Every description explains itself.** Nodes, settings, parameters, inputs and outputs each have a sentence that says what they do. An application can show it as help beside the permanent name. The core refuses a type that leaves one blank.

A level in decibels may have silence as its lowest value. As no number of decibels leads there, a linear or S-shaped way to or from silence follows the ratio instead, and an exponential one is refused.

A name never changes its meaning in later versions of a node type. A parameter that is no longer wanted stays and does nothing.

### Units

Hertz, decibels, seconds, quarter notes, semitones, octaves, degrees of a cycle, ratio, and plain numbers. A plain number is what a signal without a unit carries, usually from -1 to 1. The list belongs to the core and can grow; the unit of a node from elsewhere that is not in the list is a plain number.

A node type declares each parameter once, as a typed key: a unit, a whole number, a switch, or an enum of the author for a choice. The node reads its value with that key, and an application that knows the type can send with it. So the compiler finds a value in hertz that is used as one in decibels. The name is for those who do not know the type. For them, and where a setting decides the unit, as in a constant, the check of the edit does it.

### Where values come from

A node in the graph can carry first values by name. They hold from its first sample, and what is missing takes its default. What is sent later moves the base and leaves the graph as it is, so an application that saves a graph writes the present values into it. An edit can move a base as well, and then the graph holds the new value.

When a changed setting replaces a node, the parameters of the same name keep their base, their curve in progress and what waits for them. A base outside the new range goes to its end. A parameter that is gone or has another unit counts as a different one: it starts anew, and what waits for the old one is dropped and reported.

### Sending values

A **value** has a parameter, a clock time and a number in the unit of the parameter. A **curve** has a list of points, each with a time, a value and the shape of the way to it:

| Shape | The way to the point |
|---|---|
| Hold | Stays, and jumps at the end |
| Linear | A straight line |
| Exponential | Equal ratios in equal times |
| S-shaped | Leaves and arrives without a corner |
| Bézier | Follows two control points, which lie between the two ends in time |

- The way to the first point starts at the value that the base has when the curve begins.
- A value or a curve for a parameter ends the one in progress, from its own time on. The part before that time still plays.
- A curve that comes too late keeps the times of its points: it skips those that have passed and arrives at the next one in time. If all have passed, it goes to its last value.
- What was sent can be withdrawn from a time on, for one parameter, one gain, one node or everything (see [Time and signals](02-time-and-signals.md)). Whatever waits is gone, a curve in progress stops at that time, and the base stays where it stands. That is what a hand needs that takes hold of an automated knob.
- A curve has any number of points. Its memory comes with it through the queue and goes back to the control side.
- An exponential way needs two values other than zero with the same sign. In decibels it is refused, because a linear way there already changes the gain by equal ratios.
- The gain of an edge takes values and curves in the same way. It is a ratio, except where it is the depth of a signal without a unit (see *CV on a parameter*), and may be negative.

A curve that contradicts itself cannot be made: points that go back in time, or an exponential way between two points through zero. **Refused** when sent, with the reason: unknown parameters, another unit, numbers outside the range. If the base stands at zero, or on the other side of it, when an exponential way begins, the way is linear and a condition says so.

### CV on a parameter

An edge that carries CV can lead to any parameter that is a number, a time or a rate. The graph says which of two ways it acts:

| Way | Units | Effect |
|---|---|---|
| Replaces | The unit of the parameter | The base has no effect while the edge exists |
| Moves around | The unit that the parameter is moved by, or none | Added to the base, in that unit |

For a signal without a unit, the gain of its edge is the depth, in the unit by which the parameter is moved. So the depth can be automated as every gain. A sum of several signals takes a mix node.

When an edge comes, goes or changes the way it acts, the value fades from one result to the other in the time that edits take, about 10 ms, and in the unit in which the parameter moves: a frequency by semitones. The gain of the edge does not fade, as that would sweep through the bottom of the range. The base moves on underneath, and shows where it stands by then.

A value that leaves the range stays at its end. This gives no condition, because deep modulation does it all the time.

### What a node gets

For each control step the value at its end and the value before, already within the range. For a parameter that stands still the node can ask whether it does, and skip the work of following it. Values never arrive between control steps: a time inside a step shows in the value at the end of that step. So a curve that ends within a step has its last value there, and a whole number, a choice or a switch has its new one. If a step is cut into stretches, the straight line goes on through them. What needs audio rate is an audio input.

A node that joins the graph starts at the value that its base and its CV give together, not at the base alone. Decibels can be silent, and no straight line leads there. So a node turns the value before and the present one into ratios first and moves between those.

### Nodes for CV

| Node | What it does |
|---|---|
| Slow oscillator | The usual waves and random steps, from -1 to 1, with a rate in hertz or in quarter notes. In quarter notes it can also follow the bars: its phase then comes from the position in the music, and is right after every jump. While the length itself moves, the phase goes on by the rate, and returns to the bars when the length stands still. Notes can restart it |
| Envelope | Started by notes: delay, attack, hold, decay, sustain, release, from 0 to 1 |
| Follower | The mean level or the peaks of a sound in any layout, by its loudest channel, in decibels, with attack and release |
| Constant, mix | In one unit, which is a setting |
| Conversion | Hertz and semitones, decibels and ratio, seconds and quarter notes; a plain number into any unit and back, by a scale and an offset. Silence counts as -300 dB on the way into a plain number |
| Audio into CV, CV into audio | The sample at the end of a step; the straight line between steps |

A follower whose setting or layout changes is another node, and [goes on](03-graph.md#what-a-new-node-takes-over) from the level of the old one if that is higher. The others have no such setting, and are exchanged only where nodes change places. Then an oscillator that does not follow the bars begins its cycle anew, and an envelope ends with its notes.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Movements start where the base stands | Curves that carry their first value | A curve that arrives while another one plays never jumps |
| The points of a late curve keep their times | The whole curve moves back | What is drawn on a timeline stays in time with the music |
| No hidden smoothing | A smoothing time for each parameter | An application knows whether a hand moves a knob or a sequence sets a step. A fixed time is wrong for one of them |
| Frequencies are moved by semitones, times by octaves | By hertz or seconds, or by a share of the range | Equal steps sound equal everywhere, and no signal can make a time negative |
| Descriptions for given settings | One description for each type | An echo that was made for two seconds shows a knob for two seconds |
| Steps are suggested | Values are rounded to them; no word about steps | A slow fade in steps of 0.1 dB is a staircase that can be heard, and a late echo or five in the time of four would be impossible. The author of a node knows which step makes sense, an application would have to guess |
| One parameter for a time, in either unit | Two parameters and a switch | One knob, and no value that does nothing. Every node with times gets it from the core |
| Data as a kind of setting | Data as edges, or past the graph | A graph stays plain and names all it needs, and large data is not copied |
| The depth is the gain of the edge | A depth beside the gain | Two numbers that multiply each other would do one job |
| Units as a list in the core | Units that nodes add | Edges between nodes of different authors only fit if they share the units |
| Values outside the range are refused when sent and held when they come from CV | One rule for both | A wrong number that was sent is a mistake. CV beyond the end is normal |
| The graph holds first values only | Every value as an edit of the graph | A knob would prepare a schedule for each movement |

Smaller choices: [decisions file](04-parameters-and-cv.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `unit.rs` | Which units fit; a wrong unit in a node does not compile | 95% |
| `parameter.rs` | Descriptions of all kinds; what is refused | 95% |
| `curve.rs` | Each shape against its formula and at both ends; random curves are the same however they are cut; refusals | 95% |
| `live.rs` | Base, both ways of CV, range, all together; a value that stands still says so | 95% |
| `control/` | Each node against its known output, and the conformance tests | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| A program lists every parameter of every registered node and sets each to its lowest and highest value while the node plays | Descriptions, range |
| Random values and curves for the same parameter, one ending the other, at random block sizes and with a snapshot in between | Curves, one result |
| A slow oscillator moves a cutoff and the time of an echo by an octave; the ends are measured at three bases | Units of movement, depth |
| A replacing edge comes and goes while a curve runs underneath | Fades of CV |
| A setting changes during a curve | What a node keeps |
| A curve on the gain of a send while the depth of another edge moves | Gains as parameters |
| 100 stereo filters with 20 parameters each that stand still are less than 20% slower than the same filters without parameters | Cost |

Nothing is faked.

## Build order

1. Units, descriptions, data and values without CV.
2. Curves.
3. CV on parameters, and curves on the gains of edges.
4. The nodes for CV.

## Out of scope

- Drawing controls. The descriptions are enough to do it.
- Connecting knobs of a device to parameters, which belongs to the application.
- Parameters of single notes. Pitch, pressure and timbre of a note are part of the note signal.

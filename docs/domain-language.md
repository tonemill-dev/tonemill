# Domain language of Tonemill

## Bounce
Rendering any output of a node to a file: audio, CV or notes.

## Chance
Numbers without a pattern that come out the same each time. They follow from the seed, the id of a node, and the name that the node gives to what it needs a number for.
**Not:** a random number, which is another one each time.

## Clock
The time of a session, which starts at zero and only moves forward.
**Not:** the transport, which can stand still and jump.

## Condition
Something the core reports about its graph or its speed, such as a loop that costs much or a block that took too long. It never stops playback.
**Not:** an error, with which the core refuses something.

## Control step
The time between two values of a CV signal: 32 samples at 48 kHz unless the application chooses otherwise.

## Curve
A change of a parameter, or of the gain of an edge, over time, made of segments with a shape, such as linear or exponential.

## CV
A signal that steers a parameter, with a unit, one value for every control step and a straight line between them.
**Not:** audio, which has a value for every sample.

## Data
Something large that nodes only read, such as a recorded sound, handed over once and named by its id.

## Echo line
One of the delays in a reverb that feed each other, so that their echoes make up a room.
**Not:** a single echo, of which each line makes very many.

## Edge
The way from an output of one node to an input of another, with a gain.

## False tone
Something in the sound that no part of it was meant to add, above all what folds back at Nyquist.

## Flick
A 705,600,000th of a second, the unit of time of the core. The common sample rates all divide it evenly.

## Group
A graph that is used as one node, with chosen inputs, outputs and parameters.

## Lag

By how many samples a node hears the music later than the clock, because of the latency before it.

## Latency

How much later a node gives its sound than it hears it. A node declares that in samples. The core lines up all paths, so all sinks have one latency, which it reports as a time. **Not:** the lag of a node, which comes from what is before it.

## Layout
The channels that sound is made of, such as stereo or 5.1. A node takes the one that reaches it.
**Not:** the arrangement of something on a screen.

## Loop delay
The node through which a graph may lead back into itself. It delays by one sample or more.
**Not:** an echo, whose feedback stays inside the node.

## Neutral
The values at which a node gives its input back unchanged.

## Node
One unit of the graph, such as an instrument, an effect, a mix or a sink. It has inputs and outputs.

## Note value
A length in the music as a fraction of a whole note, such as an eighth, also dotted or as a triplet.

## Parameter
A number, time, rate, choice or switch of a node that can change at any time. A time and a rate are sent on the clock or in the music: in seconds or hertz, or in quarter notes.
**Not:** a setting.

## Preset
Ready values for a node, with a permanent id, and a name, a category and a sentence for people, as a place to start from. A graph holds a copy of them, and nothing of the preset.
**Not:** the defaults of a node type, or a saved graph.

## Quality profile
Named settings that trade fidelity for speed, such as how far nodes oversample. Draft and render are built in.

## Seed
The number that an application gives to a core, and from which all chance in it follows.

## Setting
What is fixed when a node is created, such as the longest time of an echo. Changing it replaces the node.

## Sink
A node through which sound leaves the graph, for example to the speakers.

## Snapshot
A complete copy of the state of the core at one moment, from which it continues.

## Source
A node through which sound enters the graph, for example from a microphone.

## Stretch
The samples that a node computes in one go: a control step, or a part of one.

## Tap
Reading any output of a node beside the graph, for a meter or a file.

## Transport
The tempo, the meter and the position in bars and beats at one moment.
**Not:** the play and pause controls.

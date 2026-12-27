# Effects

- **Status:** Draft
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

A mix needs a small set of effects that are good enough to finish music with. They have to sound the same at 44.1 and at 192 kHz, take any layout, and leave nothing in the sound that does not belong there. An effect that computes at a fixed inner rate, or in steps that suit one block size, cannot do that.

**Goals.** Six effects that each cover one need fully. One oversampler for everything that bends a wave. Measured promises on what each does to the sound.

**Done when**

- Each effect passes the conformance tests at rates from 8 to 192 kHz, in mono, stereo and 5.1.
- With the profile *render*, false tones below 0.9 of Nyquist stay below -90 dB at the levels given here.
- A peak that a limiter lets through is at most 0.1 dB above its ceiling, also between samples.
- The equalizer has the same curve at every rate, to 0.5 dB up to 0.9 of the Nyquist frequency of 44.1 kHz.
- The owner has listened to each of them.

## Approach

![Tools and effects](diagrams/06-effects-parts.svg)
(source: diagrams/06-effects-parts.mmd)

**Tools** are ordinary Rust types without knowledge of graphs: the oversampler, filters, a line that delays, a meter for levels, a crossfade. Effects and instruments are made of them, and authors of other nodes can use them.

**The oversampler** raises the rate, lets the node compute, and lowers it again. Its filters delay every frequency by the same whole number of samples, because a path beside it can only be lined up with a delay that is the same for all.

| Profile | Factor | Delay in samples | Cost in stereo, per second of sound | False tones from a sine at full scale into `tanh` |
|---|---|---|---|---|
| Render | 8 | 71 | 1.6 ms | Below -110 dB, driven once; -86 dB at worst, driven four times |
| Draft | 2 | 23 | 0.35 ms | -67 dB at worst, driven once |

The numbers are measured at 48 kHz with sines from 1 to 15 kHz. No factor makes strong distortion of high tones perfectly clean, so every effect names the level at which its promise is tested.

**Six effects.**

| Effect | What it does | Method | Latency |
|---|---|---|---|
| Delay | Echoes: taps with their own time, level and place, feedback through filters, in seconds or in time with the music | One line with taps | None |
| Reverb | Rooms and halls | A network of 32 lines that turn slowly into each other | None |
| Equalizer | Bells, shelves and cuts, each of which can also react to level | One filter with two states for each band | None |
| Compressor | Evens out levels, makes room for another sound, holds a mix together | Mean level, or peaks | None, or a look ahead |
| Saturation | Warmth and distortion | A choice of curves in the oversampler | That of the oversampler |
| Limiter | Keeps peaks below a ceiling | Looks ahead at true peaks | 5 ms |

Beside them are the simple nodes that a graph needs: gain, mix, pan, width, meter, and a pure delay.

## Structure

In `crates/tonemill-nodes/src`:

| File or folder | Responsibility |
|---|---|
| `tools/oversampler.rs` | Raising and lowering the rate, for both profiles |
| `tools/filter.rs` | Filters with two states, and their curves matched to analog ones |
| `tools/line.rs` | Lines that delay, read at whole places or between them |
| `tools/level.rs` | Mean level, peaks, true peaks |
| `basic/` | Gain, mix, pan, width, meter, pure delay |
| `delay.rs`, `reverb.rs`, `equalizer.rs`, `compressor.rs`, `saturation.rs`, `limiter.rs` | One effect each |

## Boundaries and contracts

### What all effects share

- **Layouts.** An effect works in one layout, a setting. Every channel goes through the same treatment, and what depends on level listens to all channels together, so that the image does not move.
- **Mix.** Effects that keep the original sound beside the changed one have a parameter for the share of each. The original is delayed by the latency of the effect, so nothing cancels.
- **Movement.** Every parameter can move while sound plays without a click or a step that can be heard.
- **Rest.** An effect says how long it rings, and rests once it has.
- **Stretches.** An effect computes any number of samples up to a control step, and the number does not change its result.

### Delay

The number of taps and the longest time are settings. Each tap has a time, a level and a place between left and right. The feedback leads through a low cut, a high cut and a saturation that may be zero. A feedback above 1 is allowed up to 1.1, where the saturation keeps it from growing without end.

Times are seconds or quarter notes, by a setting. With quarter notes the length follows the tempo.

When a time changes, the parameter *change* decides how: **fade** plays the old and the new place and fades from one to the other, by default within 50 ms. **Bend** moves the place like a tape, so that the pitch slides. While it bends, what would fold back above Nyquist is filtered out first.

A time that goes beyond the longest one is held there.

### Reverb

Parameters: size, the time in which lows, mids and highs decay, damping of what enters, pre-delay, movement, width and mix. The decay times are true at every rate and size. In a layout with more channels, every channel gets its own mixture of the same lines, so that no two are alike.

### Equalizer

The number of bands is a setting, and every band can be a bell, a shelf or a cut with 12 or 24 dB for each octave. Frequency, gain and width take CV. A band can react to level: above a threshold its gain moves by a ratio, driven by the band itself or by the input for other sound. A sum of the original and an equalized sound does not cancel more than with an analog one.

### Compressor

Threshold, ratio, knee, attack, release, make-up gain, look ahead and mix. It listens to its own sound or to a second input, with a low cut in front of the ear only. The parameter *listens to* chooses the mean level, which stays clean without oversampling, or peaks, which it finds in the oversampler. A second, slower stage can be added, which holds a whole mix together. The gain has a value for every sample, and is also given out as CV for meters or for other nodes.

### Saturation

Drive, a choice of curves, an offset for even harmonics, a tone control before and after, and a level that is kept as the drive rises, if wanted.

### Limiter

Ceiling, release, and the look ahead as a setting. It finds peaks between the samples in the oversampler, but the sound itself only gets a smooth gain, so nothing is lost while it does nothing.

## Critical procedures

**A true-peak limiter** (protects the ceiling). The gain that each sample needs is found at four times the rate. The lowest gain within the look ahead is held, and then smoothed over the same time, so the gain is always down before the peak arrives. Only then is it applied, at the rate of the session.

**Reading a line between two places** (protects highs in feedback). Every repeat loses again what the reading loses. So taps that stand still read at whole places, and moving ones with 32 points. Reading with two or four points lost 2.5 to 5 dB at 15 kHz for each repeat and is not used.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Filters with constant delay in the oversampler | Filters that feed back, with 4 to 22 samples of delay | They were no faster in stereo, and a path beside them cancelled only to -26 dB |
| 8 times for *render* | 4 or 16 times | At 4 times strong drive leaves -46 dB. 16 times doubles the cost for sound that few will notice |
| A mean level by default in the compressor | Peaks | False tones at -85 dB without any oversampling, and closer to how loud something seems |
| A network of lines for the reverb | Convolution with recorded rooms | Its parameters can move, and it needs no files. A convolution can be added |
| One delay for echoes, long and short | Several, by length | The memory follows from the longest time |
| Six effects | More from the start | Chorus, flanger, phaser, gate and de-esser can largely be built from these with CV, and prove nothing more about the core |

Smaller choices: [decisions file](06-effects.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `tools/oversampler.rs` | Curve, rejection and delay of each profile against their numbers; whole and cut stretches agree | 95% |
| `tools/filter.rs` | Curves against the analog formula at all rates; fast movement stays stable | 95% |
| `tools/line.rs` | Places, movement, highest time, false tones while bending | 95% |
| `tools/level.rs` | Known signals, true peaks between samples | 95% |
| `basic/` | Exact results | 95% |
| Each effect | Its promises above, at three rates and in three layouts; every parameter at its ends; random movement | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| The conformance tests on every node | All shared rules |
| False tones of every effect with the test tones and levels named here | Nyquist |
| A drum loop, a chord and noise through each effect at 44.1, 48, 96 and 192 kHz, compared by spectrum and level | Every rate |
| All six in a chain with all parameters under random CV for a minute | No click, no value that is not a number |
| Cost of each effect, against the version before | Speed |

Nothing is faked.

**Manual.** The owner listens to each effect on a drum loop, a chord and a whole mix.

## Build order

1. The simple nodes and the lines, which the graph needs early.
2. The reverb and the compressor, for the early slice.
3. The oversampler, saturation and limiter.
4. The equalizer.
5. The delay with all its modes.

## Out of scope

- Convolution, chorus, flanger, phaser, gate, pitch shift. The tools leave room for them.
- Models of particular devices.
- Loudness by a standard such as LUFS. It is a meter that can be added.

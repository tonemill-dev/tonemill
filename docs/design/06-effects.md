# Effects

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

A mix needs a small set of effects that are good enough to finish music with. They have to sound the same at 44.1 and at 192 kHz, take any layout, and leave nothing in the sound that does not belong there. An effect that computes at a fixed inner rate, or in steps that suit one block size, cannot do that.

**Goals.** Seven effects that each cover one need fully. One oversampler for everything that bends a wave. Measured promises on what each does to the sound.

**Done when**

- Each effect passes the conformance tests at rates from 8 to 192 kHz, in mono, stereo and 5.1.
- An effect at its neutral values gives back exactly the samples that it received, delayed by its latency.
- With the profile *render*, false tones stay below the limits given here.
- In *render*, a peak that a limiter lets through is at most 0.05 dB above its ceiling, also between samples, for sound below 0.9 of Nyquist.
- Bells and shelves have the curves of their analog models at rates from 44.1 kHz on, to 0.5 dB up to 20 kHz, for a Q up to 2.
- The owner has listened to each of them.

## Approach

![Tools and effects](diagrams/06-effects-parts.svg)
(source: diagrams/06-effects-parts.mmd)

**Tools** are ordinary Rust types without knowledge of graphs: the oversampler, filters, a line that delays, and a meter for levels. Effects and instruments are made of them, and authors of other nodes can use them.

**The oversampler** raises the rate, lets the node compute, and lowers it again. Both ways can be used alone. Its filters delay every frequency by the same whole number of samples, because a path beside it can only be lined up with a delay that is the same for all. Where no other path carries the same sound, as inside an instrument, it can use filters with minimum phase instead. They report no latency.

| Profile | Factor for saturation | Delay in samples | Cost of a saturation | False tones from sines at full scale |
|---|---|---|---|---|
| Render | 32 | 89 | About three times that in *draft* | -104 dB at worst, driven 16 times |
| Draft | 4 | 69 | About that of a compressor | -93 dB at worst, driven once |

The false tones are measured at 48 kHz, and the worst case at 44.1 kHz, with sines up to 20 kHz. Uses that need less take a lower factor.

**Only the change is oversampled.** A saturation sends the difference between what comes out of the curve and what came in through the filters, and adds it to the original, which is only delayed. So what is not changed passes untouched. Above the range of the filters, from 0.907 of Nyquist, sound passes more and more as it came, whatever the drive.

**Seven effects.**

| Effect | What it does | Method | Latency |
|---|---|---|---|
| Delay | Echoes: taps with their own time, level and place, feedback through filters, in seconds or in time with the music | One line with taps | None |
| Reverb | Rooms and halls | A network of 32 lines that turn slowly into each other, or 16 in *draft* | None |
| Equalizer | Bells, shelves and cuts, each of which can also react to level | One filter with two states for each band | None |
| Compressor | Evens out levels, makes room for another sound, holds a mix together | Mean level, or peaks | None, or its look ahead; with peaks also the delay of finding them |
| Saturation | Warmth and distortion | A choice of curves in the oversampler | That of the oversampler |
| Limiter | Keeps peaks below a ceiling | Looks ahead at true peaks | Its look ahead, 5 ms by default, and the delay of finding the peaks |
| Resonators | Lets held notes ring out of any sound: noise becomes a wind harp, drums play chords | Narrow resonances for each note, held down to what comes in near their pitch | None |

Beside them are the simple nodes that a graph needs: gain, mix, pan, width, multiply, meter, and a pure delay.

## Structure

In `crates/tonemill-nodes/src`:

| File or folder | Responsibility |
|---|---|
| `tools/oversampler.rs` | Raising and lowering the rate, for both profiles |
| `tools/filter.rs` | Filters with two states, and their curves matched to analog ones |
| `tools/saturation.rs` | The default curve, with its mean between two samples |
| `tools/line.rs` | Lines that delay, read at whole places or between them |
| `tools/level.rs` | Mean level, peaks, true peaks |
| `basic/` | Gain, mix, pan, width, multiply, meter, pure delay |
| `delay.rs`, `reverb.rs`, `equalizer.rs`, `compressor.rs`, `saturation.rs`, `limiter.rs`, `resonators.rs` | One effect each |
| `dynamics.rs` | What the compressor and a reacting band share: threshold, ratio, knee, attack and release |
| `common.rs` | What the nodes share: names, layouts, the delayed original |

## Boundaries and contracts

### What all effects share

- **Layouts.** An effect works in the layout that reaches it, as the table below says. Every channel goes through the same treatment, and what depends on level follows the loudest channel, so that the image does not move and the same sound reads the same in mono and in stereo. Channels for low effects do not count for that, also in a sidechain, so an explosion there does not thin out the front. The limiter goes by all channels.

  | Supports | Nodes |
  |---|---|
  | Every layout, each channel alone | Gain, mix, multiply, meter, pure delay, saturation, equalizer, compressor, limiter, resonators |
  | Every layout, with channels that share one room | Reverb. It knows nothing of positions. A room in which each sound has its place is a node of its own, for later |
  | Mono and stereo | Pan, whose output is stereo; delay, with the setting *output layout* |
  | Stereo | Width |
  | What their setting says | Convert, split, combine |

- **Neutral.** At its neutral values an effect gives exactly the samples that it received, delayed by its latency. Neutral are: a mix of only the original, bands at 0 dB, a compressor without reduction and make-up gain, a limiter below its ceiling, a saturation without drive, bias and tilt (with the curve that cuts hard, for sound below full scale), a gain of 0 dB, an unchanged width, a pan in the centre with its default law.
- **State** is *exact* in every effect and every simple node.
- **Bands and taps** have parameters of their own, addressed by name and place, as many as the setting for their number says.
- **Mix.** Effects that keep the original sound beside the changed one have a parameter for the share of each. The original is delayed by the latency of the effect, so nothing cancels.
- **Movement.** Every parameter can move while sound plays without a click or a step that can be heard.
- **Presets.** Each effect but the resonators lists some, as [Instruments](07-instruments.md) describes, with a category that says what they are for. Those of the reverb and the delay give only the effect, for a send, but for the category *insert*.
- **Rest.** An effect says how long it rings, and rests once it has. All tools with memory share one interface: at the end of each control step they set to zero what is below -300 dB or no number, and say whether they are silent. So one bad sample cannot spoil an effect for good. Whatever numbers come in, numbers come out: a result beyond the largest one is held there.
- **Exchange.** An effect whose setting or layout changes is another node, and so is one that changes places. If it follows a level it [goes on](03-graph.md#what-a-new-node-takes-over) from that of the old one, and otherwise it begins anew:

  | Effect | What it takes over, or why nothing |
  |---|---|
  | Compressor | The mean level if both find one, and the reduction in decibels, each time the higher one. What the slow stage holds of the reduction comes with it |
  | Equalizer | The reaction of each band with the same number, the stronger one. The level itself is found again within milliseconds |
  | Limiter | The gain and that of the slow stage, each time the lower one. So the ceiling holds during the fade as well if the look ahead is about 5 ms or longer. With a shorter one, a stroke that begins within the fade can pass it by some decibels: the gain is taken over once for each control step, and the peak is through before |
  | Meter | The peak and the mean level, each time the higher one |
  | Gain, pan, width, mix, convert, split, combine | They remember nothing. Their parameters move in the core, which hands them over for every node |
  | Filters, in the equalizer and elsewhere | They hear the sound fade in, and most have found it again within milliseconds. A low and narrow band needs some hundred milliseconds, in which it does less than it should |
  | A band, a time or a mix that is on its way to a parameter | The new one begins at the goal, and fades in there |
  | Saturation, multiply | The oversampler forgets within a millisecond. The constant part that a bias adds is found again below 5 Hz, which nobody hears |
  | Delay, *pure delay*, reverb | What rings in them is sound, and fades out. The movement of a reverb belongs to that and begins anew |
  | Resonators | Notes end with the node that has heard them, as in an instrument |

- **Stretches.** An effect computes any number of samples up to a control step, and the number does not change its result.

**False tones** in *render*, below 0.9 of Nyquist:

| Effect | Tested with | Limit |
|---|---|---|
| Saturation, its default curve | Sines at full scale up to 20 kHz, driven up to 16 times | -100 dB |
| Compressor | The same sines, steady and in bursts, ratio 4, attack from 1 ms | -100 dB |
| Limiter | The same, while it limits | -90 dB for steady tones; -100 dB in bursts |
| Delay | A sine of 10 kHz while the time bends | -90 dB |
| Reverb, equalizer | The same sines, with values that stand still | -100 dB, to be confirmed by measuring |
| Equalizer | A bell of Q 2 and 12 dB that swings over an octave, once and five times a second | -115 and -80 dB |

In bursts, what lies within 1 kHz of the tone does not count, because it belongs to the movement of the gain. The limiter leaves up to -79 dB there.

Harder curves of the saturation promise no limit. Their measured figures stand in the documentation.

### Simple nodes

| Node | Promise |
|---|---|
| Gain | In decibels, down to silence |
| Mix | Adds its inputs. The level of each is the gain of its edge |
| Pan | Mono sound keeps its power and is unchanged in the centre, so it gains 3 dB at a side. This default law is called *-3 dB compensated*. Others, with 3, 4.5 or 6 dB less in the centre, are a setting. Stereo sound gets a balance. The output is stereo |
| Width | From mono, through unchanged, to twice the difference between left and right |
| Convert | Brings a larger layout into stereo or mono, by the rule in [Time and signals](02-time-and-signals.md) |
| Split | One output for each channel, named after it. With the setting *pairs*, one stereo output for each pair, and mono for all other channels |
| Combine | The way back, with inputs of the same names and the same setting *pairs*. What is not connected is silent |
| Multiply | One sound by another, for modulation that is too fast for CV. The second one is mono, for all channels, or in the layout of the first. It has the latency of the oversampler |
| Meter | Passes sound on unchanged, and gives peak and mean level as CV in decibels |
| Pure delay | Its time is meant, so it is not reported as latency. In quarter notes it fades from one time to the next while the tempo moves. The delay with echoes glides |

### Delay

The number of taps and the longest time are settings. Each tap has a time, a level and a place between left and right. The tap with the longest time also sets the rhythm of the repeats, whether it is heard or not, so switching a tap off changes nothing else. One switch sends the echoes from side to side, and the parameter *ping-pong width* says how far, from the middle to the very sides, where it begins. Echoes that sound already move along and keep their power. Only those from before the switch are still on both sides, which a narrow width adds up, so they can get louder or cancel. The *output layout* is that of the input unless the setting says stereo, so mono sound can have echoes on both sides. Then the delay works in stereo from the start, and keeps its echoes when a stereo sound follows a mono one.

The feedback leads through a low cut, a high cut and a saturation, all of them off at first. They act on the repeats, and the first echo passes them by. A feedback above 1 is allowed up to 1.25. There the loop always saturates, even if the parameter for it stands at zero, so that the echoes grow and then rest at about -6 dB. This sets in without a jump.

The loop reads earlier by the delay of the oversampler, so that repeats come at their exact time. While it saturates, a repeat cannot be shorter than that delay and one step together, 2.5 ms at 48 kHz in *render*. The saturating loop also takes out what lies below 2 Hz, because an offset would grow with every repeat. Without saturation the oversampler is not in the loop, and repeats lose nothing.

Times are seconds or quarter notes, which can change while it plays.

When a time changes, the parameter *time change* decides how: **fade** plays the old and the new place and fades from one to the other, by default within 50 ms. One fade runs at a time, and the next one goes to the latest time. Only leaps fade. A time that drifts, as when the tempo rises slowly, is followed without fades, because every fade costs highs, and a loop adds them up. **Bend** moves the place like a tape, so that the pitch slides. While it bends, what would fold back above Nyquist is filtered out first, so sound above 0.8 of Nyquist gets quieter then.

A time that goes beyond the longest one is held there.

### Reverb

Parameters: size, the decay time, how much longer or shorter lows and highs decay and where they begin, a low cut and a high cut for what enters, pre-delay, movement, width and mix. The decay times are true at every rate and size, within about 7%. Close to where the highs begin, the decay passes gently from one time to the other.

- In a layout with more channels, every channel gets its own mixture of the same lines, so that no two are alike. The channel for low effects neither feeds the room nor hears it.
- The lines move, so that long tails do not ring. The longer the decay, the slower they move, because every turn spreads the pitch of a note a little further.
- There are no separate early reflections. The original sound tells where something stands.
- A new size or pre-delay arrives within 0.4 seconds, without a slide in pitch.
- Below a size of 0.3, decays of more than about 1.5 seconds have a colour of their own.
- A room is equally loud at every decay time.
- *Draft* has half as many lines, which are longer on average. Everything else is the same, so it costs little more than half as much. What people set by ear in it holds in *render*: a room is as loud, decays in the same times, and its echoes are nearly as dense from the start. It rings a little more unevenly, most of all in small rooms with long decays, and answers up to a tenth later. The two are not the same sound sample for sample. The setting *echo lines* follows the quality unless somebody fixes the number at 16, 32 or 64.

The reverb and the saturation are the most expensive of the effects. The cost of the reverb follows the number of lines, and hardly depends on the values of its parameters. While its size or its decay moves, it costs more.

### Equalizer

The number of bands is a setting, and every band can be a bell, a shelf or a cut with 12 or 24 dB for each octave. Frequency, gain and width take CV. Bells and cuts have a Q up to 10, shelves up to 2. All follow their analog models to 0.5 dB up to 20 kHz where they let more than -24 dB through, for a Q from 0.3 to 2 and gains up to 18 dB. Cuts with 24 dB are two filters whose errors add up. They aim for about 0.5 dB as well, and miss it slightly in a few places. Up to a Q of 10, bells miss by up to 1.6 dB and low cuts by up to 3.2 dB. Up to Nyquist no curve rises more than 0.5 dB above the highest point of its model, for a Q up to 2. Both profiles use the same curves. While a band moves, its curve stays between those of the two ends of the step. When its frequency, Q or kind leaps, the band gets there within 50 ms, or 200 ms at a Q of 10, and the leap adds no more than -50 dBFS above 4 kHz to a pad or a bass. A changed kind fades in beside the one before. A band can react to level: above a threshold its gain moves by a ratio, driven by the band itself or by the input for other sound, and by no more than the *range* of the band. A reaction can lead a gain beyond 18 dB, up to 36 dB, where a narrow bell near 20 kHz misses its model by up to 2.5 dB at 44.1 kHz. Their level is found as in the compressor, but stands still for tones from 20 Hz up. What a reaction adds to a single tone stays below -65 dB at the attack and release that a band begins with, and below -40 dB at the shortest. Tones that sound together get more. A sum of the original and an equalized sound is at most 0.7 dB weaker than with an analog one.

### Compressor

Threshold, ratio, knee, attack, release, make-up gain and mix, and the look ahead as a setting. It listens to its own sound or to a second input, with a low cut in front of the ear only. The setting *detector* chooses the mean level, or peaks, which it finds at twice the rate and without ripple as well. A second, slower stage can be added, which holds a whole mix together. The gain has a value for every sample. Its value at the end of each control step is also given out as CV, in decibels and without the make-up gain, as a meter for gain reduction shows it.

### Saturation

Drive, a choice of curves, a bias for even harmonics, a tilt of the tone before and after, a mix with the original, and a level that is kept as the drive rises, if wanted. One of the curves cuts hard, exactly at full scale when the level is not kept.

### Limiter

Ceiling, release, and the look ahead as a setting. A slow stage can be added, as in the compressor. It keeps the gain down between dense peaks, so that the sound does not dip at each of them, and lets go once a loud passage is over. A short single peak still goes with the release. It gives out its gain as CV like the compressor. It finds peaks between the samples in the oversampler, but the sound itself only gets a smooth gain. Sound above 0.9 of Nyquist can pass the ceiling: noise clipped up to Nyquist by 1.5 dB. In *draft* the promise is 0.1 dB.

### Resonators

Parameters: decay, release, how much of the octaves and of the fifth rings along, brightness, width and mix. The number of voices is a setting, and notes give way as in [Instruments](07-instruments.md). A held note opens resonances at its pitch, its octaves and its fifth, which ring out by the decay once nothing comes in. After its end a note hears nothing more and falls by the release. A channel for low effects does not ring.

- Each resonance is held down to what comes in near its pitch, by as much in all channels. So a steady tone comes out about equally loud at every decay: about 10 dB louder than it went in when it is in tune, and little less when it is slightly out of tune.
- White noise comes out quieter, because little of it is near a pitch, and the longer the decay the less: by about 20 dB for a note in the middle at a decay of 3 seconds. Where nothing but noise goes in, a gain behind the node makes up the level.
- A chord is about as loud as its loudest note. Notes that share a resonance add up there.
- A louder sound with partials within a few semitones of a note lifts it, as a bass does with a low chord, by some 8 dB. Low notes react to a wider range. While such a sound goes on, a tone that has stopped falls more slowly than by the decay.
- At decays below about 0.3 seconds, tones that lie close together get rough.

## Critical procedures

**A true-peak limiter** (protects the ceiling). The gain that each sample needs is found at eight times the rate, in *draft* at four times, and a parabola through three points finds the crest between them. The lowest gain within the look ahead is held, and then smoothed over the same time, so the gain is always down before the peak arrives. Only then is it applied, at the rate of the session.

**A level without ripple** (protects against false tones, and the bass). The square of a tone swings at twice its frequency, and a gain that follows it bends the tone. So the sound and a copy turned by a quarter of a cycle are squared and added: a steady tone then has a steady level. The turned copy is only listened to. It brings the third harmonic of a bass between 50 and 100 Hz from -54 to -117 dB, which no oversampling does. But the copy of a low tone comes late. So the plain square counts too where it is higher, at 0.65 of its size. The level of a tone of 30, 60 or 100 Hz then reaches 63% after 8, 7 and 9 ms, and that of 1 kHz after 5 ms. It stands still from 30 Hz up. *Draft* does the same, because people set a compressor by ear while they listen in *draft*.

**A saturation without steps** (protects against false tones). Each sample gets the mean of the curve between the sample before and the present one, which has an exact formula for the default curve. Two such means are averaged, so that their delay is a whole raised sample, and the straight sound is delayed to match. Half a sample of difference would let loud highs through, by 1.2 dB at 20 kHz. That gains about 30 dB at the highest drive and takes no more time than the plain curve.

**Reading a line between two places** (protects highs in feedback). Every repeat loses again what the reading loses. So taps that stand still read at whole places, and moving ones with 32 points. Reading with two or four points lost 2.5 to 5 dB at 15 kHz for each repeat and is not used.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Filters with constant delay in the oversampler for effects | Filters that feed back, with 4 to 22 samples of delay | They were no faster in stereo, and a path beside them cancelled only to -26 dB |
| 32 times for *render*, with the mean of the curve | 8 or 16 times, without it | Sines up to 20 kHz driven 16 times leave -28 dB at 8 times and -44 dB at 16 |
| Only the change is oversampled | The whole sound | The filters take away what lies above their range, also where nothing is bent |
| A level from the sound and its turned copy | The mean of the squares alone; a gain in the oversampler | -117 dB instead of -85, and no latency. An oversampler would leave the distortion of the bass |
| A mean level by default in the compressor | Peaks | Closer to how loud something seems, and without latency |
| Equalizer curves fitted to the analog ones | Known formulas | For bells near 20 kHz at 44.1 kHz the usual one misses by up to 12 dB, the best one found by 1.9 dB, the fit by 0.3 dB. The fit takes 0.6 µs, which a moving band can afford at every step |
| A network of lines for the reverb | Convolution with recorded rooms | Its parameters can move, and it needs no files. A convolution can be added |
| 32 lines in *render* and 16 in *draft*, both with a stage in front that spreads each echo | 16 lines for both; fewer lines without that stage; the network at half the rate | With the stage, the beginning is nearly as even with 16 lines as with 32. But they ring at fewer pitches, and so less evenly, which *render* does not accept. Without it, echoes take many times as long to get dense. Half the rate saves less and loses the highs |
| One delay for echoes, long and short | Several, by length | The memory follows from the longest time |
| Seven effects | More from the start | Chorus, flanger, phaser, gate and de-esser can largely be built from these with CV, and prove nothing more about the core |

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
| Drums and a steady tone through each effect that follows a level, while a setting or a layout changes or effects change places, against one that always had the setting | Going on from a level |
| All of them in a chain with all parameters under random CV for a minute | No click, no value that is not a number |
| Cost of each effect, against the version before | Speed |

Nothing is faked.

**Manual.** The owner listens to each effect on a drum loop, a chord and a whole mix.

## Build order

1. The simple nodes and the lines, which the graph needs early.
2. The reverb and the compressor, for the early slice.
3. The oversampler, saturation and limiter.
4. The equalizer.
5. The delay with all its modes.
6. The resonators, which need the voices of the instruments.

## Out of scope

- Convolution, chorus, flanger, phaser, gate, pitch shift. The tools leave room for them.
- Models of particular devices.
- Loudness by a standard such as LUFS. It is a meter that can be added.

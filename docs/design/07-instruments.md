# Instruments

- **Status:** Draft
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

An instrument turns notes into sound. Most of the work is the same in all of them: starting notes at the exact sample, holding many at once, giving up one when there are too many, following a finger that bends or presses. Three instruments that differ as much as possible show whether the core serves them all.

**Goals.** Voices solved once, for these instruments and for those of others. Tones that are clean up to the top of the range at every rate. Three instruments that make music.

**Done when**

- A saw at any pitch from 20 Hz to 10 kHz has no false tone above -100 dB, and all its harmonics up to 0.9 of Nyquist within 1 dB.
- A note starts at the exact sample at every block size, and its attack is the same every time.
- Taking a voice never clicks.
- Each note can bend, press and change its timbre on its own.
- The owner has listened to each of them, and to eight sounds made with them.

## Approach

![Parts](diagrams/07-instruments-parts.svg)
(source: diagrams/07-instruments-parts.mmd)

**Voices.** A shared tool takes the notes of a node and hands them to voices. The instrument says what a voice does with a start, a change and an end, and computes many of them side by side. The tool decides which voice plays which note, and which gives way.

**Tones from tables.** A periodic wave is read from tables that hold exactly the harmonics that fit below Nyquist, six for each octave. The control side computes them once and all voices of all instruments share them. Where a tone is modulated at audio rate, the voice reads them at twice the rate.

**Three instruments.**

| Instrument | Method | Proves |
|---|---|---|
| Synthesizer | Two oscillators and noise, a filter with drive, envelopes, slow oscillators | Tables, voices, glide, the oversampler, audio-rate inputs |
| Struck | Decaying partials, set at the strike: bells, mallets, plucks, a simple piano | Long tails, rest, hundreds of tones at once |
| Drum kit | A sound for each pitch: tuned decay, noise, click | Exact attacks, chance, noise at every rate |

A sound such as "warm pad" is a set of parameter values for one of them, or a group with effects behind it.

## Structure

In `crates/tonemill-nodes/src`:

| File | Responsibility |
|---|---|
| `tools/voices.rs` | Notes to voices: polyphony, mono, legato, glide, giving way |
| `tools/tables.rs` | Tables for waves, and reading them |
| `tools/envelope.rs` | Envelopes |
| `tools/noise.rs` | Noise that has the same strength in each octave at every rate |
| `tools/partials.rs` | Many decaying sines at once |
| `synthesizer.rs`, `struck.rs`, `drums.rs` | One instrument each |

## Boundaries and contracts

### Voices

**Modes.** *Poly* plays every note. *Mono* plays one: a new note takes over with a new attack. *Legato* is mono without a new attack while notes overlap. In the last two, the note before returns when the newer one ends and it is still held.

**Giving way.** The number of voices is a setting. When all are busy, the note that gives way is, in this order: the quietest of those that were released, then the oldest that is held, but never the lowest one that is held as long as another can go. It fades within 5 ms on a spare voice while the new one starts at its exact sample.

**Glide** has a time, either for each step or for each octave, and applies to notes that overlap, or to all.

**Changes of a note** reach the voice of that note in the control step in which they apply. Every instrument says what pressure and timbre do in it, and pitch always bends.

**Restarting.** The phase of a tone at the start of a note is either fixed, so that each attack is the same, or by chance, so that chords spread. Chance follows from the seed, the node and the id of the note.

### Tones

- The highest harmonic lies below Nyquist at the highest pitch that the voice reaches in the control step.
- Harmonics that leave or enter while the pitch moves do so by a fade.
- Tables depend on the wave and not on the rate or the node, are not part of a snapshot, and are computed again when a core starts.
- Waves are saw, pulse with a width that can move, triangle, sine, and any single cycle that an application gives as harmonics.

### Synthesizer

Two oscillators with waves, detune, level and up to nine voices in unison each; a ring of one by the other and frequency modulation of one by the other; noise; a filter with low, band and high pass at 12 or 24 dB, resonance up to its own tone, and drive in the oversampler; one envelope for level, one for the filter and pitch; two slow oscillators that can follow the tempo. An audio input modulates the frequency of all voices.

Unison spreads voices between left and right so that the sum in mono keeps its level within 1.5 dB.

### Struck

A set of partials with their ratio, level and decay, from a choice of materials or given by the application. Hardness of the strike, place of the strike, damping when released, stretch of the tuning, and noise of the strike. Velocity changes brightness as well as level.

### Drum kit

The sounds and the pitches that play them are settings, with a standard kit in the order of General MIDI. Each sound has tuning, decay, tone, noise, level and place. Sounds in the same choke group end each other, as an open and a closed hi-hat do. Repeated notes differ slightly by chance, and how much is a parameter.

## Critical procedures

**Taking a voice** (protects exact attacks without clicks).

1. The voice that gives way is moved to a spare place, with its state.
2. There it fades to silence within 5 ms. Its note is over and hears nothing more.
3. The new note starts in the free place at its own sample, not after the fade.
4. If all spare places are busy, the quietest of the fading voices ends at once.

**Choosing a table** (protects against false tones). The table is chosen by the highest pitch within the stretch, bends and modulation included, before the stretch is computed. Two neighbouring tables fade into each other, so a moving pitch never jumps from one to the next.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Six tables for each octave | One for each octave; steps repaired by short curves | One table loses the harmonics above a third of Nyquist. Repair with few points leaves false tones at -23 to -60 dB, and the longer kind may be covered by a patent |
| Tables at twice the rate for modulation | Four times; the shared oversampler for the whole voice | Below -107 dB in every case that was measured, and more brings nothing |
| Voices as a tool | Voices in the core | Nodes of others may have none, or their own |
| Three instruments | One for each kind of sound | A kind of sound is a set of values. More types prove nothing more about the core |
| Partials for struck sounds | Physical models with loops | Every partial can be placed and never folds back. Models with loops can be built as graphs |

Smaller choices: [decisions file](07-instruments.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `tools/voices.rs` | Each mode with known melodies; random notes: never more voices than allowed, no note left hanging; the order of giving way | 95% |
| `tools/tables.rs` | Every harmonic against its formula, at pitches and rates chosen at random | 95% |
| `tools/envelope.rs` | Shapes, ends, a release in every part | 95% |
| `tools/noise.rs` | Strength in each octave at every rate; the same chance gives the same noise | 95% |
| `tools/partials.rs` | Pitch and decay over a minute, in both sample types | 95% |
| Each instrument | Its parameters at their ends, its modes, notes with changes | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| The conformance tests on every instrument, with random notes and changes | All shared rules |
| False tones and missing harmonics over the whole range, with bends, unison and modulation | Clean tones |
| The same notes at five block sizes and with a snapshot in the middle of a taken voice | Exact attacks, exact state |
| A thousand notes at once | Giving way, cost stays bounded |
| Eight sounds in mono against stereo | Unison |

Nothing is faked.

**Manual.** The owner plays and listens to eight sounds: bass, pad, lead, pluck, bell, piano, organ, drums.

## Build order

1. Voices, tables, envelopes, and the synthesizer with one oscillator, for the early slice.
2. The whole synthesizer.
3. The struck instrument.
4. The drum kit.
5. Eight sounds, which the example uses.

## Out of scope

- Playing recorded samples. It needs files and memory that loads while playing, and gets a design of its own.
- Banks of sounds and a format for them.
- Arpeggios and other nodes that make notes from notes, beyond transposing and repeating.

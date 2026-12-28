# Instruments: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Tables have 16 points for each harmonic, at least 4,096, and are read with four points | design | Worst false tone at -126 dB. With 8 points it is -101 dB |
| 2 | Tables take 0.37 MB for each wave at 48 kHz, for all built-in waves | design | A change of the wave never waits |
| 3 | The lowest held note gives way last | design | It carries the harmony, and its loss is heard most |
| 4 | A fading voice takes 5 ms | design | Short enough not to blur a new attack |
| 5 | Partials that decay are computed in `f64` or brought back to their exact size from time to time | design | At 192 kHz in `f32` their decay was wrong by 2.6% |
| 6 | Kits follow General MIDI | design | Every keyboard and drum pad sends it |
| 7 | The filter of a voice computes at the rate of the voice, and so does its drive | design | One way down for all voices, and curves that are closer to analog ones |
| 8 | Voices at twice the rate, with filters of minimum phase on the way down and so no latency, eight times under modulation with a held pitch, whole control steps for the synthesizer, tables held by the node type, the tail for a flood of notes, targets of pressure and timbre, what is a setting, chance that follows from the time of a note, spare places for all voices, the limits for modulation | design | They came out of the reviews and measurements |
| 9 | Not measured: drive and ring modulation behind the tables at twice the rate, modulation of waves other than the saw beyond single cases | design | The tests of the build order do it before a promise is published |
| 10 | A held note stays alive at a sustain of zero, decay and release take at least 1 ms, an attack can take no time, the instrument chooses who gives way | design | A slow oscillator that touches zero ended every held note. Shorter releases click |
| 11 | Pink noise ends its slope near 10 Hz | design | Almost half of its power lay below 20 Hz. Its peaks still come close to 2 |
| 12 | The synthesizer works in stretches of any length | synthesizer | Nothing in it needs whole control steps, so a loop may cut them |
| 13 | A flood of driven notes, one for each sample, takes longer than a control step | synthesizer | Each note that gives way is computed to the end of its fade at once. A limit would bring back clicks |
| 14 | Slow to pitch reaches an octave | synthesizer | With two octaves, all vibrato lay in the lowest 2% of the control. CV reaches further |
| 15 | Struck sounds and drums were shaped by measuring recordings under CC0, and none of those is in the repository | struck, drums | They give decay, levels of partials and noise in numbers that a test can hold. The ear decides what is left |
| 16 | A thousand strikes within 10 ms take about 30 ms | struck, drums | Each voice that gives way is computed to its end. Nobody plays it, and a limit would click |
| 17 | Presets are in `tonemill-nodes`, behind a feature that is on by default. Names are permanent, values are not | owner | They are easy to find and cost nothing where they are switched off. A graph holds a copy, so values can get better |
| 18 | All strikes on a cymbal share its partials and its wash | drums | A cymbal takes hundreds of partials. With a set for each strike, a busy beat nearly filled a control step, and one buffer with a finished sound would make all strikes the same. A real cymbal is one plate too |

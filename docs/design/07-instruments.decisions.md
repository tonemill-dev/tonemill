# Instruments: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Tables have 16 points for each harmonic, at least 4,096, and are read with four points | design | Worst false tone at -126 dB. With 8 points it is -101 dB |
| 2 | Tables take 0.37 MB for each wave at 48 kHz, for all built-in waves | design | A change of the wave never waits |
| 3 | The lowest held note gives way last | design | It carries the harmony, and its loss is heard most |
| 4 | A fading voice takes 5 ms | design | Short enough not to blur a new attack |
| 5 | Partials that decay are computed in `f64` or brought back to their exact size from time to time | design | At 192 kHz in `f32` their decay was wrong by 2.6% |
| 6 | Kits follow General MIDI | design | Every keyboard and drum pad sends it |
| 7 | The filter of a voice also computes at twice the rate. Its drive raises the rate further, and first removes what lies above the range that is heard, which the curve would turn into false tones | design | One way down for all voices, and curves that are closer to analog ones |
| 8 | Voices at twice the rate, with filters of minimum phase on the way down and so no latency, eight times under modulation with a held pitch, whole control steps for the synthesizer, tables held by the node type, the tail for a flood of notes, targets of pressure and timbre, what is a setting, chance that follows from the time of a note, spare places for all voices, the limits for modulation | design, owner to confirm | They came out of the reviews and measurements |
| 9 | Not measured: drive and ring modulation behind the tables at twice the rate, modulation of waves other than the saw beyond single cases | design | The tests of the build order do it before a promise is published |
| 10 | A held note stays alive at a sustain of zero, decay and release take at least 1 ms, an attack can take no time, the instrument chooses who gives way | design, owner to confirm | A slow oscillator that touches zero ended every held note. Shorter releases click |
| 11 | Pink noise ends its slope near 10 Hz | design | Almost half of its power lay below 20 Hz. Its peaks still come close to 2 |

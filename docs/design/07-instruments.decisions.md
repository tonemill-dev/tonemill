# Instruments: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Tables have 16 points for each harmonic, at least 4,096, and are read with four points | design | Worst false tone at -126 dB. With 8 points it is -101 dB |
| 2 | Tables take 0.37 MB for each wave at 48 kHz, for all built-in waves | design | A change of the wave never waits |
| 3 | The lowest held note gives way last | design | It carries the harmony, and its loss is heard most |
| 4 | A fading voice takes 5 ms | design | Short enough not to blur a new attack |
| 5 | Partials that decay are computed in `f64` or brought back to their exact size from time to time | design | At 192 kHz in `f32` their decay was wrong by 2.6% |
| 6 | Kits follow General MIDI | design | Every keyboard and drum pad sends it |
| 7 | The filter of a voice also computes at twice the rate, and its drive as the saturation does | design | One way down for all voices, and curves that are closer to analog ones |
| 8 | Voices at twice the rate and the latency that follows, eight times under modulation with a held pitch, whole control steps for the synthesizer, tables shared by all cores of a program, the tail for a flood of notes, targets of pressure and timbre, what is a setting, chance that follows from the time of a note, spare places for all voices, the limits for modulation | design, owner to confirm | They came out of the reviews and measurements |
| 9 | Not measured: modulation at 44.1 and 96 kHz and of waves other than the saw, the time a modulated voice takes with the held pitch | design | The tests of the build order do it before a promise is published |

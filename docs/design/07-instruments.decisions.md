# Instruments: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Tables have 8 points for each harmonic, at least 2,048, and are read with four points | design | Worst false tone at -108 dB. Reading with two points needs twice the memory for -101 dB |
| 2 | Tables take 1.1 MB for each wave, about 4 MB at 192 kHz | design | Computed at the start for the waves in use |
| 3 | The lowest held note gives way last | design | It carries the harmony, and its loss is heard most |
| 4 | A fading voice takes 5 ms, and there are four spare places | design | Short enough not to blur a new attack |
| 5 | Partials that decay are computed in `f64` or brought back to their exact size from time to time | design | At 192 kHz in `f32` their decay was wrong by 2.6% |
| 6 | Kits follow General MIDI | design | Every keyboard and drum pad sends it |

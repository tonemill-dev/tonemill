# Effects: smaller decisions

Measured on one computer in steps of 32 samples. The numbers serve to compare.

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Filters of the oversampler: 159, 27, 15, 11 and 7 points for *render*, 127 and 23 for *draft* | design | Flat to 0.0001 dB up to 20 kHz at 44.1 kHz. With 127 points in front, *render* stops at -102 dB |
| 2 | The reverb takes over a method that is proven in another engine, with line lengths in seconds | design | At 48 kHz it takes 2.2 ms for a second of sound in stereo and 437 KB |
| 3 | A curve is fitted to the analog one at 24 places when a value moves | design | 4.6 µs for one band. For 5% of shelves the fit finds no solution and a formula takes over; the promise includes them |
| 4 | Low and high cuts get the same fit | design | With a known formula they miss by up to 1.7 and 5.6 dB near 20 kHz at 44.1 kHz |
| 5 | The compressor smooths its level over 5 ms, with the turned copy in *draft* too | design | A cheaper level left harmonics of the bass at -61 dB, and the compressor reacted otherwise than in *render*. The copy costs 0.5 ms for a second of sound in stereo |
| 6 | Fades of the delay take 50 ms unless told otherwise | design | Short enough to follow a hand, long enough not to click |
| 7 | Feedback goes to 1.1 | design | Echoes that grow until they saturate are a common way to play a delay |
| 8 | The default curve is `u / sqrt(1 + u²)` | design | Close to `tanh`, and its mean has a formula that is safe in `f32` |
| 9 | Filters keep their state in `f64`, and never use the direct form | design | A bell at 20 Hz in the direct form leaves noise at -72 dB, and at -50 dB at 192 kHz. `f64` costs nothing measurable |
| 10 | Gains move in straight lines from step to step | design | A tremolo of 10 Hz leaves -91 dB. A smoother line does not help at corners |
| 11 | The level from a turned copy, the ceiling of the limiter, a loop that reads earlier and its shortest repeat, the limits for false tones, the factor 32 with 1.9 ms of delay, *detector* as a setting, the pan law, gain reduction without make-up gain, feedback above 1 that always saturates, one fade at a time, the node that multiplies | design, owner to confirm | They came out of the reviews and measurements |
| 12 | Not measured: hard curves, the reverb, a browser. Two tones at once at full scale leave at most -113 dB in the saturation, driven 16 times | design | The tests of the build order do it before a promise is published |
| 13 | A moving band mixes the powers of both ends, not the numbers of the filter | design | Mixed numbers gave bursts of more than 20 dB in shelves. In return a fast bell leaves more false tones: -85 dB instead of -109 for an octave five times a second. Slow movements and shelves got better |
| 14 | The level in the compressor takes the higher of the smooth level and 0.65 of the plain square | design, owner to confirm | Fewer filters heard a bass of 30 Hz after 15 ms instead of 8. The whole plain square read noise 0.8 dB too high |
| 15 | Levels follow the loudest channel | design, owner to confirm | The sum of all channels made the same sound read 3 dB louder in stereo than in mono, so a threshold meant something else in each layout. A sound that wanders between channels leaves at most -131 dB of false tones with the mean level, -110 dB with peaks |
| 16 | Names as in common mixers: *detector*, *sidechain low cut*, *bias*, *tilt before* and *tilt after*, *slow stage attack* and *slow stage release*, *range* | design, owner to confirm | An engineer finds them without reading. The pan law is not called *0 dB*, because that means no law at all in some programs |
| 17 | In each control step a frequency moves by a factor of at most 1.17, less for a narrow band, a Q by 1.06 and a gain by 3 dB | design | Faster leaps of frequency and Q ticked at up to -21 dBFS. An 18 dB leap of a shelf still ticks at -32 dBFS, as a gain that leaps does. A curve avoids it |

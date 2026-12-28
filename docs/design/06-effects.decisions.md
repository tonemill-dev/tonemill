# Effects: smaller decisions

Measured on one computer in steps of 32 samples. The numbers serve to compare.

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Filters of the oversampler: 159, 27, 15, 11 and 7 points for *render*, 127 and 23 for *draft* | design | Flat to 0.0001 dB up to 20 kHz at 44.1 kHz. With 127 points in front, *render* stops at -102 dB |
| 2 | The reverb takes over a method that is proven in another engine, with line lengths in seconds | design | At 48 kHz it takes 8.4 ms for a second of sound in stereo and 1.1 MB. The 2.2 ms that were planned are out of reach for 32 lines with two mixing stages before them, and even 16 lines take twice that. With 16 lines and one stage inside the loop, the level swung by up to 7 dB in the first 100 ms |
| 3 | A curve is fitted to the analog one at 24 places when a value moves | design | 4.6 µs for one band. For 5% of shelves the fit finds no solution and a formula takes over; the promise includes them |
| 4 | Low and high cuts get the same fit | design | With a known formula they miss by up to 1.7 and 5.6 dB near 20 kHz at 44.1 kHz |
| 5 | The compressor smooths its level over 5 ms, with the turned copy in *draft* too | design | A cheaper level left harmonics of the bass at -61 dB, and the compressor reacted otherwise than in *render*. The copy costs 0.5 ms for a second of sound in stereo |
| 6 | Fades of the delay take 50 ms unless told otherwise | design | Short enough to follow a hand, long enough not to click |
| 7 | Feedback goes to 1.25 | design | Echoes that grow until they saturate are a common way to play a delay. At 1.1 the way up took 8 seconds, at 1.25 it takes 4 |
| 8 | The default curve is `u / sqrt(1 + u²)` | design | Close to `tanh`, and its mean has a formula that is safe in `f32` |
| 9 | Filters keep their state in `f64`, and never use the direct form | design | A bell at 20 Hz in the direct form leaves noise at -72 dB, and at -50 dB at 192 kHz. `f64` costs nothing measurable |
| 10 | Gains move in straight lines from step to step | design | A tremolo of 10 Hz leaves -91 dB. A smoother line does not help at corners |
| 11 | The level from a turned copy, the ceiling of the limiter, a loop that reads earlier and its shortest repeat, the limits for false tones, the factor 32 with 1.9 ms of delay, *detector* as a setting, the pan law, gain reduction without make-up gain, feedback above 1 that always saturates, one fade at a time, the node that multiplies | design | They came out of the reviews and measurements |
| 12 | Not measured: hard curves, a browser. Two tones at once at full scale leave at most -113 dB in the saturation, driven 16 times | design | The tests of the build order do it before a promise is published |
| 13 | A moving band mixes the powers of both ends, not the numbers of the filter | design | Mixed numbers gave bursts of more than 20 dB in shelves. In return a fast bell leaves more false tones: -85 dB instead of -109 for an octave five times a second. Slow movements and shelves got better |
| 14 | The level in the compressor takes the higher of the smooth level and 0.65 of the plain square | design | Fewer filters heard a bass of 30 Hz after 15 ms instead of 8. The whole plain square read noise 0.8 dB too high |
| 15 | Levels follow the loudest channel | design | The sum of all channels made the same sound read 3 dB louder in stereo than in mono, so a threshold meant something else in each layout. A sound that wanders between channels leaves at most -131 dB of false tones with the mean level, -110 dB with peaks |
| 16 | Names as in common mixers: *detector*, *sidechain low cut*, *bias*, *tilt before* and *tilt after*, *slow stage attack* and *slow stage release*, *range* | design | An engineer finds them without reading. The pan law is not called *0 dB*, because that means no law at all in some programs |
| 17 | In each control step a frequency moves by a factor of at most 1.17, less for a narrow band, a Q by 1.06 and a gain by 3 dB | design | Faster leaps of frequency and Q ticked at up to -21 dBFS. An 18 dB leap of a shelf still ticks at -32 dBFS, as a gain that leaps does. A curve avoids it |
| 18 | In the delay, a change of more than 5% of speed, or of 1 ms at once, counts as a leap | design | With fades only, a tempo that moved from 120 to 121 cost up to 54 dB of highs after 28 repeats. With the border it costs nothing |
| 19 | The delay begins with echoes alone and in time with the music, the reverb with a high cut at 12 kHz | design | Both mostly stand on a send. Without the cut, 16 kHz lasts for a second in the room, by an estimate about twice as long as the air of a real hall allows |
| 20 | Places of a bend are worked out once for all channels | design | 16 bending taps in stereo at 192 kHz take 44% of real time instead of 124% |
| 21 | Cuts with 24 dB aim for about 0.5 dB from their models, without a promise | nodes, owner | They miss by up to 0.57 dB. Of about 170 other fits, each made some bands or rates worse. The best one for high cuts reaches 0.45 dB, but makes single bands up to 0.12 dB worse and rises further above the model beyond 20 kHz |
| 22 | Channels for low effects do not steer the level of the others | nodes | Loud bass there lowered the bass of the front channels by 13 dB in a band that reacts |
| 23 | The limiter has a switch *slow stage*, named as in the compressor, with fixed times. It begins switched off | chosen | A dense mix dips less with it, and gets somewhat quieter. A share from 0 to 1 was tried and dropped: one word for one thing, and other limiters offer an automatic release as a switch too. Without a pause after which it lets go, speech stayed quiet for long after its end |
| 24 | The level that a band follows stands still from 20 Hz up, that of the compressor from 30 Hz | nodes | A band can stand at 20 Hz, and with a fast reaction it bent a tone there. With 20 Hz in the compressor as well, it would hear a tone of 60 Hz 5 ms later |

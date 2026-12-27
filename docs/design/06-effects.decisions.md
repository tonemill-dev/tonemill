# Effects: smaller decisions

Measured on one computer in steps of 32 samples. The numbers serve to compare.

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Filters of the oversampler: 127, 23 and 15 points for *render*, 47 for *draft* | design | Flat to 0.907 and 0.83 of Nyquist. A longer first filter reaches 0.95 with twice the delay |
| 2 | The reverb takes over a method that is proven in another engine, with line lengths in seconds | design | At 48 kHz it takes 2.2 ms for a second of sound in stereo and 437 KB |
| 3 | The equalizer is matched to analog curves near the top | design | Without it a bell of 6 dB at 15 kHz has 1.2 dB at 20 kHz when the rate is 48 kHz, and 4.3 dB at 192 kHz |
| 4 | The compressor smooths its level over 5 ms | design | The false tones of a mean level at that length are below -85 dB |
| 5 | Fades of the delay take 50 ms unless told otherwise | design | Short enough to follow a hand, long enough not to click |
| 6 | Feedback goes to 1.1 | design | Echoes that grow until they saturate are a common way to play a delay |
| 7 | Curves computed with their integral come later | design | They gain about as much as doubling the rate, for hard drive only |

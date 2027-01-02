# State and files: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | State is written with `serde` in the format of `postcard` | design | Compact, and fast enough when each node writes its own type: 8 MB in 0.2 ms. Through a common interface for all types it took 5.6 ms |
| 2 | Without the feature `snapshots`, `serde` stays a dependency and `postcard` does not | design | What a node declares does not depend on the feature |
| 3 | 16-bit files get triangular dither by default, 24-bit ones none | design | The usual practice. Its chance follows from the seed, so files are the same each time |
| 4 | CV is written at the rate of the session although it has fewer values | design | It can be laid over the audio in any editor |
| 5 | A bounce of a mono output is a mono file | design | Nothing is added that was not there |
| 6 | The block size may differ between taking and continuing | design | The result does not depend on it |
| 7 | WAV is written with our own code, MIDI with `midly` | design | `hound` 3.5.1 writes neither RF64 nor free speaker positions, and completes the head of a file that was only dropped |
| 8 | The identity of a build given by the application, a checksum and no protection against forged bytes, a limit for snapshots during playback, the common latency of a bounce, how MIDI files treat what MIDI lacks, speaker positions for built-in layouts only, dither, sinks that go on from a snapshot without fading in | design | They came out of the reviews |
| 9 | From 0.1.0 on, each release adds a saved graph with every node type, and a test opens all of them | owner | Files that were kept for one fault each leave most of a format untested. The workflow for releases writes the file, so nobody has to think of it |
| 10 | The writer of MIDI files takes controllers, names, markers and programs, and a track can stay on one channel | owner | A piano part without its pedal is not complete, and drums are expected on channel 10 |

# Time and signals: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Times round up to the next sample, not down | design | A node that asks for the position at each sample finds a beat at the first one that has reached it |
| 2 | The lower limit for CV is 1,000 values a second | design | It gives 32 samples at 44.1 and 48 kHz, as the overview says, and a rule for all other rates |
| 3 | Mono goes into stereo unchanged, not 3 dB lower | design | Mono there and back is then the same sound, and a mono instrument is as loud in both channels as in one |
| 4 | A chord has up to 12 pitches without octave | design | Every scale and chord in use fits, and the size is fixed |
| 5 | A change of a note without a length takes one control step | design | As every other value that changes at once |
| 6 | The third thing that changes in a note is called timbre | design | MIDI has several names for it |
| 7 | The channel for low effects is left out in stereo | design | The usual practice of BS.775 |
| 8 | Notes are designed here and not with the instruments | design | The graph carries them before there are instruments |
| 9 | Pressure starts at 0 and timbre at 0.5 | design | Timbre has a neutral middle, as in MIDI. CLAP has the same range |
| 10 | Shares of 0.7071 for all other channels | design | One rule that people expect. A full 7.1.4 mix gets louder in stereo and may have to be turned down |
| 11 | A bar can have a negative number | design | A count-in lies before bar 0 |
| 12 | Changes of the transport that reach nodes with their sample, withdrawing by time, bars given by one bar line, late changes that count as on time, the shares of rows 7 and 10, the ranges of row 9, and the length of a change | design, owner to confirm | They came out of the review |
| 13 | Pitches of a chord are `f64`, so 64 events take 16 KB for each note output | design | One type for every pitch. Half the size would be possible with `f32` |

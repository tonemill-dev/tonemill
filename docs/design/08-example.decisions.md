# Example: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | The piece is written for this repository, under its license | design | Nobody else's rights |
| 2 | Live playback uses the crate `cpal`, in the command-line example only | design | The usual library for audio devices in Rust. The core never depends on it |
| 3 | The page is written in TypeScript and built with Vite | design | One small tool for worker, WASM and page |
| 4 | Sound goes from the worker to the audio thread as messages, not through shared memory | design | Shared memory needs headers that many hosts cannot send |
| 5 | Levels come from taps on meter nodes | design | One value for each control step, not all samples |
| 6 | A jump without snapshots, playing in *render* at the rate of the device, one lead of 100 ms that grows only in a hidden tab, no looping, and a page of the piece that is not published | design | They came out of the reviews |
| 7 | The preset browser is published beside the reports | owner | Somebody who thinks about using Tonemill can hear its instruments without building anything |

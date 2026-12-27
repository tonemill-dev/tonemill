# Example: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | The piece is written for this repository, under its license | design | Nobody else's rights |
| 2 | Live playback uses the crate `cpal`, in the command-line example only | design | The usual library for audio devices in Rust. The core never depends on it |
| 3 | The page is written in TypeScript and built with Vite | design | One small tool for worker, WASM and page |
| 4 | Sound goes from the worker to the audio thread as messages, not through shared memory | design | Shared memory needs headers that GitHub Pages cannot send |
| 5 | Levels come from taps on meter nodes | design | One value for each control step, not all samples |

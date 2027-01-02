# Commands for this repository

`cargo xtask check` runs all checks of a pull request, several side by side, and says at the end which failed. What is not committed is checked too. With names after it, it runs only these parts. A wrong name shows them all.

| File | What it holds |
|---|---|
| `src/parts.rs` | The list of all checks. It is the only one: CI runs them by their names, and a test fails when it leaves one out |
| `src/run.rs` | Running them. When there are several, their output goes into the folder `check` where Cargo builds, usually `target` |
| `src/names.rs` | The part `instructions`: whether READMEs, `AGENTS.md`, skills and agents name only what exists |
| `src/coverage.rs`, `coverage.txt` | The part `coverage`: how many lines of each file the tests have to run. `.config/nextest.toml` has the tests that it leaves out |
| `src/breaks.rs` | The part `breaks`: whether a pull request breaks something for users although its title has no `!`. `.github/workflows/title.yml` runs it, also when only the title or the description changes |
| `src/trial.rs` | For tests only: a folder that goes away, in which Git can commit |
| `src/weekly.rs` | The parts `faults-on-purpose` and `speed` of `.github/workflows/weekly.yml` |
| `src/lists.rs` | The parts `forbidden` and `examples` |
| `src/sizes.rs`, `sizes.txt` | How large the WASM programs of the pages may be, and what to do when one is larger |

What needs care here:

- A check that is added needs an entry in `PARTS` and a step in `.github/workflows/ci.yml`. In `OTHERS` is what runs only when it is named, as `.github/workflows/daily.yml` does, and in `WEEKLY` what takes hours or needs a compiler of the night.
- Everything depends on the standard library alone, so that each job of CI builds it within moments.
- The part `instructions` looks at paths in backticks, links, skills, names of crates, tests and examples after `cargo`, and scripts after `npm run`. A path counts as found when it is there from any folder on, so `src/lib.rs` always is. Whether a sentence is true, nothing checks. Each fact therefore belongs in one place, to which the others point.

# Practices: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | `allocation-counter` counts allocations, behind one function that checks frees as well | design | A free alone shows only in the count of what is alive. The crate sets the allocator of the program, so in the conformance crate it is a feature, for test programs only |
| 2 | `tracing` without its default features and without `log` | design | An application that wants `log` can switch it on. An event costs nothing that could be measured when nobody listens |
| 3 | `expect` needs a reason in its text; `unwrap` is not allowed outside tests | design | A broken promise inside the core should stop loudly, and say what was promised |
| 4 | Tests in WASM run as `wasm32-wasip1` | design | The same tests, unchanged, without a browser |
| 5 | Left out: `cargo-public-api`, Miri | design | The first overlaps in part with the check for breaking changes (see 17), the second looks for faults of `unsafe` code |
| 6 | The weekly release runs on Monday | design | Updates of dependencies arrive then too |
| 7 | Agents do not read personal instructions | design | Their result should not depend on whose computer they run on |
| 8 | Speed once a week with a limit of 10%, exemptions only for rates and false tones, reviews noted in the pull request, equal samples on three platforms, a changed sound that counts as broken, what stops a release, the limit of -90 dB | design | They came out of the reviews |
| 9 | Instructions for agents are in `AGENTS.md` and `.agents/skills`, and what belongs to Claude Code only points there | owner | Agents of every kind read the same text, and there is no second copy to fall behind |
| 10 | Each rule in `AGENTS.md` names what enforces it, or says that only care does | owner | Whoever works here knows where nothing will warn them |
| 11 | Whoever changes an expected value of a test gives a reason, which the reviewer `tests` judges. No check asks for it | owner | A check would accept any text as a reason |
| 12 | The list of checks is in `xtask`, and CI runs its parts by name, each as a step of its own | design | Two lists would drift apart. Building `xtask` takes moments, as it has no dependencies |
| 13 | Designs are left out where names are checked | design | They name what is still to be built |
| 14 | A release needs a weekly run that succeeded and is at most ten days old. Everything else opens an issue | owner | A run that was cancelled or never began has not failed, and would let every release pass unnoticed. Ten days leave room for one late run. The cost: when GitHub fails on that day, somebody has to start the run again |
| 15 | The WASM programs of the pages have a limit in bytes, about a fifth above their size, which fails the pull request | owner | Growth is cheap to stop while it is small. A limit that only reports is ignored |
| 16 | ARM and WASM run a part of the tests for a pull request, and all of them on each day on which `main` has changed | owner | The measuring tests take most of the time, above all in WASM. In a trial with 1,001 planted faults, the tests that run there reach 981 |
| 17 | To settle before 0.1.0: whether a second tool, such as `cargo-public-api`, compares the types of arguments | open | `cargo-semver-checks` lets a changed type pass: with `f64` changed to `f32` in an argument it asks for no other version. Before 0.1.0 nothing is compared, so nothing is lost until then |

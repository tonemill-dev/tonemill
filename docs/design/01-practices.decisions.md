# Practices: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | `allocation-counter` counts allocations, behind one function that checks frees as well | design | A free alone shows only in the count of what is alive. The crate sets the allocator of the program, so in the conformance crate it is a feature, for test programs only |
| 2 | `tracing` without its default features and without `log` | design | An application that wants `log` can switch it on. An event costs nothing that could be measured when nobody listens |
| 3 | `expect` needs a reason in its text; `unwrap` is not allowed outside tests | design | A broken promise inside the core should stop loudly, and say what was promised |
| 4 | Tests in WASM run as `wasm32-wasip1` | design | The same tests, unchanged, without a browser |
| 5 | Left out: `cargo-public-api`, Miri | design | The first overlaps with the check for breaking changes, the second looks for faults of `unsafe` code |
| 6 | The weekly release runs on Monday | design | Updates of dependencies arrive then too |
| 7 | Agents do not read personal instructions | design | Their result should not depend on whose computer they run on |
| 8 | Speed once a week with a limit of 10%, exemptions only for rates and false tones, reviews noted in the pull request, equal samples on three platforms, a changed sound that counts as broken, what stops a release, the limit of -90 dB | design, owner to confirm | They came out of the reviews |

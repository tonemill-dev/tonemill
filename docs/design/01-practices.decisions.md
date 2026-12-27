# Practices: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | `allocation-counter` counts allocations, behind one function that checks frees as well | design | A free alone shows only in the count of what is alive. The crate sets the allocator of the program, so in the conformance crate it is a feature |
| 2 | `tracing` without its default features and without `log` | design | An application that wants `log` can switch it on. An event costs nothing that could be measured when nobody listens |
| 3 | `expect` needs a reason in its text; `unwrap` is not allowed outside tests | design | A broken promise inside the core should stop loudly, and say what was promised |
| 4 | Tests in WASM run as `wasm32-wasip1` | design | The same tests, unchanged, without a browser |
| 5 | Left out: `cargo-public-api`, Miri | design | The first overlaps with the check for breaking changes, the second looks for faults of `unsafe` code |
| 6 | The weekly release runs on Monday | design | Updates of dependencies arrive then too |
| 7 | Agents do not read personal instructions | design | Their result should not depend on whose computer they run on |

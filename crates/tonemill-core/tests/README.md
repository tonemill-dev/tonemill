# Tests

All tests but those in `log.rs` are one program, `all/main.rs`, as each program has to be linked with the whole core. The tests of the log are on their own as they need a log in every thread that runs the core: `tracing` asks only the first thread that comes to a line whether anybody reads it. Each file tests what its name says, from outside. Two kinds of nodes are for tests only: those in `simple/`, which several files share, and those that a file declares for itself.

`random.rs` plays random graphs in which much happens, and compares each sample with `reference/`, which computes the same in the most obvious way and shares nothing with the schedule, the fades or the queue. It also sends edits in the middle of calls, and compares the sound with that of the same edits sent long before the times at which those have applied. About half of the cases also get edits that lead back to an earlier graph or change its groups, and half get edits that move a value or a gain, with something that is sent for the same shortly before and after. The reference plays a graph with groups without them. The usual run has 80 cases, after those in `proptest-regressions/random.txt`, which a change has once broken. Two variables of the environment change it:

- `PROPTEST_CASES` says how many cases there are.
- `TONEMILL_RANDOM=edits` lets little else happen than edits, most of which lead edges elsewhere or let nodes change places. This finds faults of overlapping fades and of loops that the usual weights rarely reach.

After a change to edits, fades, loops or the queue, run both kinds of weights for some minutes:

```sh
export CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
PROPTEST_CASES=40000 cargo test --release -p tonemill-core --test all random::
PROPTEST_CASES=40000 TONEMILL_RANDOM=edits cargo test --release -p tonemill-core --test all random::
```

The first line lets a release build check its assertions too. Some faults only show there, as the sound of a rare case can be right by chance.

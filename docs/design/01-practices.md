# Practices

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

The overview lists eleven principles. A principle that nobody checks is forgotten by the third contributor, and some of them, such as never allocating while sound plays, are broken by code that looks harmless. This design says how each one is checked, by whom, and when. It also says how a change becomes a release.

**Goals.** What a machine can check, it checks on every pull request. What needs judgment goes to reviewers with one narrow subject each. A release needs no person. Someone who opens a folder finds out in a minute what holds there.

**Done when**

- Every principle of the overview has a check that fails when somebody breaks it on purpose.
- The checks of a pull request take less than ten minutes.
- A node type of somebody else goes through the same tests as the built-in ones, with one line of code.
- A merged change reaches crates.io within a week without anyone doing anything, unless a check for faults on the audio side has not succeeded lately or a crate appears for the first time.

## Approach

![A change on its way](diagrams/01-practices-change.svg)
(source: diagrams/01-practices-change.mmd)

**Four kinds of checks,** the cheapest first.

1. **The compiler and lints.** `unsafe` code is forbidden. A list of forbidden functions and types keeps clocks, threads, sources of chance, hash maps and the mathematics of the platform out of nodes.
2. **Tests.** Unit tests, and conformance tests that put any node through the promises of the overview.
3. **Reviewers.** Agents that each look for one kind of fault that machines miss.
4. **Measurements.** Coverage, speed, and tests of the tests.

**The same samples everywhere.** Rust leaves open how exact `sin` or `exp` are, and on some systems takes them from the operating system. So an update of the system could change the sound of the same program. Even the larger of two zeros differs between processors. All mathematics beyond basic arithmetic and roots therefore goes through one module of the core, which computes it itself. In a trial with 4.3 million inputs, that gave the same bits on ARM, on x86 and in WebAssembly. The core and the built-in nodes promise the same samples on these three. So a piece made of them bounces identically on two different computers.

**Logging.** The control side writes to `tracing`. The audio side hands over small records that need no memory, and the control side writes them out.

**Releases.** All crates share one version. Once a week, and whenever somebody starts it, `release-plz` looks whether the crates have changed. If so, a pull request opens with the next version and the notes, which merges itself when all checks pass. Then the crates are published. crates.io accepts them from this workflow only.

## Structure

| Location | Responsibility |
|---|---|
| `Cargo.toml`, `clippy.toml` in each crate | Lints, and what is forbidden there |
| `crates/tonemill-core/src/math.rs` | Mathematics that gives the same bits everywhere |
| `crates/tonemill-core/src/log.rs` | Records from the audio side |
| `crates/tonemill-conformance` | The tests for nodes, and nodes that break each rule |
| `AGENTS.md` | What holds for the whole repository, and what enforces it. `CLAUDE.md` only imports it |
| `.agents/skills/` | Steps for one kind of work each, and what each reviewer looks for, for agents of any kind |
| `.claude/agents/` | For each reviewer, the tools and the model with which its skill runs in Claude Code |
| `.claude/skills` | A link to `.agents/skills`, where Claude Code looks for them |
| `.claude/agents-trial/` | Planted faults, and the script that tries reviewers on them |
| `.github/workflows/ci.yml` | Checks of each pull request |
| `.github/workflows/daily.yml` | All tests on every platform, when `main` has changed |
| `.github/workflows/weekly.yml` | Checks that take long |
| `.github/workflows/pages.yml` | Builds the reports and the preset browser and publishes them with GitHub Pages, when they or the engine change on `main`, or by hand |
| `.github/workflows/release.yml`, `release-plz.toml` | Releases |
| `xtask` | What CI runs, as one command on a computer: `cargo xtask check`, whose parts CI calls by name; speed against the last release: `cargo xtask speed`; and which reason stops a release: `cargo xtask may-release` |
| `CONTRIBUTING.md`, `SECURITY.md` | How to contribute, and how to report a weakness |

## Boundaries and contracts

### Which check guards which principle

| Principle | Machine | Reviewer |
|---|---|---|
| Sound first | Neutral nodes compared with their input, bit for bit; false tones | `sound` |
| One result | Forbidden functions; every node at several block sizes; a digest of samples compared between ARM, x86 and WASM | `sound` |
| Real time | Allocations and frees counted; random graphs and messages; once a week the real-time sanitizer of the compiler | `real-time` |
| Every rate | Every node at 8, 44.1, 48, 96 and 192 kHz | `sound` |
| Nyquist | False tones of every node with test tones that its author names | `sound` |
| Typed | Units in the compiler and at the check of a graph | |
| Open | Crates only use what others offer publicly | |
| Idiomatic Rust | `clippy` with the group *pedantic* | `rust` |
| Fast | Speed of each node against the last release, once a week and as a command | `speed` |
| Tests with intent | Coverage for each file; once a week code is changed on purpose, and a test has to notice | `tests` |
| Inspectable | Lost records are counted | `logging` |

### Conformance tests

A crate with nodes calls one function from one of its tests, with its list of node types for each sample type that it supports. The function finds out from the descriptions what each node has, and reports for each node which promise it broke, with the smallest case that shows it.

It checks: the same samples at every block size and however a control step is divided; no allocation and no free; every rate, every layout and every sample type for which the node exists; every parameter at its ends and under random movement; resting and waking; a snapshot at a random moment, and no allocation after it either; false tones; the reported latency; and that nothing leads to a panic or to a value that is not a number. A node that names settings and values at which it is neutral has to give its input back unchanged there.

**What an author states** is part of the description of a node type, and empty unless there is something to say: test tones with their levels and a stricter limit, the neutral values, and exemptions with their reason. So applications can show an exemption or refuse the node.

**False tones** must stay below -90 dB under 0.9 of Nyquist, in the profile *render*. Where the author names no tones, sines at full scale are used, with all parameters at their defaults. For nodes that move a gain, bursts are tested as well. There, what lies within 1 kHz of the tone does not count, because it belongs to the movement.

**Exemptions** are possible for the range of rates and for false tones, as for a node that crushes sound on purpose. Nothing else can be exempted. Built-in nodes have no exemptions and exist for both sample types. Allocations are counted only if the test program allows it, because that replaces its allocator. The report says when they were not.

Every check has a node that breaks its rule, and a test that it is caught.

### Reviewers

| Agent | Looks only for |
|---|---|
| `real-time` | Whatever could allocate, free, wait, log or panic on the audio side, or take much longer sometimes |
| `sound` | False tones, sound that changes without intent, fixed rates, results that depend on block or platform, clicks |
| `rust` | What an experienced Rust author would write differently, in designs as well as in code |
| `speed` | Work that could be avoided, data laid out against the processor, claims without a measurement |
| `tests` | Tests that check how and not what, tests that cannot fail, expectations that move without a reason, branches without intent, too many tests |
| `logging` | Decisions that leave no trace, and messages that help nobody |

Each reads the changes and what it needs around them, changes nothing, and reports at most ten findings with place, consequence and evidence. "Nothing found" is a good answer. The person who made the change runs `rust` always and the others when it touches their subject, decides what to do, and says so in the pull request. If they cannot, a maintainer does it before merging. `rust` also reads every design.

They run on Sonnet. An agent moves to Opus when Sonnet misses planted faults that Opus finds. The trial has for each agent at least eight planted faults, some of them across files, and four correct pieces of code that look suspicious. It is repeated when an agent or a model changes.

### Checks of a pull request

Formatting; lints; all tests on x86, and on ARM and in WASM those that a platform could change; the lowest supported version of Rust; every combination of features; documentation; packing for crates.io, which leaves the examples out; licenses and known weaknesses of dependencies; coverage; whether READMEs, `AGENTS.md` and skills name only files, commands and skills that exist; the size of the WASM programs of the pages; and whether a change breaks users although its title does not say so.

**Coverage.** 90% of the lines of every file, unless its design says otherwise. A line that no test needs is a question to its author: does it have to be there? Files of `xtask` that only call other programs or read files may stay below. So may the engine of the preset browser, whose longest tests are left out while lines are counted, and the files in which it answers its page, which no test in Rust runs. So may what measures the numbers in the texts of the reports, which one long test does. A file of which nothing was measured fails as well, unless the list of limits leaves it out with a reason.

**What runs where.** The engine has no code for a single platform, and all of its mathematics is in one module. So what could differ is what a compiler makes of it. On ARM and in WASM, a pull request runs the tests of the core, those of the tools, and `every_node.rs`, `every_instrument.rs` and `control.rs`, which compare digests of what every node computes. The digests hold samples in `f32` at one rate, and other rates and sample types go through the same code. So a compiler that treats them alike there will hardly treat them otherwise elsewhere, but nothing proves it.

**Daily:** all tests on every platform, also those of the reports, if `main` has changed since they last succeeded. After a failure they run again the next day in any case, so that a fault of a runner does not hide. A failure opens an issue or adds to the open one. Somebody can start them at any time, for any branch. On one computer, `cargo xtask check tests all-wasm-tests` runs them.

**Weekly:** changed code that no test notices, the sanitizer, the lowest versions of dependencies, known weaknesses, long random tests, and speed. For speed, the last release and `main` are measured in turns on the same machine, and 10% slower is a failure.

These checks run on the day before the release. The release workflow then looks at the last run of each. Whatever is not a success opens an issue or adds to an open one: a check that failed, was cancelled or ran into its time limit, and one that has not run in the last week. The weekly workflow cannot do this, as a run that is missing or was cut off cannot tell of itself.

Before a release, the sanitizer and the random tests must have succeeded on `main`, each in its latest finished run, and that run must have begun at most ten days ago. One can start a run by hand. After a failure that is no cure, since random tests draw other cases each time: the case that failed becomes a test first.

### Versions and releases

- Before 0.1.0, every release raises only the last number and may change anything. From then until 1.0, the middle number rises when something breaks for users, and the last one with every other release. `release-plz` takes this from the titles of the merged pull requests. It does not compare the public interface itself: that would build the crates and run the build scripts of their dependencies in the release workflow, and CI has compared it before. The manifest on `main` holds the version that was released last.
- From 0.1.0 on, a change that breaks something has a `!` in its title. CI refuses it otherwise, with one gap: `cargo-semver-checks` does not notice an argument whose type has changed. Whoever changes one has to think of the `!`.
- A graph that sounds different counts as broken, unless the change corrects something that a promise forbade. CI compares digests of samples with the last release. If they differ, it asks for a `!` or for the word "correction" in the description, which then appears in the notes.
- Enums that may grow, such as units, shapes, note events, conditions and refusals, are `non_exhaustive`. What users build themselves has public fields that are final, or a constructor.
- Types of other crates appear in the public interface only if those crates are at 1.0 or later.
- The notes of a release are the titles of its pull requests.
- From 0.1.0 on, the lowest supported version of Rust rises only with the middle number.
- A new crate needs a first version by hand, once. Until it has one, the workflow refuses the whole release and names the crate.

### READMEs

Every folder with code of its own has a README of at most a page: what is here, what is not, which principles need care here and which check guards them, and where to begin. The README of a crate is also the first page of its documentation, and its examples are tested.

### Logging

| Level | For |
|---|---|
| Error | The core could not do what was asked, and says so to the application too |
| Warning | It did something else than asked, such as playing a late edit later |
| Info | Start, stop, and graphs that were accepted |
| Debug | Why something was decided: refusals, order of nodes, latencies, memory |
| Trace | Single messages |

No message appears for each block. A condition that lasts is logged when it begins and when it ends. Nothing that a user wrote, such as texts in a graph, is logged.

## Critical procedures

**A release** (protects against half a release, and against publishing what was not checked).

1. The workflow opens the issues for the weekly checks. This job can write issues and nothing else. Then `cargo xtask may-release` decides. If the sanitizer or the random tests have not succeeded as they must, crates.io does not know one of the crates, or a published crate needs one that is not, it ends here and says so in an issue, also when a release is half published and what is missing. A pull request of a release that is still open is closed then, and the next run opens another.
2. If nothing in the crates has changed since the last release, it ends here.
3. The pull request of the release opens, or is brought up to date. It holds the next version, the notes and, from 0.1.0 on, the [saved graph](05-state-and-files.md#snapshots) of that version, and nothing else. `release-plz` writes only the first two and starts afresh each time, so the graph is added after it, by the code of that branch. The workflow pushes this to a branch of its own, and lets the pull request merge itself only with the commit that it has pushed.
4. All checks of a pull request run on it, and with them the packages are built from what was packed. If one fails, it stays open and nothing is released.
5. When it is merged, the workflow waits for CI on that commit of `main`, as the checks of the pull request may have seen an older `main`. If CI does not succeed, nothing is published and an issue says so. It also makes sure that the commit is from its own pull request. Then crates.io gives the workflow a right that lasts for minutes. The crates whose version is missing there are uploaded, in the order of their dependencies. If this is interrupted, running the workflow again uploads the rest.
6. The commit gets its tag, and the release appears on GitHub.

A pull request that the workflow opens with its own right would start no checks. So a GitHub App that belongs to the organization opens it. It may write to this repository's contents and pull requests, and nothing else.

Anybody can open a pull request from a copy of this repository, with any title, from a branch of any name, and with changed workflows. So no step goes by such a name alone: a pull request counts as a release only if its branch is in this repository and the App opened it, and a weekly run only if the schedule or somebody with a right to write started it, on a commit of `main`. No step that builds crates has a token that can write. The key of the App and the right to publish belong to the environment `release`, which only `main` can use.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Our own module for mathematics, on the crate `libm` | Functions of the platform | "One result" fails without it. `sin` takes 3.3 ns instead of 1.8, and inner loops use polynomials anyway |
| One version for all crates | One for each | Users never have to find versions that fit. This changes once crates of others depend on the core |
| `release-plz`, with a pull request that merges itself | A workflow of our own; pull requests that wait for somebody | It is what many Rust projects use, and `main` shows the version. The cost: a GitHub App, whose key is a secret of the environment `release` |
| Six narrow reviewers | One general one | A narrow question gets a deeper answer, and can be tried on planted faults |
| A forbidden list for nodes | Lints against every index and every sum | 822 hits in an engine of this kind, and no fault among them. Random input tests the same promise |
| Coverage for each file | One number for all | A total hides the file without tests |
| Speed is compared once a week | On every pull request | Shared runners are too uneven, and it would take most of the ten minutes |
| A changed sound breaks | Only the interface counts | An update of a dependency must not change a finished mix |

Smaller choices: [decisions file](01-practices.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `math.rs` | Error against exact values; the digest is the same on all platforms | 100% |
| `log.rs` | Every record is written with its level; lost ones are counted | 95% |
| `tonemill-conformance` | Each check catches the node that breaks it, and passes a correct node that looks suspicious | 90% |
| `xtask` | What stops a release, and what does not: a weekly run that succeeded ten days ago and one a day older, one that failed, was cancelled, ran into its time limit or is missing, and for which of them an issue opens; names in texts that exist, and names that do not; CI runs every part | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| One planted fault for each machine check, in a copy of the repository | Every check can fail |
| The trial of the reviewers | They find planted faults and leave good code alone |
| A trial run of `release-plz` on a copy of the repository: with nothing changed, with a fix, and with a change that breaks something | The next version and the notes |
| A trial run of the release workflow that gets its right from crates.io and uploads nothing | The settings there |

**Manual.** The first release from the workflow is 0.0.2, and somebody looks at it.

## Build order

1. Lints, forbidden functions, the checks of a pull request, `AGENTS.md`, agents.
2. Mathematics and logging.
3. The trial of the agents.
4. The release workflow.
5. Conformance tests, together with the first nodes.
6. The weekly checks.

## Out of scope

- Formal proofs, and certification for safety.
- A site for documentation beyond docs.rs and the reports.

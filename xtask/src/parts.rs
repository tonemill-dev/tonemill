//! The checks. This is the only list of them: CI runs these parts by their names.

use std::io;
use std::path::Path;

use crate::{breaks, coverage, lists, names, sizes, weekly};

/// One check. It can run alone, and beside all others.
#[derive(Debug)]
pub(crate) struct Part {
    pub(crate) name: &'static str,
    pub(crate) about: &'static str,
    /// One after the other, until one fails.
    pub(crate) steps: &'static [Step],
}

#[derive(Debug)]
pub(crate) enum Step {
    Run(Command),
    /// Gives a line for each fault.
    Look(fn(root: &Path) -> io::Result<Vec<String>>),
}

#[derive(Debug)]
pub(crate) struct Command {
    /// The program and its arguments. None of them has a space in it.
    pub(crate) line: &'static str,
    pub(crate) variables: &'static [(&'static str, &'static str)],
    /// Whether it builds in a folder of its own, which nothing was built in before.
    pub(crate) is_apart: bool,
}

const fn run(line: &'static str) -> Step {
    run_with(&[], line)
}

const fn run_with(variables: &'static [(&'static str, &'static str)], line: &'static str) -> Step {
    Step::Run(Command {
        line,
        variables,
        is_apart: false,
    })
}

/// The checks of a pull request.
pub(crate) static PARTS: [Part; 15] = [
    Part {
        name: "format",
        about: "Rust is formatted",
        steps: &[run("cargo fmt --all -- --check")],
    },
    Part {
        name: "forbidden",
        about: "every crate forbids the same functions and types",
        steps: &[Step::Look(lists::forbidden)],
    },
    Part {
        name: "examples",
        about: "an example uses what applications use",
        steps: &[Step::Look(lists::examples)],
    },
    Part {
        name: "instructions",
        about: "READMEs, AGENTS.md and skills name only what exists",
        steps: &[Step::Look(names::check)],
    },
    Part {
        name: "workflows",
        about: "the workflows of CI, with actionlint",
        steps: &[run("actionlint")],
    },
    Part {
        name: "lints",
        about: "Clippy, also without the presets, which an application can leave out",
        steps: &[
            run("cargo clippy --workspace --all-targets --locked -- -D warnings"),
            run(
                "cargo clippy -p tonemill-nodes --all-targets --no-default-features --locked -- -D warnings",
            ),
        ],
    },
    Part {
        name: "docs",
        about: "the documentation, without warnings",
        steps: &[run_with(
            &[("RUSTDOCFLAGS", "-D warnings")],
            "cargo doc --workspace --no-deps --locked",
        )],
    },
    // Without `--tests`, Cargo would build the examples too, which the part `lints` checks.
    Part {
        name: "tests",
        about: "all tests",
        steps: &[
            run("cargo test --workspace --tests --locked"),
            run("cargo test --workspace --doc --locked"),
        ],
    },
    // They compare samples of every node bit for bit. The other tests measure what follows from such samples,
    // and run on every platform once a day.
    Part {
        name: "wasm-tests",
        about: "in WASM, with wasmtime, the tests that a platform could change",
        steps: &[
            run("cargo test -p tonemill-core --tests --locked --target wasm32-wasip1"),
            run("cargo test -p tonemill-nodes --test tools --locked --target wasm32-wasip1"),
            run(
                "cargo test -p tonemill-nodes --test nodes --locked --target wasm32-wasip1 -- every_node:: every_instrument:: control::",
            ),
        ],
    },
    Part {
        name: "wasm-build",
        about: "everything builds for browsers",
        steps: &[run(
            "cargo build --workspace --locked --target wasm32-unknown-unknown",
        )],
    },
    // Each combination is built with the version of Rust that the manifests name. The tests are left
    // out: what they use asks for a later one.
    Part {
        name: "features",
        about: "every combination of features builds with the lowest supported version of Rust",
        steps: &[run(
            "cargo hack check --workspace --feature-powerset --rust-version --locked",
        )],
    },
    Part {
        name: "dependencies",
        about: "licenses, sources and known weaknesses of dependencies, as in `deny.toml`",
        steps: &[run("cargo deny --workspace --all-features --locked check")],
    },
    // Builds the crates from what was packed, as a user of crates.io would. Examples and the crate for
    // the reports are not published. `tonemill` asks `tonemill-nodes` for a feature, and Cargo looks
    // for that crate on crates.io, as it is marked as not to be published. Once it is there with its
    // features, `tonemill` can be packed here as well. What is not committed is packed too, so that one
    // can check first.
    Part {
        name: "package",
        about: "the crates can be packed for crates.io, and build from that",
        steps: &[Step::Run(Command {
            line: "cargo package --workspace --exclude piece --exclude preset-browser --exclude tonemill --exclude tonemill-reports --exclude xtask --locked --allow-dirty",
            variables: &[],
            // Cargo takes packed crates for unchangeable, and would build with those of the last time.
            is_apart: true,
        })],
    },
    Part {
        name: "reports",
        about: "the pages of the reports, with their tests and the size of their program",
        steps: &[
            run("npm --prefix docs/reports run build"),
            Step::Look(sizes::of_reports),
        ],
    },
    Part {
        name: "preset-browser",
        about: "the page of the preset browser, with its tests and the size of its program",
        steps: &[
            run("npm --prefix examples/preset-browser run build"),
            Step::Look(sizes::of_preset_browser),
        ],
    },
];

/// What runs only when it is named.
pub(crate) static OTHERS: [Part; 4] = [
    Part {
        name: "platform-tests",
        about: "the same as wasm-tests, on the processor of this computer",
        steps: &[
            run("cargo test -p tonemill-core --tests --locked"),
            run("cargo test -p tonemill-nodes --test tools --locked"),
            run(
                "cargo test -p tonemill-nodes --test nodes --locked -- every_node:: every_instrument:: control::",
            ),
        ],
    },
    // `.config/nextest.toml` says which tests it leaves out. Each runs as a program of its own, as the
    // threads of one would wait for each other at every counter.
    Part {
        name: "coverage",
        about: "how many lines of each file the tests run",
        steps: &[
            run_with(
                // Random tests reach all their lines with few cases. Those are the same each time, so that a
                // file cannot fall below its limit by chance.
                // The compiler moves small functions into other crates, where nothing counts them, unless it
                // compiles in increments.
                // Examples would be left out of the report without being named.
                // Counting takes most of the time of the tests, so code that is hardly optimized is as fast, and
                // it is built sooner.
                &[
                    ("CARGO_PROFILE_TEST_OPT_LEVEL", "1"),
                    ("PROPTEST_CASES", "32"),
                    ("PROPTEST_RNG_SEED", "1"),
                    ("CARGO_INCREMENTAL", "1"),
                ],
                "cargo llvm-cov nextest --workspace --no-default-ignore-filename-regex --locked --profile coverage --lcov --output-path target/coverage.lcov",
            ),
            Step::Look(coverage::check),
        ],
    },
    Part {
        name: "breaks",
        about: "a pull request whose title is in TITLE says so if it breaks something for users",
        steps: &[Step::Look(breaks::check)],
    },
    Part {
        name: "all-wasm-tests",
        about: "all tests in WASM, which takes long",
        steps: &[
            run("cargo test --workspace --exclude xtask --tests --locked --target wasm32-wasip1"),
            run("cargo test --workspace --exclude xtask --doc --locked --target wasm32-wasip1"),
        ],
    },
];

/// The sanitizer of the compiler only comes with the compiler of a certain night, which has to be one
/// that is known to work: no release goes out without this check.
const SANITIZER: &[(&str, &str)] = &[
    ("RUSTFLAGS", "-Zsanitizer=realtime --cfg tonemill_sanitizer"),
    ("PROPTEST_CASES", "2000"),
];

const RANDOM: &[(&str, &str)] = &[
    ("PROPTEST_CASES", "40000"),
    ("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", "true"),
];
const RANDOM_EDITS: &[(&str, &str)] = &[
    ("TONEMILL_RANDOM", "edits"),
    ("PROPTEST_CASES", "40000"),
    ("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", "true"),
];

/// What `.github/workflows/weekly.yml` runs.
pub(crate) static WEEKLY: [Part; 6] = [
    Part {
        name: "sanitizer",
        about: "nothing on the audio side waits or asks the system for something",
        steps: &[
            run_with(
                SANITIZER,
                "rustup run --install nightly-2026-12-28 cargo test -p tonemill-core --test all --locked --target host-tuple -- random::",
            ),
            run_with(
                SANITIZER,
                "rustup run --install nightly-2026-12-28 cargo test -p tonemill-nodes --test nodes --locked --target host-tuple -- control::nothing_takes_memory every_instrument::nothing_takes_memory every_node::nothing_takes_memory",
            ),
        ],
    },
    // `crates/tonemill-core/tests/README.md` says what the two kinds of weights are for.
    Part {
        name: "random-tests",
        about: "random graphs, edits and loops, 40,000 of each",
        steps: &[
            run_with(
                RANDOM,
                "cargo test --release -p tonemill-core --test all --locked -- random:: loops::",
            ),
            run_with(
                RANDOM_EDITS,
                "cargo test --release -p tonemill-core --test all --locked -- random::",
            ),
        ],
    },
    Part {
        name: "faults-on-purpose",
        about: "a test notices when the code is changed, for a share of all changes",
        steps: &[Step::Look(weekly::faults_on_purpose)],
    },
    Part {
        name: "lowest-versions",
        about: "the crates build with the lowest versions of dependencies that they ask for",
        steps: &[run(
            "cargo minimal-versions check --workspace --direct --all-features",
        )],
    },
    Part {
        name: "advisories",
        about: "known weaknesses of dependencies",
        steps: &[run(
            "cargo deny --workspace --all-features --locked check advisories",
        )],
    },
    Part {
        name: "speed",
        about: "no node takes a tenth longer than in the last release",
        steps: &[Step::Look(weekly::speed)],
    },
];

pub(crate) fn find(name: &str) -> Option<&'static Part> {
    let mut parts = PARTS.iter().chain(&OTHERS).chain(&WEEKLY);
    parts.find(|part| part.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machines of CI do not have the program.
    const NOT_IN_CI: &str = "workflows";

    /// The parts that a workflow runs, as often as it does.
    fn in_workflow(text: &str) -> Vec<&str> {
        let lines = text.lines().map(str::trim);
        let commands = lines.filter_map(|line| line.strip_prefix("- run: cargo xtask check "));
        let mut parts: Vec<_> = commands.flat_map(str::split_whitespace).collect();
        parts.sort_unstable();
        parts
    }

    #[test]
    fn ci_runs_every_part_and_what_is_only_for_it() {
        let mut expected: Vec<_> = PARTS.iter().map(|part| part.name).collect();
        expected.retain(|name| *name != NOT_IN_CI);
        expected.extend(["coverage", "platform-tests"]);
        expected.sort_unstable();
        let workflow = include_str!("../../.github/workflows/ci.yml");
        assert_eq!(in_workflow(workflow), expected);
    }

    #[test]
    fn every_pull_request_is_asked_whether_it_breaks_something() {
        let workflow = include_str!("../../.github/workflows/title.yml");
        assert_eq!(in_workflow(workflow), ["breaks"]);
    }

    #[test]
    fn all_tests_run_on_every_platform_once_a_day() {
        let workflow = include_str!("../../.github/workflows/daily.yml");
        assert_eq!(in_workflow(workflow), ["all-wasm-tests", "tests"]);
        assert!(workflow.contains("runner: [ubuntu-latest, ubuntu-24.04-arm]"));
    }

    #[test]
    fn what_takes_long_runs_once_a_week() {
        let workflow = include_str!("../../.github/workflows/weekly.yml");
        let mut expected: Vec<_> = WEEKLY.iter().map(|part| part.name).collect();
        expected.sort_unstable();
        assert_eq!(in_workflow(workflow), expected);
    }

    #[test]
    fn the_same_tests_run_on_each_platform() {
        const IN_WASM: &str = " --target wasm32-wasip1";
        let lines = |name| {
            let steps = find(name).expect("it is there").steps.iter();
            let lines = steps.map(|step| match step {
                Step::Run(command) => command.line,
                Step::Look(_) => panic!("only commands"),
            });
            lines.collect::<Vec<_>>()
        };
        for name in ["wasm-tests", "all-wasm-tests"] {
            let mut lines = lines(name).into_iter();
            assert!(lines.all(|line| line.contains(IN_WASM)), "{name}");
        }
        let in_wasm = lines("wasm-tests").into_iter();
        let here: Vec<_> = in_wasm.map(|line| line.replace(IN_WASM, "")).collect();
        assert_eq!(here, lines("platform-tests"));
    }
}

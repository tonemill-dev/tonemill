//! The checks of a pull request. This is the only list of them: CI runs these parts by their names.

use std::io;
use std::path::Path;

use crate::{lists, names, sizes};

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
    pub(crate) variable: Option<(&'static str, &'static str)>,
    /// Whether it builds in a folder of its own that is empty at the start.
    pub(crate) is_apart: bool,
}

const fn run(line: &'static str) -> Step {
    Step::Run(Command {
        line,
        variable: None,
        is_apart: false,
    })
}

pub(crate) static PARTS: [Part; 13] = [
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
        steps: &[Step::Run(Command {
            line: "cargo doc --workspace --no-deps --locked",
            variable: Some(("RUSTDOCFLAGS", "-D warnings")),
            is_apart: false,
        })],
    },
    Part {
        name: "tests",
        about: "all tests",
        steps: &[run("cargo test --workspace --locked")],
    },
    // The reports take long, and the part `reports` runs their program in WASM.
    Part {
        name: "wasm-tests",
        about: "the tests in WASM, with wasmtime",
        steps: &[run(
            "cargo test --workspace --exclude tonemill-reports --locked --target wasm32-wasip1",
        )],
    },
    Part {
        name: "wasm-build",
        about: "everything builds for browsers",
        steps: &[run(
            "cargo build --workspace --locked --target wasm32-unknown-unknown",
        )],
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
            variable: None,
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
    fn ci_runs_every_part_and_the_tests_on_two_processors() {
        let mut expected: Vec<_> = PARTS.iter().map(|part| part.name).collect();
        expected.retain(|name| *name != NOT_IN_CI);
        expected.push("tests");
        expected.sort_unstable();
        let workflow = include_str!("../../.github/workflows/ci.yml");
        assert_eq!(in_workflow(workflow), expected);
    }
}

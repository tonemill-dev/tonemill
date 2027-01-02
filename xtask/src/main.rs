#![doc = include_str!("../README.md")]
#![expect(clippy::print_stdout, reason = "it is there to print")]
#![expect(clippy::print_stderr, reason = "it is there to print")]

mod breaks;
mod coverage;
mod lists;
mod may_release;
mod names;
mod parts;
mod run;
mod sizes;
#[cfg(test)]
mod trial;
mod weekly;

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::available_parallelism;

use parts::{OTHERS, PARTS, Part, WEEKLY, find};

const USAGE: &str = "\
cargo xtask check                    all checks of a pull request
cargo xtask check <part> …           only these
cargo xtask check --at-once <count>  so many parts side by side, 1 for a small computer
cargo xtask may-release              whether a release may go out: ends with 0 if so, 1 if not, 2 if
                                     it could not find out
cargo xtask may-release --report     the same, and opens issues for what somebody has to look at

Parts:";

/// What somebody asked for.
#[derive(Debug)]
struct Request {
    parts: Vec<&'static Part>,
    at_once: usize,
}

/// More side by side than this wait for each other, as Cargo builds one thing at a time in a folder.
const MOST_AT_ONCE: usize = 3;

fn read(arguments: &[String]) -> Result<Request, String> {
    let [command, rest @ ..] = arguments else {
        return Err("a command is missing".to_owned());
    };
    if command != "check" {
        return Err(format!("there is no command {command:?}"));
    }
    // The tests of one part use several threads.
    let threads = available_parallelism().map_or(1, NonZeroUsize::get);
    let mut at_once = (threads / 4).clamp(1, MOST_AT_ONCE);
    let mut chosen = Vec::new();
    let mut rest = rest.iter();
    while let Some(argument) = rest.next() {
        if argument == "--at-once" {
            let count = rest.next().and_then(|count| count.parse().ok());
            at_once = count
                .filter(|count| *count > 0)
                .ok_or("--at-once needs a count")?;
        } else {
            let part = find(argument);
            chosen.push(part.ok_or_else(|| format!("there is no part {argument:?}"))?);
        }
    }
    if chosen.is_empty() {
        chosen.extend(&PARTS);
    }
    Ok(Request {
        parts: chosen,
        at_once,
    })
}

fn main() -> ExitCode {
    // Not `env!`: checkouts that share a target folder share this program too.
    let own = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let Some(root) = own.as_deref().and_then(Path::parent) else {
        eprintln!("start this as `cargo xtask`");
        return ExitCode::FAILURE;
    };
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let words: Vec<_> = arguments.iter().map(String::as_str).collect();
    if let ["may-release"] | ["may-release", "--report"] = words[..] {
        return match may_release::run(root, words.len() > 1) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(2)
            }
        };
    }
    match read(&arguments) {
        Ok(request) => {
            if run::run(root, &request.parts, request.at_once).is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(what) => {
            eprintln!("{what}\n\n{USAGE}");
            for part in &PARTS {
                eprintln!("  {:16} {}", part.name, part.about);
            }
            eprintln!("\nOnly by name:");
            for part in OTHERS.iter().chain(&WEEKLY) {
                eprintln!("  {:16} {}", part.name, part.about);
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(arguments: &[&str]) -> Result<Vec<&'static str>, String> {
        let arguments: Vec<_> = arguments.iter().map(ToString::to_string).collect();
        read(&arguments).map(|request| request.parts.iter().map(|part| part.name).collect())
    }

    #[test]
    fn without_a_name_all_parts_run() {
        assert_eq!(names(&["check"]).expect("a request").len(), PARTS.len());
        assert_eq!(
            names(&["check", "--at-once", "1", "tests", "format"]),
            Ok(vec!["tests", "format"])
        );
        assert_eq!(
            names(&["check", "all-wasm-tests"]),
            Ok(vec!["all-wasm-tests"])
        );
    }

    #[test]
    fn what_is_not_there_is_refused_by_name() {
        assert!(names(&["check", "tset"]).is_err_and(|what| what.contains("tset")));
        for wrong in [
            &[][..],
            &["chekc"],
            &["check", "--at-once"],
            &["check", "--at-once", "0"],
        ] {
            assert!(names(wrong).is_err(), "{wrong:?}");
        }
    }
}

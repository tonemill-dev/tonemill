//! Whether the tests run enough lines of every file.

use std::path::Path;
use std::{fs, io};

use crate::run::ask;

const LIMITS: &str = "xtask/coverage.txt";
const MEASURED: &str = "target/coverage.lcov";

/// In percent, for a file that the list of limits does not name.
const USUAL: u64 = 90;

/// The lines of a file that count, and how many of them have run.
#[derive(Debug, PartialEq)]
struct Lines {
    path: String,
    all: u64,
    run: u64,
}

pub(crate) fn check(root: &Path) -> io::Result<Vec<String>> {
    let limits = fs::read_to_string(root.join(LIMITS))?;
    let measured = fs::read_to_string(root.join(MEASURED))?;
    let sources = ask(root, "git", &["ls-files", "--", "*/src/*.rs"])?;
    let sources: Vec<_> = sources.lines().filter(|path| !is_test(path)).collect();
    Ok(faults(&limits, &sources, &read(root, &measured)))
}

/// Whether a file holds nothing but tests.
fn is_test(path: &str) -> bool {
    path.ends_with("/tests.rs")
}

/// Reads the format of `lcov`, in which each line is a name and a value.
fn read(root: &Path, measured: &str) -> Vec<Lines> {
    let mut files = Vec::new();
    for line in measured.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let count = || value.parse().unwrap_or_default();
        match (name, files.last_mut()) {
            ("SF", _) => {
                let path = Path::new(value);
                let path = path.strip_prefix(root).unwrap_or(path);
                files.push(Lines {
                    path: path.to_string_lossy().replace('\\', "/"),
                    all: 0,
                    run: 0,
                });
            }
            ("LF", Some(file)) => file.all = count(),
            ("LH", Some(file)) => file.run = count(),
            _ => {}
        }
    }
    files
}

/// What the list says about a file.
enum Entry {
    Limit(u64),
    /// Nothing is measured of it. The list has the reason.
    LeftOut,
}

fn entry(line: &str) -> Option<(&str, Entry)> {
    let (path, rest) = line.split_once(' ')?;
    let entry = match rest {
        "left out" => Entry::LeftOut,
        limit => Entry::Limit(limit.parse().ok()?),
    };
    Some((path, entry))
}

fn faults(limits: &str, sources: &[&str], files: &[Lines]) -> Vec<String> {
    let mut faults = Vec::new();
    let mut entries = Vec::new();
    for line in limits.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match entry(line) {
            Some((path, _)) if !sources.contains(&path) => {
                faults.push(format!("{LIMITS}: there is no {path}"));
            }
            Some(entry) => entries.push(entry),
            None => faults.push(format!(
                "{LIMITS}: {line:?} is no path with a limit or `left out`"
            )),
        }
    }
    if sources.is_empty() {
        faults.push("there is no file to measure".to_owned());
    }
    for source in sources {
        let entry = entries.iter().find(|(path, _)| path == source);
        let entry = entry.map_or(&Entry::Limit(USUAL), |(_, entry)| entry);
        let file = files.iter().find(|file| file.path == *source);
        match (entry, file) {
            (Entry::Limit(limit), Some(Lines { all, run, .. })) => {
                if run * 100 < all * limit {
                    faults.push(format!(
                        "{source}: the tests run {run} of {all} lines, and {limit}% are asked for. {LIMITS} says what to do"
                    ));
                }
            }
            (Entry::Limit(_), None) => faults.push(format!(
                "{source}: nothing was measured of it, and {LIMITS} does not leave it out"
            )),
            (Entry::LeftOut, Some(_)) => faults.push(format!(
                "{source}: it was measured, although {LIMITS} leaves it out"
            )),
            (Entry::LeftOut, None) => {}
        }
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(path: &str, all: u64, run: u64) -> Lines {
        let path = path.to_owned();
        Lines { path, all, run }
    }

    #[test]
    fn the_lines_of_each_file_are_read() {
        let measured = "TN:\nSF:/at/a/src/one.rs\nFN:3,name\nDA:3,1\nDA:4,0\nLF:2\nLH:1\nend_of_record\nSF:/at/a/src/two.rs\nLF:7\nLH:7\nend_of_record\n";
        let files = read(Path::new("/at"), measured);
        assert_eq!(
            files,
            [lines("a/src/one.rs", 2, 1), lines("a/src/two.rs", 7, 7)]
        );
    }

    #[test]
    fn each_file_has_to_reach_its_own_limit() {
        let limits = "# Files\n\na.rs 95\nb.rs 80\n";
        let sources = ["a.rs", "b.rs", "c.rs", "empty.rs"];
        let fine = || {
            vec![
                lines("a.rs", 100, 95),
                lines("b.rs", 100, 80),
                lines("c.rs", 100, 90),
                lines("empty.rs", 0, 0),
                lines("of/another/crate.rs", 100, 0),
            ]
        };
        assert_eq!(faults(limits, &sources, &fine()), [""; 0]);
        for (place, limit) in ["95%", "80%", "90%"].into_iter().enumerate() {
            let mut files = fine();
            files[place].run -= 1;
            let found = faults(limits, &sources, &files);
            assert_eq!(found.len(), 1, "{found:?}");
            let is_named = found[0].starts_with(sources[place]) && found[0].contains(limit);
            assert!(is_named, "{found:?}");
        }
    }

    #[test]
    fn a_file_is_measured_unless_the_list_leaves_it_out() {
        let sources = ["a/one.rs", "a/two.rs", "b.rs"];
        let files = [lines("b.rs", 1, 1)];
        let found = faults("a/one.rs left out", &sources, &files);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("a/two.rs: nothing was measured"));
        let left_out = "a/one.rs left out\na/two.rs left out";
        assert_eq!(faults(left_out, &sources, &files), [""; 0]);
        // Once there is something to measure, the reason no longer holds.
        let found = faults(&format!("{left_out}\nb.rs left out"), &sources, &files);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("b.rs: it was measured"));
    }

    #[test]
    fn a_list_that_is_wrong_does_not_pass() {
        assert_eq!(faults("", &[], &[]).len(), 1);
        let files = [lines("a.rs", 1, 1)];
        for limits in ["gone.rs 95", "gone.rs left out", "a.rs", "a.rs many"] {
            assert_eq!(faults(limits, &["a.rs"], &files).len(), 1, "{limits:?}");
        }
    }

    #[test]
    fn files_of_tests_are_not_asked_for() {
        assert!(is_test("crates/a/src/tests.rs") && is_test("crates/a/src/b/tests.rs"));
        assert!(!is_test("crates/a/src/contests.rs") && !is_test("crates/a/src/a.rs"));
    }
}

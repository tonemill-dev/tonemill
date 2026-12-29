//! Whether the programs that pages load stay small.

use std::path::Path;
use std::{fs, io};

const LIMITS: &str = "xtask/sizes.txt";

pub(crate) fn of_reports(root: &Path) -> io::Result<Vec<String>> {
    check(root, "docs/reports/program/bin/tonemill-reports.wasm")
}

pub(crate) fn of_preset_browser(root: &Path) -> io::Result<Vec<String>> {
    check(
        root,
        "examples/preset-browser/program/bin/preset-browser.wasm",
    )
}

fn check(root: &Path, program: &str) -> io::Result<Vec<String>> {
    let limits = fs::read_to_string(root.join(LIMITS))?;
    let bytes = fs::metadata(root.join(program))?.len();
    Ok(fault(&limits, program, bytes).into_iter().collect())
}

fn fault(limits: &str, program: &str, bytes: u64) -> Option<String> {
    let limit = limits
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(name, _)| *name == program)
        .and_then(|(_, limit)| limit.trim().parse::<u64>().ok());
    let Some(limit) = limit else {
        return Some(format!("{LIMITS} has no limit for {program}"));
    };
    (bytes > limit).then(|| {
        format!(
            "{program} has {bytes} bytes, and at most {limit} are allowed. {LIMITS} says what to do"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_may_be_as_large_as_its_limit_and_no_larger() {
        let limits = "# Programs\n\na.wasm 10\nb.wasm 20\n";
        assert_eq!(fault(limits, "b.wasm", 20), None);
        let larger = fault(limits, "b.wasm", 21).expect("a fault");
        for part in ["b.wasm", "21", "20", LIMITS] {
            assert!(larger.contains(part), "{larger}");
        }
    }

    #[test]
    fn a_program_without_a_limit_is_a_fault() {
        for limits in ["", "a.wasm 10", "b.wasm ten"] {
            assert!(fault(limits, "b.wasm", 1).is_some(), "{limits:?}");
        }
    }
}

//! Checks that take long, which `.github/workflows/weekly.yml` runs.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;
use std::{fs, io};

use crate::breaks::latest;
use crate::run::ask;

/// Of so many shares of all changes to the code, one is tried each week. One has about 90 changes,
/// which take some hours.
const SHARES: u64 = 200;

/// Changes the code on purpose, a little and in one place at a time. A test has to notice.
pub(crate) fn faults_on_purpose(root: &Path) -> io::Result<Vec<String>> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let week = now.map_err(io::Error::other)?.as_secs() / (7 * 24 * 60 * 60);
    let share = format!("{}/{SHARES}", week % SHARES);
    println!("Share {share} of all changes.");
    // A test that fails ends the others, so most changes cost little. Each one that hangs is ended.
    let mut command = Command::new("cargo");
    command.args([
        "mutants",
        "--package",
        "tonemill-core",
        "--package",
        "tonemill-nodes",
    ]);
    command.args(["--shard", &share, "--test-tool", "nextest", "--no-times"]);
    command.args(["--output", "target/mutants"]);
    let status = command.current_dir(root).status()?;
    let missed = fs::read_to_string(root.join("target/mutants/mutants.out/missed.txt"));
    let missed: Vec<_> = missed
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    // What it ends with if all were noticed, if some were missed, and if some made a test hang, which
    // is noticed as well.
    if !matches!(status.code(), Some(0 | 2 | 3)) {
        return Err(io::Error::other(format!("{status} from cargo mutants")));
    }
    Ok(missed
        .iter()
        .map(|change| format!("no test notices: {change}"))
        .collect())
}

/// How much longer than in the last release something may take.
const SLOWER: f64 = 1.1;
/// Both versions run in turns, as often as this.
const TURNS: usize = 7;

/// Compares how long each node computes with the last release, on this computer.
pub(crate) fn speed(root: &Path) -> io::Result<Vec<String>> {
    let tags = ask(
        root,
        "git",
        &["tag", "--merged", "HEAD", "--list", "v[0-9]*"],
    )?;
    let Some(release) = latest(&tags) else {
        println!("No release has a tag yet, so there is nothing to compare with.");
        return Ok(Vec::new());
    };
    let folder = root.join("target/speed");
    // What an earlier run has left would be another release.
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    fs::create_dir_all(folder.join("release"))?;
    let source = folder.join("release.tar");
    let source = source.to_string_lossy();
    ask(root, "git", &["archive", "--output", &source, release])?;
    ask(&folder.join("release"), "tar", &["-xf", &source])?;

    let before = build(&folder.join("release"))?;
    let after = build(root)?;
    let mut times = [BTreeMap::new(), BTreeMap::new()];
    for _ in 0..TURNS {
        for (program, times) in [&before, &after].into_iter().zip(&mut times) {
            keep_least(times, &ask(root, program, &["", "2", "3"])?);
        }
    }
    let [before, after] = times;
    println!("ms for a second of sound, {release} and here:");
    for (name, time) in &after {
        let old = before.get(name).map(|time| format!("{time:.3}"));
        println!("{name:28} {:>8} {time:8.3}", old.unwrap_or_default());
    }
    Ok(slower(&before, &after))
}

/// The example that measures, as an application would build it that sets nothing.
fn build(checkout: &Path) -> io::Result<String> {
    let mut command = Command::new("cargo");
    command.args([
        "build",
        "--release",
        "--locked",
        "--package",
        "tonemill-nodes",
    ]);
    command.args(["--example", "speed", "--target-dir", "target/speed-build"]);
    let status = command.current_dir(checkout).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("{status} from cargo build")));
    }
    let program = checkout.join("target/speed-build/release/examples/speed");
    Ok(program.to_string_lossy().into_owned())
}

/// Takes the least times out of what the example prints: a name, the least and the median. The least is
/// the one that was disturbed least.
fn keep_least(times: &mut BTreeMap<String, f64>, printed: &str) {
    for line in printed.lines().skip(1) {
        let mut words: Vec<_> = line.split_whitespace().collect();
        let _ = words.pop();
        let Some(time) = words.pop().and_then(|time| time.parse().ok()) else {
            continue;
        };
        let least = times.entry(words.join(" ")).or_insert(time);
        *least = least.min(time);
    }
}

fn slower(before: &BTreeMap<String, f64>, after: &BTreeMap<String, f64>) -> Vec<String> {
    let mut faults = Vec::new();
    if before.is_empty() || after.is_empty() {
        faults.push("nothing was measured".to_owned());
    }
    for (name, after) in after {
        // What the last release did not have cannot be slower.
        if let Some(before) = before.get(name).filter(|before| *after > *before * SLOWER) {
            let percent = (after / before - 1.0) * 100.0;
            faults.push(format!(
                "{name} takes {percent:.0}% longer than in the last release"
            ));
        }
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_time_of_each_case_is_kept() {
        let mut times = BTreeMap::new();
        keep_least(
            &mut times,
            "ms for each second\nreverb in 5.1      2.500   3.000\nnoise  1.000 1.000\n",
        );
        keep_least(
            &mut times,
            "ms for each second\nreverb in 5.1      2.000   9.000\nnoise  1.500 1.500\n",
        );
        let least = [("reverb in 5.1".to_owned(), 2.0), ("noise".to_owned(), 1.0)];
        assert_eq!(times, least.into());
    }

    #[test]
    fn what_takes_more_than_a_tenth_longer_is_named() {
        let times = |times: &[(&str, f64)]| -> BTreeMap<String, f64> {
            times
                .iter()
                .map(|(name, time)| ((*name).to_owned(), *time))
                .collect()
        };
        let before = times(&[("gone", 1.0), ("noise", 1.0), ("surf", 1.0)]);
        let fine = times(&[("another", 9.0), ("noise", 1.09), ("surf", 0.5)]);
        assert_eq!(slower(&before, &fine), [""; 0]);
        let found = slower(&before, &times(&[("noise", 1.2), ("surf", 1.0)]));
        assert_eq!(found, ["noise takes 20% longer than in the last release"]);
        assert_eq!(slower(&times(&[]), &fine).len(), 1);
    }
}

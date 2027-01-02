//! Whether a pull request breaks something for users although it does not say so: the public
//! interface, and the samples that graphs give.
//!
//! Before version 0.1.0 any release may change anything, so nothing is compared.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::process::Command;

use crate::run::ask;

/// The crates that applications and authors of nodes use.
const CRATES: [&str; 3] = ["tonemill", "tonemill-core", "tonemill-nodes"];

/// A digest as the tests write it, with or without lines between its digits.
const DIGEST: &str = "[0-9A-F]{16}|0x([0-9A-F]{4}_){3}[0-9A-F]{4}";

/// What a description says when samples differ because they were wrong before.
const CORRECTION: &str = "correction";

/// What the program that compares interfaces ends with when it has found a difference that breaks
/// something. With anything else but 0 it could not compare.
const BREAKS: i32 = 100;

/// What a program ended with, if it was not stopped, and what it printed.
type Ended = (Option<i32>, String);

pub(crate) fn check(root: &Path) -> io::Result<Vec<String>> {
    faults(root, &|name| std::env::var(name).ok(), &|arguments| {
        let output = Command::new("cargo")
            .args(arguments)
            .current_dir(root)
            .output()?;
        let printed = [output.stdout, output.stderr].concat();
        let printed = String::from_utf8_lossy(&printed).into_owned();
        Ok((output.status.code(), printed))
    })
}

/// Reads the title and the description of the pull request from `TITLE` and `DESCRIPTION`, and from
/// `BASE` the commit that it is to follow.
fn faults(
    root: &Path,
    variable: &dyn Fn(&str) -> Option<String>,
    cargo: &dyn Fn(&[&str]) -> io::Result<Ended>,
) -> io::Result<Vec<String>> {
    let given = |name| variable(name).ok_or_else(|| io::Error::other(format!("{name} is not set")));
    let (title, description, base) = (given("TITLE")?, given("DESCRIPTION")?, given("BASE")?);

    let released = ask(
        root,
        "git",
        &["tag", "--merged", &base, "--list", "v[0-9]*"],
    )?;
    let Some(release) = latest(&released) else {
        println!("No release has a tag yet, so nothing can break.");
        return Ok(Vec::new());
    };
    if is_early(release) {
        println!("After {release}, any release may change anything.");
        return Ok(Vec::new());
    }
    if says_so(&title) {
        println!("The title says that something breaks.");
        return Ok(Vec::new());
    }

    let mut faults = Vec::new();
    let [then, before, after] = [Some(release), Some(&*base), None]
        .map(|commit| digests(root, commit))
        .map(|digests| digests.map(|lines| digests_in(&lines)));
    let lost = lost(&then?, &before?, &after?);
    if !lost.is_empty() && !description.to_lowercase().contains(CORRECTION) {
        faults.push(format!(
            "graphs sound different than in {release}: the tests no longer have {}. Put a `!` into the title, or say in the description which {CORRECTION} this is",
            lost.join(", ")
        ));
    }

    // Once something has said so, the next release counts as one that breaks. What comes after it would
    // be refused for the same difference.
    let since = ask(
        root,
        "git",
        &["log", "--format=%s", &format!("{release}..{base}")],
    )?;
    if since.lines().any(says_so) {
        println!("The next release breaks something already.");
    } else if !keeps_the_interface(release, cargo)? {
        faults.push(format!(
            "the public interface breaks what worked with {release}. Put a `!` into the title"
        ));
    }
    Ok(faults)
}

/// The tag with the highest version.
pub(crate) fn latest(tags: &str) -> Option<&str> {
    let version = |tag: &str| -> Option<Vec<u64>> {
        let numbers = tag.strip_prefix('v')?.split('.');
        numbers.map(|number| number.parse().ok()).collect()
    };
    let versions = tags.lines().filter_map(|tag| Some((version(tag)?, tag)));
    versions.max().map(|(_, tag)| tag)
}

fn is_early(release: &str) -> bool {
    release.starts_with("v0.0.")
}

/// Whether a title has a `!` before its colon.
fn says_so(title: &str) -> bool {
    title
        .split_once(':')
        .is_some_and(|(prefix, _)| prefix.ends_with('!'))
}

fn digests_in(lines: &str) -> BTreeSet<String> {
    lines
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .map(|word| word.trim_start_matches("0x").replace('_', ""))
        .filter(|word| word.len() == 16 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .collect()
}

/// The digests of the last release that this change takes away. Those that are gone already have been
/// accounted for.
fn lost(
    then: &BTreeSet<String>,
    before: &BTreeSet<String>,
    after: &BTreeSet<String>,
) -> Vec<String> {
    let kept = then.intersection(before);
    kept.filter(|digest| !after.contains(*digest))
        .cloned()
        .collect()
}

/// The lines of the tests with digests in them, at a commit or as the files are.
fn digests(root: &Path, commit: Option<&str>) -> io::Result<String> {
    let mut arguments = vec!["grep", "-hE", DIGEST];
    arguments.extend(commit);
    arguments.extend(["--", "crates/*/tests/*"]);
    ask(root, "git", &arguments)
}

/// Compares with the source of the release. Otherwise a crate that is not on crates.io would be left
/// out.
fn keeps_the_interface(
    release: &str,
    cargo: &dyn Fn(&[&str]) -> io::Result<Ended>,
) -> io::Result<bool> {
    let mut arguments = vec!["semver-checks", "--all-features", "--release-type", "minor"];
    arguments.extend(["--baseline-rev", release]);
    for name in CRATES {
        arguments.extend(["--package", name]);
    }
    println!(
        "Comparing the public interface with {release}. This does not notice an argument whose type has changed: that needs a `!` in the title too."
    );
    let (code, printed) = cargo(&arguments)?;
    match code {
        Some(0) => Ok(true),
        Some(BREAKS) => {
            println!("{printed}");
            Ok(false)
        }
        _ => {
            let code = code.map_or("no code".to_owned(), |code| code.to_string());
            Err(io::Error::other(format!(
                "cargo semver-checks could not compare, and ended with {code}:\n{printed}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::trial::Folder;

    #[test]
    fn the_last_release_has_the_highest_version() {
        assert_eq!(latest(""), None);
        assert_eq!(latest("v1-trial\nvery\n"), None);
        assert_eq!(latest("v0.1.10\nv0.1.9\nv0.0.12\n"), Some("v0.1.10"));
        assert!(is_early("v0.0.12"));
        assert!(!is_early("v0.1.0"));
        assert!(!is_early("v1.0.0"));
    }

    #[test]
    fn only_a_mark_before_the_colon_says_that_something_breaks() {
        for title in ["feat!: a", "fix(core)!: a"] {
            assert!(says_so(title), "{title}");
        }
        for title in ["feat: a", "feat: stop!: a", "feat: a!", "a!"] {
            assert!(!says_so(title), "{title}");
        }
    }

    #[test]
    fn a_digest_is_lost_once_and_by_the_change_that_takes_it() {
        let then = digests_in("\"gain: 0123456789ABCDEF\",\ndigest: 0x54F4_D7C0_1C6A_2D97,");
        let [gain, sine] = ["0123456789ABCDEF", "54F4D7C01C6A2D97"].map(str::to_owned);
        assert_eq!(then, [gain.clone(), sine.clone()].into());
        let only_sine = [sine.clone()].into();
        let renamed = digests_in("\"level: 0123456789ABCDEF\", 54F4D7C01C6A2D97, FFFFFFFFFFFFFFFF");
        assert_eq!(lost(&then, &then, &renamed), [""; 0]);
        assert_eq!(lost(&then, &then, &only_sine), [gain]);
        assert_eq!(lost(&then, &only_sine, &only_sine), [""; 0]);
        // One that no release had may go.
        assert_eq!(lost(&only_sine, &then, &only_sine), [""; 0]);
    }

    const GAIN: &str = "0123456789ABCDEF";
    const SINE: &str = "54F4D7C01C6A2D97";

    /// A repository whose release has two digests, and a commit after it.
    fn released(tag: &str) -> Folder {
        let folder = Folder::new();
        folder.git(&["init", "--quiet"]);
        keep(&folder, &[GAIN, SINE]);
        folder.commit("chore: release");
        folder.git(&["tag", tag]);
        folder.commit("feat: add something");
        folder
    }

    /// Writes a test with these digests.
    fn keep(folder: &Folder, digests: &[&str]) {
        folder.write("crates/one/tests/digests.rs", &digests.join("\n"));
    }

    /// What is found in a pull request with these texts, when the comparison of interfaces ends like this.
    /// It gives as well how often that was asked for.
    fn found(
        folder: &Folder,
        title: &str,
        description: &str,
        code: Option<i32>,
    ) -> (io::Result<Vec<String>>, usize) {
        let asked = Cell::new(0);
        let variable = |name: &str| {
            let value = match name {
                "TITLE" => title,
                "DESCRIPTION" => description,
                _ => "HEAD",
            };
            Some(value.to_owned())
        };
        let faults = faults(folder.path(), &variable, &|arguments| {
            asked.set(asked.get() + 1);
            assert_eq!(arguments[0], "semver-checks");
            let line = arguments.join(" ");
            // A difference that breaks something would pass if the release were a major one.
            assert!(line.contains("--release-type minor"));
            assert!(line.contains("--baseline-rev v0.1.0"));
            assert!(CRATES.iter().all(|name| arguments.contains(name)));
            Ok((code, "what it printed".to_owned()))
        });
        (faults, asked.get())
    }

    #[test]
    fn a_sound_that_changes_has_to_be_announced() {
        let folder = released("v0.1.0");
        let found = |title, description| {
            let (faults, _) = found(&folder, title, description, Some(0));
            faults.expect("everything could be compared")
        };
        assert_eq!(found("feat: a", ""), [""; 0]);
        keep(&folder, &[SINE]);
        let faults = found("feat: a", "More.");
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(faults[0].contains("v0.1.0") && faults[0].contains(GAIN));
        assert!(!faults[0].contains(SINE));
        assert_eq!(found("feat!: a", ""), [""; 0]);
        assert_eq!(found("fix: a", "Correction: it was too loud."), [""; 0]);
        // The next pull request does not have to say it again.
        folder.commit("fix: a");
        assert_eq!(found("feat: b", ""), [""; 0]);
    }

    #[test]
    fn an_interface_that_breaks_has_to_be_announced_once() {
        let folder = released("v0.1.0");
        let (faults, asked) = found(&folder, "feat: a", "", Some(BREAKS));
        let faults = faults.expect("it could be compared");
        assert_eq!((faults.len(), asked), (1, 1), "{faults:?}");
        assert!(faults[0].contains("v0.1.0") && faults[0].contains("`!`"));
        let (faults, asked) = found(&folder, "feat!: a", "", Some(BREAKS));
        assert_eq!((faults.expect("it says so"), asked), (vec![], 0));
        folder.commit("feat!: a");
        let (faults, asked) = found(&folder, "feat: b", "", Some(BREAKS));
        assert_eq!((faults.expect("a says so"), asked), (vec![], 0));
    }

    #[test]
    fn a_comparison_that_fails_is_no_break() {
        let folder = released("v0.1.0");
        for code in [Some(1), Some(101), None] {
            let (faults, _) = found(&folder, "feat: a", "", code);
            let error = faults.expect_err("nothing was compared").to_string();
            assert!(error.contains("what it printed"), "{error}");
        }
        let nothing_given = faults(folder.path(), &|_| None, &|_| Ok((Some(0), String::new())));
        assert!(nothing_given.is_err_and(|error| error.to_string().contains("TITLE")));
    }

    #[test]
    fn before_0_1_0_nothing_is_compared() {
        for tag in ["v0.0.9", "trial"] {
            let folder = released(tag);
            keep(&folder, &[]);
            let (faults, asked) = found(&folder, "feat: a", "", Some(BREAKS));
            assert_eq!((faults.expect("nothing is asked"), asked), (vec![], 0));
        }
    }
}

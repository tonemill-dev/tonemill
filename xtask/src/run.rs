//! Runs parts side by side, and says at the end which failed.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Instant, SystemTime};

use crate::parts::{Command, Part, Step};

/// How much of the output of a part that failed is shown. All of it is in its file.
const LINES: usize = 60;

/// Where the output of a part goes.
enum Output<'a> {
    /// To whoever started this, at once.
    Shown,
    /// Into this file, as that of several parts would be mixed.
    Kept(&'a File),
}

/// Gives the names of the parts that failed.
pub(crate) fn run(root: &Path, parts: &[&'static Part], at_once: usize) -> Vec<&'static str> {
    let built = std::env::var_os("CARGO_TARGET_DIR").map_or("target".into(), PathBuf::from);
    let folder = root.join(built).join("check");
    let failed = if let [part] = parts {
        match work(root, &folder, part, &Output::Shown) {
            Ok(()) => Vec::new(),
            Err(why) => {
                println!("{}: {why}", part.name);
                vec![part.name]
            }
        }
    } else {
        side_by_side(root, &folder, parts, at_once)
    };
    if failed.is_empty() {
        if parts.len() > 1 {
            println!("All {} parts passed.", parts.len());
        }
        return failed;
    }
    let names = failed.join(" ");
    println!(
        "\n{} of {} failed. Once more: cargo xtask check {names}",
        failed.len(),
        parts.len()
    );
    failed
}

/// The names of the parts that failed, in the order of the list.
fn side_by_side(
    root: &Path,
    folder: &Path,
    parts: &[&'static Part],
    at_once: usize,
) -> Vec<&'static str> {
    let waiting = Mutex::new(parts.iter());
    let failed = Mutex::new(Vec::new());
    let next = || waiting.lock().expect("no part panics").next();
    thread::scope(|scope| {
        for _ in 0..at_once.min(parts.len()) {
            scope.spawn(|| {
                while let Some(part) = next() {
                    let start = Instant::now();
                    let log = folder.join(format!("{}.log", part.name));
                    let result = in_file(root, folder, part, &log);
                    let seconds = start.elapsed().as_secs();
                    let mut failed = failed.lock().expect("no part panics");
                    match result {
                        Ok(()) => println!("passed  {} ({seconds} s)", part.name),
                        Err(why) => {
                            println!("FAILED  {} ({seconds} s): {why}", part.name);
                            failed.push((part.name, log));
                        }
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().expect("no part panics");
    failed.sort_by_key(|(name, _)| parts.iter().position(|part| part.name == *name));
    for (name, log) in &failed {
        println!("\n== {name}, the end of {}", log.display());
        // Not every program writes text without a fault.
        let text = fs::read(log).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<_> = text.lines().collect();
        println!("{}", lines[lines.len().saturating_sub(LINES)..].join("\n"));
    }
    failed.into_iter().map(|(name, _)| name).collect()
}

fn in_file(root: &Path, folder: &Path, part: &Part, log: &Path) -> Result<(), String> {
    let file = fs::create_dir_all(folder).and_then(|()| File::create(log));
    let file = file.map_err(|error| format!("{}: {error}", log.display()))?;
    work(root, folder, part, &Output::Kept(&file))
}

fn work(root: &Path, folder: &Path, part: &Part, output: &Output<'_>) -> Result<(), String> {
    part.steps.iter().try_for_each(|step| match step {
        Step::Run(command) => start(root, folder, command, output),
        Step::Look(look) => {
            let faults = look(root).map_err(|error| error.to_string())?;
            if faults.is_empty() {
                return Ok(());
            }
            let text = faults.join("\n") + "\n";
            match output {
                Output::Shown => print!("{text}"),
                Output::Kept(file) => {
                    let written = (&**file).write_all(text.as_bytes());
                    written.map_err(|error| error.to_string())?;
                }
            }
            Err(format!("faults: {}", faults.len()))
        }
    })
}

fn start(root: &Path, folder: &Path, command: &Command, output: &Output<'_>) -> Result<(), String> {
    let mut words = command.line.split_whitespace();
    let program = match words.next().expect("a command has a program") {
        // The one that npm installs is a script, which Windows only starts by its whole name.
        "npm" if cfg!(windows) => "npm.cmd",
        program => program,
    };
    let mut process = process::Command::new(program);
    process.args(words).current_dir(root);
    process.envs(command.variables.iter().copied());
    if command.is_apart {
        let apart = folder.join("apart");
        match fs::remove_dir_all(&apart) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!("{}: {error}", apart.display()));
            }
            // An empty folder is not enough. Outside of it, Cargo keeps the sources of packed crates by
            // the path of the folder, and would take those of the last time.
            _ => process.env("CARGO_TARGET_DIR", apart.join(now())),
        };
    }
    match output {
        Output::Shown => println!("{}", command.line),
        Output::Kept(file) => {
            let copy = || file.try_clone().map_err(|error| error.to_string());
            process.stdin(Stdio::null()).stdout(copy()?).stderr(copy()?);
        }
    }
    let mut without_test = asked_for(command.line);
    let status = if without_test.is_empty() {
        process.status()
    } else {
        passing_on(&mut process, output, |line| {
            without_test.retain(|name| !has_passed(line, name));
        })
    };
    match status {
        Ok(status) if status.success() && !without_test.is_empty() => Err(format!(
            "no test ran for {} in {}",
            without_test.join(", "),
            command.line
        )),
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{status} from {}", command.line)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(format!("{program} is not installed"))
        }
        Err(error) => Err(format!("{program}: {error}")),
    }
}

/// The names after `--` of `cargo test`, which runs the tests that have one of them. If there is none, it
/// succeeds all the same.
fn asked_for(line: &str) -> Vec<&str> {
    match line.split_once(" -- ") {
        Some((command, names)) if command.contains("cargo test") => {
            names.split_whitespace().collect()
        }
        _ => Vec::new(),
    }
}

/// Whether a line of the output says that a test with this in its name has passed.
fn has_passed(line: &str, name: &str) -> bool {
    let test = line.strip_prefix("test ");
    let test = test.and_then(|line| line.strip_suffix(" ... ok"));
    test.is_some_and(|test| test.contains(name))
}

/// Runs a program, and looks at each line that it prints before that goes where it belongs.
fn passing_on(
    process: &mut process::Command,
    output: &Output<'_>,
    mut look: impl FnMut(&str),
) -> io::Result<process::ExitStatus> {
    let mut child = process.stdout(Stdio::piped()).spawn()?;
    let printed = child.stdout.take().expect("it was asked for");
    for line in BufReader::new(printed).split(b'\n') {
        // Not every program writes text without a fault.
        let line = line?;
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end_matches('\r');
        look(line);
        match output {
            Output::Shown => println!("{line}"),
            Output::Kept(file) => writeln!(&**file, "{line}")?,
        }
    }
    child.wait()
}

/// What a program prints, which has to succeed.
pub(crate) fn ask(folder: &Path, program: &str, arguments: &[&str]) -> io::Result<String> {
    let output = process::Command::new(program)
        .args(arguments)
        .current_dir(folder)
        .output()
        .map_err(|error| io::Error::other(format!("{program}: {error}")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&output.stderr);
    let first = arguments.first().unwrap_or(&"");
    Err(io::Error::other(format!(
        "{program} {first}: {}, {why}",
        output.status
    )))
}

/// A name that no folder had before.
fn now() -> String {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default().as_nanos().to_string()
}

// WASM has no processes and no threads.
#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::trial::Folder;

    const fn part(name: &'static str, steps: &'static [Step]) -> Part {
        Part {
            name,
            about: "",
            steps,
        }
    }

    const fn command(line: &'static str) -> Step {
        Step::Run(Command {
            line,
            variables: &[],
            is_apart: false,
        })
    }

    static FINE: Part = part(
        "fine",
        &[command("cargo --version"), Step::Look(|_| Ok(vec![]))],
    );
    static FAULT: Part = part(
        "fault",
        &[
            Step::Look(|_| Ok(vec!["wrong".to_owned()])),
            command("cargo --version"),
        ],
    );
    static FAILS: Part = part("fails", &[command("cargo --no-such-option")]);
    static MISSING: Part = part("missing", &[command("no-such-program")]);
    static UNREAD: Part = part(
        "unread",
        &[Step::Look(|_| Err(io::Error::other("no file")))],
    );

    #[test]
    fn what_fails_is_named_alone_and_beside_others() {
        // Logs go into the folder in which everything is built.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = root.parent().expect("the folder of the repository");
        assert_eq!(run(root, &[&FINE], 1), [""; 0]);
        for one in [&FAULT, &FAILS, &MISSING, &UNREAD] {
            assert_eq!(run(root, &[one], 1), [one.name]);
        }
        for at_once in [1, 3] {
            let all = [&FAILS, &FINE, &FAULT, &MISSING, &UNREAD];
            let failed = run(root, &all, at_once);
            assert_eq!(failed, ["fails", "fault", "missing", "unread"]);
            assert_eq!(run(root, &[&FINE, &FINE], at_once), [""; 0]);
        }
    }

    // It succeeds without running a test, as when none has that name.
    static NO_TEST: Part = part(
        "no-test",
        &[command("cargo --version cargo test -- random::")],
    );

    #[test]
    fn a_test_that_is_asked_for_has_to_run() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = root.parent().expect("the folder of the repository");
        assert_eq!(run(root, &[&NO_TEST], 1), ["no-test"]);
        assert_eq!(run(root, &[&FINE, &NO_TEST], 1), ["no-test"]);
    }

    #[test]
    fn each_line_is_looked_at_and_passed_on() {
        let folder = Folder::new();
        let log = folder.path().join("log");
        let file = File::create(&log).expect("a file");
        let mut process = process::Command::new("cargo");
        let mut lines = Vec::new();
        let look = |line: &str| lines.push(line.to_owned());
        let status = passing_on(process.arg("--version"), &Output::Kept(&file), look);
        assert!(status.expect("cargo runs").success());
        assert!(lines[0].starts_with("cargo "), "{lines:?}");
        let kept = fs::read_to_string(&log).expect("the file");
        assert_eq!(kept, lines.join("\n") + "\n");
    }

    #[test]
    fn only_a_test_that_has_passed_counts() {
        let line = "cargo test -p a --test all --locked -- random:: loops::";
        assert_eq!(asked_for(line), ["random::", "loops::"]);
        for other in ["cargo test -p a --locked", "cargo clippy -- -D warnings"] {
            assert_eq!(asked_for(other), [""; 0]);
        }
        assert!(has_passed("test random::edits ... ok", "random::"));
        for line in [
            "test random::edits ... ignored",
            "test random::edits ... FAILED",
            "test loops::edits ... ok",
            "     Running random::edits ... ok",
        ] {
            assert!(!has_passed(line, "random::"), "{line}");
        }
    }

    #[test]
    fn a_program_that_is_asked_gives_what_it_prints_or_why_it_failed() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let version = ask(here, "cargo", &["--version"]).expect("it has one");
        assert!(version.starts_with("cargo "));
        let error = ask(here, "cargo", &["--no-such-option"]).expect_err("it has none");
        assert!(error.to_string().contains("no-such-option"), "{error}");
        let error = ask(here, "no-such-program", &[]).expect_err("it is not there");
        assert!(error.to_string().contains("no-such-program"), "{error}");
    }

    #[test]
    fn what_builds_apart_finds_nothing_of_the_last_time() {
        static APART: Part = part(
            "apart",
            &[Step::Run(Command {
                line: "cargo --version",
                variables: &[],
                is_apart: true,
            })],
        );
        let folder = Folder::new();
        folder.write("apart/1/left-over", "");
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(work(root, folder.path(), &APART, &Output::Shown), Ok(()));
        assert!(!folder.path().join("apart").exists());
    }
}

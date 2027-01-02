//! Whether a release may go out, and which of the weekly checks somebody has to look at.
//!
//! The weekly checks cannot say this themselves: a run that is missing or was cut off tells nothing.
//!
//! Anybody can name a branch `main` in a copy of this repository, and run changed workflows on it by a
//! pull request. So nothing here trusts the name of a branch alone.

use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

use crate::run::ask;

/// Gives what a program prints, which has to succeed.
type Ask<'a> = &'a dyn Fn(&str, &[&str]) -> io::Result<String>;

const WORKFLOW: &str = "weekly.yml";
/// The account of a workflow that has no other.
const REPORTER: &str = "github-actions[bot]";
/// A job of the weekly workflow, by its name there.
#[derive(Debug)]
struct Check {
    name: &'static str,
    /// Whether nothing is released without a success of it. It looks for faults on the audio side.
    is_needed: bool,
}

const CHECKS: [Check; 6] = [
    Check {
        name: "Real-time sanitizer",
        is_needed: true,
    },
    Check {
        name: "Random tests",
        is_needed: true,
    },
    Check {
        name: "Faults on purpose",
        is_needed: false,
    },
    Check {
        name: "Lowest versions of dependencies",
        is_needed: false,
    },
    Check {
        name: "Known weaknesses",
        is_needed: false,
    },
    Check {
        name: "Speed",
        is_needed: false,
    },
];

const DAY: u64 = 24 * 60 * 60;
/// How old the run of a check that is needed may be: a week, and room for one that is late.
const OLDEST: u64 = 10 * DAY;
/// Checks run on the day before a release, so one that is older has been left out once.
const WEEK: u64 = 7 * DAY;

/// A job in a run that has finished.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    job: String,
    /// In seconds, as the clock of a computer counts them.
    began: u64,
    conclusion: String,
    page: String,
}

/// What an issue says.
#[derive(Debug, PartialEq)]
struct Issue {
    title: String,
    text: String,
}

/// Says what stands in the way, and with `report` opens issues for it. Gives whether a release may go
/// out.
pub(crate) fn run(root: &Path, report: bool) -> io::Result<bool> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_err(io::Error::other)?.as_secs();
    let ask: Ask<'_> = &|program, arguments| ask(root, program, arguments);
    let may = decide(root, ask, now, report)?;
    println!("A release {} go out.", if may { "may" } else { "may not" });
    Ok(may)
}

fn decide(root: &Path, ask: Ask<'_>, now: u64, report: bool) -> io::Result<bool> {
    let tell = |issue: &Issue| {
        println!("{}\n{}\n", issue.title, issue.text);
        if report { open(ask, issue) } else { Ok(()) }
    };
    let runs = runs(ask)?;
    // Before anything else is asked, which could fail and end this.
    judge(&runs, now).iter().try_for_each(tell)?;
    let stops = CHECKS.iter().filter(|check| check.is_needed);
    let mut reasons: Vec<_> = stops
        .filter_map(|check| missing(check, &runs, now))
        .collect();

    let manifests = crates(root)?;
    reasons.extend(needs_unpublished(&manifests));
    for (name, _) in manifests.iter().filter(|(_, text)| is_published(text)) {
        if index(ask, name)?.is_none() {
            reasons.push(format!(
                "crates.io does not know the crate {name}, which needs a first version by hand"
            ));
        }
    }

    if !reasons.is_empty() {
        tell(&Issue {
            title: "No release can go out".to_owned(),
            text: format!("- {}", reasons.join("\n- ")),
        })?;
    }
    Ok(reasons.is_empty())
}

/// An issue for each check that has not succeeded lately.
fn judge(runs: &[Run], now: u64) -> Vec<Issue> {
    let fault = |check: &Check| {
        let text = match latest(check, runs) {
            None => "It has not run yet.".to_owned(),
            Some(run) if run.conclusion != "success" => {
                format!("Its latest run ended as *{}*: {}", run.conclusion, run.page)
            }
            Some(run) if now.saturating_sub(run.began) > WEEK => {
                format!(
                    "It has not run for more than a week. The latest run: {}",
                    run.page
                )
            }
            Some(_) => return None,
        };
        Some(Issue {
            title: format!("Weekly check: {}", check.name),
            text,
        })
    };
    CHECKS.iter().filter_map(fault).collect()
}

/// Why a check that is needed stands in the way of a release.
fn missing(check: &Check, runs: &[Run], now: u64) -> Option<String> {
    let name = check.name;
    match latest(check, runs) {
        Some(run) if run.conclusion != "success" => Some(format!(
            "{name}: the latest run has not succeeded, {}",
            run.page
        )),
        Some(run) if now.saturating_sub(run.began) <= OLDEST => None,
        _ => Some(format!("{name}: no run has begun in the last ten days")),
    }
}

/// The latest run in which a check had its turn.
fn latest<'a>(check: &Check, runs: &'a [Run]) -> Option<&'a Run> {
    let runs = runs.iter().filter(|run| run.job == check.name);
    runs.filter(|run| run.conclusion != "skipped")
        .max_by_key(|run| run.began)
}

/// A run of the weekly workflow.
#[derive(Debug)]
struct Started {
    event: String,
    /// Whether its commit is from this repository, and not from a copy of somebody.
    is_own: bool,
    is_on_main: bool,
}

/// Whether a run is one of the checks. A pull request could run others under their name.
fn counts(run: &Started) -> bool {
    let is_asked_for = EVENTS.contains(&run.event.as_str());
    is_asked_for && run.is_own && run.is_on_main
}

const EVENTS: [&str; 2] = ["schedule", "workflow_dispatch"];

/// The jobs of the latest runs on `main` that have finished.
fn runs(ask: Ask<'_>) -> io::Result<Vec<Run>> {
    // When a run is started once more it keeps the time at which it was created, as it keeps its commit.
    let fields = ".workflow_runs[] | [.id, (.created_at | fromdate), .html_url, .event, .head_repository.full_name == .repository.full_name, .head_sha] | @tsv";
    let mut runs = Vec::new();
    // Each event for itself, so that many runs of another kind do not push these out of the list.
    for event in EVENTS {
        let path = format!(
            "repos/{{owner}}/{{repo}}/actions/workflows/{WORKFLOW}/runs?event={event}&branch=main&status=completed&per_page=5"
        );
        for line in ask("gh", &["api", &path, "--jq", fields])?.lines() {
            let [id, began, page, event, is_own, commit] = cells(line)?;
            let began = began.parse().map_err(io::Error::other)?;
            let started = Started {
                event: event.to_owned(),
                is_own: is_own == "true",
                is_on_main: is_on_main(ask, commit),
            };
            if !counts(&started) {
                println!("This is no run of a check: {page}");
                continue;
            }
            let path = format!("repos/{{owner}}/{{repo}}/actions/runs/{id}/jobs");
            let fields = ".jobs[] | [.name, .conclusion] | @tsv";
            let jobs = ask("gh", &["api", "--paginate", &path, "--jq", fields])?;
            // One that could not start has none. It would be wrong to go by the run before it.
            if jobs.is_empty() {
                runs.extend(CHECKS.iter().map(|check| Run {
                    job: check.name.to_owned(),
                    began,
                    conclusion: "run without jobs".to_owned(),
                    page: page.to_owned(),
                }));
            }
            for line in jobs.lines() {
                let [job, conclusion] = cells(line)?.map(str::to_owned);
                let page = page.to_owned();
                runs.push(Run {
                    job,
                    began,
                    conclusion,
                    page,
                });
            }
        }
    }
    Ok(runs)
}

/// One that is not known here is not.
fn is_on_main(ask: Ask<'_>, commit: &str) -> bool {
    let arguments = ["merge-base", "--is-ancestor", commit, "origin/main"];
    ask("git", &arguments).is_ok()
}

fn cells<const COUNT: usize>(line: &str) -> io::Result<[&str; COUNT]> {
    let cells: Vec<_> = line.split('\t').collect();
    let wrong = |_| io::Error::other(format!("gh gave {line:?}, and not {COUNT} values"));
    cells.try_into().map_err(wrong)
}

/// The crates of this repository by their names, with their manifests.
fn crates(root: &Path) -> io::Result<Vec<(String, String)>> {
    let mut manifests = Vec::new();
    for entry in fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        let text = fs::read_to_string(entry.path().join("Cargo.toml"))?;
        manifests.push((entry.file_name().to_string_lossy().into_owned(), text));
    }
    manifests.sort();
    Ok(manifests)
}

fn is_published(manifest: &str) -> bool {
    !manifest
        .lines()
        .any(|line| line.trim() == "publish = false")
}

/// Crates that need another which is not published. A release would end halfway.
fn needs_unpublished(manifests: &[(String, String)]) -> Vec<String> {
    let (published, others): (Vec<_>, Vec<_>) =
        manifests.iter().partition(|(_, text)| is_published(text));
    let needs = |text: &str, other: &str| {
        text.lines()
            .filter_map(|line| line.strip_prefix(other))
            .any(|rest| rest.starts_with(['.', ' ', '=']))
    };
    let mut reasons = Vec::new();
    for (name, text) in published {
        for (other, _) in others.iter().filter(|(other, _)| needs(text, other)) {
            reasons.push(format!("{name} needs {other}, which has `publish = false`"));
        }
    }
    reasons
}

/// What the index from which Cargo reads has about a crate, if crates.io knows it: a line of JSON for each
/// version.
fn index(ask: Ask<'_>, name: &str) -> io::Result<Option<String>> {
    let place = index_path(name);
    let page = format!("https://index.crates.io/{place}");
    let answer = ask(
        "curl",
        &[
            "--silent",
            "--show-error",
            "--retry",
            "3",
            "--write-out",
            "\n%{http_code}",
            &page,
        ],
    )?;
    match answer.rsplit_once('\n') {
        Some((versions, "200")) => Ok(Some(versions.to_owned())),
        Some((_, "404")) => Ok(None),
        _ => Err(io::Error::other(format!("{page} answers {answer}"))),
    }
}

/// The index has a folder for the first two letters of a name, and in it one for the next two.
fn index_path(name: &str) -> String {
    format!("{}/{}/{name}", &name[..2], &name[2..4])
}

/// Opens an issue, or adds to the open one unless that says the same already. Anybody can write an issue
/// with the same title, or the same text below one. So only what the workflow wrote counts.
fn open(ask: Ask<'_>, issue: &Issue) -> io::Result<()> {
    let Issue { title, text } = issue;
    // Pull requests are in this list too.
    let path =
        format!("repos/{{owner}}/{{repo}}/issues?state=open&creator={REPORTER}&per_page=100");
    let fields = format!(
        ".[] | select(.pull_request == null and .user.login == \"{REPORTER}\") | [.number, .title] | @tsv"
    );
    let listed = ask("gh", &["api", "--paginate", &path, "--jq", &fields])?;
    let mut number = None;
    for line in listed.lines() {
        let [found, name] = cells(line)?;
        if name == title {
            number = Some(found);
        }
    }
    let Some(number) = number else {
        ask("gh", &["issue", "create", "--title", title, "--body", text])?;
        return Ok(());
    };
    let path = format!("repos/{{owner}}/{{repo}}/issues/{number}");
    let mut said = ask("gh", &["api", &path, "--jq", ".body"])?;
    let path = format!("{path}/comments?per_page=100");
    let fields = format!(".[] | select(.user.login == \"{REPORTER}\") | .body");
    said += &ask("gh", &["api", "--paginate", &path, "--jq", &fields])?;
    if !said.replace('\r', "").contains(text.as_str()) {
        ask("gh", &["issue", "comment", number, "--body", text])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::trial::Folder;

    const NOW: u64 = 100 * DAY;

    /// Runs of every check that began some days ago and succeeded, except that one of them is changed.
    fn runs(days: u64) -> Vec<Run> {
        let run = |check: &Check| Run {
            job: check.name.to_owned(),
            began: NOW - days * DAY,
            conclusion: "success".to_owned(),
            page: format!("page {days}"),
        };
        CHECKS.iter().map(run).collect()
    }

    fn reasons(runs: &[Run]) -> Vec<String> {
        let needed = CHECKS.iter().filter(|check| check.is_needed);
        needed
            .filter_map(|check| missing(check, runs, NOW))
            .collect()
    }

    fn titles(runs: &[Run]) -> Vec<String> {
        let issues = judge(runs, NOW).into_iter();
        issues.map(|issue| issue.title).collect()
    }

    #[test]
    fn the_workflow_has_these_checks() {
        let workflow = include_str!("../../.github/workflows/weekly.yml");
        let names = workflow
            .lines()
            .filter_map(|line| line.strip_prefix("    name: "));
        let checks: Vec<_> = CHECKS.iter().map(|check| check.name).collect();
        assert_eq!(names.collect::<Vec<_>>(), checks);
    }

    #[test]
    fn a_success_counts_for_ten_days_and_is_asked_for_after_a_week() {
        for days in [0, 1, 7] {
            assert_eq!(reasons(&runs(days)), [""; 0], "{days}");
            assert_eq!(titles(&runs(days)), [""; 0], "{days}");
        }
        assert_eq!(reasons(&runs(10)), [""; 0]);
        assert_eq!(titles(&runs(10)).len(), CHECKS.len());
        assert_eq!(reasons(&runs(11)).len(), 2);
        assert_eq!(titles(&runs(11)).len(), CHECKS.len());
    }

    #[test]
    fn whatever_is_no_success_opens_an_issue_and_some_of_it_stops_a_release() {
        // A job that runs into its time limit is cancelled, or timed out.
        for conclusion in ["failure", "cancelled", "timed_out", "startup_failure"] {
            for (place, check) in CHECKS.iter().enumerate() {
                let mut runs = runs(1);
                conclusion.clone_into(&mut runs[place].conclusion);
                let issue = [format!("Weekly check: {}", check.name)];
                assert_eq!(titles(&runs), issue, "{conclusion}");
                assert_eq!(!reasons(&runs).is_empty(), check.is_needed, "{conclusion}");
            }
        }
    }

    #[test]
    fn a_check_that_has_never_run_has_not_succeeded() {
        assert_eq!(titles(&[]).len(), CHECKS.len());
        assert_eq!(reasons(&[]).len(), 2);
        let mut skipped = runs(1);
        "skipped".clone_into(&mut skipped[0].conclusion);
        assert_eq!(titles(&skipped), ["Weekly check: Real-time sanitizer"]);
        assert_eq!(reasons(&skipped).len(), 1);
    }

    #[test]
    fn only_the_latest_run_counts() {
        let [mut failed, succeeded] = [runs(3), runs(2)];
        "failure".clone_into(&mut failed[0].conclusion);
        let earlier = [failed.clone(), succeeded].concat();
        assert_eq!(reasons(&earlier), [""; 0]);
        let later = [runs(4), failed].concat();
        assert_eq!(reasons(&later).len(), 1);
        assert!(reasons(&later)[0].contains("page 3"));
        assert_eq!(titles(&later), ["Weekly check: Real-time sanitizer"]);
    }

    #[test]
    fn a_crate_that_is_published_needs_only_others_that_are() {
        let manifest = |name: &str, text: &str| (name.to_owned(), text.to_owned());
        let core = manifest("t-core", "[dependencies]\nlibm.workspace = true");
        let closed = manifest("t-nodes", "publish = false\n[dependencies]\nt-core = \"1\"");
        let open = manifest("t-nodes", "[dependencies]\nt-core = \"1\"");
        let feature = "[features]\nnodes = [\"dep:t-nodes\"]\n";
        for dependency in ["t-nodes.workspace = true", "t-nodes = { optional = true }"] {
            let whole = manifest("t", &format!("{feature}[dependencies]\n{dependency}"));
            let stopped = needs_unpublished(&[whole.clone(), core.clone(), closed.clone()]);
            assert_eq!(stopped, ["t needs t-nodes, which has `publish = false`"]);
            let fine = needs_unpublished(&[whole, core.clone(), open.clone()]);
            assert_eq!(fine, [""; 0]);
        }
        let unrelated = manifest("t", &format!("{feature}t-nodes-more = \"1\""));
        assert_eq!(needs_unpublished(&[unrelated, core, closed]), [""; 0]);
    }

    #[test]
    fn a_run_that_a_pull_request_started_is_no_check() {
        let started = |event: &str, is_own, is_on_main| Started {
            event: event.to_owned(),
            is_own,
            is_on_main,
        };
        for event in EVENTS {
            assert!(counts(&started(event, true, true)), "{event}");
            assert!(!counts(&started(event, false, true)), "{event}");
            assert!(!counts(&started(event, true, false)), "{event}");
        }
        // The branch `main` of a copy, whose own weekly workflow does nothing and succeeds.
        assert!(!counts(&started("pull_request", false, false)));
        assert!(!counts(&started("pull_request", true, true)));
    }

    #[test]
    fn a_crate_is_found_in_the_index_by_its_first_letters() {
        assert_eq!(index_path("tonemill-core"), "to/ne/tonemill-core");
    }

    /// A run of the weekly workflow on GitHub.
    #[derive(Clone)]
    struct Weekly {
        days: u64,
        event: &'static str,
        branch: &'static str,
        status: &'static str,
        is_own: bool,
        commit: &'static str,
        /// What each of its jobs ended with, if it has any.
        conclusion: Option<&'static str>,
    }

    const SCHEDULED: Weekly = Weekly {
        days: 1,
        event: "schedule",
        branch: "main",
        status: "completed",
        is_own: true,
        commit: "on-main",
        conclusion: Some("success"),
    };

    /// An issue, or a comment below it.
    #[derive(Clone)]
    struct Said {
        author: &'static str,
        title: String,
        text: String,
        comments: Vec<(&'static str, String)>,
    }

    fn said(author: &'static str, title: &str, text: &str) -> Said {
        let (title, text) = (title.to_owned(), text.to_owned());
        let comments = Vec::new();
        Said {
            author,
            title,
            text,
            comments,
        }
    }

    /// Answers like `gh`, `git` and `curl`. It looks for what a request filters by, and gives everything if
    /// that is missing.
    struct World {
        weekly: Vec<Weekly>,
        issues: RefCell<Vec<Said>>,
        /// The version that crates.io has of each crate, unless it does not answer.
        uploaded: Option<Vec<(&'static str, &'static str)>>,
    }

    impl World {
        /// Nothing stands in the way, and nothing is to be published.
        fn fine() -> Self {
            Self {
                weekly: vec![SCHEDULED],
                issues: RefCell::default(),
                uploaded: Some(vec![("t-core", "0.0.2"), ("t-nodes", "0.0.2")]),
            }
        }

        fn answer(&self, program: &str, arguments: &[&str]) -> io::Result<String> {
            let refused = || io::Error::other(format!("{program} {arguments:?}"));
            let path = arguments
                .iter()
                .find(|argument| argument.starts_with("repos/"));
            match (program, arguments, path) {
                ("git", ["merge-base", _, commit, "origin/main"], _) => {
                    let is_there = *commit == "on-main";
                    is_there.then(String::new).ok_or_else(refused)
                }
                ("curl", [.., page], _) => {
                    let uploaded = self.uploaded.as_ref().ok_or_else(refused)?;
                    let name = page.rsplit('/').next().unwrap_or_default();
                    let version = uploaded.iter().find(|(found, _)| *found == name);
                    Ok(version.map_or("\n404".to_owned(), |(_, version)| {
                        format!("{{\"vers\":\"{version}\"}}\n200")
                    }))
                }
                ("gh", ["issue", "create", "--title", title, "--body", text], _) => {
                    self.issues.borrow_mut().push(said(REPORTER, title, text));
                    Ok(String::new())
                }
                ("gh", ["issue", "comment", number, "--body", text], _) => {
                    let place: usize = number.parse().map_err(io::Error::other)?;
                    let comment = (REPORTER, (*text).to_owned());
                    self.issues.borrow_mut()[place].comments.push(comment);
                    Ok(String::new())
                }
                ("gh", [.., fields], Some(path)) => self.page(path, fields).ok_or_else(refused),
                _ => Err(refused()),
            }
        }

        /// What `gh api` gives of a page after it has taken these fields out of it.
        fn page(&self, path: &str, fields: &str) -> Option<String> {
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            let asks = |name: &str, value: &str| {
                let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
                pairs.all(|(found, wanted)| found != name || wanted == value)
            };
            let is_meant = |author: &str| {
                let filters = fields.contains(".user.login == \"");
                !filters || fields.contains(&format!(".user.login == \"{author}\""))
            };
            let path: Vec<_> = path.split('/').skip(3).collect();
            let issues = self.issues.borrow();
            let lines: Vec<_> = match path[..] {
                ["actions", "workflows", WORKFLOW, "runs"] => {
                    let runs = self.weekly.iter().enumerate().filter(|(_, run)| {
                        asks("event", run.event)
                            && asks("branch", run.branch)
                            && asks("status", run.status)
                    });
                    let line = |(id, run): (usize, &Weekly)| {
                        let Weekly {
                            event,
                            is_own,
                            commit,
                            ..
                        } = run;
                        let began = NOW - run.days * DAY;
                        format!("{id}\t{began}\trun-{id}\t{event}\t{is_own}\t{commit}")
                    };
                    runs.take(5).map(line).collect()
                }
                ["actions", "runs", id, "jobs"] => {
                    let run = &self.weekly[id.parse::<usize>().ok()?];
                    let conclusion = run.conclusion.into_iter();
                    let jobs = conclusion.flat_map(|conclusion| {
                        let jobs = CHECKS.iter();
                        jobs.map(move |check| format!("{}\t{conclusion}", check.name))
                    });
                    jobs.collect()
                }
                ["issues"] => {
                    let all = issues.iter().enumerate();
                    let meant = all.filter(|(_, issue)| {
                        asks("creator", issue.author) && is_meant(issue.author)
                    });
                    meant
                        .map(|(number, issue)| format!("{number}\t{}", issue.title))
                        .collect()
                }
                ["issues", number] => vec![issues[number.parse::<usize>().ok()?].text.clone()],
                ["issues", number, "comments"] => {
                    let comments = issues[number.parse::<usize>().ok()?].comments.iter();
                    let meant = comments.filter(|(author, _)| is_meant(author));
                    meant.map(|(_, text)| text.clone()).collect()
                }
                _ => return None,
            };
            let end = || "\n".to_owned();
            Some(lines.into_iter().flat_map(|line| [line, end()]).collect())
        }

        /// Whether a release may go out, after issues were opened.
        fn decide(&self) -> io::Result<bool> {
            let folder = repository();
            let ask = |program: &str, arguments: &[&str]| self.answer(program, arguments);
            decide(folder.path(), &ask, NOW, true)
        }

        fn titles(&self) -> Vec<String> {
            let issues = self.issues.borrow();
            issues.iter().map(|issue| issue.title.clone()).collect()
        }

        /// The last issue that was opened.
        fn text(&self) -> String {
            let issues = self.issues.borrow();
            issues.last().expect("an issue").text.clone()
        }
    }

    /// Two crates in the version 0.0.2.
    fn repository() -> Folder {
        let folder = Folder::new();
        folder.write("Cargo.toml", "[workspace.package]\nversion = \"0.0.2\"\n");
        for name in ["t-core", "t-nodes"] {
            folder.write(&format!("crates/{name}/Cargo.toml"), "[package]\n");
        }
        folder
    }

    #[test]
    fn a_release_may_go_out_when_nothing_stands_in_the_way() {
        let mut world = World::fine();
        assert!(world.decide().expect("everything answers"));
        assert_eq!(world.titles(), [""; 0]);
        world.uploaded = Some(vec![("t-core", "0.0.2")]);
        assert!(!world.decide().expect("everything answers"));
        assert_eq!(world.titles(), ["No release can go out"]);
        assert!(
            world
                .text()
                .contains("t-nodes, which needs a first version")
        );
    }

    #[test]
    fn only_runs_on_main_that_have_ended_are_looked_at() {
        let run = |change: fn(&mut Weekly)| {
            let mut run = SCHEDULED;
            run.days = 0;
            change(&mut run);
            run
        };
        let others = [
            run(|run| (run.status, run.conclusion) = ("in_progress", Some(""))),
            run(|run| (run.branch, run.conclusion) = ("trial", Some("failure"))),
            run(|run| (run.event, run.conclusion) = ("pull_request", Some("failure"))),
            run(|run| (run.is_own, run.conclusion) = (false, Some("failure"))),
            run(|run| (run.commit, run.conclusion) = ("elsewhere", Some("failure"))),
        ];
        for other in others {
            let mut world = World::fine();
            world.weekly.insert(0, other);
            assert!(world.decide().expect("everything answers"));
            assert_eq!(world.titles(), [""; 0]);
        }
    }

    #[test]
    fn runs_of_others_hide_none_that_counts() {
        let mut copy = SCHEDULED;
        (copy.days, copy.event, copy.is_own) = (0, "pull_request", false);
        let mut trial = SCHEDULED;
        (trial.days, trial.branch) = (0, "trial");
        for other in [copy, trial] {
            for (conclusion, may) in [("success", true), ("failure", false)] {
                let mut world = World::fine();
                world.weekly[0].conclusion = Some(conclusion);
                world.weekly.splice(0..0, vec![other.clone(); 6]);
                assert_eq!(world.decide().expect("everything answers"), may);
            }
        }
    }

    #[test]
    fn a_run_without_jobs_has_failed() {
        let mut world = World::fine();
        let mut run = SCHEDULED;
        (run.days, run.conclusion) = (0, None);
        world.weekly.insert(0, run);
        assert!(!world.decide().expect("everything answers"));
        assert_eq!(world.titles().len(), CHECKS.len() + 1);
        assert!(world.text().contains("run-0"));
    }

    #[test]
    fn checks_that_failed_are_reported_also_when_crates_io_does_not_answer() {
        let mut world = World::fine();
        world.weekly[0].conclusion = Some("failure");
        world.uploaded = None;
        assert!(world.decide().is_err());
        assert_eq!(world.titles().len(), CHECKS.len());
    }

    #[test]
    fn only_what_the_workflow_wrote_answers_for_an_issue() {
        const TITLE: &str = "No release can go out";
        let issue = Issue {
            title: TITLE.to_owned(),
            text: "- a reason".to_owned(),
        };
        let after = |before: Said| {
            let world = World::fine();
            world.issues.borrow_mut().push(before);
            let ask = |program: &str, arguments: &[&str]| world.answer(program, arguments);
            // Twice, as the second time there is nothing to add.
            for _ in 0..2 {
                open(&ask, &issue).expect("everything answers");
            }
            let issues = world.issues.into_inner();
            (issues.len(), issues[0].comments.len())
        };
        // Somebody else has opened one with this title.
        for text in ["- a reason", "something else"] {
            assert_eq!(after(said("somebody", TITLE, text)), (2, 0));
        }
        let mut own = said(REPORTER, TITLE, "- another reason");
        assert_eq!(after(own.clone()), (1, 1));
        own.comments = vec![("somebody", "- a reason".to_owned())];
        assert_eq!(after(own.clone()), (1, 2));
        own.comments = vec![(REPORTER, "- a reason".to_owned())];
        assert_eq!(after(own), (1, 1));
        assert_eq!(after(said(REPORTER, TITLE, "- a reason")), (1, 0));
        assert_eq!(after(said(REPORTER, "Another title", "- a reason")), (2, 0));
    }

    #[test]
    fn the_daily_tests_know_their_issue_by_its_author_too() {
        let workflow = include_str!("../../.github/workflows/daily.yml");
        assert!(workflow.contains(&format!(
            "  REPORTER: {REPORTER}
"
        )));
        assert!(workflow.contains(".user.login == env.REPORTER"));
    }
}

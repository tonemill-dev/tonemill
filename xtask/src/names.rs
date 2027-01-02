//! Whether instructions and READMEs name only what exists: paths, commands and skills. It finds dead
//! names, and no sentence that is untrue.
//!
//! Designs are left out, because they name what is still to be built.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::process::Command;

use crate::parts::find;

/// A name that ends like this is a file, also without a folder before it.
const ENDINGS: [&str; 13] = [
    ".css", ".html", ".json", ".lock", ".md", ".mjs", ".py", ".rs", ".sh", ".toml", ".ts", ".txt",
    ".yml",
];

/// Folders that a build makes.
const BUILT: [&str; 3] = ["dist", "program", "target"];

const SKILLS: &str = ".agents/skills/";
const AGENTS: &str = ".claude/agents/";
/// What the skills for reviewers begin with. An agent has the rest as its name.
const REVIEW: &str = "review-";

pub(crate) fn check(root: &Path) -> io::Result<Vec<String>> {
    let (repository, texts) = read(root)?;
    let mut faults: Vec<_> = texts
        .iter()
        .flat_map(|(path, text)| repository.faults_in(path, text))
        .collect();
    faults.extend(repository.faults_of_skills(&texts));
    Ok(faults)
}

/// Everything that Git knows or would add, and the texts to check, by their paths.
fn read(root: &Path) -> io::Result<(Repository, BTreeMap<String, String>)> {
    let git = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root)
        .output()
        .map_err(|error| io::Error::other(format!("git: {error}")))?;
    if !git.status.success() {
        let why = String::from_utf8_lossy(&git.stderr);
        return Err(io::Error::other(format!("git ls-files: {why}")));
    }
    let listed = String::from_utf8_lossy(&git.stdout);
    let mut repository = Repository::default();
    let mut texts = BTreeMap::new();
    // One that was deleted is listed until Git is told. The link to the skills has no text of its own.
    for path in listed.split('\0').filter(|path| root.join(path).is_file()) {
        let read = || std::fs::read_to_string(root.join(path));
        if path.ends_with("Cargo.toml") {
            repository.add_crate(path, &read()?);
        } else if path.ends_with("package.json") {
            repository.packages.insert(folder(path).to_owned(), read()?);
        } else if is_checked(path) {
            texts.insert(path.to_owned(), read()?);
        }
        repository.add(path);
    }
    // Git lists the link itself, which is a folder here and a file in some checkouts.
    repository.add(".claude/skills");
    if !texts.contains_key("AGENTS.md") {
        return Err(io::Error::other("Git does not know AGENTS.md here"));
    }
    Ok((repository, texts))
}

fn is_checked(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let is_instruction = ["README.md", "AGENTS.md", "CLAUDE.md", "SKILL.md"].contains(&name);
    is_instruction || path.starts_with(AGENTS)
}

/// What there is to name.
#[derive(Debug, Default)]
struct Repository {
    /// All files, and the folders that hold them.
    paths: BTreeSet<String>,
    /// The folder of each crate, by the name of the crate.
    crates: BTreeMap<String, String>,
    /// The text of each `package.json`, by its folder.
    packages: BTreeMap<String, String>,
}

impl Repository {
    fn add(&mut self, path: &str) {
        let ends = path.match_indices('/').map(|(end, _)| end);
        self.paths.extend(ends.map(|end| path[..end].to_owned()));
        self.paths.insert(path.to_owned());
    }

    fn add_crate(&mut self, path: &str, manifest: &str) {
        let name = manifest
            .lines()
            .find_map(|line| line.strip_prefix("name = "));
        if let Some(name) = name {
            let name = name.trim().trim_matches('"').to_owned();
            self.crates.insert(name, folder(path).to_owned());
        }
    }

    /// Whether something has this path from the root, from the folder of the text, or from a folder
    /// further in, as in "`src/lib.rs`" said of a crate.
    fn has(&self, from: &str, name: &str) -> bool {
        let pattern = pattern(name.trim_end_matches('/'));
        if let Some(path) = join(from, &pattern) {
            if self.paths.iter().any(|known| matches(&path, known)) {
                return true;
            }
        }
        self.paths.iter().any(|known| {
            let inner = known.match_indices('/').map(|(end, _)| &known[end + 1..]);
            // `.decisions.md` stands for all that end like that.
            let is_ending = pattern.starts_with('.') && !pattern.contains('/');
            is_ending && known.ends_with(&pattern)
                || matches(&pattern, known)
                || inner.into_iter().any(|end| matches(&pattern, end))
        })
    }

    /// Whether code in a text is a path that a build does not make. Without the ending of a file it is
    /// one only if something has the name of its first folder: `L/R` is none.
    fn is_path(&self, code: &str) -> bool {
        let is_allowed = |one: char| one.is_ascii_alphanumeric() || "_-./<>*".contains(one);
        let mut folders = code.split('/').filter(|name| *name != "..");
        let begins_with_one = || {
            code.contains('/')
                && folders
                    .clone()
                    .next()
                    .is_some_and(|first| self.has("", first))
        };
        code.chars().all(is_allowed)
            && !code.starts_with('/')
            && (ENDINGS.iter().any(|ending| code.ends_with(ending)) || begins_with_one())
            && !folders.any(|name| BUILT.contains(&name))
    }

    fn has_skill(&self, name: &str) -> bool {
        let path = pattern(&format!("{SKILLS}{name}/SKILL.md"));
        self.paths.iter().any(|known| matches(&path, known))
    }

    fn faults_in(&self, path: &str, text: &str) -> Vec<String> {
        let from = folder(path);
        let mut faults = Vec::new();
        let mut commands = String::new();
        let mut block = None;
        for (number, line) in (1..).zip(text.lines()) {
            let mut fault = |what: String| faults.push(format!("{path}:{number}: {what}"));
            if let Some(language) = line.trim_start().strip_prefix("```") {
                block = block.is_none().then_some(language);
                continue;
            }
            match block {
                Some("sh" | "bash") => {
                    commands.push_str(line.trim_end_matches('\\'));
                    if line.ends_with('\\') {
                        continue;
                    }
                    self.command(from, &commands).map(&mut fault);
                    commands.clear();
                }
                Some(_) => {}
                None => self.line(from, line, &mut fault),
            }
        }
        faults
    }

    /// Code, links and imports in a line of prose.
    fn line(&self, from: &str, line: &str, fault: &mut impl FnMut(String)) {
        let mut before = "";
        for (place, piece) in line.split('`').enumerate() {
            // `src/lib.rs:12` names a line.
            let path = piece.split(':').next().unwrap_or(piece);
            if place % 2 == 0 {
                before = piece;
                self.links(from, piece, fault);
                continue;
            }
            if let Some(what) = self.command(from, piece) {
                fault(what);
            } else if (piece.starts_with(REVIEW) || before.ends_with("skill "))
                && !self.has_skill(piece)
            {
                fault(format!("there is no skill `{piece}`"));
            } else if before.ends_with("reviewer ") && !self.has_skill(&format!("{REVIEW}{piece}"))
            {
                fault(format!("there is no reviewer `{piece}`"));
            } else if self.is_path(path) && !self.has(from, path) {
                fault(format!("there is no `{piece}`"));
            }
        }
    }

    fn links(&self, from: &str, text: &str, fault: &mut impl FnMut(String)) {
        let links = text.split("](").skip(1);
        let links = links.filter_map(|rest| rest.split_once(')').map(|(to, _)| to));
        let imports = text
            .split_whitespace()
            .filter_map(|word| word.strip_prefix('@'));
        let imports = imports
            .map(|import| import.trim_end_matches(['.', ',', ';']))
            .filter(|import| import.contains(['/', '.']));
        for to in links.chain(imports) {
            let to = to.split('#').next().unwrap_or_default();
            let is_elsewhere = to.contains(':') || to.is_empty();
            let exists =
                || join(from, to.trim_end_matches('/')).is_some_and(|to| self.paths.contains(&to));
            if !is_elsewhere && !exists() {
                fault(format!("a link leads to {to}, which is not there"));
            }
        }
    }

    /// What is wrong with a command, if it is one of Cargo or npm.
    fn command(&self, from: &str, line: &str) -> Option<String> {
        let words = line.split_whitespace();
        let words: Vec<_> = words.skip_while(|word| word.contains('=')).collect();
        // What follows is for the program that is started.
        let own = words.split(|word| *word == "--").next()?;
        let after = |flags: &[&str]| {
            let pairs = own.windows(2).filter(|pair| flags.contains(&pair[0]));
            pairs.map(|pair| pair[1]).collect::<Vec<_>>()
        };
        match own {
            ["cargo", "xtask", "check", parts @ ..] => {
                let is_known = |name: &str| find(name).is_some();
                let mut names = parts.iter().filter(|word| !is_free(word));
                let unknown = names.find(|name| !is_known(name))?;
                Some(format!("`cargo xtask check` has no part {unknown}"))
            }
            // The second names crates of others.
            ["cargo", "xtask", "may-release"] | ["cargo", "update", ..] => None,
            ["cargo", "xtask", rest @ ..] => {
                Some(format!("there is no `cargo xtask {}`", rest.join(" ")))
            }
            ["cargo", ..] => {
                let mut within = Vec::new();
                for name in after(&["-p", "--package"]) {
                    match self.crates.get(name) {
                        Some(folder) => within.push(format!("{folder}/")),
                        None if is_free(name) => {}
                        None => return Some(format!("there is no crate {name}")),
                    }
                }
                if within.is_empty() {
                    within.push(String::new());
                }
                let missing = |flag: &str, folder: &str| {
                    let has = |name: &str| {
                        within.iter().any(|within| {
                            let path = format!("{within}{folder}/{name}");
                            self.has("", &format!("{path}.rs"))
                                || self.has("", &format!("{path}/main.rs"))
                        })
                    };
                    let mut names = after(&[flag]).into_iter();
                    names.find(|name| !is_free(name) && !has(name))
                };
                missing("--test", "tests")
                    .map(|name| format!("there is no test program {name}"))
                    .or_else(|| {
                        let name = missing("--example", "examples")?;
                        Some(format!("there is no example {name}"))
                    })
            }
            ["npm", ..] => {
                let script = *after(&["run"]).first()?;
                let place = after(&["--prefix"]).first().map_or(from, |place| *place);
                let package = self.packages.get(place);
                let has_it = package.is_some_and(|text| scripts(text).contains(&script));
                (!has_it).then(|| format!("npm has no script {script} in {place:?}"))
            }
            _ => None,
        }
    }

    /// Whether skills, the agents that run them and what `AGENTS.md` says of both agree.
    fn faults_of_skills(&self, texts: &BTreeMap<String, String>) -> Vec<String> {
        let mut faults = Vec::new();
        let instructions = texts.get("AGENTS.md").map_or("", String::as_str);
        for (path, text) in texts {
            let skill = path
                .strip_prefix(SKILLS)
                .and_then(|rest| rest.strip_suffix("/SKILL.md"));
            let agent = path
                .strip_prefix(AGENTS)
                .and_then(|rest| rest.strip_suffix(".md"));
            let Some(name) = skill.or(agent) else {
                continue;
            };
            if !text.lines().any(|line| line == format!("name: {name}")) {
                faults.push(format!("{path}: its name is not {name}"));
            }
            if skill.is_some() && !instructions.contains(&format!("`{name}`")) {
                faults.push(format!("{path}: AGENTS.md does not name `{name}`"));
            }
            let own = format!("{REVIEW}{name}");
            let loads = || text.lines().any(|line| line == format!("  - {own}"));
            if agent.is_some() && !(self.has_skill(&own) && loads()) {
                faults.push(format!("{path}: it does not load a skill {own}"));
            }
            if let Some(reviewer) = skill.and_then(|name| name.strip_prefix(REVIEW)) {
                let agent = format!("{AGENTS}{reviewer}.md");
                if !texts.contains_key(&agent) {
                    faults.push(format!("{path}: there is no {agent}"));
                }
            }
        }
        faults
    }
}

/// The folder in which a path is, empty for that of the repository.
fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A path seen from a folder, without `..`, unless it leads out of the repository.
fn join(from: &str, path: &str) -> Option<String> {
    let mut parts: Vec<_> = from.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether a word of a command is an option, the number after one, or stands for any name.
fn is_free(word: &str) -> bool {
    word.starts_with(['-', '<']) || word.parse::<usize>().is_ok()
}

/// `<name>` stands for any name, as `*` does.
fn pattern(path: &str) -> String {
    let mut pattern = String::new();
    let mut rest = path;
    while let Some((before, name)) = rest.split_once('<') {
        pattern.push_str(before);
        pattern.push('*');
        rest = name.split_once('>').map_or("", |(_, after)| after);
    }
    pattern + rest
}

/// Whether a path fits a pattern, in which `*` stands for anything within one name.
fn matches(pattern: &str, path: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == path,
        Some((before, after)) => path.strip_prefix(before).is_some_and(|rest| {
            let name = rest.find('/').unwrap_or(rest.len());
            (0..=name).any(|end| rest.is_char_boundary(end) && matches(after, &rest[end..]))
        }),
    }
}

/// The names in the part `scripts` of a `package.json`, as npm writes that file.
fn scripts(package: &str) -> Vec<&str> {
    let lines = package
        .lines()
        .skip_while(|line| !line.contains("\"scripts\": {"));
    let lines = lines.skip(1).take_while(|line| !line.contains('}'));
    lines.filter_map(|line| line.split('"').nth(1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILL: &str = ".agents/skills/review-sound/SKILL.md";

    fn repository() -> Repository {
        let mut repository = Repository::default();
        for path in [
            "AGENTS.md",
            SKILL,
            "crates/engine/README.md",
            "crates/engine/src/drums/kit.rs",
            "crates/engine/src/drums.rs",
            "crates/engine/tests/random.rs",
            "crates/engine/tests/nodes/main.rs",
            "docs/01-graph.decisions.md",
        ] {
            repository.add(path);
        }
        repository.add_crate("crates/engine/Cargo.toml", "[package]\nname = \"engine\"\n");
        repository.add("crates/kit/tests/kit.rs");
        repository.add_crate("crates/kit/Cargo.toml", "[package]\nname = \"kit\"\n");
        let package = "{\n  \"scripts\": {\n    \"build\": \"vite\"\n  }\n}";
        repository
            .packages
            .insert("docs".to_owned(), package.to_owned());
        repository
    }

    fn faults(text: &str) -> Vec<String> {
        repository().faults_in("crates/engine/README.md", text)
    }

    #[test]
    fn what_exists_can_be_named_in_many_ways() {
        for text in [
            "`crates/engine/src/drums.rs`, `src/drums.rs`, `drums/kit.rs`, `kit.rs:12`",
            "`crates/<name>/src/<node>.rs`, `docs/<number>-*.md`, `.decisions.md`, `drums/`",
            "[the graph](../../docs/01-graph.decisions.md#edges), [us](https://example.com/x.md)",
            "@../../AGENTS.md. [mail](mailto:us@example.com)",
            "`review-sound`, the skill `review-<name>`, the reviewer `sound`",
            "`cargo test -p engine --test random -- --nocapture none.rs`, `cargo test --test nodes`",
            "`cargo test -p <crate>`, `cargo update -p other`, `cargo test -p engine -p kit --test kit`",
            "`cargo xtask check --at-once 1 format tests`, `cargo xtask may-release`",
            "```sh\nA=1 npm --prefix docs run build\ncargo build \\\n  -p engine\n```",
            // No paths, and no commands of this repository.
            "`f32`, `kit.play()`, `target/debug/engine.rs`, `/// text`, `A | B`, someone@example",
            "`3/4`, `L/R`, `application/json`, `Node.js`, `docs/dist/index.html`",
            "```rust\nlet path = \"`none.rs`\";\n```",
        ] {
            assert_eq!(faults(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn what_does_not_exist_is_named_with_its_line() {
        for (text, name) in [
            ("`crates/engine/src/drum.rs`", "drum.rs"),
            ("`rums.rs`", "rums.rs"),
            ("`crates/<name>/lib/<node>.rs`", "lib"),
            ("`src/none/`", "src/none/"),
            ("[the graph](../docs/01-graph.decisions.md)", "../docs"),
            // A link is opened from where it stands.
            ("[the kit](kit.rs)", "kit.rs"),
            ("@AGENTS.md", "AGENTS.md"),
            ("`crates/motor`", "motor"),
            ("`none.rs:12`", "none.rs"),
            ("the skill `sound`", "sound"),
            ("`review-speed`", "review-speed"),
            ("the reviewer `speed`", "speed"),
            ("`cargo test -p motor`", "motor"),
            ("`cargo test -p engine --test chance`", "chance"),
            ("`cargo run -p engine --example random`", "random"),
            ("`cargo xtask check formats`", "formats"),
            ("`cargo xtask chekc`", "chekc"),
            ("`npm run build`", "build"),
            ("```sh\nA=1 npm --prefix docs run dev\n```", "dev"),
            ("```sh\ncargo build \\\n  -p motor\n```", "motor"),
        ] {
            let faults = faults(&format!("Fine.\n{text}"));
            assert_eq!(faults.len(), 1, "{text}: {faults:?}");
            assert!(faults[0].contains(name), "{text}: {faults:?}");
            assert!(
                faults[0].starts_with("crates/engine/README.md:"),
                "{faults:?}"
            );
        }
    }

    #[test]
    fn skills_agents_and_their_list_agree() {
        let agent = "---\nname: sound\nskills:\n  - review-sound\n---\n";
        let fine = [
            ("AGENTS.md", "`review-sound`"),
            (SKILL, "name: review-sound\n"),
            (".claude/agents/sound.md", agent),
        ];
        let count = |texts: &[(&str, &str)]| {
            let texts = texts
                .iter()
                .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()));
            repository().faults_of_skills(&texts.collect()).len()
        };
        assert_eq!(count(&fine), 0);
        for (place, wrong) in [
            (0, ("AGENTS.md", "`review-speed`")),
            (1, (SKILL, "name: sound\n")),
            (2, (".claude/agents/sound.md", "name: sound\n")),
            (2, (".claude/agents/speed.md", agent)),
        ] {
            let mut texts = fine;
            texts[place] = wrong;
            assert_ne!(count(&texts), 0, "{wrong:?}");
        }
    }
}

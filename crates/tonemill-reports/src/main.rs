//! Measures what the nodes of Tonemill do to a sound, for the reports in `docs/reports`.
//!
//! The pages run this program as WebAssembly and read what it prints. Run by hand, it prints the
//! same: `cargo run --release -p tonemill-reports -- equalizer bode frequency=12000`.

mod analog;
mod hidden;
mod measure;
mod music;
#[cfg(test)]
mod pages;
mod poles;
mod report;
mod rig;
mod signal;
#[cfg(test)]
mod tests;
mod text;

mod equalizer;

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};

use report::{Fact, Report, Settings, Source, cost_as_json, fill, json, playable};

/// Lists the reports, and gives each the tests that its page has to pass. A report has the name of
/// its module and of its folder in `docs/reports`.
macro_rules! reports {
    ($($name:ident,)*) => {
        const REPORTS: &[Report] = &[$($name::REPORT),*];

        #[cfg(test)]
        mod page {
            $(mod $name {
                use crate::$name::REPORT;
                use crate::pages::{self, Files};

                const FILES: Files = Files {
                    name: stringify!($name),
                    text: include_str!(concat!("../../../docs/reports/", stringify!($name), "/index.html")),
                    path: include_str!(concat!("../../../docs/reports/", stringify!($name), "/path.json")),
                    measured: include_str!(concat!("../../../docs/reports/", stringify!($name), "/measured.json")),
                    cost: include_str!(concat!("../../../docs/reports/", stringify!($name), "/cost.json")),
                };

                #[test]
                fn has_the_stored_graphs_of_this_engine() {
                    pages::has_the_stored_graphs_of_this_engine(&REPORT, &FILES);
                }

                #[test]
                fn says_what_is_measured() {
                    pages::says_what_is_measured(&REPORT, &FILES);
                }

                #[test]
                fn has_a_place_for_everything() {
                    pages::has_a_place_for_everything(&REPORT, &FILES);
                }

                #[test]
                fn has_sounds_that_can_be_compared() {
                    pages::has_sounds_that_can_be_compared(&REPORT);
                }
            })*
        }
    };
}

reports! {
    equalizer,
}

const HELP: &str = "\
tonemill-reports <report> <graph> [<control>=<value> …]   prints the lines of a graph as JSON
tonemill-reports <report> <sound> [<control>=<value> …]   prints two sounds as the player takes them
tonemill-reports <report> --write                         measures what the page stores and says
tonemill-reports <report> --cost <kind of machine>        measures how long the node takes here

The last two write into docs/reports, and belong into the root of the repository.";

fn main() -> ExitCode {
    let result = run(env::args().skip(1)).and_then(|printed| {
        let written = io::stdout().write_all(&printed);
        written.map_err(|error| error.to_string())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Nothing is left to do if this fails too.
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut arguments: impl Iterator<Item = String>) -> Result<Vec<u8>, String> {
    let (Some(name), Some(what)) = (arguments.next(), arguments.next()) else {
        return Err(HELP.to_owned());
    };
    let mut reports = REPORTS.iter();
    let report = reports
        .find(|report| report.name == name)
        .ok_or_else(|| format!("no report is called `{name}`\n\n{HELP}"))?;
    let folder = Path::new("docs/reports").join(&name);
    match what.as_str() {
        "--write" => {
            write(&folder.join("measured.json"), &report.measured())?;
            if report
                .graphs
                .iter()
                .all(|graph| graph.source != Source::Timed)
            {
                // The page and the tests read this file of every report.
                write(&folder.join("cost.json"), &cost_as_json("", &[]))?;
            }
            Ok(renew(&folder, &(report.facts)())?.into_bytes())
        }
        "--cost" => {
            let machine = arguments.collect::<Vec<_>>().join(" ");
            if machine.is_empty() {
                return Err(HELP.to_owned());
            }
            let lines = report
                .cost()
                .ok_or("this report has no graph that measures time")?;
            write(&folder.join("cost.json"), &cost_as_json(&machine, &lines))?;
            Ok(renew(&folder, &(report.facts_of_cost)(&lines))?.into_bytes())
        }
        name => {
            if let Some(graph) = report.graph(name) {
                let settings = Settings::read(graph.controls, arguments)?;
                return Ok(json(&(graph.measure)(&settings)).into_bytes());
            }
            let mut comparisons = report.comparisons.iter();
            let comparison = comparisons
                .find(|comparison| comparison.name == name)
                .ok_or_else(|| format!("no graph and no sound is called `{name}`"))?;
            let settings = Settings::read(comparison.controls, arguments)?;
            Ok(playable(&(comparison.make)(&settings)))
        }
    }
}

/// Writes numbers into the text of a report, and gives all of them with their names.
fn renew(folder: &Path, facts: &[Fact]) -> Result<String, String> {
    let path: PathBuf = folder.join("index.html");
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    write(&path, &fill(&text, facts).0)?;
    let lines = facts.iter().map(|(name, fact)| format!("{name}: {fact}\n"));
    Ok(lines.collect())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

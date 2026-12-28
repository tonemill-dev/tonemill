//! Whether the page of a report still says what is measured. Every report passes these tests: the list
//! in `main.rs` makes one of each for it.

use std::collections::BTreeSet;

use crate::music::LOOP;
use crate::report::{Report, Settings, fill, playable};
use crate::signal::{db, loudness};

/// What stands in the folder of a report.
pub(crate) struct Files {
    pub(crate) name: &'static str,
    pub(crate) text: &'static str,
    pub(crate) path: &'static str,
    pub(crate) measured: &'static str,
    pub(crate) cost: &'static str,
}

pub(crate) fn has_the_stored_graphs_of_this_engine(report: &Report, files: &Files) {
    assert!(
        report.measured() == files.measured,
        "measured.json is out of date. Run `cargo run --release -p tonemill-reports -- {} --write`, \
         and read again what the text says about the numbers that change",
        files.name
    );
}

pub(crate) fn says_what_is_measured(report: &Report, files: &Files) {
    let facts = (report.facts)();
    let (filled, others) = fill(files.text, &facts);
    for (old, new) in files.text.lines().zip(filled.lines()) {
        assert_eq!(old, new, "a number in the text is out of date");
    }
    // Time cannot be measured again, so those are only known by name.
    let costs = others.iter().all(|name| name.starts_with("cost-"));
    assert!(costs, "nothing measures {others:?}");
    for (name, _) in facts {
        let place = format!("<data value=\"{name}\">");
        assert!(files.text.contains(&place), "no text uses {name}");
    }
}

/// Every graph and every sound stands in the text once, and the drawing shows on what each parameter
/// acts.
pub(crate) fn has_a_place_for_everything(report: &Report, files: &Files) {
    assert_eq!(report.name, files.name);
    let mut names = BTreeSet::new();
    let mut once = |kind: &str, name: &'static str| {
        assert!(names.insert(name), "two things are called {name}");
        let place = format!("data-{kind}=\"{name}\"");
        assert_eq!(files.text.matches(&place).count(), 1, "{name}");
    };
    for graph in report.graphs {
        once("graph", graph.name);
        let begins =
            !graph.x.is_logarithmic || graph.x.unit != "Hz" || (graph.x.low - 20.0).abs() < 1e-9;
        assert!(begins, "{}: frequencies begin at 20 Hz", graph.name);
        let has_rate = graph.controls.iter().any(|control| control.name == "rate");
        assert!(has_rate || !graph.has_plane, "{}: no rate", graph.name);
    }
    for comparison in report.comparisons {
        once("comparison", comparison.name);
    }
    assert!(files.cost.contains("\"machine\""));
    for name in (report.node)().parameters() {
        let place = format!("\"{name}\"");
        assert!(files.path.contains(&place), "{name} is missing in the path");
    }
}

/// Every comparison, as the page gets it at first.
pub(crate) fn has_sounds_that_can_be_compared(report: &Report) {
    let steepest = |channel: &[f32]| {
        let steps = channel.windows(2).map(|two| (two[1] - two[0]).abs());
        steps.max_by(f32::total_cmp).expect("many samples")
    };
    for comparison in report.comparisons {
        let name = comparison.name;
        let sides = (comparison.make)(&Settings::defaults(comparison.controls));
        for side in &sides {
            assert_eq!(side.len(), 2, "{name}");
            assert!(side.iter().all(|channel| channel.len() == LOOP), "{name}");
            let level = loudness(side);
            assert!((-32.0..-10.0).contains(&level), "{name}: {level} LUFS");
        }
        assert_ne!(sides[0], sides[1], "{name}: nothing to hear");
        let bytes = playable(&sides);
        assert_eq!(bytes.len(), 4 * (1 + 4 * LOOP), "{name}");
        let times = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let after = loudness(&sides[1]) - db(f64::from(times));
        assert!((after - loudness(&sides[0])).abs() < 1e-3, "{name}");
        // Where a loop begins again, it goes on as if it had never ended.
        for channel in &sides[1] {
            let seam = (channel[0] - channel[LOOP - 1]).abs();
            assert!(seam <= steepest(channel), "{name}: a seam of {seam}");
        }
    }
}

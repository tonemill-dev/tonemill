//! What has to be the same in several manifests or lists, for which Cargo and Clippy have no check.

use std::path::Path;
use std::{fs, io};

const FORBIDDEN: &str = "crates/tonemill-core/clippy.toml";

/// Clippy reads one file for each crate, so each has a copy. A link would be a plain text file on
/// some systems.
pub(crate) fn forbidden(root: &Path) -> io::Result<Vec<String>> {
    let first = fs::read(root.join(FORBIDDEN))?;
    let mut faults = Vec::new();
    for name in ["tonemill-nodes", "tonemill-reports"] {
        let path = format!("crates/{name}/clippy.toml");
        faults.extend(difference(&first, &path, &fs::read(root.join(&path))?));
    }
    Ok(faults)
}

fn difference(first: &[u8], path: &str, copy: &[u8]) -> Option<String> {
    (copy != first).then(|| format!("{path} differs from {FORBIDDEN}: copy that one"))
}

/// Applications depend on `tonemill` and on none of its parts.
pub(crate) fn examples(root: &Path) -> io::Result<Vec<String>> {
    let mut faults = Vec::new();
    for entry in fs::read_dir(root.join("examples"))? {
        let path = entry?.path().join("Cargo.toml");
        if path.is_file() {
            let manifest = fs::read_to_string(&path)?;
            let fault = |line| format!("{}: {line:?}. Use `tonemill`", path.display());
            faults.extend(parts_of_tonemill(&manifest).into_iter().map(fault));
        }
    }
    Ok(faults)
}

/// The lines of a manifest that name another crate than `tonemill` itself.
fn parts_of_tonemill(manifest: &str) -> Vec<&str> {
    let names_one = |line: &&str| line.contains("tonemill-") || line.contains("tonemill_");
    manifest.lines().filter(names_one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_may_not_differ() {
        assert_eq!(difference(b"sin", "a/clippy.toml", b"sin"), None);
        let fault = difference(b"sin", "a/clippy.toml", b"cos").expect("a fault");
        assert!(fault.contains("a/clippy.toml"), "{fault}");
    }

    #[test]
    fn an_example_may_name_tonemill_and_none_of_its_parts() {
        let fine = "[dependencies]\ntonemill = { workspace = true, features = [\"nodes\"] }";
        assert_eq!(parts_of_tonemill(fine), [""; 0]);
        for wrong in [
            "tonemill-core.workspace = true",
            "engine = { package = \"tonemill-nodes\", path = \"../../crates/tonemill-nodes\" }",
        ] {
            assert_eq!(parts_of_tonemill(wrong), [wrong]);
        }
    }
}

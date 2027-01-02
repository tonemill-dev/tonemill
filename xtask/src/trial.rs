//! A folder in which a test can try something.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, process};

static COUNT: AtomicUsize = AtomicUsize::new(0);

/// It goes away with this.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("tonemill-{}-{count}", process::id()));
        fs::create_dir_all(&path).expect("the folder for temporary files can be written to");
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, file: &str, text: &str) {
        let file = self.0.join(file);
        let folder = file.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("a folder can be made");
        fs::write(file, text).expect("a file can be written");
    }

    /// Runs Git in the folder, without the settings of whoever runs the tests.
    pub(crate) fn git(&self, arguments: &[&str]) {
        let nothing = self.0.join("no-settings");
        let status = process::Command::new("git")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(arguments)
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", &nothing)
            .env("GIT_CONFIG_SYSTEM", &nothing)
            // Git sets these for a hook that runs the tests, and they name another repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status();
        assert!(status.expect("Git is installed").success(), "{arguments:?}");
    }

    /// Commits everything that is in the folder.
    pub(crate) fn commit(&self, title: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "--message", title]);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // What is left over harms nothing.
        let _ = fs::remove_dir_all(&self.0);
    }
}

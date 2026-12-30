//! What an application shows of an error: its text and those of its causes.

use std::error::Error;

/// All texts, of which none may repeat the next one.
pub(crate) fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    if let Some(cause) = error.source() {
        assert!(!text.contains(&cause.to_string()), "{text}: {cause}");
        text = format!("{text}: {}", chain(cause));
    }
    text
}

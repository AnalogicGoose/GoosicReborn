//! The file the listening queue is kept in between launches, beside the shell's preferences. It
//! holds which songs, in what order, and nothing that could play one.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("gpui-queue.json"))
}

pub fn load() -> Option<String> {
    // The first time, the queue the native app left. It is read and never touched, so that app still
    // finds its own.
    std::fs::read_to_string(path()?)
        .ok()
        .or_else(crate::former::queue)
}

/// Nothing to keep leaves an empty file, not none, or the native app's queue would come back.
pub fn save(queue: Option<&str>) {
    let Some(path) = path() else { return };
    crate::files::save(path, queue.unwrap_or_default().into());
}

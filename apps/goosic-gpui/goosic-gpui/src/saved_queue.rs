//! The file the listening queue is kept in between launches, beside the shell's preferences. It
//! holds which songs, in what order, and nothing that could play one.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("gpui-queue.json"))
}

pub fn load() -> Option<String> {
    let path = path()?;
    let kept = std::fs::read_to_string(&path).ok();
    // The first time on a Mac, the queue the SwiftUI app left, which the same shared rules wrote.
    // It is read and never touched, so that app still finds its own.
    #[cfg(target_os = "macos")]
    let kept = kept.or_else(|| {
        let theirs = path.parent()?.with_file_name("Goosic").join("queue.json");
        std::fs::read_to_string(theirs).ok()
    });
    kept
}

/// Nothing to keep takes the last file away.
pub fn save(queue: Option<&str>) {
    let Some(path) = path() else { return };
    // An empty file rather than none, or the SwiftUI app's queue would come back.
    #[cfg(target_os = "macos")]
    let queue = queue.or(Some(""));
    let result = match queue {
        Some(text) => (|| {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            // Whole or not at all: a crash in the middle leaves the last file.
            let partial = path.with_extension("partial");
            std::fs::write(&partial, text)?;
            std::fs::rename(partial, &path)
        })(),
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    };
    if let Err(error) = result {
        log::warn!("the queue was not saved: {error}");
    }
}

//! The file the listening queue is kept in between launches, beside the shell's preferences. It
//! holds which songs, in what order, and nothing that could play one.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("gpui-queue.json"))
}

pub fn load() -> Option<String> {
    std::fs::read_to_string(path()?).ok()
}

/// Nothing to keep takes the last file away.
pub fn save(queue: Option<&str>) {
    let Some(path) = path() else { return };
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

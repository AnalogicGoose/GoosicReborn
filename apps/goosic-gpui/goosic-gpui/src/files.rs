//! How this shell's small files reach the disk. Each is whole or not there at all: a crash in the
//! middle, or a power cut just after, leaves the last one.
//!
//! Waiting for a disk can take longer than a frame, and the glass slider saves at every step, so
//! one thread writes them all, in order, and quitting waits for it.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::LazyLock;
use std::time::Duration;

/// How long quitting waits for a disk that does not answer.
const PATIENCE: Duration = Duration::from_secs(5);

enum Order {
    Write(PathBuf, Vec<u8>),
    Tell(Sender<()>),
}

static WRITER: LazyLock<Sender<Order>> = LazyLock::new(|| {
    let (sender, orders) = channel();
    std::thread::spawn(move || write_all(&orders));
    sender
});

/// Has `path` hold `bytes` soon, without waiting for the disk.
pub fn save(path: PathBuf, bytes: Vec<u8>) {
    let _ = WRITER.send(Order::Write(path, bytes));
}

/// Waits until everything asked for so far is on the disk.
pub fn finish() {
    let (tell, told) = channel();
    let _ = WRITER.send(Order::Tell(tell));
    if told.recv_timeout(PATIENCE).is_err() {
        log::warn!("the disk did not answer, so the last changes may be lost");
    }
}

fn write_all(orders: &Receiver<Order>) {
    while let Ok(first) = orders.recv() {
        // Of what piled up behind a slow disk, only the last of each file counts.
        let (mut files, mut waiting) = (Vec::<(PathBuf, Vec<u8>)>::new(), Vec::new());
        for order in std::iter::once(first).chain(orders.try_iter()) {
            match order {
                Order::Write(path, bytes) => {
                    files.retain(|(other, _)| *other != path);
                    files.push((path, bytes));
                }
                Order::Tell(tell) => waiting.push(tell),
            }
        }
        for (path, bytes) in files {
            if let Err(error) = replace(&path, &bytes) {
                log::warn!("{} was not saved: {error}", path.display());
            }
        }
        for tell in waiting {
            let _ = tell.send(());
        }
    }
}

fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Other GPUI processes may save here too. Never open or remove their temporary files.
    let partial = path.with_extension(format!("partial-{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    // A rename can reach the disk before what the file holds, which would leave it empty.
    let written = file.write_all(bytes).and_then(|()| sync(&file));
    drop(file);
    let result = written.and_then(|()| std::fs::rename(&partial, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

/// Waits until the disk has the file. A file system that has no such thing still keeps files, as
/// it does for `goosic-settings`.
pub fn sync(file: &File) -> std::io::Result<()> {
    match file.sync_all() {
        Err(error) if cannot_sync(&error) => Ok(()),
        result => result,
    }
}

/// A Mac asks the disk itself, and a home folder on a server can answer that with "not a terminal",
/// which Rust has no kind for. The number means something else on Windows.
fn cannot_sync(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{InvalidInput, Unsupported};
    const ENOTTY: i32 = 25;
    matches!(error.kind(), Unsupported | InvalidInput)
        || cfg!(unix) && error.raw_os_error() == Some(ENOTTY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_does_not_take_another_writers_stage() {
        let folder = std::env::temp_dir().join(format!("goosic-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("gpui-queue.json");
        let theirs = path.with_extension("partial");
        std::fs::write(&theirs, b"another writer").unwrap();
        replace(&path, b"our queue").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"our queue");
        let staged = std::fs::read(&theirs);
        let count = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(staged.unwrap(), b"another writer");
        assert_eq!(count, 2);
    }

    #[test]
    fn failed_replace_cleans_only_our_stage() {
        let folder = std::env::temp_dir().join(format!("goosic-files-{}", uuid::Uuid::new_v4()));
        let path = folder.join("gpui-queue.json");
        std::fs::create_dir_all(&path).unwrap();
        let theirs = path.with_extension("partial");
        std::fs::write(&theirs, b"another writer").unwrap();
        assert!(replace(&path, b"our queue").is_err());
        let staged = std::fs::read(&theirs);
        let count = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(staged.unwrap(), b"another writer");
        assert_eq!(count, 2);
    }

    #[test]
    fn concurrent_writes_leave_a_complete_snapshot() {
        let folder = std::env::temp_dir().join(format!("goosic-files-{}", uuid::Uuid::new_v4()));
        let path = folder.join("gpui-queue.json");
        let barrier = std::sync::Barrier::new(2);
        let one = vec![b'a'; 8192];
        let two = vec![b'b'; 8192];
        std::thread::scope(|scope| {
            for bytes in [&one, &two] {
                let path = &path;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for _ in 0..20 {
                        replace(path, bytes).unwrap();
                        let saved = std::fs::read(path).unwrap();
                        assert!(saved == vec![b'a'; 8192] || saved == vec![b'b'; 8192]);
                    }
                });
            }
        });
        let count = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn the_last_of_many_changes_is_on_the_disk_once_finished() {
        let folder = std::env::temp_dir().join(format!("goosic-files-{}", uuid::Uuid::new_v4()));
        let (one, two) = (folder.join("one.json"), folder.join("two.json"));
        for step in 0..200 {
            save(one.clone(), format!("one {step}").into_bytes());
            save(two.clone(), format!("two {step}").into_bytes());
        }
        finish();
        let read = [&one, &two].map(|path| std::fs::read_to_string(path).unwrap());
        let files = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(read, ["one 199", "two 199"]);
        assert_eq!(files, 2, "nothing half written is left behind");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_system_that_cannot_sync_still_keeps_files() {
        let cannot = File::open("/dev/null").unwrap();
        assert!(cannot.sync_all().is_err());
        assert!(sync(&cannot).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_that_fails_is_not_one_that_cannot_sync() {
        let answers = |code| cannot_sync(&std::io::Error::from_raw_os_error(code));
        assert!(answers(25), "a Mac's home folder on a server");
        assert!(!answers(5), "a failing disk");
        assert!(!answers(28), "a full disk");
    }
}

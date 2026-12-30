//! Opt-in, session-only local metadata output for OBS and similar text-file readers.
//! The serial worker never touches the network or the web host.

use futures::channel::mpsc;
#[cfg(not(test))]
use futures::StreamExt;
use gpui::{App, Global};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self as worker, Sender},
    time::Duration,
};

const OUTPUT_FILE: &str = "now-playing.txt";

/// The UI never claims a pending or failed write succeeded.
#[derive(Clone, Default)]
pub struct View {
    pub enabled: bool,
    pub path: Option<PathBuf>,
    pub written: String,
    pub pending: bool,
    pub failed: bool,
    revision: u64,
}
impl Global for View {}

struct Job {
    revision: u64,
    caption: String,
    create: bool,
    finish: Option<Sender<bool>>,
}

struct Report {
    revision: u64,
    caption: String,
    ok: bool,
}

/// One file, no configurable path or persistent permission. The caller explicitly enables it.
pub struct Output {
    sender: Option<Sender<Job>>,
    desired: (String, bool),
    revision: u64,
    #[cfg(test)]
    test_reports: Option<mpsc::UnboundedReceiver<Report>>,
}

// Retry only blanking a file this writer owns. A temporary sharing violation should not
// leave an old caption in OBS after the user turned sharing off or changed accounts.
const CLEAR_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(5),
];

fn run_writer(
    jobs: worker::Receiver<Job>,
    delays: &[Duration],
    mut write: impl FnMut(&Job) -> Option<bool>,
    mut report: impl FnMut(Report),
) {
    // Only empty jobs may live here. A newer revision or quit always cancels the retry.
    let mut retry: Option<(Job, usize)> = None;
    loop {
        let (mut job, mut attempt) = match retry.take() {
            Some((blank, index)) => match jobs.recv_timeout(delays[index]) {
                Ok(newer) => (newer, 0),
                Err(worker::RecvTimeoutError::Timeout) => (blank, index + 1),
                Err(worker::RecvTimeoutError::Disconnected) => break,
            },
            None => match jobs.recv() {
                Ok(job) => (job, 0),
                Err(_) => break,
            },
        };
        if let Some(latest) = jobs.try_iter().last() {
            job = latest;
            attempt = 0;
        }
        // None means ownership was not acquired; it is not safe to retry such a clear.
        let result = write(&job);
        let ok = result == Some(true);
        let retry_clear = result == Some(false)
            && job.caption.is_empty()
            && job.finish.is_none()
            && attempt < delays.len();
        if retry_clear {
            retry = Some((
                Job {
                    revision: job.revision,
                    caption: String::new(),
                    create: job.create,
                    finish: None,
                },
                attempt,
            ));
        }
        report(Report {
            revision: job.revision,
            caption: job.caption,
            ok,
        });
        if let Some(finish) = job.finish {
            // Drop the closure which owns the file lock before acknowledging shutdown.
            drop(write);
            let _ = finish.send(ok);
            break;
        }
    }
}

impl Output {
    pub fn start(cx: &mut App) -> Self {
        // Tests must never touch the user's settings.
        #[cfg(test)]
        let path = None;
        #[cfg(not(test))]
        let path = crate::paths::settings_folder()
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(OUTPUT_FILE));
        Self::at(path, cx)
    }

    pub(crate) fn at(path: Option<PathBuf>, cx: &mut App) -> Self {
        cx.set_global(View {
            path: path.clone(),
            ..View::default()
        });
        #[cfg(test)]
        let mut test_reports = None;
        let sender = path.map(|path| {
            let (sender, jobs) = worker::channel::<Job>();
            let (reports, received) = mpsc::unbounded::<Report>();
            // Writes (including clears) are ordered, and disk work never blocks the UI.
            std::thread::spawn(move || {
                // A second Goosic copy must not clear or replace the active copy's file.
                // Keep the empty lock for the whole lifetime of this writer, even while Off.
                let mut owner = None;
                run_writer(
                    jobs,
                    &CLEAR_RETRY_DELAYS,
                    move |job| {
                        if owner.is_none() {
                            // An unowned file can belong to another running instance. A failed
                            // lock never grants permission to queue background clears for it.
                            owner = lock_output(&path).ok();
                        }
                        owner
                            .as_ref()
                            .map(|_| write_caption(&path, &job.caption, job.create).is_ok())
                    },
                    |report| {
                        let _ = reports.unbounded_send(report);
                    },
                );
            });
            #[cfg(test)]
            {
                // GPUI's deterministic scheduler cannot be woken by a real OS thread.
                // The test drives the same report reducer explicitly from its foreground thread.
                test_reports = Some(received);
            }
            #[cfg(not(test))]
            {
                let mut received = received;
                cx.spawn(async move |cx| {
                    while let Some(report) = received.next().await {
                        let _ = cx.update(|cx| apply_report(report, cx));
                    }
                })
                .detach();
            }
            sender
        });
        let mut output = Self {
            sender,
            desired: (String::new(), false),
            revision: 0,
            #[cfg(test)]
            test_reports,
        };
        // A crashed process cannot clear its file. Clear any stale text at the next launch,
        // but don't create an output file for someone who has never enabled this feature.
        output.request(String::new(), false, true, cx);
        output
    }

    #[cfg(test)]
    pub(crate) fn drain_reports(&mut self, cx: &mut App) {
        if let Some(reports) = self.test_reports.as_mut() {
            while let Ok(report) = reports.try_recv() {
                apply_report(report, cx);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub fn set_enabled(&mut self, enabled: bool, caption: String, cx: &mut App) {
        let enabled = enabled && self.sender.is_some();
        cx.global_mut::<View>().enabled = enabled;
        self.request(
            if enabled { caption } else { String::new() },
            enabled,
            true,
            cx,
        );
    }

    pub fn sync(&mut self, allowed: bool, caption: String, cx: &mut App) {
        if !allowed && cx.global::<View>().enabled {
            // Permission does not follow the user across an account change.
            self.set_enabled(false, String::new(), cx);
        } else if cx.global::<View>().enabled {
            self.request(caption, true, false, cx);
        }
    }

    fn request(&mut self, caption: String, create: bool, force: bool, cx: &mut App) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        if !force && self.desired.0 == caption && self.desired.1 == create {
            return;
        }
        self.desired = (caption.clone(), create);
        self.revision += 1;
        let sent = sender
            .send(Job {
                revision: self.revision,
                caption,
                create,
                finish: None,
            })
            .is_ok();
        let view = cx.global_mut::<View>();
        view.revision = self.revision;
        view.pending = sent;
        view.failed = !sent;
        cx.refresh_windows();
    }

    // Called during the existing quit barrier. No title may be queued after this.
    pub fn finish(&mut self, cx: &mut App) {
        cx.global_mut::<View>().enabled = false;
        if let Some(sender) = self.sender.take() {
            self.revision += 1;
            let (finished, receipt) = worker::channel();
            let sent = sender
                .send(Job {
                    revision: self.revision,
                    caption: String::new(),
                    create: false,
                    finish: Some(finished),
                })
                .is_ok();
            cx.global_mut::<View>().revision = self.revision;
            if !sent || receipt.recv_timeout(Duration::from_secs(2)).ok() != Some(true) {
                log::warn!("On Air output could not be cleared before quit");
            }
        }
    }
}

fn apply_report(report: Report, cx: &mut App) {
    let view = cx.global::<View>();
    if view.revision == report.revision {
        let view = cx.global_mut::<View>();
        view.pending = false;
        view.failed = !report.ok;
        if report.ok {
            view.written = report.caption;
        }
        cx.refresh_windows();
    }
}

/// The output has one owner even when a Mac/development copy shares the same settings folder.
/// Never remove the lock file: a second process would otherwise lock a replacement inode.
#[derive(Debug)]
struct OutputLock(fs::File);
impl Drop for OutputLock {
    fn drop(&mut self) {
        // An inherited Unix file description can outlive this writer. Explicitly
        // unlock before its handle closes, without unlinking the lock file.
        let _ = self.0.unlock();
    }
}

fn lock_output(path: &Path) -> io::Result<OutputLock> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "output folder missing"))?;
    fs::create_dir_all(folder)?;
    let lock = folder.join(".on-air.lock");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = match options.open(&lock) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(&lock)?.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid output lock",
                ));
            }
            OpenOptions::new().write(true).open(lock)?
        }
        Err(error) => return Err(error),
    };
    match file.try_lock() {
        Ok(()) => Ok(OutputLock(file)),
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "another Goosic copy owns the output",
        )),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// A crashed process may leave a caption in its uniquely named partial file. Remove only the
/// exact names this feature creates, not settings or Inbox files. The worker owns the lock so
/// no other participating writer can be using one. Unlink a symlink; never recurse.
fn remove_crash_fragments(path: &Path) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "output folder missing"))?;
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut first_error = None;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                first_error.get_or_insert(error);
                continue;
            }
        };
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|name| name.strip_prefix(".on-air-")?.strip_suffix(".partial"));
        if !id.is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id))
        {
            continue;
        }
        if let Err(error) = fs::remove_file(entry.path()) {
            if error.kind() != io::ErrorKind::NotFound {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Always check for interrupted writes, even when a startup clear was coalesced with a new
/// caption, when no canonical file exists, or when replacing it failed. Both errors are visible
/// through the existing write-failure state. Called by the lock-owning serial worker.
fn write_caption(path: &Path, caption: &str, create: bool) -> io::Result<()> {
    let replacement = replace_caption(path, caption, create);
    let fragments = remove_crash_fragments(path);
    replacement.and(fragments)
}

/// Replace a small, private, UTF-8 text file atomically. A unique temporary file avoids following
/// an existing output-file symlink and prevents interleaved writes. Never include a title in logs.
fn replace_caption(path: &Path, caption: &str, create: bool) -> io::Result<()> {
    if !create && caption.is_empty() {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
    }
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "output folder missing"))?;
    fs::create_dir_all(folder)?;
    let partial = folder.join(format!(".on-air-{}.partial", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&partial)?;
        file.write_all(caption.as_bytes())?;
        crate::files::sync(&file)?;
        drop(file);
        fs::rename(&partial, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        std::env::temp_dir().join(format!("goosic-on-air-{}", uuid::Uuid::new_v4()))
    }

    fn ordinary(revision: u64, caption: &str) -> Job {
        Job {
            revision,
            caption: caption.into(),
            create: !caption.is_empty(),
            finish: None,
        }
    }

    #[test]
    fn transient_failure_clears_the_last_caption_without_reenabling_sharing() {
        let folder = folder();
        let file = folder.join(OUTPUT_FILE);
        let dest = file.clone();
        let (sender, jobs) = worker::channel();
        let (send_report, reports) = worker::channel();
        let run = std::thread::spawn(move || {
            let mut reject_first_clear = true;
            run_writer(
                jobs,
                &[Duration::ZERO],
                |job| {
                    if job.caption.is_empty() && std::mem::take(&mut reject_first_clear) {
                        Some(false) // e.g. a reader that momentarily blocks an atomic replace
                    } else {
                        Some(write_caption(&dest, &job.caption, job.create).is_ok())
                    }
                },
                |r| {
                    let _ = send_report.send((r.revision, r.ok));
                },
            );
        });
        let next = || reports.recv_timeout(Duration::from_secs(3)).unwrap();
        sender.send(ordinary(1, "Synthetic title")).unwrap();
        assert_eq!(next(), (1, true));
        assert_eq!(fs::read_to_string(&file).unwrap(), "Synthetic title");
        sender.send(ordinary(2, "")).unwrap();
        assert_eq!(next(), (2, false));
        assert_eq!(next(), (2, true));
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        drop(sender);
        run.join().unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn newer_choice_and_quit_preempt_pending_clear_without_republishing_old_captions() {
        let (sender, jobs) = worker::channel();
        let (send_report, reports) = worker::channel();
        let run = std::thread::spawn(move || {
            run_writer(
                jobs,
                &[Duration::from_secs(60)],
                |job| Some(job.revision == 2 || job.finish.is_some()),
                |r| {
                    let _ = send_report.send((r.revision, r.ok));
                },
            );
        });
        let next = || reports.recv_timeout(Duration::from_secs(3)).unwrap();
        sender.send(ordinary(1, "")).unwrap();
        assert_eq!(next(), (1, false));
        sender
            .send(ordinary(2, "New explicitly shared caption"))
            .unwrap();
        assert_eq!(next(), (2, true));
        sender.send(ordinary(3, "")).unwrap();
        assert_eq!(next(), (3, false));
        let (finish, receipt) = worker::channel();
        sender
            .send(Job {
                finish: Some(finish),
                ..ordinary(4, "")
            })
            .unwrap();
        assert_eq!(receipt.recv_timeout(Duration::from_secs(3)), Ok(true));
        assert_eq!(next(), (4, true));
        run.join().unwrap();
    }

    #[test]
    fn persistent_blank_failures_are_bounded_and_titles_and_unowned_files_never_retry() {
        let (sender, jobs) = worker::channel();
        let (send_report, reports) = worker::channel();
        let run = std::thread::spawn(move || {
            run_writer(
                jobs,
                &[Duration::ZERO; 2],
                |job| (job.revision != 3).then_some(false),
                |r| {
                    let _ = send_report.send(r.revision);
                },
            );
        });
        let next = || reports.recv_timeout(Duration::from_secs(3)).unwrap();
        sender.send(ordinary(1, "")).unwrap();
        assert_eq!([next(), next(), next()], [1; 3]);
        sender.send(ordinary(2, "Never retry this title")).unwrap();
        assert_eq!(next(), 2);
        sender.send(ordinary(3, "")).unwrap();
        assert_eq!(next(), 3);
        drop(sender);
        run.join().unwrap();
        assert!(reports.try_recv().is_err());
    }

    fn crash_fragment(folder: &Path) -> PathBuf {
        folder.join(format!(".on-air-{}.partial", uuid::Uuid::new_v4()))
    }

    #[test]
    fn disabled_start_cleans_exact_fragments_without_creating_output() {
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        let stale = crash_fragment(&folder);
        let malformed = folder.join(".on-air-not-a-uuid.partial");
        let unrelated = folder.join(format!(
            "{}.{}.partial",
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4()
        ));
        for path in [&stale, &malformed, &unrelated] {
            fs::write(path, "Synthetic private caption").unwrap();
        }
        let result = write_caption(&file, "", false);
        let removed = !stale.exists() && !file.exists();
        let preserved = malformed.exists() && unrelated.exists();
        fs::remove_dir_all(&folder).unwrap();
        result.unwrap();
        assert!(removed);
        assert!(preserved);
    }

    #[test]
    fn a_coalesced_start_directly_to_playback_still_cleans_old_fragments() {
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        let stale = crash_fragment(&folder);
        fs::write(&stale, "Synthetic old session caption").unwrap();
        let result = write_caption(&file, "Evening Water · The Harbor Lights", true);
        let removed = !stale.exists();
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        result.unwrap();
        assert!(removed);
        assert_eq!(text, "Evening Water · The Harbor Lights");
    }

    #[test]
    fn clear_cleans_fragments_even_if_the_main_file_cannot_be_replaced() {
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        fs::create_dir(&file).unwrap();
        let stale = crash_fragment(&folder);
        fs::write(&stale, "Synthetic stale caption").unwrap();
        let result = write_caption(&file, "", false);
        let removed = !stale.exists();
        fs::remove_dir_all(&folder).unwrap();
        assert!(result.is_err());
        assert!(removed);
    }

    #[cfg(unix)]
    #[test]
    fn stale_fragment_symlink_is_unlinked_not_traversed() {
        use std::os::unix::fs::symlink;
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        let outside = folder.join("unrelated");
        let stale = crash_fragment(&folder);
        fs::write(&outside, "Synthetic unrelated content").unwrap();
        symlink(&outside, &stale).unwrap();
        let result = write_caption(&file, "", false);
        let unlinked = fs::symlink_metadata(&stale).is_err();
        let preserved = fs::read_to_string(&outside).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        result.unwrap();
        assert!(unlinked);
        assert_eq!(preserved, "Synthetic unrelated content");
    }

    #[test]
    fn cleanup_failure_is_reported_without_recursing_and_output_is_blank() {
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        fs::write(&file, "Synthetic old session caption").unwrap();
        let stale = crash_fragment(&folder);
        fs::create_dir(&stale).unwrap();
        let nested = stale.join("unrelated");
        fs::write(&nested, "Synthetic unrelated content").unwrap();
        let result = write_caption(&file, "", false);
        let blank = fs::read_to_string(&file).unwrap();
        let preserved = fs::read_to_string(&nested).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(result.is_err());
        assert_eq!(blank, "");
        assert_eq!(preserved, "Synthetic unrelated content");
    }

    #[test]
    fn a_second_copy_cannot_clear_the_active_writers_output() {
        let folder = folder();
        let file = folder.join(OUTPUT_FILE);
        let owner = lock_output(&file).unwrap();
        write_caption(&file, "Evening Water · The Harbor Lights", true).unwrap();
        let fragment = crash_fragment(&folder);
        fs::write(&fragment, "Synthetic active write").unwrap();
        assert_eq!(
            lock_output(&file).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "Evening Water · The Harbor Lights"
        );
        assert!(fragment.exists());
        drop(owner);
        let next = lock_output(&file).unwrap();
        write_caption(&file, "", false).unwrap();
        assert!(!fragment.exists());
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        drop(next);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn output_lock_releases_even_if_a_duplicate_descriptor_outlives_the_writer() {
        let folder = folder();
        let file = folder.join(OUTPUT_FILE);
        let owner = lock_output(&file).unwrap();
        // An inherited descriptor shares the writer's open file description.
        // Ending the writer must relinquish the flock without waiting for it.
        let inherited = owner.0.try_clone().unwrap();
        let before = lock_output(&file).unwrap_err().kind();
        let still_held = lock_output(&file).unwrap_err().kind();
        drop(owner);
        let reacquired = lock_output(&file);
        let lock_file_kept = folder.join(".on-air.lock").is_file();
        let released = reacquired.is_ok();
        drop(reacquired);
        drop(inherited);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(before, io::ErrorKind::WouldBlock);
        assert_eq!(still_held, io::ErrorKind::WouldBlock);
        assert!(lock_file_kept);
        assert!(
            released,
            "a duplicate descriptor must not keep an ended writer locked"
        );
    }

    #[cfg(unix)]
    #[test]
    fn lock_symlink_is_not_opened() {
        use std::os::unix::fs::symlink;
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        let other = folder.join("unrelated");
        fs::write(&other, "Synthetic unrelated file").unwrap();
        symlink(&other, folder.join(".on-air.lock")).unwrap();
        let result = lock_output(&file);
        let preserved = fs::read_to_string(&other).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(result.is_err());
        assert_eq!(preserved, "Synthetic unrelated file");
    }

    #[test]
    fn output_file_is_exact_utf8_and_clears_without_saving_a_history() {
        let folder = folder();
        let file = folder.join(OUTPUT_FILE);
        write_caption(&file, "", false).unwrap();
        assert!(!file.exists());
        write_caption(&file, "Evening Water · The Harbor Lights", true).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "Evening Water · The Harbor Lights"
        );
        write_caption(&file, "雨音 · Écho", true).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "雨音 · Écho");
        write_caption(&file, "", false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn unwritable_target_fails_instead_of_claiming_success() {
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        fs::create_dir(&file).unwrap();
        assert!(write_caption(&file, "Synthetic title · Synthetic artist", true).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_output_symlink_is_replaced_not_followed() {
        use std::os::unix::fs::symlink;
        let folder = folder();
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(OUTPUT_FILE);
        let outside = folder.join("private");
        fs::write(&outside, "unchanged").unwrap();
        symlink(&outside, &file).unwrap();
        write_caption(&file, "Synthetic title · Synthetic artist", true).unwrap();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "unchanged");
        assert!(!fs::symlink_metadata(&file).unwrap().is_symlink());
        fs::remove_dir_all(&folder).unwrap();
    }
}

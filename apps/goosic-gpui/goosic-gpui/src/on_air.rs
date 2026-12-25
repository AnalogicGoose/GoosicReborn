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
                while let Ok(first) = jobs.recv() {
                    // If the disk fell behind a burst of skips, only write the most recent state.
                    let job = jobs.try_iter().last().unwrap_or(first);
                    let result = write_caption(&path, &job.caption, job.create);
                    let _ = reports.unbounded_send(Report {
                        revision: job.revision,
                        caption: job.caption,
                        ok: result.is_ok(),
                    });
                    if let Some(finish) = job.finish {
                        let _ = finish.send(result.is_ok());
                        break;
                    }
                }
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
        if !force && self.desired == (caption.clone(), create) {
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

/// Replace a small, private, UTF-8 text file atomically. A unique temporary file avoids following
/// an existing output-file symlink and prevents interleaved writes. Never include a title in logs.
fn write_caption(path: &Path, caption: &str, create: bool) -> io::Result<()> {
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

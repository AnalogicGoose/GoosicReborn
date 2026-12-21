//! The shell's side of `goosic-playback-helper`: start it, tell it what to load, and hear what
//! it accepted. The helper's pipe is private to this shell, as the service's is.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;

use futures::channel::mpsc::UnboundedSender;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum HelperEvent {
    Ready {
        engine: String,
    },
    #[serde(rename_all = "camelCase")]
    Sample {
        generation: u64,
        sequence: u64,
        state: String,
        position: f64,
        duration: f64,
        advertisement: bool,
    },
    Rejected {
        reason: String,
    },
    Error {
        message: String,
    },
    /// The helper exited or its pipe broke.
    #[serde(skip)]
    Gone,
}

pub struct PlaybackHelper {
    child: Child,
    stdin: Mutex<ChildStdin>,
}

impl PlaybackHelper {
    pub fn spawn(events: UnboundedSender<HelperEvent>) -> anyhow::Result<Self> {
        let path = std::env::var_os("GOOSIC_PLAYBACK_HELPER_PATH").unwrap_or_else(|| {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../playback-helper/target/release/goosic-playback-helper"
            )
            .into()
        });
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<HelperEvent>(&line) {
                    Ok(event) => {
                        if events.unbounded_send(event).is_err() {
                            return;
                        }
                    }
                    Err(error) => eprintln!("gpui spike: unreadable helper line: {error}"),
                }
            }
            let _ = events.unbounded_send(HelperEvent::Gone);
        });
        Ok(Self {
            child,
            stdin: Mutex::new(stdin),
        })
    }

    fn send(&self, command: serde_json::Value) {
        if let Ok(mut stdin) = self.stdin.lock() {
            let _ = writeln!(stdin, "{command}");
            let _ = stdin.flush();
        }
    }

    pub fn load(&self, video_id: &str, generation: u64) {
        self.send(serde_json::json!({
            "command": "load",
            "videoId": video_id,
            "generation": generation,
        }));
    }
}

impl Drop for PlaybackHelper {
    fn drop(&mut self) {
        self.send(serde_json::json!({ "command": "quit" }));
        let _ = self.child.wait();
    }
}

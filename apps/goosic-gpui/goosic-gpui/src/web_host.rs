//! The shell's side of `goosic-web-host` (contract C1, docs/WEB_HOST_PROTOCOL.md): start it, send
//! it commands, and hear its events. Its pipe is private to this shell, as the service's is.
//!
//! The wire types are the host's own source file rather than a copy or a dependency: depending on
//! the host's crate would bring its web engine into this process's build, and only the host may
//! hold one.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command as Process, Stdio};

use futures::channel::mpsc::UnboundedSender;

#[path = "../../goosic-web-host/src/protocol.rs"]
pub mod protocol;

use protocol::{Command, Event};

pub enum Heard {
    Event(Event),
    /// The host exited or its pipe broke. Playback has ended; nothing may load without a new
    /// lease.
    Gone,
}

pub struct WebHost {
    child: Child,
    stdin: ChildStdin,
}

impl WebHost {
    pub fn spawn(program: &OsStr, heard: UnboundedSender<Heard>) -> std::io::Result<Self> {
        let mut process = Process::new(program);
        #[cfg(windows)]
        goosic_shell_support::client::without_a_console(&mut process);
        let mut child = process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<Event>(&line) {
                    Ok(event) => {
                        if heard.unbounded_send(Heard::Event(event)).is_err() {
                            return;
                        }
                    }
                    // A parse error can quote the line, which may carry page data.
                    Err(_) => log::warn!("unreadable web host line"),
                }
            }
            let _ = heard.unbounded_send(Heard::Gone);
        });
        Ok(Self { child, stdin })
    }

    /// Whether the command reached the pipe. The host answers a refusal as an event.
    pub fn send(&mut self, command: &Command) -> bool {
        let Ok(line) = serde_json::to_string(command) else {
            return false;
        };
        writeln!(self.stdin, "{line}")
            .and_then(|()| self.stdin.flush())
            .is_ok()
    }
}

impl Drop for WebHost {
    fn drop(&mut self) {
        // A host that cannot be told to quit must not outlive the shell and keep playing.
        if !self.send(&Command::Quit {}) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

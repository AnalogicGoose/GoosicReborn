//! The shell's side of `goosic-web-host` (contract C1, docs/WEB_HOST_PROTOCOL.md): start it, send
//! it commands, and hear its events. Its pipe is private to this shell, as the service's is.
//!
//! The wire types are the host's own source file rather than a copy or a dependency: depending on
//! the host's crate would bring its web engine into this process's build, and only the host may
//! hold one.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;

#[path = "../../goosic-web-host/src/protocol.rs"]
pub mod protocol;

use protocol::{Command, Event};

/// How long a host told to quit has to close its web engine before it is ended. A host that hangs
/// on the way out must not hold the shell open with it.
const QUIT_GRACE: Duration = Duration::from_secs(3);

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
        let told = self.send(&Command::Quit {});
        finish(&mut self.child, told, QUIT_GRACE);
    }
}

/// Waits up to `grace` for a host that was told to quit, and ends it if it has not. True when it
/// left by itself.
fn finish(child: &mut Child, told: bool, grace: Duration) -> bool {
    let until = Instant::now() + grace;
    while told {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => break,
        }
    }
    if told {
        log::warn!("the web host did not quit in time, and was ended");
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn child(program: &str, argument: &str) -> Child {
        Process::new(program)
            .arg(argument)
            .stdin(Stdio::null())
            .spawn()
            .expect("a child")
    }

    #[test]
    fn a_host_that_quits_is_waited_for() {
        let mut quick = child("true", "quit");
        assert!(finish(&mut quick, true, Duration::from_secs(10)));
    }

    #[test]
    fn a_host_that_hangs_on_quit_is_ended() {
        let mut stuck = child("sleep", "30");
        let started = Instant::now();
        assert!(!finish(&mut stuck, true, Duration::from_millis(200)));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(stuck.try_wait().unwrap().is_some(), "it is gone");
    }
}

//! Shows the playing song on the listener's Discord profile while they have that turned on. What is
//! said is `goosic_shell_support::discord`'s; this is the connection, on a thread of its own, since
//! Discord may be slow to answer or not there at all.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use goosic_shell_support::discord::{self, Activity, Playing};

#[cfg(unix)]
type Connection = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Connection = std::fs::File;

/// Follows the player, and tells the thread only of a change.
#[derive(Default)]
pub struct Presence {
    thread: Option<Sender<Option<Activity>>>,
    last: Option<Activity>,
}

impl Presence {
    /// `playing` is nothing while the music is paused, during an advertisement, and with the
    /// setting off.
    pub fn show(&mut self, playing: Option<Playing>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let activity = playing.map(|playing| Activity::new(&playing, now.unwrap_or_default()));
        let same = match (&activity, &self.last) {
            (Some(now), Some(last)) => now.shows_the_same(last),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.last = activity.clone();
        let thread = self.thread.get_or_insert_with(|| {
            let (tell, told) = mpsc::channel();
            std::thread::spawn(move || follow(&told));
            tell
        });
        let _ = thread.send(activity);
    }
}

/// The latest change wins. Each waits a little first, so that a burst of skips settles into the
/// song that stays; one Discord did not take is offered again until it does or another replaces it.
fn follow(told: &Receiver<Option<Activity>>) {
    let mut connection = None;
    while let Ok(mut latest) = told.recv() {
        let mut wait = discord::MINIMUM_INTERVAL;
        loop {
            match told.recv_timeout(wait) {
                Ok(newer) => {
                    (latest, wait) = (newer, discord::MINIMUM_INTERVAL);
                    continue;
                }
                // Discord clears the status itself once the connection closes.
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if send(&mut connection, latest.as_ref()) || latest.is_none() {
                break;
            }
            wait = discord::RETRY_INTERVAL;
        }
    }
}

/// A connection kept from earlier goes stale when Discord restarts, so a failure on one is tried
/// once more on a new one.
fn send(connection: &mut Option<Connection>, activity: Option<&Activity>) -> bool {
    let frame = discord::set_activity(activity, std::process::id());
    if let Some(open) = connection {
        if exchange(open, &frame) {
            return true;
        }
        *connection = None;
    }
    // Nothing was shown on a connection that is gone, so there is nothing to clear.
    if activity.is_none() {
        return true;
    }
    *connection = connect();
    connection
        .as_mut()
        .is_some_and(|open| exchange(open, &frame))
}

fn connect() -> Option<Connection> {
    discord::SOCKETS
        .flat_map(open)
        .find_map(|mut open| exchange(&mut open, &discord::handshake()).then_some(open))
}

#[cfg(unix)]
fn open(index: u32) -> Vec<Connection> {
    let limit = Some(std::time::Duration::from_secs(2));
    // A Flatpak or Snap of Discord keeps its socket in a folder of its own.
    let folders = ["", "app/com.discordapp.Discord", "snap.discord"];
    let base = ["XDG_RUNTIME_DIR", "TMPDIR"]
        .into_iter()
        .find_map(std::env::var_os)
        .unwrap_or_else(|| "/tmp".into());
    folders
        .iter()
        .filter_map(|folder| {
            let path = std::path::Path::new(&base).join(folder);
            let stream = Connection::connect(path.join(format!("discord-ipc-{index}"))).ok()?;
            stream.set_read_timeout(limit).ok()?;
            stream.set_write_timeout(limit).ok()?;
            Some(stream)
        })
        .collect()
}

#[cfg(windows)]
fn open(index: u32) -> Vec<Connection> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\discord-ipc-{index}"))
        .into_iter()
        .collect()
}

fn exchange(open: &mut (impl Read + Write), frame: &[u8]) -> bool {
    let mut answer = || -> std::io::Result<Vec<u8>> {
        open.write_all(frame)?;
        open.flush()?;
        let mut header = [0; 8];
        open.read_exact(&mut header)?;
        let length = discord::reply_length(header).ok_or(std::io::ErrorKind::InvalidData)?;
        let mut body = vec![0; length];
        open.read_exact(&mut body)?;
        Ok(body)
    };
    match answer() {
        Ok(reply) => {
            log::info!("discord: {}", discord::loggable(&reply));
            true
        }
        Err(_) => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_taken_once_discord_answers_it() {
        let (mut here, mut there) = Connection::pair().unwrap();
        let discord = std::thread::spawn(move || {
            let mut header = [0; 8];
            there.read_exact(&mut header).unwrap();
            let mut body = vec![0; discord::reply_length(header).unwrap()];
            there.read_exact(&mut body).unwrap();
            let reply = br#"{"evt":"READY"}"#;
            there.write_all(&1u32.to_le_bytes()).unwrap();
            there
                .write_all(&(reply.len() as u32).to_le_bytes())
                .unwrap();
            there.write_all(reply).unwrap();
        });
        assert!(exchange(&mut here, &discord::handshake()));
        discord.join().unwrap();
        // Discord has quit.
        assert!(!exchange(&mut here, &discord::handshake()));
    }
}

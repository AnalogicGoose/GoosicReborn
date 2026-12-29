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

/// The latest change wins. Rate-limit publication, never an observed revocation.
/// A blocking exchange already in flight must finish before its worker can see a change.
fn follow(told: &Receiver<Option<Activity>>) {
    let mut connection = None;
    while let Ok(mut latest) = told.recv() {
        let mut wait = discord::MINIMUM_INTERVAL;
        loop {
            let Some(activity) = latest.as_ref() else {
                revoke(&mut connection, exchange);
                break;
            };
            match told.recv_timeout(wait) {
                Ok(newer) => {
                    (latest, wait) = (newer, discord::MINIMUM_INTERVAL);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            match offer(&mut connection, activity, told, connect, exchange) {
                Delivery::Sent => break,
                Delivery::Retry => wait = discord::RETRY_INTERVAL,
                Delivery::Newer(newer) => {
                    (latest, wait) = (newer, discord::MINIMUM_INTERVAL);
                }
                Delivery::Closed => return,
            }
        }
    }
}

struct Link<C> {
    open: C,
    // A frame was offered and answered. We do not assume the remote status was
    // accepted, but there may be activity to clear.
    may_have_activity: bool,
}

/// Clear once on a connection which may have published; never reconnect solely
/// to clear. Close even after a reply, which may not mean the clear was accepted.
fn revoke<C>(connection: &mut Option<Link<C>>, exchange: impl FnOnce(&mut C, &[u8]) -> bool) {
    if let Some(mut link) = connection.take().filter(|link| link.may_have_activity) {
        let frame = discord::set_activity(None, std::process::id());
        let _ = exchange(&mut link.open, &frame);
    }
}

enum Delivery {
    Sent,
    Retry,
    Newer(Option<Activity>),
    Closed,
}

/// Check again after any blocking connection/handshake. The chosen activity
/// cannot overtake a newer request (including an opt-out) waiting in the queue.
fn pending(told: &Receiver<Option<Activity>>) -> Option<Delivery> {
    use mpsc::TryRecvError;
    match told.try_recv() {
        Ok(newer) => Some(Delivery::Newer(newer)),
        Err(TryRecvError::Disconnected) => Some(Delivery::Closed),
        Err(TryRecvError::Empty) => None,
    }
}

/// A connection kept from earlier goes stale when Discord restarts, so a failure on one is tried
/// once more on a new one. The actual transport is injectable for offline tests.
fn offer<C>(
    connection: &mut Option<Link<C>>,
    activity: &Activity,
    told: &Receiver<Option<Activity>>,
    connect: impl FnOnce() -> Option<C>,
    mut exchange: impl FnMut(&mut C, &[u8]) -> bool,
) -> Delivery {
    let frame = discord::set_activity(Some(activity), std::process::id());
    if let Some(newer) = pending(told) {
        return newer;
    }
    if let Some(link) = connection {
        if exchange(&mut link.open, &frame) {
            link.may_have_activity = true;
            return Delivery::Sent;
        }
        *connection = None;
    }
    // A failed exchange can also have taken time. Do not start another handshake
    // for a song that no longer has permission to be published.
    if let Some(newer) = pending(told) {
        return newer;
    }
    *connection = connect().map(|open| Link {
        open,
        may_have_activity: false,
    });
    if let Some(newer) = pending(told) {
        // A connection that was just established has not published anything yet.
        // If sharing was revoked during that handshake, close it without sending.
        if matches!(&newer, Delivery::Newer(None) | Delivery::Closed) {
            *connection = None;
        }
        return newer;
    }
    if let Some(link) = connection {
        if exchange(&mut link.open, &frame) {
            link.may_have_activity = true;
            return Delivery::Sent;
        }
        // An unsuccessful exchange cannot confirm what the receiving client did
        // with the frame. Drop it rather than holding that handle across retries.
        *connection = None;
    }
    Delivery::Retry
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

#[cfg(test)]
mod disclosure_tests {
    use super::*;
    use goosic_shell_support::catalog::Track;

    fn synthetic_activity(title: &str) -> Activity {
        let track = Track {
            id: "synthetic".into(),
            video_id: "abcdefghijk".into(),
            title: title.into(),
            subtitle: String::new(),
            artist: "Synthetic listener choice".into(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        };
        Activity::new(
            &Playing {
                track: &track,
                position: 1.,
                duration: 180.,
            },
            std::time::Duration::from_secs(1000),
        )
    }

    #[test]
    fn revocation_explicitly_clears_an_existing_connection_then_closes_it() {
        for accepted in [false, true] {
            let mut connection = Some(Link {
                open: (),
                may_have_activity: true,
            });
            let mut calls = 0;
            revoke(&mut connection, |_, frame| {
                calls += 1;
                let body: serde_json::Value = serde_json::from_slice(&frame[8..]).unwrap();
                assert_eq!(body["cmd"], "SET_ACTIVITY");
                assert!(body["args"]["activity"].is_null());
                accepted
            });
            assert_eq!(calls, 1);
            assert!(connection.is_none());
            revoke(&mut connection, |_, _| {
                panic!("no connection, no clear attempt");
            });
            let mut unpublished = Some(Link {
                open: (),
                may_have_activity: false,
            });
            revoke(&mut unpublished, |_, _| {
                panic!("handshake only, no clear attempt");
            });
            assert!(unpublished.is_none());
        }
    }

    #[test]
    fn a_revocation_while_connecting_prevents_publication() {
        let (tell, told) = mpsc::channel();
        let mut connection = None;
        let delivery = offer(
            &mut connection,
            &synthetic_activity("Old"),
            &told,
            || {
                // Synthetic blocking connect returns after the user turns sharing off.
                tell.send(None).unwrap();
                Some(())
            },
            |_, _| panic!("must never publish the revoked activity"),
        );
        assert!(matches!(delivery, Delivery::Newer(None)));
        assert!(
            connection.is_none(),
            "no clear needed on an unpublished connection"
        );
    }

    #[test]
    fn a_revocation_during_a_failed_exchange_prevents_another_attempt() {
        let (tell, told) = mpsc::channel();
        let mut connection = Some(Link {
            open: (),
            may_have_activity: true,
        });
        let delivery = offer(
            &mut connection,
            &synthetic_activity("Old"),
            &told,
            || panic!("must not reconnect for a revoked activity"),
            |_, _| {
                // An earlier exchange was already in flight when sharing was turned off.
                tell.send(None).unwrap();
                false
            },
        );
        assert!(matches!(delivery, Delivery::Newer(None)));
        assert!(connection.is_none());
    }

    #[test]
    fn connecting_catches_a_newer_song_or_closed_session() {
        let (tell, told) = mpsc::channel();
        let mut connection = None;
        let newer = synthetic_activity("New");
        let delivery = offer(
            &mut connection,
            &synthetic_activity("Old"),
            &told,
            || {
                tell.send(Some(newer.clone())).unwrap();
                Some(())
            },
            |_, _| panic!("must not publish the superseded activity"),
        );
        assert!(matches!(delivery, Delivery::Newer(Some(activity)) if activity == newer));
        let delivery = offer(
            &mut connection,
            &newer,
            &told,
            || panic!("a connection already exists"),
            |_, _| true,
        );
        assert!(matches!(delivery, Delivery::Sent));
        drop(tell);
        let delivery = offer(
            &mut connection,
            &newer,
            &told,
            || panic!("must not initiate a closed session"),
            |_, _| panic!("must not publish after session close"),
        );
        assert!(matches!(delivery, Delivery::Closed));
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

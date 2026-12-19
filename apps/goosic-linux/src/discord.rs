//! Discord Rich Presence over the desktop app's local Unix IPC socket.
//!
//! Nothing leaves this machine from Goosic: the local Discord desktop app, already signed in,
//! publishes the activity when enabled in Settings. All socket I/O runs on a dedicated background
//! thread with >=4s coalescing so the GTK main loop never blocks.
//!
//! When Discord is not open yet, the worker keeps the song and offers it again every few seconds
//! until Discord answers or a newer change replaces it, as the macOS and Windows shells do. The
//! main thread already counts that song as sent, so without the retry a Discord opened after
//! Goosic would show nothing until the next song.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// The Goosic application on Discord's developer portal (same public client ID as macOS & Windows).
pub const APPLICATION_ID: &str = "1526113133570293800";

/// Discord ignores a client that updates presence faster than ~5 times per 20 seconds.
const MIN_INTERVAL: Duration = Duration::from_secs(4);
/// How long to wait before offering a song again to a Discord that did not answer.
const RETRY_INTERVAL: Duration = Duration::from_secs(15);
const IO_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordActivity {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub started_unix_ms: i64,
    pub ends_unix_ms: Option<i64>,
}

impl DiscordActivity {
    pub fn from_playback(
        title: &str,
        artist: &str,
        album: &str,
        artwork_url: Option<&str>,
        position_seconds: f64,
        duration_seconds: f64,
    ) -> Option<Self> {
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis() as i64;
        let pos_ms = if position_seconds.is_finite() && position_seconds >= 0.0 {
            (position_seconds * 1000.0).round() as i64
        } else {
            0
        };
        let started_unix_ms = now_ms.saturating_sub(pos_ms);
        let ends_unix_ms = if duration_seconds.is_finite() && duration_seconds > 0.0 {
            Some(started_unix_ms.saturating_add((duration_seconds * 1000.0).round() as i64))
        } else {
            None
        };
        Some(Self {
            title: title.to_owned(),
            artist: artist.trim().to_owned(),
            album: album.trim().to_owned(),
            artwork_url: artwork_url
                .filter(|url| url.starts_with("https://"))
                .map(str::to_owned),
            started_unix_ms,
            ends_unix_ms,
        })
    }

    fn same_track_and_timing(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.artwork_url == other.artwork_url
            && (self.started_unix_ms - other.started_unix_ms).abs() < 3_500
    }
}

enum Command {
    Update(Option<DiscordActivity>),
    Shutdown,
}

pub struct DiscordPresence {
    enabled: Cell<bool>,
    last_sent: RefCell<Option<DiscordActivity>>,
    tx: Option<Sender<Command>>,
}

impl DiscordPresence {
    pub fn start() -> Self {
        let enabled = read_enabled_preference();
        let (tx, rx) = mpsc::channel::<Command>();
        let spawned = std::thread::Builder::new()
            .name("goosic-discord-ipc".to_owned())
            .spawn(move || {
                let mut socket: Option<UnixStream> = None;
                let mut nonce: u64 = 0;
                worker_loop(rx, MIN_INTERVAL, RETRY_INTERVAL, |activity| {
                    nonce = nonce.wrapping_add(1);
                    send_activity(&mut socket, activity, nonce)
                })
            })
            .is_ok();
        Self {
            enabled: Cell::new(enabled),
            last_sent: RefCell::new(None),
            tx: spawned.then_some(tx),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.get()
    }

    pub fn set_enabled(&self, enabled: bool) {
        if self.enabled.replace(enabled) == enabled {
            return;
        }
        write_enabled_preference(enabled);
        if !enabled {
            self.clear();
        }
    }

    pub fn update(&self, activity: Option<DiscordActivity>) {
        let desired = if self.enabled.get() { activity } else { None };
        let unchanged = match (self.last_sent.borrow().as_ref(), desired.as_ref()) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_track_and_timing(b),
            _ => false,
        };
        if unchanged {
            return;
        }
        *self.last_sent.borrow_mut() = desired.clone();
        if let Some(tx) = &self.tx {
            let _ = tx.send(Command::Update(desired));
        }
    }

    pub fn clear(&self) {
        if self.last_sent.borrow_mut().take().is_some() {
            if let Some(tx) = &self.tx {
                let _ = tx.send(Command::Update(None));
            }
        }
    }
}

impl Drop for DiscordPresence {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Command::Update(None));
            let _ = tx.send(Command::Shutdown);
        }
    }
}

/// Sends the latest change at most once per `min_interval`. A song Discord did not take is kept and
/// offered again after `retry_interval`, unless a newer change replaces it first; a clear is not
/// kept, because a Discord that is not running shows nothing anyway.
fn worker_loop(
    rx: mpsc::Receiver<Command>,
    min_interval: Duration,
    retry_interval: Duration,
    mut send: impl FnMut(Option<&DiscordActivity>) -> bool,
) {
    let mut pending: Option<Option<DiscordActivity>> = None;
    let mut next_allowed = Instant::now();

    loop {
        let wait = if pending.is_some() {
            next_allowed.saturating_duration_since(Instant::now())
        } else {
            Duration::from_secs(60)
        };

        match rx.recv_timeout(wait) {
            Ok(Command::Update(activity)) => pending = Some(activity),
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(next) = pending.take() {
                    send(next.as_ref());
                }
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        if Instant::now() < next_allowed {
            continue;
        }
        let Some(next) = pending.take() else {
            continue;
        };
        if send(next.as_ref()) || next.is_none() {
            next_allowed = Instant::now() + min_interval;
        } else {
            pending = Some(next);
            next_allowed = Instant::now() + retry_interval;
        }
    }
}

/// Sends one status, and says whether Discord took it.
fn send_activity(
    socket: &mut Option<UnixStream>,
    activity: Option<&DiscordActivity>,
    nonce: u64,
) -> bool {
    if activity.is_none() && socket.is_none() {
        return true;
    }
    let payload = set_activity_payload(activity, std::process::id(), nonce);
    // A socket kept from earlier goes stale when Discord restarts, so a failure on one is tried
    // once more on a fresh connection.
    for _ in 0..2 {
        let reused = socket.is_some();
        if !reused {
            *socket = connect_and_handshake();
        }
        let Some(stream) = socket.as_mut() else {
            return false;
        };
        if write_frame(stream, 1, &payload).is_ok() && read_frame(stream).is_ok() {
            return true;
        }
        *socket = None;
        if !reused {
            return false;
        }
    }
    false
}

fn connect_and_handshake() -> Option<UnixStream> {
    for path in candidate_socket_paths() {
        let Ok(mut stream) = UnixStream::connect(&path) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        let handshake = json!({
            "v": 1,
            "client_id": APPLICATION_ID,
        });
        if write_frame(&mut stream, 0, &handshake).is_ok() && read_frame(&mut stream).is_ok() {
            return Some(stream);
        }
    }
    None
}

pub fn candidate_socket_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let base = PathBuf::from(runtime);
        dirs.push(base.clone());
        dirs.push(base.join("app/com.discordapp.Discord"));
        dirs.push(base.join("snap.discord"));
    }
    if let Ok(tmp) = std::env::var("TMPDIR") {
        dirs.push(PathBuf::from(tmp));
    }
    dirs.push(PathBuf::from("/tmp"));

    let mut paths = Vec::new();
    for dir in dirs {
        for index in 0..10 {
            paths.push(dir.join(format!("discord-ipc-{index}")));
        }
    }
    paths
}

/// Discord refuses a text field shorter than two or longer than 128 characters. A short one is
/// padded with U+2800, a blank Discord does not trim away, as on macOS and Windows.
pub fn clamp_field(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out: String = if trimmed.chars().count() > 128 {
        trimmed
            .chars()
            .take(127)
            .chain(std::iter::once('…'))
            .collect()
    } else {
        trimmed.to_owned()
    };
    while out.chars().count() < 2 {
        out.push('\u{2800}');
    }
    Some(out)
}

pub fn set_activity_payload(activity: Option<&DiscordActivity>, pid: u32, nonce: u64) -> Value {
    let activity_json = match activity {
        Some(activity) => {
            let mut obj = serde_json::Map::new();
            // Type 2 = "Listening to"
            obj.insert("type".to_owned(), json!(2));
            if let Some(details) = clamp_field(&activity.title) {
                obj.insert("details".to_owned(), json!(details));
            }
            // An empty artist reads "Goosic", as on macOS and Windows.
            let state = clamp_field(&activity.artist).or_else(|| clamp_field("Goosic"));
            obj.insert("state".to_owned(), json!(state));
            let mut timestamps = serde_json::Map::new();
            timestamps.insert("start".to_owned(), json!(activity.started_unix_ms));
            if let Some(end) = activity.ends_unix_ms {
                timestamps.insert("end".to_owned(), json!(end));
            }
            obj.insert("timestamps".to_owned(), Value::Object(timestamps));

            let mut assets = serde_json::Map::new();
            if let Some(url) = activity
                .artwork_url
                .as_deref()
                .filter(|u| u.starts_with("https://"))
            {
                assets.insert("large_image".to_owned(), json!(url));
            }
            if !assets.is_empty() {
                // The cover's caption is the album, or the song when there is none.
                let caption = clamp_field(&activity.album).or_else(|| clamp_field(&activity.title));
                assets.insert("large_text".to_owned(), json!(caption));
                obj.insert("assets".to_owned(), Value::Object(assets));
            }
            Value::Object(obj)
        }
        None => Value::Null,
    };

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity_json,
        },
        "nonce": format!("goosic-{nonce}"),
    })
}

pub fn encode_frame(opcode: u32, payload: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

fn write_frame(stream: &mut UnixStream, opcode: u32, payload: &Value) -> std::io::Result<()> {
    let frame = encode_frame(opcode, payload);
    stream.write_all(&frame)
}

fn read_frame(stream: &mut UnixStream) -> std::io::Result<Vec<u8>> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 256 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Discord IPC frame too large",
        ));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Ok(body)
}

fn preference_path() -> PathBuf {
    gtk::glib::user_config_dir()
        .join("goosic")
        .join("discord_presence")
}

fn read_enabled_preference() -> bool {
    std::fs::read_to_string(preference_path())
        .map(|text| text.trim() == "1")
        .unwrap_or(false)
}

fn write_enabled_preference(enabled: bool) {
    let path = preference_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, if enabled { "1\n" } else { "0\n" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_clamped_to_discords_length_bounds() {
        assert_eq!(clamp_field("   "), None);
        assert_eq!(clamp_field("X").as_deref(), Some("X\u{2800}"));
        let long = "a".repeat(200);
        let clamped = clamp_field(&long).unwrap();
        assert_eq!(clamped.chars().count(), 128);
        assert!(clamped.ends_with('…'));
    }

    fn song(title: &str) -> DiscordActivity {
        DiscordActivity {
            title: title.into(),
            artist: String::new(),
            album: String::new(),
            artwork_url: None,
            started_unix_ms: 0,
            ends_unix_ms: None,
        }
    }

    #[test]
    fn an_empty_artist_reads_goosic() {
        let payload = set_activity_payload(Some(&song("Slide")), 42, 1);
        assert_eq!(payload["args"]["activity"]["state"], "Goosic");
    }

    /// Runs the worker with millisecond intervals and a fake Discord that answers from the
    /// `answers` list, and returns the titles of what it was asked to send, in order.
    fn sends(commands: Vec<(u64, Command)>, answers: Vec<bool>, run_ms: u64) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let worker = std::thread::spawn(move || {
            let mut answers = answers.into_iter();
            worker_loop(
                rx,
                Duration::from_millis(20),
                Duration::from_millis(60),
                |activity| {
                    let title = activity.map_or("-".to_owned(), |a| a.title.clone());
                    log.lock().unwrap().push(title);
                    answers.next().unwrap_or(true)
                },
            );
        });
        let begun = Instant::now();
        for (at_ms, command) in commands {
            let at = Duration::from_millis(at_ms);
            std::thread::sleep(at.saturating_sub(begun.elapsed()));
            tx.send(command).unwrap();
        }
        std::thread::sleep(Duration::from_millis(run_ms).saturating_sub(begun.elapsed()));
        drop(tx);
        worker.join().unwrap();
        let asked = asked.lock().unwrap().clone();
        asked
    }

    #[test]
    fn a_song_discord_did_not_take_is_offered_again() {
        // Discord is closed for the first offer and open for the second.
        let asked = sends(
            vec![(0, Command::Update(Some(song("Slide"))))],
            vec![false, true],
            200,
        );
        assert_eq!(asked, ["Slide", "Slide"]);
    }

    #[test]
    fn a_newer_song_replaces_one_waiting_to_be_offered_again() {
        let asked = sends(
            vec![
                (0, Command::Update(Some(song("Slide")))),
                (20, Command::Update(Some(song("Feels")))),
            ],
            vec![false, true],
            200,
        );
        assert_eq!(asked, ["Slide", "Feels"]);
    }

    #[test]
    fn a_clear_discord_did_not_take_is_not_offered_again() {
        let asked = sends(vec![(0, Command::Update(None))], vec![false], 200);
        assert_eq!(asked, ["-"]);
    }

    #[test]
    fn payload_includes_listening_type_and_https_artwork_only() {
        let activity = DiscordActivity {
            title: "Slide".into(),
            artist: "Calvin Harris".into(),
            album: "Funk Wav Bounces".into(),
            artwork_url: Some("https://lh3.googleusercontent.com/cover".into()),
            started_unix_ms: 1_700_000_000_000,
            ends_unix_ms: Some(1_700_000_200_000),
        };
        let payload = set_activity_payload(Some(&activity), 42, 7);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["activity"]["type"], 2);
        assert_eq!(payload["args"]["activity"]["details"], "Slide");
        assert_eq!(payload["args"]["activity"]["state"], "Calvin Harris");
        assert_eq!(
            payload["args"]["activity"]["assets"]["large_image"],
            "https://lh3.googleusercontent.com/cover"
        );

        let cleared = set_activity_payload(None, 42, 8);
        assert!(cleared["args"]["activity"].is_null());
    }

    #[test]
    fn frame_encoding_writes_little_endian_header() {
        let payload = json!({"v": 1});
        let frame = encode_frame(0, &payload);
        assert_eq!(&frame[0..4], &0u32.to_le_bytes());
        let len = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]) as usize;
        assert_eq!(len, frame.len() - 8);
    }
}

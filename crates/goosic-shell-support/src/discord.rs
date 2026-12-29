//! What Discord is told about the playing song, and how it is said.
//!
//! The Discord desktop app, already signed in, listens on a local socket or named pipe and
//! publishes the status itself. No token, cookie or account detail is read or sent: only the
//! song's title, artist, album, cover address and times, and only while the listener has the
//! setting on. The shell owns the connection; this owns the words, so no two shells can tell
//! Discord different things. The SwiftUI and WinUI shells keep copies of it
//! (`DiscordPresence+macOS.swift`, `Service/DiscordPresence.cs`).

use std::time::Duration;

use serde_json::{json, Value};

use crate::catalog::Track;

/// Goosic on Discord's developer portal. It is public: every client that shows a status sends it.
pub const APPLICATION_ID: &str = "1526113133570293800";
/// Discord ignores a client that changes its status faster than about five times in twenty seconds.
pub const MINIMUM_INTERVAL: Duration = Duration::from_secs(4);
/// How long to wait before offering a song again to a Discord that did not answer.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(15);
/// The most Discord sends back in one frame that is worth reading.
pub const MAX_REPLY_BYTES: usize = 64 * 1024;
/// Discord listens on the first free one of these.
pub const SOCKETS: std::ops::Range<u32> = 0..10;
/// How far the song's start may move before Discord's clock is told again. Less than this is the
/// player's own estimate wavering; more is a seek, a stall, or the song starting over.
const DRIFT_MS: i64 = 2_000;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;

/// What the shell knows about playback when it asks what to show.
pub struct Playing<'a> {
    pub track: &'a Track,
    pub position: f64,
    pub duration: f64,
}

/// A status: what it is of, to tell a change from a repeat, and what Discord is sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    key: (String, i64),
    /// When the song would have started, had it played straight through, in milliseconds since 1970.
    started: i64,
    body: Value,
}

impl Activity {
    /// `now` is the wall clock, since 1970.
    pub fn new(playing: &Playing, now: Duration) -> Self {
        let track = playing.track;
        let finite = |value: f64| if value.is_finite() { value.max(0.) } else { 0. };
        let (position, duration) = (finite(playing.position), finite(playing.duration));
        let started = now.as_millis() as i64 - (position * 1000.) as i64;
        let mut times = json!({ "start": started });
        if duration > 0. {
            times["end"] = (started + (duration * 1000.) as i64).into();
        }
        let mut body = json!({
            // "Listening to", the way music players appear.
            "type": 2,
            "details": field(&track.title),
            "state": field(if track.artist.is_empty() { "Goosic" } else { &track.artist }),
            "timestamps": times,
        });
        let cover = track.thumbnail.as_deref();
        if let Some(cover) = cover.filter(|cover| cover.starts_with("https://")) {
            let album = if track.album.is_empty() {
                &track.title
            } else {
                &track.album
            };
            body["assets"] = json!({ "large_image": cover, "large_text": field(album) });
        }
        Self {
            key: (track.video_id.clone(), duration as i64),
            started,
            body,
        }
    }

    /// Whether Discord already shows this: the same song at the same length, at the same place.
    /// A song that plays on moves its position and the wall clock together, which Discord counts
    /// itself. A seek, or the song starting over, moves only the position, and its bar would be
    /// wrong until the next song.
    pub fn shows_the_same(&self, other: &Self) -> bool {
        self.key == other.key && (self.started - other.started).abs() < DRIFT_MS
    }
}

/// Discord refuses a text shorter than two characters or longer than 128.
fn field(text: &str) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count > 128 {
        return text.chars().take(127).chain(['…']).collect();
    }
    let blanks = 2usize.saturating_sub(count);
    text.chars()
        .chain(std::iter::repeat_n('\u{2800}', blanks))
        .collect()
}

fn frame(opcode: u32, body: &Value) -> Vec<u8> {
    let body = body.to_string();
    let mut bytes = opcode.to_le_bytes().to_vec();
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body.bytes());
    bytes
}

/// The first thing said on a new connection.
pub fn handshake() -> Vec<u8> {
    frame(HANDSHAKE, &json!({ "v": 1, "client_id": APPLICATION_ID }))
}

/// Shows a song, or clears the status.
pub fn set_activity(activity: Option<&Activity>, process: u32) -> Vec<u8> {
    let nonce = uuid::Uuid::new_v4().to_string();
    let activity = activity.map(|activity| &activity.body);
    let body = json!({
        "cmd": "SET_ACTIVITY",
        "nonce": nonce,
        "args": { "pid": process, "activity": activity },
    });
    frame(FRAME, &body)
}

/// How long the body after a reply's eight-byte header is, unless it is too long to be one.
pub fn reply_length(header: [u8; 8]) -> Option<usize> {
    let length = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
    (length <= MAX_REPLY_BYTES).then_some(length)
}

/// What of a reply may be logged: the event's name, and an error's message. Discord's READY also
/// describes the signed-in Discord user, which has no business in Goosic's log.
pub fn loggable(reply: &[u8]) -> String {
    let reply: Value = serde_json::from_slice(reply).unwrap_or_default();
    let event = reply["evt"].as_str().unwrap_or("reply");
    match reply["data"]["message"].as_str() {
        Some(message) if event == "ERROR" => format!("{event}: {message}"),
        _ => event.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str) -> Track {
        Track {
            id: "a".into(),
            title: title.into(),
            subtitle: String::new(),
            artist: "Signal Fires".into(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: "abcdefghijk".into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: Some("https://example.test/a.jpg".into()),
        }
    }

    fn activity(track: &Track, position: f64) -> Activity {
        let playing = Playing {
            track,
            position,
            duration: 200.,
        };
        Activity::new(&playing, Duration::from_secs(1000))
    }

    fn body(frame: &[u8]) -> Value {
        let length = reply_length(frame[..8].try_into().unwrap()).unwrap();
        assert_eq!(length, frame.len() - 8);
        serde_json::from_slice(&frame[8..]).unwrap()
    }

    #[test]
    fn a_song_is_shown_with_its_times_and_its_cover() {
        let shown = set_activity(Some(&activity(&track("Afterglow"), 40.)), 7);
        assert_eq!(shown[0], 1);
        let shown = body(&shown);
        assert_eq!(shown["cmd"], "SET_ACTIVITY");
        let activity = &shown["args"]["activity"];
        assert_eq!(activity["type"], 2);
        assert_eq!(activity["timestamps"]["start"], 960_000);
        assert_eq!(activity["timestamps"]["end"], 1_160_000);
        assert_eq!(activity["assets"]["large_text"], "Afterglow");
        assert!(body(&set_activity(None, 7))["args"]["activity"].is_null());
        assert_eq!(body(&handshake())["client_id"], APPLICATION_ID);
    }

    #[test]
    fn a_text_fits_what_discord_takes() {
        assert_eq!(field(" x "), "x\u{2800}");
        assert_eq!(field("").chars().count(), 2);
        let long = field(&"é".repeat(300));
        assert_eq!(long.chars().count(), 128);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_new_song_or_a_new_place_in_it_is_news() {
        let one = track("Afterglow");
        let at = |position: f64, now: u64| {
            let playing = Playing {
                track: &one,
                position,
                duration: 200.,
            };
            Activity::new(&playing, Duration::from_secs(now))
        };
        // Playing on: forty-nine seconds later, forty-nine seconds further in.
        assert!(at(1., 1000).shows_the_same(&at(50., 1049)));
        // The player's estimate wavers by less than a second.
        assert!(at(10., 1000).shows_the_same(&at(10.5, 1000)));
        // A seek, and the song starting over on Repeat One.
        assert!(!at(1., 1000).shows_the_same(&at(50., 1000)));
        assert!(!at(199., 1000).shows_the_same(&at(0., 1001)));
        let other = Track {
            video_id: "zyxwvutsrqp".into(),
            ..one.clone()
        };
        assert!(!activity(&one, 1.).shows_the_same(&activity(&other, 1.)));
    }

    #[test]
    fn nothing_of_the_discord_user_is_logged() {
        let ready = br#"{"evt":"READY","data":{"user":{"username":"private"}}}"#;
        assert_eq!(loggable(ready), "READY");
        let error = br#"{"evt":"ERROR","data":{"message":"Invalid"}}"#;
        assert_eq!(loggable(error), "ERROR: Invalid");
        assert_eq!(reply_length([0, 0, 0, 0, 0, 0, 0, 1]), None);
    }
}

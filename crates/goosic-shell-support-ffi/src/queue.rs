//! The shared queue engine and the stateless shell rules, over JSON.
//!
//! The bridge functions above take and return plain values because each is one question with a
//! small answer. The queue is a state machine with a few dozen commands, and the rules beside it
//! keep growing, so a C function per case would be a second, hand-maintained copy of the API in
//! every shell. Instead each crosses as JSON: one command in, one [`Outcome`] out, with the
//! serde shapes in `goosic-shell-support` as the single definition. A call is microseconds, which
//! is nothing beside a click, a track end or a frame.
//!
//! Every answer is an object with either `ok` (the result) or `error` (a sentence). A malformed
//! command is answered rather than ignored, so a shell that sends the wrong shape finds out in its
//! tests instead of losing a click.
//!
//! [`Outcome`]: goosic_shell_support::queue_engine::Outcome

use std::ffi::c_char;
use std::sync::Mutex;

use goosic_shell_support::navigation::RepeatMode;
use goosic_shell_support::player_text;
use goosic_shell_support::queue_engine::{self, Command, LaunchSurface, QueueEngine};
use goosic_shell_support::saved_queue::{self, SavedQueue};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{borrow, hand_over};

/// An engine owned by the caller between [`goosic_queue_new`] and [`goosic_queue_free`].
///
/// The mutex makes a call from the wrong thread wait rather than corrupt the queue. Both shells
/// drive it from their UI thread, so it is never contended.
pub struct GoosicQueue(Mutex<QueueEngine>);

fn answer(result: Result<Value, String>) -> *mut c_char {
    let value = match result {
        Ok(ok) => json!({ "ok": ok }),
        Err(error) => json!({ "error": error }),
    };
    hand_over(value.to_string())
}

/// Creates a queue. Hand it back to [`goosic_queue_free`] exactly once.
#[no_mangle]
pub extern "C" fn goosic_queue_new() -> *mut GoosicQueue {
    Box::into_raw(Box::new(GoosicQueue(Mutex::new(QueueEngine::new()))))
}

/// Frees a queue. Null is accepted and ignored.
///
/// # Safety
///
/// `queue` must have come from [`goosic_queue_new`] and must not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn goosic_queue_free(queue: *mut GoosicQueue) {
    if !queue.is_null() {
        drop(unsafe { Box::from_raw(queue) });
    }
}

/// Applies one JSON command and answers `{"ok": Outcome}` or `{"error": "..."}`. The answer is
/// owned by the caller until [`crate::goosic_string_free`].
///
/// # Safety
///
/// `queue` must be a live queue from [`goosic_queue_new`]; `command` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn goosic_queue_handle(
    queue: *mut GoosicQueue,
    command: *const c_char,
) -> *mut c_char {
    if queue.is_null() {
        return answer(Err("no queue".to_owned()));
    }
    let Some(command) = (unsafe { borrow(command) }) else {
        return answer(Err("the command is not UTF-8 text".to_owned()));
    };
    let command: Command = match serde_json::from_str(command) {
        Ok(command) => command,
        Err(error) => return answer(Err(format!("unreadable queue command: {error}"))),
    };
    let queue = unsafe { &*queue };
    // A panic inside the engine would poison the lock; the queue it guarded is still the best
    // state there is, so it is recovered rather than lost.
    let mut engine = queue
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let outcome = engine.handle(command);
    answer(serde_json::to_value(outcome).map_err(|error| error.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Surface {
    surface: LaunchSurface,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SongCount {
    count: usize,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SleepTimer {
    #[serde(default)]
    remaining_seconds: Option<f64>,
    #[serde(default)]
    end_of_song: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpNext {
    #[serde(default)]
    source: Option<String>,
    remaining: usize,
    #[serde(default)]
    finding_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Failure {
    code: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    subject: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChooseUpdate {
    feed: String,
    current: Option<String>,
    platform: String,
    channel: String,
    #[serde(default)]
    reinstall: bool,
}

#[derive(Deserialize)]
struct ReleaseList {
    releases: String,
}

#[derive(Deserialize)]
struct Channel {
    channel: String,
}

#[derive(Deserialize)]
struct Metadata {
    metadata: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedQueueRestore {
    text: String,
    #[serde(default)]
    account_id: Option<String>,
}

/// The text a shell writes for its queue, or `null` when there is nothing to keep.
///
/// The arguments are the file's own shape without its version: `accountId`, `index`,
/// `sourceTitle`, `sourceKey` and `tracks`, each track in the file's row shape. Going through
/// the reader means a row is held to the same rules on the way out as on the way back in.
fn saved_queue_text(input: &str) -> Result<Value, String> {
    let mut value: Value = parse(input)?;
    let Some(object) = value.as_object_mut() else {
        return Err("the arguments are not an object".to_owned());
    };
    object.insert("version".to_owned(), json!(saved_queue::FORMAT_VERSION));
    Ok(SavedQueue::from_json(&value.to_string())
        .map(|saved| json!(saved.to_json()))
        .unwrap_or(Value::Null))
}

/// What a saved file puts back for `accountId`, or `null` when it is damaged, empty or another
/// account's: the rows, the row the queue is on and its source. The shell sends them to its queue
/// as a `restore` command, carrying the rows so each new entry keeps its full track.
fn saved_queue_restore(input: &str) -> Result<Value, String> {
    let SavedQueueRestore { text, account_id } = parse(input)?;
    let Some(saved) = SavedQueue::from_json(&text) else {
        return Ok(Value::Null);
    };
    if saved.restore_command(account_id.as_deref()).is_none() {
        return Ok(Value::Null);
    }
    let file: Value = serde_json::from_str(&saved.to_json()).map_err(|error| error.to_string())?;
    Ok(json!({
        "tracks": file["tracks"],
        "current": saved.index,
        "sourceTitle": saved.source_title,
        "sourceKey": saved.source_key,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repeat {
    repeat: RepeatMode,
}

fn parse<T: for<'de> Deserialize<'de>>(input: &str) -> Result<T, String> {
    serde_json::from_str(input).map_err(|error| format!("unreadable arguments: {error}"))
}

/// Answers one stateless rule by name.
pub fn call_rule(name: &str, input: &str) -> Result<Value, String> {
    match name {
        "launchKind" => {
            let Surface { surface } = parse(input)?;
            Ok(json!(queue_engine::launch_kind_for(surface)))
        }
        "songCount" => {
            let SongCount { count, has_more } = parse(input)?;
            Ok(json!(player_text::song_count(count, has_more)))
        }
        "sleepTimer" => {
            let SleepTimer {
                remaining_seconds,
                end_of_song,
            } = parse(input)?;
            Ok(json!(player_text::sleep_timer(
                remaining_seconds,
                end_of_song
            )))
        }
        "upNext" => {
            let UpNext {
                source,
                remaining,
                finding_more,
            } = parse(input)?;
            Ok(json!(player_text::up_next(
                source.as_deref(),
                remaining,
                finding_more
            )))
        }
        "nextRepeat" => {
            let Repeat { repeat } = parse(input)?;
            Ok(json!(repeat.next()))
        }
        "failureText" => {
            let Failure {
                code,
                message,
                subject,
            } = parse(input)?;
            let text = goosic_shell_support::catalog::failure_text(&code, &message, &subject);
            Ok(json!({ "title": text.title, "detail": text.detail }))
        }
        "chooseUpdate" => {
            use goosic_shell_support::update_feed::{choose, Wanted};
            let ChooseUpdate {
                feed,
                current,
                platform,
                channel,
                reinstall,
            } = parse(input)?;
            let wanted = if reinstall {
                Wanted::Reinstall
            } else {
                Wanted::Newer
            };
            choose(
                &feed,
                current.as_deref(),
                &platform,
                goosic_shell_support::updates::UpdateChannel::parse(&channel),
                wanted,
            )
            // Wrapped, so "nothing to offer" and "the feed is unusable" stay different answers.
            .map(|offer| json!({ "offer": offer }))
            .map_err(|error| error.to_string())
        }
        "buildUpdateFeed" => {
            let ReleaseList { releases } = parse(input)?;
            goosic_shell_support::update_feed::build_feed(&releases)
                .map(|feed| json!(feed))
                .map_err(|error| error.to_string())
        }
        "releasesPage" => {
            let Channel { channel } = parse(input)?;
            Ok(json!(goosic_shell_support::update_feed::releases_page(
                goosic_shell_support::updates::UpdateChannel::parse(&channel)
            )))
        }
        "updateChannels" => {
            use goosic_shell_support::updates::{sparkle_channels, UpdateChannel};
            let Channel { channel } = parse(input)?;
            Ok(json!(sparkle_channels(UpdateChannel::parse(&channel))))
        }
        "loginSummary" => {
            let Metadata { metadata } = parse(input)?;
            Ok(json!(goosic_shell_support::login::sanitize_metadata(
                metadata.as_bytes()
            )))
        }
        "savedQueueText" => saved_queue_text(input),
        "savedQueueRestore" => saved_queue_restore(input),
        other => Err(format!("no rule named {other}")),
    }
}

/// Answers a stateless rule: `name` with JSON arguments, as `{"ok": value}` or
/// `{"error": "..."}`. The answer is owned by the caller until [`crate::goosic_string_free`].
///
/// # Safety
///
/// Both pointers must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn goosic_rules_call(
    name: *const c_char,
    input: *const c_char,
) -> *mut c_char {
    let (Some(name), Some(input)) = (unsafe { borrow(name) }, unsafe { borrow(input) }) else {
        return answer(Err("the arguments are not UTF-8 text".to_owned()));
    };
    answer(call_rule(name, input))
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};

    use super::*;
    use crate::goosic_string_free;

    fn take(raw: *mut c_char) -> Value {
        assert!(!raw.is_null());
        let text = unsafe { CStr::from_ptr(raw) }.to_str().unwrap().to_owned();
        unsafe { goosic_string_free(raw) };
        serde_json::from_str(&text).unwrap()
    }

    fn send(queue: *mut GoosicQueue, command: &str) -> Value {
        let command = CString::new(command).unwrap();
        take(unsafe { goosic_queue_handle(queue, command.as_ptr()) })
    }

    #[test]
    fn a_queue_round_trips_through_json() {
        let queue = goosic_queue_new();
        let answer = send(
            queue,
            r#"{"type":"launch","tracks":[{"videoId":"a","title":"A"},{"videoId":"b","title":"B"}],"start":0,"kind":"station"}"#,
        );
        let outcome = &answer["ok"];
        assert_eq!(outcome["snapshot"]["entries"].as_array().unwrap().len(), 1);
        assert_eq!(outcome["snapshot"]["sourceTitle"], "A radio");
        let kinds: Vec<&str> = outcome["effects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|effect| effect["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["play", "fetchRadio"]);

        let bad = send(queue, r#"{"type":"teleport"}"#);
        assert!(bad["error"]
            .as_str()
            .unwrap()
            .contains("unreadable queue command"));
        unsafe { goosic_queue_free(queue) };
        unsafe { goosic_queue_free(std::ptr::null_mut()) };
    }

    #[test]
    fn rules_answer_by_name() {
        let call = |name: &str, input: &str| {
            let name = CString::new(name).unwrap();
            let input = CString::new(input).unwrap();
            take(unsafe { goosic_rules_call(name.as_ptr(), input.as_ptr()) })
        };
        assert_eq!(
            call("launchKind", r#"{"surface":"search"}"#)["ok"],
            "station"
        );
        assert_eq!(
            call("launchKind", r#"{"surface":"album"}"#)["ok"],
            "ordered"
        );
        assert_eq!(
            call("songCount", r#"{"count":100,"hasMore":true}"#)["ok"],
            "100+ songs"
        );
        assert_eq!(
            call("sleepTimer", r#"{"remainingSeconds":61}"#)["ok"],
            "Sleep timer: 2 min left"
        );
        assert_eq!(
            call(
                "upNext",
                r#"{"source":"Songs","remaining":0,"findingMore":true}"#
            )["ok"],
            "From Songs · Finding songs like this…"
        );
        assert_eq!(call("nextRepeat", r#"{"repeat":"one"}"#)["ok"], "off");
        assert_eq!(
            call(
                "failureText",
                r#"{"code":"catalogEmpty","message":"","subject":"Search"}"#
            )["ok"]["title"],
            "No results"
        );
        assert_eq!(
            call(
                "loginSummary",
                r#"{"metadata":"{\"displayName\":\" Ada \",\"email\":\"ada@example.com\"}"}"#
            )["ok"]["displayName"],
            "Ada"
        );
        let sha = "ab".repeat(32);
        let releases = "https://github.com/AnalogicGoose/GoosicReborn/releases";
        let feed = json!({"items": [{
            "build": 40802, "version": "0.4.8-beta.2", "title": "0.4.8 beta 2",
            "channel": "experimental", "page": format!("{releases}/tag/v0.4.8-beta.2"),
            "downloads": {"windows-x64": {
                "name": "setup.exe", "url": format!("{releases}/download/v0.4.8-beta.2/setup.exe"),
                "sha256": sha,
            }},
        }]})
        .to_string();
        let choose = |feed: &str, current: &str, reinstall: bool| {
            call(
                "chooseUpdate",
                &json!({"feed": feed, "current": current, "platform": "windows-x64",
                    "channel": "experimental", "reinstall": reinstall})
                .to_string(),
            )
        };
        let newer = choose(&feed, "0.4.7", false);
        assert_eq!(newer["ok"]["offer"]["version"], "0.4.8-beta.2");
        assert_eq!(newer["ok"]["offer"]["sha256"], sha);
        let current = choose(&feed, "0.4.8-beta.2", false);
        assert!(current["ok"].is_object() && current["ok"]["offer"].is_null());
        assert!(choose(&feed, "0.4.8-beta.2", true)["ok"]["offer"].is_object());
        assert!(choose("not a feed", "0.4.7", false)["error"].is_string());
        let list = json!([{
            "tag_name": "v0.4.9", "html_url": format!("{releases}/tag/v0.4.9"),
            "assets": [{"name": "Goosic-0.4.9-windows-x64-setup.exe",
                "browser_download_url": format!("{releases}/download/v0.4.9/Goosic-0.4.9-windows-x64-setup.exe"),
                "digest": format!("sha256:{sha}")}],
        }])
        .to_string();
        let built = call("buildUpdateFeed", &json!({ "releases": list }).to_string());
        let built = built["ok"].as_str().expect("a feed is written from a list");
        assert_eq!(
            choose(built, "0.4.7", false)["ok"]["offer"]["version"],
            "0.4.9"
        );
        assert_eq!(
            call("releasesPage", r#"{"channel":"stable"}"#)["ok"],
            format!("{releases}/latest")
        );
        assert_eq!(
            call("updateChannels", r#"{"channel":"experimental"}"#)["ok"][0],
            "experimental"
        );
        assert!(call("nope", "{}")["error"].as_str().is_some());
    }
    #[test]
    fn a_saved_queue_round_trips_through_the_rules_and_only_into_its_account() {
        let row = |id: &str| json!({"id": id, "title": id, "videoId": format!("{id:_>11}")});
        let arguments = json!({
            "accountId": "acct",
            "index": 1,
            "sourceTitle": "Album",
            "tracks": [row("a"), {"id": "bad", "title": "x", "videoId": "short"}, row("b")],
        });
        let text = call_rule("savedQueueText", &arguments.to_string()).unwrap();
        let text = text.as_str().expect("a queue with rows is kept").to_owned();

        let restore = |account: Value| {
            call_rule(
                "savedQueueRestore",
                &json!({"text": text, "accountId": account}).to_string(),
            )
            .unwrap()
        };
        assert_eq!(
            restore(Value::Null),
            Value::Null,
            "the guest is not the account"
        );
        assert_eq!(restore(json!("other")), Value::Null);
        let restored = restore(json!("acct"));
        assert_eq!(
            restored["current"], 1,
            "the cursor stays on b after the bad row"
        );
        assert_eq!(restored["tracks"][1]["videoId"], "__________b");
        assert_eq!(restored["sourceTitle"], "Album");

        // The answer is what a restore command carries.
        let command: Command = serde_json::from_value(json!({
            "type": "restore",
            "tracks": restored["tracks"],
            "current": restored["current"],
            "sourceTitle": restored["sourceTitle"],
        }))
        .unwrap();
        let outcome = QueueEngine::with_seed(1).handle(command);
        assert!(outcome.effects.is_empty(), "restoring never plays");
        assert_eq!(outcome.snapshot.current, Some(1));

        let empty = json!({"accountId": null, "index": 0, "tracks": []});
        assert_eq!(
            call_rule("savedQueueText", &empty.to_string()).unwrap(),
            Value::Null
        );
        assert_eq!(
            call_rule("savedQueueRestore", r#"{"text":"not json"}"#).unwrap(),
            Value::Null
        );
    }
}

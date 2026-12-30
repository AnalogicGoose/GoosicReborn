//! The listening queue as it is kept between launches.
//!
//! A shell writes the queue a few seconds after it changes and again when it quits, and puts it
//! back at the next launch, so quitting does not cost the listener what they had lined up. Where
//! the file lives is the shell's business, because each platform keeps application data in its
//! own place. Everything else about the file is here, so that every shell reads and writes the
//! same thing: its format, what a row read back from disk must satisfy before it is trusted, how
//! much of a long queue is kept, and whose queue it is.
//!
//! The file holds catalog metadata only, never a cookie, a token or a media URL. Restoring it
//! never plays: it becomes [`Command::Restore`], which positions the engine on the saved song
//! without asking for it, so the first sound still waits for the listener and Rust's lease.
//!
//! A queue is restored only into the account it was built under, with the guest as an account
//! of its own, so one person's private rows never appear in another's queue. A file that is
//! damaged, from another version, or holds no row worth keeping costs the listener their old
//! queue, never a crash or a bad row.

use serde_json::{json, Value};

use crate::artwork;
use crate::bridge::is_valid_video_id;
use crate::catalog::Track;
use crate::queue_engine::{Command, QueueTrack, QUEUES_KEPT};

/// The most a saved queue keeps. A queue grown by radio can run long, and restoring hundreds of
/// rows at launch would cost more than it gives back.
pub const SAVED_QUEUE_LIMIT: usize = 500;

/// The most each queue the listener left keeps. There may be a dozen of them in the file.
pub const LEFT_QUEUE_LIMIT: usize = 200;

/// The format's version. A file with another version is ignored, never guessed at.
pub const FORMAT_VERSION: u64 = 1;

/// The queue as it is written between launches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedQueue {
    /// The account the queue was built under, or `None` for the guest.
    pub account_id: Option<String>,
    /// Every row, the ones already heard included, in play order.
    pub tracks: Vec<Track>,
    /// The row the listener was on.
    pub index: usize,
    /// Where the queue came from, for "From Liked Music · 99 songs".
    pub source_title: Option<String>,
    /// The launch key of the list the queue came from, so its page knows it is the one playing.
    pub source_key: Option<String>,
    /// A deliberate Clear Up Next suppresses recommendation refills across restarts.
    pub cleared_on_purpose: bool,
    /// The queues others replaced, the last one first.
    pub left: Vec<LeftQueue>,
}

/// A queue that another replaced, for the listener to return to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftQueue {
    pub tracks: Vec<Track>,
    pub index: usize,
    pub source_title: Option<String>,
    pub source_key: Option<String>,
    pub shuffle: bool,
    pub cleared_on_purpose: bool,
    /// How far into its song it was left, in milliseconds.
    pub position: Option<u64>,
}

impl LeftQueue {
    /// Keeps at most [`LEFT_QUEUE_LIMIT`] rows, around the song it was left on.
    fn kept(mut self) -> Option<LeftQueue> {
        (self.tracks, self.index) = window(self.tracks, self.index, LEFT_QUEUE_LIMIT)?;
        Some(self)
    }

    fn to_json(&self) -> Value {
        json!({
            "index": self.index,
            "sourceTitle": self.source_title,
            "sourceKey": self.source_key,
            "shuffle": self.shuffle,
            "clearedOnPurpose": self.cleared_on_purpose,
            "position": self.position,
            "tracks": self.tracks.iter().map(track_to_json).collect::<Vec<_>>(),
        })
    }

    fn from_json(value: &Value) -> Option<LeftQueue> {
        let (tracks, index) = rows(value)?;
        let is = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
        LeftQueue {
            tracks,
            index,
            source_title: optional_text(value, "sourceTitle")?,
            source_key: optional_text(value, "sourceKey")?,
            shuffle: is("shuffle"),
            cleared_on_purpose: is("clearedOnPurpose"),
            position: value.get("position").and_then(Value::as_u64),
        }
        .kept()
    }

    /// Its songs as the engine needs them.
    pub fn queue_tracks(&self) -> Vec<QueueTrack> {
        queue_tracks(&self.tracks)
    }
}

impl SavedQueue {
    /// What to keep of a queue whose rows are `tracks` with the listener on `index`, or `None`
    /// when there is nothing to keep. A queue longer than [`SAVED_QUEUE_LIMIT`] keeps a window
    /// around the listener, mostly what is still to come.
    pub fn around(
        account_id: Option<&str>,
        tracks: &[Track],
        index: usize,
        source_title: Option<&str>,
        source_key: Option<&str>,
    ) -> Option<SavedQueue> {
        let (tracks, index) = window(tracks.to_vec(), index, SAVED_QUEUE_LIMIT)?;
        Some(SavedQueue {
            account_id: account_id.map(str::to_owned),
            tracks,
            index,
            source_title: source_title.map(str::to_owned),
            source_key: source_key.map(str::to_owned),
            cleared_on_purpose: false,
            left: Vec::new(),
        })
    }

    /// The same with the queues the listener left, as many as are kept.
    pub fn with_left(mut self, left: impl IntoIterator<Item = LeftQueue>) -> SavedQueue {
        let left = left.into_iter().filter_map(LeftQueue::kept);
        self.left = left.take(QUEUES_KEPT).collect();
        self
    }

    pub fn to_json(&self) -> String {
        let tracks: Vec<Value> = self.tracks.iter().map(track_to_json).collect();
        let mut value = json!({
            "version": FORMAT_VERSION,
            "accountId": self.account_id,
            "index": self.index,
            "sourceTitle": self.source_title,
            "sourceKey": self.source_key,
            "tracks": tracks,
        });
        // Optional version-1 extension: older readers ignore this field, and
        // ordinary queues keep the exact original format.
        if self.cleared_on_purpose {
            value["clearedOnPurpose"] = json!(true);
        }
        // Another, for the same reason.
        if !self.left.is_empty() {
            value["left"] = self.left.iter().map(LeftQueue::to_json).collect();
        }
        value.to_string()
    }

    /// Reads a saved queue. A row that fails the rules is dropped on its own and the listener's
    /// place stays on their song; anything wrong with the file as a whole, or a file left with no
    /// row, is `None`.
    pub fn from_json(text: &str) -> Option<SavedQueue> {
        let value: Value = serde_json::from_str(text).ok()?;
        if value.get("version")?.as_u64()? != FORMAT_VERSION {
            return None;
        }
        let account_id = optional_text(&value, "accountId")?;
        let source_title = optional_text(&value, "sourceTitle")?;
        let source_key = optional_text(&value, "sourceKey")?;
        let (tracks, index) = rows(&value)?;
        let (tracks, index) = window(tracks, index, SAVED_QUEUE_LIMIT)?;
        // One of these that is damaged costs only itself.
        let left = value.get("left").and_then(Value::as_array);
        let left = left.into_iter().flatten().filter_map(LeftQueue::from_json);
        Some(SavedQueue {
            account_id,
            tracks,
            index,
            source_title,
            source_key,
            cleared_on_purpose: value
                .get("clearedOnPurpose")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            left: left.take(QUEUES_KEPT).collect(),
        })
    }

    /// The engine command that puts this queue back, or `None` when it was saved under another
    /// account than `account_id`.
    pub fn restore_command(&self, account_id: Option<&str>) -> Option<Command> {
        if self.account_id.as_deref() != account_id {
            return None;
        }
        Some(Command::Restore {
            tracks: queue_tracks(&self.tracks),
            current: self.index,
            source_title: self.source_title.clone(),
            source_key: self.source_key.clone(),
            cleared_on_purpose: self.cleared_on_purpose,
        })
    }
}

fn queue_tracks(tracks: &[Track]) -> Vec<QueueTrack> {
    let track = |track: &Track| QueueTrack::new(track.video_id.clone(), track.title.clone());
    tracks.iter().map(track).collect()
}

/// The rows of a saved queue that pass the rules, and the listener's place among them.
fn rows(value: &Value) -> Option<(Vec<Track>, usize)> {
    let saved_index = value
        .get("index")
        .and_then(Value::as_u64)
        .map_or(0, |index| usize::try_from(index).unwrap_or(usize::MAX));
    let mut index = None;
    let mut tracks = Vec::new();
    for (row, track) in value.get("tracks")?.as_array()?.iter().enumerate() {
        let Some(track) = track_from_json(track) else {
            continue;
        };
        if index.is_none() && row >= saved_index {
            index = Some(tracks.len());
        }
        tracks.push(track);
    }
    let index = index.unwrap_or(tracks.len().saturating_sub(1));
    Some((tracks, index))
}

/// At most `limit` rows around `index`: a quarter of the limit before it and the
/// rest after, shifted when either end runs out. `None` for no rows.
fn window(mut tracks: Vec<Track>, index: usize, limit: usize) -> Option<(Vec<Track>, usize)> {
    if tracks.is_empty() {
        return None;
    }
    let index = index.min(tracks.len() - 1);
    let end = (index.saturating_sub(limit / 4) + limit).min(tracks.len());
    let start = end.saturating_sub(limit);
    tracks.truncate(end);
    tracks.drain(..start);
    Some((tracks, index - start))
}

/// A text field that may be missing or null, but is never another type: a number where a name
/// belongs means the file is not one this version wrote.
fn optional_text(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    }
}

pub(crate) fn track_to_json(track: &Track) -> Value {
    json!({
        "id": track.id,
        "title": track.title,
        "subtitle": track.subtitle,
        "artist": track.artist,
        "artistId": track.artist_id,
        "album": track.album,
        "albumId": track.album_id,
        "duration": track.duration,
        "videoId": track.video_id,
        "explicit": track.explicit,
        "thumbnail": track.thumbnail,
    })
}

/// A saved row is data from disk, so it is held to the rules a catalog row meets: a real video id,
/// and artwork only from the hosts a shell fetches from.
pub(crate) fn track_from_json(value: &Value) -> Option<Track> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let video_id = text("videoId").filter(|id| is_valid_video_id(id))?;
    Some(Track {
        id: text("id").filter(|id| !id.is_empty())?,
        title: text("title")?,
        subtitle: text("subtitle").unwrap_or_default(),
        artist: text("artist").unwrap_or_default(),
        artist_id: text("artistId"),
        album: text("album").unwrap_or_default(),
        album_id: text("albumId"),
        duration: text("duration").unwrap_or_default(),
        video_id,
        is_video: false,
        explicit: value
            .get("explicit")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        unavailable: false,
        thumbnail: text("thumbnail").filter(|url| artwork::is_allowed(url)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue_engine::{Effect, QueueEngine};

    /// An eleven-character video id, as the official player and a saved queue require.
    fn vid(id: &str) -> String {
        format!("{id:_>11}")
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: format!("Song {id}"),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: vid(id),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn tracks(ids: &[&str]) -> Vec<Track> {
        ids.iter().map(|id| track(id)).collect()
    }

    #[test]
    fn a_saved_queue_round_trips_through_its_text() {
        let mut rich = track("b");
        rich.artist = "Artist".into();
        rich.artist_id = Some("UC1".into());
        rich.album_id = Some("MPRE1".into());
        rich.explicit = true;
        rich.thumbnail = Some("https://lh3.googleusercontent.com/cover".into());
        let saved = SavedQueue::around(
            Some("acct"),
            &[track("a"), rich, track("c")],
            1,
            Some("Album"),
            Some("album:1"),
        )
        .unwrap();
        assert_eq!(SavedQueue::from_json(&saved.to_json()), Some(saved.clone()));

        let guest = SavedQueue::around(None, &tracks(&["a"]), 0, None, None).unwrap();
        assert_eq!(SavedQueue::from_json(&guest.to_json()), Some(guest));
        assert_eq!(SavedQueue::around(None, &[], 0, None, None), None);
    }

    #[test]
    fn the_queues_left_are_kept_with_the_one_that_plays() {
        let left = |id: &str, rows: usize| LeftQueue {
            tracks: vec![track(id); rows],
            index: rows - 1,
            source_title: Some(format!("{id} radio")),
            source_key: None,
            shuffle: true,
            cleared_on_purpose: false,
            position: Some(47_250),
        };
        let playing = SavedQueue::around(Some("a"), &tracks(&["a"]), 0, None, None).unwrap();
        let alone = playing.to_json();
        assert!(!alone.contains("left"), "the format is as it was");
        let saved = playing.with_left([left("b", 3), left("c", 900)]);
        assert_eq!(saved.left[0], left("b", 3));
        assert_eq!(saved.left[1].tracks.len(), LEFT_QUEUE_LIMIT);
        assert_eq!(saved.left[1].index, LEFT_QUEUE_LIMIT - 1);
        assert_eq!(SavedQueue::from_json(&saved.to_json()), Some(saved.clone()));
        // A damaged one costs neither the others nor the queue.
        let mut damaged: Value = serde_json::from_str(&saved.to_json()).unwrap();
        damaged["left"][0]["tracks"] = json!([{"videoId": "no"}]);
        let read = SavedQueue::from_json(&damaged.to_string()).unwrap();
        assert_eq!((read.left.len(), &read.left[0]), (1, &saved.left[1]));
        damaged["left"] = json!("nothing");
        assert!(SavedQueue::from_json(&damaged.to_string())
            .unwrap()
            .left
            .is_empty());
        let many = saved.with_left((0..40).map(|_| left("d", 1)));
        assert_eq!(many.left.len(), QUEUES_KEPT);
    }

    #[test]
    fn a_damaged_or_foreign_saved_queue_is_ignored_row_by_row_or_whole() {
        assert_eq!(SavedQueue::from_json("not json"), None);
        assert_eq!(
            SavedQueue::from_json(
                r#"{"version":2,"tracks":[{"id":"a","title":"A","videoId":"aaaaaaaaaaa"}]}"#
            ),
            None,
            "another version"
        );
        assert_eq!(SavedQueue::from_json(r#"{"version":1,"tracks":[]}"#), None);
        assert_eq!(
            SavedQueue::from_json(
                r#"{"version":1,"accountId":7,"tracks":[{"id":"a","title":"A","videoId":"aaaaaaaaaaa"}]}"#
            ),
            None,
            "an account that is not a name"
        );
        let text = r#"{"version":1,"index":9,"tracks":[
            {"id":"a","title":"A","videoId":"aaaaaaaaaaa","thumbnail":"http://evil.example/x.png"},
            {"id":"b","title":"B","videoId":"not a video id"},
            {"title":"no id","videoId":"ccccccccccc"}
        ]}"#;
        let saved = SavedQueue::from_json(text).unwrap();
        assert_eq!(saved.tracks.len(), 1);
        assert_eq!(
            saved.tracks[0].thumbnail, None,
            "artwork from elsewhere is dropped"
        );
        assert_eq!(saved.index, 0, "an index past the end is clamped");
    }

    #[test]
    fn a_dropped_row_does_not_move_the_listener_off_their_song() {
        let text = r#"{"version":1,"index":2,"tracks":[
            {"id":"x","title":"X","videoId":"bad"},
            {"id":"a","title":"A","videoId":"aaaaaaaaaaa"},
            {"id":"b","title":"B","videoId":"bbbbbbbbbbb"},
            {"id":"c","title":"C","videoId":"ccccccccccc"}
        ]}"#;
        let saved = SavedQueue::from_json(text).unwrap();
        assert_eq!(saved.tracks[saved.index].id, "b");

        let text = r#"{"version":1,"index":1,"tracks":[
            {"id":"a","title":"A","videoId":"aaaaaaaaaaa"},
            {"id":"x","title":"X","videoId":"bad"},
            {"id":"c","title":"C","videoId":"ccccccccccc"}
        ]}"#;
        let saved = SavedQueue::from_json(text).unwrap();
        assert_eq!(
            saved.tracks[saved.index].id, "c",
            "the song that would have followed"
        );
    }

    #[test]
    fn a_long_queue_saves_a_window_around_the_cursor() {
        let queue: Vec<Track> = (0..SAVED_QUEUE_LIMIT * 2)
            .map(|n| track(&format!("{n:011}")))
            .collect();
        let saved = SavedQueue::around(None, &queue, SAVED_QUEUE_LIMIT, None, None).unwrap();
        assert_eq!(saved.tracks.len(), SAVED_QUEUE_LIMIT);
        assert_eq!(saved.tracks[saved.index], queue[SAVED_QUEUE_LIMIT]);
        assert_eq!(
            saved.index,
            SAVED_QUEUE_LIMIT / 4,
            "mostly what is still to come"
        );

        let near_end = SavedQueue::around(None, &queue, queue.len() - 1, None, None).unwrap();
        assert_eq!(near_end.tracks.len(), SAVED_QUEUE_LIMIT);
        assert_eq!(near_end.tracks.last(), queue.last());
        assert_eq!(near_end.index, SAVED_QUEUE_LIMIT - 1);

        let near_start = SavedQueue::around(None, &queue, 3, None, None).unwrap();
        assert_eq!(near_start.tracks[0], queue[0]);
        assert_eq!(near_start.index, 3);

        // A file written by hand, or by a build with a larger limit, is held to the same window.
        let read = SavedQueue::from_json(
            &SavedQueue {
                account_id: None,
                tracks: queue.clone(),
                index: SAVED_QUEUE_LIMIT,
                source_title: None,
                source_key: None,
                cleared_on_purpose: false,
                left: Vec::new(),
            }
            .to_json(),
        )
        .unwrap();
        assert_eq!(read, saved);
    }

    #[test]
    fn a_deliberately_cleared_queue_retains_its_intent_without_undo_or_radio() {
        let mut saved =
            SavedQueue::around(Some("fixture"), &tracks(&["a", "b"]), 1, None, None).unwrap();
        saved.cleared_on_purpose = true;
        let text = saved.to_json();
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["version"], FORMAT_VERSION);
        assert_eq!(json["clearedOnPurpose"], true);
        let restored = SavedQueue::from_json(&text).unwrap();
        assert_eq!(restored, saved);
        assert!(restored.restore_command(Some("other")).is_none());

        let mut engine = QueueEngine::with_seed(1);
        let outcome = engine.handle(restored.restore_command(Some("fixture")).unwrap());
        assert!(outcome.effects.is_empty(), "restoring stays silent");
        assert!(outcome.snapshot.undo_deadline.is_none());
        assert!(!outcome.snapshot.radio);
        assert!(outcome.snapshot.autoplay);
        assert_eq!(outcome.snapshot.current, Some(1));
        engine.handle(Command::Jump {
            entry: outcome.snapshot.entries[1],
        });
        let fetched = |outcome: crate::queue_engine::Outcome| {
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::FetchRadio { .. }))
        };
        assert!(
            !fetched(engine.handle(Command::Ended)),
            "clear survives restart"
        );
        assert!(
            !fetched(engine.handle(Command::Next)),
            "manual skip cannot refill clear"
        );
        let revision = engine.snapshot().revision;
        engine.handle(Command::SetAutoplay { enabled: false });
        assert!(engine.cleared_on_purpose());
        engine.handle(Command::SetAutoplay { enabled: true });
        assert_eq!(
            engine.snapshot().revision,
            revision,
            "preserve structural revision"
        );
        assert!(!engine.cleared_on_purpose());
        assert!(
            fetched(engine.handle(Command::Ended)),
            "explicit Autoplay-on resumes recommendations"
        );
    }

    #[test]
    fn older_and_malformed_optional_clear_fields_keep_the_queue_and_default_behavior() {
        let old =
            r#"{"version":1,"index":0,"tracks":[{"id":"a","title":"A","videoId":"aaaaaaaaaaa"}]}"#;
        for value in [
            None,
            Some(json!(false)),
            Some(Value::Null),
            Some(json!("true")),
        ] {
            let mut json: Value = serde_json::from_str(old).unwrap();
            if let Some(value) = value {
                json["clearedOnPurpose"] = value;
            }
            let saved = SavedQueue::from_json(&json.to_string()).unwrap();
            assert_eq!(saved.tracks.len(), 1);
            assert!(!saved.cleared_on_purpose);
            let written: Value = serde_json::from_str(&saved.to_json()).unwrap();
            assert!(written.get("clearedOnPurpose").is_none());
            let mut engine = QueueEngine::with_seed(1);
            let outcome = engine.handle(saved.restore_command(None).unwrap());
            assert!(outcome.effects.is_empty());
            engine.handle(Command::Jump {
                entry: outcome.snapshot.entries[0],
            });
            assert!(engine
                .handle(Command::Ended)
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::FetchRadio { .. })));
        }
    }

    #[test]
    fn a_saved_queue_is_restored_only_into_its_own_account_and_never_plays() {
        let saved = SavedQueue::around(
            Some("acct"),
            &tracks(&["a", "b", "c"]),
            1,
            Some("Album"),
            None,
        )
        .unwrap();
        assert_eq!(
            saved.restore_command(None),
            None,
            "the guest is not the account"
        );
        assert_eq!(saved.restore_command(Some("other")), None);
        let guest = SavedQueue {
            account_id: None,
            ..saved.clone()
        };
        assert_eq!(
            guest.restore_command(Some("acct")),
            None,
            "nor is an account the guest"
        );

        let mut engine = QueueEngine::with_seed(1);
        let outcome = engine.handle(saved.restore_command(Some("acct")).unwrap());
        assert!(
            !outcome
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::Play { .. })),
            "restoring is not playing"
        );
        assert_eq!(outcome.added.len(), 3);
        let current = outcome.snapshot.current.unwrap();
        let entry = outcome.snapshot.entries[current];
        assert_eq!(engine.track(entry).unwrap().video_id, vid("b"));
        assert_eq!(outcome.snapshot.up_next_text, "From Album · 1 song");
    }
}

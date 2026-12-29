//! What the listener kept to hear later: songs with everything needed to draw and play them, and
//! albums and playlists to open. It lives on this device, one list for each profile.
//!
//! Version 1 was a list of links with the listener's own label and note. It is read as if each
//! link had been saved with those words for its title and its artist, and written back as version 2.
use std::collections::HashSet;

use serde_json::{json, Value};
use url::Url;

use crate::artwork;
use crate::bridge::is_valid_video_id;
use crate::catalog::Track;
use crate::navigation::EntityReference;
use crate::saved_queue::{track_from_json, track_to_json};

pub const LIMIT: usize = 500;
pub const MAX_BYTES: u64 = 1024 * 1024;
const VERSION: u64 = 2;
/// The longest title or name kept, in bytes. The catalog sends nothing near it.
const MAX_WORDS: usize = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Song(Box<Track>),
    /// An album or a playlist.
    Collection {
        entity: EntityReference,
        title: String,
        subtitle: String,
        thumbnail: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListenLater {
    /// The newest first.
    items: Vec<Item>,
    /// The items' keys. Every row and card of a page asks whether it is here as it is drawn.
    keys: HashSet<String>,
}

fn bare(playlist: &str) -> &str {
    playlist.strip_prefix("VL").unwrap_or(playlist)
}

/// What tells one saved thing from another, whichever page it was saved from.
pub fn key_of(entity: &EntityReference) -> Option<String> {
    match entity {
        EntityReference::Album(id) => Some(format!("album:{id}")),
        EntityReference::Playlist(id) => Some(format!("playlist:{}", bare(id))),
        EntityReference::Artist(_) | EntityReference::Category(_) => None,
    }
}

pub fn key_of_song(video_id: &str) -> String {
    format!("song:{video_id}")
}

fn id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 160
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Rebuild the URL from only the public music reference. Tracking, account, session and
/// continuation parameters are never kept. A URL from another host is never opened.
fn link(input: &str) -> Option<String> {
    let url = Url::parse(input.trim()).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("music.youtube.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    const SITE: &str = "https://music.youtube.com";
    let singleton = |key: &str| {
        let mut values = url.query_pairs().filter(|(k, _)| k == key);
        let value = values.next()?.1.into_owned();
        values.next().is_none().then_some(value)
    };
    match url.path() {
        "/watch" => {
            let video = singleton("v")?;
            (video.len() == 11 && id(&video)).then(|| format!("{SITE}/watch?v={video}"))
        }
        "/playlist" => {
            let list = singleton("list")?;
            (id(&list) && (list.starts_with("PL") || list.starts_with("OLAK5uy_")))
                .then(|| format!("{SITE}/playlist?list={list}"))
        }
        path => {
            let album = path.strip_prefix("/browse/")?;
            (album.starts_with("MPREb") && id(album)).then(|| format!("{SITE}/browse/{album}"))
        }
    }
}

impl Item {
    pub fn key(&self) -> String {
        match self {
            Item::Song(track) => key_of_song(&track.video_id),
            Item::Collection { entity, .. } => key_of(entity).unwrap_or_default(),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Item::Song(track) => &track.title,
            Item::Collection { title, .. } => title,
        }
    }

    /// A version 1 row: a link and the listener's words for it.
    pub fn from_link(raw: &str, label: &str, note: &str) -> Option<Item> {
        let link = link(raw)?;
        let (title, subtitle) = (label.trim().to_owned(), note.trim().to_owned());
        let item = if let Some(video) = link.split("watch?v=").nth(1) {
            Item::Song(Box::new(Track {
                id: video.into(),
                title,
                artist: subtitle.clone(),
                subtitle,
                artist_id: None,
                album: String::new(),
                album_id: None,
                duration: String::new(),
                video_id: video.into(),
                explicit: false,
                unavailable: false,
                is_video: false,
                thumbnail: None,
            }))
        } else {
            let entity = match link.split("playlist?list=").nth(1) {
                Some(list) => EntityReference::Playlist(list.into()),
                None => EntityReference::Album(link.rsplit('/').next()?.into()),
            };
            Item::Collection {
                entity,
                title,
                subtitle,
                thumbnail: None,
            }
        };
        item.sound().then_some(item)
    }

    /// Whether it may be kept, and trusted when it is read back.
    fn sound(&self) -> bool {
        let words = |text: &str| text.len() <= MAX_WORDS && !text.chars().any(char::is_control);
        match self {
            Item::Song(track) => {
                is_valid_video_id(&track.video_id)
                    && !track.title.is_empty()
                    && [&track.title, &track.subtitle, &track.artist, &track.album]
                        .into_iter()
                        .all(|text| words(text))
            }
            Item::Collection {
                entity,
                title,
                subtitle,
                ..
            } => {
                let known = match entity {
                    EntityReference::Album(album) => id(album),
                    // Liked Music is the account's own page, not something to hear once.
                    EntityReference::Playlist(list) => id(bare(list)) && bare(list) != "LM",
                    _ => false,
                };
                known && !title.is_empty() && words(title) && words(subtitle)
            }
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Item::Song(track) => {
                let mut song = track_to_json(track);
                song["isVideo"] = json!(track.is_video);
                song["unavailable"] = json!(track.unavailable);
                json!({ "song": song })
            }
            Item::Collection {
                entity,
                title,
                subtitle,
                thumbnail,
            } => {
                let (kind, id) = match entity {
                    EntityReference::Playlist(id) => ("playlist", bare(id)),
                    EntityReference::Album(id)
                    | EntityReference::Artist(id)
                    | EntityReference::Category(id) => ("album", id.as_str()),
                };
                json!({
                    kind: id,
                    "title": title,
                    "subtitle": subtitle,
                    "thumbnail": thumbnail,
                })
            }
        }
    }

    fn from_json(value: &Value) -> Option<Item> {
        let item = if let Some(song) = value.get("song") {
            let mut track = track_from_json(song)?;
            let is = |key: &str| song.get(key).and_then(Value::as_bool) == Some(true);
            track.is_video = is("isVideo");
            track.unavailable = is("unavailable");
            Item::Song(Box::new(track))
        } else {
            let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
            Item::Collection {
                entity: match text("album") {
                    Some(id) => EntityReference::Album(id),
                    None => EntityReference::Playlist(text("playlist")?),
                },
                title: text("title")?,
                subtitle: text("subtitle").unwrap_or_default(),
                thumbnail: text("thumbnail").filter(|url| artwork::is_allowed(url)),
            }
        };
        item.sound().then_some(item)
    }
}

impl ListenLater {
    /// Reads a kept list. A row this build can't trust is left out on its own; a file that is not
    /// a list at all, or is from a later version, is `None`, so that it is never written over.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let value: Value = serde_json::from_slice(bytes).ok()?;
        let version = value.get("version")?.as_u64()?;
        let rows = value.get("items")?.as_array()?;
        let read = |row: &Value| match version {
            1 => {
                let text = |key: &str| row.get(key).and_then(Value::as_str);
                Item::from_link(text("link")?, text("label")?, text("note").unwrap_or(""))
            }
            _ => Item::from_json(row),
        };
        if !(1..=VERSION).contains(&version) {
            return None;
        }
        let mut keys = HashSet::new();
        let items = rows
            .iter()
            .filter_map(read)
            .take(LIMIT)
            .filter(|item| keys.insert(item.key()))
            .collect();
        Some(Self { items, keys })
    }

    pub fn encode(&self) -> Vec<u8> {
        let items: Vec<Value> = self.items.iter().map(Item::to_json).collect();
        json!({ "version": VERSION, "items": items })
            .to_string()
            .into_bytes()
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn has(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    /// Puts it first. One already here moves up, with what is known of it now.
    pub fn save(&mut self, item: Item) -> Result<(), &'static str> {
        if !item.sound() {
            return Err("This can’t be saved to Listen Later.");
        }
        let key = item.key();
        if !self.has(&key) && self.items.len() >= LIMIT {
            return Err("Listen Later is full. Remove something first.");
        }
        self.items.retain(|old| old.key() != key);
        self.items.insert(0, item);
        self.keys.insert(key);
        Ok(())
    }

    /// Takes it out, and answers where it was, so that Undo can put it back there.
    pub fn remove(&mut self, key: &str) -> Option<(usize, Item)> {
        let index = self.items.iter().position(|item| item.key() == key)?;
        self.keys.remove(key);
        Some((index, self.items.remove(index)))
    }

    pub fn put_back(&mut self, index: usize, item: Item) {
        if self.items.len() < LIMIT && !self.has(&item.key()) {
            self.keys.insert(item.key());
            self.items.insert(index.min(self.items.len()), item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SONG: &str = "https://music.youtube.com/watch?v=0123abcd_-X";

    #[test]
    fn strips_unneeded_parameters_and_rejects_untrusted_destinations() {
        assert_eq!(
            link(&format!("{SONG}&si=private&list=PLextra#ignored")).as_deref(),
            Some(SONG)
        );
        for good in [
            "https://music.youtube.com/browse/MPREbFake",
            "https://music.youtube.com/playlist?list=PLfake",
        ] {
            assert_eq!(link(good).as_deref(), Some(good));
        }
        for bad in [
            "https://music.youtube.com.evil.test/watch?v=0123abcd_-X",
            "http://music.youtube.com/watch?v=0123abcd_-X",
            "https://user@music.youtube.com/watch?v=0123abcd_-X",
            "https://music.youtube.com/watch?v=0123abcd_-X&v=other",
            "https://music.youtube.com/playlist?list=LM",
            "https://music.youtube.com/browse/../watch?v=missing",
            "https://music.youtube.com/watch?v=0123abcd%2F-X",
        ] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    fn album(id: &str) -> Item {
        Item::Collection {
            entity: EntityReference::Album(id.into()),
            title: "An album".into(),
            subtitle: "Someone".into(),
            thumbnail: Some("https://lh3.googleusercontent.com/cover".into()),
        }
    }

    #[test]
    fn a_list_round_trips_newest_first_and_undo_restores_the_place() {
        let mut later = ListenLater::default();
        let song = Item::from_link(SONG, "A song", "Someone").unwrap();
        later.save(song.clone()).unwrap();
        later.save(album("MPREb1")).unwrap();
        later.save(album("MPREb2")).unwrap();
        assert_eq!(ListenLater::decode(&later.encode()), Some(later.clone()));
        assert_eq!(later.items()[2], song);
        let before = later.clone();
        let (index, item) = later.remove("album:MPREb1").unwrap();
        assert!(!later.has("album:MPREb1") && later.has(&key_of_song("0123abcd_-X")));
        later.put_back(index, item);
        assert_eq!(later, before);
        later.save(song.clone()).unwrap();
        assert_eq!((later.items().len(), &later.items()[0]), (3, &song));
    }

    #[test]
    fn a_song_that_cannot_play_is_still_known_as_one_when_read_again() {
        let Some(Item::Song(mut song)) = Item::from_link(SONG, "A song", "Someone") else {
            unreachable!()
        };
        song.unavailable = true;
        let mut later = ListenLater::default();
        later.save(Item::Song(song)).unwrap();
        assert_eq!(ListenLater::decode(&later.encode()), Some(later));
    }

    #[test]
    fn version_1_links_keep_the_words_they_had() {
        let old = format!(
            r#"{{"version":1,"items":[{{"link":"{SONG}","label":"My pick","note":"for later"}},
            {{"link":"https://music.youtube.com/playlist?list=PLfake","label":"A list","note":""}}]}}"#
        );
        let later = ListenLater::decode(old.as_bytes()).unwrap();
        assert!(matches!(&later.items()[0], Item::Song(track)
            if track.title == "My pick" && track.artist == "for later"));
        assert!(later.has("playlist:PLfake"));
    }

    #[test]
    fn a_bad_row_is_left_out_and_an_unknown_file_is_refused() {
        let text = br#"{"version":2,"items":[{"album":"../x","title":"Bad"},{"song":{}},
            {"playlist":"LM","title":"Liked"},
            {"album":"MPREb1","title":"Good","thumbnail":"http://evil.example/x.png"}]}"#;
        let later = ListenLater::decode(text).unwrap();
        assert!(matches!(
            later.items(),
            [Item::Collection {
                thumbnail: None,
                ..
            }]
        ));
        assert_eq!(ListenLater::decode(br#"{"version":3,"items":[]}"#), None);
        assert_eq!(ListenLater::decode(b"not json"), None);
    }
}

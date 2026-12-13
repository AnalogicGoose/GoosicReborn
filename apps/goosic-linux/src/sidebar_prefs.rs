//! The listener's own sidebar: destinations they hid, and things they pinned to the top.
//!
//! The rule is the Windows app's `SidebarCustomization`, decided here without GTK. Search, Home and
//! Settings are never offered for hiding, so the way back to the setting that brings an item back
//! can never be hidden. A pin carries only what drawing and opening it need, ids and a title, never
//! anything an account keeps private. Both lists are kept in `$XDG_CONFIG_HOME/goosic/sidebar.json`,
//! a shell preference like Discord status, and a stored list is cleaned on reading, so a stale or
//! hand-edited file can neither hide Home nor pin something that cannot be opened.

use std::path::PathBuf;

use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::EntityReference;
use serde_json::{json, Value};

/// Something pinned to the top of the sidebar: a playlist, album, artist or song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// `album`, `artist`, `playlist`, `song` or `video`.
    pub kind: String,
    /// The entity's id; for a song, its video id.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
}

impl Pin {
    pub fn new(kind: &str, id: &str, title: &str) -> Pin {
        Pin {
            kind: kind.to_owned(),
            id: id.to_owned(),
            title: title.to_owned(),
            subtitle: String::new(),
            thumbnail: None,
        }
    }

    /// The pin a song's menu makes.
    pub fn song(track: &Track) -> Pin {
        Pin {
            kind: "song".to_owned(),
            id: track.video_id.clone(),
            title: track.title.clone(),
            subtitle: track.artist.clone(),
            thumbnail: track.thumbnail.clone(),
        }
    }

    pub fn is_song(&self) -> bool {
        matches!(self.kind.as_str(), "song" | "video")
    }

    /// The page a pin opens, or `None` for a song, which plays instead.
    pub fn entity(&self) -> Option<EntityReference> {
        let id = self.id.clone();
        match self.kind.as_str() {
            "album" => Some(EntityReference::Album(id)),
            "artist" => Some(EntityReference::Artist(id)),
            "playlist" => Some(EntityReference::Playlist(id)),
            _ => None,
        }
    }

    /// The word Pin and Unpin are followed by, as Apple Music words them.
    pub fn noun(&self) -> &'static str {
        match self.kind.as_str() {
            "album" => "Album",
            "artist" => "Artist",
            "playlist" => "Playlist",
            _ => "Song",
        }
    }

    /// A song played from its pin is a one-song list.
    pub fn track(&self) -> Track {
        Track {
            id: self.id.clone(),
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            artist: self.subtitle.clone(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: self.id.clone(),
            explicit: false,
            thumbnail: self.thumbnail.clone(),
        }
    }

    fn same_item(&self, kind: &str, id: &str) -> bool {
        // A song and its music video share a video id, and pinning one should not pin it twice.
        self.id == id && (self.kind == kind || (self.is_song() && matches!(kind, "song" | "video")))
    }
}

/// Every destination that can be hidden, in sidebar order, with its title and heading.
pub const HIDEABLE: [(&str, &str, &str); 8] = [
    ("explore", "Explore", "Discover"),
    ("charts", "Charts", "Discover"),
    ("moodsAndGenres", "Moods & genres", "Discover"),
    ("newReleases", "New releases", "Discover"),
    ("liked", "Liked Music", "Library"),
    (
        "library:FEmusic_library_corpus_track_artists",
        "Artists",
        "Library",
    ),
    ("library:FEmusic_liked_albums", "Albums", "Library"),
    (
        "library:FEmusic_liked_playlists",
        "All Playlists",
        "Playlists",
    ),
];

/// The most pins kept; past it the sidebar would be all pins and no navigation.
pub const MAXIMUM_PINS: usize = 30;

/// What the listener chose to show in the sidebar, and what they pinned there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarPrefs {
    pub hidden: Vec<String>,
    pub pins: Vec<Pin>,
}

pub fn is_hideable(tag: &str) -> bool {
    HIDEABLE.iter().any(|(candidate, _, _)| *candidate == tag)
}

impl SidebarPrefs {
    /// Whether a destination appears; anything not offered for hiding always does.
    pub fn is_shown(&self, tag: &str) -> bool {
        !is_hideable(tag) || !self.hidden.iter().any(|hidden| hidden == tag)
    }

    /// Whether a section heading still has anything under it.
    pub fn section_has_items(&self, section: &str) -> bool {
        HIDEABLE
            .iter()
            .filter(|(_, _, heading)| *heading == section)
            .any(|(tag, _, _)| self.is_shown(tag))
    }

    pub fn set_shown(&mut self, tag: &str, shown: bool) {
        if !is_hideable(tag) {
            return;
        }
        self.hidden.retain(|hidden| hidden != tag);
        if !shown {
            self.hidden.push(tag.to_owned());
        }
    }

    pub fn is_pinned(&self, kind: &str, id: &str) -> bool {
        self.pins.iter().any(|pin| pin.same_item(kind, id))
    }

    /// Adds a pin at the end. Returns false, leaving the list alone, when it cannot be added: it has
    /// no id, it is already there, or the list is full.
    pub fn pin(&mut self, pin: Pin) -> bool {
        if pin.id.is_empty()
            || self.is_pinned(&pin.kind, &pin.id)
            || self.pins.len() >= MAXIMUM_PINS
        {
            return false;
        }
        self.pins.push(pin);
        true
    }

    pub fn unpin(&mut self, kind: &str, id: &str) {
        self.pins.retain(|pin| !pin.same_item(kind, id));
    }

    /// Moves a pin by `offset` places, stopping at either end.
    pub fn move_pin(&mut self, index: usize, offset: isize) {
        if index >= self.pins.len() {
            return;
        }
        let last = self.pins.len() - 1;
        let target = index.saturating_add_signed(offset).min(last);
        let pin = self.pins.remove(index);
        self.pins.insert(target, pin);
    }

    /// Reads a stored file's contents, keeping only what this version can show and open.
    pub fn parse(text: &str) -> SidebarPrefs {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return SidebarPrefs::default();
        };
        let mut prefs = SidebarPrefs::default();
        for tag in value["hidden"].as_array().into_iter().flatten() {
            if let Some(tag) = tag.as_str() {
                if is_hideable(tag) && !prefs.hidden.iter().any(|hidden| hidden == tag) {
                    prefs.hidden.push(tag.to_owned());
                }
            }
        }
        for pin in value["pins"].as_array().into_iter().flatten() {
            let text = |key: &str| pin[key].as_str().unwrap_or_default().to_owned();
            let kind = text("kind");
            if !matches!(
                kind.as_str(),
                "album" | "artist" | "playlist" | "song" | "video"
            ) {
                continue;
            }
            prefs.pin(Pin {
                kind,
                id: text("id"),
                title: text("title"),
                subtitle: text("subtitle"),
                thumbnail: pin["thumbnail"].as_str().map(str::to_owned),
            });
        }
        prefs
    }

    pub fn to_json(&self) -> String {
        let pins: Vec<Value> = self
            .pins
            .iter()
            .map(|pin| {
                json!({
                    "kind": pin.kind,
                    "id": pin.id,
                    "title": pin.title,
                    "subtitle": pin.subtitle,
                    "thumbnail": pin.thumbnail,
                })
            })
            .collect();
        serde_json::to_string_pretty(&json!({ "hidden": self.hidden, "pins": pins }))
            .unwrap_or_default()
    }

    pub fn load() -> SidebarPrefs {
        std::fs::read_to_string(path()).map_or_else(
            |_| SidebarPrefs::default(),
            |text| SidebarPrefs::parse(&text),
        )
    }

    pub fn save(&self) {
        let path = path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.to_json());
    }
}

fn path() -> PathBuf {
    gtk::glib::user_config_dir()
        .join("goosic")
        .join("sidebar.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_back_can_never_be_hidden() {
        for tag in ["search", "home", "settings"] {
            let mut prefs = SidebarPrefs::default();
            prefs.set_shown(tag, false);
            assert!(prefs.hidden.is_empty());
            assert!(prefs.is_shown(tag));
        }
        let stored = SidebarPrefs::parse(r#"{"hidden":["home","charts","charts","nonsense"]}"#);
        assert_eq!(stored.hidden, ["charts"]);
    }

    #[test]
    fn a_hidden_destination_is_gone_and_comes_back() {
        let mut prefs = SidebarPrefs::default();
        prefs.set_shown("charts", false);
        assert!(!prefs.is_shown("charts"));
        assert!(prefs.is_shown("explore"));
        prefs.set_shown("charts", true);
        assert!(prefs.is_shown("charts"));
    }

    #[test]
    fn a_heading_disappears_with_the_last_item_under_it() {
        let mut prefs = SidebarPrefs::default();
        for tag in ["explore", "charts", "moodsAndGenres"] {
            prefs.set_shown(tag, false);
        }
        assert!(prefs.section_has_items("Discover"));
        prefs.set_shown("newReleases", false);
        assert!(!prefs.section_has_items("Discover"));
        assert!(prefs.section_has_items("Library"));
    }

    #[test]
    fn pins_are_kept_once_in_the_order_they_were_pinned() {
        let mut prefs = SidebarPrefs::default();
        assert!(prefs.pin(Pin::new("playlist", "PL1", "One")));
        assert!(prefs.pin(Pin::new("album", "MP2", "Two")));
        assert!(!prefs.pin(Pin::new("playlist", "PL1", "One again")));
        let ids: Vec<_> = prefs.pins.iter().map(|pin| pin.id.as_str()).collect();
        assert_eq!(ids, ["PL1", "MP2"]);
        prefs.unpin("album", "MP2");
        assert!(!prefs.is_pinned("album", "MP2"));
    }

    #[test]
    fn a_song_and_its_video_are_one_pin() {
        let mut prefs = SidebarPrefs::default();
        prefs.pin(Pin::new("song", "abc", "Song"));
        assert!(prefs.is_pinned("video", "abc"));
        assert!(!prefs.pin(Pin::new("video", "abc", "Video")));
    }

    #[test]
    fn pins_stop_at_the_limit() {
        let mut prefs = SidebarPrefs::default();
        for index in 0..MAXIMUM_PINS + 5 {
            prefs.pin(Pin::new("playlist", &format!("PL{index}"), "P"));
        }
        assert_eq!(prefs.pins.len(), MAXIMUM_PINS);
    }

    #[test]
    fn moving_a_pin_stops_at_either_end() {
        for (index, offset, expected) in [
            (0, -1, "ABC"),
            (0, 1, "BAC"),
            (2, 1, "ABC"),
            (2, -2, "CAB"),
            (5, 1, "ABC"),
        ] {
            let mut prefs = SidebarPrefs::default();
            for id in ["A", "B", "C"] {
                prefs.pin(Pin::new("album", id, id));
            }
            prefs.move_pin(index, offset);
            let order: String = prefs.pins.iter().map(|pin| pin.id.as_str()).collect();
            assert_eq!(order, expected, "moving {index} by {offset}");
        }
    }

    #[test]
    fn a_stored_list_drops_what_cannot_be_opened_and_survives_a_round_trip() {
        let stored = SidebarPrefs::parse(
            r#"{"pins":[{"kind":"playlist","id":"PL1","title":"One"},{"kind":"playlist","id":"","title":"No id"},
                {"kind":"episode","id":"E1","title":"Unknown"},{"kind":"playlist","id":"PL1","title":"Again"},
                {"kind":"song","id":"v1","title":"Song","subtitle":"Artist","thumbnail":"https://x/y.jpg"}],
                "hidden":["albums-typo","library:FEmusic_liked_albums"]}"#,
        );
        let ids: Vec<_> = stored.pins.iter().map(|pin| pin.id.as_str()).collect();
        assert_eq!(ids, ["PL1", "v1"]);
        assert_eq!(stored.hidden, ["library:FEmusic_liked_albums"]);
        assert_eq!(SidebarPrefs::parse(&stored.to_json()), stored);
        assert_eq!(SidebarPrefs::parse("not json"), SidebarPrefs::default());
    }

    #[test]
    fn a_pin_opens_its_page_and_a_song_plays() {
        assert_eq!(
            Pin::new("album", "MP1", "A").entity(),
            Some(EntityReference::Album("MP1".into()))
        );
        let song = Pin::new("song", "v1", "S");
        assert_eq!(song.entity(), None);
        assert_eq!(song.track().video_id, "v1");
        assert_eq!(song.noun(), "Song");
    }
}

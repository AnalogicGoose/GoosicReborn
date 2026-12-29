//! Where a page is, and the text it is remembered by in `ShellState::route` and the history.
use goosic_protocol::RequestPayload;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::queue_engine::LaunchSurface;

/// Never part of a route, an id or a title, so it can divide them.
const SEPARATOR: char = '\u{1f}';

/// One of the library's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Playlists,
    Albums,
    Artists,
    Subscriptions,
}

impl Section {
    /// In the order the library's picker shows them.
    pub const ALL: [Section; 4] = [
        Section::Playlists,
        Section::Albums,
        Section::Artists,
        Section::Subscriptions,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::Playlists => "Playlists",
            Section::Albums => "Albums",
            Section::Artists => "Artists",
            Section::Subscriptions => "Subscriptions",
        }
    }

    pub(super) fn browse_id(self) -> &'static str {
        match self {
            Section::Playlists => "FEmusic_liked_playlists",
            Section::Albums => "FEmusic_liked_albums",
            // The artists of the songs in the library. The other list is the channels the
            // account subscribes to, which is empty for most listeners.
            Section::Artists => "FEmusic_library_corpus_track_artists",
            Section::Subscriptions => "FEmusic_library_corpus_artists",
        }
    }

    pub(super) fn from_label(label: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|one| one.label() == label)
    }
}

/// A playlist's id without the prefix that turns it into a page's.
pub(super) fn bare_playlist(id: &str) -> &str {
    id.strip_prefix("VL").unwrap_or(id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Route(Route),
    /// The library, which the shared `library` route opens on its playlists.
    Library(Section),
    /// What the account listened to.
    History,
    /// What the listener kept to hear later, on this device.
    ListenLater,
    /// What a submitted search found. The Search page before one is its `Route`.
    Search {
        query: String,
        filter: SearchFilter,
    },
    /// The title is what the card that opened it said, shown until the page arrives.
    Entity {
        entity: EntityReference,
        title: String,
    },
}

impl Place {
    pub fn key(&self) -> String {
        match self {
            Place::Route(route) => route.raw_value().into(),
            Place::Library(Section::Playlists) => Route::Library.raw_value().into(),
            Place::Library(section) => ["library", section.label()].join(&SEPARATOR.to_string()),
            Place::History => "history".into(),
            Place::ListenLater => "listen-later".into(),
            Place::Search { query, filter } => {
                let query = query.replace(SEPARATOR, " ");
                ["search", filter.protocol_name(), &query].join(&SEPARATOR.to_string())
            }
            Place::Entity { entity, title } => {
                let (kind, id) = match entity {
                    EntityReference::Album(id) => ("album", id),
                    EntityReference::Artist(id) => ("artist", id),
                    EntityReference::Playlist(id) => ("playlist", id),
                    EntityReference::Category(id) => ("category", id),
                };
                let title = title.replace(SEPARATOR, " ");
                ["entity", kind, id, &title].join(&SEPARATOR.to_string())
            }
        }
    }

    pub fn parse(key: &str) -> Option<Place> {
        match Route::from_raw(key) {
            Some(Route::Library) => return Some(Place::Library(Section::Playlists)),
            Some(route) => return Some(Place::Route(route)),
            None => {}
        }
        if key == "history" {
            return Some(Place::History);
        }
        if key == "listen-later" {
            return Some(Place::ListenLater);
        }
        if let Some(section) = key.strip_prefix("library\u{1f}") {
            return Section::from_label(section).map(Place::Library);
        }
        if let Some(search) = key.strip_prefix("search\u{1f}") {
            let (filter, query) = search.split_once(SEPARATOR)?;
            return Some(Place::Search {
                query: Some(query.to_owned()).filter(|query| !query.is_empty())?,
                filter: SearchFilter::from_protocol_name(filter)?,
            });
        }
        let mut parts = key.splitn(4, SEPARATOR);
        let (Some("entity"), Some(kind), Some(id), Some(title)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let id = Some(id.to_owned()).filter(|id| !id.is_empty())?;
        let entity = match kind {
            "album" => EntityReference::Album(id),
            "artist" => EntityReference::Artist(id),
            "playlist" => EntityReference::Playlist(id),
            "category" => EntityReference::Category(id),
            _ => return None,
        };
        Some(Place::Entity {
            entity,
            title: title.to_owned(),
        })
    }

    /// The anonymous catalog read that answers it.
    pub(super) fn read(&self) -> Option<(&'static str, RequestPayload)> {
        let (command, id) = match self {
            Place::Search { query, filter } => {
                let request = RequestPayload {
                    query: Some(query.clone()),
                    filter: Some(filter.protocol_name().into()),
                    ..Default::default()
                };
                return Some(("catalog.search", request));
            }
            Place::Library(_) | Place::History | Place::ListenLater => return None,
            // Liked Music is a playlist only its account can open.
            _ if self.is_liked_music() => return None,
            Place::Route(route) => ("catalog.browse", route.catalog_route()?.into()),
            Place::Entity { entity, .. } => match entity {
                EntityReference::Album(id) => ("catalog.album", id.clone()),
                EntityReference::Artist(id) => ("catalog.artist", id.clone()),
                EntityReference::Playlist(id) => ("catalog.playlist", id.clone()),
                EntityReference::Category(id) => ("catalog.category", id.clone()),
            },
        };
        let request = RequestPayload {
            catalog_id: Some(id),
            ..Default::default()
        };
        Some((command, request))
    }

    /// Where a song on this page was chosen, which decides whether the page plays in order.
    pub(super) fn surface(&self) -> LaunchSurface {
        match self {
            _ if self.is_liked_music() => LaunchSurface::LikedMusic,
            Place::Entity { entity, .. } => match entity {
                EntityReference::Album(_) => LaunchSurface::Album,
                EntityReference::Artist(_) => LaunchSurface::Artist,
                EntityReference::Playlist(_) => LaunchSurface::Playlist,
                EntityReference::Category(_) => LaunchSurface::Shelf,
            },
            Place::Search { .. } => LaunchSurface::Search,
            Place::ListenLater => LaunchSurface::ListenLater,
            Place::Route(_) | Place::Library(_) | Place::History => LaunchSurface::Shelf,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_survives_the_history() {
        for route in Route::ALL.into_iter().filter(|one| *one != Route::Library) {
            let place = Place::Route(route);
            assert_eq!(Place::parse(&place.key()), Some(place));
        }
        for section in Section::ALL {
            let place = Place::Library(section);
            assert_eq!(Place::parse(&place.key()), Some(place));
        }
        for place in [Place::History, Place::ListenLater] {
            assert_eq!(Place::parse(&place.key()), Some(place));
        }
        for filter in SearchFilter::ALL {
            let place = Place::Search {
                query: "who are you?".into(),
                filter,
            };
            assert_eq!(Place::parse(&place.key()), Some(place));
        }
        for entity in [
            EntityReference::Album("MPREb_1".into()),
            EntityReference::Artist("UC1".into()),
            EntityReference::Playlist("PL1".into()),
            EntityReference::Category("FE|x".into()),
        ] {
            let place = Place::Entity {
                entity,
                title: "Songs: the best, \"live\"".into(),
            };
            assert_eq!(Place::parse(&place.key()), Some(place));
        }
    }

    #[test]
    fn what_only_an_account_has_is_never_asked_of_the_catalog() {
        let liked = Place::Entity {
            entity: EntityReference::Playlist("VLLM".into()),
            title: "Liked Music".into(),
        };
        for place in [Place::Library(Section::Albums), Place::History, liked] {
            assert!(place.needs_account() && place.read().is_none());
            assert!(place.personal_reader().is_some());
        }
        assert!(Place::Route(Route::Charts).personal_reader().is_none());
    }

    #[test]
    fn a_kind_this_build_does_not_know_opens_nothing() {
        assert_eq!(Place::parse("entity\u{1f}podcast\u{1f}id\u{1f}Title"), None);
        assert_eq!(Place::parse("entity\u{1f}album\u{1f}\u{1f}Title"), None);
        assert_eq!(Place::parse("elsewhere"), None);
        assert_eq!(Place::parse("search\u{1f}podcasts\u{1f}query"), None);
        assert_eq!(Place::parse("search\u{1f}all\u{1f}"), None);
    }
}

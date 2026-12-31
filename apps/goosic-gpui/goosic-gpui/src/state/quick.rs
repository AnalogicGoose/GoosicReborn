//! What Quick Search finds: songs in the public catalog, what is in the account's library, and
//! what was played lately. None of it touches the page on screen.
use goosic_protocol::CatalogPage;
use goosic_shell_support::catalog::{Card, CardAction, PageView, Track};
use goosic_shell_support::navigation::{EntityReference, SearchFilter};
use goosic_shell_support::quick_search::{fit, Fit, FEWEST_CHARACTERS};

use super::library::Asked;
use super::snapshots::Reply;
use super::{Place, Section, ShellState};

/// How many songs played are remembered, and how many of each kind are offered.
const HEARD: usize = 20;
const LAST_PLAYED: usize = 6;
const SONGS: usize = 6;
const FROM_LIBRARY: usize = 4;

#[derive(Default)]
pub(super) struct Quick {
    ticket: u64,
    /// What the songs were found for.
    query: String,
    songs: Vec<Track>,
    looking: bool,
}

/// Something in the library: where it leads, and how it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub entity: EntityReference,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
}

pub(super) fn remember(heard: &mut Vec<Track>, track: &Track) {
    heard.retain(|one| one.video_id != track.video_id);
    heard.insert(0, track.clone());
    heard.truncate(HEARD);
}

impl ShellState {
    /// What was played last, the newest first. After a restart it is what the queue came back with.
    pub fn last_played(&self) -> Vec<Track> {
        let hidden = self.settings.as_ref().is_some_and(|s| s.hide_explicit);
        let mut played = self.heard.clone();
        played.retain(|track| !(hidden && track.explicit));
        let queue = self.queue_controls();
        let before = queue.current.map_or(0, |at| at + 1);
        for (_, track, _) in (0..before).rev().filter_map(|at| self.queue_row(at)) {
            if played.len() >= LAST_PLAYED {
                break;
            }
            let shown = !(hidden && track.explicit);
            if shown && !played.iter().any(|one| one.video_id == track.video_id) {
                played.push(track.clone());
            }
        }
        played.truncate(LAST_PLAYED);
        played
    }

    /// Reads the library's albums and artists, unless they are known or on their way.
    pub fn prepare_quick_search(&mut self) {
        self.quick = Quick {
            ticket: self.quick.ticket + 1,
            ..Default::default()
        };
        for section in [Section::Albums, Section::Artists] {
            let place = Place::Library(section);
            if self.library.shelves.contains_key(&section) {
                continue;
            }
            let Some(reader) = place.personal_reader() else {
                continue;
            };
            if self.read(reader, None, Asked::Shelf(section)) {
                // Known to be empty until it is answered, and asked for again if it is not.
                self.library.shelves.insert(section, Vec::new());
            }
        }
    }

    /// Looks for songs in the public catalog. An answer to anything but the last query is dropped.
    pub fn quick_search(&mut self, query: &str) {
        let query = query.trim();
        if query == self.quick.query {
            return;
        }
        self.quick.ticket += 1;
        self.quick.query = query.to_owned();
        self.quick.songs.clear();
        self.quick.looking = false;
        if query.chars().count() < FEWEST_CHARACTERS {
            return;
        }
        let place = Place::Search {
            query: query.to_owned(),
            filter: SearchFilter::Songs,
        };
        let (Some((command, request)), Some(connection)) = (place.read(), self.connection.as_ref())
        else {
            return;
        };
        let (replies, ticket) = (connection.replies.clone(), self.quick.ticket);
        self.quick.looking = connection
            .client
            .send(command, request, move |result| {
                let page = result.ok().and_then(super::navigation::answered);
                let _ = replies.unbounded_send(Reply::Quick(ticket, page));
            })
            .is_some();
    }

    pub(super) fn quick_answered(&mut self, ticket: u64, page: Option<CatalogPage>) {
        if ticket != self.quick.ticket {
            return;
        }
        self.quick.looking = false;
        let Some(page) = page else { return };
        let page = self.shown(PageView::from_wire(&page));
        let shelved = page.shelves.into_iter().flat_map(|shelf| shelf.cards);
        let shelved = shelved.filter_map(|card| card.track().cloned());
        let mut songs: Vec<Track> = Vec::new();
        for track in page.tracks.into_iter().chain(shelved) {
            if !track.video_id.is_empty() && !songs.iter().any(|one| one.video_id == track.video_id)
            {
                songs.push(track);
            }
        }
        songs.truncate(SONGS);
        self.quick.songs = songs;
    }

    /// The songs found for `query`, and nothing while they are for another one.
    pub fn quick_songs(&self, query: &str) -> &[Track] {
        if query.trim() == self.quick.query {
            &self.quick.songs
        } else {
            &[]
        }
    }

    pub fn quick_is_looking(&self) -> bool {
        self.quick.looking
    }

    /// The library's playlists, albums and artists whose names fit `query`.
    pub fn quick_library(&self, query: &str) -> Vec<Kept> {
        let named = |title: &str| fit(query, title, "") == Some(Fit::Name);
        // Only matching destinations need owned metadata. A sparse query may visit
        // every loaded card before finding the four results we can actually show.
        let playlists = self
            .library
            .playlists
            .iter()
            .filter(|list| named(&list.title))
            .map(|list| Kept {
                entity: EntityReference::Playlist(list.id.clone()),
                title: list.title.clone(),
                subtitle: "Your playlist".into(),
                thumbnail: list.thumbnail.clone(),
            });
        let shelf = |section| self.library.shelves.get(&section).into_iter().flatten();
        let cards = shelf(Section::Albums).chain(shelf(Section::Artists));
        playlists
            .chain(cards.filter_map(|card| kept(card, &named)))
            .take(FROM_LIBRARY)
            .collect()
    }
}

fn kept(card: &Card, named: impl FnOnce(&str) -> bool) -> Option<Kept> {
    let Some(CardAction::Show(entity)) = &card.action else {
        return None;
    };
    if !named(&card.title) {
        return None;
    }
    Some(Kept {
        entity: entity.clone(),
        title: card.title.clone(),
        subtitle: format!("{} in your library", entity.kind_label()),
        thumbnail: card.thumbnail.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::CatalogItem;

    #[test]
    fn quick_library_keeps_only_first_named_hits_in_playlist_album_artist_order() {
        use crate::web_host::protocol::OwnPlaylist;

        let mut state = ShellState::default();
        let playlist = |id: &str, title: &str| OwnPlaylist {
            id: id.into(),
            title: title.into(),
            subtitle: "Not the Quick Search label".into(),
            thumbnail: Some(format!("synthetic-{id}")),
        };
        let card = |id: &str, title: &str, action| Card {
            id: id.into(),
            title: title.into(),
            subtitle: "Not the Quick Search label".into(),
            action,
            thumbnail: Some(format!("synthetic-{id}")),
            color: None,
        };
        // A sparse query has to inspect a large prefix before the first named match.
        state.library.playlists = (0..128)
            .map(|i| playlist(&format!("other-{i}"), "Unrelated"))
            .collect();
        state.library.playlists.extend([
            playlist("loose", "HighTide"),
            playlist("playlist", "Tide playlist"),
        ]);
        let playable = Track::from_catalog(&found(&["Tide song"]).unwrap().tracks[0]).unwrap();
        state.library.shelves.insert(
            Section::Albums,
            vec![
                card("inert", "Tide inert", None),
                card(
                    "song",
                    "Tide song",
                    Some(CardAction::Play(Box::new(playable))),
                ),
                card(
                    "album-a",
                    "Tide album A",
                    Some(CardAction::Show(EntityReference::Album("album-a".into()))),
                ),
                card(
                    "album-b",
                    "Tide album B",
                    Some(CardAction::Show(EntityReference::Album("album-b".into()))),
                ),
            ],
        );
        state.library.shelves.insert(
            Section::Artists,
            vec![
                card(
                    "artist",
                    "Tide artist",
                    Some(CardAction::Show(EntityReference::Artist("artist".into()))),
                ),
                card(
                    "fifth",
                    "Tide fifth",
                    Some(CardAction::Show(EntityReference::Artist("fifth".into()))),
                ),
                card(
                    "late",
                    "Late Horizon",
                    Some(CardAction::Show(EntityReference::Artist("late".into()))),
                ),
            ],
        );
        let result = |entity: EntityReference, title: &str, subtitle: &str, id: &str| Kept {
            entity,
            title: title.into(),
            subtitle: subtitle.into(),
            thumbnail: Some(format!("synthetic-{id}")),
        };
        assert_eq!(
            state.quick_library("tIDE"),
            [
                result(
                    EntityReference::Playlist("playlist".into()),
                    "Tide playlist",
                    "Your playlist",
                    "playlist",
                ),
                result(
                    EntityReference::Album("album-a".into()),
                    "Tide album A",
                    "Album in your library",
                    "album-a",
                ),
                result(
                    EntityReference::Album("album-b".into()),
                    "Tide album B",
                    "Album in your library",
                    "album-b",
                ),
                result(
                    EntityReference::Artist("artist".into()),
                    "Tide artist",
                    "Artist in your library",
                    "artist",
                ),
            ]
        );
        assert_eq!(
            state.quick_library("late hor"),
            [result(
                EntityReference::Artist("late".into()),
                "Late Horizon",
                "Artist in your library",
                "late",
            )]
        );
        assert!(state.quick_library("not present").is_empty());
        assert!(
            state.quick_library("ide").is_empty(),
            "loose hits are not offered"
        );
        assert!(state.quick_library("").is_empty());
    }

    fn found(ids: &[&str]) -> Option<CatalogPage> {
        let tracks = ids.iter().map(|id| CatalogItem {
            video_id: Some((*id).into()),
            title: (*id).into(),
            kind: goosic_protocol::CatalogItemKind::Song,
            id: (*id).into(),
            subtitle: String::new(),
            artist: None,
            artist_id: None,
            album: None,
            album_id: None,
            duration: None,
            thumbnail: None,
            explicit: false,
            unavailable: false,
            color: None,
        });
        Some(CatalogPage {
            tracks: tracks.collect(),
            ..Default::default()
        })
    }

    #[test]
    fn only_the_last_query_is_answered_and_each_song_once() {
        let mut state = ShellState::default();
        state.quick_search("sl");
        let first = state.quick.ticket;
        state.quick_search("slow");
        state.quick_answered(first, found(&["old"]));
        assert!(state.quick_songs("slow").is_empty());
        state.quick_answered(state.quick.ticket, found(&["a", "b", "a"]));
        assert_eq!(state.quick_songs(" slow ").len(), 2);
        assert!(state.quick_songs("slower").is_empty());
        // Opening it again starts afresh.
        state.prepare_quick_search();
        assert!(state.quick_songs("slow").is_empty());
    }

    #[test]
    fn explicit_songs_stay_out_when_they_are_hidden() {
        for hidden in [false, true] {
            let mut state = ShellState::default();
            state.settings = Some(crate::state::settings_hiding_explicit(hidden));
            state.quick_search("slow");
            let mut page = found(&["a", "b"]).unwrap();
            page.tracks[0].explicit = true;
            state.quick_answered(state.quick.ticket, Some(page));
            let songs = state.quick_songs("slow");
            assert_eq!(songs.len(), if hidden { 1 } else { 2 });
            assert_eq!(songs.last().unwrap().video_id, "b");
        }
    }

    #[test]
    fn what_was_played_is_the_newest_first_and_forgotten_with_the_account() {
        let song = |id: &str| Track {
            id: id.into(),
            video_id: id.into(),
            title: id.into(),
            ..PageView::from_wire(&found(&["x"]).unwrap()).tracks[0].clone()
        };
        let mut state = ShellState::default();
        for id in ["a", "b", "a"] {
            state.play_from_shelf(song(id));
        }
        let played = |state: &ShellState| -> Vec<String> {
            let played = state.last_played().into_iter();
            played.map(|track| track.video_id).collect()
        };
        assert_eq!(played(&state), ["a", "b"]);
        let mut explicit = song("c");
        explicit.explicit = true;
        state.play_from_shelf(explicit);
        state.settings = Some(crate::state::settings_hiding_explicit(true));
        assert_eq!(played(&state), ["a", "b"], "neither heard nor queued");
        state.settings = Some(crate::state::settings_hiding_explicit(false));
        assert_eq!(played(&state), ["c", "a", "b"]);
        state.dispatch(goosic_shell_support::queue_engine::Command::Reset, vec![]);
        assert!(played(&state).is_empty());
    }
}

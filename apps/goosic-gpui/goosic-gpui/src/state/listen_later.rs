//! Listen Later: what the listener kept, as a page of its own and as a mark on everything that can
//! be kept. The list belongs to the profile that is open, the guest's included.
use uuid::Uuid;

use super::{Place, ShellState};
use crate::listen_later::{EditError, Store};
use goosic_shell_support::catalog::{Card, CardAction, PageView, Shelf};
use goosic_shell_support::listen_later::{key_of, key_of_song, Item, ListenLater};
use goosic_shell_support::navigation::EntityReference;

#[derive(Default)]
pub(super) struct Later {
    /// Whose list this is, once it has been read.
    profile: Option<Uuid>,
    list: ListenLater,
    undo: Option<Undo>,
    /// Where the lists are, for tests, which have no settings folder of their own.
    #[cfg(test)]
    pub(super) folder: Option<std::path::PathBuf>,
}

/// What was taken out last, and the sentence that said so.
struct Undo {
    said: String,
    index: usize,
    item: Item,
}

impl ShellState {
    fn later_store(&self, profile: Uuid) -> Option<Store> {
        #[cfg(test)]
        return self
            .later
            .folder
            .as_ref()
            .map(|folder| Store::at(folder, profile));
        #[cfg(not(test))]
        Store::profile(profile)
    }

    pub fn later(&self) -> &ListenLater {
        &self.later.list
    }

    /// Whether another profile's list, or none, is in memory. An unknown profile is a passing state,
    /// such as an account being refreshed, and keeps the list it had.
    pub fn later_is_stale(&self) -> bool {
        self.inbox_profile()
            .is_some_and(|profile| self.later.profile != Some(profile))
    }

    pub fn read_later(&mut self) {
        let Some(profile) = self.inbox_profile() else {
            return;
        };
        self.later.profile = Some(profile);
        self.later.undo = None;
        self.later.list = ListenLater::default();
        match self.later_store(profile).map(|store| store.load()) {
            Some(Ok(list)) => self.later.list = list,
            Some(Err(_)) => self.say("Goosic couldn’t read your Listen Later list."),
            None => {}
        }
        self.redraw_later();
    }

    /// Every change is made to what is on disk, which another copy of Goosic may have changed.
    fn edit_later(
        &mut self,
        edit: impl FnOnce(&mut ListenLater) -> Result<(), &'static str>,
    ) -> bool {
        let store = self
            .inbox_profile()
            .and_then(|profile| self.later_store(profile));
        let Some(store) = store else {
            self.say("Listen Later isn’t ready yet. Try again in a moment.");
            return false;
        };
        match store.edit(edit) {
            Ok(list) => {
                self.later.list = list;
                self.later.profile = self.inbox_profile();
                self.redraw_later();
                true
            }
            Err(EditError::Rejected(why)) => {
                self.say(why);
                false
            }
            Err(EditError::Read(_) | EditError::Write(_)) => {
                self.say("Goosic couldn’t save your Listen Later list.");
                false
            }
        }
    }

    /// Saves it, or takes it out when it is there already.
    pub fn toggle_later(&mut self, item: Item) {
        let key = item.key();
        if self.later.list.has(&key) {
            self.take_from_later(&key, "Removed");
        } else if self.edit_later(|list| list.save(item)) {
            self.later.undo = None;
            self.say("Saved to Listen Later.");
        }
    }

    fn take_from_later(&mut self, key: &str, how: &str) {
        let mut taken = None;
        let saved = self.edit_later(|list| {
            taken = list.remove(key);
            Ok(())
        });
        if let Some((index, item)) = taken.filter(|_| saved) {
            let said = format!("{how} “{}” from Listen Later.", item.title());
            self.say(said.clone());
            self.later.undo = Some(Undo { said, index, item });
        }
    }

    /// Whether the notice `said` is the one Undo answers.
    pub fn can_undo_later(&self, said: &str) -> bool {
        self.later
            .undo
            .as_ref()
            .is_some_and(|undo| undo.said == said)
    }

    pub fn undo_later(&mut self) {
        if let Some(Undo { index, item, .. }) = self.later.undo.take() {
            let back = format!("“{}” is back in Listen Later.", item.title());
            if self.edit_later(|list| {
                list.put_back(index, item);
                Ok(())
            }) {
                self.say(back);
            }
        }
    }

    /// The song playing has ended by itself, so it has been heard, and so has the album or playlist
    /// it was the last song of.
    pub(super) fn heard_through(&mut self) {
        let Some(track) = self.current_track() else {
            return;
        };
        if self.later.list.items().is_empty() || self.queue.is_refused(&track.video_id) {
            return;
        }
        let song = key_of_song(&track.video_id);
        let controls = self.queue.controls();
        let last = controls.current.is_some_and(|at| at + 1 == controls.len);
        let list = self
            .queue
            .source_key()
            .filter(|_| last)
            .and_then(Place::parse)
            .and_then(|place| match place {
                Place::Entity { entity, .. } => key_of(&entity),
                _ => None,
            });
        for key in [Some(song), list].into_iter().flatten() {
            if self.later.list.has(&key) {
                self.take_from_later(&key, "Finished and removed");
            }
        }
    }

    pub(super) fn later_page(&self) -> PageView {
        let mut tracks = Vec::new();
        let mut cards = Vec::new();
        for item in self.later.list.items() {
            match item {
                Item::Song(track) => tracks.push((**track).clone()),
                Item::Collection {
                    entity,
                    title,
                    subtitle,
                    thumbnail,
                } => cards.push(Card {
                    id: item.key(),
                    title: title.clone(),
                    subtitle: subtitle.clone(),
                    action: Some(CardAction::Show(entity.clone())),
                    thumbnail: thumbnail.clone(),
                    color: None,
                }),
            }
        }
        let shelves = (!cards.is_empty()).then(|| Shelf {
            id: "listen-later".into(),
            title: "Albums and playlists".into(),
            cards,
            is_list: false,
        });
        let mut page = PageView::from_wire(&goosic_protocol::CatalogPage::default());
        page.title = "Listen Later".into();
        page.tracks = tracks;
        page.shelves = shelves.into_iter().collect();
        // Hidden songs stay on the list, and return when the setting is turned off.
        self.shown(page)
    }

    fn redraw_later(&mut self) {
        if Place::parse(&self.route) == Some(Place::ListenLater) && self.page.is_some() {
            self.page = Some(self.later_page());
            self.rows_changed();
        }
    }
}

/// What saving a card keeps, or nothing for an artist or a genre.
pub fn later_item(action: &CardAction, card: &Card) -> Option<Item> {
    match action {
        CardAction::Play(track) => Some(Item::Song(track.clone())),
        CardAction::Show(entity @ (EntityReference::Album(_) | EntityReference::Playlist(_))) => {
            Some(Item::Collection {
                entity: entity.clone(),
                title: card.title.clone(),
                subtitle: card.subtitle.clone(),
                thumbnail: card.thumbnail.clone(),
            })
        }
        CardAction::Show(_) => None,
    }
    .filter(|item| {
        !matches!(item, Item::Collection { entity: EntityReference::Playlist(id), .. }
        if super::place::bare_playlist(id) == "LM")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_host::protocol::{Engine, Event};
    use goosic_protocol::AccountsSnapshot;
    use goosic_shell_support::queue_engine::Command;

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A guest whose list starts empty.
    fn guest() -> (ShellState, Folder) {
        let folder = std::env::temp_dir().join(format!("goosic-later-{}", Uuid::new_v4()));
        let mut state = ShellState::default();
        state.later.folder = Some(folder.clone());
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        state.take_snapshot(AccountsSnapshot::default());
        assert!(state.later_is_stale());
        state.read_later();
        state.take_orders();
        (state, Folder(folder))
    }

    fn song(id: &str) -> Item {
        let link = format!("https://music.youtube.com/watch?v={id}");
        Item::from_link(&link, "A song", "Someone").unwrap()
    }

    #[test]
    fn one_press_saves_for_a_guest_and_the_page_plays_the_list_in_order() {
        let (mut state, _folder) = guest();
        state.toggle_later(song("aaaaaaaaaaa"));
        state.toggle_later(song("bbbbbbbbbbb"));
        let route = Place::ListenLater.key();
        state
            .browse(route.clone(), super::super::navigation::Direction::Push)
            .unwrap();
        assert_eq!(state.page.as_ref().unwrap().tracks.len(), 2);
        assert!(state.loading().is_none());
        state.play_from_page(0);
        assert_eq!(state.queue().entries.len(), 2, "the list, not a radio");
        assert!(!state.queue().radio);

        let mut again = ShellState::default();
        again.later.folder = state.later.folder.clone();
        again.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        again.take_snapshot(AccountsSnapshot::default());
        again.read_later();
        assert_eq!(again.later(), state.later());
    }

    #[test]
    fn explicit_songs_are_hidden_from_the_page_but_stay_on_the_list() {
        let (mut state, _folder) = guest();
        let Item::Song(mut explicit) = song("aaaaaaaaaaa") else {
            unreachable!()
        };
        explicit.explicit = true;
        state.toggle_later(Item::Song(explicit));
        state.toggle_later(song("bbbbbbbbbbb"));
        for (hidden, shown) in [(true, 1), (false, 2)] {
            state.settings = Some(crate::state::settings_hiding_explicit(hidden));
            assert_eq!(state.later_page().tracks.len(), shown);
            assert_eq!(state.later().items().len(), 2);
        }
    }

    #[test]
    fn a_song_heard_to_its_end_leaves_and_undo_brings_it_back() {
        let (mut state, _folder) = guest();
        for id in ["aaaaaaaaaaa", "bbbbbbbbbbb"] {
            state.toggle_later(song(id));
        }
        let route = Place::ListenLater.key();
        state
            .browse(route, super::super::navigation::Direction::Push)
            .unwrap();
        state.play_from_page(0);
        let before = state.later().clone();
        state.take_orders();
        // Skipped, which is not hearing it.
        state.move_track(true, false, 0.);
        assert_eq!(state.later(), &before);
        state.move_track(true, true, 0.);
        assert!(!state.later().has("song:aaaaaaaaaaa"));
        assert_eq!(state.page.as_ref().unwrap().tracks.len(), 1);
        let said = "Finished and removed “A song” from Listen Later.";
        assert!(state.can_undo_later(said));
        state.undo_later();
        assert_eq!(state.later(), &before);
        assert!(!state.can_undo_later(said));
    }

    #[test]
    fn a_song_the_player_refused_was_not_heard() {
        let (mut state, _folder) = guest();
        state.toggle_later(song("aaaaaaaaaaa"));
        let Item::Song(track) = song("aaaaaaaaaaa") else {
            unreachable!()
        };
        state.start_station((*track).clone());
        state.report_refused(&track);
        state.move_track(true, true, 0.);
        assert!(state.later().has("song:aaaaaaaaaaa"));
    }

    #[test]
    fn an_album_leaves_with_its_last_song() {
        let (mut state, _folder) = guest();
        let entity = EntityReference::Album("MPREb1".into());
        let album = Item::Collection {
            entity: entity.clone(),
            title: "An album".into(),
            subtitle: String::new(),
            thumbnail: None,
        };
        state.toggle_later(album);
        let tracks: Vec<_> = ["aaaaaaaaaaa", "bbbbbbbbbbb"]
            .into_iter()
            .map(|id| match song(id) {
                Item::Song(track) => *track,
                _ => unreachable!(),
            })
            .collect();
        state.dispatch(
            Command::Launch {
                tracks: tracks.iter().map(super::super::playing::queued).collect(),
                start: None,
                kind: goosic_shell_support::queue_engine::LaunchKind::Ordered,
                source_title: None,
                source_key: Some(
                    Place::Entity {
                        entity,
                        title: "An album".into(),
                    }
                    .key(),
                ),
                shuffle: None,
            },
            tracks,
        );
        state.move_track(true, true, 0.);
        assert!(state.later().has("album:MPREb1"));
        state.move_track(true, true, 0.);
        assert!(!state.later().has("album:MPREb1"));
    }
}

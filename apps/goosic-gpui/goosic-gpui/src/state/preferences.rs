//! What the listener chose, which the service keeps, and how a session starts from it.
use super::library::liked_music_place;
use super::navigation::Direction;
use super::{Place, ShellState};
use goosic_protocol::{PreferencesPatch, SettingsSnapshot};
use goosic_shell_support::navigation::Route;
use goosic_shell_support::queue_engine::Command;
use goosic_shell_support::saved_queue::SavedQueue;

impl ShellState {
    /// Reads who is signed in and what they chose, then opens the first page. Until both have
    /// answered nothing opens, so no page is read as the wrong person. `place` overrides where.
    /// ShellViewModel.cs:1428 StartAsync
    pub fn start(&mut self, place: Option<Place>, saved_queue: Option<String>) {
        self.saved_queue = saved_queue;
        self.start_at = place;
        self.starting = Some(
            self.start_at
                .as_ref()
                .map_or(Route::Home.raw_value().to_owned(), Place::key),
        );
        if self.refresh_accounts().is_err() {
            self.accounts_failed = true;
        }
        if self.load_settings().is_err() {
            self.settings_failed = true;
        }
        self.start_when_known();
    }

    pub(super) fn start_when_known(&mut self) {
        let accounts = self.accounts.is_some() || self.accounts_failed;
        let settings = self.settings.is_some() || self.settings_failed;
        if self.starting.is_none() {
            // The page may have opened anonymously after a failed account
            // read. A later confirmed identity can still restore its queue.
            if self.started {
                self.restore_saved_queue();
            }
            return;
        }
        if !accounts || !settings {
            return;
        }
        self.starting = None;
        self.started = true;
        self.restore_saved_queue();
        let place = self.start_at.take().unwrap_or_else(|| self.start_place());
        let _ = self.browse(place.key(), Direction::Replace);
    }

    /// Where Goosic opens. What needs an account opens Home for a guest.
    fn start_place(&self) -> Place {
        let home = Place::Route(Route::Home);
        let Some(settings) = &self.settings else {
            return home;
        };
        let place = match settings.start_page.as_str() {
            "library" => Place::parse(Route::Library.raw_value()),
            "liked" => Some(liked_music_place()),
            "last" => reopened(&settings.last_route),
            _ => None,
        };
        place
            .filter(|place| self.signed_in() || !place.needs_account())
            .unwrap_or(home)
    }

    pub(super) fn go_home(&mut self) {
        self.history.clear();
        let _ = self.browse(Route::Home.raw_value().into(), Direction::Replace);
    }

    /// The service remembers which of the sidebar's own pages was last on screen.
    pub(super) fn remember_route(&mut self) {
        let Some(route) = Place::parse(&self.route).as_ref().and_then(remembered) else {
            return;
        };
        let new = self
            .settings
            .as_ref()
            .is_some_and(|settings| settings.last_route != route);
        if self.started && new {
            self.set(PreferencesPatch {
                last_route: Some(route),
                ..Default::default()
            });
        }
    }

    /// Holds a choice at once and stores it.
    pub(super) fn set(&mut self, patch: PreferencesPatch) {
        if let Some(settings) = &mut self.settings {
            hold(settings, &patch);
        }
        self.save(patch);
    }

    /// ShellViewModel.Settings.cs:244 SetAutoplayAsync
    pub fn set_autoplay(&mut self, enabled: bool) {
        self.dispatch(Command::SetAutoplay { enabled }, Vec::new());
        self.set(PreferencesPatch {
            autoplay: Some(enabled),
            ..Default::default()
        });
    }
    /// ShellViewModel.Settings.cs:251 SetArtworkBackgroundAsync
    pub fn set_artwork_background(&mut self, shown: bool) {
        self.set(PreferencesPatch {
            artwork_background: Some(shown),
            ..Default::default()
        });
    }
    /// ShellViewModel.Settings.cs:257 SetHideExplicitAsync. The page behind Settings was read
    /// under the last choice, so its copies go.
    pub fn set_hide_explicit(&mut self, hidden: bool) {
        self.copies.clear();
        self.set(PreferencesPatch {
            hide_explicit: Some(hidden),
            ..Default::default()
        });
    }
    /// ShellViewModel.Settings.cs:263 SetUpdateChannelAsync
    pub fn set_update_channel(&mut self, channel: &str) {
        self.set(PreferencesPatch {
            update_channel: Some(channel.into()),
            ..Default::default()
        });
    }
    /// ShellViewModel.Settings.cs:269 SetReduceMotionAsync
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.set(PreferencesPatch {
            reduce_motion: Some(reduce),
            ..Default::default()
        });
    }
    /// ShellViewModel.Settings.cs:275 SetStartPageAsync
    pub fn set_start_page(&mut self, page: &str) {
        self.set(PreferencesPatch {
            start_page: Some(page.into()),
            ..Default::default()
        });
    }
    /// `system`, `light` or `dark`.
    pub fn set_theme(&mut self, theme: &str) {
        self.set(PreferencesPatch {
            theme: Some(theme.into()),
            ..Default::default()
        });
    }

    // ---- The queue between launches ---------------------------------------------------------

    /// Puts last run's queue back, positioned and silent. One saved under another account stays
    /// out of this one's.
    /// ShellViewModel.SavedQueue.cs:72 RestoreSavedQueue
    fn restore_saved_queue(&mut self) {
        // An unavailable account snapshot is not a confirmed guest. Keep the
        // checkpoint intact until its owner can be determined.
        if !self.account_metadata_available() {
            return;
        }
        let account = self.account().map(|account| account.id.clone());
        let saved = self
            .saved_queue
            .take()
            .and_then(|text| SavedQueue::from_json(&text));
        if let Some(saved) = saved {
            if let Some(command) = saved.restore_command(account.as_deref()) {
                self.dispatch(command, saved.tracks);
            }
        }
    }

    fn can_save_queue(&self) -> bool {
        // A failed initial account read must not replace a still-unread
        // checkpoint with an empty queue (including when the app quits).
        self.started
            && !self.changing_account()
            && self.account_metadata_available()
            && self.saved_queue.is_none()
    }

    /// Changes whenever what could be written does, including when an account
    /// is confirmed after a failed read. No save is scheduled while it is unknown.
    pub fn queue_version(&self) -> Option<(u64, Option<u64>, bool)> {
        if !self.can_save_queue() {
            return None;
        }
        // Choosing Keep changes the persisted selection even when the visible entry does not.
        let entry = self
            .detour_checkpoint_entry()
            .or_else(|| self.queue.current_entry_id());
        // Autoplay-on lifts a deliberate Clear without changing the queue's
        // content revision (or invalidating Undo). It still needs writing.
        Some((
            self.queue.revision(),
            entry,
            self.queue.cleared_on_purpose(),
        ))
    }

    /// The queue as it is kept, or nothing when there is none to keep. Not before last run's has
    /// been put back: writing then would replace it with an empty one.
    /// ShellViewModel.SavedQueue.cs:126 SaveQueueNow
    pub fn queue_to_save(&self) -> Option<Option<String>> {
        if !self.can_save_queue() {
            return None;
        }
        if let Some(checkpoint) = self.detour_checkpoint() {
            // Unknown profile: do not replace the checkpoint. A verified scope persists its
            // original queue and never the temporary song, even if Goosic quits.
            return checkpoint.map(Some);
        }
        let tracks: Vec<_> = self
            .queue
            .entry_ids()
            .filter_map(|id| self.queue_track(id).cloned())
            .collect();
        let saved = SavedQueue::around(
            self.account().map(|account| account.id.as_str()),
            &tracks,
            self.queue.controls().current.unwrap_or(0),
            self.queue.source_title(),
            self.queue.source_key(),
        );
        Some(saved.map(|mut saved| {
            saved.cleared_on_purpose = self.queue.cleared_on_purpose();
            saved.to_json()
        }))
    }
}

/// How `lastRoute` keeps Liked Music: the word 0.4 wrote for it, which an upgrade still holds.
const LIKED: &str = "liked";

/// What `lastRoute` keeps for `place`, when it is one of the sidebar's own pages. Search and
/// Settings are left out, so leaving either reopens the page before it, as in 0.4.
fn remembered(place: &Place) -> Option<String> {
    match place {
        Place::Route(Route::Search | Route::Settings) => None,
        Place::Route(_) | Place::Library(_) | Place::History => Some(place.key()),
        _ if place.is_liked_music() => Some(LIKED.into()),
        _ => None,
    }
}

/// The page `lastRoute` reopens, if it is one Goosic remembers.
fn reopened(raw: &str) -> Option<Place> {
    if raw == LIKED {
        return Some(liked_music_place());
    }
    Place::parse(raw).filter(|place| remembered(place).is_some())
}

fn hold(settings: &mut SettingsSnapshot, patch: &PreferencesPatch) {
    macro_rules! take {
        ($($name:ident),+) => {
            $(if let Some(value) = &patch.$name { settings.$name = value.clone(); })+
        };
    }
    take!(
        theme,
        volume,
        muted,
        autoplay,
        last_route,
        queue_visible,
        shuffle,
        repeat_mode,
        artwork_background,
        hide_explicit,
        start_page,
        reduce_motion,
        update_channel
    );
}

#[cfg(test)]
mod tests {
    use super::super::Section;
    use super::*;
    use goosic_shell_support::navigation::{EntityReference, SearchFilter};

    #[test]
    fn every_page_of_the_sidebar_reopens_where_it_was_left() {
        let mut pages: Vec<Place> = [
            Route::Home,
            Route::Explore,
            Route::Charts,
            Route::MoodsAndGenres,
            Route::NewReleases,
        ]
        .into_iter()
        .map(Place::Route)
        .collect();
        pages.extend(Section::ALL.map(Place::Library));
        pages.push(Place::History);
        pages.push(liked_music_place());
        for page in pages {
            let kept = remembered(&page).expect("a sidebar page is remembered");
            assert_eq!(reopened(&kept), Some(page));
        }
    }

    #[test]
    fn liked_music_is_kept_as_04_kept_it() {
        assert_eq!(remembered(&liked_music_place()).as_deref(), Some("liked"));
        assert_eq!(reopened("liked"), Some(liked_music_place()));
        assert_eq!(reopened("history"), Some(Place::History));
        assert_eq!(
            reopened("library"),
            Some(Place::Library(Section::Playlists))
        );
    }

    #[test]
    fn search_settings_and_what_a_card_opened_are_not_remembered() {
        let passing = [
            Place::Route(Route::Search),
            Place::Route(Route::Settings),
            Place::Search {
                query: "abba".into(),
                filter: SearchFilter::ALL[0],
            },
            Place::Entity {
                entity: EntityReference::Album("MPREb_1".into()),
                title: "Arrival".into(),
            },
        ];
        for place in passing {
            assert_eq!(remembered(&place), None, "{place:?}");
            assert_eq!(reopened(&place.key()), None, "{place:?}");
        }
        assert_eq!(reopened(""), None);
    }
}

use super::navigation::Direction;
use super::playing::{queued, Order};
use super::{Place, ShellState, Unavailable};
use goosic_protocol::{CatalogItem, LyricsDocument, PlaybackState, PreferencesPatch};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::queue_engine::{
    launch_kind_for, Command, LaunchKind, LaunchSurface, QueueTrack,
};

// TODO(contract C2): replace each refusal as its provider is connected.
// A disconnected operation must not alter the visible snapshot or report success.
macro_rules! pending {
    ($($source:literal => $name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)+) => {
        $(
            #[doc = $source]
            pub fn $name(&mut self, $($arg: $ty),*) -> Result<$out, Unavailable> {
                let _ = ($($arg,)*);
                Err(Unavailable(stringify!($name)))
            }
        )+
    };
}

impl ShellState {
    /// ShellViewModel.Queue.cs:596 PlayFromPage. `index` is the row's place among the page's songs.
    pub fn play_from_page(&mut self, index: usize) {
        self.launch(Some(index), launch_kind_for(self.surface()), None);
    }
    fn surface(&self) -> LaunchSurface {
        Place::parse(&self.route).map_or(LaunchSurface::Shelf, |place| place.surface())
    }
    /// ShellViewModel.Queue.cs:613 PlayFromShelf
    pub fn play_from_shelf(&mut self, track: Track) {
        self.start_station(track);
    }
    /// ShellViewModel.Queue.cs:870 PlayPage
    pub fn play_page(&mut self, shuffle: bool) {
        self.launch(None, LaunchKind::Ordered, Some(shuffle));
    }
    fn launch(&mut self, start: Option<usize>, kind: LaunchKind, shuffle: Option<bool>) {
        let surface = self.surface();
        let Some(page) = &self.page else { return };
        let (mut songs, title) = (page.listed_tracks(), page.title.clone());
        if surface == LaunchSurface::Album {
            // An album's rows leave out the cover they share, and the player still shows it.
            for song in songs.iter_mut().filter(|song| song.thumbnail.is_none()) {
                song.thumbnail = page.thumbnail.clone();
            }
        }
        if songs.is_empty() || !self.may_change_track() {
            return;
        }
        self.dispatch(
            Command::Launch {
                tracks: songs.iter().map(queued).collect(),
                start,
                kind,
                source_title: Some(title).filter(|title| !title.is_empty()),
                source_key: Some(self.route.clone()),
                shuffle,
            },
            songs,
        );
    }
    /// ShellViewModel.Queue.cs:744 StartStation
    pub fn start_station(&mut self, seed: Track) {
        if self.may_change_track() {
            self.dispatch(
                Command::StartRadio {
                    track: queued(&seed),
                },
                vec![seed],
            );
        }
    }
    /// ShellViewModel.Queue.cs:625 Enqueue
    pub fn enqueue(&mut self, track: Track, next: bool) {
        let song = queued(&track);
        let command = if next {
            Command::PlayNext { track: song }
        } else {
            Command::AddToQueue { track: song }
        };
        self.dispatch(command, vec![track]);
    }
    /// ShellViewModel.Queue.cs:702 MoveAsync. A natural end is the page's own doing and never
    /// falls inside an advertisement, so it is not held back by one.
    pub fn move_track(&mut self, forward: bool, natural: bool, position: f64) {
        if !natural && !self.may_change_track() {
            return;
        }
        let command = match (natural, forward) {
            (true, _) => Command::Ended,
            (_, true) => Command::Next,
            (_, false) => Command::Previous { position },
        };
        self.dispatch(command, Vec::new());
    }
    /// ShellViewModel.Queue.cs:616 JumpTo
    pub fn jump_to(&mut self, entry: u64) {
        if self.may_change_track() {
            self.dispatch(Command::Jump { entry }, Vec::new());
        }
    }
    /// ShellViewModel.Queue.cs:635 RemoveFromQueue
    pub fn remove_from_queue(&mut self, entry: u64) {
        self.dispatch(Command::Remove { entry }, Vec::new());
    }
    /// ShellViewModel.Queue.cs:251 MoveUpNext. `to` is a position in the whole queue.
    pub fn move_in_queue(&mut self, entry: u64, to: usize) {
        let mut entries = self.queue().entries;
        let Some(from) = entries.iter().position(|one| *one == entry) else {
            return;
        };
        let to = to.min(entries.len() - 1);
        if from != to {
            entries.remove(from);
            entries.insert(to, entry);
            self.dispatch(Command::Reorder { entries }, Vec::new());
        }
    }
    /// ShellViewModel.Queue.cs:645 ClearUpcoming
    pub fn clear_upcoming(&mut self, now: f64) {
        self.dispatch(Command::ClearUpcoming { now }, Vec::new());
    }
    /// ShellViewModel.Queue.cs:663 UndoClear
    pub fn undo_clear(&mut self, now: f64) {
        self.dispatch(Command::UndoClear { now }, Vec::new());
    }
    /// ShellViewModel.Queue.cs:675 ToggleShuffle
    pub fn toggle_shuffle(&mut self) {
        self.dispatch(Command::ToggleShuffle, Vec::new());
    }
    /// ShellViewModel.Queue.cs:683 CycleRepeat
    pub fn cycle_repeat(&mut self) {
        self.dispatch(Command::CycleRepeat, Vec::new());
    }
    /// ShellViewModel.Queue.cs:692 SetSleepAtEndOfSong
    pub fn set_sleep_at_end_of_song(&mut self, enabled: bool) {
        self.dispatch(Command::SetSleepAtEnd { enabled }, Vec::new());
    }
    /// ShellViewModel.cs:1185 ReportRefused
    pub fn report_refused(&mut self, track: &Track) {
        self.dispatch(
            Command::Refused {
                video_id: track.video_id.clone(),
            },
            Vec::new(),
        );
        self.orders.push(Order::Say(format!(
            "“{}” isn’t available to play here, so it was skipped.",
            track.title
        )));
    }
    /// ShellViewModel.cs:903 CanChangeTrack
    pub fn can_change_track(&self) -> bool {
        !self.advertisement
    }
    /// ShellViewModel.cs:1644 OpenEntityAsync
    pub fn open_entity(
        &mut self,
        entity: EntityReference,
        title: String,
    ) -> Result<(), Unavailable> {
        self.browse(Place::Entity { entity, title }.key(), Direction::Push)
    }
    /// ShellViewModel.Settings.cs:226 RememberVolume
    pub fn remember_volume(&mut self, volume: f64, muted: bool) {
        self.save(PreferencesPatch {
            volume: Some(volume),
            muted: Some(muted),
            ..Default::default()
        });
    }

    /// The search submitted last; empty before one, and after the field is cleared.
    pub fn search_query(&self) -> &str {
        &self.search_query
    }
    pub fn search_filter(&self) -> SearchFilter {
        self.search_filter.unwrap_or(SearchFilter::All)
    }
    fn on_search(&self) -> bool {
        matches!(
            Place::parse(self.loading().unwrap_or(&self.route)),
            Some(Place::Search { .. } | Place::Route(Route::Search))
        )
    }
    /// ShellViewModel.Search.cs:47 OpenSearchPageAsync
    pub fn open_search_page(&mut self) -> Result<(), Unavailable> {
        if self.on_search() && self.failed().is_none() {
            return Ok(());
        }
        self.search(&self.search_query.clone(), self.search_filter())
    }
    /// ShellViewModel.Search.cs:63 ShowSearchLanding
    pub fn show_search_landing(&mut self) -> Result<(), Unavailable> {
        self.search("", self.search_filter())
    }
    /// ShellViewModel.Search.cs:83 RefilterSearchAsync
    pub fn refilter_search(&mut self, filter: SearchFilter) -> Result<(), Unavailable> {
        if self.search_filter() == filter {
            return Ok(());
        }
        self.search(&self.search_query.clone(), filter)
    }
    /// ShellViewModel.cs:1796 SearchAsync. One search follows another in place, so Back leaves
    /// Search instead of stepping through every query and category tried.
    pub fn search(&mut self, query: &str, filter: SearchFilter) -> Result<(), Unavailable> {
        let direction = if self.on_search() {
            Direction::Replace
        } else {
            Direction::Push
        };
        let query = query.trim().to_owned();
        self.search_filter = Some(filter);
        let place = if query.is_empty() {
            self.search_query.clear();
            Place::Route(Route::Search)
        } else {
            Place::Search { query, filter }
        };
        self.browse(place.key(), direction)
    }

    /// ShellViewModel.cs:1458 LoadRouteAsync
    pub fn load_route(
        &mut self,
        route: String,
        remember_current_route: bool,
        library_section: Option<String>,
    ) -> Result<(), Unavailable> {
        if library_section.is_some() {
            return Err(Unavailable("library"));
        }
        self.browse(
            route,
            if remember_current_route {
                Direction::Push
            } else {
                Direction::Replace
            },
        )
    }

    /// ShellViewModel.cs:1598 GoBackAsync
    pub fn go_back(&mut self) -> Result<(), Unavailable> {
        let route = self.history.last().cloned().ok_or(Unavailable("history"))?;
        self.browse(route, Direction::Back)
    }

    /// ShellViewModel.FeedNavigation.cs:44 CancelPendingNavigationExceptSearch
    pub fn cancel_pending_navigation_except_search(&mut self) -> Result<(), Unavailable> {
        // Search has its own provider. This slot only holds anonymous browse requests.
        self.pending = None;
        Ok(())
    }

    /// ShellViewModel.cs:1064 ReportPlayback
    pub fn report_playback(&mut self, sample: PlaybackState) -> Result<bool, Unavailable> {
        // Only service-acknowledged state reaches this adapter. Filter late UI deliveries.
        if sample.owner != goosic_protocol::Owner::OfficialWebView
            || sample.sample_sequence == 0
            || sample.account_id.as_ref()
                != self
                    .accounts
                    .as_ref()
                    .and_then(|a| a.active_account_id.as_ref())
            || self.player.as_ref().is_some_and(|old| {
                (sample.generation, sample.sample_sequence) <= (old.generation, old.sample_sequence)
            })
        {
            return Ok(false);
        }
        self.player = Some(sample);
        Ok(true)
    }

    /// ShellViewModel.Queue.cs:884 LoadMoreAsync
    pub fn load_more(&mut self) -> Result<(), Unavailable> {
        self.browse(self.route.clone(), Direction::Continue)
    }

    /// ShellViewModel.cs:1971 RetryPageAsync
    pub fn retry_page(&mut self) -> Result<(), Unavailable> {
        self.retry()
    }

    /// ShellViewModel.Account.cs:257 RefreshAccountsAsync
    pub fn refresh_accounts(&mut self) -> Result<(), Unavailable> {
        self.read_snapshot(super::snapshots::Read::Accounts)
    }

    /// ShellViewModel.Settings.cs:167 LoadSettingsAsync
    pub fn load_settings(&mut self) -> Result<(), Unavailable> {
        self.read_snapshot(super::snapshots::Read::Settings)
    }

    pending! {
        "ShellViewModel.Account.cs:347 SignInAsync" => sign_in() -> ();
        "ShellViewModel.Account.cs:423 SwitchAccountAsync" => switch_account(account_id: Option<String>) -> ();
        "ShellViewModel.Account.cs:480 SignOutAsync" => sign_out() -> ();
        "ShellViewModel.Account.cs:564 ShowLibrarySectionAsync" => show_library_section(section: String) -> ();
        "ShellViewModel.Account.cs:830 LoadUserPlaylistsAsync" => load_user_playlists() -> ();
        "ShellViewModel.Account.cs:886 RateAsync" => rate(video_id: Option<String>, title: String, rating: String) -> ();
        "ShellViewModel.Account.cs:908 RatingOf" => rating_of(video_id: Option<String>) -> String;
        "ShellViewModel.Account.cs:912 ToggleNowPlayingRatingAsync" => toggle_now_playing_rating(rating: String) -> ();
        "ShellViewModel.Account.cs:923 AddToPlaylistAsync" => add_to_playlist(playlist: CatalogItem, video_id: Option<String>, title: String) -> ();
        "ShellViewModel.Account.cs:930 RemoveFromPagePlaylistAsync" => remove_from_page_playlist(track: QueueTrack) -> ();
        "ShellViewModel.Account.cs:951 CreatePlaylistAsync" => create_playlist(title: String, privacy: String, video_id: Option<String>) -> Option<String>;
        "ShellViewModel.Account.cs:964 RenamePagePlaylistAsync" => rename_page_playlist(title: String) -> ();
        "ShellViewModel.Account.cs:979 SetPagePlaylistPrivacyAsync" => set_page_playlist_privacy(privacy: String) -> ();
        "ShellViewModel.Account.cs:986 DeletePlaylistAsync" => delete_playlist(playlist_id: String, title: String) -> ();
        "ShellViewModel.Account.cs:1003 SavePlaylistAsync" => save_playlist(playlist_id: String, title: String, saved: bool) -> ();
        "ShellViewModel.Account.cs:1025 FollowArtistAsync" => follow_artist(channel_id: String, name: String, follow: bool) -> ();
        "ShellViewModel.Account.cs:1062 OwnsPlaylist" => owns_playlist(playlist_id: String) -> bool;
        "ShellViewModel.ArtistHero.cs:68 LocalArtworkAsync" => local_artwork(remote: Option<String>) -> Option<String>;
        "ShellViewModel.FeedNavigation.cs:25 KeepCurrentPageOnReselect" => keep_current_page_on_reselect() -> bool;
        "ShellViewModel.Lyrics.cs:171 InstallImportedLyrics" => install_imported_lyrics(document: LyricsDocument, track: QueueTrack) -> ();
        "ShellViewModel.Lyrics.cs:205 IsWellFormed" => is_well_formed(document: LyricsDocument) -> bool;
        "ShellViewModel.PlaylistEditing.cs:41 BeginPlaylistEdit" => begin_playlist_edit() -> ();
        "ShellViewModel.PlaylistEditing.cs:63 EndPlaylistEdit" => end_playlist_edit() -> ();
        "ShellViewModel.PlaylistEditing.cs:82 SelectAllForEdit" => select_all_for_edit(selected: bool) -> ();
        "ShellViewModel.PlaylistEditing.cs:123 RemoveSelectedAsync" => remove_selected() -> ();
        "ShellViewModel.PlaylistEditing.cs:169 MoveSelectedAsync" => move_selected(up: bool) -> ();
        "ShellViewModel.Queue.cs:621 IsQueueEntry" => is_queue_entry(track: QueueTrack) -> bool;
        "ShellViewModel.Queue.cs:632 Enqueue" => enqueue_card(card: CatalogItem, next: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:762 StartStation" => start_station_card(card: CatalogItem) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:829 PlayEntityAsync" => play_entity(kind: String, id: String, shuffle: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:881 ArtworkFileAsync" => artwork_file_for_track(track: QueueTrack) -> Option<String>;
        "ShellViewModel.Queue.cs:979 LinkFor" => link_for(track: QueueTrack) -> String;
        "ShellViewModel.Queue.cs:983 LinkFor" => link_for_card(card: CatalogItem) -> String;
        "ShellViewModel.SavedQueue.cs:72 RestoreSavedQueue" => restore_saved_queue() -> ();
        "ShellViewModel.SavedQueue.cs:126 SaveQueueNow" => save_queue_now() -> ();
        "ShellViewModel.Settings.cs:78 OpenSettingsSection" => open_settings_section(key: Option<String>, title: Option<String>) -> ();
        "ShellViewModel.Settings.cs:153 OpenLibrarySectionAsync" => open_library_section(browse_id: String) -> ();
        "ShellViewModel.Settings.cs:244 SetAutoplayAsync" => set_autoplay(value: bool) -> ();
        "ShellViewModel.Settings.cs:251 SetArtworkBackgroundAsync" => set_artwork_background(value: bool) -> ();
        "ShellViewModel.Settings.cs:257 SetHideExplicitAsync" => set_hide_explicit(value: bool) -> ();
        "ShellViewModel.Settings.cs:263 SetUpdateChannelAsync" => set_update_channel(value: String) -> ();
        "ShellViewModel.Settings.cs:269 SetReduceMotionAsync" => set_reduce_motion(value: bool) -> ();
        "ShellViewModel.Settings.cs:275 SetStartPageAsync" => set_start_page(value: String) -> ();
        "ShellViewModel.Settings.cs:298 ShowSettingsPage" => show_settings_page() -> ();
        "ShellViewModel.Settings.cs:338 LargeArtworkFileAsync" => large_artwork_file(thumbnail: Option<String>) -> Option<String>;
        "ShellViewModel.Settings.cs:354 ArtworkFileAsync" => artwork_file(thumbnail: Option<String>) -> Option<String>;
        "ShellViewModel.Sorting.cs:81 SortTracks" => sort_tracks(key: String) -> ();
        "ShellViewModel.cs:680 AcceptSubstitute" => accept_substitute(requested: String, actual: String, page_title: String) -> bool;
        "ShellViewModel.cs:695 BeginSeek" => begin_seek(target: f64) -> ();
        "ShellViewModel.cs:709 NoteListenerToggle" => note_listener_toggle() -> ();
        "ShellViewModel.cs:737 NoteSystemSleeping" => note_system_sleeping() -> ();
        "ShellViewModel.cs:740 NoteSystemWoke" => note_system_woke() -> ();
        "ShellViewModel.cs:743 NoteListenerPlayback" => note_listener_playback() -> ();
        "ShellViewModel.cs:746 AllowsSystemPlay" => allows_system_play() -> bool;
        "ShellViewModel.cs:921 CanAdjustSound" => can_adjust_sound() -> bool;
        "ShellViewModel.cs:1060 ReportLoading" => report_loading(loading: bool) -> ();
        "ShellViewModel.cs:1202 ConfirmEndedByPage" => confirm_ended_by_page(video_id: String) -> bool;
        "ShellViewModel.cs:1259 LoadLyricsAsync" => load_lyrics(force: bool) -> ();
        "ShellViewModel.cs:1379 ReportStatus" => report_status(message: String) -> ();
        "ShellViewModel.cs:1410 DismissToast" => dismiss_toast() -> ();
        "ShellViewModel.cs:1428 StartAsync" => start() -> ();
        "ShellViewModel.cs:1895 ReportDetail" => report_detail(message: String) -> ();
        "ShellViewModel.cs:2004 RememberEntityThumbnail" => remember_entity_thumbnail(kind: String, id: String, thumbnail: Option<String>) -> ();
    }
}

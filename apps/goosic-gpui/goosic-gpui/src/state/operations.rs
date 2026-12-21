use super::navigation::Direction;
use super::{ShellState, Unavailable};
use goosic_protocol::{CatalogItem, LyricsDocument, PlaybackState};
use goosic_shell_support::queue_engine::{Command, Outcome, QueueTrack};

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
    /// ShellViewModel.Queue.cs:616 JumpTo
    #[must_use]
    pub fn jump_to(&mut self, entry: u64) -> Outcome {
        self.queue.handle(Command::Jump { entry })
    }
    /// ShellViewModel.Queue.cs:635 RemoveFromQueue
    #[must_use]
    pub fn remove_from_queue(&mut self, entry: u64) -> Outcome {
        self.queue.handle(Command::Remove { entry })
    }
    /// ShellViewModel.Queue.cs:645 ClearUpcoming
    #[must_use]
    pub fn clear_upcoming(&mut self, now: f64) -> Outcome {
        self.queue.handle(Command::ClearUpcoming { now })
    }
    /// ShellViewModel.Queue.cs:663 UndoClear
    #[must_use]
    pub fn undo_clear(&mut self, now: f64) -> Outcome {
        self.queue.handle(Command::UndoClear { now })
    }
    /// ShellViewModel.Queue.cs:675 ToggleShuffle
    #[must_use]
    pub fn toggle_shuffle(&mut self) -> Outcome {
        self.queue.handle(Command::ToggleShuffle)
    }
    /// ShellViewModel.Queue.cs:683 CycleRepeat
    #[must_use]
    pub fn cycle_repeat(&mut self) -> Outcome {
        self.queue.handle(Command::CycleRepeat)
    }
    /// ShellViewModel.Queue.cs:692 SetSleepAtEndOfSong
    #[must_use]
    pub fn set_sleep_at_end_of_song(&mut self, enabled: bool) -> Outcome {
        self.queue.handle(Command::SetSleepAtEnd { enabled })
    }
    /// ShellViewModel.cs:1185 ReportRefused
    #[must_use]
    pub fn report_refused(&mut self, video_id: String) -> Outcome {
        self.queue.handle(Command::Refused { video_id })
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
        self.browse(self.route.clone(), Direction::Replace)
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
        "ShellViewModel.Queue.cs:251 MoveUpNext" => move_up_next(entry: QueueTrack, delta: i32) -> bool;
        "ShellViewModel.Queue.cs:596 PlayFromPage" => play_from_page(row: QueueTrack) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:613 PlayFromShelf" => play_from_shelf(card: CatalogItem) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:621 IsQueueEntry" => is_queue_entry(track: QueueTrack) -> bool;
        "ShellViewModel.Queue.cs:625 Enqueue" => enqueue(track: QueueTrack, next: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:632 Enqueue" => enqueue_card(card: CatalogItem, next: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:702 MoveAsync" => move_track(forward: bool, natural: bool) -> Outcome;
        "ShellViewModel.Queue.cs:744 StartStation" => start_station(seed: QueueTrack) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:762 StartStation" => start_station_card(card: CatalogItem) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:829 PlayEntityAsync" => play_entity(kind: String, id: String, shuffle: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:870 PlayPage" => play_page(shuffle: bool) -> Option<QueueTrack>;
        "ShellViewModel.Queue.cs:881 ArtworkFileAsync" => artwork_file_for_track(track: QueueTrack) -> Option<String>;
        "ShellViewModel.Queue.cs:979 LinkFor" => link_for(track: QueueTrack) -> String;
        "ShellViewModel.Queue.cs:983 LinkFor" => link_for_card(card: CatalogItem) -> String;
        "ShellViewModel.SavedQueue.cs:72 RestoreSavedQueue" => restore_saved_queue() -> ();
        "ShellViewModel.SavedQueue.cs:126 SaveQueueNow" => save_queue_now() -> ();
        "ShellViewModel.Search.cs:47 OpenSearchPageAsync" => open_search_page(remember: bool) -> ();
        "ShellViewModel.Search.cs:63 ShowSearchLanding" => show_search_landing(remember: bool) -> ();
        "ShellViewModel.Search.cs:83 RefilterSearchAsync" => refilter_search(filter: String) -> ();
        "ShellViewModel.Settings.cs:78 OpenSettingsSection" => open_settings_section(key: Option<String>, title: Option<String>) -> ();
        "ShellViewModel.Settings.cs:153 OpenLibrarySectionAsync" => open_library_section(browse_id: String) -> ();
        "ShellViewModel.Settings.cs:226 RememberVolume" => remember_volume(volume: f64, muted: bool) -> ();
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
        "ShellViewModel.cs:903 CanChangeTrack" => can_change_track() -> bool;
        "ShellViewModel.cs:921 CanAdjustSound" => can_adjust_sound() -> bool;
        "ShellViewModel.cs:1060 ReportLoading" => report_loading(loading: bool) -> ();
        "ShellViewModel.cs:1202 ConfirmEndedByPage" => confirm_ended_by_page(video_id: String) -> bool;
        "ShellViewModel.cs:1259 LoadLyricsAsync" => load_lyrics(force: bool) -> ();
        "ShellViewModel.cs:1379 ReportStatus" => report_status(message: String) -> ();
        "ShellViewModel.cs:1410 DismissToast" => dismiss_toast() -> ();
        "ShellViewModel.cs:1428 StartAsync" => start() -> ();
        "ShellViewModel.cs:1644 OpenEntityAsync" => open_entity(kind: String, id: String, title: String, remember: bool) -> ();
        "ShellViewModel.cs:1796 SearchAsync" => search(query: String, filter: String, remember: bool, update_input: bool) -> ();
        "ShellViewModel.cs:1895 ReportDetail" => report_detail(message: String) -> ();
        "ShellViewModel.cs:2004 RememberEntityThumbnail" => remember_entity_thumbnail(kind: String, id: String, thumbnail: Option<String>) -> ();
    }
}

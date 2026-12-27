use super::navigation::Direction;
use super::place::Section;
use super::playing::{queued, Order};
use super::{PageRow, Place, ShellState, Unavailable};
use goosic_protocol::{PlaybackState, PreferencesPatch};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::queue_engine::{
    launch_kind_for, Command, LaunchKind, LaunchSurface, PinnedShuffleDraft,
};

impl ShellState {
    /// ShellViewModel.Queue.cs:596 PlayFromPage. `index` is the row's place among the page's songs.
    pub fn play_from_page(&mut self, index: usize) {
        self.launch(Some(index), launch_kind_for(self.surface()), None);
    }
    /// The same for a row that may have moved since it was chosen.
    pub fn play_row(&mut self, row: &PageRow) {
        match self.shown_row(row) {
            Some(index) => self.play_from_page(index),
            None => self.say_moved(row),
        }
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
        let title = page.title.clone();
        let mut songs: Vec<Track> = self.rows().into_iter().map(|(_, song)| song).collect();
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
        // With no current song this command starts playback; an ordinary queue edit does not.
        if self.queue_controls().current.is_none() && !self.may_change_track() {
            return;
        }
        let song = queued(&track);
        let command = if next {
            Command::PlayNext { track: song }
        } else {
            Command::AddToQueue { track: song }
        };
        self.dispatch(command, vec![track]);
    }
    /// A whole list after the playing song, in its own order.
    pub fn enqueue_next(&mut self, tracks: Vec<Track>) {
        let count = tracks.len();
        let said = self.orders.len();
        for track in tracks.into_iter().rev() {
            self.enqueue(track, true);
        }
        // One sentence for the list, not one for each of its songs.
        let mut at = 0;
        self.orders.retain(|order| {
            at += 1;
            at <= said || !matches!(order, Order::Say(_))
        });
        let count = goosic_shell_support::player_text::song_count(count, false);
        self.say(format!("Playing {count} next."));
    }
    /// ShellViewModel.Queue.cs:702 MoveAsync. A natural end is the page's own doing and never
    /// falls inside an advertisement, so it is not held back by one.
    pub fn move_track(&mut self, forward: bool, natural: bool, position: f64) {
        if !natural && !self.may_change_track() {
            return;
        }
        if natural {
            self.heard_through();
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
    /// Apply a reviewed one-shot order without restarting the playing song.
    pub fn apply_pinned_shuffle(&mut self, draft: &PinnedShuffleDraft) -> bool {
        if !self.changing_account() {
            if let Some(entries) = draft.reorder_for(&self.queue()) {
                self.dispatch(Command::Reorder { entries }, Vec::new());
                self.say("Shuffled the unpinned songs.");
                return true;
            }
        }
        self.say("The queue changed. Make a new shuffle preview.");
        false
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
        self.set(PreferencesPatch {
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
            self.pending_search_direction()
                .unwrap_or(Direction::Replace)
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
        let route = match library_section {
            Some(section) => {
                let section = Section::from_label(&section).ok_or(Unavailable("library"))?;
                Place::Library(section).key()
            }
            None => route,
        };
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
        self.cancel_deferred_play();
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

    /// Where a song is on YouTube Music. ShellViewModel.Queue.cs:979 LinkFor
    pub fn link_for(track: &Track) -> String {
        format!("https://music.youtube.com/watch?v={}", track.video_id)
    }

    /// Nothing for a mood or genre, whose id is the service's own packing and names no page.
    /// ShellViewModel.Queue.cs:983 LinkFor
    pub fn link_for_entity(entity: &EntityReference) -> Option<String> {
        const SITE: &str = "https://music.youtube.com";
        match entity {
            EntityReference::Album(id) | EntityReference::Artist(id) => {
                Some(format!("{SITE}/browse/{id}"))
            }
            EntityReference::Playlist(id) => {
                let id = super::place::bare_playlist(id);
                Some(format!("{SITE}/playlist?list={id}"))
            }
            EntityReference::Category(_) => None,
        }
    }
}

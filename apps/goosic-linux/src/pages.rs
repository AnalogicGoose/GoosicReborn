//! What the shell shows, decided without GTK.
//!
//! Which page is on screen, which catalog request it needs, and what its load state turns into row
//! by row need no widget, so they live here where a test can reach them. The GTK half only draws
//! the rows it is handed. The catalog conversions themselves come from `goosic-shell-support`, so
//! every shell turns a page into the same rows.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::SystemTime;

use goosic_protocol::{
    AccountSummary, ArtistHeader, CatalogPage, RequestPayload, ResponseEnvelope,
};
use goosic_shell_support::catalog::{
    detail_subtitle, failure_text, Card, CardAction, PageView, Track,
};
use goosic_shell_support::lyrics::duration_seconds;
use goosic_shell_support::navigation::{CatalogKey, EntityReference, Route, SearchFilter, Theme};
use goosic_shell_support::player_text;
use goosic_shell_support::queue_engine::LaunchSurface;
use goosic_shell_support::TransportError;

use crate::page_cache::{self, Verdict};

/// Where one catalog page stands.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadState {
    Idle,
    Loading,
    Loaded(Box<PageView>),
    Failed { code: String, message: String },
}

static IDLE: LoadState = LoadState::Idle;

/// What the shell knows that some screens show — the connection, stored preferences, the account.
/// It is handed in, so those screens are decided here without GTK like the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct ShellFacts {
    pub connected: bool,
    pub theme: Theme,
    pub legacy_imported: bool,
    pub legacy_available: bool,
    /// The name of the account playback runs under, or `None` for the guest.
    pub account: Option<String>,
    pub accounts: Vec<AccountSummary>,
    pub active_account_id: Option<String>,
    /// A sign-in, switch or removal is in flight; nothing else about accounts may start.
    pub account_busy: bool,
    pub hide_explicit: bool,
    pub start_page: String,
    pub reduce_motion: bool,
    pub artwork_background: bool,
    pub discord_status: bool,
    /// A quiet notification when the song changes while Goosic is in the background.
    pub now_playing_notifications: bool,
    /// Whether Goosic starts quietly at sign-in; `None` when this copy cannot, as a build run from
    /// its source tree cannot.
    pub launch_at_login: Option<bool>,
    /// Why the last change to Launch at login did not take.
    pub launch_at_login_error: Option<String>,
    pub debug_mode: bool,
    pub autoplay: bool,
    pub shuffle: bool,
    pub update_status: crate::updater::UpdateStatus,
    /// Which releases the updater offers, as on the Mac and Windows.
    pub update_channel: goosic_shell_support::updates::UpdateChannel,
    /// The list now playing, by its launch key, and whether it is paused. A page whose own list
    /// it is offers Pause and Resume on its Play button instead of starting over.
    pub playing_from: Option<(String, bool)>,
}

impl Default for ShellFacts {
    fn default() -> Self {
        ShellFacts {
            connected: false,
            theme: Theme::System,
            legacy_imported: false,
            legacy_available: false,
            account: None,
            accounts: Vec::new(),
            active_account_id: None,
            account_busy: false,
            hide_explicit: false,
            start_page: "home".into(),
            reduce_motion: false,
            artwork_background: true,
            discord_status: false,
            now_playing_notifications: false,
            launch_at_login: None,
            launch_at_login_error: None,
            debug_mode: false,
            autoplay: true,
            shuffle: false,
            update_status: crate::updater::UpdateStatus::Idle,
            update_channel: goosic_shell_support::updates::UpdateChannel::Stable,
            playing_from: None,
        }
    }
}

/// One row of a screen, in the order it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum PageRow {
    /// Scroll-content clearance for floating chrome, supplied by the native layout.
    Clearance(i32),
    Back,
    Header {
        title: String,
        subtitle: String,
    },
    /// macOS-style album/playlist collection header with cover, metadata, Shuffle and Play.
    CollectionHeader {
        title: String,
        subtitle: String,
        kind: String,
        thumbnail: Option<String>,
        tracks: Rc<[Track]>,
        playlist_id: Option<String>,
        /// More of the list is still to come, so its count must not read as complete.
        has_more: bool,
        /// The order a playlist is shown in; `None` where sorting is not offered.
        sort: Option<TrackSort>,
        /// `Some(paused)` while this page's own list is playing.
        playing_here: Option<bool>,
        /// What pinning this album or playlist to the sidebar keeps.
        pin: Option<crate::sidebar_prefs::Pin>,
    },
    /// macOS-style artist page hero with edge-to-edge banner/portrait, audience and round actions.
    ArtistHero {
        artist_id: String,
        name: String,
        header: Box<ArtistHeader>,
        tracks: Rc<[Track]>,
        /// `Some(paused)` while this page's own list is playing.
        playing_here: Option<bool>,
    },
    /// Recently searched queries on the Search landing page, with a Clear button.
    RecentSearches(Vec<String>),
    /// macOS Search landing page: colorful Browse category destination cards.
    SearchBrowse,
    LibrarySections(LibrarySection),
    LibraryActions,
    PlaylistActions(String),
    Loading {
        subject: String,
    },
    Failure {
        title: String,
        detail: String,
    },
    Empty {
        title: String,
        message: String,
    },
    NotLoaded {
        subject: String,
    },
    /// Plays a whole list from its first track.
    PlayAll(Rc<[Track]>),
    /// A track, and the list it belongs to: playing it queues its neighbours too.
    Track {
        track: Box<Track>,
        context: Rc<[Track]>,
        /// A playlist gathers songs from many albums, so its rows name the album in a column.
        album_column: bool,
        /// An album's song shows its place on the album in place of its artwork, as on the Mac.
        numbered: bool,
    },
    ShelfTitle(String),
    /// Four compact song rows per horizontal column, matching macOS Quick picks.
    TrackShelf(Rc<[Track]>),
    /// A titled horizontal card carousel with leading/trailing scroll chevrons.
    CardShelf {
        title: String,
        cards: Vec<Card>,
    },
    Cards(Vec<Card>),
    /// A library page's cards in one grid that wraps to the width and scrolls down, however many
    /// parts it arrived in, as macOS `NativeMacCardGrid` lays out a library.
    CardGrid(Vec<Card>),
    /// The service clamped the page to fit one protocol frame, and the screen has to say so.
    Truncated,
    /// An artist's top songs show a few of them; this opens the playlist that holds every one.
    ShowAll(String),
    /// The settings screen's sections.
    Settings(ShellFacts),
    /// The end of a page that continues upstream.
    More(MoreRow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySection {
    Playlists,
    Songs,
    Albums,
    Artists,
}

impl LibrarySection {
    pub const ALL: [Self; 4] = [Self::Playlists, Self::Songs, Self::Albums, Self::Artists];

    pub fn title(self) -> &'static str {
        match self {
            Self::Playlists => "Playlists",
            Self::Songs => "Songs",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
        }
    }

    pub fn browse_id(self) -> &'static str {
        match self {
            Self::Playlists => "FEmusic_liked_playlists",
            Self::Songs => "VLLM",
            Self::Albums => "FEmusic_liked_albums",
            Self::Artists => "FEmusic_library_corpus_track_artists",
        }
    }

    pub fn shape(self) -> &'static str {
        if self == Self::Songs {
            "tracks"
        } else {
            "shelves"
        }
    }
}

/// The row at the end of a page that continues.
#[derive(Debug, Clone, PartialEq)]
pub enum MoreRow {
    Available,
    Loading,
    Failed(String),
}

/// Where a page's next part stands. Only a page the service returned a cursor for has one.
#[derive(Debug, Clone, PartialEq)]
enum More {
    Available(String),
    Loading(String),
    Failed { cursor: String, message: String },
}

/// The shell's navigation, and the catalog pages it has loaded.
///
/// Pages are kept per key, so a slow answer lands on its own key and is simply not shown if the
/// user has moved on, rather than replacing the screen they are looking at.
#[derive(Debug)]
pub struct Browser {
    route: Route,
    detail: Option<EntityReference>,
    submitted_query: String,
    recent_searches: Vec<String>,
    track_find: String,
    track_sort: TrackSort,
    filter: SearchFilter,
    library_section: LibrarySection,
    pages: HashMap<CatalogKey, LoadState>,
    more: HashMap<CatalogKey, More>,
    /// When each loaded page's content was fetched, from this run or a saved copy.
    saved_at: HashMap<CatalogKey, SystemTime>,
    /// Loaded pages being asked for again behind the copy on screen.
    refreshing: HashSet<CatalogKey>,
}

impl Default for Browser {
    fn default() -> Self {
        Self::new()
    }
}

impl Browser {
    pub fn new() -> Self {
        Self {
            route: Route::Home,
            detail: None,
            submitted_query: String::new(),
            recent_searches: Vec::new(),
            track_find: String::new(),
            track_sort: TrackSort::Custom,
            filter: SearchFilter::All,
            library_section: LibrarySection::Playlists,
            pages: HashMap::new(),
            more: HashMap::new(),
            saved_at: HashMap::new(),
            refreshing: HashSet::new(),
        }
    }

    pub fn route(&self) -> Route {
        self.route
    }

    pub fn navigate(&mut self, route: Route) {
        self.route = route;
        self.detail = None;
        self.track_find.clear();
        self.track_sort = TrackSort::Custom;
    }

    pub fn open(&mut self, entity: EntityReference) {
        self.detail = Some(entity);
        self.track_find.clear();
        self.track_sort = TrackSort::Custom;
    }

    /// The album, playlist or artist open over the route, if any.
    pub fn detail(&self) -> Option<&EntityReference> {
        self.detail.as_ref()
    }

    pub fn back(&mut self) {
        self.detail = None;
        self.track_find.clear();
        self.track_sort = TrackSort::Custom;
    }

    pub fn set_track_find(&mut self, query: &str) {
        self.track_find = query.trim().to_owned();
    }

    /// Shows the open playlist in `order`. Nothing is written back to the playlist.
    pub fn set_track_sort(&mut self, order: TrackSort) {
        self.track_sort = order;
    }

    /// Sorting is offered on lists of songs someone put together, as on the Mac and Windows.
    pub fn can_sort_tracks(&self) -> bool {
        matches!(self.detail, Some(EntityReference::Playlist(_)))
    }

    pub fn clear_recent_searches(&mut self) {
        self.recent_searches.clear();
    }

    pub fn can_find_tracks(&self) -> bool {
        matches!(
            self.detail,
            Some(EntityReference::Album(_) | EntityReference::Playlist(_))
        ) || (self.detail.is_none()
            && self.route == Route::Library
            && self.library_section == LibrarySection::Songs)
    }

    /// Records the query to search for. An empty one clears the results rather than searching
    /// for nothing, and returns false.
    pub fn submit_search(&mut self, text: &str) -> bool {
        self.submitted_query = text.trim().to_owned();
        if !self.submitted_query.is_empty() {
            let query = self.submitted_query.clone();
            self.recent_searches
                .retain(|existing| !existing.eq_ignore_ascii_case(&query));
            self.recent_searches.insert(0, query);
            self.recent_searches.truncate(8);
            true
        } else {
            false
        }
    }

    /// Each filter is its own upstream query, so switching tabs is a new page rather than a
    /// narrowing of the last one. Returns false when the filter did not change.
    pub fn select_filter(&mut self, filter: SearchFilter) -> bool {
        if self.filter == filter {
            return false;
        }
        self.filter = filter;
        true
    }

    pub fn library_section(&self) -> LibrarySection {
        self.library_section
    }

    pub fn select_library_section(&mut self, section: LibrarySection) -> bool {
        if self.library_section == section {
            return false;
        }
        self.library_section = section;
        let key = CatalogKey::Route(Route::Library);
        self.pages.remove(&key);
        self.more.remove(&key);
        self.saved_at.remove(&key);
        self.refreshing.remove(&key);
        true
    }

    pub fn clear_account_pages(&mut self) {
        self.pages.remove(&CatalogKey::Route(Route::Home));
        self.pages.remove(&CatalogKey::Route(Route::Library));
        self.pages
            .retain(|key, _| !matches!(key, CatalogKey::Playlist(_) | CatalogKey::Album(_)));
        self.more.clear();
        self.refreshing.clear();
        let pages = &self.pages;
        self.saved_at.retain(|key, _| pages.contains_key(key));
    }

    pub fn cancel_loading(&mut self) {
        self.pages
            .retain(|_, state| !matches!(state, LoadState::Loading));
        self.refreshing.clear();
        for more in self.more.values_mut() {
            if let More::Loading(cursor) = more {
                *more = More::Available(cursor.clone());
            }
        }
    }

    /// The page the screen is showing, if it shows one.
    pub fn current_key(&self) -> Option<CatalogKey> {
        if let Some(entity) = &self.detail {
            return Some(CatalogKey::entity(entity));
        }
        match self.route {
            Route::Search => (!self.submitted_query.is_empty()).then(|| CatalogKey::Search {
                query: self.submitted_query.clone(),
                filter: self.filter,
            }),
            Route::Library => Some(CatalogKey::Route(Route::Library)),
            route => route.catalog_route().map(|_| CatalogKey::Route(route)),
        }
    }

    /// Where a song chosen on the screen now was chosen, which decides whether it plays the
    /// list in order or starts a station.
    pub fn launch_surface(&self) -> LaunchSurface {
        match &self.detail {
            Some(EntityReference::Album(_)) => LaunchSurface::Album,
            Some(EntityReference::Playlist(id)) if is_liked_music(id) => LaunchSurface::LikedMusic,
            Some(EntityReference::Playlist(_)) => LaunchSurface::Playlist,
            Some(EntityReference::Artist(_)) => LaunchSurface::Artist,
            Some(EntityReference::Category(_)) => LaunchSurface::Shelf,
            None => match self.route {
                Route::Search => LaunchSurface::Search,
                Route::Library if self.library_section == LibrarySection::Songs => {
                    LaunchSurface::LikedMusic
                }
                _ => LaunchSurface::Shelf,
            },
        }
    }

    /// `Some(paused)` when the list playing now is the one this page queued, as the Mac's
    /// `isPlayingFrom` decides it.
    fn playing_here(&self, facts: &ShellFacts) -> Option<bool> {
        let (key, paused) = facts.playing_from.as_ref()?;
        (self.launch_source().1.as_ref() == Some(key)).then_some(*paused)
    }

    /// The list a song plays from, as Up Next names it, and a key for the list itself.
    pub fn launch_source(&self) -> (Option<String>, Option<String>) {
        if self.launch_surface() == LaunchSurface::LikedMusic {
            return (Some("Liked Music".to_owned()), Some("liked".to_owned()));
        }
        let key = match &self.detail {
            Some(EntityReference::Album(id)) => format!("album:{id}"),
            Some(EntityReference::Playlist(id)) => format!("playlist:{id}"),
            Some(EntityReference::Artist(id)) => format!("artist:{id}"),
            _ => return (None, None),
        };
        let title = self
            .current_key()
            .and_then(|current| match self.state(&current) {
                LoadState::Loaded(page) if !page.title.is_empty() => Some(page.title.clone()),
                _ => None,
            });
        (title, Some(key))
    }

    pub fn state(&self, key: &CatalogKey) -> &LoadState {
        self.pages.get(key).unwrap_or(&IDLE)
    }

    /// Shows a saved copy of `key` while nothing of this run's is on screen for it.
    pub fn show_saved(&mut self, key: &CatalogKey, page: &CatalogPage, saved_at: SystemTime) {
        if matches!(self.state(key), LoadState::Loading | LoadState::Loaded(_)) {
            return;
        }
        self.more.remove(key);
        self.pages.insert(
            key.clone(),
            LoadState::Loaded(Box::new(PageView::from_wire(page))),
        );
        self.saved_at.insert(key.clone(), saved_at);
    }

    /// Whether the loaded page `key` is old enough to be asked for again behind the user.
    pub fn refresh_due(&self, key: &CatalogKey, now: SystemTime) -> bool {
        matches!(self.state(key), LoadState::Loaded(_))
            && !self.refreshing.contains(key)
            && page_cache::verdict(
                self.saved_at.get(key).copied(),
                now,
                page_cache::lifetime(key),
            ) == Verdict::ServeAndRevalidate
    }

    /// Whether `key` needs asking for: `Some(true)` to load it in front of the user, `Some(false)`
    /// to refresh the page already on screen behind them, `None` to leave it.
    fn wants(&mut self, key: &CatalogKey, force: bool) -> Option<bool> {
        match self.state(key) {
            LoadState::Loading if !force => None,
            LoadState::Loaded(_) if !force => {
                if self.refresh_due(key, SystemTime::now()) {
                    self.refreshing.insert(key.clone());
                    Some(false)
                } else {
                    None
                }
            }
            _ => Some(true),
        }
    }

    /// The request `key` needs — marking it as loading unless a loaded page is being refreshed
    /// behind the user — or `None` when it is already loading or fresh and this is not a retry.
    pub fn begin(
        &mut self,
        key: &CatalogKey,
        force: bool,
    ) -> Option<(&'static str, RequestPayload)> {
        let request = request_for(key)?;
        if self.wants(key, force)? {
            self.refreshing.remove(key);
            self.pages.insert(key.clone(), LoadState::Loading);
        }
        Some(request)
    }

    pub fn begin_personal(&mut self, key: &CatalogKey, force: bool) -> bool {
        match self.wants(key, force) {
            None => false,
            Some(false) => true,
            Some(true) => {
                self.refreshing.remove(key);
                self.more.remove(key);
                self.pages.insert(key.clone(), LoadState::Loading);
                true
            }
        }
    }

    /// Settles a refresh behind the user: `true` when it is settled here, either because the
    /// answer matches the page on screen or because it failed and the page on screen stands.
    fn settle_refresh(&mut self, key: &CatalogKey, answer: Option<&CatalogPage>) -> bool {
        if !self.refreshing.remove(key) {
            return false;
        }
        let unchanged = match self.state(key) {
            LoadState::Loaded(shown) => answer.map(|page| **shown == PageView::from_wire(page)),
            _ => return false,
        };
        match (unchanged, answer) {
            (Some(true), Some(page)) => {
                self.saved_at.insert(key.clone(), SystemTime::now());
                if !matches!(self.more.get(key), Some(More::Loading(_))) {
                    self.set_cursor(key, page.next_cursor.clone());
                }
                true
            }
            // The copy on screen is still worth looking at.
            (None, _) => true,
            _ => false,
        }
    }

    pub fn finish_personal(&mut self, key: CatalogKey, result: Result<CatalogPage, String>) {
        if self.settle_refresh(&key, result.as_ref().ok()) {
            return;
        }
        let state = match result {
            Ok(page) => {
                self.saved_at.insert(key.clone(), SystemTime::now());
                self.set_cursor(&key, page.next_cursor.clone());
                LoadState::Loaded(Box::new(PageView::from_wire(&page)))
            }
            Err(message) => LoadState::Failed {
                code: "accountUnavailable".to_owned(),
                message,
            },
        };
        self.pages.insert(key, state);
    }

    pub fn finish_more_personal(
        &mut self,
        key: CatalogKey,
        cursor: &str,
        result: Result<CatalogPage, String>,
    ) {
        if self.more.get(&key) != Some(&More::Loading(cursor.to_owned())) {
            return;
        }
        match result {
            Ok(page) => {
                self.set_cursor(&key, page.next_cursor.clone());
                let next = PageView::from_wire(&page);
                if let Some(LoadState::Loaded(loaded)) = self.pages.get_mut(&key) {
                    loaded.tracks.extend(next.tracks);
                    loaded.shelves.extend(next.shelves);
                    loaded.truncated |= next.truncated;
                }
            }
            Err(message) => {
                self.more.insert(
                    key,
                    More::Failed {
                        cursor: cursor.to_owned(),
                        message,
                    },
                );
            }
        }
    }

    /// Stores the service's answer for `key`, whichever page is on screen now.
    pub fn finish(&mut self, key: CatalogKey, result: Result<ResponseEnvelope, TransportError>) {
        let answer = result
            .as_ref()
            .ok()
            .and_then(|response| response.payload.as_ref())
            .and_then(|payload| payload.catalog.as_ref());
        if self.settle_refresh(&key, answer) {
            return;
        }
        let state = match result {
            Ok(response) => match response.payload.and_then(|payload| payload.catalog) {
                Some(page) => {
                    self.saved_at.insert(key.clone(), SystemTime::now());
                    self.set_cursor(&key, page.next_cursor.clone());
                    LoadState::Loaded(Box::new(PageView::from_wire(&page)))
                }
                None => LoadState::Failed {
                    code: "invalidResponse".to_owned(),
                    message: "The service answered without a catalog page.".to_owned(),
                },
            },
            Err(error) => {
                let (code, message) = error.describe();
                LoadState::Failed { code, message }
            }
        };
        self.pages.insert(key, state);
    }

    /// Marks `key` as unreachable because there is no service to ask.
    pub fn fail_offline(&mut self, key: CatalogKey) {
        self.pages.insert(
            key,
            LoadState::Failed {
                code: "offline".to_owned(),
                message: "Connect to the Rust service to load the catalog.".to_owned(),
            },
        );
    }

    pub fn shows_search_bar(&self) -> bool {
        self.detail.is_none() && self.route == Route::Search
    }

    /// The continuation the page `key` needs next — the cursor being followed and the payload for
    /// `catalog.continue` — marked as loading. `None` when the page is not loaded, has no next part,
    /// or is already fetching it.
    pub fn begin_more(&mut self, key: &CatalogKey) -> Option<(String, RequestPayload)> {
        if !matches!(self.state(key), LoadState::Loaded(_)) {
            return None;
        }
        let cursor = match self.more.get(key)? {
            More::Available(cursor) | More::Failed { cursor, .. } => cursor.clone(),
            More::Loading(_) => return None,
        };
        self.more.insert(key.clone(), More::Loading(cursor.clone()));
        let payload = RequestPayload {
            continuation: Some(cursor.clone()),
            ..Default::default()
        };
        Some((cursor, payload))
    }

    /// Appends the next part of `key` to what is already loaded. An answer for a cursor the page is
    /// no longer following is dropped, so a slow continuation cannot land twice or out of order.
    pub fn finish_more(
        &mut self,
        key: CatalogKey,
        cursor: &str,
        result: Result<ResponseEnvelope, TransportError>,
    ) {
        if self.more.get(&key) != Some(&More::Loading(cursor.to_owned())) {
            return;
        }
        match result {
            Ok(response) => {
                let Some(page) = response.payload.and_then(|payload| payload.catalog) else {
                    self.more.insert(
                        key,
                        More::Failed {
                            cursor: cursor.to_owned(),
                            message: "The service answered without a catalog page.".to_owned(),
                        },
                    );
                    return;
                };
                self.set_cursor(&key, page.next_cursor.clone());
                let next = PageView::from_wire(&page);
                if let Some(LoadState::Loaded(loaded)) = self.pages.get_mut(&key) {
                    loaded.tracks.extend(next.tracks);
                    loaded.shelves.extend(next.shelves);
                    loaded.truncated |= next.truncated;
                }
            }
            Err(error) => {
                let (code, message) = error.describe();
                // Upstream answers the end of a feed with an empty page, which is not a failure.
                if code == "catalogEmpty" {
                    self.more.remove(&key);
                } else {
                    self.more.insert(
                        key,
                        More::Failed {
                            cursor: cursor.to_owned(),
                            message,
                        },
                    );
                }
            }
        }
    }

    fn set_cursor(&mut self, key: &CatalogKey, cursor: Option<String>) {
        match cursor.filter(|cursor| !cursor.trim().is_empty()) {
            Some(cursor) => {
                self.more.insert(key.clone(), More::Available(cursor));
            }
            None => {
                self.more.remove(key);
            }
        }
    }

    /// Everything the screen draws, top to bottom.
    pub fn rows(&self, facts: &ShellFacts) -> Vec<PageRow> {
        let mut rows = self.screen_rows(facts);
        let key = self.current_key();
        let more = key
            .as_ref()
            .filter(|key| matches!(self.state(key), LoadState::Loaded(_)))
            .and_then(|key| self.more.get(key));
        if more.is_some() {
            for row in &mut rows {
                if let PageRow::CollectionHeader { has_more, .. } = row {
                    *has_more = true;
                }
            }
        }
        rows.extend(more.map(|more| {
            PageRow::More(match more {
                More::Available(_) => MoreRow::Available,
                More::Loading(_) => MoreRow::Loading,
                More::Failed { message, .. } => MoreRow::Failed(message.clone()),
            })
        }));
        if facts.hide_explicit {
            rows = rows.into_iter().filter_map(without_explicit).collect();
        }
        if !self.track_find.is_empty() && self.can_find_tracks() {
            let needle = self.track_find.to_lowercase();
            rows.retain(|row| match row {
                PageRow::Track { track, .. } => {
                    track.title.to_lowercase().contains(&needle)
                        || track.artist.to_lowercase().contains(&needle)
                        || track.album.to_lowercase().contains(&needle)
                }
                _ => true,
            });
        }
        if self.can_sort_tracks() {
            rows = arrange_playlist(rows, self.track_sort);
        }
        rows
    }

    fn screen_rows(&self, facts: &ShellFacts) -> Vec<PageRow> {
        if let Some(entity) = &self.detail {
            return self.detail_rows(entity, facts);
        }
        let title = route_title(self.route);
        let mut rows = if self.route == Route::Search && self.current_key().is_none() {
            Vec::new()
        } else {
            vec![PageRow::Header {
                title: title.to_owned(),
                subtitle: route_subtitle(self.route).to_owned(),
            }]
        };
        match self.route {
            Route::Search => match self.current_key() {
                Some(key) => rows.extend(body_rows(
                    self.state(&key),
                    &format!("“{}”", self.submitted_query),
                )),
                None => {
                    if !self.recent_searches.is_empty() {
                        rows.push(PageRow::RecentSearches(self.recent_searches.clone()));
                    }
                    rows.push(PageRow::SearchBrowse);
                }
            },
            Route::Settings => rows.push(PageRow::Settings(facts.clone())),
            Route::Library => match facts.account {
                None => rows.push(PageRow::Empty {
                    title: "Not connected to an account".to_owned(),
                    message: "Sign in from the account menu to load your playlists, liked \
                              songs, albums, and artists."
                        .to_owned(),
                }),
                Some(_) => {
                    rows.push(PageRow::LibrarySections(self.library_section));
                    if self.library_section == LibrarySection::Playlists {
                        rows.push(PageRow::LibraryActions);
                    }
                    rows.extend(library_grid(body_rows(
                        self.state(&CatalogKey::Route(Route::Library)),
                        self.library_section.title(),
                    )));
                }
            },
            route if route.catalog_route().is_some() => {
                rows.extend(body_rows(
                    self.state(&CatalogKey::Route(route)),
                    &title.to_lowercase(),
                ));
            }
            _ => rows.push(PageRow::Empty {
                title: "Nothing to show".to_owned(),
                message: "This page has nothing to show yet.".to_owned(),
            }),
        }
        rows
    }

    fn detail_rows(&self, entity: &EntityReference, facts: &ShellFacts) -> Vec<PageRow> {
        let state = self.state(&CatalogKey::entity(entity));
        let kind = entity.kind_label();
        let mut rows = vec![PageRow::Back];
        let playing_here = self.playing_here(facts);
        match state {
            LoadState::Loaded(page) => {
                let tracks: Rc<[Track]> = page.listed_tracks().into();
                if let EntityReference::Artist(artist_id) = entity {
                    if let Some(artist) = &page.artist {
                        rows.push(PageRow::ArtistHero {
                            artist_id: artist_id.clone(),
                            name: page.title.clone(),
                            header: Box::new(artist.clone()),
                            tracks: tracks.clone(),
                            playing_here,
                        });
                    } else {
                        rows.push(PageRow::Header {
                            title: page.title.clone(),
                            subtitle: detail_subtitle(kind, &page.subtitle),
                        });
                    }
                    if !tracks.is_empty() {
                        rows.push(PageRow::ShelfTitle("Top Songs".to_owned()));
                    }
                } else if matches!(
                    entity,
                    EntityReference::Album(_) | EntityReference::Playlist(_)
                ) {
                    let cover = tracks
                        .first()
                        .and_then(|t| t.thumbnail.clone())
                        .or_else(|| {
                            page.shelves
                                .first()
                                .and_then(|s| s.cards.first())
                                .and_then(|c| c.thumbnail.clone())
                        });
                    let playlist_id = match (entity, &facts.account) {
                        (EntityReference::Playlist(id), Some(_)) => Some(id.clone()),
                        _ => None,
                    };
                    let pin = match entity {
                        EntityReference::Album(id) => Some(("album", id)),
                        EntityReference::Playlist(id) => Some(("playlist", id)),
                        _ => None,
                    }
                    .map(|(pin_kind, id)| crate::sidebar_prefs::Pin {
                        kind: pin_kind.to_owned(),
                        id: id.clone(),
                        title: page.title.clone(),
                        subtitle: page.subtitle.clone(),
                        thumbnail: cover.clone(),
                    });
                    rows.push(PageRow::CollectionHeader {
                        title: page.title.clone(),
                        subtitle: detail_subtitle(kind, &page.subtitle),
                        kind: kind.to_owned(),
                        thumbnail: cover,
                        tracks: tracks.clone(),
                        playlist_id,
                        has_more: false,
                        sort: None,
                        playing_here,
                        pin,
                    });
                } else {
                    rows.push(PageRow::Header {
                        title: page.title.clone(),
                        subtitle: detail_subtitle(kind, &page.subtitle),
                    });
                }
            }
            _ => {
                rows.push(PageRow::Header {
                    title: kind.to_owned(),
                    subtitle: String::new(),
                });
                if let (EntityReference::Playlist(id), Some(_)) = (entity, &facts.account) {
                    rows.push(PageRow::PlaylistActions(id.clone()));
                }
            }
        }
        let body = body_rows(state, &format!("this {}", kind.to_lowercase()));
        let album = matches!(entity, EntityReference::Album(_));
        rows.extend(body.into_iter().map(|row| match row {
            PageRow::Track {
                track,
                context,
                album_column,
                ..
            } if album => PageRow::Track {
                track,
                context,
                album_column,
                numbered: true,
            },
            row => row,
        }));
        rows
    }
}

/// The command and payload that load `key`, or `None` for a route no catalog read can answer.
///
/// This is the same for every shell and belongs in `goosic-shell-support`; it lives here until the
/// next shared change carries it there.
pub fn request_for(key: &CatalogKey) -> Option<(&'static str, RequestPayload)> {
    let entity = |command, id: &String| {
        (
            command,
            RequestPayload {
                catalog_id: Some(id.clone()),
                ..Default::default()
            },
        )
    };
    Some(match key {
        // The service titles a browse page with `query`.
        CatalogKey::Route(route) => (
            "catalog.browse",
            RequestPayload {
                query: Some(route_title(*route).to_owned()),
                catalog_id: Some(route.catalog_route()?.to_owned()),
                ..Default::default()
            },
        ),
        CatalogKey::Search { query, filter } => (
            "catalog.search",
            RequestPayload {
                query: Some(query.clone()),
                filter: Some(filter.protocol_name().to_owned()),
                ..Default::default()
            },
        ),
        CatalogKey::Album(id) => entity("catalog.album", id),
        CatalogKey::Artist(id) => entity("catalog.artist", id),
        CatalogKey::Playlist(id) => entity("catalog.playlist", id),
        CatalogKey::Category(id) => entity("catalog.category", id),
    })
}

pub fn route_title(route: Route) -> &'static str {
    match route {
        Route::Home => "Home",
        Route::Explore => "Explore",
        Route::Search => "Search",
        Route::Library => "Library",
        Route::Charts => "Charts",
        Route::MoodsAndGenres => "Moods & genres",
        Route::NewReleases => "New releases",
        Route::Settings => "Settings",
    }
}

fn route_subtitle(route: Route) -> &'static str {
    match route {
        Route::Settings => "Preferences and accounts",
        Route::Home
        | Route::Explore
        | Route::Search
        | Route::Library
        | Route::Charts
        | Route::MoodsAndGenres
        | Route::NewReleases => "",
    }
}

/// A failed page in plain words, as on the Mac and in Apple Music. The service's own reason
/// shows only in Debug mode.
fn page_failure(code: &str, message: &str, subject: &str) -> (String, String) {
    let debug = crate::diagnostics::enabled();
    match code {
        "catalogEmpty" => {
            let text = failure_text(code, message, subject);
            (text.title, text.detail)
        }
        "catalogUnavailable" => (
            "Couldn't connect".to_owned(),
            "Could not reach YouTube Music. Check your connection and try again.".to_owned(),
        ),
        "offline" => (
            "Not connected".to_owned(),
            crate::diagnostics::failure_text("The playback service is unavailable", message, debug),
        ),
        _ => (
            format!("Couldn't load {subject}"),
            if debug && !message.trim().is_empty() {
                message.trim().to_owned()
            } else {
                "Try again in a moment.".to_owned()
            },
        ),
    }
}

/// A page's load state as rows. `subject` names the page in messages: "home", "this album".
fn body_rows(state: &LoadState, subject: &str) -> Vec<PageRow> {
    match state {
        LoadState::Idle => vec![PageRow::NotLoaded {
            subject: subject.to_owned(),
        }],
        LoadState::Loading => vec![PageRow::Loading {
            subject: subject.to_owned(),
        }],
        LoadState::Failed { code, message } => {
            let (title, detail) = page_failure(code, message, subject);
            vec![PageRow::Failure { title, detail }]
        }
        LoadState::Loaded(page) if page.is_empty() => vec![PageRow::Empty {
            title: "Nothing to show".to_owned(),
            message: format!("{subject} came back empty."),
        }],
        LoadState::Loaded(page) => {
            let mut rows = track_rows(&page.listed_tracks().into());
            if let Some(all) = &page.all_tracks_id {
                rows.push(PageRow::ShowAll(all.clone()));
            }
            for shelf in page.listed_shelves() {
                match shelf.track_list() {
                    Some(tracks) => {
                        rows.push(PageRow::ShelfTitle(shelf.title));
                        rows.push(PageRow::TrackShelf(tracks.into()));
                    }
                    None => rows.push(PageRow::CardShelf {
                        title: shelf.title,
                        cards: shelf.cards,
                    }),
                }
            }
            if page.truncated {
                rows.push(PageRow::Truncated);
            }
            rows
        }
    }
}

/// A library's shelves as the one card grid macOS shows: every shelf's cards in order, where the
/// first shelf stood. Other rows (songs, the continuation footer) stay where they are.
fn library_grid(rows: Vec<PageRow>) -> Vec<PageRow> {
    let mut grid: Vec<Card> = Vec::new();
    let mut at = None;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match row {
            PageRow::CardShelf { cards, .. } => {
                at.get_or_insert(out.len());
                grid.extend(cards);
            }
            other => out.push(other),
        }
    }
    if let Some(at) = at {
        out.insert(at, PageRow::CardGrid(grid));
    }
    out
}

fn without_explicit(row: PageRow) -> Option<PageRow> {
    match row {
        PageRow::Track {
            track,
            context,
            album_column,
            numbered,
        } => {
            if track.explicit {
                return None;
            }
            let context = context
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            Some(PageRow::Track {
                track,
                context,
                album_column,
                numbered,
            })
        }
        PageRow::PlayAll(tracks) => {
            let tracks: Rc<[Track]> = tracks
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            (!tracks.is_empty()).then_some(PageRow::PlayAll(tracks))
        }
        PageRow::TrackShelf(tracks) => {
            let tracks: Rc<[Track]> = tracks
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            (!tracks.is_empty()).then_some(PageRow::TrackShelf(tracks))
        }
        PageRow::CardShelf { title, cards } => {
            let cards = cards
                .into_iter()
                .filter(
                    |card| !matches!(&card.action, Some(CardAction::Play(track)) if track.explicit),
                )
                .collect::<Vec<_>>();
            (!cards.is_empty()).then_some(PageRow::CardShelf { title, cards })
        }
        PageRow::Cards(cards) => {
            let cards = cards
                .into_iter()
                .filter(
                    |card| !matches!(&card.action, Some(CardAction::Play(track)) if track.explicit),
                )
                .collect::<Vec<_>>();
            (!cards.is_empty()).then_some(PageRow::Cards(cards))
        }
        PageRow::CardGrid(cards) => {
            let cards = cards
                .into_iter()
                .filter(
                    |card| !matches!(&card.action, Some(CardAction::Play(track)) if track.explicit),
                )
                .collect::<Vec<_>>();
            (!cards.is_empty()).then_some(PageRow::CardGrid(cards))
        }
        PageRow::CollectionHeader {
            title,
            subtitle,
            kind,
            thumbnail,
            tracks,
            playlist_id,
            has_more,
            sort,
            playing_here,
            pin,
        } => {
            let tracks: Rc<[Track]> = tracks
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            Some(PageRow::CollectionHeader {
                title,
                subtitle,
                kind,
                thumbnail,
                tracks,
                playlist_id,
                has_more,
                sort,
                playing_here,
                pin,
            })
        }
        PageRow::ArtistHero {
            artist_id,
            name,
            header,
            tracks,
            playing_here,
        } => {
            let tracks: Rc<[Track]> = tracks
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            Some(PageRow::ArtistHero {
                artist_id,
                name,
                header,
                tracks,
                playing_here,
            })
        }
        other => Some(other),
    }
}

/// Liked Music is a playlist upstream, under either spelling of its id.
fn is_liked_music(id: &str) -> bool {
    matches!(id, "LM" | "VLLM")
}

/// One row per track, each carrying the whole list so playing one queues the rest.
fn track_rows(list: &Rc<[Track]>) -> Vec<PageRow> {
    list.iter()
        .map(|track| PageRow::Track {
            track: Box::new(track.clone()),
            context: list.clone(),
            album_column: false,
            numbered: false,
        })
        .collect()
}

/// The ways a playlist can be shown, as the Mac and Windows apps offer them. Each is a view over the
/// rows already loaded: custom order is the playlist's own, the order its rows arrived in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSort {
    Custom,
    Title,
    Artist,
    Album,
    Duration,
}

impl TrackSort {
    pub const ALL: [TrackSort; 5] = [
        TrackSort::Custom,
        TrackSort::Title,
        TrackSort::Artist,
        TrackSort::Album,
        TrackSort::Duration,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrackSort::Custom => "Custom order",
            TrackSort::Title => "Title",
            TrackSort::Artist => "Artist",
            TrackSort::Album => "Album",
            TrackSort::Duration => "Duration",
        }
    }

    /// `tracks` in this order. Ties keep the playlist's own order, and a song whose length is
    /// unknown goes last rather than first.
    pub fn sorted(self, tracks: &[Track]) -> Vec<Track> {
        self.order_of(tracks)
            .into_iter()
            .map(|at| tracks[at].clone())
            .collect()
    }

    /// The positions of `tracks` in this order.
    fn order_of(self, tracks: &[Track]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..tracks.len()).collect();
        let text = |value: &str| value.to_lowercase();
        let artist = |track: &Track| {
            text(if track.artist.is_empty() {
                &track.subtitle
            } else {
                &track.artist
            })
        };
        // Every sort here is stable, so ties keep the order the rows arrived in.
        match self {
            TrackSort::Custom => {}
            TrackSort::Title => order.sort_by_cached_key(|&at| text(&tracks[at].title)),
            TrackSort::Artist => order.sort_by_cached_key(|&at| artist(&tracks[at])),
            TrackSort::Album => order.sort_by_cached_key(|&at| text(&tracks[at].album)),
            TrackSort::Duration => {
                order.sort_by_key(|&at| duration_seconds(&tracks[at].duration).unwrap_or(u32::MAX))
            }
        }
        order
    }
}

/// A playlist's rows with the album column, in `order`. The header's Play and each row's list
/// follow the order on screen, so what plays next is what the listener sees next.
fn arrange_playlist(rows: Vec<PageRow>, order: TrackSort) -> Vec<PageRow> {
    let mut lists: HashMap<*const Track, Rc<[Track]>> = HashMap::new();
    let mut arranged = |list: &Rc<[Track]>| -> Rc<[Track]> {
        if order == TrackSort::Custom {
            return list.clone();
        }
        lists
            .entry(list.as_ptr())
            .or_insert_with(|| order.sorted(list).into())
            .clone()
    };
    let mut shown: Vec<(Box<Track>, Rc<[Track]>)> = Vec::new();
    let mut slots = Vec::new();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match row {
            PageRow::Track { track, context, .. } => {
                slots.push(out.len());
                shown.push((track, arranged(&context)));
                out.push(PageRow::Back);
            }
            PageRow::CollectionHeader {
                title,
                subtitle,
                kind,
                thumbnail,
                tracks,
                playlist_id,
                has_more,
                playing_here,
                pin,
                ..
            } => out.push(PageRow::CollectionHeader {
                title,
                subtitle,
                kind,
                thumbnail,
                tracks: arranged(&tracks),
                playlist_id,
                has_more,
                sort: Some(order),
                playing_here,
                pin,
            }),
            other => out.push(other),
        }
    }
    let shown_tracks: Vec<Track> = shown.iter().map(|(track, _)| (**track).clone()).collect();
    let positions = order.order_of(&shown_tracks);
    let mut shown: Vec<_> = shown.into_iter().map(Some).collect();
    for (slot, from) in slots.into_iter().zip(positions) {
        let (track, context) = shown[from].take().expect("each row is placed once");
        out[slot] = PageRow::Track {
            track,
            context,
            album_column: true,
            numbered: false,
        };
    }
    out
}

/// "12 songs, 41 min" under an album or playlist, as the Mac app writes it: the count says "100+"
/// while more rows are still to come, and the length is left off until the list is whole.
/// An album or playlist header's byline and facts, read from the page's subtitle as the Mac reads
/// them (`CollectionHeaderLines`): the kind is dropped, the first part that is not a number is the
/// byline, such as the artist or the playlist's owner, and the rest are facts, such as the year.
///
/// This is the same for every shell and belongs in `goosic-shell-support`; it lives here until the
/// next shared change carries it there.
pub fn header_lines(subtitle: &str, kind: &str) -> (Option<String>, Vec<String>) {
    const KIND_WORDS: [&str; 8] = [
        "album",
        "single",
        "ep",
        "playlist",
        "auto playlist",
        "liked music",
        "song",
        "video",
    ];
    let meaningful: Vec<String> = subtitle
        .split(['•', '·'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .filter(|part| {
            let lower = part.to_lowercase();
            !KIND_WORDS.contains(&lower.as_str()) && lower != kind.to_lowercase()
        })
        .map(str::to_owned)
        .collect();
    let is_fact = |part: &String| part.chars().next().is_some_and(char::is_numeric);
    let byline = meaningful.iter().find(|part| !is_fact(part)).cloned();
    let facts = meaningful
        .into_iter()
        .filter(|part| Some(part) != byline.as_ref())
        .collect();
    (byline, facts)
}

pub fn collection_count(tracks: &[Track], has_more: bool) -> String {
    let count = player_text::song_count(tracks.len(), has_more);
    if has_more {
        return count;
    }
    let seconds: u32 = tracks
        .iter()
        .filter_map(|track| duration_seconds(&track.duration))
        .sum();
    let minutes = seconds / 60;
    match minutes {
        0 if seconds == 0 => count,
        0..=59 => format!("{count}, {minutes} min"),
        _ => format!("{count}, {} hr {} min", minutes / 60, minutes % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_draws_its_shelves_as_one_grid_where_the_first_stood() {
        let card = |title: &str| Card {
            id: title.to_owned(),
            title: title.to_owned(),
            subtitle: String::new(),
            thumbnail: None,
            action: None,
        };
        let rows = library_grid(vec![
            PageRow::ShelfTitle("Songs".into()),
            PageRow::CardShelf {
                title: "Playlists".into(),
                cards: vec![card("A"), card("B")],
            },
            PageRow::CardShelf {
                title: "More".into(),
                cards: vec![card("C")],
            },
            PageRow::More(MoreRow::Available),
        ]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], PageRow::ShelfTitle("Songs".into()));
        assert_eq!(
            rows[1],
            PageRow::CardGrid(vec![card("A"), card("B"), card("C")])
        );
        assert_eq!(rows[2], PageRow::More(MoreRow::Available));
    }

    #[test]
    fn a_header_reads_its_byline_and_facts_as_the_mac_does() {
        assert_eq!(
            header_lines("Album · M83 · 2011", "Album"),
            (Some("M83".to_owned()), vec!["2011".to_owned()])
        );
        assert_eq!(
            header_lines("Playlist • Goosic • 2.1M views", "Playlist"),
            (Some("Goosic".to_owned()), vec!["2.1M views".to_owned()])
        );
        assert_eq!(header_lines("EP", "Album"), (None, Vec::new()));
    }
    use goosic_protocol::{
        CatalogItem, CatalogItemKind, CatalogPage, CatalogShelf, ResponsePayload,
    };

    fn item(kind: CatalogItemKind, id: &str, video_id: Option<&str>) -> CatalogItem {
        CatalogItem {
            kind,
            id: id.into(),
            title: format!("Title {id}"),
            subtitle: String::new(),
            artist: None,
            artist_id: None,
            album: None,
            album_id: None,
            duration: None,
            thumbnail: None,
            color: None,
            video_id: video_id.map(Into::into),
            explicit: false,
        }
    }

    fn answer(page: CatalogPage) -> Result<ResponseEnvelope, TransportError> {
        Ok(ResponseEnvelope::success(
            "r",
            ResponsePayload {
                catalog: Some(page),
                ..Default::default()
            },
        ))
    }

    fn home_page() -> CatalogPage {
        CatalogPage {
            id: "home".into(),
            title: "Home".into(),
            shelves: vec![
                CatalogShelf {
                    id: "songs".into(),
                    title: "Quick picks".into(),
                    items: vec![item(CatalogItemKind::Song, "a", Some("a"))],
                    layout: Default::default(),
                },
                CatalogShelf {
                    id: "albums".into(),
                    title: "Albums".into(),
                    items: vec![item(CatalogItemKind::Album, "MPRE1", None)],
                    layout: Default::default(),
                },
            ],
            truncated: true,
            ..Default::default()
        }
    }

    fn loaded_home() -> Browser {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        browser.begin(&key, false).unwrap();
        browser.finish(key, answer(home_page()));
        browser
    }

    fn rows(browser: &Browser) -> Vec<PageRow> {
        browser.rows(&ShellFacts::default())
    }

    #[test]
    fn home_asks_for_its_browse_route_under_its_title() {
        let mut browser = Browser::new();
        let key = browser.current_key().expect("home is a catalog page");
        let (command, payload) = browser.begin(&key, false).expect("nothing loaded yet");
        assert_eq!(command, "catalog.browse");
        assert_eq!(payload.catalog_id.as_deref(), Some("home"));
        assert_eq!(payload.query.as_deref(), Some("Home"));
    }

    #[test]
    fn a_page_already_loading_or_loaded_is_not_asked_for_twice_unless_retried() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        assert!(browser.begin(&key, false).is_some());
        assert!(browser.begin(&key, false).is_none(), "already loading");
        browser.finish(key.clone(), answer(home_page()));
        assert!(browser.begin(&key, false).is_none(), "already loaded");
        assert!(
            browser.begin(&key, true).is_some(),
            "a retry always asks again"
        );
    }

    #[test]
    fn a_loaded_page_draws_its_header_shelves_and_truncation() {
        let rows = rows(&loaded_home());
        assert!(matches!(&rows[0], PageRow::Header { title, .. } if title == "Home"));
        assert_eq!(rows[1], PageRow::ShelfTitle("Quick picks".into()));
        // Song shelves keep their playback context in one horizontal group.
        assert!(matches!(&rows[2], PageRow::TrackShelf(tracks) if tracks[0].video_id == "a"));
        assert!(matches!(
            &rows[3],
            PageRow::CardShelf { title, cards } if title == "Albums" && cards.len() == 1
        ));
        assert_eq!(rows.last(), Some(&PageRow::Truncated));
    }

    #[test]
    fn a_song_starts_the_way_the_page_it_was_chosen_on_means_it() {
        let mut browser = Browser::new();
        assert_eq!(browser.launch_surface(), LaunchSurface::Shelf);
        browser.navigate(Route::Search);
        assert_eq!(browser.launch_surface(), LaunchSurface::Search);
        browser.open(EntityReference::Album("MPRE1".into()));
        assert_eq!(browser.launch_surface(), LaunchSurface::Album);
        assert_eq!(browser.launch_source().1.as_deref(), Some("album:MPRE1"));
        browser.open(EntityReference::Playlist("VLLM".into()));
        assert_eq!(browser.launch_surface(), LaunchSurface::LikedMusic);
        assert_eq!(browser.launch_source().0.as_deref(), Some("Liked Music"));
        browser.open(EntityReference::Artist("UC1".into()));
        assert_eq!(browser.launch_surface(), LaunchSurface::Artist);
        browser.back();
        browser.navigate(Route::Library);
        browser.select_library_section(LibrarySection::Songs);
        assert_eq!(browser.launch_surface(), LaunchSurface::LikedMusic);
    }

    #[test]
    fn a_page_knows_when_the_music_playing_is_its_own_list() {
        let mut browser = Browser::new();
        browser.open(EntityReference::Album("MPRE1".into()));
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            answer(CatalogPage {
                id: "MPRE1".into(),
                title: "Night Windows".into(),
                tracks: vec![item(CatalogItemKind::Song, "a", Some("a"))],
                ..Default::default()
            }),
        );
        let header = |playing_from: Option<(&str, bool)>| {
            let facts = ShellFacts {
                playing_from: playing_from.map(|(key, paused)| (key.to_owned(), paused)),
                ..ShellFacts::default()
            };
            browser.rows(&facts).into_iter().find_map(|row| match row {
                PageRow::CollectionHeader { playing_here, .. } => Some(playing_here),
                _ => None,
            })
        };
        assert_eq!(
            header(None),
            Some(None),
            "nothing playing: Play starts the album"
        );
        assert_eq!(
            header(Some(("album:MPRE1", false))),
            Some(Some(false)),
            "Pause"
        );
        assert_eq!(
            header(Some(("album:MPRE1", true))),
            Some(Some(true)),
            "Play resumes"
        );
        assert_eq!(
            header(Some(("album:OTHER", false))),
            Some(None),
            "another list"
        );
    }

    #[test]
    fn a_playlist_sorts_in_view_with_an_album_column_and_plays_in_the_order_shown() {
        let song = |id: &str, title: &str, album: &str, duration: Option<&str>| CatalogItem {
            title: title.into(),
            artist: Some(format!("Artist {id}")),
            album: Some(album.into()),
            duration: duration.map(Into::into),
            ..item(CatalogItemKind::Song, id, Some(id))
        };
        let mut browser = Browser::new();
        browser.open(EntityReference::Playlist("PL1".into()));
        assert!(browser.can_sort_tracks());
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            answer(CatalogPage {
                id: "PL1".into(),
                title: "Mix".into(),
                tracks: vec![
                    song("a", "beta", "Zed", Some("4:00")),
                    song("b", "Alpha", "yonder", None),
                    song("c", "alpha", "Abbey", Some("2:10")),
                ],
                ..Default::default()
            }),
        );
        let shown = |browser: &Browser| -> (Vec<String>, Vec<String>, Option<TrackSort>) {
            let rows = rows(browser);
            let header = rows.iter().find_map(|row| match row {
                PageRow::CollectionHeader { tracks, sort, .. } => Some((tracks.clone(), *sort)),
                _ => None,
            });
            let (tracks, sort) = header.expect("a playlist has a header");
            let listed = rows
                .iter()
                .filter_map(|row| match row {
                    PageRow::Track {
                        track,
                        context,
                        album_column,
                        ..
                    } => {
                        assert!(album_column, "a playlist shows its albums");
                        assert_eq!(
                            context.iter().map(|t| &t.id).collect::<Vec<_>>(),
                            tracks.iter().map(|t| &t.id).collect::<Vec<_>>(),
                            "a row plays the list in the order shown"
                        );
                        Some(track.id.clone())
                    }
                    _ => None,
                })
                .collect();
            (listed, tracks.iter().map(|t| t.id.clone()).collect(), sort)
        };
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();

        assert_eq!(
            shown(&browser),
            (
                ids(&["a", "b", "c"]),
                ids(&["a", "b", "c"]),
                Some(TrackSort::Custom)
            )
        );
        browser.set_track_sort(TrackSort::Title);
        // "Alpha" and "alpha" tie without regard to case, so they keep the playlist's order.
        assert_eq!(shown(&browser).0, ids(&["b", "c", "a"]));
        browser.set_track_sort(TrackSort::Album);
        assert_eq!(shown(&browser).0, ids(&["c", "b", "a"]));
        browser.set_track_sort(TrackSort::Duration);
        assert_eq!(
            shown(&browser),
            (
                ids(&["c", "a", "b"]),
                ids(&["c", "a", "b"]),
                Some(TrackSort::Duration)
            )
        );
        browser.set_track_find("alpha");
        assert_eq!(shown(&browser).0, ids(&["c", "b"]));

        // A new page starts in its own order, and an album offers no sorting.
        browser.back();
        browser.open(EntityReference::Album("MPRE1".into()));
        assert!(!browser.can_sort_tracks());
        assert_eq!(browser.track_sort, TrackSort::Custom);
    }

    #[test]
    fn a_track_row_carries_the_list_it_belongs_to_and_a_detail_page_can_play_all() {
        let mut browser = Browser::new();
        let entity = EntityReference::Album("MPRE1".into());
        browser.open(entity.clone());
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            answer(CatalogPage {
                id: "MPRE1".into(),
                title: "Night Windows".into(),
                tracks: vec![
                    item(CatalogItemKind::Song, "a", Some("a")),
                    item(CatalogItemKind::Song, "b", Some("b")),
                ],
                ..Default::default()
            }),
        );
        let rows = rows(&browser);
        assert!(matches!(
            &rows[1],
            PageRow::CollectionHeader { tracks, .. } if tracks.len() == 2
        ));
        match &rows[3] {
            PageRow::Track { track, context, .. } => {
                assert_eq!(track.video_id, "b");
                let ids: Vec<&str> = context.iter().map(|t| t.video_id.as_str()).collect();
                assert_eq!(ids, ["a", "b"], "playing b queues the album around it");
            }
            other => panic!("expected a track row, got {other:?}"),
        }
    }

    #[test]
    fn a_failure_is_explained_rather_than_shown_as_a_code() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            Err(TransportError::Remote {
                code: "catalogUnavailable".into(),
                message: "timed out upstream".into(),
            }),
        );
        let rows = rows(&browser);
        assert!(matches!(&rows[1], PageRow::Failure { title, .. } if title == "Couldn't connect"));
    }

    #[test]
    fn without_a_service_the_page_says_so() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        browser.fail_offline(key);
        let rows = rows(&browser);
        assert!(matches!(
            &rows[1],
            PageRow::Failure { title, detail }
                if title == "Not connected" && !detail.contains("Rust")
        ));
    }

    #[test]
    fn search_waits_for_a_query_and_each_filter_is_its_own_page() {
        let mut browser = Browser::new();
        browser.navigate(Route::Search);
        assert!(browser.shows_search_bar());
        assert_eq!(browser.current_key(), None);
        assert_eq!(rows(&browser), vec![PageRow::SearchBrowse]);

        assert!(!browser.submit_search("   "), "blank is not a query");
        assert!(browser.submit_search("  daft punk "));
        let all = browser.current_key().unwrap();
        let (command, payload) = request_for(&all).unwrap();
        assert_eq!(command, "catalog.search");
        assert_eq!(payload.query.as_deref(), Some("daft punk"));
        assert_eq!(payload.filter.as_deref(), Some("all"));

        assert!(browser.select_filter(SearchFilter::Songs));
        assert!(
            !browser.select_filter(SearchFilter::Songs),
            "the same tab again changes nothing"
        );
        assert_ne!(browser.current_key().unwrap(), all);
    }

    #[test]
    fn an_opened_entity_has_its_own_page_and_a_way_back() {
        let mut browser = loaded_home();
        browser.open(EntityReference::Album("MPRE1".into()));
        assert!(!browser.shows_search_bar());
        let key = browser.current_key().unwrap();
        assert_eq!(request_for(&key).unwrap().0, "catalog.album");
        let rows = rows(&browser);
        assert_eq!(rows[0], PageRow::Back);
        assert!(matches!(&rows[1], PageRow::Header { title, .. } if title == "Album"));
        browser.back();
        assert_eq!(browser.current_key(), Some(CatalogKey::Route(Route::Home)));
    }

    #[test]
    fn an_answer_for_a_page_the_user_left_is_kept_but_not_drawn() {
        let mut browser = Browser::new();
        let home = browser.current_key().unwrap();
        browser.begin(&home, false);
        browser.navigate(Route::Charts);
        browser.finish(home.clone(), answer(home_page()));
        assert!(matches!(&rows(&browser)[0], PageRow::Header { title, .. } if title == "Charts"));
        assert!(
            matches!(browser.state(&home), LoadState::Loaded(_)),
            "kept for coming back"
        );
    }

    #[test]
    fn settings_shows_the_facts_the_shell_hands_it() {
        let mut browser = Browser::new();
        browser.navigate(Route::Settings);
        assert_eq!(
            browser.current_key(),
            None,
            "settings reads no catalog page"
        );
        let facts = ShellFacts {
            connected: true,
            theme: Theme::Dark,
            legacy_available: true,
            ..ShellFacts::default()
        };
        assert_eq!(browser.rows(&facts)[1], PageRow::Settings(facts.clone()));
    }

    #[test]
    fn the_library_says_why_it_is_empty_for_a_guest() {
        let mut browser = Browser::new();
        browser.navigate(Route::Library);
        assert!(matches!(
            &rows(&browser)[1],
            PageRow::Empty { title, .. } if title == "Not connected to an account"
        ));
    }

    fn loaded_with_cursor(cursor: &str) -> (Browser, CatalogKey) {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key.clone(),
            answer(CatalogPage {
                next_cursor: Some(cursor.into()),
                ..home_page()
            }),
        );
        (browser, key)
    }

    fn next_part(title: &str) -> Result<ResponseEnvelope, TransportError> {
        answer(CatalogPage {
            shelves: vec![CatalogShelf {
                id: "more".into(),
                title: title.into(),
                items: vec![item(CatalogItemKind::Album, "MPRE2", None)],
                layout: Default::default(),
            }],
            ..Default::default()
        })
    }

    #[test]
    fn a_collection_counts_its_songs_and_length_only_once_the_list_is_whole() {
        let track = |duration: &str| Track {
            id: "v".into(),
            title: "Song".into(),
            subtitle: String::new(),
            artist: "Artist".into(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: duration.into(),
            video_id: "v".into(),
            explicit: false,
            thumbnail: None,
        };
        let album = [track("3:30"), track("4:00"), track("")];
        assert_eq!(collection_count(&album, false), "3 songs, 7 min");
        assert_eq!(collection_count(&album, true), "3+ songs");
        assert_eq!(collection_count(&[track("")], false), "1 song");
        let long: Vec<Track> = (0..20).map(|_| track("4:00")).collect();
        assert_eq!(collection_count(&long, false), "20 songs, 1 hr 20 min");
        assert_eq!(collection_count(&long[..1], true), "1+ songs");
    }

    #[test]
    fn a_saved_page_shows_at_once_and_is_replaced_only_by_a_different_answer() {
        let key = CatalogKey::Route(Route::Home);
        let mut browser = Browser::new();
        let an_hour_ago = SystemTime::now() - std::time::Duration::from_secs(3600);
        browser.show_saved(&key, &home_page(), an_hour_ago);
        assert!(matches!(browser.state(&key), LoadState::Loaded(_)));

        // Home is believable for five minutes, so an hour-old copy is refreshed behind the user.
        assert!(browser.begin(&key, false).is_some());
        assert!(
            matches!(browser.state(&key), LoadState::Loaded(_)),
            "the copy stays"
        );
        assert!(
            browser.begin(&key, false).is_none(),
            "one refresh at a time"
        );

        // The same answer leaves the page alone but takes its cursor.
        browser.finish(
            key.clone(),
            answer(CatalogPage {
                next_cursor: Some("page-2".into()),
                ..home_page()
            }),
        );
        assert_eq!(
            rows(&browser).last(),
            Some(&PageRow::More(MoreRow::Available))
        );
        assert!(!browser.refresh_due(&key, SystemTime::now()), "fresh again");

        // A failed refresh keeps the copy on screen.
        let later = SystemTime::now() + std::time::Duration::from_secs(600);
        assert!(browser.refresh_due(&key, later));
        browser.saved_at.insert(key.clone(), an_hour_ago);
        assert!(browser.begin(&key, false).is_some());
        browser.finish(
            key.clone(),
            Err(TransportError::Remote {
                code: "catalogUnavailable".into(),
                message: "timed out upstream".into(),
            }),
        );
        assert!(matches!(browser.state(&key), LoadState::Loaded(_)));

        // A different answer replaces it.
        assert!(browser.begin(&key, false).is_some());
        browser.finish(key.clone(), next_part("Fresh picks"));
        assert!(rows(&browser)
            .iter()
            .any(|row| matches!(row, PageRow::CardShelf { title, .. } if title == "Fresh picks")));

        // A copy that is still fresh is shown without asking again.
        let album = CatalogKey::Album("MPRE1".into());
        browser.show_saved(&album, &home_page(), SystemTime::now());
        assert!(browser.begin(&album, false).is_none());
    }

    #[test]
    fn a_page_that_continues_offers_more_and_appends_what_comes_back() {
        let (mut browser, key) = loaded_with_cursor("page-2");
        assert_eq!(
            rows(&browser).last(),
            Some(&PageRow::More(MoreRow::Available))
        );

        let (cursor, payload) = browser.begin_more(&key).expect("a cursor to follow");
        assert_eq!(cursor, "page-2");
        assert_eq!(payload.continuation.as_deref(), Some("page-2"));
        assert!(browser.begin_more(&key).is_none(), "already loading");
        assert_eq!(
            rows(&browser).last(),
            Some(&PageRow::More(MoreRow::Loading))
        );

        browser.finish_more(key, &cursor, next_part("More picks"));
        let rows = rows(&browser);
        assert!(
            rows.contains(&PageRow::ShelfTitle("Quick picks".into())),
            "the first part stays"
        );
        assert!(rows
            .iter()
            .any(|row| matches!(row, PageRow::CardShelf { title, .. } if title == "More picks")));
        assert!(
            !rows.iter().any(|row| matches!(row, PageRow::More(_))),
            "a part without a cursor ends the feed, not an error"
        );
    }

    #[test]
    fn a_stale_continuation_is_dropped_and_a_failed_one_can_be_retried() {
        let (mut browser, key) = loaded_with_cursor("page-2");
        let (cursor, _) = browser.begin_more(&key).unwrap();

        browser.finish_more(key.clone(), "an-older-cursor", next_part("Stale"));
        assert!(!rows(&browser)
            .iter()
            .any(|row| matches!(row, PageRow::CardShelf { title, .. } if title == "Stale")));

        browser.finish_more(
            key.clone(),
            &cursor,
            Err(TransportError::Remote {
                code: "catalogUnavailable".into(),
                message: "timed out upstream".into(),
            }),
        );
        assert_eq!(
            rows(&browser).last(),
            Some(&PageRow::More(MoreRow::Failed("timed out upstream".into())))
        );

        let (retry, _) = browser.begin_more(&key).expect("a failure can be retried");
        assert_eq!(retry, "page-2");
        browser.finish_more(
            key,
            &retry,
            Err(TransportError::Remote {
                code: "catalogEmpty".into(),
                message: "nothing more".into(),
            }),
        );
        assert!(
            !rows(&browser)
                .iter()
                .any(|row| matches!(row, PageRow::More(_))),
            "an empty next part is the end of the feed, not an error"
        );
    }

    #[test]
    fn signed_in_home_shows_personal_shelves() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        assert!(browser.begin_personal(&key, false));
        browser.finish_personal(key, Ok(home_page()));
        let facts = ShellFacts {
            account: Some("Listener".into()),
            ..Default::default()
        };
        let rows = browser.rows(&facts);
        assert!(rows.contains(&PageRow::ShelfTitle("Quick picks".into())));
    }

    #[test]
    fn library_switches_account_sections_and_drops_the_previous_answer() {
        let mut browser = Browser::new();
        browser.navigate(Route::Library);
        let key = browser.current_key().unwrap();
        assert!(browser.begin_personal(&key, false));
        browser.finish_personal(
            key.clone(),
            Ok(CatalogPage {
                title: "Playlists".into(),
                id: "personal:playlists".into(),
                ..Default::default()
            }),
        );
        assert!(browser.select_library_section(LibrarySection::Songs));
        assert_eq!(browser.state(&key), &LoadState::Idle);
        assert!(browser.begin_personal(&key, false));
        browser.finish_personal(
            key,
            Ok(CatalogPage {
                title: "Songs".into(),
                id: "personal:songs".into(),
                tracks: vec![item(CatalogItemKind::Song, "a", Some("a"))],
                ..Default::default()
            }),
        );
        let facts = ShellFacts {
            account: Some("Listener".into()),
            ..Default::default()
        };
        let rows = browser.rows(&facts);
        assert!(rows.contains(&PageRow::LibrarySections(LibrarySection::Songs)));
        assert!(rows.iter().any(|row| matches!(row, PageRow::Track { .. })));
        browser.clear_account_pages();
        assert_eq!(
            browser.state(&CatalogKey::Route(Route::Library)),
            &LoadState::Idle
        );
    }

    #[test]
    fn playlist_actions_only_appear_for_a_signed_in_account() {
        let mut browser = Browser::new();
        browser.open(EntityReference::Playlist("VLPL123".into()));
        assert!(!browser
            .rows(&ShellFacts::default())
            .iter()
            .any(|row| matches!(row, PageRow::PlaylistActions(_))));
        let facts = ShellFacts {
            account: Some("Listener".into()),
            ..Default::default()
        };
        assert!(browser
            .rows(&facts)
            .contains(&PageRow::PlaylistActions("VLPL123".into())));
    }

    #[test]
    fn hiding_explicit_tracks_removes_them_from_rows_and_playback_context() {
        let mut browser = Browser::new();
        let entity = EntityReference::Album("MPRE1".into());
        browser.open(entity.clone());
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        let mut explicit = item(CatalogItemKind::Song, "b", Some("b"));
        explicit.explicit = true;
        browser.finish(
            key,
            answer(CatalogPage {
                id: "MPRE1".into(),
                title: "Album".into(),
                tracks: vec![item(CatalogItemKind::Song, "a", Some("a")), explicit],
                ..Default::default()
            }),
        );
        let facts = ShellFacts {
            hide_explicit: true,
            ..Default::default()
        };
        let rows = browser.rows(&facts);
        assert!(matches!(
            rows.iter()
                .find(|row| matches!(row, PageRow::CollectionHeader { .. })),
            Some(PageRow::CollectionHeader { tracks, .. }) if tracks.len() == 1
        ));
        let tracks = rows
            .iter()
            .filter_map(|row| match row {
                PageRow::Track { track, context, .. } => Some((track, context)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].0.video_id, "a");
        assert_eq!(tracks[0].1.len(), 1);
    }

    #[test]
    fn artist_pages_with_headers_present_a_hero_before_top_songs() {
        let mut browser = Browser::new();
        browser.open(EntityReference::Artist("UC123".into()));
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            answer(CatalogPage {
                id: "UC123".into(),
                title: "Daft Punk".into(),
                tracks: vec![item(CatalogItemKind::Song, "a", Some("a"))],
                artist: Some(ArtistHeader {
                    banner: Some("https://lh3.googleusercontent.com/banner".into()),
                    portrait: None,
                    audience: Some("25M monthly audience".into()),
                    description: Some("Electronic duo.".into()),
                    subscribers: Some("3.9M".into()),
                }),
                ..Default::default()
            }),
        );
        let rows = rows(&browser);
        assert!(matches!(
            &rows[1],
            PageRow::ArtistHero { name, tracks, .. } if name == "Daft Punk" && tracks.len() == 1
        ));
        assert_eq!(rows[2], PageRow::ShelfTitle("Top Songs".into()));
    }

    #[test]
    fn an_artists_top_songs_offer_every_song_once() {
        let mut browser = Browser::new();
        browser.open(EntityReference::Artist("UC123".into()));
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(
            key,
            answer(CatalogPage {
                id: "UC123".into(),
                title: "Daft Punk".into(),
                tracks: vec![item(CatalogItemKind::Song, "a", Some("a"))],
                all_tracks_id: Some("VLOLAK5uy_every_song".into()),
                ..Default::default()
            }),
        );
        let rows = rows(&browser);
        let at = rows
            .iter()
            .position(|row| *row == PageRow::ShowAll("VLOLAK5uy_every_song".into()))
            .expect("Show all is offered");
        assert!(
            matches!(rows[at - 1], PageRow::Track { .. }),
            "it sits under the songs it continues"
        );
    }
}

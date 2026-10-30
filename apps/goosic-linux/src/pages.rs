//! What the shell shows, decided without GTK.
//!
//! Which page is on screen, which catalog request it needs, and what its load state turns into row
//! by row need no widget, so they live here where a test can reach them. The GTK half only draws
//! the rows it is handed. The catalog conversions themselves come from `goosic-shell-support`, so
//! every shell turns a page into the same rows.

use std::collections::HashMap;
use std::rc::Rc;

use goosic_protocol::{
    AccountSummary, CatalogPage, DownloadedTrack, RequestPayload, ResponseEnvelope,
};
use goosic_shell_support::catalog::{
    detail_subtitle, failure_text, Card, CardAction, PageView, Track,
};
use goosic_shell_support::navigation::{CatalogKey, EntityReference, Route, SearchFilter, Theme};
use goosic_shell_support::TransportError;

/// Where one catalog page stands.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadState {
    Idle,
    Loading,
    Loaded(PageView),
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
    pub downloads: DownloadsState,
    /// A read or import of the downloaded files is in flight.
    pub downloads_busy: bool,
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
            downloads: DownloadsState::NotRead,
            downloads_busy: false,
        }
    }
}

/// What the shell has read of the downloaded files.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum DownloadsState {
    #[default]
    NotRead,
    Read(Vec<DownloadedTrack>),
    Failed(String),
}

/// A file size as people read it.
pub fn size_text(bytes: u64) -> String {
    const MEGABYTE: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MEGABYTE {
        format!("{:.1} MB", bytes as f64 / MEGABYTE)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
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
    /// Says plainly that the catalog is anonymous, so nobody reads a guest shelf as their own mix.
    GuestNotice,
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
    },
    ShelfTitle(String),
    /// Four compact song rows per horizontal column, matching the Windows shelf.
    TrackShelf(Rc<[Track]>),
    Cards(Vec<Card>),
    /// The service clamped the page to fit one protocol frame, and the screen has to say so.
    Truncated,
    /// The settings screen's sections.
    Settings(ShellFacts),
    /// The end of a page that continues upstream.
    More(MoreRow),
    /// Refresh and import, with what the screen does and does not do.
    DownloadsToolbar {
        busy: bool,
    },
    Download(DownloadedTrack),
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
    /// The last part added nothing new. A person may still ask, but reaching the end of the list
    /// does not, or a cursor that keeps answering with rows already shown would fetch on its own.
    Stalled(String),
    Loading(String),
    Failed {
        cursor: String,
        message: String,
    },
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
    filter: SearchFilter,
    library_section: LibrarySection,
    pages: HashMap<CatalogKey, LoadState>,
    more: HashMap<CatalogKey, More>,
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
            filter: SearchFilter::All,
            library_section: LibrarySection::Playlists,
            pages: HashMap::new(),
            more: HashMap::new(),
        }
    }

    pub fn route(&self) -> Route {
        self.route
    }

    pub fn navigate(&mut self, route: Route) {
        self.route = route;
        self.detail = None;
    }

    pub fn open(&mut self, entity: EntityReference) {
        self.detail = Some(entity);
    }

    pub fn back(&mut self) {
        self.detail = None;
    }

    /// Records the query to search for. An empty one clears the results rather than searching
    /// for nothing, and returns false.
    pub fn submit_search(&mut self, text: &str) -> bool {
        self.submitted_query = text.trim().to_owned();
        !self.submitted_query.is_empty()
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
        self.pages.remove(&CatalogKey::Route(Route::Library));
        self.more.remove(&CatalogKey::Route(Route::Library));
        true
    }

    pub fn clear_account_pages(&mut self) {
        self.pages.remove(&CatalogKey::Route(Route::Home));
        self.pages.remove(&CatalogKey::Route(Route::Library));
        self.pages
            .retain(|key, _| !matches!(key, CatalogKey::Playlist(_) | CatalogKey::Album(_)));
        self.more.clear();
    }

    pub fn cancel_loading(&mut self) {
        self.pages
            .retain(|_, state| !matches!(state, LoadState::Loading));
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

    pub fn state(&self, key: &CatalogKey) -> &LoadState {
        self.pages.get(key).unwrap_or(&IDLE)
    }

    /// The request `key` needs, marking it as loading — or `None` when it is already loading or
    /// loaded and this is not a retry.
    pub fn begin(
        &mut self,
        key: &CatalogKey,
        force: bool,
    ) -> Option<(&'static str, RequestPayload)> {
        if !force && matches!(self.state(key), LoadState::Loading | LoadState::Loaded(_)) {
            return None;
        }
        let request = request_for(key)?;
        self.pages.insert(key.clone(), LoadState::Loading);
        Some(request)
    }

    pub fn begin_personal(&mut self, key: &CatalogKey, force: bool) -> bool {
        if !force && matches!(self.state(key), LoadState::Loading | LoadState::Loaded(_)) {
            return false;
        }
        self.more.remove(key);
        self.pages.insert(key.clone(), LoadState::Loading);
        true
    }

    pub fn finish_personal(&mut self, key: CatalogKey, result: Result<CatalogPage, String>) {
        let state = match result {
            Ok(page) => {
                self.set_cursor(&key, page.next_cursor.clone());
                LoadState::Loaded(PageView::from_wire(&page))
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
                self.append_part(&key, cursor, &page);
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
        let state = match result {
            Ok(response) => match response.payload.and_then(|payload| payload.catalog) {
                Some(page) => {
                    self.set_cursor(&key, page.next_cursor.clone());
                    LoadState::Loaded(PageView::from_wire(&page))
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
            More::Available(cursor) | More::Stalled(cursor) | More::Failed { cursor, .. } => {
                cursor.clone()
            }
            More::Loading(_) => return None,
        };
        self.more.insert(key.clone(), More::Loading(cursor.clone()));
        let payload = RequestPayload {
            continuation: Some(cursor.clone()),
            ..Default::default()
        };
        Some((cursor, payload))
    }

    /// The continuation to follow because the list reached its end, which nobody asked for in so
    /// many words. A failure or a part that added nothing waits for the row's button instead, so
    /// the list moving under the pointer cannot start a run of requests.
    pub fn begin_more_at_end(&mut self, key: &CatalogKey) -> Option<(String, RequestPayload)> {
        if !matches!(self.more.get(key), Some(More::Available(_))) {
            return None;
        }
        self.begin_more(key)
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
                self.append_part(&key, cursor, &page);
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

    /// Folds a continuation into the page, and works out what may follow it. A cursor that returns
    /// itself without adding anything has nowhere left to go, so the page ends there.
    fn append_part(&mut self, key: &CatalogKey, requested: &str, page: &CatalogPage) {
        let next = PageView::from_wire(page);
        let mut grew = false;
        if let Some(LoadState::Loaded(loaded)) = self.pages.get_mut(key) {
            let merged = loaded.appending(&next);
            grew = merged != *loaded;
            *loaded = merged;
        }
        let cursor = page
            .next_cursor
            .as_deref()
            .filter(|next| grew || *next != requested);
        self.set_cursor(key, cursor.map(str::to_owned));
        if !grew {
            if let Some(More::Available(cursor)) = self.more.remove(key) {
                self.more.insert(key.clone(), More::Stalled(cursor));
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
        rows.extend(more.map(|more| {
            PageRow::More(match more {
                More::Available(_) | More::Stalled(_) => MoreRow::Available,
                More::Loading(_) => MoreRow::Loading,
                More::Failed { message, .. } => MoreRow::Failed(message.clone()),
            })
        }));
        if facts.hide_explicit {
            rows = rows.into_iter().filter_map(without_explicit).collect();
        }
        rows
    }

    fn screen_rows(&self, facts: &ShellFacts) -> Vec<PageRow> {
        if let Some(entity) = &self.detail {
            return self.detail_rows(entity, facts);
        }
        let title = route_title(self.route);
        let mut rows = vec![PageRow::Header {
            title: title.to_owned(),
            subtitle: route_subtitle(self.route).to_owned(),
        }];
        match self.route {
            Route::Search => match self.current_key() {
                Some(key) => rows.extend(body_rows(
                    self.state(&key),
                    &format!("“{}”", self.submitted_query),
                )),
                None => rows.push(PageRow::Empty {
                    title: "Start a search".to_owned(),
                    message: "Every result is a real YouTube Music entry.".to_owned(),
                }),
            },
            Route::Settings => rows.push(PageRow::Settings(facts.clone())),
            Route::Downloads => {
                rows.push(PageRow::DownloadsToolbar {
                    busy: facts.downloads_busy,
                });
                match &facts.downloads {
                    DownloadsState::NotRead => rows.push(PageRow::Loading {
                        subject: "downloaded files".to_owned(),
                    }),
                    DownloadsState::Failed(message) => rows.push(PageRow::Failure {
                        title: "Could not read downloaded files".to_owned(),
                        detail: message.clone(),
                    }),
                    DownloadsState::Read(tracks) if tracks.is_empty() => {
                        rows.push(PageRow::Empty {
                            title: "No downloaded files".to_owned(),
                            message: "Import the finalized files a previous Goosic left on this \
                                      machine. Nothing is downloaded here."
                                .to_owned(),
                        })
                    }
                    DownloadsState::Read(tracks) => {
                        rows.extend(tracks.iter().cloned().map(PageRow::Download))
                    }
                }
            }
            Route::Library => match facts.account {
                None => rows.push(PageRow::Empty {
                    title: "Not connected to an account".to_owned(),
                    message: "The catalog is browsed as a guest, so there is no personal \
                              library to read. Sign in from Settings to create an isolated \
                              account profile."
                        .to_owned(),
                }),
                Some(_) => {
                    rows.push(PageRow::LibrarySections(self.library_section));
                    if self.library_section == LibrarySection::Playlists {
                        rows.push(PageRow::LibraryActions);
                    }
                    rows.extend(body_rows(
                        self.state(&CatalogKey::Route(Route::Library)),
                        self.library_section.title(),
                    ));
                }
            },
            route if route.catalog_route().is_some() => {
                if route != Route::Home || facts.account.is_none() {
                    rows.push(PageRow::GuestNotice);
                }
                rows.extend(body_rows(
                    self.state(&CatalogKey::Route(route)),
                    &title.to_lowercase(),
                ));
            }
            _ => rows.push(PageRow::Empty {
                title: "Not in the Linux shell yet".to_owned(),
                message: "This screen arrives in a later slice.".to_owned(),
            }),
        }
        rows
    }

    fn detail_rows(&self, entity: &EntityReference, facts: &ShellFacts) -> Vec<PageRow> {
        let state = self.state(&CatalogKey::entity(entity));
        let kind = entity.kind_label();
        let header = match state {
            LoadState::Loaded(page) => PageRow::Header {
                title: page.title.clone(),
                subtitle: detail_subtitle(kind, &page.subtitle),
            },
            _ => PageRow::Header {
                title: kind.to_owned(),
                subtitle: "Loading from YouTube Music".to_owned(),
            },
        };
        let mut rows = vec![PageRow::Back, header];
        if let (EntityReference::Playlist(id), Some(_)) = (entity, &facts.account) {
            rows.push(PageRow::PlaylistActions(id.clone()));
        }
        if let LoadState::Loaded(page) = state {
            if !page.tracks.is_empty() {
                rows.push(PageRow::PlayAll(page.tracks.clone().into()));
            }
        }
        rows.extend(body_rows(state, &format!("this {}", kind.to_lowercase())));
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
        Route::Downloads => "Downloads",
        Route::Settings => "Settings",
    }
}

fn route_subtitle(route: Route) -> &'static str {
    match route {
        Route::Home => "Music picked for this session",
        Route::Explore => "New releases, charts, moods, and genres",
        Route::Search => "Search YouTube Music by title, artist, or album",
        Route::Library => "Your saved music",
        Route::Charts => "What is being played right now",
        Route::MoodsAndGenres => "Find a feeling, then a playlist",
        Route::NewReleases => "Albums and singles out now",
        Route::Downloads => "Finalized files from the previous Goosic",
        Route::Settings => "Preferences, accounts, and the service",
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
            let text = failure_text(code, message, subject);
            vec![PageRow::Failure {
                title: text.title,
                detail: text.detail,
            }]
        }
        LoadState::Loaded(page) if page.is_empty() => vec![PageRow::Empty {
            title: "Nothing to show".to_owned(),
            message: format!("{subject} came back empty."),
        }],
        LoadState::Loaded(page) => {
            let mut rows = track_rows(&page.tracks.clone().into());
            for shelf in &page.shelves {
                rows.push(PageRow::ShelfTitle(shelf.title.clone()));
                match shelf.track_list() {
                    Some(tracks) => rows.push(PageRow::TrackShelf(tracks.into())),
                    None => rows.push(PageRow::Cards(shelf.cards.clone())),
                }
            }
            if page.truncated {
                rows.push(PageRow::Truncated);
            }
            rows
        }
    }
}

fn without_explicit(row: PageRow) -> Option<PageRow> {
    match row {
        PageRow::Track { track, context } => {
            if track.explicit {
                return None;
            }
            let context = context
                .iter()
                .filter(|track| !track.explicit)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            Some(PageRow::Track { track, context })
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
        PageRow::Cards(cards) => {
            let cards = cards
                .into_iter()
                .filter(
                    |card| !matches!(&card.action, Some(CardAction::Play(track)) if track.explicit),
                )
                .collect::<Vec<_>>();
            (!cards.is_empty()).then_some(PageRow::Cards(cards))
        }
        other => Some(other),
    }
}

/// One row per track, each carrying the whole list so playing one queues the rest.
fn track_rows(list: &Rc<[Track]>) -> Vec<PageRow> {
    list.iter()
        .map(|track| PageRow::Track {
            track: Box::new(track.clone()),
            context: list.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn a_loaded_page_draws_its_header_notice_shelves_and_truncation() {
        let rows = rows(&loaded_home());
        assert!(matches!(&rows[0], PageRow::Header { title, .. } if title == "Home"));
        assert_eq!(rows[1], PageRow::GuestNotice);
        assert_eq!(rows[2], PageRow::ShelfTitle("Quick picks".into()));
        // Song shelves keep their playback context in one horizontal group.
        assert!(matches!(&rows[3], PageRow::TrackShelf(tracks) if tracks[0].video_id == "a"));
        assert_eq!(rows[4], PageRow::ShelfTitle("Albums".into()));
        assert!(matches!(&rows[5], PageRow::Cards(cards) if cards.len() == 1));
        assert_eq!(rows.last(), Some(&PageRow::Truncated));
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
        assert!(matches!(&rows[2], PageRow::PlayAll(tracks) if tracks.len() == 2));
        match &rows[4] {
            PageRow::Track { track, context } => {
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
        assert!(
            matches!(&rows[2], PageRow::Failure { title, .. } if title == "Catalog unreachable")
        );
    }

    #[test]
    fn without_a_service_the_page_says_so() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        browser.fail_offline(key);
        let rows = rows(&browser);
        assert!(
            matches!(&rows[2], PageRow::Failure { title, .. } if title == "Service not connected")
        );
    }

    #[test]
    fn search_waits_for_a_query_and_each_filter_is_its_own_page() {
        let mut browser = Browser::new();
        browser.navigate(Route::Search);
        assert!(browser.shows_search_bar());
        assert_eq!(browser.current_key(), None);
        assert!(
            matches!(&rows(&browser)[1], PageRow::Empty { title, .. } if title == "Start a search")
        );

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
        assert!(rows.contains(&PageRow::ShelfTitle("More picks".into())));
        assert!(
            !rows.iter().any(|row| matches!(row, PageRow::More(_))),
            "a part without a cursor ends the feed"
        );
    }

    #[test]
    fn a_stale_continuation_is_dropped_and_a_failed_one_can_be_retried() {
        let (mut browser, key) = loaded_with_cursor("page-2");
        let (cursor, _) = browser.begin_more(&key).unwrap();

        browser.finish_more(key.clone(), "an-older-cursor", next_part("Stale"));
        assert!(!rows(&browser).contains(&PageRow::ShelfTitle("Stale".into())));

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

    fn search_part(ids: &[&str], title: &str, cursor: Option<&str>) -> CatalogPage {
        CatalogPage {
            id: "search".into(),
            title: "Search".into(),
            shelves: vec![CatalogShelf {
                id: "songs".into(),
                title: title.into(),
                items: ids
                    .iter()
                    .map(|id| item(CatalogItemKind::Song, id, Some(id)))
                    .collect(),
                layout: Default::default(),
            }],
            next_cursor: cursor.map(Into::into),
            ..Default::default()
        }
    }

    fn songs_search(first: CatalogPage) -> (Browser, CatalogKey) {
        let mut browser = Browser::new();
        browser.navigate(Route::Search);
        browser.submit_search("query");
        browser.select_filter(SearchFilter::Songs);
        let key = browser.current_key().unwrap();
        browser.begin(&key, false);
        browser.finish(key.clone(), answer(first));
        (browser, key)
    }

    fn shelf_track_ids(browser: &Browser) -> Vec<Vec<String>> {
        rows(browser)
            .iter()
            .filter_map(|row| match row {
                PageRow::TrackShelf(tracks) => {
                    Some(tracks.iter().map(|track| track.id.clone()).collect())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_search_continuation_extends_its_shelf_without_a_second_heading() {
        let (mut browser, key) = songs_search(search_part(&["a", "b"], "Songs", Some("page-2")));
        let (cursor, _) = browser.begin_more(&key).unwrap();
        browser.finish_more(
            key,
            &cursor,
            answer(search_part(&["b", "c"], "Songs", Some("page-3"))),
        );

        let rows = rows(&browser);
        let headings = rows
            .iter()
            .filter(|row| matches!(row, PageRow::ShelfTitle(_)))
            .count();
        assert_eq!(headings, 1);
        assert_eq!(shelf_track_ids(&browser), vec![vec!["a", "b", "c"]]);
        assert_eq!(rows.last(), Some(&PageRow::More(MoreRow::Available)));
    }

    #[test]
    fn an_account_continuation_extends_its_shelf_the_same_way() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        assert!(browser.begin_personal(&key, false));
        browser.finish_personal(
            key.clone(),
            Ok(search_part(&["a"], "Songs", Some("page-2"))),
        );
        let (cursor, _) = browser.begin_more(&key).unwrap();
        browser.finish_more_personal(key, &cursor, Ok(search_part(&["a", "b"], "Songs", None)));
        assert_eq!(shelf_track_ids(&browser), vec![vec!["a", "b"]]);
    }

    #[test]
    fn a_shelf_reusing_an_id_under_another_title_keeps_its_own_heading() {
        let (mut browser, key) = songs_search(search_part(&["a"], "Songs", Some("page-2")));
        let (cursor, _) = browser.begin_more(&key).unwrap();
        browser.finish_more(key, &cursor, answer(search_part(&["b"], "Videos", None)));
        let rows = rows(&browser);
        assert!(rows.contains(&PageRow::ShelfTitle("Songs".into())));
        assert!(rows.contains(&PageRow::ShelfTitle("Videos".into())));
    }

    #[test]
    fn a_part_that_adds_nothing_waits_for_a_person_before_fetching_again() {
        let (mut browser, key) = songs_search(search_part(&["a"], "Songs", Some("page-2")));
        let (cursor, _) = browser
            .begin_more_at_end(&key)
            .expect("a page that can grow");
        browser.finish_more(
            key.clone(),
            &cursor,
            answer(search_part(&["a"], "Songs", Some("page-3"))),
        );

        assert!(
            browser.begin_more_at_end(&key).is_none(),
            "reaching the end again must not fetch"
        );
        assert_eq!(
            rows(&browser).last(),
            Some(&PageRow::More(MoreRow::Available)),
            "the button is still there"
        );
        let (cursor, _) = browser.begin_more(&key).expect("a person can still ask");
        assert_eq!(cursor, "page-3");
        browser.finish_more(
            key.clone(),
            &cursor,
            answer(search_part(&["b"], "Songs", Some("page-4"))),
        );
        assert!(
            browser.begin_more_at_end(&key).is_some(),
            "growing again rearms the end of the list"
        );
    }

    #[test]
    fn a_cursor_that_returns_itself_with_nothing_new_ends_the_page() {
        let (mut browser, key) = songs_search(search_part(&["a"], "Songs", Some("page-2")));
        let (cursor, _) = browser.begin_more(&key).unwrap();
        browser.finish_more(
            key,
            &cursor,
            answer(search_part(&["a"], "Songs", Some("page-2"))),
        );
        assert!(!rows(&browser)
            .iter()
            .any(|row| matches!(row, PageRow::More(_))));
    }

    #[test]
    fn reaching_the_end_does_not_retry_a_failure() {
        let (mut browser, key) = loaded_with_cursor("page-2");
        let (cursor, _) = browser.begin_more_at_end(&key).unwrap();
        browser.finish_more(
            key.clone(),
            &cursor,
            Err(TransportError::Remote {
                code: "catalogUnavailable".into(),
                message: "timed out upstream".into(),
            }),
        );
        assert!(browser.begin_more_at_end(&key).is_none());
        assert!(
            browser.begin_more(&key).is_some(),
            "the button still retries"
        );
    }

    #[test]
    fn downloads_show_what_was_read_and_say_why_when_nothing_was() {
        let mut browser = Browser::new();
        browser.navigate(Route::Downloads);
        assert_eq!(
            browser.current_key(),
            None,
            "downloads read no catalog page"
        );

        let mut facts = ShellFacts::default();
        assert!(matches!(browser.rows(&facts)[2], PageRow::Loading { .. }));

        let track = DownloadedTrack {
            video_id: "dQw4w9WgXcQ".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            bytes: 3 * 1024 * 1024,
            available: true,
            imported: true,
        };
        facts.downloads = DownloadsState::Read(vec![track.clone()]);
        facts.downloads_busy = true;
        let rows = browser.rows(&facts);
        assert_eq!(rows[1], PageRow::DownloadsToolbar { busy: true });
        assert_eq!(rows[2], PageRow::Download(track));

        facts.downloads = DownloadsState::Read(Vec::new());
        assert!(matches!(
            &browser.rows(&facts)[2],
            PageRow::Empty { title, .. } if title == "No downloaded files"
        ));

        facts.downloads = DownloadsState::Failed("store unavailable".into());
        assert!(matches!(
            &browser.rows(&facts)[2],
            PageRow::Failure { detail, .. } if detail == "store unavailable"
        ));
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(size_text(0), "0 KB");
        assert_eq!(size_text(1), "1 KB");
        assert_eq!(size_text(512 * 1024), "512 KB");
        assert_eq!(size_text(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
    }

    #[test]
    fn signed_in_home_shows_personal_shelves_without_a_guest_badge() {
        let mut browser = Browser::new();
        let key = browser.current_key().unwrap();
        assert!(browser.begin_personal(&key, false));
        browser.finish_personal(key, Ok(home_page()));
        let facts = ShellFacts {
            account: Some("Listener".into()),
            ..Default::default()
        };
        let rows = browser.rows(&facts);
        assert!(!rows.contains(&PageRow::GuestNotice));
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
        assert!(!rows.contains(&PageRow::GuestNotice));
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
        assert!(
            matches!(rows.iter().find(|row| matches!(row, PageRow::PlayAll(_))), Some(PageRow::PlayAll(tracks)) if tracks.len() == 1)
        );
        let tracks = rows
            .iter()
            .filter_map(|row| match row {
                PageRow::Track { track, context } => Some((track, context)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].0.video_id, "a");
        assert_eq!(tracks[0].1.len(), 1);
    }
}

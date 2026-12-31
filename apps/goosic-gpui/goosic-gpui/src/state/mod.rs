//! C2. Hold one `gpui::Entity<ShellState>` per session. Screens read snapshots and
//! call the mapped operations inside entity updates, then carry out `take_orders`.
//! An order to play is never a lease: the player asks Rust for one first.
//! Source locations in operations.rs refer to Goosic.Windows/ViewModels at 52e26a1.
use goosic_protocol::{AccountsSnapshot, PlaybackState, SettingsSnapshot};
use goosic_shell_support::announcements::SwitchedOff;
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::SearchFilter;
use goosic_shell_support::track_order::TrackOrder;
use goosic_shell_support::{player_text, queue_engine::QueueEngine};
use std::borrow::Cow;
use std::collections::HashMap;
use std::num::NonZeroU64;

mod accounts;
mod library;
mod listen_later;
mod lyrics;
mod navigation;
mod operations;
mod pins;
mod place;
mod playing;
mod preferences;
mod quick;
mod snapshots;
mod way_back;
pub use listen_later::later_item;

pub use library::{
    Heard, Library, PlaylistIntent, Playlists, Portrait, PortraitScope, LIKED_MUSIC,
};
pub use lyrics::{Lyrics, Words};
pub use place::{Place, Section};
pub use playing::Order;
pub use preferences::QueueVersion;
pub use quick::Kept;
pub use way_back::WayBackText;

#[derive(Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    Current,
    Available(String),
    Failed,
}

/// The account snapshot includes the profile UUID. No web credentials belong here.
#[derive(Default)]
pub struct ShellState {
    pub accounts_failed: bool,
    pub settings_failed: bool,
    accounts_read: Option<uuid::Uuid>,
    settings_read: Option<uuid::Uuid>,
    pub accounts: Option<AccountsSnapshot>,
    connection: Option<navigation::Connection>,
    pending: Option<navigation::Pending>,
    revision: u64,
    pub page_failed: bool,
    failed: Option<navigation::Failed>,
    pub route: String,
    pub history: Vec<String>,
    pub page: Option<goosic_shell_support::catalog::PageView>,
    pub next_cursor: Option<String>,
    page_epoch: Option<u64>,
    /// The last search submitted, which opening Search again returns to.
    search_query: String,
    search_filter: Option<SearchFilter>,
    queue: QueueEngine,
    ways_back: goosic_shell_support::queue_engine::QueuesLeft<way_back::Waiting>,
    /// What the last Clear took, until it is undone.
    ways_back_cleared: Option<goosic_shell_support::queue_engine::QueuesLeft<way_back::Waiting>>,
    /// Changes with them, so that they are written again.
    ways_back_version: u64,
    later: listen_later::Later,
    quick: quick::Quick,
    /// What was played lately, the newest first.
    heard: Vec<Track>,
    /// The song behind each of the queue's entries.
    entries: HashMap<u64, Track>,
    /// The albums looked up for songs that came without one, by video id: the album's id and
    /// name, or `None` while it is being asked for and for a song that is on no album.
    albums: HashMap<String, Option<(String, String)>>,
    orders: Vec<Order>,
    /// The page is playing an advertisement, by the player's last acknowledged sample.
    pub advertisement: bool,
    /// Populated only from a service acknowledgement, never from an optimistic click.
    pub player: Option<PlaybackState>,
    pub lyrics: Lyrics,
    /// Features left off for now by a published switch.
    switched_off: SwitchedOff,
    pub settings: Option<SettingsSnapshot>,
    pub update: UpdateStatus,

    /// The first page to open, while who is signed in and what they chose are read.
    starting: Option<String>,
    start_at: Option<Place>,
    started: bool,
    saved_queue: Option<String>,

    host: accounts::Host,
    /// The profile the host was last told to open.
    open_profile: Option<String>,
    /// Commands for the account's profile, until it is open.
    waiting: Vec<crate::web_host::protocol::Command>,
    last_request: u64,
    asked: HashMap<NonZeroU64, library::Asked>,
    work: Option<accounts::Work>,
    /// The active account's session ended. It keeps its place until it signs in again.
    pub session_expired: bool,
    pub library: Library,
    changing: Vec<crate::web_host::protocol::Change>,
    created: Option<(String, String)>,
    /// Pages the account answered, shown at once on the next visit. In memory only.
    copies: HashMap<String, navigation::Copy>,

    /// The page on screen came from the account's reader, and so does the rest of it.
    page_is_personal: bool,
    /// The rest of the page went with the host that was reading it.
    page_cut_short: bool,
    /// The playlist entry each row of the page is, when the account may edit it.
    row_entries: Vec<Option<String>>,
    /// Source row identity changes independently of the display's local sort/filter.
    row_revision: u64,
    shown_playlist: Option<String>,
    pub track_order: TrackOrder,
    pub track_filter: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable(pub &'static str);

/// One row of a page by the song it holds, for what is chosen after the rows may have moved.
#[derive(Debug, Clone)]
pub struct PageRow {
    /// An entry's id means something only in its own playlist.
    route: String,
    video_id: String,
    title: String,
    /// The playlist entry the row is, when the page names them.
    entry: Option<String>,
    /// Which of the rows that answer to these it is, and how many there were: without entries,
    /// two copies of a song cannot be told apart once one has come or gone.
    copy: usize,
    copies: usize,
    /// Where it was when it was chosen.
    place: usize,
}

impl ShellState {
    /// The count shown for ShellViewModel.LoadMoreAsync and the current page.
    pub fn song_count(&self) -> Option<String> {
        let page = self.page.as_ref()?;
        self.listed_song_count(&page.listed_tracks())
    }

    /// Count an already-projected full list (not just the rows matching Find). Artist
    /// pages can merge and deduplicate top-song shelves to produce this list, so a
    /// render which already owns it need not rebuild it just for the count.
    pub fn listed_song_count(&self, tracks: &[Track]) -> Option<String> {
        let page = self.page.as_ref()?;
        Some(player_text::song_count(
            tracks.len(),
            page.truncated || self.next_cursor.is_some(),
        ))
    }

    /// The page's songs as the listener ordered and searched them, each with its place in the
    /// page's own list.
    pub fn rows(&self) -> Vec<(usize, Track)> {
        let (tracks, rows) = self.listed_rows();
        rows.into_iter()
            .map(|row| (row, tracks[row].clone()))
            .collect()
    }

    /// The same without a copy of any song: the page's own list and each row's place
    /// in it, for actions that need the materialized order.
    pub fn listed_rows(&self) -> (Cow<'_, [Track]>, Vec<usize>) {
        let (tracks, order) = self.listed_view();
        let rows = order.unwrap_or_else(|| (0..tracks.len()).collect());
        (tracks, rows)
    }

    /// The render projection. Natural order is implicit (None); an active sort or
    /// filter uses the shared order, including Some(empty) for a query with no hits.
    /// A long unfiltered page need not allocate an identity index for every track
    /// before the view builds only its visible rows.
    pub fn listed_view(&self) -> (Cow<'_, [Track]>, Option<Vec<usize>>) {
        let Some(page) = &self.page else {
            return Default::default();
        };
        let tracks = page.listed_tracks();
        let rows = self
            .is_reordered()
            .then(|| self.track_order.rows(&tracks, &self.track_filter));
        (tracks, rows)
    }

    /// The current source list identity, independent of the local sort or Find filter.
    pub fn row_revision(&self) -> u64 {
        self.row_revision
    }

    pub fn row_entries(&self) -> &[Option<String>] {
        &self.row_entries
    }

    fn rows_changed(&mut self) {
        self.row_revision = self
            .row_revision
            .checked_add(1)
            .expect("row revision exhausted");
    }

    /// The row at this place in the page's own list, if `track` is what it holds.
    pub fn page_row(&self, place: usize, track: &Track) -> Option<PageRow> {
        let mut row = PageRow {
            route: self.route.clone(),
            video_id: track.video_id.clone(),
            title: track.title.clone(),
            entry: self.row_entries.get(place).cloned().flatten(),
            copy: 0,
            copies: 0,
            place,
        };
        let places = self.places_like(&row);
        row.copy = places.iter().position(|one| *one == place)?;
        row.copies = places.len();
        Some(row)
    }

    /// Where the row is in the page's own list now, or nothing once that is not certain.
    pub fn place_of(&self, row: &PageRow) -> Option<usize> {
        let places = self.places_like(row);
        (self.route == row.route && places.len() == row.copies).then(|| places[row.copy])
    }

    /// Every place in the list on screen that answers to its entry, or to its song when it had none.
    fn places_like(&self, row: &PageRow) -> Vec<usize> {
        let entry = |place| self.row_entries.get(place).cloned().flatten();
        let mut places = self.copies_of(row);
        places.retain(|place| row.entry.is_none() || entry(*place) == row.entry);
        places
    }

    /// Every place in the list on screen that holds the row's song.
    fn copies_of(&self, row: &PageRow) -> Vec<usize> {
        let tracks = self.page.as_ref().map(|page| page.listed_tracks());
        tracks
            .iter()
            .flat_map(|tracks| tracks.iter().enumerate())
            .filter(|(_, track)| track.video_id == row.video_id)
            .map(|(place, _)| place)
            .collect()
    }

    /// Where the row is among those shown. To play it any copy of its song will do, so one that
    /// cannot be told from another is the nearest to where it was.
    fn shown_row(&self, row: &PageRow) -> Option<usize> {
        let shown = self.listed_rows().1;
        let index = |place: usize| shown.iter().position(|one| *one == place);
        if let Some(index) = self.place_of(row).and_then(index) {
            return Some(index);
        }
        let mut copies = self.copies_of(row);
        copies.retain(|_| self.route == row.route);
        copies.sort_by_key(|place| place.abs_diff(row.place));
        copies.into_iter().find_map(index)
    }

    /// Does what was chosen for a row to wherever it is now, and nothing once it has gone.
    pub fn at_row(&mut self, row: &PageRow, act: impl FnOnce(&mut Self, usize)) {
        match self.place_of(row) {
            Some(place) => act(self, place),
            None => self.say_moved(row),
        }
    }

    fn say_moved(&mut self, row: &PageRow) {
        self.say(format!("The list changed. Choose “{}” again.", row.title));
    }

    /// A sort or a search hides the list's own order, so it cannot be edited meanwhile.
    pub fn is_reordered(&self) -> bool {
        self.track_order != TrackOrder::Custom || !self.track_filter.trim().is_empty()
    }
}

/// Settings as they come, but for the choice to hide explicit songs.
#[cfg(test)]
pub(crate) fn settings_hiding_explicit(hidden: bool) -> SettingsSnapshot {
    serde_json::from_value(serde_json::json!({
        "theme":"system","volume":1.0,"muted":false,"autoplay":true,
        "lastRoute":"home","queueVisible":false,"shuffle":false,"repeatMode":"off",
        "importedFromLegacy":false,"legacyAvailable":false,"hideExplicit":hidden
    }))
    .unwrap()
}

#[cfg(test)]
mod tests {
    mod account;
    mod continuation;
    mod mapping;
    mod navigation;
    mod pages;
    mod player;
    mod queue;
    mod search;
}

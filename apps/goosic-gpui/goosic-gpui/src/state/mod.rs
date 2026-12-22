//! C2. Hold one `gpui::Entity<ShellState>` per session. Screens read snapshots and
//! call the mapped operations inside entity updates, then carry out `take_orders`.
//! An order to play is never a lease: the player asks Rust for one first.
//! Source locations in operations.rs refer to Goosic.Windows/ViewModels at 52e26a1.
use goosic_protocol::{AccountsSnapshot, PlaybackState, SettingsSnapshot};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::SearchFilter;
use goosic_shell_support::track_order::TrackOrder;
use goosic_shell_support::{player_text, queue_engine::QueueEngine};
use std::borrow::Cow;
use std::collections::HashMap;
use std::num::NonZeroU64;

mod accounts;
mod library;
mod lyrics;
mod navigation;
mod operations;
mod place;
mod playing;
mod preferences;
mod snapshots;

pub use library::{Library, Playlists, LIKED_MUSIC};
pub use lyrics::{Lyrics, Words};
pub use place::{Place, Section};
pub use playing::Order;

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
    failed: Option<(String, navigation::Direction)>,
    pub route: String,
    pub history: Vec<String>,
    pub page: Option<goosic_shell_support::catalog::PageView>,
    pub next_cursor: Option<String>,
    page_epoch: Option<u64>,
    /// The last search submitted, which opening Search again returns to.
    search_query: String,
    search_filter: Option<SearchFilter>,
    queue: QueueEngine,
    /// The song behind each of the queue's entries.
    entries: HashMap<u64, Track>,
    orders: Vec<Order>,
    /// The page is playing an advertisement, by the player's last acknowledged sample.
    pub advertisement: bool,
    /// Populated only from a service acknowledgement, never from an optimistic click.
    pub player: Option<PlaybackState>,
    pub lyrics: Lyrics,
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
    shown_playlist: Option<String>,
    play_when_shown: Option<(String, bool)>,
    pub track_order: TrackOrder,
    pub track_filter: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable(pub &'static str);

impl ShellState {
    /// The count shown for ShellViewModel.LoadMoreAsync and the current page.
    pub fn song_count(&self) -> Option<String> {
        let page = self.page.as_ref()?;
        Some(player_text::song_count(
            page.tracks.len(),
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

    /// The same without a copy of any song, for a page that draws only some of them: the page's
    /// own list, and each row's place in it.
    pub fn listed_rows(&self) -> (Cow<'_, [Track]>, Vec<usize>) {
        let Some(page) = &self.page else {
            return Default::default();
        };
        let tracks = page.listed_tracks();
        let rows = self.track_order.rows(&tracks, &self.track_filter);
        (tracks, rows)
    }

    /// A sort or a search hides the list's own order, so it cannot be edited meanwhile.
    pub fn is_reordered(&self) -> bool {
        self.track_order != TrackOrder::Custom || !self.track_filter.trim().is_empty()
    }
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

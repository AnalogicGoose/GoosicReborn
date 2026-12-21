//! C2. Hold one `gpui::Entity<ShellState>` per session. Screens read snapshots and
//! call the mapped operations inside entity updates. Only the coordinator may
//! translate queue effects into service requests. A Play effect is never a lease.
//! Source locations in operations.rs refer to Goosic.Windows/ViewModels at 52e26a1.
use goosic_protocol::{AccountsSnapshot, LyricsDocument, PlaybackState, SettingsSnapshot};
use goosic_shell_support::{player_text, queue_engine::QueueEngine};

mod navigation;
mod operations;
mod snapshots;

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
    pub route: String,
    pub history: Vec<String>,
    pub page: Option<goosic_shell_support::catalog::PageView>,
    pub next_cursor: Option<String>,
    page_epoch: Option<u64>,
    queue: QueueEngine,
    /// Populated only from a service acknowledgement, never from an optimistic click.
    pub player: Option<PlaybackState>,
    pub lyrics: Option<LyricsDocument>,
    pub settings: Option<SettingsSnapshot>,
    pub update: UpdateStatus,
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
}

#[cfg(test)]
mod tests {
    mod continuation;
    mod mapping;
    mod navigation;
    mod pages;
    mod player;
    mod queue;
}

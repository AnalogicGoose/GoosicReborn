//! Reads the signed announcements file while Goosic runs: what to tell the listener, and which
//! features to leave off. What is believed is `goosic_shell_support::announcements`'s; this fetches
//! it, keeps the last good copy and says what follows from it today.
//!
//! The request is anonymous, like the update check: no cookies, and nothing about the listener. The
//! "Announcements" setting hides the cards; the file is still read, because a feature is switched
//! off for a fault that does not care about the setting.

use std::path::PathBuf;
use std::time::Duration;

use goosic_shell_support::announcements::{self as news, Announcement, Board, SwitchedOff};
use goosic_shell_support::updates::parse_release_version;
use gpui::{App, Global};

use crate::preferences::Preferences;

const PUBLISHED: &str =
    "https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/announcements.json";
const PREVIEW: &str = "https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/announcements-preview.json";
/// The first read never competes with the first page for the network.
const SETTLES: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_secs(4 * 60 * 60);
const SEEN_KEPT: usize = 100;

const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

#[derive(Default)]
pub struct Notices {
    board: Board,
    off: SwitchedOff,
}

impl Global for Notices {}

fn build() -> Option<u64> {
    parse_release_version(option_env!("GOOSIC_VERSION")?)?.build_number()
}

impl Notices {
    pub fn switched_off(cx: &App) -> SwitchedOff {
        cx.try_global::<Self>()
            .map(|held| held.off)
            .unwrap_or_default()
    }

    /// The announcement waiting to be shown, if the listener wants them.
    pub fn waiting(cx: &App) -> Option<Announcement> {
        let held = cx.try_global::<Self>()?;
        if held.board.announcements.is_empty() || !Preferences::get(cx).announcements {
            return None;
        }
        let today = crate::christmas::today()?;
        let seen = &Preferences::get(cx).seen_announcements;
        held.board.next(today, PLATFORM, build(), seen).cloned()
    }

    /// Remembers that this one was shown, so it is not shown again.
    pub fn seen(id: &str, cx: &mut App) {
        Preferences::change(cx, |kept| {
            kept.seen_announcements.push(id.to_owned());
            let spare = kept.seen_announcements.len().saturating_sub(SEEN_KEPT);
            kept.seen_announcements.drain(..spare);
        });
    }

    /// Takes a board unless it is older than the one held, and reads what is off today.
    pub(crate) fn take(board: Option<Board>, cx: &mut App) {
        let held = cx.default_global::<Self>();
        if let Some(board) = board {
            if board.sequence >= held.board.sequence {
                held.board = board;
            }
        }
        if let Some(today) = crate::christmas::today() {
            held.off = held.board.switched_off(today, PLATFORM, build());
        }
    }
}

/// Where the last good copy is kept, so that it holds while offline.
fn kept() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("announcements.json"))
}

/// Reads the copy kept from last time, then looks for a newer one now and every few hours. A
/// development build asks for nothing unless `GOOSIC_ANNOUNCEMENTS_PREVIEW` is set, which also
/// reads the preview file in place of the published one.
pub fn follow(cx: &mut App) {
    let key = news::PUBLIC_KEY.trim();
    let preview = std::env::var_os("GOOSIC_ANNOUNCEMENTS_PREVIEW").is_some();
    if key.is_empty() || (build().is_none() && !preview) {
        return;
    }
    let url = if preview { PREVIEW } else { PUBLISHED };
    // A preview never becomes the copy kept for the published file.
    let file = kept().filter(|_| !preview);
    let held = file
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| news::open(&text, key).ok());
    Notices::take(held, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLES).await;
        loop {
            let found = cx
                .background_executor()
                .spawn(async move { read(url) })
                .await;
            let file = file.clone();
            cx.update(|cx| {
                let found = found.and_then(|text| {
                    let board = news::open(&text, key).map_err(|error| error.to_string())?;
                    if board.sequence < cx.default_global::<Notices>().board.sequence {
                        return Err("an older announcements file was refused".into());
                    }
                    if let Some(file) = file {
                        crate::files::save(file, text.into_bytes());
                    }
                    Ok(board)
                });
                // Also run without a new file, so that dates take effect while Goosic runs.
                Notices::take(
                    found
                        .inspect_err(|error| log::warn!("announcements not read: {error}"))
                        .ok(),
                    cx,
                );
            });
            cx.background_executor().timer(AGAIN).await;
        }
    })
    .detach();
}

fn read(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("Goosic")
        .build()
        .into();
    let answer = agent.get(url).call().map_err(|error| error.to_string())?;
    answer
        .into_body()
        .into_with_config()
        .limit(news::MAX_BYTES)
        .read_to_string()
        .map_err(|error| error.to_string())
}

//! The queue the last choice replaced, kept with its songs until the listener returns to it or
//! has settled into the new one. The rule is `goosic_shell_support::queue_engine::WayBack`.
use std::collections::HashMap;

use super::{Order, ShellState};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::playback::time_text;
use goosic_shell_support::queue_engine::{Command, WayBack};

pub(super) struct Waiting {
    way: WayBack,
    tracks: HashMap<u64, Track>,
    /// The song the listener was on.
    song: Track,
    /// Where they were in it, once the player has said.
    position: Option<f64>,
    /// The player has not left that song yet, so what it says next is about it.
    leaving: bool,
}

/// What the way back is called on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct WayBackText {
    pub title: String,
    pub detail: String,
    pub thumbnail: Option<String>,
}

impl ShellState {
    /// What `command` would replace, taken before the queue handles it. A queue that already waits
    /// is the one to return to: the songs tried since are not.
    pub(super) fn leave_queue(&mut self, command: &Command) {
        let Some(way) = self.queue.way_back_from(command) else {
            return;
        };
        if let Some(waiting) = &mut self.way_back {
            waiting.way.wait_from(&self.queue);
            return;
        }
        let Some(song) = self.queue_track(way.current_entry_id()).cloned() else {
            return;
        };
        let tracks = way
            .entry_ids()
            .filter_map(|id| Some((id, self.queue_track(id)?.clone())))
            .collect();
        self.way_back = Some(Waiting {
            way,
            tracks,
            song,
            position: None,
            leaving: true,
        });
    }

    /// Lets the old queue go once the new one has played for long enough.
    pub(super) fn settle_way_back(&mut self) {
        if let Some(waiting) = &mut self.way_back {
            if !self.queue.way_back_waits(&mut waiting.way) {
                self.way_back = None;
            }
        }
    }

    /// The player is leaving a song, `position` seconds in.
    pub fn left_song(&mut self, video_id: &str, position: Option<f64>) {
        if let Some(waiting) = self.way_back.as_mut().filter(|waiting| waiting.leaving) {
            waiting.leaving = false;
            if waiting.song.video_id == video_id {
                waiting.position = position;
            }
        }
    }

    pub fn way_back(&self) -> Option<WayBackText> {
        let waiting = self.way_back.as_ref()?;
        let song = &waiting.song;
        let at = waiting.position.map(|at| format!("{} in", time_text(at)));
        let (title, about) = match waiting.way.source_title() {
            Some(source) => (source.to_owned(), &song.title),
            None => (song.title.clone(), &song.artist),
        };
        let about = Some(about.clone()).filter(|about| !about.is_empty());
        Some(WayBackText {
            title: format!("Back to {title}"),
            detail: about.into_iter().chain(at).collect::<Vec<_>>().join(", "),
            thumbnail: song.thumbnail.clone(),
        })
    }

    pub fn forget_way_back(&mut self) {
        self.way_back = None;
    }

    /// Puts the old queue back, and returns the song to play and where in it. The caller plays it,
    /// because an ordinary play order starts a song from its beginning.
    pub fn go_back_to_queue(&mut self) -> Option<(Track, Option<f64>)> {
        if self.way_back.is_none() || !self.may_change_track() {
            return None;
        }
        let waiting = self.way_back.take()?;
        self.entries.extend(waiting.tracks);
        let outcome = self.queue.go_back(waiting.way);
        self.apply(outcome, Vec::new());
        self.orders.retain(|order| !matches!(order, Order::Play(_)));
        Some((waiting.song, waiting.position))
    }
}

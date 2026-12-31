//! The queues that later choices replaced, kept with their songs for the listener to return to. The
//! rule is `goosic_shell_support::queue_engine::QueuesLeft`.
use std::collections::HashMap;

use super::{Order, ShellState};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::playback::time_text;
use goosic_shell_support::queue_engine::{QueuesLeft, WayBack};
use goosic_shell_support::saved_queue::LeftQueue;

/// What the notice says after a Clear.
const CLEARED: &str = "Cleared the queues you left.";

#[derive(Debug)]
pub(super) struct Waiting {
    tracks: HashMap<u64, Track>,
    /// The song the listener was on.
    song: Track,
    /// Where they were in it, once the player has said.
    position: Option<f64>,
    /// The player has not left that song yet, so what it says next is about it.
    leaving: bool,
}

/// What a way back is called on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct WayBackText {
    pub title: String,
    pub detail: String,
    pub thumbnail: Option<String>,
}

impl ShellState {
    /// The queue `way` is taken from, with the songs it needs to come back.
    pub(super) fn waiting(&self, way: &WayBack) -> Option<Waiting> {
        let song = self.queue_track(way.current_entry_id())?.clone();
        let tracks = way
            .entry_ids()
            .filter_map(|id| Some((id, self.queue_track(id)?.clone())))
            .collect();
        Some(Waiting {
            tracks,
            song,
            position: None,
            leaving: true,
        })
    }

    /// The player is leaving a song, `position` seconds in.
    pub fn left_song(&mut self, video_id: &str, position: Option<f64>) {
        let Some(waiting) = self.ways_back.last_mut().filter(|waiting| waiting.leaving) else {
            return;
        };
        waiting.leaving = false;
        let position = position.filter(|_| waiting.song.video_id == video_id);
        waiting.position = position;
        self.ways_back_version += 1;
    }

    /// The queues there is a way back to, as they are kept between launches.
    pub(super) fn left_queues(&self) -> Vec<LeftQueue> {
        let left = |(way, waiting): (&WayBack, &Waiting)| {
            let current = way.current_entry_id();
            let ids: Vec<u64> = way
                .entry_ids()
                .filter(|id| waiting.tracks.contains_key(id))
                .collect();
            LeftQueue {
                index: ids.iter().position(|id| *id == current).unwrap_or(0),
                tracks: ids.iter().map(|id| waiting.tracks[id].clone()).collect(),
                source_title: way.source_title().map(str::to_owned),
                source_key: way.source_key().map(str::to_owned),
                shuffle: way.is_shuffled(),
                cleared_on_purpose: way.is_cleared_on_purpose(),
                position: waiting.position.map(|at| (at.max(0.) * 1000.) as u64),
            }
        };
        self.ways_back.iter().map(left).collect()
    }

    /// Puts back the ways there were in the last run. None of them plays until it is chosen.
    pub(super) fn restore_ways_back(&mut self, left: Vec<LeftQueue>) {
        for left in left {
            let way = self.queue.way_back_to(
                left.queue_tracks(),
                left.index,
                (left.source_title, left.source_key),
                left.shuffle,
                left.cleared_on_purpose,
            );
            let Some((way, added)) = way else { continue };
            let tracks: HashMap<u64, Track> = added
                .into_iter()
                .map(|added| (added.entry, left.tracks[added.input].clone()))
                .collect();
            let song = tracks[&way.current_entry_id()].clone();
            // Where they were belongs to that song alone, and it may be gone.
            let same = song.video_id == left.tracks[left.index].video_id;
            let waiting = Waiting {
                song,
                tracks,
                position: left.position.filter(|_| same).map(|at| at as f64 / 1000.),
                leaving: false,
            };
            self.ways_back.restore(way, waiting);
        }
    }

    /// The queues there is a way back to, the last one first.
    pub fn ways_back(&self) -> Vec<WayBackText> {
        let text = |(way, waiting): (&WayBack, &Waiting)| {
            let song = &waiting.song;
            let at = waiting.position.map(|at| format!("{} in", time_text(at)));
            let (title, about) = match way.source_title() {
                Some(source) => (source.to_owned(), &song.title),
                None => (song.title.clone(), &song.artist),
            };
            let about = Some(about.clone()).filter(|about| !about.is_empty());
            WayBackText {
                title,
                detail: about.into_iter().chain(at).collect::<Vec<_>>().join(", "),
                thumbnail: song.thumbnail.clone(),
            }
        };
        self.ways_back.iter().map(text).collect()
    }

    /// Forgets them for good, and what Undo would bring back, because another account is on.
    pub(super) fn forget_ways_back(&mut self) {
        self.ways_back = QueuesLeft::default();
        self.ways_back_cleared = None;
        self.ways_back_version += 1;
    }

    /// The listener's own Clear, which can be undone while the notice about it is up.
    pub fn clear_ways_back(&mut self) {
        if self.ways_back.is_empty() {
            return;
        }
        self.ways_back_cleared = Some(std::mem::take(&mut self.ways_back));
        self.ways_back_version += 1;
        self.say(CLEARED);
    }

    /// Whether the notice `said` is the one Undo answers.
    pub fn can_undo_ways_back(&self, said: &str) -> bool {
        said == CLEARED && self.ways_back_cleared.is_some()
    }

    pub fn undo_ways_back(&mut self) {
        if let Some(cleared) = self.ways_back_cleared.take() {
            self.ways_back.put_back(cleared, &self.queue);
            self.ways_back_version += 1;
            self.say("The queues you left are back.");
        }
    }

    /// Puts the queue at `place` among them back, keeps the one that was playing in its turn, and
    /// returns the song to play and where in it. The caller plays it, because an ordinary play order
    /// starts a song from its beginning.
    pub fn go_back_to_queue(&mut self, place: usize) -> Option<(Track, Option<f64>)> {
        if self.ways_back.is_empty() || !self.may_change_track() {
            return None;
        }
        let was = self.queue.way_back();
        let was = was.and_then(|way| Some((self.waiting(&way)?, way)));
        let (way, waiting) = self.ways_back.take(place)?;
        self.entries.extend(waiting.tracks);
        let outcome = self.queue.go_back(way);
        if let Some((left, way)) = was {
            self.ways_back.keep(way, left, &self.queue);
        }
        self.apply(outcome, Vec::new());
        self.orders.retain(|order| !matches!(order, Order::Play(_)));
        Some((waiting.song, waiting.position))
    }
}

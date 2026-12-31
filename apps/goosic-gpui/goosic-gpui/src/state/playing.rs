//! The listening queue: sends commands to the shared engine, keeps the songs its entries stand
//! for, answers its requests for recommendations, and leaves for the player what only it can do.
//!
//! An [`Order`] is not permission. The player still asks Rust for the lease before any sound.
use super::{snapshots::Reply, ShellState};
use goosic_protocol::{CatalogPage, PreferencesPatch, RequestPayload};
use goosic_shell_support::announcements::SwitchedOff;
use goosic_shell_support::catalog::{CardAction, PageView, Track};
use goosic_shell_support::queue_engine::{
    Command, Effect, Outcome, QueueControls, QueueTrack, Snapshot,
};

/// What the queue asks of the player and the screen, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Play(Track),
    SeekToStart,
    StopForSleep,
    /// Stop, give the lease back, and answer with `ShellState::quieted`.
    Quiet,
    /// For the web host, which the player holds.
    Host(crate::web_host::protocol::Command),
    /// A sentence for the listener.
    Say(String),
}

pub(super) fn queued(track: &Track) -> QueueTrack {
    QueueTrack {
        unavailable: track.unavailable,
        ..QueueTrack::new(track.video_id.clone(), track.title.clone())
    }
}

impl ShellState {
    /// Everything asked for since the last call.
    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    pub fn queue(&self) -> Snapshot {
        self.queue.snapshot()
    }

    pub fn queue_controls(&self) -> QueueControls {
        self.queue.controls()
    }

    /// Borrow live occurrence identities for UI actions and Find, without making a display snapshot.
    pub fn queue_entries(&self) -> impl ExactSizeIterator<Item = u64> + '_ {
        self.queue.entry_ids()
    }

    pub fn queue_revision(&self) -> u64 {
        self.queue.revision()
    }

    pub fn queue_current_entry(&self) -> Option<u64> {
        self.queue.current_entry_id()
    }

    /// A virtualized row can borrow its track by occurrence without copying the play order.
    pub fn queue_row(&self, index: usize) -> Option<(u64, &Track, usize)> {
        let id = self.queue.entry_id_at(index)?;
        Some((id, self.queue_track(id)?, self.queue.controls().len))
    }

    pub fn queue_track(&self, entry: u64) -> Option<&Track> {
        self.entries.get(&entry)
    }

    /// The song the queue is on, whether or not it is sounding yet.
    pub fn current_track(&self) -> Option<&Track> {
        self.entries.get(&self.queue.current_entry_id()?)
    }

    /// Looks up the album of a song that came without one, for Go to Album. Cards and music
    /// videos often do not say. The lookup is anonymous, whoever is signed in.
    pub fn ask_album(&mut self, track: &Track) {
        let video_id = &track.video_id;
        if track.album_id.is_some() || video_id.is_empty() || self.albums.contains_key(video_id) {
            return;
        }
        let Some(connection) = self.connection.as_ref() else {
            return;
        };
        let replies = connection.replies.clone();
        let payload = RequestPayload {
            catalog_id: Some(video_id.clone()),
            ..Default::default()
        };
        let asked = video_id.clone();
        self.albums.insert(asked.clone(), None);
        connection
            .client
            .send("catalog.trackAlbum", payload, move |result| {
                let page = result
                    .ok()
                    .filter(|r| r.ok)
                    .and_then(|r| r.payload)
                    .and_then(|p| p.catalog);
                let _ = replies.unbounded_send(Reply::Album(asked, page));
            });
    }

    pub(super) fn album_answered(&mut self, video_id: String, page: Option<CatalogPage>) {
        // A lookup that failed is forgotten, so that opening the menu again retries it.
        let Some(page) = page else {
            self.albums.remove(&video_id);
            return;
        };
        let found = page.tracks.into_iter().next().and_then(|track| {
            let id = track.album_id.filter(|id| !id.is_empty())?;
            Some((id, track.album.unwrap_or_default()))
        });
        self.albums.insert(video_id, found);
    }

    /// `track` with the album that was looked up for it, when it came without one.
    pub fn with_album(&self, track: &Track) -> Track {
        let mut track = track.clone();
        if track.album_id.is_none() {
            if let Some(Some((id, name))) = self.albums.get(&track.video_id) {
                track.album_id = Some(id.clone());
                track.album.clone_from(name);
            }
        }
        track
    }

    /// Whether the page on screen is the list the queue plays, so its Play button pauses it.
    pub fn page_is_queued(&self) -> bool {
        !self.route.is_empty() && self.queue.source_key() == Some(self.route.as_str())
    }

    /// Whether the listener may move to another song now, saying why not. An advertisement is
    /// reported and played: moving on during one would be skipping it by another name.
    pub(super) fn may_change_track(&mut self) -> bool {
        if self.changing_account() {
            self.say("Music waits until the account has changed.");
            return false;
        }
        if self.advertisement {
            self.orders.push(Order::Say(
                "Track changes wait until the advertisement finishes.".into(),
            ));
            return false;
        }
        self.cancel_pending_transport();
        true
    }

    /// Revoke only delayed playback, leaving navigation and recommendation data intact.
    pub fn cancel_pending_transport(&mut self) {
        self.cancel_deferred_play();
        self.queue.cancel_waiting_move();
    }

    /// Applies a command. `carried` holds the songs its tracks came from, in the same order.
    pub(super) fn dispatch(&mut self, command: Command, carried: Vec<Track>) {
        let left = self.queue.way_back_from(&command);
        let left = left.and_then(|way| Some((self.waiting(&way)?, way)));
        if command == Command::Reset {
            self.forget_ways_back();
            self.heard.clear();
        }
        let outcome = self.queue.handle(command);
        if let Some((waiting, way)) = left {
            self.ways_back.keep(way, waiting, &self.queue);
            self.ways_back_version += 1;
        }
        self.apply(outcome, carried);
    }

    /// Takes in what a change of the queue produced.
    pub(super) fn apply(&mut self, outcome: Outcome, carried: Vec<Track>) {
        // While account metadata is unknown, a listener can still choose
        // anonymous music. A new populated queue supersedes the pending
        // checkpoint; it must not reappear after an eventual account Reset.
        // An empty Clear is not a choice: nothing was queued or removed.
        if !outcome.snapshot.entries.is_empty() {
            self.saved_queue = None;
        }
        for added in outcome.added {
            if let Some(track) = carried.get(added.input) {
                self.entries.insert(added.entry, track.clone());
            }
        }
        // While Undo is offered, the cleared songs are kept for it.
        if outcome.snapshot.undo_deadline.is_none() {
            let live = &outcome.snapshot.entries;
            self.entries.retain(|entry, _| live.contains(entry));
        }
        for effect in outcome.effects {
            match effect {
                Effect::Play { entry } => {
                    if let Some(track) = self.entries.get(&entry) {
                        super::quick::remember(&mut self.heard, track);
                        // One song plays: an order nobody has carried out yet is superseded.
                        self.orders.retain(|order| !matches!(order, Order::Play(_)));
                        self.orders.push(Order::Play(track.clone()));
                    }
                }
                Effect::SeekToStart => self.orders.push(Order::SeekToStart),
                Effect::StopForSleep => self.orders.push(Order::StopForSleep),
                Effect::Notice { text } => self.orders.push(Order::Say(text)),
                Effect::SavePreferences { shuffle, repeat } => self.save(PreferencesPatch {
                    shuffle: Some(shuffle),
                    repeat_mode: Some(repeat.raw_value().into()),
                    ..Default::default()
                }),
                Effect::FetchRadio {
                    request,
                    seed_video_id,
                    continuation,
                    account_id,
                } => self.fetch_radio(request, seed_video_id, continuation, account_id),
            }
        }
    }

    fn fetch_radio(
        &mut self,
        request: u64,
        seed: String,
        continuation: Option<String>,
        account_id: Option<String>,
    ) {
        if account_id.is_some() {
            // The engine answers a failed personal radio with the anonymous catalog's.
            if !self.fetch_personal_radio(request, seed, continuation) {
                self.dispatch(Command::RadioFailed { request }, Vec::new());
            }
            return;
        }
        let connection = self.connection.as_ref();
        let Some(connection) = connection else {
            self.dispatch(Command::RadioFailed { request }, Vec::new());
            return;
        };
        let replies = connection.replies.clone();
        let payload = RequestPayload {
            catalog_id: Some(seed),
            continuation,
            ..Default::default()
        };
        // A closed client also answers, with its failure, so the engine is never left waiting.
        connection
            .client
            .send("catalog.radio", payload, move |result| {
                let page = result
                    .ok()
                    .filter(|r| r.ok)
                    .and_then(|r| r.payload)
                    .and_then(|p| p.catalog);
                let _ = replies.unbounded_send(Reply::Radio(request, page));
            });
    }

    pub(super) fn radio_answered(&mut self, request: u64, page: Option<CatalogPage>) {
        let Some(page) = page else {
            self.dispatch(Command::RadioFailed { request }, Vec::new());
            return;
        };
        let songs = self.shown(PageView::from_wire(&page)).tracks;
        self.dispatch(
            Command::RadioLoaded {
                request,
                tracks: songs.iter().map(queued).collect(),
                next_cursor: page.next_cursor.filter(|cursor| !cursor.is_empty()),
            },
            songs,
        );
    }

    /// A page without what the listener asked not to see.
    pub(super) fn shown(&self, page: PageView) -> PageView {
        self.shown_with(page, Vec::new()).0
    }

    /// The same, keeping each song's playlist entry beside it.
    pub(super) fn shown_with(
        &self,
        mut page: PageView,
        mut entries: Vec<Option<String>>,
    ) -> (PageView, Vec<Option<String>>) {
        entries.resize(page.tracks.len(), None);
        if self.settings.as_ref().is_some_and(|s| s.hide_explicit) {
            let tracks = std::mem::take(&mut page.tracks).into_iter().zip(entries);
            (page.tracks, entries) = tracks.filter(|(track, _)| !track.explicit).unzip();
            for shelf in &mut page.shelves {
                shelf.cards.retain(
                    |card| !matches!(&card.action, Some(CardAction::Play(t)) if t.explicit),
                );
            }
            page.shelves.retain(|shelf| !shelf.cards.is_empty());
        }
        (page, entries)
    }

    pub fn switched_off(&self) -> SwitchedOff {
        self.switched_off
    }

    /// Leaves features off, or brings them back. True when that changed anything.
    pub fn switch_off(&mut self, off: SwitchedOff) -> bool {
        if off == self.switched_off {
            return false;
        }
        let lyrics = off.lyrics != self.switched_off.lyrics;
        self.switched_off = off;
        if lyrics {
            self.load_lyrics(false);
        }
        true
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.orders.push(Order::Say(text.into()));
    }

    /// Stores a preference. One that cannot be stored still holds until Goosic quits.
    pub(super) fn save(&mut self, preferences: PreferencesPatch) {
        if let Some(connection) = &self.connection {
            let payload = RequestPayload {
                preferences: Some(preferences),
                ..Default::default()
            };
            connection.client.send("settings.set", payload, |_| {});
        }
    }
}

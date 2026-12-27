//! The listening queue as one state machine, shared by every shell.
//!
//! Each shell used to keep its own queue, and the copies drifted. A song chosen from a search
//! played the search list in order on macOS and started a radio on Windows; shuffle jumped to a
//! random position on one and reordered what was left on the other; Next on the last song wrapped
//! to the top on one and continued with recommendations on the other. None of those differences
//! had anything to do with an operating system. They were two hands writing the same rule.
//!
//! [`QueueEngine`] is that rule written once. A shell tells it what happened — a song was chosen,
//! Next was pressed, the track ended, a page of recommendations arrived — and the engine answers
//! with what to do ([`Effect`]) and what the queue now is ([`Snapshot`]). It holds no audio, no
//! WebView, no network and no clock: it asks the shell to fetch recommendations instead of
//! fetching them, because an account's recommendations are read inside that account's web
//! profile, where its cookies live, and nowhere else. Whether a track may actually play is still
//! `goosic-core`'s answer, reached through the playback lease; the engine only decides what to
//! ask for.
//!
//! Entries are identified by an id the engine assigns, not by position or by video id. A queue may
//! hold the same song twice, and the one asked for is the one with that id. A shell keeps its own
//! rich track objects keyed by those ids; the engine needs only each song's video id and title.

mod way_back;
pub use way_back::{WayBack, WAY_BACK_SONGS};

use std::collections::{HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::navigation::RepeatMode;
use crate::player_text;
use crate::queue::UNDO_WINDOW_SECONDS;

/// How many recommendations a running radio keeps ahead of the playing song, so Next never
/// waits on the network.
pub const RADIO_LOOKAHEAD: usize = 3;

/// How many recently played songs are kept out of recommendations.
pub const RECENTLY_PLAYED_LIMIT: usize = 200;

/// How far into a song Previous restarts it instead of going back, as every player does.
pub const RESTART_THRESHOLD_SECONDS: f64 = 3.0;

/// A song as the engine needs it: what to load, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueTrack {
    pub video_id: String,
    #[serde(default)]
    pub title: String,
}

impl QueueTrack {
    pub fn new(video_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            video_id: video_id.into(),
            title: title.into(),
        }
    }
}

/// How a chosen song starts playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LaunchKind {
    /// The list the song was chosen from, in its order: an album, a playlist, Liked Music, a
    /// collection's Play button.
    Ordered,
    /// The song, then YouTube Music's recommendations after it: a search result, a shelf card,
    /// a quick pick, Start Radio.
    Station,
}

/// Where a song was chosen, which decides how it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LaunchSurface {
    Album,
    Playlist,
    LikedMusic,
    /// The listener's own Listen Later list.
    ListenLater,
    /// An artist page's songs, or its Play button.
    Artist,
    Search,
    Shelf,
    /// The Up Next list or history itself.
    Queue,
}

/// Whether choosing a song on `surface` plays that list in order or starts a station from it.
///
/// Albums, playlists, Liked Music and an artist's songs are lists someone means to hear in
/// order. A search result or a shelf card is one song chosen on its own; queuing its neighbours
/// is what turned a search for one song into a queue of unrelated ones.
pub fn launch_kind_for(surface: LaunchSurface) -> LaunchKind {
    match surface {
        LaunchSurface::Album
        | LaunchSurface::Playlist
        | LaunchSurface::LikedMusic
        | LaunchSurface::ListenLater
        | LaunchSurface::Artist
        | LaunchSurface::Queue => LaunchKind::Ordered,
        LaunchSurface::Search | LaunchSurface::Shelf => LaunchKind::Station,
    }
}

/// Something that happened, which the engine turns into effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    /// Restores saved preferences without treating them as a change to save.
    Configure {
        shuffle: bool,
        repeat: RepeatMode,
        autoplay: bool,
    },
    /// The account whose recommendations a radio uses, or none for the anonymous catalog's.
    SetRadioAccount {
        account_id: Option<String>,
    },
    /// A song chosen on a page. `start` is its position in `tracks`; `None` starts at the top,
    /// or anywhere when shuffled.
    ///
    /// `shuffle` is set by a page's Play and Shuffle buttons, which say how the list should play:
    /// Play in order, Shuffle shuffled, and the listener's preference follows. A row chosen from
    /// the list leaves it out and plays under the preference as it stands.
    Launch {
        tracks: Vec<QueueTrack>,
        start: Option<usize>,
        kind: LaunchKind,
        #[serde(default)]
        source_title: Option<String>,
        #[serde(default)]
        source_key: Option<String>,
        #[serde(default)]
        shuffle: Option<bool>,
    },
    /// A queue saved by an earlier run, put back positioned on `current` without playing it:
    /// no `Play`, and no recommendations. Ignored while the engine already holds a queue,
    /// because a choice made in this session wins over the last one's. Songs the player
    /// refused this session are left out; the position stays on its song, or moves to the next
    /// one kept when its own was left out. See [`crate::saved_queue`].
    Restore {
        tracks: Vec<QueueTrack>,
        current: usize,
        #[serde(default)]
        source_title: Option<String>,
        #[serde(default)]
        source_key: Option<String>,
        /// Whether the listener deliberately ended this queue with Clear Up Next.
        #[serde(default)]
        cleared_on_purpose: bool,
    },
    /// Start Radio: the song, then its recommendations.
    StartRadio {
        track: QueueTrack,
    },
    Next,
    /// `position` is how far into the playing song the listener is, when it is seekable.
    Previous {
        #[serde(default)]
        position: f64,
    },
    /// The playing song finished by itself.
    Ended,
    /// An entry already in the queue was chosen.
    Jump {
        entry: u64,
    },
    PlayNext {
        track: QueueTrack,
    },
    AddToQueue {
        track: QueueTrack,
    },
    Remove {
        entry: u64,
    },
    /// The queue's entries in a new order. The playing entry stays the playing one.
    Reorder {
        entries: Vec<u64>,
    },
    ClearUpcoming {
        now: f64,
    },
    UndoClear {
        now: f64,
    },
    ToggleShuffle,
    CycleRepeat,
    SetAutoplay {
        enabled: bool,
    },
    SetSleepAtEnd {
        enabled: bool,
    },
    /// The official player refused this song; it is left out of lists and recommendations for
    /// the rest of the session.
    Refused {
        video_id: String,
    },
    /// A page of recommendations answered `request`.
    RadioLoaded {
        request: u64,
        tracks: Vec<QueueTrack>,
        #[serde(default)]
        next_cursor: Option<String>,
    },
    RadioFailed {
        request: u64,
    },
    /// Forgets the queue, as an account change does. Preferences and refusals stay.
    Reset,
    /// Asks for the current snapshot without changing anything.
    Snapshot,
}

/// What the shell should do now. Effects are listed in the order they apply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Effect {
    /// Load and play this entry from its start.
    Play { entry: u64 },
    /// Seek the playing song back to its start; nothing else changes.
    SeekToStart,
    /// Fetch a page of recommendations and answer with `RadioLoaded` or `RadioFailed`.
    FetchRadio {
        request: u64,
        seed_video_id: String,
        continuation: Option<String>,
        account_id: Option<String>,
    },
    /// The sleep timer's "end of this song" has been reached: stop, and play nothing else.
    StopForSleep,
    /// Shuffle or repeat changed at the listener's request; store them.
    SavePreferences { shuffle: bool, repeat: RepeatMode },
    /// A sentence for the status line or an accessibility announcement.
    Notice { text: String },
}

/// An entry the engine created from one of the tracks a command carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    /// The track's position in the command's list.
    pub input: usize,
    pub entry: u64,
}

/// Allocation-free snapshot for controls that do not render the play order or queue header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueControls {
    pub len: usize,
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub autoplay: bool,
    pub sleep_at_end: bool,
}

/// The queue as a shell draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Every entry, history included, in play order.
    pub entries: Vec<u64>,
    /// The playing entry's position in `entries`.
    pub current: Option<usize>,
    pub source_title: Option<String>,
    pub source_key: Option<String>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub autoplay: bool,
    pub sleep_at_end: bool,
    /// A radio is running behind the queue.
    pub radio: bool,
    /// Recommendations are on their way.
    pub radio_loading: bool,
    /// How many entries follow the playing one.
    pub up_next_count: usize,
    /// "From Liked Music · 99 songs".
    pub up_next_text: String,
    pub can_clear: bool,
    /// Until when the last Clear may be undone, on the clock the shell passed with it. `None`
    /// once anything else has changed the queue.
    pub undo_deadline: Option<f64>,
    /// Bumped by every change to the queue's contents or order.
    pub revision: u64,
}

/// A session-local, one-shot permutation of an ordered queue. Pins mean that an
/// entry retains its exact upcoming slot; they are not permanent track preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedShuffleDraft {
    revision: u64,
    current: usize,
    original: Vec<u64>,
    pins: HashSet<u64>,
    seed: u64,
    preview: Option<Vec<u64>>,
}

impl PinnedShuffleDraft {
    /// A running station may append tracks, and the ordinary shuffle owns its
    /// unshuffled order. Leave both modes alone in this one-shot editor.
    pub fn available(queue: &Snapshot) -> bool {
        !queue.shuffle
            && !queue.radio
            && !queue.radio_loading
            && queue.current.is_some_and(|current| {
                current < queue.entries.len() && queue.entries.len() - current - 1 >= 2
            })
    }

    pub fn new(queue: &Snapshot, seed: u64) -> Option<Self> {
        if !Self::available(queue) {
            return None;
        }
        Some(Self {
            revision: queue.revision,
            current: queue.current?,
            original: queue.entries.clone(),
            pins: HashSet::new(),
            seed,
            preview: None,
        })
    }

    /// Advancing to another entry may leave the revision unchanged. Check the
    /// playing slot as well as the revision and the full identity/order of entries.
    pub fn matches(&self, queue: &Snapshot) -> bool {
        Self::available(queue)
            && queue.revision == self.revision
            && queue.current == Some(self.current)
            && queue.entries == self.original
    }

    pub fn is_pinned(&self, entry: u64) -> bool {
        self.pins.contains(&entry)
    }

    pub fn can_pin(&self, entry: u64) -> bool {
        self.preview.is_none() && self.original[self.current + 1..].contains(&entry)
    }

    pub fn toggle_pin(&mut self, entry: u64) {
        if self.can_pin(entry) && !self.pins.remove(&entry) {
            self.pins.insert(entry);
        }
    }

    pub fn can_preview(&self) -> bool {
        self.preview.is_none() && self.original.len() - self.current - 1 - self.pins.len() >= 2
    }

    /// A seeded Fisher–Yates permutation of just the unlocked upcoming slots.
    /// No engine command, preference or playback effect occurs while previewing.
    pub fn make_preview(&mut self) {
        if !self.can_preview() {
            return;
        }
        let slots: Vec<usize> = (self.current + 1..self.original.len())
            .filter(|index| !self.pins.contains(&self.original[*index]))
            .collect();
        let mut order = self.original.clone();
        // Use the engine's seeded random generator without mutating the live queue.
        let mut random = QueueEngine::with_seed(self.seed.max(1));
        for i in (1..slots.len()).rev() {
            let j = random.random_below(i + 1);
            order.swap(slots[i], slots[j]);
        }
        // A preview is useful only if it changes the order. With two or more
        // different entry identities, a single swap guarantees that.
        if order == self.original {
            order.swap(slots[0], slots[1]);
        }
        self.preview = Some(order);
    }

    pub fn preview(&self) -> Option<&[u64]> {
        self.preview.as_deref()
    }

    /// Apply exactly what was previewed, not a new random order. The caller
    /// checks this against the current snapshot in the same state transaction
    /// that dispatches Reorder.
    pub fn reorder_for(&self, queue: &Snapshot) -> Option<Vec<u64>> {
        self.matches(queue).then_some(())?;
        self.preview.clone()
    }
}

/// What one command produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub added: Vec<Added>,
    pub snapshot: Snapshot,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    id: u64,
    track: QueueTrack,
}

/// Where recommendations come from, so a continuation is only used with the reader that issued
/// it.
#[derive(Debug, Clone, PartialEq)]
struct Station {
    seed: String,
    account_id: Option<String>,
    continuation: Option<String>,
    loaded: bool,
}

impl Station {
    fn new(seed: impl Into<String>, account_id: Option<String>) -> Self {
        Self {
            seed: seed.into(),
            account_id,
            continuation: None,
            loaded: false,
        }
    }

    fn is_personal(&self) -> bool {
        self.account_id.is_some()
    }

    /// After the first page, a station with no cursor is exhausted. Re-seeding from the last
    /// recommendation is what made long queues wander into unrelated music.
    fn can_load_more(&self) -> bool {
        !self.loaded || self.continuation.is_some()
    }

    /// An account's cursor means nothing to another reader; the anonymous catalog's works for
    /// anyone.
    fn usable_with(&self, account_id: Option<&str>) -> bool {
        !self.is_personal() || self.account_id.as_deref() == account_id
    }

    /// A cursor that repeats the one just used would loop forever, so it ends the station.
    fn after(&mut self, next_cursor: Option<String>) {
        self.loaded = true;
        self.continuation = next_cursor.filter(|cursor| Some(cursor) != self.continuation.as_ref());
    }
}

#[derive(Debug, Clone)]
struct PendingRadio {
    request: u64,
    station_revision: u64,
}

#[derive(Debug, Clone, Copy)]
struct WaitingForRadio {
    play_sequence: u64,
    /// A natural end respects later changes to Autoplay; an explicit Next is
    /// still the listener's choice even if they turn Autoplay off.
    natural: bool,
}

#[derive(Debug, Clone)]
struct Cleared {
    removed: Vec<Entry>,
    unshuffled: Option<Vec<u64>>,
    station: Option<Station>,
    playing: u64,
    revision: u64,
    deadline: f64,
}

/// The shared queue. See the module documentation.
#[derive(Debug)]
pub struct QueueEngine {
    entries: Vec<Entry>,
    current: Option<usize>,
    /// Upcoming entries in the order they were queued, kept while shuffle is on.
    unshuffled: Option<Vec<u64>>,
    source_title: Option<String>,
    source_key: Option<String>,
    shuffle: bool,
    repeat: RepeatMode,
    autoplay: bool,
    sleep_at_end: bool,
    station: Option<Station>,
    /// Bumped whenever the station is replaced, so a late page for the old one is dropped.
    station_revision: u64,
    pending_radio: Option<PendingRadio>,
    /// The hearing a move was made from and whether it was automatic:
    /// another song supersedes it, and turning Autoplay off cancels a natural end.
    awaiting_more: Option<WaitingForRadio>,
    radio_account: Option<String>,
    recently_played: VecDeque<String>,
    refused: HashSet<String>,
    cleared: Option<Cleared>,
    revision: u64,
    next_entry: u64,
    next_request: u64,
    /// Bumped by every Play effect, so a radio page answers the play that asked for it.
    play_sequence: u64,
    /// Up Next was cleared on purpose: nothing, autoplay included, refills it until the
    /// listener starts or queues something new, turns autoplay on, or undoes the clear.
    cleared_on_purpose: bool,
    rng: u64,
}

impl Default for QueueEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl QueueEngine {
    pub fn new() -> Self {
        Self::with_seed(crate::playback::random_index(usize::MAX) as u64)
    }

    /// An engine whose shuffles are repeatable, for tests.
    pub fn with_seed(seed: u64) -> Self {
        Self {
            entries: Vec::new(),
            current: None,
            unshuffled: None,
            source_title: None,
            source_key: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            autoplay: true,
            sleep_at_end: false,
            station: None,
            station_revision: 0,
            pending_radio: None,
            awaiting_more: None,
            radio_account: None,
            recently_played: VecDeque::new(),
            refused: HashSet::new(),
            cleared: None,
            revision: 0,
            next_entry: 1,
            next_request: 1,
            play_sequence: 0,
            cleared_on_purpose: false,
            // Zero would stick xorshift at zero forever.
            rng: seed | 1,
        }
    }

    /// Applies one command.
    pub fn handle(&mut self, command: Command) -> Outcome {
        let mut out = Output::default();
        match command {
            Command::Configure {
                shuffle,
                repeat,
                autoplay,
            } => {
                self.shuffle = shuffle;
                self.repeat = repeat;
                self.autoplay = autoplay;
                if !autoplay {
                    self.cancel_automatic_wait();
                }
            }
            Command::SetRadioAccount { account_id } => self.set_radio_account(&mut out, account_id),
            Command::Launch {
                tracks,
                start,
                kind,
                source_title,
                source_key,
                shuffle,
            } => self.launch(
                &mut out,
                tracks,
                start,
                kind,
                source_title,
                source_key,
                shuffle,
            ),
            Command::Restore {
                tracks,
                current,
                source_title,
                source_key,
                cleared_on_purpose,
            } => self.restore(
                &mut out,
                tracks,
                current,
                source_title,
                source_key,
                cleared_on_purpose,
            ),
            Command::StartRadio { track } => self.launch(
                &mut out,
                vec![track],
                Some(0),
                LaunchKind::Station,
                None,
                None,
                None,
            ),
            Command::Next => self.advance(&mut out, true, false),
            Command::Previous { position } => {
                if self.current.is_some()
                    && position.is_finite()
                    && position > RESTART_THRESHOLD_SECONDS
                {
                    out.effects.push(Effect::SeekToStart);
                } else {
                    self.advance(&mut out, false, false);
                }
            }
            Command::Ended => self.ended(&mut out),
            Command::Jump { entry } => {
                if let Some(index) = self.index_of(entry) {
                    self.point(&mut out, index);
                }
            }
            Command::PlayNext { track } => self.enqueue(&mut out, track, true),
            Command::AddToQueue { track } => self.enqueue(&mut out, track, false),
            Command::Remove { entry } => self.remove(&mut out, entry),
            Command::Reorder { entries } => self.reorder(entries),
            Command::ClearUpcoming { now } => self.clear_upcoming(&mut out, now),
            Command::UndoClear { now } => self.undo_clear(&mut out, now),
            Command::ToggleShuffle => self.toggle_shuffle(&mut out),
            Command::CycleRepeat => {
                self.repeat = self.repeat.next();
                out.effects.push(self.save_preferences());
            }
            Command::SetAutoplay { enabled } => {
                self.autoplay = enabled;
                if enabled {
                    self.cleared_on_purpose = false;
                } else {
                    self.cancel_automatic_wait();
                }
            }
            Command::SetSleepAtEnd { enabled } => self.sleep_at_end = enabled,
            Command::Refused { video_id } => {
                if !video_id.is_empty() {
                    self.refused.insert(video_id);
                }
            }
            Command::RadioLoaded {
                request,
                tracks,
                next_cursor,
            } => self.radio_loaded(&mut out, request, tracks, next_cursor),
            Command::RadioFailed { request } => self.radio_failed(&mut out, request),
            Command::Reset => self.reset(),
            Command::Snapshot => {}
        }
        Outcome {
            effects: out.effects,
            added: out.added,
            snapshot: self.snapshot(),
        }
    }

    /// The selected occurrence, even before playback starts. Reading its ID does not
    /// materialize the queue or format any display text.
    pub fn current_entry_id(&self) -> Option<u64> {
        self.current_entry().map(|entry| entry.id)
    }

    /// Read controls independently of queue length; no IDs or display text are copied.
    pub fn controls(&self) -> QueueControls {
        QueueControls {
            len: self.entries.len(),
            current: self.current,
            shuffle: self.shuffle,
            repeat: self.repeat,
            autoplay: self.autoplay,
            sleep_at_end: self.sleep_at_end,
        }
    }

    /// Identifies one occurrence in current play order, even when video IDs repeat.
    pub fn entry_id_at(&self, index: usize) -> Option<u64> {
        self.entries.get(index).map(|entry| entry.id)
    }

    /// Borrow the play order and its identity when storing a checkpoint, without formatting
    /// header text or cloning the route and every entry into a display snapshot.
    pub fn entry_ids(&self) -> impl ExactSizeIterator<Item = u64> + '_ {
        self.entries.iter().map(|entry| entry.id)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn source_title(&self) -> Option<&str> {
        self.source_title.as_deref()
    }

    pub fn source_key(&self) -> Option<&str> {
        self.source_key.as_deref()
    }

    /// The queue as it stands.
    pub fn snapshot(&self) -> Snapshot {
        let up_next_count = self.upcoming_count();
        let radio_loading = self.pending_radio.is_some();
        let playing = self.current_entry_id();
        let undo_deadline = self.cleared.as_ref().and_then(|cleared| {
            (cleared.revision == self.revision && Some(cleared.playing) == playing)
                .then_some(cleared.deadline)
        });
        Snapshot {
            entries: self.entries.iter().map(|entry| entry.id).collect(),
            current: self.current,
            source_title: self.source_title.clone(),
            source_key: self.source_key.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat,
            autoplay: self.autoplay,
            sleep_at_end: self.sleep_at_end,
            radio: self.station.is_some(),
            radio_loading,
            up_next_count,
            up_next_text: player_text::up_next(
                self.source_title.as_deref(),
                up_next_count,
                radio_loading,
            ),
            can_clear: playing.is_some() && up_next_count > 0,
            undo_deadline,
            revision: self.revision,
        }
    }

    /// A deliberate Clear stops recommendations until a new choice or Autoplay-on.
    /// Persist just this intent, never its temporary Undo rows or station.
    pub fn cleared_on_purpose(&self) -> bool {
        self.cleared_on_purpose
    }

    /// The official player would not play it this session.
    pub fn is_refused(&self, video_id: &str) -> bool {
        self.refused.contains(video_id)
    }

    /// The track behind an entry id.
    pub fn track(&self, entry: u64) -> Option<&QueueTrack> {
        self.entries
            .iter()
            .find(|candidate| candidate.id == entry)
            .map(|entry| &entry.track)
    }

    // ---- Launching ---------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &mut self,
        out: &mut Output,
        tracks: Vec<QueueTrack>,
        start: Option<usize>,
        kind: LaunchKind,
        source_title: Option<String>,
        source_key: Option<String>,
        shuffle: Option<bool>,
    ) {
        let start = start.filter(|index| *index < tracks.len());
        // Each track keeps its index in the command's list: the shell resolves `Added.input`
        // against that list, so a station started from the third row must say 2, not 0.
        let candidates: Vec<(usize, QueueTrack)> = match (kind, start) {
            // A station starts from the one song; its list was only where it was found.
            (LaunchKind::Station, Some(index)) => vec![(index, tracks[index].clone())],
            (LaunchKind::Station, None) => tracks.into_iter().take(1).enumerate().collect(),
            (LaunchKind::Ordered, _) => tracks.into_iter().enumerate().collect(),
        };
        let start = if kind == LaunchKind::Station {
            candidates.first().map(|(input, _)| *input)
        } else {
            start
        };

        // Songs the player refused this session are left out, unless one is the song chosen:
        // asking for it again is the listener's call.
        let mut kept: Vec<(usize, QueueTrack)> = Vec::with_capacity(candidates.len());
        for (input, track) in candidates {
            let chosen = Some(input) == start;
            if track.video_id.is_empty() || (!chosen && self.refused.contains(&track.video_id)) {
                continue;
            }
            kept.push((input, track));
        }
        if kept.is_empty() {
            out.notice("Nothing here can be played.");
            return;
        }

        self.station = None;
        self.station_revision += 1;
        self.pending_radio = None;
        self.awaiting_more = None;
        self.unshuffled = None;
        self.cleared = None;
        self.cleared_on_purpose = false;
        self.entries.clear();

        let mut first = None;
        for (input, track) in kept {
            let id = self.allocate();
            if Some(input) == start {
                first = Some(self.entries.len());
            }
            out.added.push(Added { input, entry: id });
            self.entries.push(Entry { id, track });
        }

        let preference_changed = shuffle.is_some_and(|shuffle| shuffle != self.shuffle);
        if let Some(shuffle) = shuffle {
            self.shuffle = shuffle;
        }
        if self.shuffle && first.is_none() {
            first = Some(self.random_below(self.entries.len()));
        }
        let mut first = first.unwrap_or(0);
        if self.shuffle && self.entries.len() > 1 {
            // The chosen song leads and the rest are shuffled after it: a song placed before it
            // would be one Previous reaches without it ever having played.
            let leading = self.entries.remove(first);
            self.unshuffled = Some(self.entries.iter().map(|entry| entry.id).collect());
            self.shuffle_slice_from(0);
            self.entries.insert(0, leading);
            first = 0;
        }
        self.revision += 1;
        if preference_changed {
            out.effects.push(self.save_preferences());
        }

        match kind {
            LaunchKind::Station => {
                let seed = &self.entries[first].track;
                self.source_title = Some(player_text::radio_source(&seed.title));
                self.source_key = None;
                self.station = Some(Station::new(
                    seed.video_id.clone(),
                    self.radio_account.clone(),
                ));
            }
            LaunchKind::Ordered => {
                self.source_title = source_title.filter(|title| !title.is_empty());
                self.source_key = source_key;
            }
        }
        self.point(out, first);
    }

    /// Puts a saved queue back. Unlike a launch it never reaches [`Self::point`]: nothing is
    /// asked to play, nothing is remembered as played, and no station is started, so the first
    /// sound still waits for the listener. The saved order is kept as it is, shuffled or not:
    /// it is the order the listener was hearing.
    fn restore(
        &mut self,
        out: &mut Output,
        tracks: Vec<QueueTrack>,
        current: usize,
        source_title: Option<String>,
        source_key: Option<String>,
        cleared_on_purpose: bool,
    ) {
        if !self.entries.is_empty() {
            return;
        }
        let mut position = None;
        for (input, track) in tracks.into_iter().enumerate() {
            if track.video_id.is_empty() || self.refused.contains(&track.video_id) {
                continue;
            }
            // The first row kept at or after the saved position is where the listener was: the
            // same song, or the one that would have followed it.
            if position.is_none() && input >= current {
                position = Some(self.entries.len());
            }
            let id = self.allocate();
            out.added.push(Added { input, entry: id });
            self.entries.push(Entry { id, track });
        }
        if self.entries.is_empty() {
            return;
        }
        let position = position.unwrap_or(self.entries.len() - 1);

        self.current = Some(position);
        self.station = None;
        self.station_revision += 1;
        self.pending_radio = None;
        self.awaiting_more = None;
        self.cleared = None;
        self.cleared_on_purpose = cleared_on_purpose;
        // What follows the position is already in play order. Recording it as the order to
        // return to keeps songs queued later in their place when shuffle is turned off.
        self.unshuffled = self.shuffle.then(|| {
            self.entries[position + 1..]
                .iter()
                .map(|entry| entry.id)
                .collect()
        });
        self.source_title = source_title.filter(|title| !title.is_empty());
        self.source_key = source_key;
        self.revision += 1;
    }

    // ---- Moving ------------------------------------------------------------------------------

    /// Makes the entry at `index` the playing one and asks for it to be loaded.
    fn point(&mut self, out: &mut Output, index: usize) {
        // Leaving the entry a Clear belongs to ends its undo permanently. Moving
        // through history does not change the queue revision, so merely hiding
        // Undo could let it reappear after coming back to that entry. The shell
        // may already have dropped those removed tracks' metadata.
        if self
            .cleared
            .as_ref()
            .is_some_and(|cleared| cleared.playing != self.entries[index].id)
        {
            self.cleared = None;
        }
        self.current = Some(index);
        self.play_sequence += 1;
        self.awaiting_more = None;
        let video_id = self.entries[index].track.video_id.clone();
        self.remember_played(video_id);
        out.effects.push(Effect::Play {
            entry: self.entries[index].id,
        });
        self.top_up(out);
    }

    fn ended(&mut self, out: &mut Output) {
        // Whether an end is real, and the first for this hearing, is the shell's `EndGuard`:
        // only the shell sees the samples that show a song heard again after it ended, so a
        // once-per-play latch here would swallow the end of a replay.
        if self.current.is_none() {
            return;
        }
        if self.sleep_at_end {
            // "End of this song" is honoured exactly where a natural end would otherwise advance.
            self.sleep_at_end = false;
            // A pending Next predates this stop. Keep the recommendations for a later
            // explicit choice, but don't let their arrival restart playback.
            self.awaiting_more = None;
            out.effects.push(Effect::StopForSleep);
            out.notice("Sleep timer stopped the music at the end of the song.");
            return;
        }
        self.advance(out, true, true);
    }

    /// Next, Previous or a natural end.
    fn advance(&mut self, out: &mut Output, forward: bool, natural: bool) {
        let Some(index) = self.current.filter(|index| *index < self.entries.len()) else {
            out.notice("Choose a track to begin.");
            return;
        };
        match decide_move(self.entries.len(), index, forward, natural, self.repeat) {
            Move::Play(target) => self.point(out, target),
            // Repeat-one at a natural end loads the song afresh: the page has already finished it.
            Move::Restart if natural => self.point(out, index),
            Move::Restart => out.effects.push(Effect::SeekToStart),
            Move::NeedMore => self.continue_with_radio(out, index, natural),
        }
    }

    /// The queue ran out going forward. A running station continues when skipped into, and on a
    /// natural end when autoplay is on; without one, autoplay starts one from the last song.
    fn continue_with_radio(&mut self, out: &mut Output, index: usize, natural: bool) {
        if self.cleared_on_purpose {
            out.notice("The queue has finished.");
            return;
        }
        let may_continue = if self.station.is_some() {
            self.autoplay || !natural
        } else {
            self.autoplay
        };
        if !may_continue {
            out.notice(if natural && !self.autoplay {
                "Track finished. Autoplay is off."
            } else {
                "The queue has finished."
            });
            return;
        }
        let account = self.radio_account.clone();
        let usable = self
            .station
            .as_ref()
            .is_some_and(|station| station.usable_with(account.as_deref()));
        if !usable {
            let seed = self.entries[index].track.video_id.clone();
            self.station = Some(Station::new(seed, account));
            self.station_revision += 1;
            self.pending_radio = None;
        }
        if !self.station.as_ref().is_some_and(Station::can_load_more) {
            out.notice("The queue has finished.");
            return;
        }
        // A natural end may arrive while an explicit Next is already waiting.
        // It must not turn that existing manual request back into autoplay.
        if !natural
            || !self
                .awaiting_more
                .is_some_and(|wait| wait.play_sequence == self.play_sequence && !wait.natural)
        {
            self.awaiting_more = Some(WaitingForRadio {
                play_sequence: self.play_sequence,
                natural,
            });
        }
        self.request_radio(out);
    }

    /// Cancel a pending transport move, without throwing away its recommendation page.
    /// Pause, sleep, account quiet and a newer explicit playback choice supersede it.
    pub fn cancel_waiting_move(&mut self) {
        self.awaiting_more = None;
    }

    /// A recommendation page may still arrive and populate Up Next, but it
    /// must no longer start playback on behalf of a cancelled natural end.
    fn cancel_automatic_wait(&mut self) {
        if self.awaiting_more.is_some_and(|wait| wait.natural) {
            self.awaiting_more = None;
        }
    }

    // ---- Radio -------------------------------------------------------------------------------

    /// A station reads one account's recommendations. When the account changes, a personal
    /// station starts over from its seed for the new reader: its cursor means nothing to them,
    /// and a top-up sent with the old account would fail on every skip. Any in-flight fetch is
    /// cancelled. Restart immediately only when playback is waiting for the next track.
    fn set_radio_account(&mut self, out: &mut Output, account_id: Option<String>) {
        self.radio_account = account_id;
        let account = self.radio_account.clone();
        let Some(station) = self.station.as_ref() else {
            return;
        };
        if station.usable_with(account.as_deref()) {
            return;
        }
        self.station = Some(Station::new(station.seed.clone(), account));
        self.station_revision += 1;
        self.pending_radio = None;
        if self
            .awaiting_more
            .is_some_and(|wait| wait.play_sequence == self.play_sequence)
        {
            self.request_radio(out);
        }
        self.revision += 1;
    }

    /// Keeps a few recommendations ahead of the song playing, so Next never waits.
    fn top_up(&mut self, out: &mut Output) {
        if self.station.as_ref().is_some_and(Station::can_load_more)
            && self.upcoming_count() < RADIO_LOOKAHEAD
        {
            self.request_radio(out);
        }
    }

    /// Asks for the station's next page, unless one is already on its way.
    fn request_radio(&mut self, out: &mut Output) {
        if self.pending_radio.is_some() {
            return;
        }
        let account = self.radio_account.clone();
        let Some(station) = self
            .station
            .as_ref()
            .filter(|station| station.can_load_more() && station.usable_with(account.as_deref()))
        else {
            return;
        };
        let request = self.next_request;
        self.next_request += 1;
        out.effects.push(Effect::FetchRadio {
            request,
            seed_video_id: station.seed.clone(),
            continuation: station.continuation.clone(),
            account_id: station.account_id.clone(),
        });
        self.pending_radio = Some(PendingRadio {
            request,
            station_revision: self.station_revision,
        });
    }

    /// Takes the pending request if `request` is it and still belongs to the current station.
    fn take_pending(&mut self, request: u64) -> Option<bool> {
        let pending = self.pending_radio.as_ref()?;
        if pending.request != request {
            return None;
        }
        let current = pending.station_revision == self.station_revision;
        self.pending_radio = None;
        Some(current)
    }

    fn radio_loaded(
        &mut self,
        out: &mut Output,
        request: u64,
        tracks: Vec<QueueTrack>,
        next_cursor: Option<String>,
    ) {
        if self.take_pending(request) != Some(true) {
            // A late page for a queue that has since been replaced or cleared.
            return;
        }
        let account = self.radio_account.clone();
        let Some(station) = self.station.as_mut() else {
            return;
        };
        if !station.usable_with(account.as_deref()) {
            return;
        }
        station.after(next_cursor);

        // Recommendations worth adding: none already queued, recently played or refused, and no
        // repeats within the page. A listener's own queue may hold a song twice; a radio may not,
        // because a repeated recommendation reads as a broken "up next".
        let mut seen: HashSet<String> = self
            .entries
            .iter()
            .map(|entry| entry.track.video_id.clone())
            .chain(self.recently_played.iter().cloned())
            .chain(self.refused.iter().cloned())
            .collect();
        let previous_len = self.entries.len();
        for (input, track) in tracks.into_iter().enumerate() {
            if track.video_id.is_empty() || !seen.insert(track.video_id.clone()) {
                continue;
            }
            let id = self.allocate();
            out.added.push(Added { input, entry: id });
            if let Some(unshuffled) = self.unshuffled.as_mut() {
                unshuffled.push(id);
            }
            self.entries.push(Entry { id, track });
        }
        let grew = self.entries.len() > previous_len;
        if grew {
            self.revision += 1;
        }

        if !self.finish_waiting_move(out) && grew {
            // A short page leaves the lookahead short. Only a page that added something asks
            // again, so a station answering with nothing new cannot spin.
            self.top_up(out);
        }
    }

    fn radio_failed(&mut self, out: &mut Output, request: u64) {
        if self.take_pending(request) != Some(true) {
            return;
        }
        let fallback = self
            .station
            .as_ref()
            .filter(|station| station.is_personal() && !station.loaded)
            .map(|station| station.seed.clone());
        if let Some(seed) = fallback {
            // The account's reader could not answer; the anonymous catalog still can.
            self.station = Some(Station::new(seed, None));
            // If the listener already queued a next song, the failed personal
            // request need not delay that authorized move through another fetch.
            // point() will top up from the anonymous station if needed.
            if self.next_queued_index().is_none() || !self.finish_waiting_move(out) {
                self.request_radio(out);
            }
            return;
        }
        out.notice("Could not load recommendations.");
        self.finish_waiting_move(out);
    }

    /// Fulfills only the move that is still waiting on this hearing. Songs the
    /// listener queued while recommendations were in flight are already ahead
    /// of the returned page, and may even exist when the page was empty or failed.
    fn finish_waiting_move(&mut self, out: &mut Output) -> bool {
        if !self
            .awaiting_more
            .take()
            .is_some_and(|wait| wait.play_sequence == self.play_sequence)
        {
            return false;
        }
        if let Some(next) = self.next_queued_index() {
            self.point(out, next);
        } else {
            out.notice("The queue has finished.");
        }
        true
    }

    fn next_queued_index(&self) -> Option<usize> {
        self.current
            .and_then(|current| current.checked_add(1))
            .filter(|next| *next < self.entries.len())
    }

    // ---- Editing -----------------------------------------------------------------------------

    fn enqueue(&mut self, out: &mut Output, track: QueueTrack, next: bool) {
        if track.video_id.is_empty() {
            out.notice("That row does not carry a playable track.");
            return;
        }
        let Some(current) = self.current else {
            // With nothing playing there is nothing to queue behind, so the song simply plays.
            self.launch(
                out,
                vec![track],
                Some(0),
                LaunchKind::Ordered,
                None,
                None,
                None,
            );
            return;
        };
        let title = track.title.clone();
        let id = self.allocate();
        if next {
            self.entries.insert(current + 1, Entry { id, track });
        } else {
            self.entries.push(Entry { id, track });
        }
        // Kept in the same place in the unshuffled order, so turning shuffle off leaves it next.
        if let Some(unshuffled) = self.unshuffled.as_mut() {
            if next {
                unshuffled.insert(0, id);
            } else {
                unshuffled.push(id);
            }
        }
        out.added.push(Added {
            input: 0,
            entry: id,
        });
        self.cleared_on_purpose = false;
        self.revision += 1;
        out.notice(&if next {
            format!("\u{201C}{title}\u{201D} plays next.")
        } else {
            format!("\u{201C}{title}\u{201D} was added to the queue.")
        });
    }

    fn remove(&mut self, out: &mut Output, entry: u64) {
        let Some(index) = self.index_of(entry) else {
            return;
        };
        if Some(index) == self.current {
            // Removing the playing song would stop the music, which is what Pause is for.
            out.notice("The track that is playing stays in the queue.");
            return;
        }
        self.entries.remove(index);
        if let Some(current) = self.current.as_mut() {
            if index < *current {
                *current -= 1;
            }
        }
        if let Some(unshuffled) = self.unshuffled.as_mut() {
            unshuffled.retain(|id| *id != entry);
        }
        self.revision += 1;
    }

    fn reorder(&mut self, order: Vec<u64>) {
        let mut wanted = order.clone();
        wanted.sort_unstable();
        let mut have: Vec<u64> = self.entries.iter().map(|entry| entry.id).collect();
        have.sort_unstable();
        if wanted != have || order.iter().copied().eq(self.entries.iter().map(|e| e.id)) {
            return;
        }
        let playing = self.current_entry().map(|entry| entry.id);
        let mut entries = std::mem::take(&mut self.entries);
        let mut reordered = Vec::with_capacity(entries.len());
        for id in order {
            if let Some(position) = entries.iter().position(|entry| entry.id == id) {
                reordered.push(entries.swap_remove(position));
            }
        }
        self.entries = reordered;
        self.current = playing.and_then(|id| self.index_of(id));
        self.revision += 1;
    }

    /// Clears everything after the playing song, keeping it for Undo. Songs already played stay,
    /// so Previous still reaches them.
    fn clear_upcoming(&mut self, out: &mut Output, now: f64) {
        let Some(current) = self.current else {
            return;
        };
        if self.upcoming_count() == 0 {
            return;
        }
        let removed = self.entries.split_off(current + 1);
        let playing = self.entries[current].id;
        let previous_unshuffled = self.unshuffled.clone();
        self.unshuffled = self.shuffle.then(Vec::new);
        let station = self.station.take();
        // A late page or an autoplay continuation must not refill a deliberate clear.
        self.station_revision += 1;
        self.pending_radio = None;
        self.awaiting_more = None;
        self.cleared_on_purpose = true;
        self.revision += 1;
        self.cleared = Some(Cleared {
            removed,
            unshuffled: previous_unshuffled,
            station,
            playing,
            revision: self.revision,
            deadline: now + UNDO_WINDOW_SECONDS,
        });
        out.notice("Cleared Up Next");
    }

    fn undo_clear(&mut self, out: &mut Output, now: f64) {
        let playing = self.current_entry().map(|entry| entry.id);
        let Some(cleared) = self.cleared.take() else {
            return;
        };
        let valid = cleared.revision == self.revision
            && Some(cleared.playing) == playing
            && crate::queue::can_undo(cleared.revision, self.revision, cleared.deadline, now);
        if !valid {
            self.cleared = Some(cleared);
            return;
        }
        self.entries.extend(cleared.removed);
        self.unshuffled = cleared.unshuffled;
        self.station = cleared.station;
        self.station_revision += 1;
        self.cleared_on_purpose = false;
        self.revision += 1;
        out.notice("Restored Up Next");
    }

    fn toggle_shuffle(&mut self, out: &mut Output) {
        if self.shuffle {
            // Put the upcoming entries back in the order they were queued.
            if let (Some(order), Some(current)) = (self.unshuffled.take(), self.current) {
                let upcoming: Vec<Entry> = self.entries.split_off(current + 1);
                let mut restored: Vec<Entry> = order
                    .iter()
                    .filter_map(|id| upcoming.iter().find(|entry| entry.id == *id).cloned())
                    .collect();
                // Anything queued without being recorded keeps its shuffled place at the end.
                for entry in upcoming {
                    if !order.contains(&entry.id) {
                        restored.push(entry);
                    }
                }
                self.entries.extend(restored);
                self.revision += 1;
            }
            self.unshuffled = None;
            self.shuffle = false;
        } else {
            self.shuffle = true;
            // Only what is after the playing song is shuffled; what already played stays put.
            let from = self.current.map_or(0, |current| current + 1);
            self.unshuffled = Some(self.entries[from..].iter().map(|entry| entry.id).collect());
            if self.entries.len() > from + 1 {
                self.shuffle_slice_from(from);
                self.revision += 1;
            }
        }
        out.effects.push(self.save_preferences());
    }

    fn reset(&mut self) {
        self.entries.clear();
        self.current = None;
        self.unshuffled = None;
        self.source_title = None;
        self.source_key = None;
        self.station = None;
        self.station_revision += 1;
        self.pending_radio = None;
        self.awaiting_more = None;
        self.cleared = None;
        self.cleared_on_purpose = false;
        self.sleep_at_end = false;
        self.recently_played.clear();
        self.revision += 1;
    }

    // ---- Helpers -----------------------------------------------------------------------------

    fn current_entry(&self) -> Option<&Entry> {
        self.current.and_then(|index| self.entries.get(index))
    }

    fn upcoming_count(&self) -> usize {
        match self.current {
            Some(current) => self.entries.len().saturating_sub(current + 1),
            None => 0,
        }
    }

    fn index_of(&self, entry: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|candidate| candidate.id == entry)
    }

    fn allocate(&mut self) -> u64 {
        let id = self.next_entry;
        self.next_entry += 1;
        id
    }

    fn remember_played(&mut self, video_id: String) {
        if video_id.is_empty() {
            return;
        }
        self.recently_played.retain(|id| *id != video_id);
        self.recently_played.push_back(video_id);
        while self.recently_played.len() > RECENTLY_PLAYED_LIMIT {
            self.recently_played.pop_front();
        }
    }

    fn save_preferences(&self) -> Effect {
        Effect::SavePreferences {
            shuffle: self.shuffle,
            repeat: self.repeat,
        }
    }

    /// xorshift64*: not cryptographic, and it does not need to be. It orders a shuffle.
    fn next_random(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn random_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_random() % bound as u64) as usize
        }
    }

    /// Fisher–Yates over `entries[from..]`.
    fn shuffle_slice_from(&mut self, from: usize) {
        let len = self.entries.len();
        if len <= from + 1 {
            return;
        }
        for i in (from + 1..len).rev() {
            let j = from + self.random_below(i - from + 1);
            self.entries.swap(i, j);
        }
    }
}

#[derive(Default)]
struct Output {
    effects: Vec<Effect>,
    added: Vec<Added>,
}

impl Output {
    fn notice(&mut self, text: &str) {
        self.effects.push(Effect::Notice {
            text: text.to_owned(),
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    Play(usize),
    Restart,
    NeedMore,
}

/// Where Next, Previous or a natural end goes.
///
/// Repeat-one governs natural ends only; pressing Next still moves, and since the listener chose
/// to loop, a move past either end wraps as it does under repeat-all. Previous on the first song
/// otherwise starts it again, as every player does. Next on the last song asks for more instead
/// of starting over.
fn decide_move(
    count: usize,
    index: usize,
    forward: bool,
    natural: bool,
    repeat: RepeatMode,
) -> Move {
    if natural && repeat == RepeatMode::One {
        return Move::Restart;
    }
    if forward && index + 1 < count {
        return Move::Play(index + 1);
    }
    if !forward && index > 0 {
        return Move::Play(index - 1);
    }
    if repeat != RepeatMode::Off {
        return Move::Play(if forward { 0 } else { count - 1 });
    }
    if forward {
        Move::NeedMore
    } else {
        Move::Restart
    }
}

#[cfg(test)]
mod tests;

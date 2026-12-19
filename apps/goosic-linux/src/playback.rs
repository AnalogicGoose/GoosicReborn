//! What the shell remembers about playback between the service's answers.
//!
//! Rust decides who may play. This is the other half: the queue, what the renderer last confirmed,
//! which lease transition is in flight, and the preferences that shape what plays next. Nothing
//! here touches GTK, WebKit or the service, so every transition is testable on its own; the rules
//! it applies come from `goosic-shell-support`.

use goosic_protocol::{Owner, PlaybackState, SettingsSnapshot};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::media::MediaSnapshot;
use goosic_shell_support::navigation::{PlaybackTransition, RepeatMode};
use goosic_shell_support::playback::{
    clamp_volume, shows_loading, EndGuard, PendingSeek, PlaybackInterruption, PlaybackWatch,
    SleepHold, StallRecovery,
};
use goosic_shell_support::queue_engine::{Command, Effect, QueueEngine, QueueTrack, Snapshot};
use goosic_shell_support::saved_queue::SavedQueue;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Proof that Rust held the `officialWebView` lease for one generation when it was taken.
///
/// The official host will not load a page or start its media without one, and the only way to get
/// one is [`Player::official_grant`], which refuses unless the lease the service last reported
/// matches. It is neither `Clone` nor `Copy`, and the host takes it by value: a grant is spent by
/// the call it authorises, so it cannot be kept back and replayed after the lease has moved on.
#[derive(Debug, PartialEq, Eq)]
pub struct OfficialGrant {
    generation: u64,
}

impl OfficialGrant {
    /// The generation the grant was taken under. Every report and command of the load carries it.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Why the shell may not drive the official renderer right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseRefusal {
    /// Rust reports another owner, or none.
    NotGranted { owner: Owner },
    /// The lease is held, but under a different generation than the one asked for.
    StaleGeneration { held: u64, asked: u64 },
    /// A release is in flight, so the lease is about to stop being ours.
    Releasing,
}

impl LeaseRefusal {
    /// What the shell tells the listener.
    pub fn describe(&self) -> &'static str {
        match self {
            LeaseRefusal::NotGranted { .. } => "Rust has not granted the official player.",
            LeaseRefusal::StaleGeneration { .. } => {
                "The official player's lease has moved on; that request belonged to an older one."
            }
            LeaseRefusal::Releasing => "The official player is being released.",
        }
    }
}

/// How the official renderer stopped being able to play, as WebKitGTK reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererLoss {
    /// The web process crashed. WebKit starts a new one on the next load.
    Crashed,
    /// The web process was ended for using too much memory.
    OutOfMemory,
    /// The player page itself failed to load, as it does when the network process dies under it
    /// (`WebLoaderStrategy::internallyFailedLoadTimerFired`).
    LoadFailed,
    /// The web process stopped answering: a page load never finished. The shell ends the process
    /// and a new one starts on the reload.
    Hung,
}

/// What the shell does about a lost renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// Load the same track again under the same lease, once.
    Reload,
    /// Stop and say so; the listener's next play starts over.
    GiveUp,
}

/// The shell's playback state.
#[derive(Debug)]
pub struct Player {
    /// Rust's lease, as the service last reported it.
    pub lease: PlaybackState,
    /// The queue as the shared engine last drew it, one row per entry, for the panels to show.
    pub queue: Vec<Track>,
    /// The playing entry's row in `queue`, or 0 when nothing is playing.
    pub index: usize,
    pub current: Option<Track>,
    transition: PlaybackTransition,
    transition_token: u64,
    pub paused: bool,
    /// A pause requested by the listener, distinct from the official page stopping at its end.
    pub listener_paused: bool,
    /// Keeps a song paused after the computer wakes from a sleep that paused it.
    pub sleep_hold: SleepHold,
    pub current_time: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub advertisement: bool,
    /// Set only by a validated sample for this owner, generation and video. The media controls stay
    /// empty until it is.
    pub confirmed: bool,
    pub pending_seek: Option<PendingSeek>,
    /// When this play's end moves the queue: only once it has been heard, never during or just
    /// after an advertisement, and only once. Shared with macOS and Windows.
    pub end_guard: EndGuard,
    /// The requested song has not been heard playing yet; the controls show that it is loading.
    pub awaiting_start: bool,
    /// The latest accepted sample said the media is buffering.
    pub buffering: bool,
    /// When the requested song was loaded, for the start watch's deadline.
    pub loaded_at: Option<Instant>,
    /// The page was asked, once, to play a song it loaded and left paused.
    pub start_nudged: bool,
    /// The listener pressed Play or Pause since the load; their choice ends the start watch.
    pub listener_took_over: bool,
    /// Bumped for every load, so a start watch for an earlier one stops.
    pub start_watch: u64,
    /// Whether the stored volume has been pushed to this load's page yet.
    pub volume_applied_for_load: bool,
    /// Whether this load was asked to play and has not been seen playing yet. The page's own
    /// autoplay is not guaranteed, so the shell answers the first paused report with one play.
    pub start_pending: bool,
    pub autoplay: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// What the player reports about itself, shown only in Debug mode.
    pub status: String,
    /// A short message for the listener, shown in the player bar for a few seconds.
    pub notice: String,
    /// Video IDs the official player refused this session. Rows stay visible, dimmed, with a reason.
    pub refused_video_ids: HashSet<String>,
    /// Carries a listener pause across a refused-swap automatic advance into the next load.
    pub pause_next_load: bool,
    /// When the last confirmed playback sample arrived, used to interpolate smooth lyrics motion.
    pub last_sample_at: Option<Instant>,
    /// Notices when the official page stops delivering a song the listener wanted, so the status
    /// says so instead of "Paused".
    pub watch: PlaybackWatch,
    /// Seeks a stalled song in place, then reloads it once, before the watch's stall is shown.
    /// Kept across the reload it asks for, so a song that keeps stalling is not retried forever.
    pub stall: StallRecovery,
    /// Where to seek once the reload the stall recovery asked for plays.
    pub resume_after_stall: Option<f64>,
    /// The next load is the stall recovery's own reload, not a song the listener chose.
    pub stall_reload: bool,
    /// The (generation, video) an automatic reload was already spent on, so a page that keeps
    /// failing cannot reload in a loop.
    recovered: Option<(u64, String)>,
    sample_base: u64,
    last_sample_sent: u64,
    /// The queue itself: what plays next, shuffle, repeat, radio and Undo are decided once, in
    /// `goosic-shell-support`, exactly as on macOS and Windows.
    engine: QueueEngine,
    /// The rich track behind each engine entry. The engine knows only video ids and titles.
    entries: HashMap<u64, Track>,
    view: Snapshot,
    /// The engine has no clock; Clear's Undo window is measured in seconds from here.
    clock: Instant,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Self {
        Self {
            lease: PlaybackState {
                account_id: None,
                owner: Owner::None,
                generation: 0,
                sample_sequence: 0,
            },
            queue: Vec::new(),
            index: 0,
            current: None,
            transition: PlaybackTransition::Idle,
            transition_token: 0,
            paused: true,
            listener_paused: false,
            sleep_hold: SleepHold::default(),
            current_time: 0.0,
            duration: 0.0,
            volume: 1.0,
            muted: false,
            advertisement: false,
            confirmed: false,
            pending_seek: None,
            end_guard: EndGuard::default(),
            awaiting_start: false,
            buffering: false,
            loaded_at: None,
            start_nudged: false,
            listener_took_over: false,
            start_watch: 0,
            volume_applied_for_load: false,
            start_pending: false,
            autoplay: true,
            shuffle: false,
            repeat: RepeatMode::Off,
            status: "Choose a track to begin.".to_owned(),
            notice: String::new(),
            refused_video_ids: HashSet::new(),
            pause_next_load: false,
            last_sample_at: None,
            watch: PlaybackWatch::default(),
            stall: StallRecovery::default(),
            resume_after_stall: None,
            stall_reload: false,
            recovered: None,
            sample_base: 0,
            last_sample_sent: 0,
            engine: QueueEngine::new(),
            entries: HashMap::new(),
            view: QueueEngine::new().snapshot(),
            clock: Instant::now(),
        }
    }

    pub fn transition(&self) -> PlaybackTransition {
        self.transition
    }

    /// A renderer may start only under the exact owner and generation Rust last granted.
    pub fn holds(&self, owner: Owner, generation: u64) -> bool {
        owner != Owner::None && self.lease.owner == owner && self.lease.generation == generation
    }

    /// The grant the official host needs before it may load or play, for the generation Rust last
    /// reported. See [`OfficialGrant`].
    pub fn official_grant(&self) -> Result<OfficialGrant, LeaseRefusal> {
        self.official_grant_for(self.lease.generation)
    }

    /// The grant for a specific generation, refused unless it is still the one Rust holds for the
    /// official player.
    pub fn official_grant_for(&self, generation: u64) -> Result<OfficialGrant, LeaseRefusal> {
        if self.lease.owner != Owner::OfficialWebView {
            return Err(LeaseRefusal::NotGranted {
                owner: self.lease.owner,
            });
        }
        if self.lease.generation != generation {
            return Err(LeaseRefusal::StaleGeneration {
                held: self.lease.generation,
                asked: generation,
            });
        }
        if self.transition == PlaybackTransition::Releasing {
            return Err(LeaseRefusal::Releasing);
        }
        Ok(OfficialGrant { generation })
    }

    /// Records that the renderer was lost and decides what to do. Nothing it confirmed still holds,
    /// so the shell shows the track paused and unconfirmed either way. One automatic reload is
    /// allowed per track and lease: a crash in the middle of a song is worth one retry, and a page
    /// that fails every time must not reload forever. A listener's pause is kept across the reload.
    pub fn renderer_lost(&mut self, _loss: RendererLoss) -> Recovery {
        self.paused = true;
        self.confirmed = false;
        self.pending_seek = None;
        self.last_sample_at = None;
        let Some(track) = self.current.as_ref() else {
            return Recovery::GiveUp;
        };
        if self.lease.owner != Owner::OfficialWebView || self.transition != PlaybackTransition::Idle
        {
            return Recovery::GiveUp;
        }
        let key = (self.lease.generation, track.video_id.clone());
        if self.recovered.as_ref() == Some(&key) {
            return Recovery::GiveUp;
        }
        self.recovered = Some(key);
        self.pause_next_load = self.listener_paused;
        Recovery::Reload
    }

    /// Starts a lease transition and returns the token its answer must present.
    pub fn begin_transition(&mut self, kind: PlaybackTransition) -> u64 {
        self.transition_token += 1;
        self.transition = kind;
        self.transition_token
    }

    /// Whether an answer still belongs to the transition in flight. A late answer to one the user
    /// has since replaced must not act.
    pub fn is_current(&self, token: u64, kind: PlaybackTransition) -> bool {
        self.transition_token == token && self.transition == kind
    }

    pub fn finish_transition(&mut self, token: u64) {
        if self.transition_token == token {
            self.transition = PlaybackTransition::Idle;
        }
    }

    /// Forgets everything the previous track confirmed, so no position, end marker or volume
    /// decision is carried into the next one.
    pub fn begin_track(&mut self) {
        self.paused = true;
        self.listener_paused = false;
        // Choosing a song is the listener's own, so nothing from the last sleep holds it.
        self.sleep_hold.release();
        self.current_time = 0.0;
        self.duration = 0.0;
        self.pending_seek = None;
        self.end_guard.begin();
        self.awaiting_start = true;
        self.buffering = false;
        self.loaded_at = Some(Instant::now());
        self.start_nudged = false;
        self.listener_took_over = false;
        self.start_watch += 1;
        self.advertisement = false;
        self.confirmed = false;
        self.volume_applied_for_load = false;
        self.start_pending = true;
        self.last_sample_at = None;
        self.watch.reset();
        if !std::mem::take(&mut self.stall_reload) {
            self.stall.reset();
            self.resume_after_stall = None;
        }
    }

    /// The interruption to tell the listener about. A song's stall is held back while it is
    /// still being recovered; an advertisement's stall and a page's own stop are said at once.
    pub fn shown_interruption(&self) -> Option<PlaybackInterruption> {
        match self.watch.interruption()? {
            PlaybackInterruption::Stalled if !self.advertisement && !self.stall.gave_up() => None,
            kind => Some(kind),
        }
    }

    /// Takes a pause carried from a refused swap for the load about to start, restoring the
    /// listener's paused intent and preventing the initial play nudge.
    pub fn take_pause_next_load(&mut self) -> bool {
        if !self.pause_next_load {
            return false;
        }
        self.pause_next_load = false;
        self.listener_paused = true;
        self.start_pending = false;
        true
    }

    /// Interpolates the current playback position for smooth word-timed lyrics rendering,
    /// frozen whenever paused, unconfirmed, or showing an advertisement.
    pub fn interpolated_position(&self, now: Instant) -> f64 {
        let base = goosic_shell_support::playback::displayed_position(
            self.current_time,
            self.pending_seek,
            now,
        );
        if !self.confirmed || self.paused || self.advertisement || self.pending_seek.is_some() {
            return base;
        }
        let Some(at) = self.last_sample_at else {
            return base;
        };
        let elapsed = now.saturating_duration_since(at).as_secs_f64().min(2.0);
        let next = base + elapsed;
        if self.duration.is_finite() && self.duration > 0.0 {
            next.min(self.duration)
        } else {
            next
        }
    }

    /// Records the lease the service reported. A new owner, generation or account means nothing the
    /// renderer confirmed before still applies, and Rust has started counting samples from zero.
    /// Returns whether the lease is a different one; a sample's acknowledgement repeats the same
    /// lease, and there is then nothing new to show.
    pub fn apply_lease(&mut self, lease: PlaybackState) -> bool {
        let changed = lease.owner != self.lease.owner
            || lease.generation != self.lease.generation
            || lease.account_id != self.lease.account_id;
        if changed {
            self.sample_base = 0;
            self.last_sample_sent = 0;
        }
        if changed || lease.owner == Owner::None {
            self.confirmed = false;
        }
        self.lease = lease;
        changed
    }

    /// Called when a new page starts loading under the lease already held.
    ///
    /// The page numbers its samples from one again, but Rust has already seen this generation
    /// count higher. Continuing from the last number sent keeps every sample acceptable, where
    /// restarting would have Rust refuse the new track's samples until their count caught up.
    pub fn begin_load(&mut self) {
        self.sample_base = self.last_sample_sent;
    }

    /// The sequence to report to Rust for a sample the page numbered `page_sequence`.
    pub fn sample_sequence(&mut self, page_sequence: u64) -> u64 {
        let sequence = self.sample_base + page_sequence;
        self.last_sample_sent = self.last_sample_sent.max(sequence);
        sequence
    }

    /// Hands one command to the queue engine and draws its answer. `carried` is the list the
    /// command's tracks came from, in the same order, so each new entry keeps its full track.
    /// Returns what the shell must now do, in order.
    pub fn queue_command(&mut self, command: Command, carried: &[Track]) -> Vec<Effect> {
        let outcome = self.engine.handle(command);
        for added in &outcome.added {
            if let Some(track) = carried.get(added.input) {
                self.entries.insert(added.entry, track.clone());
            }
        }
        self.draw(outcome.snapshot);
        outcome.effects
    }

    fn draw(&mut self, view: Snapshot) {
        if view.undo_deadline.is_none() {
            // While Undo is offered the cleared rows are kept so Undo can bring them back.
            let live: HashSet<u64> = view.entries.iter().copied().collect();
            self.entries.retain(|entry, _| live.contains(entry));
        }
        let mut index = 0;
        self.queue = Vec::with_capacity(view.entries.len());
        for (position, entry) in view.entries.iter().enumerate() {
            if let Some(track) = self.entries.get(entry) {
                if view.current == Some(position) {
                    index = self.queue.len();
                }
                self.queue.push(track.clone());
            }
        }
        self.index = index;
        self.shuffle = view.shuffle;
        self.repeat = view.repeat;
        self.autoplay = view.autoplay;
        self.view = view;
    }

    /// The track the engine asks to play for `entry`.
    pub fn entry_track(&self, entry: u64) -> Option<Track> {
        self.entries.get(&entry).cloned()
    }

    /// The engine entry drawn at `row` of `queue`.
    pub fn entry_at(&self, row: usize) -> Option<u64> {
        self.view
            .entries
            .iter()
            .filter(|entry| self.entries.contains_key(entry))
            .nth(row)
            .copied()
    }

    /// The entry the engine says is playing.
    pub fn current_entry(&self) -> Option<u64> {
        self.view
            .current
            .and_then(|index| self.view.entries.get(index))
            .copied()
    }

    /// Every entry, in play order.
    pub fn entries(&self) -> Vec<u64> {
        self.view.entries.clone()
    }

    /// Seconds on the clock the engine's Undo window is measured on.
    pub fn seconds(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.clock).as_secs_f64()
    }

    pub fn queued(&self) -> Option<&Track> {
        self.queue.get(self.index)
    }

    /// Whether the controls show that the song is loading rather than a Play they cannot honour.
    pub fn loading(&self) -> bool {
        shows_loading(self.awaiting_start, self.buffering, self.listener_paused)
    }

    /// Recommendations are on their way.
    pub fn radio_loading(&self) -> bool {
        self.view.radio_loading
    }

    /// "From Liked Music · 99 songs", as every shell says it.
    /// The launch key of the list playing now and whether it is paused, while a song is current.
    pub fn playing_from(&self) -> Option<(String, bool)> {
        self.current.as_ref()?;
        Some((self.view.source_key.clone()?, self.paused))
    }

    pub fn up_next_text(&self) -> &str {
        &self.view.up_next_text
    }

    pub fn can_undo_clear(&self, now: Instant) -> bool {
        self.view
            .undo_deadline
            .is_some_and(|deadline| self.seconds(now) < deadline)
    }

    /// What to write so the queue can come back at the next launch, or `None` when there is
    /// nothing to keep. The rules for what is kept are the shared ones in
    /// `goosic_shell_support::saved_queue`.
    pub fn saved_queue(&self, account_id: Option<&str>) -> Option<SavedQueue> {
        SavedQueue::around(
            account_id,
            &self.queue,
            self.index,
            self.view.source_title.as_deref(),
            self.view.source_key.as_deref(),
        )
    }

    /// Changes whenever what [`Self::saved_queue`] would write changes: the queue's contents and
    /// order, which the engine's revision counts, or the entry it is on, which the revision does
    /// not, since moving through a queue does not change it.
    pub fn saved_queue_version(&self) -> (u64, Option<u64>) {
        (self.view.revision, self.current_entry())
    }

    /// Puts a saved queue back without playing it, and says whether it did. The engine decides:
    /// nothing is restored into a session that already has a queue, a queue saved under another
    /// account is not this one's, and songs refused this session stay out. Nothing is loaded,
    /// so the first sound still waits for the listener and Rust's lease.
    pub fn restore_queue(&mut self, saved: SavedQueue, account_id: Option<&str>) -> bool {
        let Some(command) = saved.restore_command(account_id) else {
            return false;
        };
        let revision = self.view.revision;
        let effects = self.queue_command(command, &saved.tracks);
        debug_assert!(effects.is_empty(), "restoring asked for {effects:?}");
        self.view.revision != revision
    }

    /// Adopts stored preferences. Where the shell opens is navigation's business, not this.
    pub fn apply_settings(&mut self, settings: &SettingsSnapshot) {
        self.volume = clamp_volume(settings.volume).unwrap_or(1.0);
        self.muted = settings.muted;
        self.autoplay = settings.autoplay;
        self.shuffle = settings.shuffle;
        self.repeat = RepeatMode::from_raw(&settings.repeat_mode).unwrap_or(RepeatMode::Off);
        let configure = Command::Configure {
            shuffle: self.shuffle,
            repeat: self.repeat,
            autoplay: self.autoplay,
        };
        self.queue_command(configure, &[]);
    }

    /// The state the system media controls are projected from.
    pub fn snapshot(&self) -> MediaSnapshot {
        MediaSnapshot {
            track: self.current.clone(),
            current_time: self.current_time,
            duration: self.duration,
            is_paused: self.paused,
            owner: self.lease.owner,
            is_advertisement: self.advertisement,
            has_queue: !self.queue.is_empty(),
            transition: self.transition,
            volume: self.volume,
            is_muted: self.muted,
            is_ready: self.confirmed,
        }
    }
}

/// What the queue engine needs of a track: what to load, and what to call it.
pub fn queue_track(track: &Track) -> QueueTrack {
    QueueTrack::new(track.video_id.clone(), track.title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_track_forgets_the_previous_tracks_interruption() {
        use goosic_shell_support::playback::{PlaybackInterruption, WatchSample, STALL_AFTER};
        let mut player = Player::new();
        let sample = WatchSample {
            state: "playing",
            position: 40.0,
            duration: 226.0,
            is_advertisement: false,
            listener_paused: false,
            pause_requested: false,
        };
        let t0 = Instant::now();
        player.watch.observe(&sample, t0);
        player.watch.observe(&sample, t0 + STALL_AFTER);
        assert_eq!(
            player.watch.interruption(),
            Some(PlaybackInterruption::Stalled)
        );
        player.begin_track();
        assert_eq!(player.watch.interruption(), None);
    }

    #[test]
    fn a_stalled_song_is_only_shown_once_recovery_gives_up() {
        use goosic_shell_support::playback::{StallStep, WatchSample, STALL_AFTER};
        let mut player = Player::new();
        let sample = WatchSample {
            state: "playing",
            position: 55.0,
            duration: 226.0,
            is_advertisement: false,
            listener_paused: false,
            pause_requested: false,
        };
        let t0 = Instant::now();
        player.watch.observe(&sample, t0);
        player.watch.observe(&sample, t0 + STALL_AFTER);
        assert_eq!(player.shown_interruption(), None);
        let mut now = t0 + STALL_AFTER;
        let mut gave_up = false;
        for _ in 0..40 {
            if player.stall.step(true, false, 55.0, now) == StallStep::GiveUp {
                gave_up = true;
                break;
            }
            now += std::time::Duration::from_secs(9);
        }
        assert!(gave_up);
        assert_eq!(
            player.shown_interruption(),
            Some(PlaybackInterruption::Stalled)
        );
    }

    #[test]
    fn the_stall_reload_keeps_the_songs_recovery() {
        let mut player = Player::new();
        player.resume_after_stall = Some(55.0);
        player.stall_reload = true;
        player.begin_track();
        assert_eq!(player.resume_after_stall, Some(55.0));
        assert!(!player.stall_reload);
        player.begin_track();
        assert_eq!(player.resume_after_stall, None);
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: format!("Track {id}"),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: id.into(),
            explicit: false,
            thumbnail: None,
        }
    }

    fn lease(owner: Owner, generation: u64) -> PlaybackState {
        PlaybackState {
            account_id: None,
            owner,
            generation,
            sample_sequence: 0,
        }
    }

    #[test]
    fn a_host_requires_rusts_exact_owner_and_generation() {
        let mut player = Player::new();
        assert!(!player.holds(Owner::OfficialWebView, 0));
        player.apply_lease(lease(Owner::OfficialWebView, 7));
        assert!(player.holds(Owner::OfficialWebView, 7));
        assert!(!player.holds(Owner::OfficialWebView, 6));
        assert!(!player.holds(Owner::None, 7));
        player.apply_lease(lease(Owner::None, 8));
        assert!(!player.holds(Owner::OfficialWebView, 8));
    }

    fn launch(player: &mut Player, tracks: &[Track], start: usize) -> Vec<Effect> {
        let command = Command::Launch {
            tracks: tracks.iter().map(queue_track).collect(),
            start: Some(start),
            kind: goosic_shell_support::queue_engine::LaunchKind::Ordered,
            source_title: Some("Album".into()),
            source_key: None,
            shuffle: None,
        };
        player.queue_command(command, tracks)
    }

    #[test]
    fn a_chosen_list_is_drawn_from_the_engine_positioned_on_the_choice() {
        let mut player = Player::new();
        let list = [track("a"), track("b"), track("c")];
        let effects = launch(&mut player, &list, 1);
        let Some(Effect::Play { entry }) = effects.first() else {
            panic!("a launch plays the chosen song: {effects:?}");
        };
        assert_eq!(player.entry_track(*entry), Some(track("b")));
        assert_eq!(player.queue, list.to_vec());
        assert_eq!(player.index, 1);
        assert_eq!(player.current_entry(), Some(*entry));
        assert_eq!(player.up_next_text(), "From Album · 1 song");
    }

    #[test]
    fn a_song_queued_twice_is_two_entries_and_removing_one_keeps_the_other() {
        let mut player = Player::new();
        launch(&mut player, &[track("a"), track("b")], 0);
        player.queue_command(
            Command::AddToQueue {
                track: queue_track(&track("b")),
            },
            &[track("b")],
        );
        assert_eq!(player.queue.len(), 3);
        let first_b = player.entry_at(1).unwrap();
        player.queue_command(Command::Remove { entry: first_b }, &[]);
        assert_eq!(player.queue, vec![track("a"), track("b")]);
        assert_ne!(player.entry_at(1), Some(first_b));
    }

    #[test]
    fn clearing_up_next_can_be_undone_inside_the_window_only() {
        let mut player = Player::new();
        launch(&mut player, &[track("a"), track("b"), track("c")], 0);
        let now = Instant::now();
        let seconds = player.seconds(now);
        player.queue_command(Command::ClearUpcoming { now: seconds }, &[]);
        assert_eq!(player.queue, vec![track("a")]);
        assert!(player.can_undo_clear(now));
        player.queue_command(Command::UndoClear { now: seconds }, &[]);
        assert_eq!(player.queue.len(), 3, "the cleared rows came back whole");
        player.queue_command(Command::ClearUpcoming { now: seconds }, &[]);
        assert!(!player.can_undo_clear(now + std::time::Duration::from_secs(60)));
    }

    #[test]
    fn a_late_answer_cannot_finish_a_transition_it_does_not_own() {
        let mut player = Player::new();
        let first = player.begin_transition(PlaybackTransition::Claiming);
        let second = player.begin_transition(PlaybackTransition::Releasing);
        assert!(!player.is_current(first, PlaybackTransition::Claiming));
        player.finish_transition(first);
        assert_eq!(player.transition(), PlaybackTransition::Releasing);
        player.finish_transition(second);
        assert_eq!(player.transition(), PlaybackTransition::Idle);
    }

    #[test]
    fn a_new_track_forgets_what_the_last_one_confirmed() {
        let mut player = Player::new();
        player.confirmed = true;
        player.paused = false;
        player.listener_paused = true;
        player.current_time = 42.0;
        player.end_guard.handled = true;
        player.volume_applied_for_load = true;
        player.begin_track();
        assert!(!player.confirmed);
        assert!(player.paused);
        assert!(!player.listener_paused);
        assert_eq!(player.current_time, 0.0);
        assert!(!player.end_guard.handled);
        assert!(player.awaiting_start, "a new song shows that it is loading");
        assert!(player.loading());
        player.listener_paused = true;
        assert!(!player.loading(), "a listener's pause shows as paused");
        assert!(!player.volume_applied_for_load);
    }

    #[test]
    fn a_new_generation_clears_confirmation_but_an_acknowledgement_does_not() {
        let mut player = Player::new();
        assert!(player.apply_lease(lease(Owner::OfficialWebView, 1)));
        player.confirmed = true;
        assert!(
            !player.apply_lease(lease(Owner::OfficialWebView, 1)),
            "an acknowledgement is not a new lease"
        );
        assert!(
            player.confirmed,
            "a sample acknowledgement repeats the lease"
        );
        player.apply_lease(lease(Owner::OfficialWebView, 2));
        assert!(!player.confirmed);
    }

    #[test]
    fn samples_keep_counting_up_across_tracks_under_one_lease() {
        let mut player = Player::new();
        player.apply_lease(lease(Owner::OfficialWebView, 1));
        assert_eq!(player.sample_sequence(1), 1);
        assert_eq!(player.sample_sequence(7), 7);
        // The next track's page numbers from one again; Rust must still see an increase.
        player.begin_load();
        assert_eq!(player.sample_sequence(1), 8);
        assert_eq!(player.sample_sequence(2), 9);
        // A new lease is a new count, from Rust's side as well as ours.
        player.apply_lease(lease(Owner::OfficialWebView, 2));
        player.begin_load();
        assert_eq!(player.sample_sequence(1), 1);
    }

    #[test]
    fn next_and_previous_follow_the_shared_rules() {
        let mut player = Player::new();
        launch(&mut player, &[track("a"), track("b"), track("c")], 0);
        let effects = player.queue_command(Command::Next, &[]);
        assert!(matches!(effects.first(), Some(Effect::Play { .. })));
        assert_eq!(player.index, 1);
        // Well into a song, Previous starts it again rather than going back.
        let effects = player.queue_command(Command::Previous { position: 30.0 }, &[]);
        assert_eq!(effects, vec![Effect::SeekToStart]);
        assert_eq!(player.index, 1);
        player.queue_command(Command::Previous { position: 0.0 }, &[]);
        assert_eq!(player.index, 0);
    }

    #[test]
    fn stored_preferences_are_adopted_and_nonsense_is_corrected() {
        let mut player = Player::new();
        player.apply_settings(&SettingsSnapshot {
            theme: "dark".into(),
            volume: f64::NAN,
            muted: true,
            autoplay: false,
            last_route: "charts".into(),
            queue_visible: false,
            shuffle: true,
            repeat_mode: "one".into(),
            artwork_background: true,
            hide_explicit: false,
            start_page: "home".into(),
            reduce_motion: false,
            update_channel: "stable".into(),
            imported_from_legacy: false,
            legacy_available: false,
        });
        assert_eq!(player.volume, 1.0);
        assert!(player.muted);
        assert!(!player.autoplay);
        assert!(player.shuffle);
        assert_eq!(player.repeat, RepeatMode::One);
        assert!(
            player.queue_command(Command::Snapshot, &[]).is_empty(),
            "restoring preferences is not a change to save"
        );
        assert!(player.shuffle, "the engine adopted them too");
    }

    #[test]
    fn carried_pause_restores_listener_intent_and_interpolation_freezes_when_paused() {
        let mut player = Player::new();
        player.pause_next_load = true;
        player.begin_track();
        assert!(player.take_pause_next_load());
        assert!(player.listener_paused);
        assert!(!player.start_pending);
        assert!(!player.take_pause_next_load());

        let t0 = Instant::now();
        player.confirmed = true;
        player.paused = false;
        player.current_time = 10.0;
        player.duration = 120.0;
        player.last_sample_at = Some(t0);
        let ahead = player.interpolated_position(t0 + std::time::Duration::from_millis(250));
        assert!((ahead - 10.25).abs() < 0.01);

        player.paused = true;
        let frozen = player.interpolated_position(t0 + std::time::Duration::from_millis(500));
        assert!((frozen - 10.0).abs() < 0.01);
    }

    #[test]
    fn the_official_grant_requires_the_exact_lease_and_no_release_in_flight() {
        let mut player = Player::new();
        assert_eq!(
            player.official_grant(),
            Err(LeaseRefusal::NotGranted { owner: Owner::None })
        );
        player.apply_lease(lease(Owner::OfficialWebView, 4));
        assert_eq!(player.official_grant().map(|g| g.generation()), Ok(4));
        assert_eq!(
            player.official_grant_for(3),
            Err(LeaseRefusal::StaleGeneration { held: 4, asked: 3 })
        );
        let token = player.begin_transition(PlaybackTransition::Releasing);
        assert_eq!(player.official_grant(), Err(LeaseRefusal::Releasing));
        player.finish_transition(token);
        player.apply_lease(lease(Owner::None, 5));
        assert!(player.official_grant_for(5).is_err());
        assert!(player.official_grant_for(4).is_err());
    }

    #[test]
    fn a_lost_renderer_reloads_once_per_track_and_lease_then_gives_up() {
        let mut player = Player::new();
        assert_eq!(
            player.renderer_lost(RendererLoss::Crashed),
            Recovery::GiveUp
        );
        player.apply_lease(lease(Owner::OfficialWebView, 3));
        player.current = Some(track("a"));
        player.confirmed = true;
        player.paused = false;
        assert_eq!(
            player.renderer_lost(RendererLoss::LoadFailed),
            Recovery::Reload
        );
        assert!(!player.confirmed && player.paused);
        assert!(!player.pause_next_load, "the listener had not paused");
        assert_eq!(
            player.renderer_lost(RendererLoss::Crashed),
            Recovery::GiveUp,
            "the same track under the same lease fails twice"
        );
        player.current = Some(track("b"));
        player.listener_paused = true;
        assert_eq!(
            player.renderer_lost(RendererLoss::OutOfMemory),
            Recovery::Reload
        );
        assert!(
            player.pause_next_load,
            "a listener's pause survives the reload"
        );
        player.apply_lease(lease(Owner::OfficialWebView, 4));
        assert_eq!(
            player.renderer_lost(RendererLoss::Crashed),
            Recovery::Reload
        );
        player.current = Some(track("d"));
        assert_eq!(
            player.renderer_lost(RendererLoss::Hung),
            Recovery::Reload,
            "a hung page is reloaded like a crashed one"
        );
        assert_eq!(player.renderer_lost(RendererLoss::Hung), Recovery::GiveUp);
        player.begin_transition(PlaybackTransition::Releasing);
        player.current = Some(track("c"));
        assert_eq!(
            player.renderer_lost(RendererLoss::Crashed),
            Recovery::GiveUp
        );
        player.apply_lease(lease(Owner::None, 5));
        assert_eq!(
            player.renderer_lost(RendererLoss::Crashed),
            Recovery::GiveUp
        );
    }

    /// A row as a saved queue keeps it: with an eleven-character video id, as the official player
    /// and a saved queue require.
    fn stored(id: &str) -> Track {
        Track {
            video_id: format!("{id:_>11}"),
            ..track(id)
        }
    }

    #[test]
    fn a_saved_queue_round_trips_and_restores_without_playing() {
        let mut player = Player::new();
        let mut rich = stored("b");
        rich.artist = "Artist".into();
        rich.thumbnail = Some("https://lh3.googleusercontent.com/cover".into());
        let list = [stored("a"), rich.clone(), stored("c")];
        launch(&mut player, &list, 1);
        let saved = player.saved_queue(Some("acct")).unwrap();
        let read = SavedQueue::from_json(&saved.to_json()).unwrap();
        assert_eq!(read, saved);

        let mut next = Player::new();
        assert!(
            !next.restore_queue(read.clone(), None),
            "another account's queue"
        );
        assert!(next.queue.is_empty());
        assert!(next.restore_queue(read.clone(), Some("acct")));
        assert_eq!(next.queue, list.to_vec());
        assert_eq!(next.queued(), Some(&rich));
        assert_eq!(next.up_next_text(), "From Album · 1 song");
        assert!(next.current.is_none(), "restoring is not playing");
        assert!(next.paused);
        assert!(
            !next.restore_queue(read, Some("acct")),
            "an existing queue wins"
        );

        // Play, with nothing loaded, asks for the entry the queue is on.
        let entry = next.current_entry().unwrap();
        let effects = next.queue_command(Command::Jump { entry }, &[]);
        assert_eq!(effects, vec![Effect::Play { entry }]);
        assert_eq!(next.entry_track(entry), Some(rich));
    }

    #[test]
    fn restoring_drops_refused_rows_and_keeps_the_cursor_on_its_occurrence() {
        let rows = [
            stored("a"),
            stored("x"),
            stored("b"),
            stored("x"),
            stored("c"),
        ];
        let saved = SavedQueue::around(None, &rows, 3, None, None).unwrap();
        let refuse = |player: &mut Player, track: Track| {
            player.queue_command(
                Command::Refused {
                    video_id: track.video_id,
                },
                &[],
            );
        };

        let mut player = Player::new();
        refuse(&mut player, stored("a"));
        assert!(player.restore_queue(saved.clone(), None));
        assert_eq!(player.index, 2, "the second x, not the first");
        assert_eq!(player.queued(), Some(&stored("x")));

        let mut player = Player::new();
        refuse(&mut player, stored("x"));
        assert!(player.restore_queue(saved, None));
        assert_eq!(player.queue, vec![stored("a"), stored("b"), stored("c")]);
        assert_eq!(player.queued(), Some(&stored("c")), "the next kept row");
    }

    #[test]
    fn the_saved_queue_follows_the_cursor_as_well_as_the_contents() {
        let mut player = Player::new();
        let empty = player.saved_queue_version();
        assert_eq!(player.saved_queue(None), None);
        launch(&mut player, &[stored("a"), stored("b")], 0);
        let launched = player.saved_queue_version();
        assert_ne!(launched, empty);
        player.queue_command(Command::Next, &[]);
        assert_ne!(
            player.saved_queue_version(),
            launched,
            "Next moves the listener without changing the queue"
        );
        assert_eq!(player.saved_queue(None).unwrap().index, 1);
        player.queue_command(Command::Reset, &[]);
        assert_eq!(
            player.saved_queue(None),
            None,
            "an emptied queue leaves nothing to keep"
        );
    }
}

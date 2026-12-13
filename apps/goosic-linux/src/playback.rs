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
    clamp_volume, index_after, random_index, PendingSeek, PlaybackWatch,
};
use std::collections::HashSet;
use std::time::Instant;

#[derive(Debug)]
struct QueueUndo {
    tracks: Vec<Track>,
    index: usize,
    revision: u64,
    cleared_at: Instant,
}

/// The shell's playback state.
#[derive(Debug)]
pub struct Player {
    /// Rust's lease, as the service last reported it.
    pub lease: PlaybackState,
    pub queue: Vec<Track>,
    pub index: usize,
    pub current: Option<Track>,
    transition: PlaybackTransition,
    transition_token: u64,
    pub paused: bool,
    /// A pause requested by the listener, distinct from the official page stopping at its end.
    pub listener_paused: bool,
    pub current_time: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub advertisement: bool,
    /// Set only by a validated sample for this owner, generation and video. The media controls stay
    /// empty until it is.
    pub confirmed: bool,
    pub pending_seek: Option<PendingSeek>,
    /// The video whose end has already advanced the queue, so repeated `ended` reports cannot skip
    /// several tracks at once.
    pub ended_video_id: Option<String>,
    /// Whether the stored volume has been pushed to this load's page yet.
    pub volume_applied_for_load: bool,
    /// Whether this load was asked to play and has not been seen playing yet. The page's own
    /// autoplay is not guaranteed, so the shell answers the first paused report with one play.
    pub start_pending: bool,
    pub autoplay: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub radio_in_flight: bool,
    /// The track the current radio grew from, so a radio that runs out does not reseed from the
    /// same song and loop.
    pub radio_seed: Option<String>,
    /// Where the current radio station continues, so a radio that runs out asks for its own next
    /// part rather than growing a new station from its last track.
    pub radio_cursor: Option<String>,
    /// What the shell tells the user about playback.
    pub status: String,
    /// Video IDs the official player refused this session. Rows stay visible, dimmed, with a reason.
    pub refused_video_ids: HashSet<String>,
    /// Carries a listener pause across a refused-swap automatic advance into the next load.
    pub pause_next_load: bool,
    /// Carries a listener pause across an automatic radio extension after a refused swap.
    pub pause_after_radio: bool,
    /// When the last confirmed playback sample arrived, used to interpolate smooth lyrics motion.
    pub last_sample_at: Option<Instant>,
    /// Notices when the official page stops delivering a song the listener wanted, so the status
    /// says so instead of "Paused".
    pub watch: PlaybackWatch,
    sample_base: u64,
    last_sample_sent: u64,
    queue_revision: u64,
    undo: Option<QueueUndo>,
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
            current_time: 0.0,
            duration: 0.0,
            volume: 1.0,
            muted: false,
            advertisement: false,
            confirmed: false,
            pending_seek: None,
            ended_video_id: None,
            volume_applied_for_load: false,
            start_pending: false,
            autoplay: true,
            shuffle: false,
            repeat: RepeatMode::Off,
            radio_in_flight: false,
            radio_seed: None,
            radio_cursor: None,
            status: "Choose a track to begin.".to_owned(),
            refused_video_ids: HashSet::new(),
            pause_next_load: false,
            pause_after_radio: false,
            last_sample_at: None,
            watch: PlaybackWatch::default(),
            sample_base: 0,
            last_sample_sent: 0,
            queue_revision: 0,
            undo: None,
        }
    }

    pub fn transition(&self) -> PlaybackTransition {
        self.transition
    }

    /// A renderer may start only under the exact owner and generation Rust last granted.
    pub fn holds(&self, owner: Owner, generation: u64) -> bool {
        owner != Owner::None && self.lease.owner == owner && self.lease.generation == generation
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
        self.queue_changed();
        self.paused = true;
        self.listener_paused = false;
        self.current_time = 0.0;
        self.duration = 0.0;
        self.pending_seek = None;
        self.ended_video_id = None;
        self.advertisement = false;
        self.confirmed = false;
        self.volume_applied_for_load = false;
        self.start_pending = true;
        self.last_sample_at = None;
        self.watch.reset();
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

    /// Makes `tracks` the queue, positioned on `chosen`. A deliberately chosen list is a fresh
    /// listening context, so it may start its own radio when it runs out.
    pub fn set_queue(&mut self, tracks: Vec<Track>, chosen: &Track) {
        self.queue_changed();
        self.index = tracks
            .iter()
            .position(|track| track.id == chosen.id)
            .unwrap_or(0);
        self.queue = tracks;
        self.radio_seed = None;
        self.radio_cursor = None;
    }

    /// Moves the queue to `track`, putting it at the front when it is not already in it.
    pub fn select(&mut self, track: &Track) {
        self.queue_changed();
        match self.queue.iter().position(|queued| queued.id == track.id) {
            Some(index) => self.index = index,
            None => {
                self.queue.insert(0, track.clone());
                self.index = 0;
            }
        }
    }

    /// Records the lease the service reported. A new owner, generation or account means nothing the
    /// renderer confirmed before still applies, and Rust has started counting samples from zero.
    pub fn apply_lease(&mut self, lease: PlaybackState) {
        let changed = lease.owner != self.lease.owner
            || lease.generation != self.lease.generation
            || lease.account_id != self.lease.account_id;
        if changed {
            self.queue_changed();
            self.sample_base = 0;
            self.last_sample_sent = 0;
        }
        if changed || lease.owner == Owner::None {
            self.confirmed = false;
        }
        self.lease = lease;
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

    /// The queue position after the current one. `wrapping` is true for a deliberate Next.
    pub fn next_index(&self, wrapping: bool) -> Option<usize> {
        index_after(
            self.index,
            self.queue.len(),
            self.repeat,
            self.shuffle,
            wrapping,
            random_index,
        )
    }

    /// The position before the current one, wrapping to the end from the first track.
    pub fn previous_index(&self) -> Option<usize> {
        if self.queue.is_empty() {
            return None;
        }
        Some(if self.index > 0 {
            self.index - 1
        } else {
            self.queue.len() - 1
        })
    }

    pub fn queued(&self) -> Option<&Track> {
        self.queue.get(self.index)
    }

    /// Removes a queue occurrence without interrupting its playing occurrence.
    pub fn remove_queued(&mut self, index: usize) -> bool {
        if index >= self.queue.len()
            || (index == self.index
                && self
                    .current
                    .as_ref()
                    .is_some_and(|track| self.queue[index].id == track.id))
        {
            return false;
        }
        self.queue.remove(index);
        self.queue_changed();
        if index < self.index {
            self.index -= 1;
        }
        self.index = self.index.min(self.queue.len().saturating_sub(1));
        true
    }

    /// Moves one occurrence, keeping the cursor attached to the same occurrence even for duplicates.
    pub fn move_queued(&mut self, from: usize, to: usize) -> bool {
        if from >= self.queue.len() || to >= self.queue.len() || from == to {
            return false;
        }
        let track = self.queue.remove(from);
        self.queue.insert(to, track);
        self.queue_changed();
        self.index = if self.index == from {
            to
        } else if from < self.index && to >= self.index {
            self.index - 1
        } else if from > self.index && to <= self.index {
            self.index + 1
        } else {
            self.index
        };
        true
    }

    pub fn clear_upcoming(&mut self) {
        let tracks = self.queue.clone();
        let index = self.index;
        if self
            .current
            .as_ref()
            .is_some_and(|track| self.queued().is_some_and(|q| q.id == track.id))
        {
            self.queue.truncate(self.index + 1);
        } else {
            self.queue.clear();
            self.index = 0;
        }
        self.radio_cursor = None;
        self.radio_seed = None;
        if tracks.len() != self.queue.len() {
            self.queue_changed();
            self.undo = Some(QueueUndo {
                tracks,
                index,
                revision: self.queue_revision,
                cleared_at: Instant::now(),
            });
        }
    }

    pub fn clear_played(&mut self) {
        let end = self.index.min(self.queue.len());
        self.queue.drain(..end);
        self.index = 0;
        if end > 0 {
            self.queue_changed();
        }
    }

    pub fn queue_changed(&mut self) {
        self.queue_revision += 1;
        self.undo = None;
    }

    pub fn can_undo_clear(&self, now: Instant) -> bool {
        self.undo.as_ref().is_some_and(|undo| {
            goosic_shell_support::queue::can_undo(
                undo.revision,
                self.queue_revision,
                goosic_shell_support::queue::UNDO_WINDOW_SECONDS,
                now.saturating_duration_since(undo.cleared_at).as_secs_f64(),
            )
        })
    }

    pub fn undo_clear(&mut self, now: Instant) -> bool {
        if !self.can_undo_clear(now) {
            return false;
        }
        let undo = self.undo.take().expect("available undo has a snapshot");
        self.queue = undo.tracks;
        self.index = undo.index;
        self.queue_changed();
        true
    }

    /// Adopts stored preferences. Where the shell opens is navigation's business, not this.
    pub fn apply_settings(&mut self, settings: &SettingsSnapshot) {
        self.volume = clamp_volume(settings.volume).unwrap_or(1.0);
        self.muted = settings.muted;
        self.autoplay = settings.autoplay;
        self.shuffle = settings.shuffle;
        self.repeat = RepeatMode::from_raw(&settings.repeat_mode).unwrap_or(RepeatMode::Off);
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

    #[test]
    fn editing_the_queue_keeps_the_playing_occurrence_and_its_position() {
        let mut player = Player::new();
        player.queue = vec![track("a"), track("b"), track("b"), track("c")];
        player.index = 2;
        player.current = Some(track("b"));
        player.current_time = 42.0;
        assert!(player.move_queued(2, 0));
        assert_eq!(player.index, 0);
        assert!(!player.remove_queued(0));
        assert!(player.remove_queued(2));
        assert_eq!(player.current_time, 42.0);
        assert_eq!(player.queued(), player.current.as_ref());
        assert!(player.move_queued(2, 0));
        assert_eq!(player.index, 1);
        player.clear_played();
        assert_eq!(player.index, 0);
        assert_eq!(player.queue.len(), 2);
        player.clear_upcoming();
        assert_eq!(player.queue, vec![track("b")]);
    }

    #[test]
    fn invalid_queue_edits_leave_the_queue_untouched() {
        let mut player = Player::new();
        player.queue = vec![track("a"), track("b")];
        let before = player.queue.clone();
        assert!(!player.move_queued(0, 99));
        assert!(!player.remove_queued(99));
        assert_eq!(player.queue, before);
        player.current = None;
        player.clear_upcoming();
        assert!(player.queue.is_empty());
    }

    #[test]
    fn undo_clear_expires_and_cannot_restore_another_listening_context() {
        let mut player = Player::new();
        player.queue = vec![track("a"), track("b"), track("c")];
        player.current = Some(track("a"));
        player.current_time = 24.0;
        player.clear_upcoming();
        assert!(player.undo_clear(Instant::now()));
        assert_eq!(player.queue.len(), 3);
        assert_eq!(player.current_time, 24.0);
        player.clear_upcoming();
        assert!(!player.can_undo_clear(Instant::now() + std::time::Duration::from_secs(10)));
        player.begin_track();
        assert!(!player.undo_clear(Instant::now()));
        player.queue.push(track("b"));
        player.clear_upcoming();
        player.move_queued(0, 0);
        assert!(
            player.can_undo_clear(Instant::now()),
            "a refused no-op is not a revision"
        );
        player.queue_changed();
        assert!(!player.can_undo_clear(Instant::now()));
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
    fn a_chosen_list_becomes_the_queue_positioned_on_the_choice() {
        let mut player = Player::new();
        player.radio_seed = Some("old".into());
        player.set_queue(vec![track("a"), track("b"), track("c")], &track("b"));
        assert_eq!(player.index, 1);
        assert_eq!(
            player.radio_seed, None,
            "a new list may start its own radio"
        );
    }

    #[test]
    fn a_track_outside_the_queue_goes_to_its_front() {
        let mut player = Player::new();
        player.set_queue(vec![track("a"), track("b")], &track("b"));
        player.select(&track("z"));
        assert_eq!(player.queued().map(|t| t.id.as_str()), Some("z"));
        assert_eq!(player.queue.len(), 3);
        player.select(&track("b"));
        assert_eq!(player.index, 2);
    }

    #[test]
    fn a_new_track_forgets_what_the_last_one_confirmed() {
        let mut player = Player::new();
        player.confirmed = true;
        player.paused = false;
        player.listener_paused = true;
        player.current_time = 42.0;
        player.ended_video_id = Some("a".into());
        player.volume_applied_for_load = true;
        player.begin_track();
        assert!(!player.confirmed);
        assert!(player.paused);
        assert!(!player.listener_paused);
        assert_eq!(player.current_time, 0.0);
        assert_eq!(player.ended_video_id, None);
        assert!(!player.volume_applied_for_load);
    }

    #[test]
    fn a_new_generation_clears_confirmation_but_an_acknowledgement_does_not() {
        let mut player = Player::new();
        player.apply_lease(lease(Owner::OfficialWebView, 1));
        player.confirmed = true;
        player.apply_lease(lease(Owner::OfficialWebView, 1));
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
    fn previous_wraps_from_the_first_track_to_the_last() {
        let mut player = Player::new();
        assert_eq!(player.previous_index(), None);
        player.set_queue(vec![track("a"), track("b"), track("c")], &track("a"));
        assert_eq!(player.previous_index(), Some(2));
        player.index = 2;
        assert_eq!(player.previous_index(), Some(1));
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
}
